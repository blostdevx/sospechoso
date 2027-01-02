//! Fotos en los avisos, privadas por diseño.
//!
//! - En el teléfono la foto se achica y se vuelve a dibujar (eso borra EXIF y
//!   GPS), y quien avisa tapa caras, patentes y números de casa antes de subirla.
//! - Aquí solo sube fotos quien reportó el aviso, hasta 30 minutos después de
//!   su reporte, máximo 3 por aviso y 2 MB cada una, con límite de ritmo. La
//!   imagen se decodifica y se vuelve a codificar en JPEG: lo que no sea foto se
//!   rechaza y no sobrevive ningún metadato.
//! - Los archivos van en `SOSPECHOSO_FOTOS` (por defecto `./fotos`) con nombres
//!   al azar de 128 bits. Se borran del disco cuando se borra el aviso o el
//!   dispositivo, un día después de cerrado el aviso y, como máximo, a los 30
//!   días (ver [`limpiar`]).
//! - Un aviso en revisión por denuncias no muestra sus fotos.

use crate::api::{Dispositivo, ErrorApi, bloqueante, limitar};
use crate::db::{Db, transaccion};
use crate::estado::{Estado, ahora, ahora_f};
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, RgbImage};
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde::{Deserialize, Serialize};
use sospechoso_core::Categoria;
use sospechoso_core::limitador::{Cubeta, Limitador};
use sospechoso_core::moderacion::{self, Gravedad, Motivo};
use std::collections::{BTreeMap, HashSet};
use std::path::{Path as Ruta, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use tokio::sync::Semaphore;
use tower_http::limit::RequestBodyLimitLayer;

/// Tamaño máximo de una foto subida.
pub const MAX_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_POR_AVISO: i64 = 3;
/// Plazo para sumar fotos desde el propio reporte.
pub const VENTANA_SEG: i64 = 30 * 60;
/// Las fotos se guardan en 720p, de lado o de pie (el teléfono ya las manda así).
pub const LARGO_MAX: u32 = 1280;
pub const CORTO_MAX: u32 = 720;
/// Peso buscado: se baja la calidad por pasos hasta que la foto quepa aquí.
const PESO_BUSCADO: usize = 110 * 1024;
const LADO_MINI: u32 = 360;
/// Lo más grande que se acepta decodificar (contra bombas de descompresión).
const LADO_LEIDO_MAX: u32 = 4096;
/// Las fotos comparten disco con la base: juntas nunca pasan de esto, en MB
/// (`SOSPECHOSO_FOTOS_TOPE_MB` lo cambia).
const TOPE_MB: u64 = 500;
const RETENCION_SEG: i64 = 30 * 24 * 3600;
const TRAS_CIERRE_SEG: i64 = 24 * 3600;
/// Un archivo sin fila en la base se borra pasada esta edad (subida a medias).
const GRACIA_HUERFANOS_SEG: u64 = 3600;
const ALT_MAX: usize = 150;

const ESQUEMA: &str = "
CREATE TABLE IF NOT EXISTS fotos(
  id INTEGER PRIMARY KEY,
  clave TEXT NOT NULL UNIQUE,
  incidente_id INTEGER NOT NULL REFERENCES incidentes(id) ON DELETE CASCADE,
  dispositivo_id INTEGER NOT NULL REFERENCES dispositivos(id) ON DELETE CASCADE,
  alt TEXT NOT NULL DEFAULT '',
  ancho INTEGER NOT NULL,
  alto INTEGER NOT NULL,
  creado INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS fotos_incidente ON fotos(incidente_id);
CREATE INDEX IF NOT EXISTS fotos_dispositivo ON fotos(dispositivo_id);
CREATE TABLE IF NOT EXISTS fotos_por_borrar(clave TEXT PRIMARY KEY);
CREATE TRIGGER IF NOT EXISTS fotos_al_borrar AFTER DELETE ON fotos BEGIN
  INSERT OR IGNORE INTO fotos_por_borrar(clave) VALUES (old.clave);
END;
";

/// Toda fila borrada de `fotos` (también en cascada, al borrar el aviso o el
/// dispositivo) deja su clave en `fotos_por_borrar`; la mantención borra el archivo.
pub fn esquema(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(ESQUEMA)
}

/// Rutas de lectura y borrado (van con el límite de 16 KB de toda la API).
pub fn rutas() -> Router<Estado> {
    Router::new()
        .route("/fotos", get(listar))
        .route("/fotos/{clave}", get(ver).delete(borrar))
}

/// La subida va aparte: es la única ruta que acepta cuerpos de hasta 2 MB.
pub fn rutas_subida() -> Router<Estado> {
    Router::new()
        .route("/incidentes/{id}/fotos", post(subir))
        .layer(DefaultBodyLimit::max(MAX_BYTES))
        .layer(RequestBodyLimitLayer::new(MAX_BYTES))
}

// ---------- carpeta ----------

static DIRECTORIO: OnceLock<PathBuf> = OnceLock::new();

/// Carpeta de las fotos: `SOSPECHOSO_FOTOS` o `./fotos`.
pub fn directorio() -> &'static Ruta {
    DIRECTORIO.get_or_init(|| std::env::var_os("SOSPECHOSO_FOTOS").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("fotos")))
}

