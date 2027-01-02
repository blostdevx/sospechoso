//! Afiche de mascota, borrador de denuncia, novedades de un aviso y datos abiertos.
//!
//! - Novedades: frases cortas bajo un aviso («Llegaron los bomberos»). Pasan
//!   por el mismo moderador que los avisos y se borran con el aviso.
//! - Mensajes de «La vi»: le llegan solo a quien avisó la mascota. Nadie ve el
//!   teléfono de nadie y se borran a los 30 días.
//! - Datos abiertos: conteos por semana, celda de ~1 km y familia, sin textos ni
//!   identificadores y sin filas con menos de 5 avisos (k-anonimato).
//!
//! El afiche y el borrador de denuncia se arman en el teléfono
//! (web/modulos/comunidad.js): no necesitan nada del servidor.

use crate::api::{Dispositivo, ErrorApi, EventoVivo, bloqueante, publico};
use crate::estado::{Estado, ahora};
use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use sospechoso_core::geo::Punto;
use sospechoso_core::incidente::{Estado as EstadoInc, Incidente};
use sospechoso_core::moderacion::{self, Gravedad, Motivo, Veredicto};
use sospechoso_core::{Categoria, Familia};
use std::collections::BTreeMap;

pub const NOVEDAD_MAX: usize = 140;
const NOVEDAD_MIN: usize = 3;
pub const MENSAJE_MAX: usize = 280;
const MENSAJE_MIN: usize = 8;
const DIA: i64 = 24 * 3600;
const SEMANA: i64 = 7 * DIA;
/// Los mensajes privados y el vínculo autor-novedad se olvidan a los 30 días.
const RETENCION: i64 = 30 * DIA;
/// Por dispositivo: 3 novedades cada 10 minutos y 20 al día.
const NOVEDADES_10_MIN: i64 = 3;
const NOVEDADES_DIA: i64 = 20;
const NOVEDADES_POR_AVISO: i64 = 50;
/// Por dispositivo: 3 mensajes por aviso cada hora y 10 al día.
const MENSAJES_HORA: i64 = 3;
const MENSAJES_DIA: i64 = 10;
/// Datos abiertos: una fila con menos avisos no se publica.
pub const K_MINIMO: u32 = 5;
pub const CELDA_DATOS_M: f64 = 1000.0;
const SEMANAS_PUBLICADAS: i64 = 26;

pub fn rutas() -> Router<Estado> {
    Router::new()
        .route("/incidentes/{id}/novedades", get(novedades).post(nueva_novedad))
        .route("/incidentes/{id}/mensajes", get(mensajes).post(nuevo_mensaje))
        .route("/comunidad/estaciones", get(estaciones))
        .route("/datos/semanas.json", get(datos_json))
        .route("/datos/semanas.csv", get(datos_csv))
}

