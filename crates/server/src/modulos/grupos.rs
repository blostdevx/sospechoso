//! Grupos de vecinos: código de invitación, sirena del grupo y anuncios de la junta.
//!
//! - Cada grupo tiene un código de 8 caracteres sin letras que se confunden
//!   (sin 0, O, 1, I ni L) que vence a los 7 días. Al unirse, cada vecino elige
//!   un alias que vale solo para ese grupo: nunca se pide nombre ni teléfono.
//! - La sirena avisa al instante por un flujo SSE propio de cada dispositivo.
//!   EventSource no manda cabeceras, así que el token permanente nunca va en la
//!   URL: el cliente pide con POST un ticket de un solo uso que vence en 60 s y
//!   abre el flujo con él.
//! - «Borrar mis datos» saca al dispositivo de todos sus grupos (clave foránea
//!   en cascada). Un disparador pasa la administración al miembro más antiguo,
//!   o borra el grupo si quedó vacío.
//! - Permisos: todas las rutas preguntan a `puede` (o a `exigir`, que lo usa)
//!   con una `Accion`. Hoy la regla es «administra sí o no»; para usar los
//!   cargos de la comunidad basta con cambiar `puede`.

use crate::api::{Dispositivo, ErrorApi, bloqueante, limitar};
use crate::estado::{Estado, ahora, ahora_f};
use crate::identidad::sesion::IpLimite;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Extension, Json, Router};
use futures_util::Stream;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sospechoso_core::Categoria;
use sospechoso_core::limitador::{Cubeta, Limitador};
use sospechoso_core::moderacion::{self, Motivo, Veredicto};
use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::broadcast;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;

// ---------- reglas ----------

/// Sin 0, O, 1, I ni L: se dictan por teléfono sin confusiones.
const ALFABETO: &[u8; 31] = b"23456789ABCDEFGHJKMNPQRSTUVWXYZ";
pub const LARGO_CODIGO: usize = 8;
pub const VIGENCIA_CODIGO: i64 = 7 * 24 * 3600;
pub const MAX_MIEMBROS: i64 = 200;
pub const MAX_GRUPOS: i64 = 10;
pub const VIGENCIA_TICKET: i64 = 60;
/// Una alerta se muestra como activa durante media hora o hasta que avisan calma.
const ALERTA_VIGENTE: i64 = 30 * 60;
/// Dos sirenas seguidas del mismo vecino en el mismo grupo cuentan como una.
const SIRENA_REPETIDA: i64 = 60;
const SIRENAS_POR_HORA: i64 = 5;
/// La prueba con todo el grupo se puede hacer una vez al mes.
pub const PRUEBA_CADA: i64 = 30 * 24 * 3600;
const PRUEBAS_SOLO_TU_POR_DIA: i64 = 3;
const RETENCION_SIRENAS: i64 = 30 * 24 * 3600;
const RETENCION_ANUNCIOS: i64 = 90 * 24 * 3600;
const ANUNCIOS_VISIBLES: i64 = 30;

const ESQUEMA: &str = "
CREATE TABLE IF NOT EXISTS grupos(
  id INTEGER PRIMARY KEY,
  nombre TEXT NOT NULL,
  codigo TEXT NOT NULL UNIQUE,
  codigo_vence INTEGER NOT NULL,
  creado INTEGER NOT NULL,
  ultima_prueba INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS grupo_miembros(
  id INTEGER PRIMARY KEY,
  grupo_id INTEGER NOT NULL REFERENCES grupos(id) ON DELETE CASCADE,
  dispositivo_id INTEGER NOT NULL REFERENCES dispositivos(id) ON DELETE CASCADE,
  alias TEXT NOT NULL,
  admin INTEGER NOT NULL DEFAULT 0,
  unido INTEGER NOT NULL,
  UNIQUE(grupo_id, dispositivo_id)
);
CREATE UNIQUE INDEX IF NOT EXISTS grupo_miembros_alias ON grupo_miembros(grupo_id, alias COLLATE NOCASE);
CREATE INDEX IF NOT EXISTS grupo_miembros_dispositivo ON grupo_miembros(dispositivo_id);
CREATE TABLE IF NOT EXISTS grupo_anuncios(
  id INTEGER PRIMARY KEY,
  grupo_id INTEGER NOT NULL REFERENCES grupos(id) ON DELETE CASCADE,
  autor_id INTEGER NOT NULL REFERENCES dispositivos(id) ON DELETE CASCADE,
  autor_alias TEXT NOT NULL,
  texto TEXT NOT NULL,
  creado INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS grupo_anuncios_grupo ON grupo_anuncios(grupo_id, creado);
CREATE TABLE IF NOT EXISTS grupo_sirenas(
  id INTEGER PRIMARY KEY,
  grupo_id INTEGER NOT NULL REFERENCES grupos(id) ON DELETE CASCADE,
  dispositivo_id INTEGER NOT NULL REFERENCES dispositivos(id) ON DELETE CASCADE,
  alias TEXT NOT NULL,
  prueba INTEGER NOT NULL DEFAULT 0,
  solo_tu INTEGER NOT NULL DEFAULT 0,
  creado INTEGER NOT NULL,
  calma INTEGER
);
CREATE INDEX IF NOT EXISTS grupo_sirenas_grupo ON grupo_sirenas(grupo_id, creado);
CREATE INDEX IF NOT EXISTS grupo_sirenas_dispositivo ON grupo_sirenas(dispositivo_id, creado);
CREATE TABLE IF NOT EXISTS grupo_tickets(
  hash TEXT PRIMARY KEY,
  dispositivo_id INTEGER NOT NULL REFERENCES dispositivos(id) ON DELETE CASCADE,
  vence INTEGER NOT NULL
);
-- Corre también cuando la salida viene en cascada desde «Borrar mis datos».
CREATE TRIGGER IF NOT EXISTS grupo_miembros_salida AFTER DELETE ON grupo_miembros BEGIN
  DELETE FROM grupos WHERE id = OLD.grupo_id
    AND NOT EXISTS (SELECT 1 FROM grupo_miembros WHERE grupo_id = OLD.grupo_id);
  UPDATE grupo_miembros SET admin = 1
   WHERE id = (SELECT id FROM grupo_miembros WHERE grupo_id = OLD.grupo_id ORDER BY unido, id LIMIT 1)
     AND NOT EXISTS (SELECT 1 FROM grupo_miembros WHERE grupo_id = OLD.grupo_id AND admin = 1);
END;
";

pub fn esquema(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(ESQUEMA)
}

pub fn rutas() -> Router<Estado> {
    Router::new()
        .route("/grupos", get(listar).post(crear))
        .route("/grupos/unirse", post(unirse))
        .route("/grupos/invitacion/{codigo}", get(invitacion))
        .route("/grupos/vivo/ticket", post(ticket))
        .route("/grupos/vivo", get(vivo))
        .route("/grupos/{id}", get(ver))
        .route("/grupos/{id}/yo", delete(salir))
        .route("/grupos/{id}/miembros/{miembro}", delete(sacar))
        .route("/grupos/{id}/codigo", post(rotar_codigo))
        .route("/grupos/{id}/admin", post(traspasar))
        .route("/grupos/{id}/sirena", post(sirena))
        .route("/grupos/{id}/sirena/{sirena}/calma", post(calma))
        .route("/grupos/{id}/anuncios", post(anunciar))
        .route("/grupos/{id}/anuncios/{anuncio}", delete(borrar_anuncio))
        .layer(Extension(Arc::new(Bus::nuevo())))
}

// ---------- errores ----------

/// Error de la API o texto que el moderador no dejó pasar (422 con detalle).
pub enum Fallo {
    Api(ErrorApi),
    Moderado(Veredicto),
}

impl Fallo {
    fn new(estado: StatusCode, mensaje: impl Into<String>) -> Self {
        Fallo::Api(ErrorApi::new(estado, mensaje))
    }
}

impl From<ErrorApi> for Fallo {
    fn from(e: ErrorApi) -> Self {
        Fallo::Api(e)
    }
}

impl From<rusqlite::Error> for Fallo {
    fn from(e: rusqlite::Error) -> Self {
        Fallo::Api(e.into())
    }
}

impl IntoResponse for Fallo {
    fn into_response(self) -> Response {
        match self {
            Fallo::Api(e) => e.into_response(),
            Fallo::Moderado(v) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(json!({ "error": "Hay que ajustar el texto antes de publicar", "detalle": v })),
            )
                .into_response(),
        }
    }
}

fn no_miembro() -> Fallo {
    Fallo::new(StatusCode::NOT_FOUND, "No eres parte de este grupo o el grupo ya no existe.")
}

// ---------- permisos ----------

/// Lo que se hace dentro de un grupo y depende de quién eres en él.
///
/// Es el único punto de entrada de los permisos de grupos: las rutas llaman a
/// [`exigir`] y lo que se muestra en la web sale de [`puede`]. Hoy decide
/// «administra sí o no». Cuando esté la matriz de permisos por cargo
/// (presidente, secretario, delegado de calle…), se reemplaza el cuerpo de
/// [`puede`] y las rutas no cambian.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Accion {
    /// Activar la sirena del grupo.
    PedirAyuda,
    /// Avisar que ya pasó una alerta que activó otro vecino.
    CalmarAjena,
    /// Probar la sirena con todo el grupo (una vez al mes).
    ProbarConElGrupo,
    /// Ver y compartir el código de invitación.
    Invitar,
    /// Cambiar el código: el anterior deja de servir.
    CambiarCodigo,
    /// Sacar a un vecino del grupo.
    Sacar,
    /// Pasar la administración a otro vecino.
    Traspasar,
    /// Publicar en el diario mural.
    Publicar,
    /// Quitar un anuncio del diario mural.
    QuitarAnuncio,
}

