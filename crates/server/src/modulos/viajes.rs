//! Llegué bien: un viaje compartido por un rato con contactos de confianza.
//!
//! - Un solo viaje activo por dispositivo, de 5 minutos a 4 horas, y se apaga solo.
//! - Solo se guarda la última ubicación, redondeada a unos 100 m, y se pisa.
//! - El enlace lleva un id al azar y una clave de 128 bits. El servidor guarda
//!   solo el hash de la clave: quien tiene el enlace ve el viaje, nadie más.
//! - Todo se borra una hora después de terminar (llegó o se le acabó el tiempo).
//!
//! La encerrona y «Avisar a la cuadra» publican con la misma API de reportes
//! (categorías urgentes); aquí no hay nada extra para ellas.

use crate::api::{Dispositivo, ErrorApi, bloqueante, limitar};
use crate::estado::{Estado, ahora};
use axum::extract::{Path, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sospechoso_core::geo::Punto;

/// Duración mínima y máxima de un viaje, en minutos.
pub const MIN_MINUTOS: i64 = 5;
pub const MAX_MINUTOS: i64 = 4 * 60;
/// Tiempo que se puede sumar de una vez («Necesito más tiempo»).
pub const MAX_EXTRA_MINUTOS: i64 = 60;
/// Todo se borra este tiempo después de terminar.
pub const BORRAR_TRAS_SEG: i64 = 3600;
/// Cabecera con la clave del enlace (va en el fragmento #, nunca en la URL pedida).
pub const CABECERA_CLAVE: &str = "x-clave";

const ESQUEMA: &str = "
CREATE TABLE IF NOT EXISTS viajes(
  id TEXT PRIMARY KEY,
  dispositivo_id INTEGER NOT NULL REFERENCES dispositivos(id) ON DELETE CASCADE,
  clave_hash TEXT NOT NULL,
  creado INTEGER NOT NULL,
  vence INTEGER NOT NULL,
  llego INTEGER,
  lat REAL,
  lon REAL,
  ubicado INTEGER
);
CREATE INDEX IF NOT EXISTS viajes_dispositivo ON viajes(dispositivo_id);
CREATE INDEX IF NOT EXISTS viajes_vence ON viajes(vence);
";

pub fn rutas() -> Router<Estado> {
    Router::new()
        .route("/viajes", post(crear))
        // POST también actualiza la ubicación: la APK habla con el servidor
        // desde otro origen y el CORS común solo deja pasar GET, POST y DELETE.
        .route("/viajes/{id}", axum::routing::get(ver).put(ubicar).post(ubicar).delete(borrar))
        .route("/viajes/{id}/llegue", post(llegue))
        .route("/viajes/{id}/extender", post(extender))
}

pub fn esquema(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(ESQUEMA)?;
    olvidar(c, ahora())?;
    Ok(())
}

/// Borra los viajes que terminaron hace más de una hora. Se llama en cada
/// pedido de este módulo y al abrir la base; conviene sumarla a la mantención.
pub fn olvidar(c: &Connection, ahora: i64) -> rusqlite::Result<usize> {
    c.execute("DELETE FROM viajes WHERE COALESCE(llego, vence) <= ?1", [ahora - BORRAR_TRAS_SEG])
}

// ---------- modelo ----------

#[derive(Debug, Clone)]
struct Fila {
    id: String,
    dispositivo: i64,
    clave_hash: String,
    creado: i64,
    vence: i64,
    llego: Option<i64>,
    lat: Option<f64>,
    lon: Option<f64>,
    ubicado: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EstadoViaje {
    EnCamino,
    Llego,
    Vencido,
}

impl Fila {
    fn estado(&self, t: i64) -> EstadoViaje {
        match self.llego {
            Some(_) => EstadoViaje::Llego,
            None if t < self.vence => EstadoViaje::EnCamino,
            None => EstadoViaje::Vencido,
        }
    }

    fn se_borra(&self) -> i64 {
        self.llego.unwrap_or(self.vence) + BORRAR_TRAS_SEG
    }
}

#[derive(Debug, Serialize)]
struct Ubicacion {
    lat: f64,
    lon: f64,
    t: i64,
}

#[derive(Debug, Serialize)]
struct Vista {
    id: String,
    estado: EstadoViaje,
    ahora: i64,
    creado: i64,
    vence: i64,
    llego: Option<i64>,
    se_borra: i64,
    ubicacion: Option<Ubicacion>,
}

fn vista(f: &Fila, t: i64) -> Vista {
    let ubicacion = match (f.lat, f.lon, f.ubicado) {
        (Some(lat), Some(lon), Some(t)) => Some(Ubicacion { lat, lon, t }),
        _ => None,
    };
    Vista {
        id: f.id.clone(),
        estado: f.estado(t),
        ahora: t,
        creado: f.creado,
        vence: f.vence,
        llego: f.llego,
        se_borra: f.se_borra(),
        ubicacion,
    }
}

#[derive(Debug, Serialize)]
struct Creado {
    #[serde(flatten)]
    vista: Vista,
    /// Solo se entrega una vez, al crear. El servidor guarda su hash.
    clave: String,
}

/// Unos 100 m, igual que el resto de la app.
fn redondear(p: Punto) -> Punto {
    Punto { lat: (p.lat * 1000.0).round() / 1000.0, lon: (p.lon * 1000.0).round() / 1000.0 }
}

fn al_azar(bytes: usize) -> String {
    let mut b = vec![0u8; bytes];
    rand::fill(&mut b[..]);
    hex::encode(b)
}

fn hash_clave(clave: &str) -> String {
    hex::encode(Sha256::digest(clave.as_bytes()))
}

fn iguales(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn es_hex(s: &str, largo: usize) -> bool {
    s.len() == largo && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn leer(c: &Connection, id: &str) -> rusqlite::Result<Option<Fila>> {
    c.query_row(
        "SELECT id, dispositivo_id, clave_hash, creado, vence, llego, lat, lon, ubicado FROM viajes WHERE id = ?1",
        [id],
        |r| {
            Ok(Fila {
                id: r.get(0)?,
                dispositivo: r.get(1)?,
                clave_hash: r.get(2)?,
                creado: r.get(3)?,
                vence: r.get(4)?,
                llego: r.get(5)?,
                lat: r.get(6)?,
                lon: r.get(7)?,
                ubicado: r.get(8)?,
            })
        },
    )
    .optional()
}

// ---------- errores ----------

enum Fallo {
    NoExiste,
    Terminado,
    Db(rusqlite::Error),
}

impl From<rusqlite::Error> for Fallo {
    fn from(e: rusqlite::Error) -> Self {
        Fallo::Db(e)
    }
}

impl From<Fallo> for ErrorApi {
    fn from(f: Fallo) -> Self {
        match f {
            Fallo::NoExiste => ErrorApi::new(StatusCode::NOT_FOUND, "Este viaje ya no está disponible"),
            Fallo::Terminado => ErrorApi::new(StatusCode::CONFLICT, "Este viaje ya terminó"),
            Fallo::Db(e) => e.into(),
        }
    }
}

fn sin_cache<T: Serialize>(estado: StatusCode, cuerpo: T) -> Response {
    let mut r = (estado, Json(cuerpo)).into_response();
    r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

/// Un viaje del dispositivo que pregunta, todavía visible.
fn mio(c: &Connection, id: &str, d: i64, t: i64) -> Result<Fila, Fallo> {
    olvidar(c, t)?;
    match leer(c, id)? {
        Some(f) if f.dispositivo == d => Ok(f),
        _ => Err(Fallo::NoExiste),
    }
}

fn id_valido(id: &str) -> Result<(), ErrorApi> {
    if es_hex(id, 16) { Ok(()) } else { Err(Fallo::NoExiste.into()) }
}

// ---------- rutas ----------

#[derive(Deserialize)]
struct NuevoViaje {
    minutos: i64,
    lat: Option<f64>,
    lon: Option<f64>,
}

fn punto(lat: f64, lon: f64) -> Result<Punto, ErrorApi> {
    Punto::new(lat, lon).map(redondear).ok_or_else(|| ErrorApi::new(StatusCode::BAD_REQUEST, "Ubicación inválida"))
}

async fn crear(State(e): State<Estado>, Dispositivo(d): Dispositivo, Json(b): Json<NuevoViaje>) -> Result<Response, ErrorApi> {
    if !(MIN_MINUTOS..=MAX_MINUTOS).contains(&b.minutos) {
        return Err(ErrorApi::new(StatusCode::BAD_REQUEST, "Elige entre 5 minutos y 4 horas"));
    }
    let inicio = match (b.lat, b.lon) {
        (Some(lat), Some(lon)) => Some(punto(lat, lon)?),
        (None, None) => None,
        _ => return Err(ErrorApi::new(StatusCode::BAD_REQUEST, "Ubicación inválida")),
    };
    limitar(&e.limites.votos, d)?;
    let db = e.db.clone();
    let t = ahora();
    let clave = al_azar(16);
    let hash = hash_clave(&clave);
    let fila = bloqueante(move || {
        db.con(|c| -> rusqlite::Result<Fila> {
            olvidar(c, t)?;
            // Un solo viaje activo: el nuevo reemplaza al que iba en camino.
            c.execute("DELETE FROM viajes WHERE dispositivo_id = ?1 AND llego IS NULL AND vence > ?2", params![d, t])?;
            let (lat, lon, ubicado) = match inicio {
                Some(p) => (Some(p.lat), Some(p.lon), Some(t)),
                None => (None, None, None),
            };
            let mut intentos = 0;
            loop {
                let id = al_azar(8);
                let r = c.execute(
                    "INSERT INTO viajes(id, dispositivo_id, clave_hash, creado, vence, lat, lon, ubicado) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![id, d, hash, t, t + b.minutos * 60, lat, lon, ubicado],
                );
                match r {
                    Ok(_) => return leer(c, &id)?.ok_or(rusqlite::Error::QueryReturnedNoRows),
                    Err(e) if intentos < 3 => {
                        tracing::warn!("viaje: id repetido, otro intento ({e})");
                        intentos += 1;
                    }
                    Err(e) => return Err(e),
                }
            }
        })
    })
    .await??;
    Ok(sin_cache(StatusCode::CREATED, Creado { vista: vista(&fila, t), clave }))
}

/// Público con la clave del enlace (cabecera x-clave), o del dueño con su token.
async fn ver(State(e): State<Estado>, quien: Option<Dispositivo>, Path(id): Path<String>, h: HeaderMap) -> Result<Response, ErrorApi> {
    id_valido(&id)?;
    let clave = h.get(CABECERA_CLAVE).and_then(|v| v.to_str().ok()).map(str::to_string);
    let quien = quien.map(|d| d.0);
    let db = e.db.clone();
    let t = ahora();
    let fila = bloqueante(move || {
        db.con(|c| -> Result<Fila, Fallo> {
            olvidar(c, t)?;
            let f = leer(c, &id)?.ok_or(Fallo::NoExiste)?;
            let por_clave = clave.as_deref().is_some_and(|k| es_hex(k, 32) && iguales(&hash_clave(k), &f.clave_hash));
            if por_clave || quien == Some(f.dispositivo) { Ok(f) } else { Err(Fallo::NoExiste) }
        })
    })
    .await??;
    Ok(sin_cache(StatusCode::OK, vista(&fila, t)))
}

#[derive(Deserialize)]
struct NuevaUbicacion {
    lat: f64,
    lon: f64,
}

/// Pisa la última ubicación. Solo mientras va en camino: después se apaga.
async fn ubicar(State(e): State<Estado>, Dispositivo(d): Dispositivo, Path(id): Path<String>, Json(b): Json<NuevaUbicacion>) -> Result<Response, ErrorApi> {
    id_valido(&id)?;
    let p = punto(b.lat, b.lon)?;
    let db = e.db.clone();
    let t = ahora();
    let fila = bloqueante(move || {
        db.con(|c| -> Result<Fila, Fallo> {
            let f = mio(c, &id, d, t)?;
            if f.estado(t) != EstadoViaje::EnCamino {
                return Err(Fallo::Terminado);
            }
            c.execute("UPDATE viajes SET lat = ?2, lon = ?3, ubicado = ?4 WHERE id = ?1", params![id, p.lat, p.lon, t])?;
            Ok(Fila { lat: Some(p.lat), lon: Some(p.lon), ubicado: Some(t), ..f })
        })
    })
    .await??;
    Ok(sin_cache(StatusCode::OK, vista(&fila, t)))
}

/// «Llegué bien». También sirve después de vencer, mientras no se haya borrado.
async fn llegue(State(e): State<Estado>, Dispositivo(d): Dispositivo, Path(id): Path<String>) -> Result<Response, ErrorApi> {
    id_valido(&id)?;
    let db = e.db.clone();
    let t = ahora();
    let fila = bloqueante(move || {
        db.con(|c| -> Result<Fila, Fallo> {
            let f = mio(c, &id, d, t)?;
            if f.llego.is_some() {
                return Ok(f);
            }
            c.execute("UPDATE viajes SET llego = ?2 WHERE id = ?1", params![id, t])?;
            Ok(Fila { llego: Some(t), ..f })
        })
    })
    .await??;
    Ok(sin_cache(StatusCode::OK, vista(&fila, t)))
}

#[derive(Deserialize)]
struct Extra {
    minutos: i64,
}

/// «Necesito más tiempo»: suma minutos sin pasar de 4 horas desde que salió.
async fn extender(State(e): State<Estado>, Dispositivo(d): Dispositivo, Path(id): Path<String>, Json(b): Json<Extra>) -> Result<Response, ErrorApi> {
    id_valido(&id)?;
    if !(MIN_MINUTOS..=MAX_EXTRA_MINUTOS).contains(&b.minutos) {
        return Err(ErrorApi::new(StatusCode::BAD_REQUEST, "Suma entre 5 minutos y 1 hora"));
    }
    let db = e.db.clone();
    let t = ahora();
    let fila = bloqueante(move || {
        db.con(|c| -> Result<Fila, Fallo> {
            let f = mio(c, &id, d, t)?;
            if f.estado(t) != EstadoViaje::EnCamino {
                return Err(Fallo::Terminado);
            }
            let vence = (f.vence + b.minutos * 60).min(f.creado + MAX_MINUTOS * 60);
            c.execute("UPDATE viajes SET vence = ?2 WHERE id = ?1", params![id, vence])?;
            Ok(Fila { vence, ..f })
        })
    })
    .await??;
    Ok(sin_cache(StatusCode::OK, vista(&fila, t)))
}

/// Dejar de compartir: se borra al tiro.
async fn borrar(State(e): State<Estado>, Dispositivo(d): Dispositivo, Path(id): Path<String>) -> Result<StatusCode, ErrorApi> {
    id_valido(&id)?;
    let db = e.db.clone();
    let n = bloqueante(move || db.con(|c| c.execute("DELETE FROM viajes WHERE id = ?1 AND dispositivo_id = ?2", params![id, d]))).await??;
    if n == 0 { Err(Fallo::NoExiste.into()) } else { Ok(StatusCode::NO_CONTENT) }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn fila(vence: i64, llego: Option<i64>) -> Fila {
        Fila { id: "0".repeat(16), dispositivo: 1, clave_hash: String::new(), creado: 0, vence, llego, lat: None, lon: None, ubicado: None }
    }

    #[test]
    fn estados_del_viaje() {
        assert_eq!(fila(100, None).estado(50), EstadoViaje::EnCamino);
        assert_eq!(fila(100, None).estado(100), EstadoViaje::Vencido);
        assert_eq!(fila(100, Some(40)).estado(50), EstadoViaje::Llego);
        assert_eq!(fila(100, Some(140)).se_borra(), 140 + BORRAR_TRAS_SEG);
        assert_eq!(fila(100, None).se_borra(), 100 + BORRAR_TRAS_SEG);
    }

    #[test]
    fn redondea_a_unos_100_metros() {
        let p = redondear(Punto { lat: -33.437_849, lon: -70.650_512 });
        assert_eq!((p.lat, p.lon), (-33.438, -70.651));
    }

    #[test]
    fn ids_y_claves_al_azar() {
        let (a, b) = (al_azar(16), al_azar(16));
        assert!(es_hex(&a, 32) && es_hex(&b, 32));
        assert_ne!(a, b);
        assert!(iguales(&hash_clave(&a), &hash_clave(&a)));
        assert!(!iguales(&hash_clave(&a), &hash_clave(&b)));
        assert!(!es_hex("ABCDEF0123456789", 16), "solo minúsculas");
    }
}