/// Fija la carpeta antes del primer uso (pruebas). Devuelve la que quedó.
pub fn usar_directorio(ruta: impl Into<PathBuf>) -> &'static Ruta {
    let _ = DIRECTORIO.set(ruta.into());
    directorio()
}

pub fn archivo(dir: &Ruta, clave: &str) -> PathBuf {
    dir.join(format!("{clave}.jpg"))
}

pub fn archivo_mini(dir: &Ruta, clave: &str) -> PathBuf {
    dir.join(format!("{clave}-m.jpg"))
}

fn clave_valida(clave: &str) -> bool {
    clave.len() == 32 && clave.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Clave de los archivos que crea este módulo (nada más se toca en la carpeta).
fn clave_de_archivo(nombre: &str) -> Option<&str> {
    let base = nombre.strip_suffix(".tmp").unwrap_or(nombre).strip_suffix(".jpg")?;
    let clave = base.strip_suffix("-m").unwrap_or(base);
    clave_valida(clave).then_some(clave)
}

fn borrar_archivos(dir: &Ruta, clave: &str) {
    for ruta in [archivo(dir, clave), archivo_mini(dir, clave)] {
        if let Err(e) = std::fs::remove_file(&ruta)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("fotos: no se pudo borrar {}: {e}", ruta.display());
        }
    }
}

// ---------- límites ----------

/// Cubeta por servidor y dispositivo (en las pruebas conviven varios servidores).
static LIMITE: LazyLock<Mutex<Limitador<(usize, i64)>>> =
    LazyLock::new(|| Mutex::new(Limitador::new(Cubeta { capacidad: 8.0, por_segundo: 1.0 / 120.0 })));
/// Decodificar es lo caro: como mucho dos fotos a la vez.
static PROCESANDO: Semaphore = Semaphore::const_new(2);

fn clave_limite(e: &Estado, d: i64) -> (usize, i64) {
    (Arc::as_ptr(&e.limites) as usize, d)
}

fn no_existe() -> ErrorApi {
    ErrorApi::new(StatusCode::NOT_FOUND, "Esta foto no existe o ya se borró")
}

fn no_es_foto() -> ErrorApi {
    ErrorApi::new(StatusCode::UNSUPPORTED_MEDIA_TYPE, "Eso no parece una foto. Usa una imagen JPG o WebP.")
}

// ---------- subir ----------

