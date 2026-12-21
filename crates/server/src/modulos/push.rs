//! Alertas con la app cerrada: Web Push estándar y cifrado, sin depender de Google.
//!
//! - **VAPID (RFC 8292):** el servidor se identifica ante el servicio de push con
//!   un par de claves P-256. Se crea al primer arranque y queda en la base, o se
//!   fija con `SOSPECHOSO_VAPID_PRIVADA`. `GET /push/clave` entrega la pública.
//! - **Cifrado aes128gcm (RFC 8291):** con `web-push-native` (puro Rust). El
//!   servicio de push (Mozilla, Apple, Google o una distribuidora UnifiedPush como
//!   ntfy) solo transporta bytes cifrados: no ve el aviso.
//! - **Consentimiento:** el teléfono manda hasta 6 zonas (se redondean a ~100 m),
//!   un perfil y un horario tranquilo. Se borra con `DELETE`, al borrar el
//!   dispositivo, si el servicio responde 404 o 410, o tras 90 días sin abrir la app.
//! - **Envío:** una tarea escucha `estado.eventos` y avisa solo lo nuevo o lo que
//!   se vuelve urgente, con contenido mínimo y nunca la ubicación exacta.
//!
//! Detalle, privacidad y plan para Android con UnifiedPush en `docs/push.md`.

use crate::api::{Dispositivo, ErrorApi, EventoVivo, IncidentePublico, bloqueante, limitar};
use crate::db::{Db, transaccion};
use crate::estado::{Estado, ahora};
use crate::modulos::mapa;
use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, Uri, header};
use axum::routing::{get, post};
use axum::{Json, Router};
use base64ct::{Base64UrlUnpadded, Encoding};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sospechoso_core::{Familia, emergencia};
use sospechoso_core::geo::Punto;
use sospechoso_core::incidente::Estado as EstadoInc;
use sospechoso_core::limitador::{Cubeta, Limitador};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tokio::sync::Semaphore;
use tokio::sync::broadcast::error::RecvError;
use web_push_native::jwt_simple::algorithms::{ECDSAP256PublicKeyLike, ES256KeyPair};
use web_push_native::{Auth, WebPushBuilder, p256};

/// Perfil normal: hasta 3 avisos al día que no son urgencias.
pub const TOPE_NORMAL: u32 = 3;
/// Perfil alerta: todo, con un techo para que un abuso no inunde teléfonos.
pub const TOPE_ALERTA: u32 = 20;
/// Urgencias al día por suscripción. Pasan el horario tranquilo; el techo es contra abusos.
pub const TOPE_URGENTES: u32 = 12;
pub const ZONA_HORARIA: &str = "America/Santiago";
const MAX_ENDPOINT: usize = 1024;
const INTENTOS: u32 = 3;
/// Tras tantos envíos fallidos seguidos, la suscripción se da por muerta.
const MAX_FALLOS: i64 = 10;
/// Una urgencia que no llega en 30 minutos ya no sirve: el servicio la descarta.
const TTL_URGENTE: u64 = 30 * 60;
const TTL_NORMAL: u64 = 6 * 3600;
const TTL_PRUEBA: u64 = 10 * 60;
/// Un aviso que se vuelve urgente (por ejemplo, deja de parecer rumor) se avisa
/// solo si es reciente.
const VENTANA_URGENTE: i64 = 2 * 3600;
/// Si la app no se abre en 90 días, se borra la suscripción y con ella las zonas.
const RETENCION_SUSCRIPCION: i64 = 90 * 24 * 3600;
/// Qué suscripción recibió qué aviso (para contar «Ya pasó»): se olvida a los 3 días.
const RETENCION_ENTREGA: i64 = 3 * 24 * 3600;
const CONTACTO_POR_DEFECTO: &str = "mailto:push@sospechoso.invalid";
const NO_DISPONIBLE: &str = "Las alertas con la app cerrada no están disponibles en este servidor";
/// Líneas (familias) que se pueden elegir; por defecto, todas.
pub const LINEAS: [&str; 5] = ["delito", "emergencia", "convivencia", "mascotas", "barrio"];

const ESQUEMA: &str = "
CREATE TABLE IF NOT EXISTS push_claves(
  id INTEGER PRIMARY KEY CHECK (id = 1),
  privada TEXT NOT NULL,
  creado INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS push_suscripciones(
  id INTEGER PRIMARY KEY,
  dispositivo_id INTEGER NOT NULL UNIQUE REFERENCES dispositivos(id) ON DELETE CASCADE,
  endpoint TEXT NOT NULL UNIQUE,
  p256dh TEXT NOT NULL,
  auth TEXT NOT NULL,
  zonas TEXT NOT NULL,
  lat_min REAL NOT NULL,
  lat_max REAL NOT NULL,
  lon_min REAL NOT NULL,
  lon_max REAL NOT NULL,
  perfil TEXT NOT NULL,
  silencio_desde INTEGER,
  silencio_hasta INTEGER,
  zona_horaria TEXT NOT NULL,
  lineas TEXT NOT NULL DEFAULT 'delito,emergencia,convivencia,mascotas,barrio',
  dia TEXT NOT NULL DEFAULT '',
  normales_hoy INTEGER NOT NULL DEFAULT 0,
  urgentes_hoy INTEGER NOT NULL DEFAULT 0,
  fallos INTEGER NOT NULL DEFAULT 0,
  creado INTEGER NOT NULL,
  actualizado INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS push_suscripciones_caja ON push_suscripciones(lat_min, lat_max);
CREATE TABLE IF NOT EXISTS push_avisados(
  incidente_id INTEGER PRIMARY KEY REFERENCES incidentes(id) ON DELETE CASCADE,
  nivel INTEGER NOT NULL,
  cerrado INTEGER NOT NULL DEFAULT 0,
  t INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS push_entregas(
  suscripcion_id INTEGER NOT NULL REFERENCES push_suscripciones(id) ON DELETE CASCADE,
  incidente_id INTEGER NOT NULL REFERENCES incidentes(id) ON DELETE CASCADE,
  t INTEGER NOT NULL,
  PRIMARY KEY(suscripcion_id, incidente_id)
);
";

pub fn rutas() -> Router<Estado> {
    Router::new()
        .route("/push/clave", get(clave))
        .route("/push/suscripciones", get(ver).post(suscribir).delete(desuscribir))
        .route("/push/prueba", post(prueba))
}

/// Tablas y, la primera vez, el par de claves VAPID del servidor.
pub fn esquema(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(ESQUEMA)?;
    let con_lineas: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM pragma_table_info('push_suscripciones') WHERE name = 'lineas')", [], |r| r.get(0))?;
    if !con_lineas {
        c.execute_batch("ALTER TABLE push_suscripciones ADD COLUMN lineas TEXT NOT NULL DEFAULT 'delito,emergencia,convivencia,mascotas,barrio'")?;
    }
    let hay: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM push_claves WHERE id = 1)", [], |r| r.get(0))?;
    if !hay {
        let par = ES256KeyPair::generate();
        c.execute(
            "INSERT OR IGNORE INTO push_claves(id, privada, creado) VALUES (1, ?1, ?2)",
            params![Base64UrlUnpadded::encode_string(&par.to_bytes()), ahora()],
        )?;
    }
    Ok(())
}

// ---------- claves ----------

fn decodificar(s: &str) -> Option<Vec<u8>> {
    Base64UrlUnpadded::decode_vec(s.trim().trim_end_matches('=')).ok()
}

fn par_desde(b64: &str) -> Option<ES256KeyPair> {
    ES256KeyPair::from_bytes(&decodificar(b64)?).ok()
}

/// El par VAPID en uso: el de `SOSPECHOSO_VAPID_PRIVADA` si existe, si no el de la base.
pub fn par_vapid(c: &Connection) -> Result<ES256KeyPair, String> {
    if let Ok(v) = std::env::var("SOSPECHOSO_VAPID_PRIVADA")
        && !v.trim().is_empty()
    {
        return par_desde(&v).ok_or_else(|| "SOSPECHOSO_VAPID_PRIVADA no es una clave P-256 en base64url".to_string());
    }
    let privada: String = c
        .query_row("SELECT privada FROM push_claves WHERE id = 1", [], |r| r.get(0))
        .map_err(|e| format!("sin clave VAPID: {e}"))?;
    par_desde(&privada).ok_or_else(|| "la clave VAPID guardada está dañada".to_string())
}

/// Clave pública sin comprimir (65 bytes) en base64url: la `applicationServerKey` del navegador.
pub fn clave_publica(par: &ES256KeyPair) -> String {
    Base64UrlUnpadded::encode_string(&par.public_key().public_key().to_bytes_uncompressed())
}

fn contacto() -> String {
    match std::env::var("SOSPECHOSO_VAPID_CONTACTO") {
        Ok(v) if v.starts_with("mailto:") || v.starts_with("https://") => v,
        _ => CONTACTO_POR_DEFECTO.to_string(),
    }
}

// ---------- a quién se le puede enviar ----------

/// `permitir_local` (variable `SOSPECHOSO_PUSH_PERMITIR_LOCAL=1`) acepta http y
/// direcciones locales: solo para probar con un receptor propio, nunca en producción.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Politica {
    pub permitir_local: bool,
}

