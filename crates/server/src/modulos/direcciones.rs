//! Buscar una dirección escrita, para marcar dónde estás sin GPS.
//!
//! - Pide cuenta, igual que marcar el punto a mano en un computador.
//! - Pregunta el servidor, no el navegador: OpenStreetMap (Nominatim) recibe el
//!   texto escrito y nada de quien lo escribió. Lo buscado no se guarda en la
//!   base ni en los registros; queda un rato en memoria, sin dueño.
//! - Nominatim permite una consulta por segundo y no autocompletar: se busca al
//!   apretar el botón, de a una, y con tope por cuenta.

use crate::api::{Dispositivo, ErrorApi, bloqueante, limitar};
use crate::estado::Estado;
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sospechoso_core::limitador::{Cubeta, Limitador};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::sync::{Mutex as Turno, Semaphore};

const POR_DEFECTO: &str = "https://nominatim.openstreetmap.org/search";
const ENTRE_CONSULTAS: Duration = Duration::from_millis(1500);
/// Cuántas personas pueden esperar turno a la vez.
const EN_FILA: usize = 5;
const RECUERDO: Duration = Duration::from_secs(24 * 3600);
const MAX_RECUERDOS: usize = 500;
const MAX_RESPUESTA: usize = 256 * 1024;

type Recuerdos = HashMap<String, (Instant, Vec<Direccion>)>;

static FILA: Semaphore = Semaphore::const_new(EN_FILA);
static ULTIMA: LazyLock<Turno<Option<Instant>>> = LazyLock::new(|| Turno::new(None));
static RECUERDOS: LazyLock<Mutex<Recuerdos>> = LazyLock::new(Default::default);
static LIMITE: LazyLock<Mutex<Limitador<i64>>> = LazyLock::new(|| Mutex::new(Limitador::new(Cubeta { capacidad: 12.0, por_segundo: 1.0 / 60.0 })));

pub fn rutas() -> Router<Estado> {
    Router::new().route("/direcciones", post(buscar))
}

/// `SOSPECHOSO_DIRECCIONES_URL`: otro Nominatim (uno propio, por ejemplo), o `no` para apagarlo.
fn servicio() -> Option<String> {
    match std::env::var("SOSPECHOSO_DIRECCIONES_URL") {
        Ok(v) if v.trim() == "no" => None,
        Ok(v) if !v.trim().is_empty() => Some(v.trim().to_string()),
        _ => Some(POR_DEFECTO.into()),
    }
}

fn cliente() -> Option<&'static reqwest::Client> {
    static HTTP: OnceLock<Option<reqwest::Client>> = OnceLock::new();
    HTTP.get_or_init(|| {
        // Nominatim pide que cada aplicación se identifique.
        let agente = match std::env::var("SOSPECHOSO_ORIGEN") {
            Ok(o) if o.starts_with("https://") => format!("SOSpechoso/{} (+{o})", env!("CARGO_PKG_VERSION")),
            _ => format!("SOSpechoso/{}", env!("CARGO_PKG_VERSION")),
        };
        reqwest::Client::builder().user_agent(agente).timeout(Duration::from_secs(6)).redirect(reqwest::redirect::Policy::none()).build().ok()
    })
    .as_ref()
}