#[derive(Deserialize)]
struct Subida {
    alt: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FotoPublica {
    /// Clave al azar: es el nombre público de la foto.
    pub id: String,
    pub alt: String,
    pub ancho: u32,
    pub alto: u32,
    pub creado: i64,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub mia: bool,
}

/// Quien reportó el aviso, dentro de los 30 minutos y con cupo. Devuelve la categoría.
fn permiso(c: &Connection, incidente: i64, d: i64, t: i64) -> Result<Categoria, ErrorApi> {
    let fila: Option<(String, i64, Option<i64>)> = c
        .query_row(
            "SELECT i.categoria, i.revision, r.creado FROM incidentes i
             LEFT JOIN reportes r ON r.incidente_id = i.id AND r.dispositivo_id = ?2 WHERE i.id = ?1",
            params![incidente, d],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    let Some((categoria, revision, reportado)) = fila else {
        return Err(ErrorApi::new(StatusCode::NOT_FOUND, "Este aviso no existe"));
    };
    if revision != 0 {
        return Err(ErrorApi::new(StatusCode::NOT_FOUND, "Este aviso no existe"));
    }
    let Some(reportado) = reportado else {
        return Err(ErrorApi::new(StatusCode::FORBIDDEN, "Solo quien publicó el aviso puede agregarle fotos"));
    };
    if t - reportado > VENTANA_SEG {
        return Err(ErrorApi::new(StatusCode::CONFLICT, "Ya pasaron los 30 minutos para agregar fotos a este aviso"));
    }
    let n: i64 = c.query_row("SELECT COUNT(*) FROM fotos WHERE incidente_id = ?1", [incidente], |r| r.get(0))?;
    if n >= MAX_POR_AVISO {
        return Err(ErrorApi::new(StatusCode::CONFLICT, "Este aviso ya tiene 3 fotos, el máximo"));
    }
    Ok(Categoria::desde_clave(&categoria).unwrap_or(Categoria::Otro))
}

/// El texto alternativo también es público: pasa por el moderador. Aquí no
/// cuenta el largo ni que falte la conducta (describe la foto, no el hecho),
/// pero las señas físicas sí detienen: la foto es del lugar, no de una persona.
fn revisar_alt(alt: &str, categoria: Categoria) -> Result<String, ErrorApi> {
    let alt = alt.split_whitespace().collect::<Vec<_>>().join(" ");
    if alt.is_empty() {
        return Ok(alt);
    }
    if alt.chars().count() > ALT_MAX {
        return Err(ErrorApi::new(StatusCode::BAD_REQUEST, "La descripción de la foto es muy larga: máximo 150 caracteres"));
    }
    let v = moderacion::revisar(&alt, categoria);
    let frena = v.hallazgos.iter().find(|h| {
        (h.gravedad == Gravedad::Bloqueo && !matches!(h.motivo, Motivo::Largo | Motivo::SinConducta)) || h.motivo == Motivo::SenasFisicas
    });
    if let Some(h) = frena {
        return Err(ErrorApi::new(StatusCode::UNPROCESSABLE_ENTITY, format!("Ajusta la descripción de la foto. {}", h.consejo)));
    }
    Ok(v.texto_publico)
}

pub struct Procesada {
    pub foto: Vec<u8>,
    pub mini: Vec<u8>,
    pub ancho: u32,
    pub alto: u32,
}

fn jpeg(img: &RgbImage, calidad: u8) -> Result<Vec<u8>, ErrorApi> {
    let mut salida = Vec::new();
    img.write_with_encoder(JpegEncoder::new_with_quality(&mut salida, calidad))
        .map_err(|_| ErrorApi::new(StatusCode::INTERNAL_SERVER_ERROR, "No pudimos procesar la foto"))?;
    Ok(salida)
}

/// Verifica que sea una foto de verdad (JPEG o WebP), la endereza, la achica a
/// 1600 px y la vuelve a codificar desde los píxeles: no queda EXIF, GPS,
/// comentarios ni perfiles. También arma la miniatura.
pub fn procesar(bytes: &[u8]) -> Result<Procesada, ErrorApi> {
    let formato = image::guess_format(bytes).map_err(|_| no_es_foto())?;
    if !matches!(formato, ImageFormat::Jpeg | ImageFormat::WebP) {
        return Err(no_es_foto());
    }
    let mut lector = ImageReader::with_format(std::io::Cursor::new(bytes), formato);
    let mut limites = Limits::default();
    limites.max_image_width = Some(LADO_LEIDO_MAX);
    limites.max_image_height = Some(LADO_LEIDO_MAX);
    limites.max_alloc = Some(96 * 1024 * 1024);
    lector.limits(limites);
    let mut decodificador = lector.into_decoder().map_err(|_| no_es_foto())?;
    let orientacion = decodificador.orientation().ok();
    let mut img = DynamicImage::from_decoder(decodificador).map_err(|_| no_es_foto())?;
    if let Some(o) = orientacion {
        img.apply_orientation(o);
    }
    if img.width() < 32 || img.height() < 32 {
        return Err(ErrorApi::new(StatusCode::UNPROCESSABLE_ENTITY, "La foto es demasiado chica"));
    }
    let (largo, corto) = (img.width().max(img.height()), img.width().min(img.height()));
    if largo > LARGO_MAX || corto > CORTO_MAX {
        let (w, h) = if img.width() >= img.height() { (LARGO_MAX, CORTO_MAX) } else { (CORTO_MAX, LARGO_MAX) };
        img = img.resize(w, h, FilterType::Triangle);
    }
    let rgb = img.into_rgb8();
    let (ancho, alto) = rgb.dimensions();
    let escala = LADO_MINI as f64 / ancho.max(alto) as f64;
    let mini = if escala < 1.0 {
        let (w, h) = (((ancho as f64 * escala).round() as u32).max(1), ((alto as f64 * escala).round() as u32).max(1));
        image::imageops::thumbnail(&rgb, w, h)
    } else {
        rgb.clone()
    };
    let mut foto = jpeg(&rgb, 74)?;
    for calidad in [64, 54, 45] {
        if foto.len() <= PESO_BUSCADO {
            break;
        }
        foto = jpeg(&rgb, calidad)?;
    }
    Ok(Procesada { foto, mini: jpeg(&mini, 62)?, ancho, alto })
}

fn tope_bytes() -> u64 {
    static TOPE: LazyLock<u64> = LazyLock::new(|| std::env::var("SOSPECHOSO_FOTOS_TOPE_MB").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(TOPE_MB));
    TOPE.saturating_mul(1024 * 1024)
}

/// Lo que ocupan los archivos de la carpeta.
fn ocupado(dir: &Ruta) -> u64 {
    std::fs::read_dir(dir).map(|d| d.flatten().filter_map(|a| a.metadata().ok()).map(|m| m.len()).sum()).unwrap_or(0)
}

fn con_espacio(dir: &Ruta, nuevos: usize, tope: u64) -> Result<(), ErrorApi> {
    if ocupado(dir).saturating_add(nuevos as u64) <= tope {
        return Ok(());
    }
    tracing::error!("fotos: se llegó al tope de espacio; el aviso sale igual, sin foto");
    Err(ErrorApi::new(StatusCode::INSUFFICIENT_STORAGE, "Por ahora no caben más fotos. Tu aviso ya está publicado, sin la foto."))
}

fn guardar(dir: &Ruta, clave: &str, p: &Procesada) -> Result<(), ErrorApi> {
    let fallo = |e: std::io::Error| {
        tracing::error!("fotos: {e}");
        ErrorApi::new(StatusCode::INTERNAL_SERVER_ERROR, "No pudimos guardar la foto, intenta de nuevo")
    };
    std::fs::create_dir_all(dir).map_err(fallo)?;
    for (ruta, datos) in [(archivo(dir, clave), &p.foto), (archivo_mini(dir, clave), &p.mini)] {
        let temporal = ruta.with_extension("jpg.tmp");
        std::fs::write(&temporal, datos).map_err(fallo)?;
        std::fs::rename(&temporal, &ruta).map_err(fallo)?;
    }
    Ok(())
}

struct Nueva<'a> {
    incidente: i64,
    dispositivo: i64,
    clave: &'a str,
    alt: &'a str,
    ancho: u32,
    alto: u32,
    creado: i64,
}

fn registrar(c: &Connection, n: &Nueva) -> Result<(), ErrorApi> {
    transaccion(c, |c| {
        let hay: i64 = c.query_row("SELECT COUNT(*) FROM fotos WHERE incidente_id = ?1", [n.incidente], |r| r.get(0))?;
        if hay >= MAX_POR_AVISO {
            return Err(ErrorApi::new(StatusCode::CONFLICT, "Este aviso ya tiene 3 fotos, el máximo"));
        }
        c.execute(
            "INSERT INTO fotos(clave, incidente_id, dispositivo_id, alt, ancho, alto, creado) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![n.clave, n.incidente, n.dispositivo, n.alt, n.ancho, n.alto, n.creado],
        )?;
        Ok(())
    })
}

async fn subir(
    State(e): State<Estado>,
    Dispositivo(d): Dispositivo,
    Path(id): Path<i64>,
    Query(q): Query<Subida>,
    cuerpo: Bytes,
) -> Result<(StatusCode, Json<FotoPublica>), ErrorApi> {
    limitar(&LIMITE, clave_limite(&e, d))?;
    let t = ahora();
    let db = e.db.clone();
    let categoria = bloqueante(move || db.con(|c| permiso(c, id, d, t))).await??;
    let alt = revisar_alt(q.alt.as_deref().unwrap_or(""), categoria)?;
    let lista = {
        let _turno = PROCESANDO.acquire().await.map_err(|_| ErrorApi::new(StatusCode::SERVICE_UNAVAILABLE, "Intenta de nuevo"))?;
        bloqueante(move || procesar(&cuerpo)).await??
    };
    let mut bytes = [0u8; 16];
    rand::fill(&mut bytes);
    let clave = hex::encode(bytes);
    let foto = FotoPublica { id: clave, alt, ancho: lista.ancho, alto: lista.alto, creado: t, mia: true };
    let (db, f) = (e.db.clone(), foto.clone());
    bloqueante(move || -> Result<(), ErrorApi> {
        let dir = directorio();
        con_espacio(dir, lista.foto.len() + lista.mini.len(), tope_bytes())?;
        guardar(dir, &f.id, &lista)?;
        let nueva = Nueva { incidente: id, dispositivo: d, clave: &f.id, alt: &f.alt, ancho: f.ancho, alto: f.alto, creado: t };
        let r = db.con(|c| registrar(c, &nueva));
        if r.is_err() {
            borrar_archivos(dir, &f.id);
        }
        r
    })
    .await??;
    Ok((StatusCode::CREATED, Json(foto)))
}

// ---------- ver, listar y borrar ----------

#[derive(Deserialize)]
struct Tam {
    tam: Option<String>,
}

async fn ver(State(e): State<Estado>, Path(clave): Path<String>, Query(q): Query<Tam>) -> Result<Response, ErrorApi> {
    if !clave_valida(&clave) {
        return Err(no_existe());
    }
    let (db, c2) = (e.db.clone(), clave.clone());
    let visible = bloqueante(move || {
        db.con(|c| {
            c.query_row(
                "SELECT 1 FROM fotos f JOIN incidentes i ON i.id = f.incidente_id WHERE f.clave = ?1 AND i.revision = 0",
                [c2],
                |_| Ok(()),
            )
            .optional()
        })
    })
    .await??
    .is_some();
    if !visible {
        return Err(no_existe());
    }
    let dir = directorio();
    let ruta = if q.tam.as_deref() == Some("mini") { archivo_mini(dir, &clave) } else { archivo(dir, &clave) };
    let datos = tokio::fs::read(ruta).await.map_err(|_| no_existe())?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/jpeg"),
            // La clave nunca cambia de contenido; «private»: sin cachés compartidos.
            (header::CACHE_CONTROL, "private, max-age=86400, immutable"),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::CONTENT_DISPOSITION, "inline"),
        ],
        datos,
    )
        .into_response())
}