impl Politica {
    pub fn del_entorno() -> Politica {
        let v = std::env::var("SOSPECHOSO_PUSH_PERMITIR_LOCAL").unwrap_or_default();
        Politica { permitir_local: matches!(v.trim(), "1" | "si" | "sí" | "true") }
    }
}

fn politica() -> Politica {
    static P: OnceLock<Politica> = OnceLock::new();
    *P.get_or_init(Politica::del_entorno)
}

/// Solo https hacia un nombre de dominio público: el servidor hace POST a esta
/// dirección, así que no puede apuntar a la red interna.
pub fn endpoint_valido(s: &str, permitir_local: bool) -> Result<Uri, &'static str> {
    const MAL: &str = "La dirección de la suscripción no es válida";
    if s.len() > MAX_ENDPOINT || s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(MAL);
    }
    let uri: Uri = s.parse().map_err(|_| MAL)?;
    match uri.scheme_str() {
        Some("https") => {}
        Some("http") if permitir_local => {}
        _ => return Err("La suscripción debe usar https"),
    }
    let autoridad = uri.authority().ok_or(MAL)?;
    if autoridad.as_str().contains('@') {
        return Err(MAL);
    }
    let host = autoridad.host().trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
    if host.is_empty() {
        return Err(MAL);
    }
    if !permitir_local {
        let local = host.parse::<IpAddr>().is_ok()
            || !host.contains('.')
            || host.ends_with('.')
            || [".localhost", ".local", ".internal", ".lan", ".home.arpa", ".localdomain", ".invalid", ".test"]
                .iter()
                .any(|f| host.ends_with(f));
        if local {
            return Err("La suscripción debe apuntar a un servicio de push público");
        }
    }
    Ok(uri)
}

fn es_publica(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let o = v.octets();
            !(v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || v.is_unspecified()
                || v.is_broadcast()
                || v.is_documentation()
                || v.is_multicast()
                || o[0] == 0
                || o[0] >= 240
                || (o[0] == 100 && (o[1] & 0xc0) == 64))
        }
        IpAddr::V6(v) => {
            if let Some(m) = v.to_ipv4_mapped() {
                return es_publica(IpAddr::V4(m));
            }
            let s = v.segments();
            !(v.is_loopback() || v.is_unspecified() || v.is_multicast() || (s[0] & 0xfe00) == 0xfc00 || (s[0] & 0xffc0) == 0xfe80)
        }
    }
}

/// Resuelve nombres y descarta direcciones privadas: así un nombre que apunta a
/// la red interna (o cambia a último momento) no sirve para atacarla.
struct SoloPublicas;

impl reqwest::dns::Resolve for SoloPublicas {
    fn resolve(&self, nombre: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = nombre.as_str().to_string();
        Box::pin(async move {
            let todas = tokio::net::lookup_host((host.as_str(), 443)).await?;
            let publicas: Vec<SocketAddr> = todas.filter(|a| es_publica(a.ip())).collect();
            if publicas.is_empty() {
                return Err("el servicio de push no tiene direcciones públicas".into());
            }
            Ok(Box::new(publicas.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

fn cliente(politica: Politica) -> Result<reqwest::Client, String> {
    static CLIENTES: [OnceLock<reqwest::Client>; 2] = [const { OnceLock::new() }; 2];
    let celda = &CLIENTES[politica.permitir_local as usize];
    if let Some(c) = celda.get() {
        return Ok(c.clone());
    }
    let mut b = reqwest::Client::builder()
        .user_agent(concat!("SOSpechoso/", env!("CARGO_PKG_VERSION"), " (web push)"))
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(5))
        .timeout(Duration::from_secs(15));
    if !politica.permitir_local {
        b = b.dns_resolver(Arc::new(SoloPublicas));
    }
    let c = b.build().map_err(|e| format!("cliente https: {e}"))?;
    Ok(celda.get_or_init(|| c).clone())
}

fn claves_validas(p256dh: &str, auth: &str) -> Result<(p256::PublicKey, Auth), &'static str> {
    const MAL: &str = "Las claves del navegador no son válidas";
    let publica = decodificar(p256dh)
        .filter(|b| b.len() == 65)
        .and_then(|b| p256::PublicKey::from_sec1_bytes(&b).ok())
        .ok_or(MAL)?;
    let auth = decodificar(auth).and_then(|b| Auth::try_from(b.as_slice()).ok()).ok_or(MAL)?;
    Ok((publica, auth))
}

// ---------- preferencias ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Perfil {
    /// Solo urgencias.
    Tranquilo,
    /// Urgencias y hasta 3 avisos al día de los que avisan al instante.
    #[default]
    Normal,
    /// Todo lo nuevo.
    Alerta,
}

impl Perfil {
    fn clave(self) -> &'static str {
        match self {
            Perfil::Tranquilo => "tranquilo",
            Perfil::Normal => "normal",
            Perfil::Alerta => "alerta",
        }
    }

    fn desde(s: &str) -> Perfil {
        match s {
            "tranquilo" => Perfil::Tranquilo,
            "alerta" => Perfil::Alerta,
            _ => Perfil::Normal,
        }
    }

    /// Avisos al día que no son urgencias.
    pub fn tope(self) -> u32 {
        match self {
            Perfil::Tranquilo => 0,
            Perfil::Normal => TOPE_NORMAL,
            Perfil::Alerta => TOPE_ALERTA,
        }
    }
}

/// Cómo pesa un aviso para decidir si interrumpe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clase {
    /// Robo en curso, encerrona, disparos, violencia, incendio o accidente.
    Urgente,
    /// Robo de vehículo o mascota perdida: sirve saberlo al tiro.
    Instante,
    /// El resto: llega a la app y al resumen de la semana.
    Comun,
}

pub fn clase_de(inc: &IncidentePublico) -> Clase {
    if inc.urgente {
        Clase::Urgente
    } else if inc.categoria.avisa_al_instante() {
        Clase::Instante
    } else {
        Clase::Comun
    }
}

/// Clave de la línea (familia) de un aviso, como la usa la app.
pub fn linea_de(f: Familia) -> &'static str {
    match f {
        Familia::Delito => "delito",
        Familia::Emergencia => "emergencia",
        Familia::Convivencia => "convivencia",
        Familia::Mascotas => "mascotas",
        Familia::Barrio => "barrio",
    }
}

/// La regla anti-spam completa. `normales` y `urgentes` son los ya enviados hoy.
pub fn permitido(perfil: Perfil, clase: Clase, en_silencio: bool, normales: u32, urgentes: u32) -> bool {
    match clase {
        Clase::Urgente => urgentes < TOPE_URGENTES,
        _ if en_silencio => false,
        Clase::Instante => normales < perfil.tope(),
        Clase::Comun => perfil == Perfil::Alerta && normales < perfil.tope(),
    }
}

/// ¿Cae `minuto` (desde medianoche) en el horario tranquilo? Puede cruzar la medianoche.
pub fn en_silencio(minuto: u16, silencio: Option<(u16, u16)>) -> bool {
    match silencio {
        None => false,
        Some((desde, hasta)) if desde < hasta => (desde..hasta).contains(&minuto),
        Some((desde, hasta)) => minuto >= desde || minuto < hasta,
    }
}

