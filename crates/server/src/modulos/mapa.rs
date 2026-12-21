//! Mapa de la cuadra: de dónde salen las calles y alertas en vivo para tus lugares.
//!
//! Las calles se dibujan con teselas vectoriales (esquema OpenMapTiles). Por
//! defecto vienen de OpenFreeMap; un municipio puede autohospedarlas con
//! `SOSPECHOSO_TESELAS`. El host de teselas ve qué zona del mapa miras: por eso
//! se puede cambiar.
//!
//! Mis lugares (Casa, Trabajo...) se guardan solo en el teléfono. Para avisar en
//! vivo lo que pasa cerca de ellos, la app abre una sola conexión con hasta
//! `MAX_ZONAS` zonas redondeadas a unos 100 m. El servidor las usa en memoria
//! para filtrar mientras la conexión siga abierta y no las guarda.

use crate::api::{ErrorApi, EventoVivo};
use crate::identidad::sesion::IpLimite;
use crate::estado::Estado;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::routing::get;
use axum::{Json, Router};
use futures_util::Stream;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use sospechoso_core::geo::Punto;
use std::convert::Infallible;
use std::sync::OnceLock;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;

pub const TESELAS_OPENFREEMAP: &str = "https://tiles.openfreemap.org/planet";
const GLIFOS_OPENFREEMAP: &str = "https://tiles.openfreemap.org/fonts/{fontstack}/{range}.pbf";
const ATRIBUCION_OPENFREEMAP: &str = "<a href=\"https://openfreemap.org\">OpenFreeMap</a> · <a href=\"https://www.openmaptiles.org/\">© OpenMapTiles</a> · Datos de <a href=\"https://www.openstreetmap.org/copyright\">© colaboradores de OpenStreetMap</a>";
const ATRIBUCION_OSM: &str = "Datos de <a href=\"https://www.openstreetmap.org/copyright\">© colaboradores de OpenStreetMap</a>";

/// Tú más hasta 5 lugares.
pub const MAX_ZONAS: usize = 6;

pub fn rutas() -> Router<Estado> {
    Router::new().route("/mapa/config", get(config)).route("/mapa/eventos", get(eventos))
}

pub fn esquema(_c: &Connection) -> rusqlite::Result<()> {
    // Nada que guardar: los lugares viven solo en el teléfono.
    Ok(())
}

// ---------- de dónde salen las calles ----------

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ConfigMapa {
    /// false si el servidor apagó el mapa (`SOSPECHOSO_TESELAS=no`).
    pub activo: bool,
    /// URL de un TileJSON o plantilla `{z}/{x}/{y}` de teselas vectoriales OpenMapTiles.
    /// Puede ser relativa al servidor (`/teselas/planet`).
    pub teselas: String,
    /// Plantilla de glifos con `{fontstack}` y `{range}`.
    pub glifos: String,
    pub atribucion: String,
    /// true si las teselas no vienen de OpenFreeMap.
    pub propio: bool,
}

fn url_valida(u: &str) -> bool {
    (u.starts_with("https://") || u.starts_with("http://") || (u.starts_with('/') && !u.starts_with("//")))
        && !u.chars().any(|c| c.is_whitespace() || c == '"' || c == '<' || c == '>')
}

/// Origen (`https://host:puerto`) de una URL absoluta; vacío si es relativa.
fn origen(u: &str) -> &str {
    let Some(i) = u.find("://") else { return "" };
    match u[i + 3..].find('/') {
        Some(j) => &u[..i + 3 + j],
        None => u,
    }
}

/// Arma la configuración desde las variables de entorno (o sus valores de prueba).
pub fn config_desde(teselas: Option<&str>, glifos: Option<&str>, atribucion: Option<&str>) -> ConfigMapa {
    let limpio = |v: Option<&str>| v.map(str::trim).filter(|v| !v.is_empty()).map(str::to_string);
    let mut teselas = limpio(teselas).unwrap_or_else(|| TESELAS_OPENFREEMAP.to_string());
    if matches!(teselas.to_lowercase().as_str(), "no" | "apagado" | "off" | "0" | "false") {
        return ConfigMapa { activo: false, teselas: String::new(), glifos: String::new(), atribucion: String::new(), propio: true };
    }
    if !url_valida(&teselas) {
        tracing::warn!("SOSPECHOSO_TESELAS no es una URL válida; uso OpenFreeMap");
        teselas = TESELAS_OPENFREEMAP.to_string();
    }
    let propio = !teselas.starts_with("https://tiles.openfreemap.org/");
    let glifos = match limpio(glifos).filter(|g| url_valida(g) && g.contains("{fontstack}") && g.contains("{range}")) {
        Some(g) => g,
        None if !propio => GLIFOS_OPENFREEMAP.to_string(),
        None => format!("{}/fonts/{{fontstack}}/{{range}}.pbf", origen(&teselas)),
    };
    let atribucion = limpio(atribucion).unwrap_or_else(|| (if propio { ATRIBUCION_OSM } else { ATRIBUCION_OPENFREEMAP }).to_string());
    ConfigMapa { activo: true, teselas, glifos, atribucion, propio }
}