impl Accion {
    const TODAS: [Accion; 9] = [
        Accion::PedirAyuda,
        Accion::CalmarAjena,
        Accion::ProbarConElGrupo,
        Accion::Invitar,
        Accion::CambiarCodigo,
        Accion::Sacar,
        Accion::Traspasar,
        Accion::Publicar,
        Accion::QuitarAnuncio,
    ];

    /// Nombre estable que recibe la web en `yo.puede`.
    fn nombre(self) -> &'static str {
        match self {
            Accion::PedirAyuda => "pedir_ayuda",
            Accion::CalmarAjena => "calmar_ajena",
            Accion::ProbarConElGrupo => "probar_con_el_grupo",
            Accion::Invitar => "invitar",
            Accion::CambiarCodigo => "cambiar_codigo",
            Accion::Sacar => "sacar",
            Accion::Traspasar => "traspasar",
            Accion::Publicar => "publicar",
            Accion::QuitarAnuncio => "quitar_anuncio",
        }
    }

    fn negado(self) -> &'static str {
        match self {
            Accion::PedirAyuda => "No puedes activar la sirena de este grupo. Si hay peligro, llama al 133.",
            Accion::CalmarAjena => "Solo quien pidió ayuda o quien administra puede avisar que ya pasó.",
            Accion::ProbarConElGrupo => "Solo quien administra puede probar la sirena con todo el grupo.",
            Accion::Invitar => "Solo quien administra el grupo puede ver el código de invitación.",
            Accion::CambiarCodigo => "Solo quien administra el grupo puede cambiar el código.",
            Accion::Sacar => "Solo quien administra el grupo puede sacar a un vecino.",
            Accion::Traspasar => "Solo quien administra el grupo puede pasar la administración.",
            Accion::Publicar => "Solo quien administra el grupo puede publicar en el diario mural.",
            Accion::QuitarAnuncio => "Solo quien administra el grupo puede quitar anuncios.",
        }
    }
}

/// La regla de permisos de grupos. Sin comodín a propósito: una acción nueva
/// obliga a decidir quién la puede hacer.
fn puede(yo: &Yo, accion: Accion) -> bool {
    // Matriz única de cargos: crate::identidad::roles (MATRIZ_CARGOS).
    use crate::identidad::Permiso as P;
    yo.cargo.puede(match accion {
        Accion::PedirAyuda => P::PedirAyuda,
        Accion::CalmarAjena => P::CalmarAlertaAjena,
        Accion::ProbarConElGrupo => P::ProbarSirena,
        Accion::Invitar => P::InvitarVecinos,
        Accion::CambiarCodigo => P::CambiarCodigo,
        Accion::Sacar => P::GestionarMiembros,
        Accion::Traspasar => P::TraspasarPresidencia,
        Accion::Publicar => P::Anunciar,
        Accion::QuitarAnuncio => P::QuitarAnuncios,
    })
}

/// Lo sensible (sacar, traspasar, cambiar el código): si el teléfono está ligado
/// a una cuenta, pide haberla confirmado hace menos de 5 minutos (step-up).
fn exigir_paso(c: &Connection, d: i64, paso: Option<&crate::identidad::StepUp>) -> Result<(), Fallo> {
    if crate::identidad::cuenta_de_dispositivo(c, d)?.is_some() && !crate::identidad::junta::paso_valido(c, d, paso)? {
        return Err(Fallo::new(StatusCode::FORBIDDEN, "Confirma que eres tú en «Tu cuenta» (passkey o código) y vuelve a intentarlo."));
    }
    Ok(())
}

/// Lo que esta persona puede hacer, para que la web muestre solo eso.
fn permisos(yo: &Yo) -> Vec<&'static str> {
    Accion::TODAS.into_iter().filter(|&a| puede(yo, a)).map(Accion::nombre).collect()
}

/// Exige ser parte del grupo y tener permiso para la acción (404 o 403 si no).
fn exigir(c: &Connection, grupo: i64, d: i64, accion: Accion) -> Result<Yo, Fallo> {
    let yo = yo_en(c, grupo, d)?;
    if puede(&yo, accion) { Ok(yo) } else { Err(Fallo::new(StatusCode::FORBIDDEN, accion.negado())) }
}

// ---------- canal en vivo y límites (uno por app) ----------

#[derive(Clone)]
struct Mensaje {
    tipo: &'static str,
    para: Arc<HashSet<i64>>,
    datos: Arc<str>,
}