/// Fecha local (para el tope diario) y minuto del día en la zona horaria IANA.
pub fn reloj_local(t: i64, zona: &str) -> (String, u16) {
    let tz = jiff::tz::TimeZone::get(zona)
        .or_else(|_| jiff::tz::TimeZone::get(ZONA_HORARIA))
        .unwrap_or(jiff::tz::TimeZone::UTC);
    let Ok(ts) = jiff::Timestamp::from_second(t) else {
        return (String::new(), 0);
    };
    let z = ts.to_zoned_datetime(tz);
    (z.date().to_string(), z.hour() as u16 * 60 + z.minute() as u16)
}

fn minutos(s: &str) -> Option<u16> {
    let (h, m) = s.trim().split_once(':')?;
    if h.is_empty() || h.len() > 2 || m.len() != 2 {
        return None;
    }
    let (h, m): (u16, u16) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

fn hhmm(m: u16) -> String {
    format!("{:02}:{:02}", m / 60, m % 60)
}

/// Zonas en el formato de `mapa::leer_zonas`, que ya redondea a ~100 m y acota el radio.
fn zonas_texto(z: &[(Punto, f64)]) -> String {
    z.iter().map(|(p, r)| format!("{:.3},{:.3},{:.0}", p.lat, p.lon, r)).collect::<Vec<_>>().join(";")
}

/// Caja que contiene todas las zonas, para buscar candidatas con un índice.
fn caja(z: &[(Punto, f64)]) -> (f64, f64, f64, f64) {
    z.iter()
        .map(|(p, r)| p.caja(*r))
        .fold((f64::MAX, f64::MIN, f64::MAX, f64::MIN), |a, b| (a.0.min(b.0), a.1.max(b.1), a.2.min(b.2), a.3.max(b.3)))
}

// ---------- API ----------

#[derive(Debug, Deserialize)]
pub struct ClavesNavegador {
    pub p256dh: String,
    pub auth: String,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq)]
pub struct Zona {
    pub lat: f64,
    pub lon: f64,
    #[serde(default)]
    pub radio: Option<f64>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq)]
pub struct Silencio {
    pub desde: String,
    pub hasta: String,
}

/// Lo que manda la app. `claves` también se acepta como `keys`, tal cual sale de
/// `PushSubscription.toJSON()`.
#[derive(Debug, Deserialize)]
pub struct NuevaSuscripcion {
    pub endpoint: String,
    #[serde(alias = "keys")]
    pub claves: ClavesNavegador,
    pub zonas: Vec<Zona>,
    #[serde(default)]
    pub perfil: Perfil,
    #[serde(default)]
    pub silencio: Option<Silencio>,
    #[serde(default)]
    pub zona_horaria: Option<String>,
    /// De qué líneas avisar lo que no es urgencia (las urgencias llegan siempre).
    #[serde(default)]
    pub lineas: Option<Vec<String>>,
}

/// Suscripción validada y normalizada, lista para guardar.
#[derive(Debug, Clone)]
pub struct Valida {
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
    pub zonas: Vec<(Punto, f64)>,
    pub perfil: Perfil,
    pub silencio: Option<(u16, u16)>,
    pub zona_horaria: String,
    pub lineas: Vec<&'static str>,
}

pub fn validar(b: NuevaSuscripcion, politica: Politica) -> Result<Valida, &'static str> {
    endpoint_valido(&b.endpoint, politica.permitir_local)?;
    claves_validas(&b.claves.p256dh, &b.claves.auth)?;
    if b.zonas.is_empty() {
        return Err("Falta al menos una zona");
    }
    if b.zonas.len() > mapa::MAX_ZONAS {
        return Err("Puedes usar hasta 6 zonas");
    }
    let texto = b.zonas.iter().map(|z| format!("{},{},{}", z.lat, z.lon, z.radio.unwrap_or(1500.0))).collect::<Vec<_>>().join(";");
    let zonas = mapa::leer_zonas(&texto)?;
    let silencio = match b.silencio {
        None => None,
        Some(s) => {
            let (d, h) = minutos(&s.desde).zip(minutos(&s.hasta)).ok_or("El horario tranquilo debe ir en horas como 23:00")?;
            if d == h {
                return Err("El horario tranquilo debe empezar y terminar a horas distintas");
            }
            Some((d, h))
        }
    };
    let zona_horaria = b.zona_horaria.map(|z| z.trim().to_string()).filter(|z| !z.is_empty()).unwrap_or_else(|| ZONA_HORARIA.to_string());
    if zona_horaria.len() > 64 || jiff::tz::TimeZone::get(&zona_horaria).is_err() {
        return Err("Zona horaria desconocida");
    }
    let lineas = match b.lineas {
        None => LINEAS.to_vec(),
        Some(l) => {
            if l.iter().any(|x| !LINEAS.contains(&x.as_str())) {
                return Err("Línea desconocida");
            }
            LINEAS.into_iter().filter(|x| l.iter().any(|y| y == x)).collect()
        }
    };
    Ok(Valida {
        endpoint: b.endpoint,
        p256dh: b.claves.p256dh.trim().trim_end_matches('=').to_string(),
        auth: b.claves.auth.trim().trim_end_matches('=').to_string(),
        zonas,
        perfil: b.perfil,
        silencio,
        zona_horaria,
        lineas,
    })
}

#[derive(Debug, Serialize)]
struct ZonaSalida {
    lat: f64,
    lon: f64,
    radio: f64,
}

/// Lo que el servidor guarda de ti (sin las claves del navegador).
#[derive(Debug, Serialize)]
pub struct Resumen {
    zonas: Vec<ZonaSalida>,
    perfil: Perfil,
    silencio: Option<Silencio>,
    zona_horaria: String,
    lineas: Vec<&'static str>,
    tope_diario: u32,
}

fn resumen(zonas: &[(Punto, f64)], perfil: Perfil, silencio: Option<(u16, u16)>, zona_horaria: &str, lineas: &[&'static str]) -> Resumen {
    Resumen {
        zonas: zonas.iter().map(|(p, r)| ZonaSalida { lat: p.lat, lon: p.lon, radio: *r }).collect(),
        perfil,
        silencio: silencio.map(|(d, h)| Silencio { desde: hhmm(d), hasta: hhmm(h) }),
        zona_horaria: zona_horaria.to_string(),
        lineas: lineas.to_vec(),
        tope_diario: perfil.tope(),
    }
}

/// Guarda o reemplaza la suscripción del dispositivo (una por dispositivo).
/// Conserva el conteo del día para que reactivar no regale cupo.
pub fn guardar(c: &Connection, dispositivo: i64, s: &Valida, t: i64) -> rusqlite::Result<()> {
    let (la0, la1, lo0, lo1) = caja(&s.zonas);
    let (desde, hasta) = (s.silencio.map(|x| x.0), s.silencio.map(|x| x.1));
    transaccion(c, |c| {
        c.execute("DELETE FROM push_suscripciones WHERE endpoint = ?1 AND dispositivo_id != ?2", params![s.endpoint, dispositivo])?;
        c.execute(
            "INSERT INTO push_suscripciones(dispositivo_id, endpoint, p256dh, auth, zonas, lat_min, lat_max, lon_min, lon_max,
               perfil, silencio_desde, silencio_hasta, zona_horaria, lineas, creado, actualizado)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?15, ?14, ?14)
             ON CONFLICT(dispositivo_id) DO UPDATE SET endpoint = excluded.endpoint, p256dh = excluded.p256dh, auth = excluded.auth,
               zonas = excluded.zonas, lat_min = excluded.lat_min, lat_max = excluded.lat_max, lon_min = excluded.lon_min,
               lon_max = excluded.lon_max, perfil = excluded.perfil, silencio_desde = excluded.silencio_desde,
               silencio_hasta = excluded.silencio_hasta, zona_horaria = excluded.zona_horaria, lineas = excluded.lineas, fallos = 0,
               actualizado = excluded.actualizado",
            params![dispositivo, s.endpoint, s.p256dh, s.auth, zonas_texto(&s.zonas), la0, la1, lo0, lo1, s.perfil.clave(), desde, hasta, s.zona_horaria, t, s.lineas.join(",")],
        )?;
        Ok(())
    })
}