#[derive(Deserialize)]
struct Lista {
    incidentes: String,
}

/// Fotos de varios avisos de una vez: `?incidentes=1,2,3` (máximo 100).
async fn listar(State(e): State<Estado>, quien: Option<Dispositivo>, Query(q): Query<Lista>) -> Result<Json<BTreeMap<i64, Vec<FotoPublica>>>, ErrorApi> {
    let ids: Vec<i64> = q.incidentes.split(',').filter_map(|s| s.trim().parse().ok()).take(100).collect();
    if ids.is_empty() {
        return Ok(Json(BTreeMap::new()));
    }
    let quien = quien.map(|d| d.0);
    let db = e.db.clone();
    let filas = bloqueante(move || {
        db.con(|c| -> rusqlite::Result<Vec<(i64, FotoPublica)>> {
            let marcas = vec!["?"; ids.len()].join(",");
            let mut st = c.prepare(&format!(
                "SELECT f.incidente_id, f.clave, f.alt, f.ancho, f.alto, f.creado, f.dispositivo_id FROM fotos f
                 JOIN incidentes i ON i.id = f.incidente_id WHERE i.revision = 0 AND f.incidente_id IN ({marcas}) ORDER BY f.id"
            ))?;
            st.query_map(params_from_iter(ids.iter()), |r| {
                Ok((
                    r.get(0)?,
                    FotoPublica {
                        id: r.get(1)?,
                        alt: r.get(2)?,
                        ancho: r.get(3)?,
                        alto: r.get(4)?,
                        creado: r.get(5)?,
                        mia: Some(r.get::<_, i64>(6)?) == quien,
                    },
                ))
            })?
            .collect()
        })
    })
    .await??;
    let mut mapa: BTreeMap<i64, Vec<FotoPublica>> = BTreeMap::new();
    for (id, f) in filas {
        mapa.entry(id).or_default().push(f);
    }
    Ok(Json(mapa))
}