struct Limites {
    crear: Mutex<Limitador<i64>>,
    unirse: Mutex<Limitador<i64>>,
    tickets: Mutex<Limitador<i64>>,
    anuncios: Mutex<Limitador<i64>>,
    gestion: Mutex<Limitador<i64>>,
}

pub struct Bus {
    tx: broadcast::Sender<Mensaje>,
    conectados: Mutex<HashMap<i64, u32>>,
    limites: Limites,
    llamadas: AtomicU32,
}

impl Bus {
    fn nuevo() -> Bus {
        let cubeta = |capacidad: f64, cada_seg: f64| Mutex::new(Limitador::new(Cubeta { capacidad, por_segundo: 1.0 / cada_seg }));
        Bus {
            tx: broadcast::channel(256).0,
            conectados: Mutex::new(HashMap::new()),
            limites: Limites {
                crear: cubeta(5.0, 600.0),
                unirse: cubeta(10.0, 60.0),
                tickets: cubeta(30.0, 10.0),
                anuncios: cubeta(10.0, 300.0),
                gestion: cubeta(30.0, 10.0),
            },
            llamadas: AtomicU32::new(0),
        }
    }

    fn limitar(&self, l: &Mutex<Limitador<i64>>, d: i64) -> Result<(), Fallo> {
        if self.llamadas.fetch_add(1, Ordering::Relaxed) % 512 == 511 {
            let t = ahora_f();
            let ls = &self.limites;
            for l in [&ls.crear, &ls.unirse, &ls.tickets, &ls.anuncios, &ls.gestion] {
                if let Ok(mut l) = l.lock() {
                    l.limpiar(t, 3600.0);
                }
            }
        }
        Ok(limitar(l, d)?)
    }

    fn enviar(&self, tipo: &'static str, para: HashSet<i64>, datos: &Value) {
        if para.is_empty() {
            return;
        }
        let datos: Arc<str> = datos.to_string().into();
        let _ = self.tx.send(Mensaje { tipo, para: Arc::new(para), datos });
    }

    /// Cuántos de los destinatarios tienen el flujo abierto ahora.
    fn en_linea(&self, para: &HashSet<i64>) -> usize {
        self.conectados.lock().map(|m| para.iter().filter(|d| m.get(d).is_some_and(|n| *n > 0)).count()).unwrap_or(0)
    }
}

/// Mientras vive, cuenta al dispositivo como conectado.
struct Conexion {
    bus: Arc<Bus>,
    dispositivo: i64,
}

impl Conexion {
    fn abrir(bus: Arc<Bus>, dispositivo: i64) -> Conexion {
        if let Ok(mut m) = bus.conectados.lock() {
            *m.entry(dispositivo).or_insert(0) += 1;
        }
        Conexion { bus, dispositivo }
    }
}

impl Drop for Conexion {
    fn drop(&mut self) {
        if let Ok(mut m) = self.bus.conectados.lock()
            && let Some(n) = m.get_mut(&self.dispositivo)
        {
            *n = n.saturating_sub(1);
            if *n == 0 {
                m.remove(&self.dispositivo);
            }
        }
    }
}

// ---------- utilidades ----------

fn hash(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))
}

fn nuevo_codigo() -> String {
    let mut codigo = String::with_capacity(LARGO_CODIGO);
    while codigo.len() < LARGO_CODIGO {
        let mut bytes = [0u8; 16];
        rand::fill(&mut bytes);
        // Se descartan 248..=255 para que cada carácter salga con la misma probabilidad.
        for b in bytes.into_iter().filter(|b| (*b as usize) < ALFABETO.len() * 8) {
            if codigo.len() == LARGO_CODIGO {
                break;
            }
            codigo.push(ALFABETO[b as usize % ALFABETO.len()] as char);
        }
    }
    codigo
}

/// Acepta minúsculas, espacios y guiones ("k7mp-3qxa"). None si no puede ser un código.
pub fn normalizar_codigo(s: &str) -> Option<String> {
    let limpio: String = s.chars().filter(|c| c.is_ascii_alphanumeric()).map(|c| c.to_ascii_uppercase()).collect();
    (limpio.len() == LARGO_CODIGO && limpio.bytes().all(|b| ALFABETO.contains(&b))).then_some(limpio)
}

/// Sin espacios de más ni caracteres de control.
fn limpiar(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ").chars().filter(|c| !c.is_control()).collect()
}

/// Nombre de grupo o alias: largo razonable, sin insultos, prejuicios ni datos personales.
fn validar_nombre(texto: &str, que: &str, min: usize, max: usize) -> Result<String, Fallo> {
    let limpio = limpiar(texto);
    let largo = limpio.chars().count();
    if largo < min || largo > max {
        return Err(Fallo::new(StatusCode::BAD_REQUEST, format!("El {que} debe tener entre {min} y {max} caracteres.")));
    }
    let v = moderacion::revisar(&limpio, Categoria::Otro);
    let problema = v.hallazgos.iter().find(|h| {
        !matches!(h.motivo, Motivo::Largo | Motivo::Rumor | Motivo::SinConducta | Motivo::SenasFisicas | Motivo::Acusacion)
    });
    match problema {
        Some(h) if h.motivo == Motivo::DatoPersonal => Err(Fallo::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            format!("El {que} no puede llevar teléfonos, RUT, correos ni patentes."),
        )),
        Some(h) => Err(Fallo::new(StatusCode::UNPROCESSABLE_ENTITY, format!("Ese {que} no se puede usar. {}", h.consejo))),
        None => Ok(limpio),
    }
}

fn transaccion<T>(c: &Connection, f: impl FnOnce(&Connection) -> Result<T, Fallo>) -> Result<T, Fallo> {
    c.execute_batch("BEGIN IMMEDIATE")?;
    match f(c) {
        Ok(v) => {
            c.execute_batch("COMMIT")?;
            Ok(v)
        }
        Err(e) => {
            let _ = c.execute_batch("ROLLBACK");
            Err(e)
        }
    }
}

/// Reintenta con otro código si choca con uno existente.
fn con_codigo_nuevo<T>(mut f: impl FnMut(&str) -> rusqlite::Result<T>) -> Result<(String, T), Fallo> {
    for _ in 0..8 {
        let codigo = nuevo_codigo();
        match f(&codigo) {
            Ok(v) => return Ok((codigo, v)),
            Err(rusqlite::Error::SqliteFailure(e, _)) if e.code == rusqlite::ErrorCode::ConstraintViolation => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Err(Fallo::new(StatusCode::SERVICE_UNAVAILABLE, "No pudimos generar un código. Intenta de nuevo."))
}

struct Yo {
    miembro: i64,
    alias: String,
    admin: bool,
    cargo: crate::identidad::Cargo,
}

fn yo_en(c: &Connection, grupo: i64, d: i64) -> Result<Yo, Fallo> {
    let (miembro, alias, admin): (i64, String, bool) = c
        .query_row(
            "SELECT id, alias, admin FROM grupo_miembros WHERE grupo_id = ?1 AND dispositivo_id = ?2",
            params![grupo, d],
            |r| Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? != 0)),
        )
        .optional()?
        .ok_or_else(no_miembro)?;
    let cargo = crate::identidad::junta::cargo_de(c, miembro, admin, ahora())?;
    Ok(Yo { miembro, alias, admin, cargo })
}