fn config_actual() -> &'static ConfigMapa {
    static CONFIG: OnceLock<ConfigMapa> = OnceLock::new();
    CONFIG.get_or_init(|| {
        let v = |k: &str| std::env::var(k).ok();
        config_desde(v("SOSPECHOSO_TESELAS").as_deref(), v("SOSPECHOSO_GLIFOS").as_deref(), v("SOSPECHOSO_TESELAS_ATRIBUCION").as_deref())
    })
}

async fn config() -> Json<&'static ConfigMapa> {
    Json(config_actual())
}

// ---------- alertas en vivo para varios lugares ----------

/// Lee `lat,lon,radio;lat,lon,radio...`. Redondea a unos 100 m (el servidor no
/// necesita más) y acota el radio entre 100 m y 5 km.
pub fn leer_zonas(s: &str) -> Result<Vec<(Punto, f64)>, &'static str> {
    let mut zonas = Vec::new();
    for parte in s.split(';').map(str::trim).filter(|p| !p.is_empty()) {
        let nums: Vec<f64> = parte.split(',').map(|x| x.trim().parse::<f64>()).collect::<Result<_, _>>().map_err(|_| "Zona inválida")?;
        let (lat, lon, radio) = match nums[..] {
            [lat, lon] => (lat, lon, 1500.0),
            [lat, lon, radio] if radio.is_finite() => (lat, lon, radio),
            _ => return Err("Zona inválida"),
        };
        let p = Punto::new((lat * 1000.0).round() / 1000.0, (lon * 1000.0).round() / 1000.0).ok_or("Ubicación inválida")?;
        zonas.push((p, radio.clamp(100.0, 5000.0)));
        if zonas.len() > MAX_ZONAS {
            return Err("Demasiadas zonas");
        }
    }
    if zonas.is_empty() {
        return Err("Faltan zonas");
    }
    Ok(zonas)
}

/// La zona más cercana que contiene el punto: (índice, distancia en metros).
pub fn zona_de(zonas: &[(Punto, f64)], p: &Punto) -> Option<(usize, f64)> {
    zonas
        .iter()
        .enumerate()
        .map(|(i, (z, r))| (i, z.distancia_m(p), *r))
        .filter(|(_, d, r)| d <= r)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, d, _)| (i, d))
}

#[derive(Deserialize)]
struct Zonas {
    zonas: String,
}

/// Como /eventos, pero para varias zonas a la vez. Cada evento trae `zona`:
/// el índice de la zona más cercana que lo contiene, en el orden pedido.
async fn eventos(State(e): State<Estado>, IpLimite(ip): IpLimite, Query(q): Query<Zonas>) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, ErrorApi> {
    let zonas = leer_zonas(&q.zonas).map_err(|m| ErrorApi::new(StatusCode::BAD_REQUEST, m))?;
    let cupo = e.vivas.entrar(ip)?;
    let flujo = BroadcastStream::new(e.eventos.subscribe()).filter_map(move |m| {
        let _cupo = &cupo;
        let ev: EventoVivo = m.ok()?;
        Some(Ok(evento_para(&zonas, ev)?))
    });
    Ok(Sse::new(flujo).keep_alive(KeepAlive::default()))
}