fn leer_resumen(c: &Connection, dispositivo: i64) -> rusqlite::Result<Option<Resumen>> {
    c.query_row(
        "SELECT zonas, perfil, silencio_desde, silencio_hasta, zona_horaria, lineas FROM push_suscripciones WHERE dispositivo_id = ?1",
        [dispositivo],
        |r| {
            let zonas: String = r.get(0)?;
            let perfil: String = r.get(1)?;
            let silencio = r.get::<_, Option<u16>>(2)?.zip(r.get::<_, Option<u16>>(3)?);
            let zona_horaria: String = r.get(4)?;
            let lineas: String = r.get(5)?;
            let lineas: Vec<&'static str> = LINEAS.into_iter().filter(|l| lineas.split(',').any(|x| x == *l)).collect();
            Ok(resumen(&mapa::leer_zonas(&zonas).unwrap_or_default(), Perfil::desde(&perfil), silencio, &zona_horaria, &lineas))
        },
    )
    .optional()
}

fn limite_suscripciones() -> &'static Mutex<Limitador<i64>> {
    static L: OnceLock<Mutex<Limitador<i64>>> = OnceLock::new();
    L.get_or_init(|| Mutex::new(Limitador::new(Cubeta { capacidad: 10.0, por_segundo: 1.0 / 30.0 })))
}

fn limite_pruebas() -> &'static Mutex<Limitador<i64>> {
    static L: OnceLock<Mutex<Limitador<i64>>> = OnceLock::new();
    L.get_or_init(|| Mutex::new(Limitador::new(Cubeta { capacidad: 3.0, por_segundo: 1.0 / 120.0 })))
}

async fn clave(State(e): State<Estado>) -> Result<([(header::HeaderName, &'static str); 1], Json<serde_json::Value>), ErrorApi> {
    let db = e.db.clone();
    let par = bloqueante(move || db.con(par_vapid)).await?.map_err(|m| {
        tracing::error!("push: {m}");
        ErrorApi::new(StatusCode::SERVICE_UNAVAILABLE, NO_DISPONIBLE)
    })?;
    Ok(([(header::CACHE_CONTROL, "no-cache")], Json(serde_json::json!({ "clave": clave_publica(&par) }))))
}

async fn suscribir(State(e): State<Estado>, Dispositivo(d): Dispositivo, Json(b): Json<NuevaSuscripcion>) -> Result<(StatusCode, Json<Resumen>), ErrorApi> {
    limitar(limite_suscripciones(), d)?;
    let s = validar(b, politica()).map_err(|m| ErrorApi::new(StatusCode::BAD_REQUEST, m))?;
    let salida = resumen(&s.zonas, s.perfil, s.silencio, &s.zona_horaria, &s.lineas);
    let db = e.db.clone();
    bloqueante(move || db.con(|c| guardar(c, d, &s, ahora()))).await??;
    Ok((StatusCode::CREATED, Json(salida)))
}

async fn ver(State(e): State<Estado>, Dispositivo(d): Dispositivo) -> Result<Json<Resumen>, ErrorApi> {
    let db = e.db.clone();
    bloqueante(move || db.con(|c| leer_resumen(c, d)))
        .await??
        .map(Json)
        .ok_or_else(|| ErrorApi::new(StatusCode::NOT_FOUND, "No tienes alertas con la app cerrada"))
}

async fn desuscribir(State(e): State<Estado>, Dispositivo(d): Dispositivo) -> Result<StatusCode, ErrorApi> {
    let db = e.db.clone();
    bloqueante(move || db.con(|c| c.execute("DELETE FROM push_suscripciones WHERE dispositivo_id = ?1", [d]))).await??;
    Ok(StatusCode::NO_CONTENT)
}

/// Manda una alerta de prueba a tu propio teléfono (no cuenta para el tope).
async fn prueba(State(e): State<Estado>, Dispositivo(d): Dispositivo) -> Result<Json<serde_json::Value>, ErrorApi> {
    limitar(limite_pruebas(), d)?;
    let ctx = Contexto::nuevo(e.db.clone(), politica()).map_err(|m| {
        tracing::error!("push: {m}");
        ErrorApi::new(StatusCode::SERVICE_UNAVAILABLE, NO_DISPONIBLE)
    })?;
    let db = e.db.clone();
    let (id, endpoint, p256dh, auth) = bloqueante(move || {
        db.con(|c| {
            c.query_row("SELECT id, endpoint, p256dh, auth FROM push_suscripciones WHERE dispositivo_id = ?1", [d], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?))
            })
            .optional()
        })
    })
    .await??
    .ok_or_else(|| ErrorApi::new(StatusCode::NOT_FOUND, "Primero activa las alertas con la app cerrada"))?;
    let contenido = Contenido {
        v: 1,
        tipo: "prueba".into(),
        id: None,
        titulo: "Así te llegan las alertas".into(),
        linea: "Funciona: te avisaremos aunque tengas la app cerrada.".into(),
        ruta: "/#yo".into(),
        urgente: false,
        zona: None,
        metros: None,
    };
    let entrega = Entrega { suscripcion: id, endpoint, p256dh, auth, cuerpo: contenido.bytes(), urgencia: "normal", ttl: TTL_PRUEBA, tema: None };
    match despachar(&ctx, entrega).await {
        Resultado::Entregado => Ok(Json(serde_json::json!({ "ok": true }))),
        Resultado::Vencida => Err(ErrorApi::new(StatusCode::GONE, "Tu navegador ya no acepta estas alertas. Apágalas y vuelve a activarlas.")),
        _ => Err(ErrorApi::new(StatusCode::BAD_GATEWAY, "El servicio de notificaciones no respondió. Inténtalo en un rato.")),
    }
}

// ---------- qué se envía ----------

/// Lo que viaja cifrado. Nunca lleva coordenadas: la zona (posición en tu lista)
/// y la distancia redondeada a 100 m bastan para escribir «a unos 300 m de Casa».
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Contenido {
    pub v: u8,
    /// "aviso", "cierre" o "prueba".
    pub tipo: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<i64>,
    pub titulo: String,
    pub linea: String,
    /// Enlace relativo al aviso dentro de la app.
    pub ruta: String,
    pub urgente: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zona: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metros: Option<u32>,
}

impl Contenido {
    fn bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }
}

fn recortar(s: &str, max: usize) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() <= max {
        return s;
    }
    let corto: String = s.chars().take(max - 1).collect();
    format!("{}…", corto.trim_end())
}

pub fn contenido_aviso(inc: &IncidentePublico, zona: usize, metros: f64) -> Contenido {
    let linea = if inc.urgente {
        let numero = emergencia::numeros_para(inc.categoria).first().map(|n| n.numero).unwrap_or("133");
        format!("{}. Si hay peligro, llama al {numero}.", inc.etiqueta)
    } else if inc.texto.trim().is_empty() {
        format!("{}.", inc.etiqueta)
    } else {
        recortar(&inc.texto, 120)
    };
    Contenido {
        v: 1,
        tipo: "aviso".into(),
        id: Some(inc.id),
        titulo: inc.nombre.to_string(),
        linea,
        ruta: format!("/?aviso={}", inc.id),
        urgente: inc.urgente,
        zona: Some(zona),
        metros: Some(((metros / 100.0).round().max(1.0) * 100.0) as u32),
    }
}

pub fn contenido_cierre(inc: &IncidentePublico) -> Contenido {
    let linea = match inc.estado {
        EstadoInc::Descartado => "Los vecinos lo marcaron como falsa alarma.",
        EstadoInc::Resuelto => "Los vecinos dicen que ya se resolvió.",
        _ => "El aviso se cerró.",
    };
    Contenido {
        v: 1,
        tipo: "cierre".into(),
        id: Some(inc.id),
        titulo: format!("Ya pasó: {}", inc.nombre),
        linea: linea.into(),
        ruta: format!("/?aviso={}", inc.id),
        urgente: false,
        zona: None,
        metros: None,
    }
}

/// Qué hacer con un evento en vivo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Accion {
    Avisar(Clase),
    /// Contarle «Ya pasó» a quien recibió el aviso.
    Cerrar,
}

/// Solo avisos nuevos, o que se vuelven urgentes hace poco. Nada que parezca rumor.
pub fn accion_para(ev: &EventoVivo, t: i64) -> Option<Accion> {
    let inc = &ev.incidente;
    if !inc.estado.activo() {
        return matches!(inc.estado, EstadoInc::Descartado | EstadoInc::Resuelto).then_some(Accion::Cerrar);
    }
    if inc.rumor {
        return None;
    }
    let clase = clase_de(inc);
    match ev.tipo {
        "nuevo" => Some(Accion::Avisar(clase)),
        // Estaba retenido y otro vecino lo acaba de confirmar (defensa.rs).
        "actualizado" if (ev.aviso || clase == Clase::Urgente) && t - inc.creado <= VENTANA_URGENTE => Some(Accion::Avisar(clase)),
        _ => None,
    }
}