fn dispositivos_del_grupo(c: &Connection, grupo: i64) -> rusqlite::Result<HashSet<i64>> {
    c.prepare_cached("SELECT dispositivo_id FROM grupo_miembros WHERE grupo_id = ?1")?
        .query_map([grupo], |r| r.get(0))?
        .collect()
}

fn nombre_grupo(c: &Connection, grupo: i64) -> rusqlite::Result<String> {
    c.query_row("SELECT nombre FROM grupos WHERE id = ?1", [grupo], |r| r.get(0))
}

fn grupos_de(c: &Connection, d: i64) -> rusqlite::Result<i64> {
    c.query_row("SELECT COUNT(*) FROM grupo_miembros WHERE dispositivo_id = ?1", [d], |r| r.get(0))
}

fn miembros_de(c: &Connection, grupo: i64) -> rusqlite::Result<i64> {
    c.query_row("SELECT COUNT(*) FROM grupo_miembros WHERE grupo_id = ?1", [grupo], |r| r.get(0))
}

/// Aviso a los demás de que algo cambió en el grupo (miembros, administración).
fn avisar_cambio(bus: &Bus, mut para: HashSet<i64>, excepto: i64, grupo: i64) {
    para.remove(&excepto);
    bus.enviar("cambio", para, &json!({ "grupo_id": grupo }));
}

#[derive(Serialize)]
struct Alerta {
    id: i64,
    alias: String,
    prueba: bool,
    creado: i64,
    calma: Option<i64>,
    mia: bool,
}

/// La última sirena para todo el grupo dentro de la última media hora.
fn alerta_vigente(c: &Connection, grupo: i64, d: i64, t: i64) -> rusqlite::Result<Option<Alerta>> {
    c.query_row(
        "SELECT id, alias, prueba, creado, calma, dispositivo_id FROM grupo_sirenas
          WHERE grupo_id = ?1 AND solo_tu = 0 AND creado >= ?2 ORDER BY creado DESC, id DESC LIMIT 1",
        params![grupo, t - ALERTA_VIGENTE],
        |r| {
            Ok(Alerta {
                id: r.get(0)?,
                alias: r.get(1)?,
                prueba: r.get::<_, i64>(2)? != 0,
                creado: r.get(3)?,
                calma: r.get(4)?,
                mia: r.get::<_, i64>(5)? == d,
            })
        },
    )
    .optional()
}

fn codigo_invalido() -> Fallo {
    Fallo::new(StatusCode::BAD_REQUEST, "Ese código no es válido: son 8 letras y números, por ejemplo K7MP-3QXA.")
}