/// Quien subió la foto la puede borrar (por si se le pasó una cara).
async fn borrar(State(e): State<Estado>, Dispositivo(d): Dispositivo, Path(clave): Path<String>) -> Result<StatusCode, ErrorApi> {
    if !clave_valida(&clave) {
        return Err(no_existe());
    }
    let db = e.db.clone();
    bloqueante(move || -> Result<(), ErrorApi> {
        let n = db.con(|c| c.execute("DELETE FROM fotos WHERE clave = ?1 AND dispositivo_id = ?2", params![clave, d]))?;
        if n == 0 {
            return Err(no_existe());
        }
        borrar_archivos(directorio(), &clave);
        db.con(|c| c.execute("DELETE FROM fotos_por_borrar WHERE clave = ?1", [&clave]))?;
        Ok(())
    })
    .await??;
    Ok(StatusCode::NO_CONTENT)
}

// ---------- mantención ----------

fn columna<T: rusqlite::types::FromSql>(c: &Connection, sql: &str) -> rusqlite::Result<Vec<T>> {
    let mut st = c.prepare(sql)?;
    let filas = st.query_map([], |r| r.get::<_, T>(0))?;
    filas.collect()
}

/// Se llama cada minuto desde la mantención (bloqueante).
pub fn limpiar(db: &Db, t: i64) {
    if let Err(e) = limpiar_en(db, directorio(), t) {
        tracing::warn!("fotos: {e}");
    }
    if let Ok(mut l) = LIMITE.lock() {
        l.limpiar(ahora_f(), 3600.0);
    }
}