/// Un envío pendiente a una suscripción.
#[derive(Debug, Clone)]
pub struct Entrega {
    pub suscripcion: i64,
    pub endpoint: String,
    pub p256dh: String,
    pub auth: String,
    pub cuerpo: Vec<u8>,
    /// Cabecera Urgency (RFC 8030): high, normal o low.
    pub urgencia: &'static str,
    pub ttl: u64,
    /// Cabecera Topic: un aviso pendiente se reemplaza por su versión nueva.
    pub tema: Option<String>,
}

struct Candidata {
    id: i64,
    endpoint: String,
    p256dh: String,
    auth: String,
    zonas: String,
    perfil: Perfil,
    silencio: Option<(u16, u16)>,
    zona_horaria: String,
    lineas: String,
    dia: String,
    normales: u32,
    urgentes: u32,
}

/// Suscripciones cuya caja contiene el punto, sin quien publicó el aviso ni
/// quien bloqueó a todos los que lo publicaron.
const CANDIDATAS: &str = "
SELECT s.id, s.endpoint, s.p256dh, s.auth, s.zonas, s.perfil, s.silencio_desde, s.silencio_hasta, s.zona_horaria,
       s.dia, s.normales_hoy, s.urgentes_hoy, s.lineas
FROM push_suscripciones s
WHERE ?1 BETWEEN s.lat_min AND s.lat_max AND ?2 BETWEEN s.lon_min AND s.lon_max
  AND NOT EXISTS (SELECT 1 FROM reportes r WHERE r.incidente_id = ?3 AND r.dispositivo_id = s.dispositivo_id)
  AND (NOT EXISTS (SELECT 1 FROM reportes r WHERE r.incidente_id = ?3)
       OR EXISTS (SELECT 1 FROM reportes r WHERE r.incidente_id = ?3
                  AND r.dispositivo_id NOT IN (SELECT b.bloqueado FROM bloqueos b WHERE b.bloqueador = s.dispositivo_id)))";

/// Decide a quién avisar y reserva su cupo del día. Corre en una transacción y
/// evento por evento, así que el tope nunca se pasa.
pub fn preparar(c: &Connection, ev: &EventoVivo, t: i64) -> rusqlite::Result<Vec<Entrega>> {
    let Some(accion) = accion_para(ev, t) else { return Ok(Vec::new()) };
    let inc = &ev.incidente;
    transaccion(c, |c| {
        // Oculto por denuncias o retenido por la defensa contra bots: no sale por push.
        let visible: Option<bool> = c
            .query_row("SELECT revision = 0 AND retenido = 0 FROM incidentes WHERE id = ?1", [inc.id], |r| r.get(0))
            .optional()?;
        if visible != Some(true) {
            return Ok(Vec::new());
        }
        let previo: Option<(i64, bool)> = c
            .query_row("SELECT nivel, cerrado FROM push_avisados WHERE incidente_id = ?1", [inc.id], |r| Ok((r.get(0)?, r.get(1)?)))
            .optional()?;
        match accion {
            Accion::Cerrar => {
                if previo.is_none_or(|(_, cerrado)| cerrado) {
                    return Ok(Vec::new());
                }
                c.execute("UPDATE push_avisados SET cerrado = 1 WHERE incidente_id = ?1", [inc.id])?;
                cierres(c, inc)
            }
            Accion::Avisar(clase) => {
                let nivel = if clase == Clase::Urgente { 2 } else { 1 };
                if previo.is_some_and(|(n, _)| n >= nivel) {
                    return Ok(Vec::new());
                }
                c.execute(
                    "INSERT INTO push_avisados(incidente_id, nivel, t) VALUES (?1, ?2, ?3)
                     ON CONFLICT(incidente_id) DO UPDATE SET nivel = excluded.nivel, t = excluded.t",
                    params![inc.id, nivel, t],
                )?;
                avisos(c, inc, clase, t)
            }
        }
    })
}