pub fn esquema(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(
        "CREATE TABLE IF NOT EXISTS comunidad_novedades(
           id INTEGER PRIMARY KEY,
           incidente_id INTEGER NOT NULL REFERENCES incidentes(id) ON DELETE CASCADE,
           dispositivo_id INTEGER REFERENCES dispositivos(id) ON DELETE CASCADE,
           texto TEXT NOT NULL,
           de_quien_aviso INTEGER NOT NULL DEFAULT 0,
           creado INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS comunidad_novedades_inc ON comunidad_novedades(incidente_id, creado);
         CREATE INDEX IF NOT EXISTS comunidad_novedades_disp ON comunidad_novedades(dispositivo_id, creado);
         CREATE TABLE IF NOT EXISTS comunidad_mensajes(
           id INTEGER PRIMARY KEY,
           incidente_id INTEGER NOT NULL REFERENCES incidentes(id) ON DELETE CASCADE,
           dispositivo_id INTEGER REFERENCES dispositivos(id) ON DELETE CASCADE,
           texto TEXT NOT NULL,
           creado INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS comunidad_mensajes_inc ON comunidad_mensajes(incidente_id, creado);
         CREATE INDEX IF NOT EXISTS comunidad_mensajes_disp ON comunidad_mensajes(dispositivo_id, creado);",
    )
}

// ---------- errores ----------

#[derive(Debug)]
enum Rechazo {
    NoExiste,
    Cerrado,
    MuyRapido(&'static str),
    Lleno,
    Propio,
    SoloDuenio,
    Db(rusqlite::Error),
}

impl From<rusqlite::Error> for Rechazo {
    fn from(e: rusqlite::Error) -> Self {
        Rechazo::Db(e)
    }
}

impl From<Rechazo> for ErrorApi {
    fn from(r: Rechazo) -> Self {
        match r {
            Rechazo::NoExiste => ErrorApi::new(StatusCode::NOT_FOUND, "Este aviso ya no existe: los avisos se borran solos con el tiempo."),
            Rechazo::Cerrado => ErrorApi::new(StatusCode::CONFLICT, "Este aviso ya se cerró."),
            Rechazo::MuyRapido(m) => ErrorApi::new(StatusCode::TOO_MANY_REQUESTS, m),
            Rechazo::Lleno => ErrorApi::new(StatusCode::CONFLICT, "Este aviso ya tiene muchas novedades. Si pasa algo nuevo, publica otro aviso."),
            Rechazo::Propio => ErrorApi::new(StatusCode::CONFLICT, "Es tu propio aviso: los mensajes son para quien lo publicó."),
            Rechazo::SoloDuenio => ErrorApi::new(StatusCode::FORBIDDEN, "Solo quien publicó el aviso puede leer sus mensajes."),
            Rechazo::Db(e) => e.into(),
        }
    }
}

fn malo(m: &'static str) -> ErrorApi {
    ErrorApi::new(StatusCode::BAD_REQUEST, m)
}

/// 422 con el veredicto, igual que al publicar un aviso: la app explica qué ajustar.
fn bloqueado(mensaje: &str, v: &Veredicto) -> Response {
    (StatusCode::UNPROCESSABLE_ENTITY, Json(serde_json::json!({ "error": mensaje, "detalle": v }))).into_response()
}

// ---------- moderación ----------

/// Una novedad no describe el hecho otra vez (eso ya lo hizo el aviso): no se
/// le exige conducta ni el largo mínimo de un aviso, pero todo lo demás vale
/// igual (origen, piel, insultos, acusaciones, autotutela, rumores).
pub fn revisar_novedad(texto: &str, categoria: Categoria) -> Veredicto {
    sin_motivos(moderacion::revisar(texto, categoria), &[Motivo::Largo, Motivo::SinConducta])
}

/// Un mensaje privado a quien avisó: además puede llevar el teléfono de quien
/// escribe, si esa persona quiere que la llamen.
pub fn revisar_mensaje(texto: &str, categoria: Categoria) -> Veredicto {
    sin_motivos(moderacion::revisar(texto, categoria), &[Motivo::Largo, Motivo::SinConducta, Motivo::DatoPersonal])
}

fn sin_motivos(mut v: Veredicto, fuera: &[Motivo]) -> Veredicto {
    v.hallazgos.retain(|h| !fuera.contains(&h.motivo));
    v.permitido = !v.hallazgos.iter().any(|h| h.gravedad == Gravedad::Bloqueo);
    v
}

fn largo_entre(texto: &str, min: usize, max: usize) -> Result<(), ()> {
    let n = texto.chars().count();
    if (min..=max).contains(&n) { Ok(()) } else { Err(()) }
}

fn es_autor(c: &Connection, incidente: i64, dispositivo: i64) -> rusqlite::Result<bool> {
    Ok(c.query_row(
        "SELECT 1 FROM reportes WHERE incidente_id = ?1 AND dispositivo_id = ?2",
        params![incidente, dispositivo],
        |_| Ok(true),
    )
    .optional()?
    .unwrap_or(false))
}

fn contar(c: &Connection, sql: &str, p: impl rusqlite::Params) -> rusqlite::Result<i64> {
    c.query_row(sql, p, |r| r.get(0))
}

/// Minimización: a los 30 días se olvida quién escribió cada novedad y se
/// borran los mensajes privados.
fn olvidar(c: &Connection, t: i64) -> rusqlite::Result<()> {
    c.execute(
        "UPDATE comunidad_novedades SET dispositivo_id = NULL WHERE dispositivo_id IS NOT NULL AND creado < ?1",
        [t - RETENCION],
    )?;
    c.execute("DELETE FROM comunidad_mensajes WHERE creado < ?1", [t - RETENCION])?;
    Ok(())
}

// ---------- novedades ----------

#[derive(Debug, Serialize)]
struct Novedad {
    id: i64,
    texto: String,
    creado: i64,
    /// La escribió alguien que también avisó el hecho.
    de_quien_aviso: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    mia: bool,
}

#[derive(Serialize)]
struct Novedades {
    ahora: i64,
    activo: bool,
    novedades: Vec<Novedad>,
}

fn leer_novedades(c: &Connection, id: i64, quien: Option<i64>) -> rusqlite::Result<Vec<Novedad>> {
    let mut st = c.prepare_cached(
        "SELECT id, texto, creado, de_quien_aviso, dispositivo_id FROM comunidad_novedades
         WHERE incidente_id = ?1 ORDER BY creado, id LIMIT 200",
    )?;
    st.query_map([id], |r| {
        let autor: Option<i64> = r.get(4)?;
        Ok(Novedad {
            id: r.get(0)?,
            texto: r.get(1)?,
            creado: r.get(2)?,
            de_quien_aviso: r.get::<_, i64>(3)? != 0,
            mia: quien.is_some() && autor == quien,
        })
    })?
    .collect()
}

async fn novedades(State(e): State<Estado>, quien: Option<Dispositivo>, Path(id): Path<i64>) -> Result<Json<Novedades>, ErrorApi> {
    let db = e.db.clone();
    let quien = quien.map(|d| d.0);
    let t = ahora();
    let (fila, lista) = bloqueante(move || -> rusqlite::Result<_> {
        let Some(fila) = db.incidente(id)? else { return Ok((None, Vec::new())) };
        let lista = db.con(|c| leer_novedades(c, id, quien))?;
        Ok((Some(fila), lista))
    })
    .await??;
    let fila = fila.ok_or(Rechazo::NoExiste)?;
    Ok(Json(Novedades { ahora: t, activo: fila.inc.estado(t).activo(), novedades: lista }))
}

#[derive(Deserialize)]
struct Texto {
    texto: String,
}

fn guardar_novedad(c: &Connection, id: i64, d: i64, texto: &str, t: i64) -> Result<Novedad, Rechazo> {
    let tx = Transaction::new_unchecked(c, TransactionBehavior::Immediate)?;
    olvidar(&tx, t)?;
    let sql = "SELECT COUNT(*) FROM comunidad_novedades WHERE dispositivo_id = ?1 AND creado > ?2";
    if contar(&tx, sql, params![d, t - 600])? >= NOVEDADES_10_MIN || contar(&tx, sql, params![d, t - DIA])? >= NOVEDADES_DIA {
        return Err(Rechazo::MuyRapido("Ya publicaste varias novedades seguidas. Espera unos minutos."));
    }
    if contar(&tx, "SELECT COUNT(*) FROM comunidad_novedades WHERE incidente_id = ?1", [id])? >= NOVEDADES_POR_AVISO {
        return Err(Rechazo::Lleno);
    }
    let de_quien_aviso = es_autor(&tx, id, d)?;
    tx.execute(
        "INSERT INTO comunidad_novedades(incidente_id, dispositivo_id, texto, de_quien_aviso, creado) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![id, d, texto, de_quien_aviso, t],
    )?;
    let nueva = tx.last_insert_rowid();
    tx.commit()?;
    Ok(Novedad { id: nueva, texto: texto.to_string(), creado: t, de_quien_aviso, mia: true })
}

async fn nueva_novedad(State(e): State<Estado>, Dispositivo(d): Dispositivo, Path(id): Path<i64>, Json(b): Json<Texto>) -> Result<Response, ErrorApi> {
    let texto = b.texto.trim().to_string();
    largo_entre(&texto, NOVEDAD_MIN, NOVEDAD_MAX)
        .map_err(|_| malo("Una novedad va en una frase corta, de 3 a 140 caracteres. Por ejemplo: «Llegaron los bomberos»."))?;
    let db = e.db.clone();
    let fila = bloqueante(move || db.incidente(id)).await??.ok_or(Rechazo::NoExiste)?;
    let t = ahora();
    if !fila.inc.estado(t).activo() {
        return Err(Rechazo::Cerrado.into());
    }
    let v = revisar_novedad(&texto, fila.inc.categoria);
    if !v.permitido {
        return Ok(bloqueado("Hay que ajustar la novedad antes de publicarla", &v));
    }
    let publicado = v.texto_publico.clone();
    let db = e.db.clone();
    let novedad = bloqueante(move || db.con(|c| guardar_novedad(c, id, d, &publicado, t))).await??;
    // Los vecinos cercanos recargan su línea (la novedad no cambia el estado del aviso).
    let _ = e.eventos.send(EventoVivo { tipo: "actualizado", aviso: false, incidente: publico(&fila, t, None) });
    Ok((StatusCode::CREATED, Json(serde_json::json!({ "novedad": novedad, "veredicto": v }))).into_response())
}

// ---------- mensajes privados a quien avisó (mascotas) ----------

#[derive(Serialize)]
struct Mensaje {
    id: i64,
    texto: String,
    creado: i64,
}

fn guardar_mensaje(c: &Connection, id: i64, d: i64, texto: &str, t: i64) -> Result<(), Rechazo> {
    let tx = Transaction::new_unchecked(c, TransactionBehavior::Immediate)?;
    olvidar(&tx, t)?;
    if es_autor(&tx, id, d)? {
        return Err(Rechazo::Propio);
    }
    let del_aviso = contar(
        &tx,
        "SELECT COUNT(*) FROM comunidad_mensajes WHERE dispositivo_id = ?1 AND incidente_id = ?2 AND creado > ?3",
        params![d, id, t - 3600],
    )?;
    let del_dia = contar(&tx, "SELECT COUNT(*) FROM comunidad_mensajes WHERE dispositivo_id = ?1 AND creado > ?2", params![d, t - DIA])?;
    if del_aviso >= MENSAJES_HORA || del_dia >= MENSAJES_DIA {
        return Err(Rechazo::MuyRapido("Ya enviaste varios mensajes. Espera un rato antes de mandar otro."));
    }
    tx.execute(
        "INSERT INTO comunidad_mensajes(incidente_id, dispositivo_id, texto, creado) VALUES (?1, ?2, ?3, ?4)",
        params![id, d, texto, t],
    )?;
    tx.commit()?;
    Ok(())
}

async fn nuevo_mensaje(State(e): State<Estado>, Dispositivo(d): Dispositivo, Path(id): Path<i64>, Json(b): Json<Texto>) -> Result<Response, ErrorApi> {
    let texto = b.texto.trim().to_string();
    largo_entre(&texto, MENSAJE_MIN, MENSAJE_MAX).map_err(|_| malo("Cuéntalo en una o dos frases: dónde y cuándo la viste (hasta 280 caracteres)."))?;
    let db = e.db.clone();
    let fila = bloqueante(move || db.incidente(id)).await??.ok_or(Rechazo::NoExiste)?;
    if fila.inc.categoria.familia() != Familia::Mascotas {
        return Err(malo("Los mensajes privados son solo para avisos de mascotas."));
    }
    let t = ahora();
    if !fila.inc.estado(t).activo() {
        return Err(Rechazo::Cerrado.into());
    }
    let v = revisar_mensaje(&texto, fila.inc.categoria);
    if !v.permitido {
        return Ok(bloqueado("Hay que ajustar el mensaje antes de enviarlo", &v));
    }
    let db = e.db.clone();
    bloqueante(move || db.con(|c| guardar_mensaje(c, id, d, &texto, t))).await??;
    Ok((StatusCode::CREATED, Json(serde_json::json!({ "enviado": true }))).into_response())
}

fn leer_mensajes(c: &Connection, id: i64, d: i64, t: i64) -> Result<Vec<Mensaje>, Rechazo> {
    if !es_autor(c, id, d)? {
        return Err(Rechazo::SoloDuenio);
    }
    olvidar(c, t)?;
    let mut st = c.prepare_cached("SELECT id, texto, creado FROM comunidad_mensajes WHERE incidente_id = ?1 ORDER BY creado DESC, id DESC LIMIT 100")?;
    let lista = st
        .query_map([id], |r| Ok(Mensaje { id: r.get(0)?, texto: r.get(1)?, creado: r.get(2)? }))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(lista)
}

async fn mensajes(State(e): State<Estado>, Dispositivo(d): Dispositivo, Path(id): Path<i64>) -> Result<Json<serde_json::Value>, ErrorApi> {
    let db = e.db.clone();
    let t = ahora();
    let lista = bloqueante(move || -> Result<_, Rechazo> {
        db.incidente(id)?.ok_or(Rechazo::NoExiste)?;
        db.con(|c| leer_mensajes(c, id, d, t))
    })
    .await??;
    Ok(Json(serde_json::json!({ "mensajes": lista })))
}

// ---------- resumen para las estaciones de la línea ----------

#[derive(Deserialize)]
struct Ids {
    ids: String,
}

#[derive(Serialize)]
struct Ultima {
    texto: String,
    creado: i64,
}

#[derive(Serialize)]
struct ResumenEstacion {
    id: i64,
    novedades: u32,
    ultima: Option<Ultima>,
    /// Solo para quien avisó: mensajes privados recibidos.
    #[serde(skip_serializing_if = "Option::is_none")]
    mensajes: Option<u32>,
}

async fn estaciones(State(e): State<Estado>, quien: Option<Dispositivo>, Query(q): Query<Ids>) -> Result<Json<Vec<ResumenEstacion>>, ErrorApi> {
    let mut ids: Vec<i64> = q.ids.split(',').filter_map(|s| s.trim().parse().ok()).collect();
    ids.sort_unstable();
    ids.dedup();
    if ids.len() > 60 {
        return Err(malo("Máximo 60 avisos por consulta."));
    }
    let quien = quien.map(|d| d.0);
    let db = e.db.clone();
    let lista = bloqueante(move || {
        db.con(|c| -> rusqlite::Result<Vec<ResumenEstacion>> {
            ids.into_iter()
                .map(|id| {
                    let novedades = contar(c, "SELECT COUNT(*) FROM comunidad_novedades WHERE incidente_id = ?1", [id])? as u32;
                    let ultima = c
                        .query_row(
                            "SELECT texto, creado FROM comunidad_novedades WHERE incidente_id = ?1 ORDER BY creado DESC, id DESC LIMIT 1",
                            [id],
                            |r| Ok(Ultima { texto: r.get(0)?, creado: r.get(1)? }),
                        )
                        .optional()?;
                    let mensajes = match quien {
                        Some(d) if es_autor(c, id, d)? => {
                            Some(contar(c, "SELECT COUNT(*) FROM comunidad_mensajes WHERE incidente_id = ?1", [id])? as u32)
                        }
                        _ => None,
                    };
                    Ok(ResumenEstacion { id, novedades, ultima, mensajes })
                })
                .collect()
        })
    })
    .await??;
    Ok(Json(lista))
}

// ---------- datos abiertos ----------

/// Una fila publicable: cuántos avisos hubo en una celda, semana y familia.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FilaDatos {
    /// Semana ISO 8601 en UTC, por ejemplo 2026-W51.
    pub semana: String,
    /// Lunes en que empieza la semana (AAAA-MM-DD).
    pub inicio: String,
    /// Centro de la celda de ~1 km.
    pub lat: f64,
    pub lon: f64,
    pub familia: Familia,
    pub avisos: u32,
}

const FAMILIAS: [Familia; 5] = [Familia::Delito, Familia::Emergencia, Familia::Convivencia, Familia::Mascotas, Familia::Barrio];

fn familia_clave(f: Familia) -> &'static str {
    match f {
        Familia::Delito => "delito",
        Familia::Emergencia => "emergencia",
        Familia::Convivencia => "convivencia",
        Familia::Mascotas => "mascotas",
        Familia::Barrio => "barrio",
    }
}