/// Vence las fotos de avisos cerrados hace más de un día o subidas hace más de
/// 30 días, borra del disco lo anotado en `fotos_por_borrar` y los archivos
/// huérfanos viejos. Devuelve cuántas fotos borró del disco.
pub fn limpiar_en(db: &Db, dir: &Ruta, t: i64) -> rusqlite::Result<usize> {
    let ids: Vec<i64> = db.con(|c| columna(c, "SELECT DISTINCT incidente_id FROM fotos"))?;
    let mut cerrados = Vec::new();
    for id in ids {
        if let Some(f) = db.incidente(id)?
            && !f.inc.estado(t).activo()
            && t - f.inc.actualizado > TRAS_CIERRE_SEG
        {
            cerrados.push(id);
        }
    }
    db.con(|c| -> rusqlite::Result<()> {
        c.execute("DELETE FROM fotos WHERE creado < ?1", [t - RETENCION_SEG])?;
        for id in &cerrados {
            c.execute("DELETE FROM fotos WHERE incidente_id = ?1", [id])?;
        }
        Ok(())
    })?;
    let por_borrar: Vec<String> = db.con(|c| columna(c, "SELECT clave FROM fotos_por_borrar"))?;
    for clave in &por_borrar {
        if clave_valida(clave) {
            borrar_archivos(dir, clave);
        }
        db.con(|c| c.execute("DELETE FROM fotos_por_borrar WHERE clave = ?1", [clave]))?;
    }
    if let Ok(entradas) = std::fs::read_dir(dir) {
        let vivas: HashSet<String> = db.con(|c| columna::<String>(c, "SELECT clave FROM fotos"))?.into_iter().collect();
        for entrada in entradas.flatten() {
            let nombre = entrada.file_name();
            let Some(clave) = nombre.to_str().and_then(clave_de_archivo) else { continue };
            let vieja = entrada
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|m| m.elapsed().ok())
                .is_some_and(|edad| edad.as_secs() > GRACIA_HUERFANOS_SEG);
            if !vivas.contains(clave) && vieja {
                let _ = std::fs::remove_file(entrada.path());
            }
        }
    }
    Ok(por_borrar.len())
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn solo_toca_sus_archivos() {
        let c = "0123456789abcdef0123456789abcdef";
        assert_eq!(clave_de_archivo(&format!("{c}.jpg")), Some(c));
        assert_eq!(clave_de_archivo(&format!("{c}-m.jpg")), Some(c));
        assert_eq!(clave_de_archivo(&format!("{c}.jpg.tmp")), Some(c));
        assert_eq!(clave_de_archivo("sospechoso.db"), None);
        assert_eq!(clave_de_archivo("../../etc/passwd.jpg"), None);
        assert!(!clave_valida("0123456789ABCDEF0123456789abcdef"));
    }

    #[test]
    fn las_fotos_no_llenan_el_disco() {
        let dir = std::env::temp_dir().join(format!("sosp-tope-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.jpg"), [0u8; 900]).unwrap();
        assert!(con_espacio(&dir, 100, 1000).is_ok());
        assert_eq!(con_espacio(&dir, 101, 1000).unwrap_err().into_response().status(), StatusCode::INSUFFICIENT_STORAGE);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(con_espacio(&dir, 1, 1000).is_ok());
    }

    #[test]
    fn descripcion_sin_senas_ni_datos() {
        assert!(revisar_alt("Reja doblada", Categoria::Robo).is_ok());
        assert!(revisar_alt("Un peruano moreno en la esquina", Categoria::Robo).is_err());
        assert_eq!(revisar_alt("  Poste   apagado  ", Categoria::Luminaria).unwrap(), "Poste apagado");
        assert!(revisar_alt(&"a".repeat(151), Categoria::Otro).is_err());
    }
}