fn avisos(c: &Connection, inc: &IncidentePublico, clase: Clase, t: i64) -> rusqlite::Result<Vec<Entrega>> {
    let punto = Punto { lat: inc.lat, lon: inc.lon };
    let candidatas = c
        .prepare_cached(CANDIDATAS)?
        .query_map(params![punto.lat, punto.lon, inc.id], |r| {
            Ok(Candidata {
                id: r.get(0)?,
                endpoint: r.get(1)?,
                p256dh: r.get(2)?,
                auth: r.get(3)?,
                zonas: r.get(4)?,
                perfil: Perfil::desde(&r.get::<_, String>(5)?),
                silencio: r.get::<_, Option<u16>>(6)?.zip(r.get::<_, Option<u16>>(7)?),
                zona_horaria: r.get(8)?,
                dia: r.get(9)?,
                normales: r.get(10)?,
                urgentes: r.get(11)?,
                lineas: r.get(12)?,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let urgente = clase == Clase::Urgente;
    let linea = linea_de(inc.categoria.familia());
    let mut lote = Vec::new();
    for s in candidatas {
        if !urgente && !s.lineas.split(',').any(|l| l == linea) {
            continue;
        }
        let Ok(zonas) = mapa::leer_zonas(&s.zonas) else { continue };
        let Some((zona, metros)) = mapa::zona_de(&zonas, &punto) else { continue };
        let (dia, minuto) = reloj_local(t, &s.zona_horaria);
        let (mut normales, mut urgentes) = if s.dia == dia { (s.normales, s.urgentes) } else { (0, 0) };
        if !permitido(s.perfil, clase, en_silencio(minuto, s.silencio), normales, urgentes) {
            continue;
        }
        if urgente {
            urgentes += 1;
        } else {
            normales += 1;
        }
        c.execute(
            "UPDATE push_suscripciones SET dia = ?2, normales_hoy = ?3, urgentes_hoy = ?4 WHERE id = ?1",
            params![s.id, dia, normales, urgentes],
        )?;
        c.execute("INSERT OR REPLACE INTO push_entregas(suscripcion_id, incidente_id, t) VALUES (?1, ?2, ?3)", params![s.id, inc.id, t])?;
        lote.push(Entrega {
            suscripcion: s.id,
            endpoint: s.endpoint,
            p256dh: s.p256dh,
            auth: s.auth,
            cuerpo: contenido_aviso(inc, zona, metros).bytes(),
            urgencia: if urgente { "high" } else { "normal" },
            ttl: if urgente { TTL_URGENTE } else { TTL_NORMAL },
            tema: Some(format!("aviso-{}", inc.id)),
        });
    }
    Ok(lote)
}

fn cierres(c: &Connection, inc: &IncidentePublico) -> rusqlite::Result<Vec<Entrega>> {
    let cuerpo = contenido_cierre(inc).bytes();
    c.prepare_cached(
        "SELECT s.id, s.endpoint, s.p256dh, s.auth FROM push_entregas e JOIN push_suscripciones s ON s.id = e.suscripcion_id
         WHERE e.incidente_id = ?1",
    )?
    .query_map([inc.id], |r| {
        Ok(Entrega {
            suscripcion: r.get(0)?,
            endpoint: r.get(1)?,
            p256dh: r.get(2)?,
            auth: r.get(3)?,
            cuerpo: cuerpo.clone(),
            urgencia: "low",
            ttl: TTL_NORMAL,
            tema: Some(format!("aviso-{}", inc.id)),
        })
    })?
    .collect()
}

// ---------- envío ----------

/// Lo que necesita la tarea de envío.
pub struct Contexto {
    db: Db,
    par: ES256KeyPair,
    contacto: String,
    cliente: reqwest::Client,
    politica: Politica,
    cupos: Semaphore,
    /// Espera antes del primer reintento (se multiplica por 4 en cada uno).
    espera: Duration,
}

impl Contexto {
    pub fn nuevo(db: Db, politica: Politica) -> Result<Arc<Contexto>, String> {
        Contexto::con_espera(db, politica, Duration::from_secs(2))
    }

    pub fn con_espera(db: Db, politica: Politica, espera: Duration) -> Result<Arc<Contexto>, String> {
        let par = db.con(par_vapid)?;
        Ok(Arc::new(Contexto { db, par, contacto: contacto(), cliente: cliente(politica)?, politica, cupos: Semaphore::new(32), espera }))
    }

    pub fn clave_publica(&self) -> String {
        clave_publica(&self.par)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resultado {
    Entregado,
    /// 404, 410 o 403: la suscripción ya no existe o no es nuestra. Se borra.
    Vencida,
    /// El servicio rechazó este envío (400, 413...).
    Rechazado,
    /// Sin respuesta útil después de los reintentos.
    Fallo,
}

fn armar(ctx: &Contexto, e: &Entrega) -> Result<reqwest::Request, String> {
    let uri = endpoint_valido(&e.endpoint, ctx.politica.permitir_local).map_err(str::to_string)?;
    let (publica, auth) = claves_validas(&e.p256dh, &e.auth).map_err(str::to_string)?;
    let mut req = WebPushBuilder::new(uri, publica, auth)
        .with_valid_duration(Duration::from_secs(e.ttl))
        .with_vapid(&ctx.par, &ctx.contacto)
        .build(e.cuerpo.clone())
        .map_err(|err| err.to_string())?;
    req.headers_mut().insert("urgency", HeaderValue::from_static(e.urgencia));
    if let Some(t) = e.tema.as_deref().and_then(|t| HeaderValue::from_str(t).ok()) {
        req.headers_mut().insert("topic", t);
    }
    reqwest::Request::try_from(req).map_err(|err| err.to_string())
}

/// Envía con reintentos acotados (red caída, 429 o 5xx).
pub async fn entregar(ctx: &Contexto, e: &Entrega) -> Resultado {
    let Ok(_cupo) = ctx.cupos.acquire().await else { return Resultado::Fallo };
    let peticion = match armar(ctx, e) {
        Ok(p) => p,
        Err(err) => {
            tracing::warn!("push: no se pudo armar el envío: {err}");
            return Resultado::Rechazado;
        }
    };
    let mut espera = ctx.espera;
    for intento in 1..=INTENTOS {
        let Some(p) = peticion.try_clone() else { return Resultado::Fallo };
        match ctx.cliente.execute(p).await {
            Ok(r) => {
                let s = r.status();
                if s.is_success() {
                    return Resultado::Entregado;
                }
                if matches!(s.as_u16(), 403 | 404 | 410) {
                    return Resultado::Vencida;
                }
                if s.as_u16() != 429 && !s.is_server_error() {
                    tracing::warn!("push: el servicio rechazó el envío ({s})");
                    return Resultado::Rechazado;
                }
                if let Some(seg) = r.headers().get(header::RETRY_AFTER).and_then(|v| v.to_str().ok()).and_then(|v| v.trim().parse::<u64>().ok()) {
                    espera = espera.max(Duration::from_secs(seg.min(30)));
                }
            }
            Err(err) => tracing::debug!("push: intento {intento} sin respuesta: {err}"),
        }
        if intento < INTENTOS {
            tokio::time::sleep(espera).await;
            espera *= 4;
        }
    }
    Resultado::Fallo
}

fn registrar(c: &Connection, suscripcion: i64, r: Resultado) -> rusqlite::Result<()> {
    match r {
        Resultado::Entregado => c.execute("UPDATE push_suscripciones SET fallos = 0 WHERE id = ?1 AND fallos != 0", [suscripcion])?,
        Resultado::Vencida => c.execute("DELETE FROM push_suscripciones WHERE id = ?1", [suscripcion])?,
        Resultado::Rechazado | Resultado::Fallo => {
            c.execute("UPDATE push_suscripciones SET fallos = fallos + 1 WHERE id = ?1", [suscripcion])?;
            c.execute("DELETE FROM push_suscripciones WHERE id = ?1 AND fallos >= ?2", params![suscripcion, MAX_FALLOS])?
        }
    };
    Ok(())
}

/// Entrega y anota el resultado (borra la suscripción si ya no sirve).
pub async fn despachar(ctx: &Contexto, e: Entrega) -> Resultado {
    let r = entregar(ctx, &e).await;
    let db = ctx.db.clone();
    let id = e.suscripcion;
    match tokio::task::spawn_blocking(move || db.con(|c| registrar(c, id, r))).await {
        Ok(Err(err)) => tracing::warn!("push: {err}"),
        Err(err) => tracing::warn!("push: {err}"),
        Ok(Ok(())) => {}
    }
    r
}

/// Procesa un evento: reserva cupos y lanza los envíos. Devuelve las tareas
/// (la tarea de fondo no las espera; las pruebas sí).
pub async fn procesar(ctx: &Arc<Contexto>, ev: EventoVivo) -> Vec<tokio::task::JoinHandle<Resultado>> {
    let db = ctx.db.clone();
    let t = ahora();
    let lote = match tokio::task::spawn_blocking(move || db.con(|c| preparar(c, &ev, t))).await {
        Ok(Ok(l)) => l,
        Ok(Err(err)) => {
            tracing::warn!("push: {err}");
            return Vec::new();
        }
        Err(_) => return Vec::new(),
    };
    lote.into_iter()
        .map(|e| {
            let ctx = ctx.clone();
            tokio::spawn(async move { despachar(&ctx, e).await })
        })
        .collect()
}

/// Minimización: olvida entregas viejas y suscripciones abandonadas.
pub fn limpiar(c: &Connection, t: i64) -> rusqlite::Result<()> {
    c.execute("DELETE FROM push_entregas WHERE t < ?1", [t - RETENCION_ENTREGA])?;
    c.execute("DELETE FROM push_avisados WHERE t < ?1", [t - RETENCION_ENTREGA])?;
    c.execute("DELETE FROM push_suscripciones WHERE actualizado < ?1", [t - RETENCION_SUSCRIPCION])?;
    Ok(())
}

/// Arranca la tarea de envío (desde main). Sin claves, lo dice y sigue sin push.
pub fn lanzar(estado: &Estado) {
    match Contexto::nuevo(estado.db.clone(), politica()) {
        Ok(ctx) => {
            if std::env::var("SOSPECHOSO_VAPID_CONTACTO").is_err() {
                tracing::warn!("push: define SOSPECHOSO_VAPID_CONTACTO (mailto: o https:) para que los servicios de push sepan a quién escribir");
            }
            if ctx.politica.permitir_local {
                tracing::warn!("push: SOSPECHOSO_PUSH_PERMITIR_LOCAL activo; úsalo solo para pruebas");
            }
            lanzar_con(estado, ctx);
        }
        Err(e) => tracing::warn!("push: sin alertas con la app cerrada: {e}"),
    }
}

/// Como `lanzar`, con un contexto propio (las pruebas usan un receptor local).
pub fn lanzar_con(estado: &Estado, ctx: Arc<Contexto>) {
    let mut rx = estado.eventos.subscribe();
    tokio::spawn(async move {
        let mut reloj = tokio::time::interval(Duration::from_secs(3600));
        loop {
            tokio::select! {
                m = rx.recv() => match m {
                    Ok(ev) => {
                        procesar(&ctx, ev).await;
                    }
                    Err(RecvError::Lagged(n)) => tracing::warn!("push: se saltaron {n} eventos"),
                    Err(RecvError::Closed) => break,
                },
                _ = reloj.tick() => {
                    let db = ctx.db.clone();
                    if let Ok(Err(e)) = tokio::task::spawn_blocking(move || db.con(|c| limpiar(c, ahora()))).await {
                        tracing::warn!("push: limpieza: {e}");
                    }
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::elliptic_curve::Generate;
    use p256::elliptic_curve::sec1::ToSec1Point;
    use sospechoso_core::Categoria;
    use web_push_native::jwt_simple::prelude::{ES256PublicKey, NoCustomClaims};

    fn b64(b: &[u8]) -> String {
        Base64UrlUnpadded::encode_string(b)
    }

    fn navegador() -> (p256::SecretKey, Auth, String, String) {
        let secreta = p256::SecretKey::generate();
        let mut auth = [0u8; 16];
        rand::fill(&mut auth);
        let publica = b64(secreta.public_key().to_sec1_point(false).as_bytes());
        let a = b64(&auth);
        (secreta, auth, publica, a)
    }

    fn incidente(id: i64, categoria: Categoria, estado: EstadoInc, rumor: bool, creado: i64) -> IncidentePublico {
        IncidentePublico {
            id,
            categoria,
            nombre: categoria.nombre(),
            urgente: categoria.es_urgente(),
            lat: -33.4378,
            lon: -70.6505,
            texto: "  Se arrancó   por el portón,\nresponde a Toby  ".into(),
            estado,
            etiqueta: estado.etiqueta(),
            confianza: 0.5,
            reporteros: 1,
            confirmaciones: 0,
            desmentidos: 0,
            creado,
            actualizado: creado,
            rumor,
            consejo: "",
            distancia_m: None,
            rumbo: None,
            mi_voto: None,
            mio: false,
        }
    }

    fn evento(tipo: &'static str, inc: IncidentePublico) -> EventoVivo {
        EventoVivo { tipo, aviso: tipo == "nuevo", incidente: inc }
    }

    #[test]
    fn descifra_el_ejemplo_del_rfc_8291() {
        // RFC 8291, sección 5: el mensaje de ejemplo, descifrado con la clave del navegador.
        let cifrado = decodificar("DGv6ra1nlYgDCS1FRnbzlwAAEABBBP4z9KsN6nGRTbVYI_c7VJSPQTBtkgcy27mlmlMoZIIgDll6e3vCYLocInmYWAmS6TlzAC8wEqKK6PBru3jl7A_yl95bQpu6cVPTpK4Mqgkf1CXztLVBSt2Ks3oZwbuwXPXLWyouBWLVWGNWQexSgSxsj_Qulcy4a-fN").unwrap();
        let ua_privada = p256::SecretKey::from_slice(&decodificar("q1dXpw3UpT5VOmu_cf_v6ih07Aems3njxI-JWgLcM94").unwrap()).unwrap();
        let ua_publica = decodificar("BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4").unwrap();
        assert_eq!(ua_privada.public_key().to_sec1_point(false).as_bytes(), ua_publica.as_slice());
        let auth: Auth = decodificar("BTBZMqHH6r4Tts7J_aSIgg").unwrap().try_into().unwrap();
        let claro = web_push_native::decrypt(cifrado, &ua_privada, &auth).unwrap();
        assert_eq!(claro, b"When I grow up, I want to be a watermelon");
        // Y nuestras validaciones aceptan esas claves tal cual vienen del navegador.
        assert!(claves_validas("BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4", "BTBZMqHH6r4Tts7J_aSIgg").is_ok());
    }

    #[test]
    fn el_envio_va_cifrado_y_firmado_con_vapid() {
        let db = Db::en_memoria();
        let ctx = Contexto::con_espera(db, Politica { permitir_local: false }, Duration::from_millis(1)).unwrap();
        let (secreta, auth, p256dh, a) = navegador();
        let inc = incidente(7, Categoria::RoboEnCurso, EstadoInc::SinConfirmar, false, ahora());
        let contenido = contenido_aviso(&inc, 1, 349.0);
        let e = Entrega {
            suscripcion: 1,
            endpoint: "https://push.ejemplo.cl/wpush/v2/abc".into(),
            p256dh,
            auth: a,
            cuerpo: contenido.bytes(),
            urgencia: "high",
            ttl: TTL_URGENTE,
            tema: Some("aviso-7".into()),
        };
        let req = armar(&ctx, &e).unwrap();
        let h = req.headers();
        assert_eq!(h["content-encoding"], "aes128gcm");
        assert_eq!(h["ttl"], "1800");
        assert_eq!(h["urgency"], "high");
        assert_eq!(h["topic"], "aviso-7");
        let vapid = h["authorization"].to_str().unwrap().to_string();
        let (t, k) = vapid.strip_prefix("vapid t=").unwrap().split_once(", k=").unwrap();
        assert_eq!(k, ctx.clave_publica());
        let publica = ES256PublicKey::from_bytes(&decodificar(k).unwrap()).unwrap();
        let claims = publica.verify_token::<NoCustomClaims>(t, None).unwrap();
        assert_eq!(claims.subject.as_deref(), Some(CONTACTO_POR_DEFECTO));
        let carga: serde_json::Value = serde_json::from_slice(&decodificar(t.split('.').nth(1).unwrap()).unwrap()).unwrap();
        assert_eq!(carga["aud"], "https://push.ejemplo.cl");
        assert!(carga["exp"].as_i64().unwrap() <= ahora() + 24 * 3600);

        let cuerpo = req.body().and_then(|b| b.as_bytes()).unwrap().to_vec();
        assert!(!cuerpo.windows(5).any(|w| w == b"Robo "), "el contenido no viaja en claro");
        let claro = web_push_native::decrypt(cuerpo, &secreta, &auth).unwrap();
        let recibido: Contenido = serde_json::from_slice(&claro).unwrap();
        assert_eq!(recibido, contenido);
        assert_eq!((recibido.zona, recibido.metros), (Some(1), Some(300)));
        let crudo = String::from_utf8(claro).unwrap();
        assert!(!crudo.contains("lat") && !crudo.contains("-33.4"), "nunca la ubicación: {crudo}");
    }

    #[test]
    fn las_claves_vapid_se_guardan_y_no_cambian() {
        let db = Db::en_memoria();
        let a = clave_publica(&db.con(par_vapid).unwrap());
        db.con(esquema).unwrap();
        let b = clave_publica(&db.con(par_vapid).unwrap());
        assert_eq!(a, b);
        let bytes = decodificar(&a).unwrap();
        assert_eq!((bytes.len(), bytes[0]), (65, 4));
        assert_ne!(a, clave_publica(&Db::en_memoria().con(par_vapid).unwrap()), "cada servidor tiene las suyas");
    }

    #[test]
    fn solo_servicios_de_push_publicos() {
        for ok in ["https://fcm.googleapis.com/fcm/send/abc", "https://updates.push.services.mozilla.com/wpush/v2/x", "https://web.push.apple.com/Q", "https://ntfy.sh/upAbc?up=1", "https://push.muni.cl:8443/up/1"] {
            assert!(endpoint_valido(ok, false).is_ok(), "{ok}");
        }
        for mal in [
            "http://fcm.googleapis.com/x",
            "https://127.0.0.1/x",
            "https://[::1]/x",
            "https://10.0.0.5/x",
            "https://localhost/x",
            "https://router.local/x",
            "https://metadata.google.internal/x",
            "https://intranet/x",
            "https://user@push.ejemplo.cl/x",
            "ftp://push.ejemplo.cl/x",
            "javascript:alert(1)",
            "https://push.ejemplo.cl/a b",
        ] {
            assert!(endpoint_valido(mal, false).is_err(), "{mal}");
        }
        assert!(endpoint_valido(&format!("https://push.ejemplo.cl/{}", "a".repeat(MAX_ENDPOINT)), false).is_err());
        assert!(endpoint_valido("http://127.0.0.1:9000/push/1", true).is_ok(), "solo en pruebas");
    }

    #[test]
    fn el_resolvedor_descarta_la_red_interna() {
        for ip in ["10.1.2.3", "172.16.0.1", "192.168.1.1", "127.0.0.1", "169.254.169.254", "100.64.0.1", "0.0.0.0", "::1", "fc00::1", "fe80::1", "::ffff:10.0.0.1", "224.0.0.1"] {
            assert!(!es_publica(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["142.250.0.1", "2001:4860:4860::8888", "200.1.2.3"] {
            assert!(es_publica(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn regla_anti_spam_por_perfil() {
        use Clase::*;
        use Perfil::*;
        // Urgencias: pasan con cualquier perfil y en horario tranquilo, hasta el techo.
        for p in [Tranquilo, Normal, Alerta] {
            assert!(permitido(p, Urgente, true, 99, 0));
            assert!(!permitido(p, Urgente, false, 0, TOPE_URGENTES));
        }
        // Tranquilo: nada más.
        assert!(!permitido(Tranquilo, Instante, false, 0, 0));
        assert!(!permitido(Tranquilo, Comun, false, 0, 0));
        // Normal: 3 al día de los que avisan al instante; el resto no.
        assert!(permitido(Normal, Instante, false, 2, 0));
        assert!(!permitido(Normal, Instante, false, 3, 0));
        assert!(!permitido(Normal, Comun, false, 0, 0));
        // Alerta: todo, con techo.
        assert!(permitido(Alerta, Comun, false, 0, 0));
        assert!(!permitido(Alerta, Comun, false, TOPE_ALERTA, 0));
        // Horario tranquilo: solo urgencias.
        assert!(!permitido(Alerta, Instante, true, 0, 0));
        assert!(!permitido(Normal, Instante, true, 0, 0));
    }

    #[test]
    fn horario_tranquilo_cruza_la_medianoche() {
        let noche = Some((23 * 60, 7 * 60));
        assert!(en_silencio(23 * 60, noche));
        assert!(en_silencio(2 * 60, noche));
        assert!(!en_silencio(7 * 60, noche));
        assert!(!en_silencio(12 * 60, noche));
        let siesta = Some((14 * 60, 16 * 60));
        assert!(en_silencio(15 * 60, siesta));
        assert!(!en_silencio(16 * 60, siesta));
        assert!(!en_silencio(3 * 60, None));
    }

    #[test]
    fn reloj_local_con_horario_de_verano_de_chile() {
        let t = |s: &str| s.parse::<jiff::Timestamp>().unwrap().as_second();
        // Diciembre: UTC-3.
        assert_eq!(reloj_local(t("2026-12-19T03:30:00Z"), "America/Santiago"), ("2026-12-19".to_string(), 30));
        assert_eq!(reloj_local(t("2026-12-19T02:59:00Z"), "America/Santiago"), ("2026-12-18".to_string(), 23 * 60 + 59));
        // Julio: UTC-4.
        assert_eq!(reloj_local(t("2026-07-01T04:00:00Z"), "America/Santiago"), ("2026-07-01".to_string(), 0));
        // Punta Arenas no cambia de hora (UTC-3 todo el año).
        assert_eq!(reloj_local(t("2026-07-01T04:00:00Z"), "America/Punta_Arenas").1, 60);
        // Una zona desconocida cae en Santiago.
        assert_eq!(reloj_local(t("2026-12-19T03:30:00Z"), "Marte/Olympus"), reloj_local(t("2026-12-19T03:30:00Z"), ZONA_HORARIA));
    }

    fn nueva(zonas: Vec<Zona>, silencio: Option<(&str, &str)>, zona_horaria: Option<&str>) -> NuevaSuscripcion {
        let (_, _, p256dh, auth) = navegador();
        NuevaSuscripcion {
            endpoint: "https://push.ejemplo.cl/x".into(),
            claves: ClavesNavegador { p256dh, auth },
            zonas,
            perfil: Perfil::Normal,
            silencio: silencio.map(|(d, h)| Silencio { desde: d.into(), hasta: h.into() }),
            zona_horaria: zona_horaria.map(str::to_string),
            lineas: None,
        }
    }

    #[test]
    fn valida_y_redondea_lo_que_manda_la_app() {
        let z = |lat, lon, radio| Zona { lat, lon, radio };
        let v = validar(nueva(vec![z(-33.43781, -70.65049, Some(1500.0)), z(-33.5, -70.7, Some(99999.0)), z(-33.4, -70.6, None)], Some(("23:00", "7:00")), None), Politica { permitir_local: false }).unwrap();
        assert_eq!((v.zonas[0].0.lat, v.zonas[0].0.lon), (-33.438, -70.65));
        assert_eq!((v.zonas[1].1, v.zonas[2].1), (5000.0, 1500.0));
        assert_eq!(v.silencio, Some((23 * 60, 7 * 60)));
        assert_eq!(v.zona_horaria, ZONA_HORARIA);
        assert_eq!(zonas_texto(&v.zonas), "-33.438,-70.650,1500;-33.500,-70.700,5000;-33.400,-70.600,1500");
        let p = Politica { permitir_local: false };
        assert!(validar(nueva(vec![], None, None), p).is_err());
        assert!(validar(nueva(vec![z(-33.4, -70.6, None); 7], None, None), p).is_err());
        assert!(validar(nueva(vec![z(-95.0, -70.6, None)], None, None), p).is_err());
        assert!(validar(nueva(vec![z(-33.4, -70.6, None)], Some(("25:00", "07:00")), None), p).is_err());
        assert!(validar(nueva(vec![z(-33.4, -70.6, None)], Some(("07:00", "07:00")), None), p).is_err());
        assert!(validar(nueva(vec![z(-33.4, -70.6, None)], None, Some("Marte/Olympus")), p).is_err());
        assert_eq!(validar(nueva(vec![z(-33.4, -70.6, None)], None, Some("America/Punta_Arenas")), p).unwrap().zona_horaria, "America/Punta_Arenas");
        let mut mala = nueva(vec![z(-33.4, -70.6, None)], None, None);
        mala.claves.auth = "corta".into();
        assert!(validar(mala, p).is_err());
        assert_eq!(v.lineas, LINEAS.to_vec(), "por defecto, todas las líneas");
        let mut algunas = nueva(vec![z(-33.4, -70.6, None)], None, None);
        algunas.lineas = Some(vec!["mascotas".into(), "delito".into()]);
        assert_eq!(validar(algunas, p).unwrap().lineas, vec!["delito", "mascotas"]);
        let mut rara = nueva(vec![z(-33.4, -70.6, None)], None, None);
        rara.lineas = Some(vec!["chismes".into()]);
        assert!(validar(rara, p).is_err());
    }

    #[test]
    fn solo_lo_nuevo_o_lo_que_se_vuelve_urgente() {
        let t = ahora();
        let urgente = |estado, rumor, creado| incidente(1, Categoria::RoboEnCurso, estado, rumor, creado);
        assert_eq!(accion_para(&evento("nuevo", urgente(EstadoInc::SinConfirmar, false, t)), t), Some(Accion::Avisar(Clase::Urgente)));
        assert_eq!(accion_para(&evento("nuevo", urgente(EstadoInc::SinConfirmar, true, t)), t), None, "un posible rumor no interrumpe");
        assert_eq!(accion_para(&evento("actualizado", urgente(EstadoInc::Probable, false, t - 60)), t), Some(Accion::Avisar(Clase::Urgente)));
        assert_eq!(accion_para(&evento("actualizado", urgente(EstadoInc::Probable, false, t - 3 * 3600)), t), None, "ya es viejo");
        assert_eq!(accion_para(&evento("actualizado", urgente(EstadoInc::Descartado, false, t)), t), Some(Accion::Cerrar));
        assert_eq!(accion_para(&evento("actualizado", urgente(EstadoInc::Caducado, false, t)), t), None);
        let mascota = incidente(2, Categoria::MascotaPerdida, EstadoInc::SinConfirmar, false, t);
        assert_eq!(accion_para(&evento("nuevo", mascota.clone()), t), Some(Accion::Avisar(Clase::Instante)));
        assert_eq!(accion_para(&evento("actualizado", mascota.clone()), t), None, "un voto no vuelve a avisar");
        let liberada = EventoVivo { aviso: true, ..evento("actualizado", mascota) };
        assert_eq!(accion_para(&liberada, t), Some(Accion::Avisar(Clase::Instante)), "salvo que libere un aviso retenido");
        let luminaria = incidente(3, Categoria::Luminaria, EstadoInc::SinConfirmar, false, t);
        assert_eq!(accion_para(&evento("nuevo", luminaria), t), Some(Accion::Avisar(Clase::Comun)));
    }

    #[test]
    fn contenido_minimo() {
        let t = ahora();
        let c = contenido_aviso(&incidente(5, Categoria::Incendio, EstadoInc::SinConfirmar, false, t), 0, 20.0);
        assert_eq!(c.linea, "Sin confirmar. Si hay peligro, llama al 132.");
        assert_eq!((c.ruta.as_str(), c.metros), ("/?aviso=5", Some(100)));
        let m = contenido_aviso(&incidente(6, Categoria::MascotaPerdida, EstadoInc::SinConfirmar, false, t), 2, 1260.0);
        assert_eq!(m.linea, "Se arrancó por el portón, responde a Toby");
        assert_eq!(m.metros, Some(1300));
        assert_eq!(recortar(&"palabra ".repeat(40), 120).chars().count(), 120);
        let cierre = contenido_cierre(&incidente(5, Categoria::Incendio, EstadoInc::Descartado, false, t));
        assert_eq!((cierre.titulo.as_str(), cierre.linea.as_str()), ("Ya pasó: Incendio", "Los vecinos lo marcaron como falsa alarma."));
        assert!(serde_json::to_vec(&c).unwrap().len() < 1000, "cabe de sobra en los 4 KB de Web Push");
    }
}