fn evento_para(zonas: &[(Punto, f64)], mut ev: EventoVivo) -> Option<Event> {
    let punto = Punto { lat: ev.incidente.lat, lon: ev.incidente.lon };
    let (i, d) = zona_de(zonas, &punto)?;
    ev.incidente.distancia_m = Some(d.round() as u32);
    ev.incidente.rumbo = Some(zonas[i].0.rumbo_grados(&punto).round() as u16 % 360);
    ev.incidente.mio = false;
    let mut v = serde_json::to_value(&ev).ok()?;
    v["zona"] = serde_json::json!(i);
    Some(Event::default().event(ev.tipo).data(v.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn por_defecto_usa_openfreemap() {
        let c = config_desde(None, None, None);
        assert!(c.activo && !c.propio);
        assert_eq!(c.teselas, TESELAS_OPENFREEMAP);
        assert!(c.glifos.starts_with("https://tiles.openfreemap.org/fonts/"));
        assert!(c.atribucion.contains("OpenStreetMap"));
        assert_eq!(config_desde(Some("  "), None, None), c);
    }

    #[test]
    fn un_municipio_puede_autohospedar() {
        let c = config_desde(Some("https://mapas.muni.cl/planet"), None, None);
        assert!(c.activo && c.propio);
        assert_eq!(c.glifos, "https://mapas.muni.cl/fonts/{fontstack}/{range}.pbf");
        assert!(c.atribucion.contains("OpenStreetMap"));
        let c = config_desde(Some("/teselas/planet"), Some("/glifos/{fontstack}/{range}.pbf"), Some("Municipio"));
        assert_eq!((c.teselas.as_str(), c.glifos.as_str(), c.atribucion.as_str()), ("/teselas/planet", "/glifos/{fontstack}/{range}.pbf", "Municipio"));
    }

    #[test]
    fn se_puede_apagar_y_no_acepta_basura() {
        assert!(!config_desde(Some("no"), None, None).activo);
        assert_eq!(config_desde(Some("javascript:alert(1)"), None, None).teselas, TESELAS_OPENFREEMAP);
        assert_eq!(config_desde(Some("//otro.cl/x"), None, None).teselas, TESELAS_OPENFREEMAP);
        let c = config_desde(Some("https://mapas.muni.cl/planet"), Some("https://x.cl/sin-plantilla"), None);
        assert_eq!(c.glifos, "https://mapas.muni.cl/fonts/{fontstack}/{range}.pbf");
    }

    #[test]
    fn lee_zonas_redondeadas_y_acotadas() {
        let z = leer_zonas("-33.43781,-70.65049,1500;-33.45,-70.6,99999;-33.5,-70.7").unwrap();
        assert_eq!(z.len(), 3);
        assert_eq!((z[0].0.lat, z[0].0.lon), (-33.438, -70.65));
        assert_eq!(z[1].1, 5000.0);
        assert_eq!(z[2].1, 1500.0);
        assert!(leer_zonas("").is_err());
        assert!(leer_zonas("-33.4,abc").is_err());
        assert!(leer_zonas("-33.4,-70.6,1,2").is_err());
        assert!(leer_zonas("-95,-70.6").is_err());
        assert!(leer_zonas(&["-33.4,-70.6"; MAX_ZONAS + 1].join(";")).is_err());
    }

    #[test]
    fn elige_la_zona_mas_cercana_que_lo_contiene() {
        let zonas = leer_zonas("-33.4378,-70.6505,500;-33.4400,-70.6505,3000").unwrap();
        let cerca_de_la_primera = Punto { lat: -33.4380, lon: -70.6505 };
        assert_eq!(zona_de(&zonas, &cerca_de_la_primera).map(|(i, _)| i), Some(0));
        let lejos = Punto { lat: -33.4600, lon: -70.6505 };
        assert_eq!(zona_de(&zonas, &lejos).map(|(i, _)| i), Some(1));
        assert!(zona_de(&zonas, &Punto { lat: -33.6, lon: -70.6505 }).is_none());
    }

    #[tokio::test]
    async fn rutas_responden() {
        use axum::body::Body;
        use axum::http::Request;
        use http_body_util::BodyExt;
        use tower::ServiceExt;
        let app = crate::crear_app(Estado::con(crate::db::Db::en_memoria(), sospechoso_ai::Asistente::Reglas));
        let res = app.clone().oneshot(Request::get("/api/v1/mapa/config").body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        let csp = res.headers().get("content-security-policy").unwrap().to_str().unwrap().to_string();
        let cuerpo: serde_json::Value = serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
        let teselas = cuerpo["teselas"].as_str().unwrap();
        if teselas.starts_with("https://") {
            assert!(csp.contains(super::origen(teselas)), "la CSP debe permitir el host de teselas");
        }
        assert!(csp.contains("worker-src 'self' blob:"));
        let res = app.clone().oneshot(Request::get("/api/v1/mapa/eventos?zonas=nada").body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(res.status(), StatusCode::BAD_REQUEST);
        let res = app.oneshot(Request::get("/api/v1/mapa/eventos?zonas=-33.4378,-70.6505,1500").body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers().get("content-type").unwrap(), "text/event-stream");
    }
}