/// Grupo dueño de un código vigente: (id, nombre, vence).
fn buscar_codigo(c: &Connection, codigo: &str, t: i64) -> Result<(i64, String, i64), Fallo> {
    let g: Option<(i64, String, i64)> = c
        .query_row("SELECT id, nombre, codigo_vence FROM grupos WHERE codigo = ?1", [codigo], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?;
    match g {
        None => Err(Fallo::new(StatusCode::NOT_FOUND, "No encontramos un grupo con ese código. Revisa que esté bien escrito o pide uno nuevo.")),
        Some((_, _, vence)) if vence <= t => Err(Fallo::new(StatusCode::GONE, "Este código venció. Pide uno nuevo a quien administra el grupo.")),
        Some(g) => Ok(g),
    }
}

fn es_miembro(c: &Connection, grupo: i64, d: i64) -> rusqlite::Result<bool> {
    Ok(c.query_row("SELECT 1 FROM grupo_miembros WHERE grupo_id = ?1 AND dispositivo_id = ?2", params![grupo, d], |_| Ok(()))
        .optional()?
        .is_some())
}

// ---------- mis grupos ----------

#[derive(Serialize)]
struct Resumen {
    id: i64,
    nombre: String,
    alias: String,
    admin: bool,
    miembros: i64,
    ultimo_anuncio: Option<i64>,
    alerta: Option<Alerta>,
}

async fn listar(State(e): State<Estado>, Dispositivo(d): Dispositivo) -> Result<Json<Value>, Fallo> {
    let db = e.db.clone();
    let t = ahora();
    let grupos = bloqueante(move || {
        db.con(|c| -> rusqlite::Result<Vec<Resumen>> {
            let filas = c
                .prepare_cached(
                    "SELECT g.id, g.nombre, m.alias, m.admin,
                            (SELECT COUNT(*) FROM grupo_miembros WHERE grupo_id = g.id),
                            (SELECT MAX(creado) FROM grupo_anuncios WHERE grupo_id = g.id)
                       FROM grupo_miembros m JOIN grupos g ON g.id = m.grupo_id
                      WHERE m.dispositivo_id = ?1 ORDER BY m.unido, g.id",
                )?
                .query_map([d], |r| {
                    Ok(Resumen {
                        id: r.get(0)?,
                        nombre: r.get(1)?,
                        alias: r.get(2)?,
                        admin: r.get::<_, i64>(3)? != 0,
                        miembros: r.get(4)?,
                        ultimo_anuncio: r.get(5)?,
                        alerta: None,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            filas
                .into_iter()
                .map(|mut g| {
                    g.alerta = alerta_vigente(c, g.id, d, t)?;
                    Ok(g)
                })
                .collect()
        })
    })
    .await??;
    Ok(Json(json!({ "ahora": t, "grupos": grupos, "max_grupos": MAX_GRUPOS })))
}

#[derive(Deserialize)]
struct NuevoGrupo {
    nombre: String,
    alias: String,
}

async fn crear(
    State(e): State<Estado>,
    Extension(bus): Extension<Arc<Bus>>,
    Dispositivo(d): Dispositivo,
    Json(b): Json<NuevoGrupo>,
) -> Result<(StatusCode, Json<Value>), Fallo> {
    let nombre = validar_nombre(&b.nombre, "nombre del grupo", 3, 60)?;
    let alias = validar_nombre(&b.alias, "alias", 2, 24)?;
    bus.limitar(&bus.limites.crear, d)?;
    let db = e.db.clone();
    let t = ahora();
    let nombre_c = nombre.clone();
    let (codigo, id) = bloqueante(move || {
        db.con(|c| {
            transaccion(c, |c| {
                if grupos_de(c, d)? >= MAX_GRUPOS {
                    return Err(Fallo::new(
                        StatusCode::CONFLICT,
                        format!("Ya estás en {MAX_GRUPOS} grupos, el máximo. Sal de alguno para crear otro."),
                    ));
                }
                let (codigo, id) = con_codigo_nuevo(|codigo| {
                    c.execute(
                        "INSERT INTO grupos(nombre, codigo, codigo_vence, creado) VALUES (?1, ?2, ?3, ?4)",
                        params![nombre_c, codigo, t + VIGENCIA_CODIGO, t],
                    )?;
                    Ok(c.last_insert_rowid())
                })?;
                c.execute(
                    "INSERT INTO grupo_miembros(grupo_id, dispositivo_id, alias, admin, unido) VALUES (?1, ?2, ?3, 1, ?4)",
                    params![id, d, alias, t],
                )?;
                Ok((codigo, id))
            })
        })
    })
    .await??;
    Ok((StatusCode::CREATED, Json(json!({ "id": id, "nombre": nombre, "codigo": codigo, "vence": t + VIGENCIA_CODIGO }))))
}

/// Lo que ve quien abre un enlace de invitación, antes de unirse.
async fn invitacion(
    State(e): State<Estado>,
    Extension(bus): Extension<Arc<Bus>>,
    Dispositivo(d): Dispositivo,
    Path(codigo): Path<String>,
) -> Result<Json<Value>, Fallo> {
    bus.limitar(&bus.limites.unirse, d)?;
    let codigo = normalizar_codigo(&codigo).ok_or_else(codigo_invalido)?;
    let db = e.db.clone();
    let t = ahora();
    let v = bloqueante(move || {
        db.con(|c| -> Result<Value, Fallo> {
            let (id, nombre, vence) = buscar_codigo(c, &codigo, t)?;
            let miembros = miembros_de(c, id)?;
            Ok(json!({
                "id": id,
                "nombre": nombre,
                "miembros": miembros,
                "vence": vence,
                "ahora": t,
                "ya_eres_parte": es_miembro(c, id, d)?,
                "lleno": miembros >= MAX_MIEMBROS,
            }))
        })
    })
    .await??;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct Unirse {
    codigo: String,
    alias: String,
}

async fn unirse(
    State(e): State<Estado>,
    Extension(bus): Extension<Arc<Bus>>,
    Dispositivo(d): Dispositivo,
    Json(b): Json<Unirse>,
) -> Result<(StatusCode, Json<Value>), Fallo> {
    bus.limitar(&bus.limites.unirse, d)?;
    let codigo = normalizar_codigo(&b.codigo).ok_or_else(codigo_invalido)?;
    let alias = validar_nombre(&b.alias, "alias", 2, 24)?;
    let db = e.db.clone();
    let t = ahora();
    let (id, nombre, nuevo, para) = bloqueante(move || {
        db.con(|c| {
            transaccion(c, |c| {
                let (id, nombre, _) = buscar_codigo(c, &codigo, t)?;
                if es_miembro(c, id, d)? {
                    return Ok((id, nombre, false, HashSet::new()));
                }
                if grupos_de(c, d)? >= MAX_GRUPOS {
                    return Err(Fallo::new(
                        StatusCode::CONFLICT,
                        format!("Ya estás en {MAX_GRUPOS} grupos, el máximo. Sal de alguno para unirte a otro."),
                    ));
                }
                if miembros_de(c, id)? >= MAX_MIEMBROS {
                    return Err(Fallo::new(StatusCode::CONFLICT, format!("Este grupo ya tiene {MAX_MIEMBROS} vecinos, el máximo.")));
                }
                match c.execute(
                    "INSERT INTO grupo_miembros(grupo_id, dispositivo_id, alias, admin, unido) VALUES (?1, ?2, ?3, 0, ?4)",
                    params![id, d, alias, t],
                ) {
                    Ok(_) => {}
                    Err(rusqlite::Error::SqliteFailure(f, _)) if f.code == rusqlite::ErrorCode::ConstraintViolation => {
                        return Err(Fallo::new(StatusCode::CONFLICT, "Ese alias ya lo usa otro vecino del grupo. Prueba con otro."));
                    }
                    Err(e) => return Err(e.into()),
                }
                Ok((id, nombre, true, dispositivos_del_grupo(c, id)?))
            })
        })
    })
    .await??;
    if nuevo {
        avisar_cambio(&bus, para, d, id);
    }
    let estado = if nuevo { StatusCode::CREATED } else { StatusCode::OK };
    Ok((estado, Json(json!({ "id": id, "nombre": nombre, "nuevo": nuevo }))))
}

// ---------- un grupo ----------

#[derive(Serialize)]
struct MiembroPublico {
    id: i64,
    alias: String,
    admin: bool,
    unido: i64,
    yo: bool,
}

#[derive(Serialize)]
struct Anuncio {
    id: i64,
    texto: String,
    autor: String,
    creado: i64,
}

async fn ver(State(e): State<Estado>, Dispositivo(d): Dispositivo, Path(id): Path<i64>) -> Result<Json<Value>, Fallo> {
    let db = e.db.clone();
    let t = ahora();
    let v = bloqueante(move || {
        db.con(|c| -> Result<Value, Fallo> {
            let yo = yo_en(c, id, d)?;
            let (nombre, creado, codigo, vence, ultima_prueba): (String, i64, String, i64, i64) = c.query_row(
                "SELECT nombre, creado, codigo, codigo_vence, ultima_prueba FROM grupos WHERE id = ?1",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )?;
            let miembros = c
                .prepare_cached("SELECT id, alias, admin, unido, dispositivo_id FROM grupo_miembros WHERE grupo_id = ?1 ORDER BY unido, id")?
                .query_map([id], |r| {
                    Ok(MiembroPublico {
                        id: r.get(0)?,
                        alias: r.get(1)?,
                        admin: r.get::<_, i64>(2)? != 0,
                        unido: r.get(3)?,
                        yo: r.get::<_, i64>(4)? == d,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            c.execute("DELETE FROM grupo_anuncios WHERE grupo_id = ?1 AND creado < ?2", params![id, t - RETENCION_ANUNCIOS])?;
            let anuncios = c
                .prepare_cached("SELECT id, texto, autor_alias, creado FROM grupo_anuncios WHERE grupo_id = ?1 ORDER BY creado DESC, id DESC LIMIT ?2")?
                .query_map(params![id, ANUNCIOS_VISIBLES], |r| Ok(Anuncio { id: r.get(0)?, texto: r.get(1)?, autor: r.get(2)?, creado: r.get(3)? }))?
                .collect::<rusqlite::Result<Vec<_>>>()?;
            let pruebas_hoy: i64 = c.query_row(
                "SELECT COUNT(*) FROM grupo_sirenas WHERE dispositivo_id = ?1 AND solo_tu = 1 AND creado >= ?2",
                params![d, t - 24 * 3600],
                |r| r.get(0),
            )?;
            let con_el_grupo = puede(&yo, Accion::ProbarConElGrupo);
            Ok(json!({
                "id": id,
                "nombre": nombre,
                "creado": creado,
                "ahora": t,
                "yo": { "miembro": yo.miembro, "alias": yo.alias, "admin": yo.admin, "puede": permisos(&yo) },
                "miembros": miembros,
                "max_miembros": MAX_MIEMBROS,
                "invitacion": if puede(&yo, Accion::Invitar) { json!({ "codigo": codigo, "vence": vence }) } else { Value::Null },
                "prueba": {
                    "con_el_grupo": con_el_grupo,
                    "disponible_desde": if con_el_grupo { (ultima_prueba + PRUEBA_CADA).max(t) } else { t },
                    "quedan_hoy": (PRUEBAS_SOLO_TU_POR_DIA - pruebas_hoy).max(0),
                },
                "alerta": alerta_vigente(c, id, d, t)?,
                "anuncios": anuncios,
            }))
        })
    })
    .await??;
    Ok(Json(v))
}

async fn salir(
    State(e): State<Estado>,
    Extension(bus): Extension<Arc<Bus>>,
    Dispositivo(d): Dispositivo,
    Path(id): Path<i64>,
) -> Result<Json<Value>, Fallo> {
    let db = e.db.clone();
    let (para, borrado, nuevo_admin) = bloqueante(move || {
        db.con(|c| {
            transaccion(c, |c| {
                let yo = yo_en(c, id, d)?;
                c.execute("DELETE FROM grupo_miembros WHERE id = ?1", [yo.miembro])?;
                let existe = c.query_row("SELECT 1 FROM grupos WHERE id = ?1", [id], |_| Ok(())).optional()?.is_some();
                if !existe {
                    return Ok((HashSet::new(), true, None));
                }
                let nuevo_admin: Option<String> = if yo.admin {
                    c.query_row("SELECT alias FROM grupo_miembros WHERE grupo_id = ?1 AND admin = 1 LIMIT 1", [id], |r| r.get(0)).optional()?
                } else {
                    None
                };
                Ok((dispositivos_del_grupo(c, id)?, false, nuevo_admin))
            })
        })
    })
    .await??;
    avisar_cambio(&bus, para, d, id);
    Ok(Json(json!({ "grupo_borrado": borrado, "nuevo_admin": nuevo_admin })))
}

async fn sacar(
    State(e): State<Estado>,
    Extension(bus): Extension<Arc<Bus>>,
    Dispositivo(d): Dispositivo,
    paso: Option<crate::identidad::StepUp>,
    Path((id, miembro)): Path<(i64, i64)>,
) -> Result<StatusCode, Fallo> {
    bus.limitar(&bus.limites.gestion, d)?;
    let db = e.db.clone();
    let (sacado, nombre, para) = bloqueante(move || {
        db.con(|c| {
            transaccion(c, |c| {
                let yo = exigir(c, id, d, Accion::Sacar)?;
                exigir_paso(c, d, paso.as_ref())?;
                if miembro == yo.miembro {
                    return Err(Fallo::new(StatusCode::BAD_REQUEST, "Para salir tú, usa «Salir del grupo»."));
                }
                let sacado: i64 = c
                    .query_row("SELECT dispositivo_id FROM grupo_miembros WHERE id = ?1 AND grupo_id = ?2", params![miembro, id], |r| r.get(0))
                    .optional()?
                    .ok_or_else(|| Fallo::new(StatusCode::NOT_FOUND, "Ese vecino ya no está en el grupo."))?;
                c.execute("DELETE FROM grupo_miembros WHERE id = ?1", [miembro])?;
                Ok((sacado, nombre_grupo(c, id)?, dispositivos_del_grupo(c, id)?))
            })
        })
    })
    .await??;
    bus.enviar("expulsado", HashSet::from([sacado]), &json!({ "grupo_id": id, "grupo": nombre }));
    avisar_cambio(&bus, para, d, id);
    Ok(StatusCode::NO_CONTENT)
}

async fn rotar_codigo(
    State(e): State<Estado>,
    Extension(bus): Extension<Arc<Bus>>,
    Dispositivo(d): Dispositivo,
    paso: Option<crate::identidad::StepUp>,
    Path(id): Path<i64>,
) -> Result<Json<Value>, Fallo> {
    bus.limitar(&bus.limites.gestion, d)?;
    let db = e.db.clone();
    let t = ahora();
    let (codigo, ()) = bloqueante(move || {
        db.con(|c| {
            exigir(c, id, d, Accion::CambiarCodigo)?;
            exigir_paso(c, d, paso.as_ref())?;
            con_codigo_nuevo(|codigo| {
                c.execute("UPDATE grupos SET codigo = ?1, codigo_vence = ?2 WHERE id = ?3", params![codigo, t + VIGENCIA_CODIGO, id]).map(|_| ())
            })
        })
    })
    .await??;
    Ok(Json(json!({ "codigo": codigo, "vence": t + VIGENCIA_CODIGO })))
}

#[derive(Deserialize)]
struct Traspaso {
    miembro: i64,
}

async fn traspasar(
    State(e): State<Estado>,
    Extension(bus): Extension<Arc<Bus>>,
    Dispositivo(d): Dispositivo,
    paso: Option<crate::identidad::StepUp>,
    Path(id): Path<i64>,
    Json(b): Json<Traspaso>,
) -> Result<Json<Value>, Fallo> {
    bus.limitar(&bus.limites.gestion, d)?;
    let db = e.db.clone();
    let (alias, para) = bloqueante(move || {
        db.con(|c| {
            transaccion(c, |c| {
                let yo = exigir(c, id, d, Accion::Traspasar)?;
                exigir_paso(c, d, paso.as_ref())?;
                if b.miembro == yo.miembro {
                    return Err(Fallo::new(StatusCode::BAD_REQUEST, "Ya administras este grupo."));
                }
                let alias: String = c
                    .query_row("SELECT alias FROM grupo_miembros WHERE id = ?1 AND grupo_id = ?2", params![b.miembro, id], |r| r.get(0))
                    .optional()?
                    .ok_or_else(|| Fallo::new(StatusCode::NOT_FOUND, "Ese vecino ya no está en el grupo."))?;
                c.execute("UPDATE grupo_miembros SET admin = (id = ?1) WHERE grupo_id = ?2", params![b.miembro, id])?;
                // Quien recibe la presidencia deja su cargo anterior (secretaría, etc.).
                c.execute("DELETE FROM grupo_cargos WHERE miembro_id = ?1", [b.miembro])?;
                Ok((alias, dispositivos_del_grupo(c, id)?))
            })
        })
    })
    .await??;
    avisar_cambio(&bus, para, d, id);
    Ok(Json(json!({ "admin": alias })))
}

// ---------- sirena ----------

#[derive(Deserialize)]
struct NuevaSirena {
    #[serde(default)]
    prueba: bool,
}

struct Disparo {
    id: i64,
    nombre: String,
    alias: String,
    prueba: bool,
    solo_tu: bool,
    creado: i64,
    para: HashSet<i64>,
    repetida: bool,
    /// Cuándo puede volver a probar con todo el grupo (solo quien administra).
    proxima_prueba: Option<i64>,
}

fn disparar(c: &Connection, grupo: i64, d: i64, prueba: bool, t: i64) -> Result<Disparo, Fallo> {
    let yo = exigir(c, grupo, d, Accion::PedirAyuda)?;
    let con_el_grupo = puede(&yo, Accion::ProbarConElGrupo);
    let (nombre, ultima_prueba): (String, i64) =
        c.query_row("SELECT nombre, ultima_prueba FROM grupos WHERE id = ?1", [grupo], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let proxima_prueba = con_el_grupo.then_some(ultima_prueba + PRUEBA_CADA);
    c.execute("DELETE FROM grupo_sirenas WHERE creado < ?1", [t - RETENCION_SIRENAS])?;
    let mut para = dispositivos_del_grupo(c, grupo)?;
    let disparo = |id, creado, para, solo_tu, repetida| Disparo {
        id,
        nombre: nombre.clone(),
        alias: yo.alias.clone(),
        prueba,
        solo_tu,
        creado,
        para,
        repetida,
        proxima_prueba,
    };
    let solo_tu = if !prueba {
        para.remove(&d);
        let previa: Option<(i64, i64)> = c
            .query_row(
                "SELECT id, creado FROM grupo_sirenas WHERE grupo_id = ?1 AND dispositivo_id = ?2 AND prueba = 0 AND creado >= ?3
                  ORDER BY creado DESC, id DESC LIMIT 1",
                params![grupo, d, t - SIRENA_REPETIDA],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some((id, creado)) = previa {
            return Ok(disparo(id, creado, para, false, true));
        }
        let en_la_hora: i64 = c.query_row(
            "SELECT COUNT(*) FROM grupo_sirenas WHERE dispositivo_id = ?1 AND prueba = 0 AND creado >= ?2",
            params![d, t - 3600],
            |r| r.get(0),
        )?;
        if en_la_hora >= SIRENAS_POR_HORA {
            return Err(Fallo::new(
                StatusCode::TOO_MANY_REQUESTS,
                "Activaste la sirena muchas veces en la última hora. Si hay peligro, llama al 133.",
            ));
        }
        false
    } else if con_el_grupo && ultima_prueba + PRUEBA_CADA <= t {
        // Quien tiene permiso prueba con todo el grupo una vez al mes.
        c.execute("UPDATE grupos SET ultima_prueba = ?1 WHERE id = ?2", params![t, grupo])?;
        false
    } else {
        // El resto de las pruebas llega solo a quien la hace.
        let hoy: i64 = c.query_row(
            "SELECT COUNT(*) FROM grupo_sirenas WHERE dispositivo_id = ?1 AND solo_tu = 1 AND creado >= ?2",
            params![d, t - 24 * 3600],
            |r| r.get(0),
        )?;
        if hoy >= PRUEBAS_SOLO_TU_POR_DIA {
            return Err(Fallo::new(
                StatusCode::TOO_MANY_REQUESTS,
                format!("Ya probaste la sirena {PRUEBAS_SOLO_TU_POR_DIA} veces hoy. Vuelve a probar mañana."),
            ));
        }
        para = HashSet::from([d]);
        true
    };
    c.execute(
        "INSERT INTO grupo_sirenas(grupo_id, dispositivo_id, alias, prueba, solo_tu, creado) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![grupo, d, yo.alias, prueba, solo_tu, t],
    )?;
    Ok(disparo(c.last_insert_rowid(), t, para, solo_tu, false))
}

async fn sirena(
    State(e): State<Estado>,
    Extension(bus): Extension<Arc<Bus>>,
    Dispositivo(d): Dispositivo,
    Path(id): Path<i64>,
    Json(b): Json<NuevaSirena>,
) -> Result<Json<Value>, Fallo> {
    let db = e.db.clone();
    let t = ahora();
    let s = bloqueante(move || db.con(|c| transaccion(c, |c| disparar(c, id, d, b.prueba, t)))).await??;
    let proxima = if s.prueba && !s.solo_tu { s.proxima_prueba.map(|_| s.creado + PRUEBA_CADA) } else { s.proxima_prueba };
    if !s.repetida {
        bus.enviar(
            "sirena",
            s.para.clone(),
            &json!({
                "id": s.id,
                "grupo_id": id,
                "grupo": s.nombre,
                "alias": s.alias,
                "prueba": s.prueba,
                "solo_tu": s.solo_tu,
                "creado": s.creado,
                "mia": false,
            }),
        );
    }
    let mut otros = s.para;
    otros.remove(&d);
    Ok(Json(json!({
        "id": s.id,
        "prueba": s.prueba,
        "solo_tu": s.solo_tu,
        "repetida": s.repetida,
        "creado": s.creado,
        "avisados": otros.len(),
        "en_linea": bus.en_linea(&otros),
        "proxima_prueba_con_el_grupo": proxima,
    })))
}

/// Quien pidió ayuda (o quien administra) avisa que ya está todo bien.
async fn calma(
    State(e): State<Estado>,
    Extension(bus): Extension<Arc<Bus>>,
    Dispositivo(d): Dispositivo,
    Path((id, sirena)): Path<(i64, i64)>,
) -> Result<Json<Value>, Fallo> {
    let db = e.db.clone();
    let t = ahora();
    let r = bloqueante(move || {
        db.con(|c| {
            transaccion(c, |c| {
                let yo = yo_en(c, id, d)?;
                let (autor, alias, prueba, solo_tu, calma): (i64, String, bool, bool, Option<i64>) = c
                    .query_row(
                        "SELECT dispositivo_id, alias, prueba, solo_tu, calma FROM grupo_sirenas WHERE id = ?1 AND grupo_id = ?2",
                        params![sirena, id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
                    )
                    .optional()?
                    .ok_or_else(|| Fallo::new(StatusCode::NOT_FOUND, "Esa alerta ya no existe."))?;
                if autor != d && !puede(&yo, Accion::CalmarAjena) {
                    return Err(Fallo::new(StatusCode::FORBIDDEN, Accion::CalmarAjena.negado()));
                }
                if let Some(calma) = calma {
                    return Ok((calma, alias, prueba, yo.alias, HashSet::new(), String::new()));
                }
                c.execute("UPDATE grupo_sirenas SET calma = ?1 WHERE id = ?2", params![t, sirena])?;
                let para = if solo_tu { HashSet::new() } else { dispositivos_del_grupo(c, id)? };
                Ok((t, alias, prueba, yo.alias, para, nombre_grupo(c, id)?))
            })
        })
    })
    .await??;
    let (calma, alias, prueba, por, mut para, nombre) = r;
    para.remove(&d);
    bus.enviar(
        "calma",
        para,
        &json!({ "grupo_id": id, "grupo": nombre, "sirena": sirena, "alias": alias, "por": por, "prueba": prueba, "calma": calma }),
    );
    Ok(Json(json!({ "sirena": sirena, "calma": calma })))
}

// ---------- anuncios de la junta ----------

#[derive(Deserialize)]
struct NuevoAnuncio {
    texto: String,
}

async fn anunciar(
    State(e): State<Estado>,
    Extension(bus): Extension<Arc<Bus>>,
    Dispositivo(d): Dispositivo,
    Path(id): Path<i64>,
    Json(b): Json<NuevoAnuncio>,
) -> Result<(StatusCode, Json<Value>), Fallo> {
    let veredicto = moderacion::revisar(&b.texto, Categoria::Otro);
    if !veredicto.permitido {
        return Err(Fallo::Moderado(veredicto));
    }
    bus.limitar(&bus.limites.anuncios, d)?;
    let texto = veredicto.texto_publico.clone();
    let db = e.db.clone();
    let t = ahora();
    let (anuncio, nombre, mut para) = bloqueante(move || {
        db.con(|c| {
            transaccion(c, |c| {
                let yo = exigir(c, id, d, Accion::Publicar)?;
                c.execute("DELETE FROM grupo_anuncios WHERE grupo_id = ?1 AND creado < ?2", params![id, t - RETENCION_ANUNCIOS])?;
                c.execute(
                    "INSERT INTO grupo_anuncios(grupo_id, autor_id, autor_alias, texto, creado) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![id, d, yo.alias, texto, t],
                )?;
                let anuncio = Anuncio { id: c.last_insert_rowid(), texto, autor: yo.alias, creado: t };
                Ok((anuncio, nombre_grupo(c, id)?, dispositivos_del_grupo(c, id)?))
            })
        })
    })
    .await??;
    para.remove(&d);
    bus.enviar("anuncio", para, &json!({ "grupo_id": id, "grupo": nombre, "anuncio": anuncio }));
    Ok((StatusCode::CREATED, Json(json!({ "anuncio": anuncio, "veredicto": veredicto }))))
}

async fn borrar_anuncio(
    State(e): State<Estado>,
    Extension(bus): Extension<Arc<Bus>>,
    Dispositivo(d): Dispositivo,
    Path((id, anuncio)): Path<(i64, i64)>,
) -> Result<StatusCode, Fallo> {
    bus.limitar(&bus.limites.gestion, d)?;
    let db = e.db.clone();
    let para = bloqueante(move || {
        db.con(|c| {
            exigir(c, id, d, Accion::QuitarAnuncio)?;
            if c.execute("DELETE FROM grupo_anuncios WHERE id = ?1 AND grupo_id = ?2", params![anuncio, id])? == 0 {
                return Err(Fallo::new(StatusCode::NOT_FOUND, "Ese anuncio ya no está."));
            }
            Ok(dispositivos_del_grupo(c, id)?)
        })
    })
    .await??;
    avisar_cambio(&bus, para, d, id);
    Ok(StatusCode::NO_CONTENT)
}

// ---------- en vivo ----------

/// Ticket de un solo uso para abrir el flujo: así el token nunca viaja en la URL.
async fn ticket(State(e): State<Estado>, Extension(bus): Extension<Arc<Bus>>, Dispositivo(d): Dispositivo) -> Result<(StatusCode, Json<Value>), Fallo> {
    bus.limitar(&bus.limites.tickets, d)?;
    let mut bytes = [0u8; 32];
    rand::fill(&mut bytes);
    let ticket = hex::encode(bytes);
    let h = hash(&ticket);
    let db = e.db.clone();
    let t = ahora();
    bloqueante(move || {
        db.con(|c| -> rusqlite::Result<()> {
            c.execute("DELETE FROM grupo_tickets WHERE vence < ?1", [t])?;
            c.execute("INSERT INTO grupo_tickets(hash, dispositivo_id, vence) VALUES (?1, ?2, ?3)", params![h, d, t + VIGENCIA_TICKET])?;
            Ok(())
        })
    })
    .await??;
    Ok((StatusCode::CREATED, Json(json!({ "ticket": ticket, "vence_en": VIGENCIA_TICKET }))))
}

#[derive(Deserialize)]
struct ConTicket {
    ticket: Option<String>,
}

async fn vivo(
    State(e): State<Estado>,
    Extension(bus): Extension<Arc<Bus>>,
    IpLimite(ip): IpLimite,
    Query(q): Query<ConTicket>,
) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, Fallo> {
    let ticket = q
        .ticket
        .filter(|t| t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or_else(|| Fallo::new(StatusCode::UNAUTHORIZED, "Falta el ticket. Pide uno nuevo antes de conectarte."))?;
    let h = hash(&ticket);
    let db = e.db.clone();
    let t = ahora();
    // Se borra al usarlo: un ticket abre un solo flujo.
    let dueno: Option<(i64, i64)> = bloqueante(move || {
        db.con(|c| {
            c.query_row("DELETE FROM grupo_tickets WHERE hash = ?1 RETURNING dispositivo_id, vence", [h], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()
        })
    })
    .await??;
    let yo = match dueno {
        Some((d, vence)) if vence >= t => d,
        _ => return Err(Fallo::new(StatusCode::UNAUTHORIZED, "El ticket ya se usó o venció. Pide uno nuevo.")),
    };
    let cupo = e.vivas.entrar(ip)?;
    let rx = bus.tx.subscribe();
    let conexion = Conexion::abrir(bus.clone(), yo);
    let saludo = tokio_stream::once(Ok::<Event, Infallible>(Event::default().event("listo").data("{}")));
    let flujo = BroadcastStream::new(rx).filter_map(move |m| {
        let _abierta = (&conexion, &cupo);
        let m = m.ok()?;
        m.para.contains(&yo).then(|| Ok(Event::default().event(m.tipo).data(&*m.datos)))
    });
    Ok(Sse::new(saludo.chain(flujo)).keep_alive(KeepAlive::default()))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn permisos_de_quien_administra_y_de_los_vecinos() {
        use crate::identidad::Cargo;
        let vecino = Yo { miembro: 2, alias: "Casa azul".into(), admin: false, cargo: Cargo::Miembro };
        let admin = Yo { miembro: 1, alias: "Tía Marta".into(), admin: true, cargo: Cargo::Presidente };
        assert_eq!(permisos(&vecino), ["pedir_ayuda"]);
        assert_eq!(permisos(&admin).len(), Accion::TODAS.len());
        for a in Accion::TODAS {
            assert!(puede(&admin, a), "{a:?}");
            assert!(!a.negado().is_empty());
        }
        let nombres: HashSet<_> = Accion::TODAS.iter().map(|a| a.nombre()).collect();
        assert_eq!(nombres.len(), Accion::TODAS.len(), "nombres repetidos");
    }

    #[test]
    fn codigos_sin_letras_confusas() {
        for _ in 0..500 {
            let c = nuevo_codigo();
            assert_eq!(c.len(), LARGO_CODIGO);
            assert!(!c.contains(['0', 'O', '1', 'I', 'L']), "{c}");
            assert_eq!(normalizar_codigo(&c).as_deref(), Some(c.as_str()));
        }
    }

    #[test]
    fn normaliza_lo_que_escribe_la_gente() {
        assert_eq!(normalizar_codigo(" k7mp-3qxa ").as_deref(), Some("K7MP3QXA"));
        assert_eq!(normalizar_codigo("K7MP 3QXA").as_deref(), Some("K7MP3QXA"));
        assert_eq!(normalizar_codigo("K7MP3QX0"), None, "el cero no existe en el alfabeto");
        assert_eq!(normalizar_codigo("K7MP3QX"), None);
    }

    #[test]
    fn alias_sin_datos_personales_ni_insultos() {
        assert!(validar_nombre("Tía Marta", "alias", 2, 24).is_ok());
        assert!(validar_nombre("La vecina del 12", "alias", 2, 24).is_ok());
        assert!(validar_nombre("+56 9 1234 5678", "alias", 2, 24).is_err());
        assert!(validar_nombre("El veneco", "alias", 2, 24).is_err());
        assert!(validar_nombre("x", "alias", 2, 24).is_err());
        assert_eq!(validar_nombre("  Pasaje   Los Aromos ", "nombre", 3, 60).ok().as_deref(), Some("Pasaje Los Aromos"));
    }
}