#[derive(Deserialize)]
struct Pedido {
    texto: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Direccion {
    nombre: String,
    detalle: String,
    lat: f64,
    lon: f64,
    /// ¿Trae el número? Si no, es la calle y hay que correr el punto.
    exacta: bool,
}

fn ordenar(texto: &str) -> Option<String> {
    let t = texto.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    (4..=120).contains(&t.chars().count()).then_some(t)
}

fn leer(v: &Value) -> Vec<Direccion> {
    let numero = |x: &Value| x.as_str().and_then(|s| s.parse::<f64>().ok()).or_else(|| x.as_f64());
    let mut lista: Vec<Direccion> = Vec::new();
    for x in v.as_array().into_iter().flatten() {
        let (Some(lat), Some(lon)) = (numero(&x["lat"]), numero(&x["lon"])) else { continue };
        if !(-90.0..=-17.0).contains(&lat) || !(-110.0..=-53.0).contains(&lon) {
            continue;
        }
        let a = &x["address"];
        let uno = |claves: &[&str]| claves.iter().find_map(|k| a[*k].as_str()).map(str::to_string);
        let casa = uno(&["house_number"]);
        let calle = uno(&["road", "pedestrian", "footway"]);
        let nombre = match (&calle, &casa) {
            (Some(c), Some(n)) => format!("{c} {n}"),
            (Some(c), None) => c.clone(),
            _ => x["display_name"].as_str().unwrap_or_default().split(',').next().unwrap_or_default().trim().to_string(),
        };
        if nombre.is_empty() {
            continue;
        }
        let mut partes: Vec<String> = [uno(&["suburb", "neighbourhood"]), uno(&["city", "town", "village", "municipality"]), uno(&["state"])].into_iter().flatten().collect();
        partes.dedup();
        let d = Direccion { nombre, detalle: partes.join(", "), lat, lon, exacta: casa.is_some() };
        // Una calle larga viene en varios tramos: con uno por comuna basta.
        if !lista.iter().any(|y| y.nombre == d.nombre && y.detalle == d.detalle) {
            lista.push(d);
        }
    }
    lista
}

fn codificar(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

fn no_disponible() -> ErrorApi {
    ErrorApi::new(StatusCode::SERVICE_UNAVAILABLE, "No pudimos buscar la dirección ahora. Marca el punto en el mapa.")
}

async fn consultar(base: &str, texto: &str) -> Result<Vec<Direccion>, ErrorApi> {
    let _puesto = FILA.try_acquire().map_err(|_| ErrorApi::new(StatusCode::SERVICE_UNAVAILABLE, "Hay mucha gente buscando. Prueba de nuevo en unos segundos."))?;
    let mut ultima = ULTIMA.lock().await;
    if let Some(falta) = ultima.and_then(|u| ENTRE_CONSULTAS.checked_sub(u.elapsed())) {
        tokio::time::sleep(falta).await;
    }
    *ultima = Some(Instant::now());
    drop(ultima);
    let url = format!("{base}?format=jsonv2&addressdetails=1&limit=8&countrycodes=cl&accept-language=es&q={}", codificar(texto));
    let mut r = cliente().ok_or_else(no_disponible)?.get(url).send().await.map_err(|_| no_disponible())?;
    if !r.status().is_success() {
        tracing::warn!("direcciones: el servicio respondió {}", r.status());
        return Err(no_disponible());
    }
    let mut cuerpo = Vec::new();
    while let Some(t) = r.chunk().await.map_err(|_| no_disponible())? {
        if cuerpo.len() + t.len() > MAX_RESPUESTA {
            return Err(no_disponible());
        }
        cuerpo.extend_from_slice(&t);
    }
    Ok(leer(&serde_json::from_slice(&cuerpo).map_err(|_| no_disponible())?))
}

async fn buscar(State(e): State<Estado>, Dispositivo(d): Dispositivo, Json(p): Json<Pedido>) -> Result<Json<Value>, ErrorApi> {
    let base = servicio().ok_or_else(no_disponible)?;
    let db = e.db.clone();
    let cuenta = bloqueante(move || db.con(|c| crate::identidad::cuenta_de_dispositivo(c, d))).await??;
    if cuenta.is_none() && crate::defensa::con_cuentas() {
        return Err(ErrorApi::con_detalle(
            StatusCode::FORBIDDEN,
            "Para escribir tu dirección necesitas una cuenta.",
            serde_json::json!({ "codigo": "cuenta_requerida", "motivo": "lugar" }),
        ));
    }
    let texto = ordenar(&p.texto).ok_or_else(|| ErrorApi::new(StatusCode::UNPROCESSABLE_ENTITY, "Escribe la calle, el número y la comuna."))?;
    // Las cuentas y los teléfonos no comparten contador.
    limitar(&LIMITE, cuenta.unwrap_or(-d))?;
    let previo = {
        let m = RECUERDOS.lock().unwrap_or_else(|e| e.into_inner());
        m.get(&texto).filter(|(t, _)| t.elapsed() < RECUERDO).map(|(_, r)| r.clone())
    };
    let lista = match previo {
        Some(r) => r,
        None => {
            let r = consultar(&base, &texto).await?;
            let mut m = RECUERDOS.lock().unwrap_or_else(|e| e.into_inner());
            if m.len() >= MAX_RECUERDOS {
                m.clear();
            }
            m.insert(texto, (Instant::now(), r.clone()));
            r
        }
    };
    Ok(Json(serde_json::json!({ "resultados": lista })))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn limpia_lo_escrito_y_rechaza_lo_que_no_es_direccion() {
        assert_eq!(ordenar("  Av.  Matta\n 1234, Santiago ").as_deref(), Some("av. matta 1234, santiago"));
        assert_eq!(ordenar("abc"), None);
        assert_eq!(ordenar(&"a".repeat(121)), None);
    }

    #[test]
    fn lee_la_respuesta_y_junta_los_tramos() {
        let v = serde_json::json!([
            { "lat": "-33.45", "lon": "-70.65", "display_name": "x", "address": { "road": "Avenida Matta", "house_number": "1234", "city": "Santiago", "state": "Región Metropolitana" } },
            { "lat": "-33.46", "lon": "-70.65", "address": { "road": "Avenida Matta", "city": "Santiago" } },
            { "lat": "-33.47", "lon": "-70.65", "address": { "road": "Avenida Matta", "city": "Santiago" } },
            { "lat": "40.4", "lon": "-3.7", "address": { "road": "Gran Vía" } },
            { "lat": "nada", "lon": "-70.65" }
        ]);
        let r = leer(&v);
        assert_eq!(r.len(), 2, "{r:?}");
        assert_eq!((r[0].nombre.as_str(), r[0].exacta), ("Avenida Matta 1234", true));
        assert_eq!((r[1].detalle.as_str(), r[1].exacta), ("Santiago", false));
        assert!(leer(&Value::Null).is_empty());
    }
}