/// Días desde 1970-01-01 a fecha civil (algoritmo de Howard Hinnant).
fn fecha(dias: i64) -> (i64, i64, i64) {
    let z = dias + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn dias_desde(a: i64, m: i64, d: i64) -> i64 {
    let a = if m <= 2 { a - 1 } else { a };
    let era = a.div_euclid(400);
    let yoe = a - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// Lunes 00:00 UTC de la semana de `t`.
pub fn lunes(t: i64) -> i64 {
    let dias = t.div_euclid(DIA);
    (dias - (dias + 3).rem_euclid(7)) * DIA
}

/// Semana ISO 8601 de `t` (UTC): «2026-W51».
pub fn semana_iso(t: i64) -> String {
    let jueves = lunes(t).div_euclid(DIA) + 3;
    let (a, _, _) = fecha(jueves);
    format!("{a}-W{:02}", (jueves - dias_desde(a, 1, 1)) / 7 + 1)
}

fn fecha_iso(t: i64) -> String {
    let (a, m, d) = fecha(t.div_euclid(DIA));
    format!("{a:04}-{m:02}-{d:02}")
}

/// Conteos de las últimas 26 semanas completas (la semana en curso no se
/// publica). Las falsas alarmas no cuentan. Filas con menos de K_MINIMO
/// avisos se suprimen enteras.
pub fn conteos(c: &Connection, ahora: i64) -> rusqlite::Result<Vec<FilaDatos>> {
    let hasta = lunes(ahora);
    let desde = hasta - SEMANAS_PUBLICADAS * SEMANA;
    let mut st = c.prepare_cached(
        "SELECT id, categoria, lat, lon, creado, actualizado, reporteros, confirmaciones, desmentidos, resuelto, peso, favor, contra, firmes_favor, firmes_contra
         FROM incidentes WHERE creado >= ?1 AND creado < ?2",
    )?;
    let filas = st.query_map(params![desde, hasta], |r| {
        let clave: String = r.get(1)?;
        Ok(Incidente {
            id: r.get(0)?,
            categoria: Categoria::desde_clave(&clave).unwrap_or(Categoria::Otro),
            centro: Punto { lat: r.get(2)?, lon: r.get(3)? },
            creado: r.get(4)?,
            actualizado: r.get(5)?,
            reporteros: r.get(6)?,
            confirmaciones: r.get(7)?,
            desmentidos: r.get(8)?,
            resuelto: r.get::<_, i64>(9)? != 0,
            peso: r.get(10)?,
            favor: r.get(11)?,
            contra: r.get(12)?,
            firmes_favor: r.get(13)?,
            firmes_contra: r.get(14)?,
        })
    })?;
    // (lunes, fila, columna, familia) -> (avisos, centro de la celda)
    let mut grupos: BTreeMap<(i64, i64, i64, usize), (u32, Punto)> = BTreeMap::new();
    for inc in filas {
        let inc = inc?;
        if inc.estado(ahora) == EstadoInc::Descartado {
            continue;
        }
        let (fila, col) = inc.centro.celda(CELDA_DATOS_M);
        let fam = FAMILIAS.iter().position(|f| *f == inc.categoria.familia()).unwrap_or(4);
        grupos
            .entry((lunes(inc.creado), fila, col, fam))
            .or_insert((0, inc.centro.difuminar(CELDA_DATOS_M)))
            .0 += 1;
    }
    Ok(grupos
        .into_iter()
        .filter(|(_, (n, _))| *n >= K_MINIMO)
        .map(|((l, _, _, fam), (n, p))| FilaDatos {
            semana: semana_iso(l),
            inicio: fecha_iso(l),
            lat: (p.lat * 1e4).round() / 1e4,
            lon: (p.lon * 1e4).round() / 1e4,
            familia: FAMILIAS[fam],
            avisos: n,
        })
        .collect())
}

async fn leer_datos(e: &Estado) -> Result<(i64, Vec<FilaDatos>), ErrorApi> {
    let db = e.db.clone();
    let t = ahora();
    let filas = bloqueante(move || db.con(|c| conteos(c, t))).await??;
    Ok((t, filas))
}

const CACHE_DATOS: (header::HeaderName, &str) = (header::CACHE_CONTROL, "public, max-age=3600");

async fn datos_json(State(e): State<Estado>) -> Result<Response, ErrorApi> {
    let (t, filas) = leer_datos(&e).await?;
    let cuerpo = serde_json::json!({
        "titulo": "Avisos por semana, celda de ~1 km y familia",
        "advertencia": "Muestra dónde se avisa, no dónde es más peligroso: más avisos suele significar más vecinos usando la app.",
        "fuente": "SOSpechoso",
        "licencia": { "propuesta": "CC-BY-4.0", "estado": "por confirmar" },
        "generado": fecha_iso(t),
        "zona_horaria": "UTC",
        "celda_m": CELDA_DATOS_M,
        "minimo_por_fila": K_MINIMO,
        "semanas": SEMANAS_PUBLICADAS,
        "incluye": "Avisos creados en semanas completas; no cuenta los marcados como falsa alarma.",
        "filas": filas,
    });
    Ok(([CACHE_DATOS], Json(cuerpo)).into_response())
}

pub fn csv(filas: &[FilaDatos]) -> String {
    let mut s = String::from("semana,inicio,lat,lon,familia,avisos\n");
    for f in filas {
        s.push_str(&format!("{},{},{:.4},{:.4},{},{}\n", f.semana, f.inicio, f.lat, f.lon, familia_clave(f.familia), f.avisos));
    }
    s
}

async fn datos_csv(State(e): State<Estado>) -> Result<Response, ErrorApi> {
    let (_, filas) = leer_datos(&e).await?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/csv; charset=utf-8"),
            (header::CONTENT_DISPOSITION, "inline; filename=\"sospechoso-semanas.csv\""),
            CACHE_DATOS,
        ],
        csv(&filas),
    )
        .into_response())
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::db::Db;

    #[test]
    fn semanas_iso_conocidas() {
        let t = |a, m, d| dias_desde(a, m, d) * DIA + 15 * 3600;
        assert_eq!(semana_iso(t(2026, 12, 19)), "2026-W51");
        assert_eq!(fecha_iso(lunes(t(2026, 12, 19))), "2026-12-14");
        assert_eq!(semana_iso(t(2021, 1, 3)), "2020-W53");
        assert_eq!(semana_iso(t(2024, 12, 30)), "2025-W01");
        assert_eq!(semana_iso(t(2026, 1, 1)), "2026-W01");
        assert_eq!(fecha_iso(0), "1970-01-01");
        assert_eq!(fecha(dias_desde(2000, 2, 29)), (2000, 2, 29));
    }

    #[test]
    fn novedad_corta_pasa_pero_el_perfilamiento_no() {
        assert!(revisar_novedad("Ya pasó", Categoria::ConductaRara).permitido);
        assert!(revisar_novedad("Llegó Carabineros", Categoria::ConductaRara).permitido);
        assert!(!revisar_novedad("Era un venezolano", Categoria::Robo).permitido);
        let m = revisar_mensaje("La vi en la plaza, llámame al +56 9 1234 5678", Categoria::MascotaPerdida);
        assert!(m.permitido && m.hallazgos.is_empty(), "{m:?}");
    }

    fn insertar(db: &Db, cat: &str, p: Punto, creado: i64, desmentidos: u32) {
        db.con(|c| {
            c.execute(
                "INSERT INTO incidentes(categoria, lat, lon, creado, actualizado, texto, desmentidos, contra, firmes_contra) VALUES (?1, ?2, ?3, ?4, ?4, 'x', ?5, ?5, ?5)",
                params![cat, p.lat, p.lon, creado, desmentidos],
            )
        })
        .unwrap();
    }

    #[test]
    fn datos_suprimen_filas_chicas_y_falsas_alarmas() {
        let db = Db::en_memoria();
        let ahora = dias_desde(2026, 12, 19) * DIA;
        let semana_pasada = lunes(ahora) - SEMANA + DIA;
        let centro = Punto { lat: -33.4378, lon: -70.6505 }.difuminar(100.0);
        for _ in 0..5 {
            insertar(&db, "robo", centro, semana_pasada, 0);
        }
        // Mismo lugar, otra familia: solo 4, no se publica.
        for _ in 0..4 {
            insertar(&db, "luminaria", centro, semana_pasada, 0);
        }
        // Falsas alarmas no cuentan, aunque sean muchas.
        for _ in 0..6 {
            insertar(&db, "incendio", centro, semana_pasada, 9);
        }
        // La semana en curso todavía no se publica.
        for _ in 0..6 {
            insertar(&db, "robo", centro, ahora - 3600, 0);
        }
        let filas = db.con(|c| conteos(c, ahora)).unwrap();
        assert_eq!(filas.len(), 1, "{filas:?}");
        let f = &filas[0];
        assert_eq!((f.familia, f.avisos, f.semana.as_str(), f.inicio.as_str()), (Familia::Delito, 5, "2026-W50", "2026-12-07"));
        assert!(f.lat != centro.lat && (f.lat - centro.lat).abs() < 0.01, "la celda es de 1 km, no la del aviso");
        let texto = csv(&filas);
        assert_eq!(texto.lines().count(), 2);
        assert!(texto.starts_with("semana,inicio,lat,lon,familia,avisos\n2026-W50,2026-12-07,"));
        assert!(texto.trim_end().ends_with(",delito,5"));
    }
}
