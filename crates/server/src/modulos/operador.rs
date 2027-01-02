//! Panel del operador, moderación humana con apelaciones, informe público de
//! moderación, cuentas oficiales, números locales y derechos sobre los datos.
//!
//! El operador es quien hospeda el servidor: un municipio, una junta de vecinos
//! o una persona. Su panel vive en /operador.html. Por ahora se entra con el
//! token de SOSPECHOSO_OPERADOR_TOKEN (32 caracteres o más); sin esa variable,
//! todo lo de /api/v1/operador responde 404. Toda la verificación de acceso
//! está en [exigir_operador]: es el punto que se cambia por los permisos de
//! cuentas y roles cuando existan.
//!
//! - El operador ve cuántas denuncias tiene un aviso y por qué motivo, nunca
//!   quién denunció ni quién lo publicó.
//! - Cada decisión lleva un motivo de una lista fija y queda en un registro.
//! - Quien publicó un aviso en revisión lo sigue viendo, sabe por qué y puede
//!   apelar una vez. Siempre se le explica la decisión.
//! - /transparencia publica cifras semanales sin textos ni identificadores.
//! - Las cuentas oficiales tienen su propio id (tabla oficiales): hoy se ligan a
//!   un dispositivo y mañana pueden ligarse a una cuenta con rol (cuenta_id).
//!   Quién actúa como cuenta oficial se resuelve solo en [oficial_de].
//! - Un dispositivo sin uso por 13 meses se borra con todo lo suyo.

use crate::api::{Dispositivo, ErrorApi, EventoVivo, IncidentePublico, bloqueante, limitar, publico};
use crate::db::{Db, Fila, transaccion};
use crate::estado::{Estado, ahora, ahora_f};
use crate::identidad::sesion::{IpLimite, ip_limite};
use axum::extract::{FromRequestParts, Path, Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Extension, Json, Router};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use sospechoso_core::geo::Punto;
use sospechoso_core::limitador::{Cubeta, Limitador};
use sospechoso_core::moderacion::{self, Gravedad, Veredicto};
use sospechoso_core::{Categoria, Familia};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

const DIA: i64 = 24 * 3600;
const SEMANA: i64 = 7 * DIA;
/// El 5 de enero de 1970 fue lunes: las semanas del informe van de lunes a domingo (hora UTC).
const LUNES_0: i64 = 4 * DIA;
/// Semanas que muestra el informe público.
const SEMANAS_INFORME: i64 = 12;
/// Trece meses sin usar la app: el dispositivo se borra con todo lo suyo.
pub const INACTIVIDAD_SEG: i64 = 396 * DIA;
/// Igual que en db.rs: el vínculo con el aviso se olvida 30 días después de cerrado.
const RETENCION_DETALLE_SEG: i64 = 30 * DIA;
/// Registro de decisiones del operador.
const RETENCION_REGISTRO_SEG: i64 = 365 * DIA;
const VIGENCIA_CODIGO_OFICIAL: i64 = 72 * 3600;
/// Lo que suma al peso de un aviso el reporte de una cuenta oficial: basta para que quede confirmado.
const PESO_OFICIAL: f64 = 1.5;
/// Sin I, L, O, 0 ni 1, que se confunden al copiarlas a mano.
const ALFABETO: &[u8; 31] = b"ABCDEFGHJKMNPQRSTUVWXYZ23456789";
pub const LARGO_CODIGO_BORRADO: usize = 16;
pub const LARGO_CODIGO_OFICIAL: usize = 12;
/// Intentos fallidos de token del operador por IP antes de bloquearla 15 minutos.
const FALLOS_MAX: u32 = 5;
const VENTANA_FALLOS: f64 = 900.0;

const ESQUEMA: &str = "
CREATE INDEX IF NOT EXISTS dispositivos_uso ON dispositivos(ultimo_uso);
CREATE TABLE IF NOT EXISTS consentimientos(
  dispositivo_id INTEGER NOT NULL REFERENCES dispositivos(id) ON DELETE CASCADE,
  version TEXT NOT NULL,
  aceptado INTEGER NOT NULL,
  PRIMARY KEY(dispositivo_id, version)
);
CREATE TABLE IF NOT EXISTS codigos_borrado(
  dispositivo_id INTEGER PRIMARY KEY REFERENCES dispositivos(id) ON DELETE CASCADE,
  huella TEXT NOT NULL UNIQUE,
  creado INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS moderacion(
  incidente_id INTEGER PRIMARY KEY REFERENCES incidentes(id) ON DELETE CASCADE,
  estado TEXT NOT NULL,
  motivo TEXT NOT NULL,
  nota TEXT NOT NULL DEFAULT '',
  decidido INTEGER NOT NULL,
  base_denuncias INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS apelaciones(
  id INTEGER PRIMARY KEY,
  incidente_id INTEGER NOT NULL REFERENCES incidentes(id) ON DELETE CASCADE,
  dispositivo_id INTEGER NOT NULL REFERENCES dispositivos(id) ON DELETE CASCADE,
  texto TEXT NOT NULL,
  creado INTEGER NOT NULL,
  resultado TEXT,
  motivo TEXT,
  nota TEXT,
  respondido INTEGER,
  UNIQUE(incidente_id, dispositivo_id)
);
CREATE INDEX IF NOT EXISTS apelaciones_dispositivo ON apelaciones(dispositivo_id);
CREATE TABLE IF NOT EXISTS decisiones(
  id INTEGER PRIMARY KEY,
  incidente_id INTEGER,
  accion TEXT NOT NULL,
  motivo TEXT NOT NULL,
  nota TEXT NOT NULL DEFAULT '',
  creado INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS cifras_moderacion(
  semana INTEGER NOT NULL,
  clave TEXT NOT NULL,
  n INTEGER NOT NULL DEFAULT 0,
  PRIMARY KEY(semana, clave)
);
CREATE TABLE IF NOT EXISTS oficiales(
  id INTEGER PRIMARY KEY,
  nombre TEXT NOT NULL,
  desde INTEGER NOT NULL,
  dispositivo_id INTEGER UNIQUE REFERENCES dispositivos(id) ON DELETE CASCADE,
  cuenta_id INTEGER UNIQUE
);
CREATE TABLE IF NOT EXISTS codigos_oficiales(
  huella TEXT PRIMARY KEY,
  nombre TEXT NOT NULL,
  creado INTEGER NOT NULL,
  vence INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS avisos_oficiales(
  incidente_id INTEGER PRIMARY KEY REFERENCES incidentes(id) ON DELETE CASCADE,
  oficial_id INTEGER REFERENCES oficiales(id) ON DELETE SET NULL,
  nombre TEXT NOT NULL,
  creado INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS marcas_oficiales(
  incidente_id INTEGER PRIMARY KEY REFERENCES incidentes(id) ON DELETE CASCADE,
  oficial_id INTEGER REFERENCES oficiales(id) ON DELETE SET NULL,
  marca TEXT NOT NULL,
  nombre TEXT NOT NULL,
  creado INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS programados(
  id INTEGER PRIMARY KEY,
  oficial_id INTEGER NOT NULL REFERENCES oficiales(id) ON DELETE CASCADE,
  nombre TEXT NOT NULL,
  tipo TEXT NOT NULL,
  texto TEXT NOT NULL,
  lat REAL NOT NULL,
  lon REAL NOT NULL,
  radio INTEGER NOT NULL,
  inicio INTEGER NOT NULL,
  fin INTEGER NOT NULL,
  creado INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS programados_fin ON programados(fin);
CREATE INDEX IF NOT EXISTS programados_oficial ON programados(oficial_id);
";

/// Tablas propias y la columna dispositivos.ultimo_uso (también en bases antiguas).
pub fn esquema(c: &Connection) -> rusqlite::Result<()> {
    let tiene: i64 = c.query_row("SELECT COUNT(*) FROM pragma_table_info('dispositivos') WHERE name = 'ultimo_uso'", [], |r| r.get(0))?;
    if tiene == 0 {
        c.execute_batch("ALTER TABLE dispositivos ADD COLUMN ultimo_uso INTEGER NOT NULL DEFAULT 0")?;
        // En una base anterior nadie sabe cuándo se usó cada código: el plazo parte hoy.
        c.execute("UPDATE dispositivos SET ultimo_uso = ?1", [dia_de(ahora())])?;
    }
    c.execute_batch(ESQUEMA)
}

// ---------- motivos ----------

pub struct MotivoDecision {
    pub clave: &'static str,
    pub nombre: &'static str,
    /// Lo que se le explica a quien publicó el aviso.
    pub explicacion: &'static str,
}

const fn m(clave: &'static str, nombre: &'static str, explicacion: &'static str) -> MotivoDecision {
    MotivoDecision { clave, nombre, explicacion }
}

pub static RETIRO: [MotivoDecision; 6] = [
    m("apunta_a_persona", "Apunta a una persona", "Describía a una persona en vez de lo que pasaba. Aquí se cuentan conductas, no cómo es alguien."),
    m("discriminacion", "Discrimina", "Mencionaba origen, nacionalidad, color de piel o apariencia. Eso no ayuda a cuidarse y puede dañar a gente inocente."),
    m("datos_personales", "Datos personales", "Mostraba datos que permiten reconocer a alguien, como nombres, direcciones, teléfonos o patentes."),
    m("funa_amenaza", "Funa o amenaza", "Llamaba a exponer, amenazar o castigar a alguien. Para eso están Carabineros y la justicia."),
    m("falso", "Falso o engañoso", "Lo que sabemos indica que no pasó como se contó, o se leía como cadena o rumor."),
    m("sin_relacion", "Publicidad o sin relación", "No era un aviso de la cuadra: publicidad, spam o algo sin relación con el barrio."),
];

pub static RESTAURACION: [MotivoDecision; 3] = [
    m("cumple_reglas", "Cumple las reglas", "Lo revisamos y describe una situación sin apuntar a nadie. Volvió a estar visible."),
    m("denuncias_sin_base", "Las denuncias no se sostienen", "Las denuncias no coinciden con lo que dice el aviso. Volvió a estar visible."),
    m("contexto_aclarado", "La apelación aclara el contexto", "Tu explicación aclaró lo que pasaba. Gracias por contarnos: el aviso volvió a estar visible."),
];

/// Motivos de denuncia (los mismos de denuncias.rs) con su nombre público.
pub static DENUNCIA: [(&str, &str); 5] = [
    ("apunta_a_persona", "Apunta a una persona"),
    ("discriminacion", "Discrimina"),
    ("falso", "Falso o engañoso"),
    ("datos_personales", "Datos personales"),
    ("otro", "Otro problema"),
];

/// Motivos del moderador automático que frenan un texto antes de publicar.
pub static FRENADO: [(&str, &str); 12] = [
    ("origen", "Nacionalidad u origen"),
    ("color_de_piel", "Color de piel"),
    ("estigma", "Prejuicio"),
    ("insulto", "Insulto"),
    ("autotutela", "Llamado a hacer justicia"),
    ("senas_fisicas", "Rasgos físicos"),
    ("acusacion", "Acusación a alguien"),
    ("dato_personal", "Dato personal"),
    ("sin_conducta", "Falta la conducta"),
    ("largo", "Largo del texto"),
    ("rumor", "Suena a cadena o rumor"),
    ("manipulacion", "Intenta saltarse las reglas"),
];

/// Tipos de aviso programado de una cuenta oficial.
pub static TIPOS_PROGRAMADO: [(&str, &str); 4] = [
    ("corte_agua", "Corte de agua"),
    ("corte_luz", "Corte de luz"),
    ("corte_gas", "Corte de gas"),
    ("trabajos_via", "Trabajos en la calle"),
];

fn buscar(lista: &'static [MotivoDecision], clave: &str) -> Option<&'static MotivoDecision> {
    lista.iter().find(|m| m.clave == clave)
}

fn nombre_en(lista: &[(&'static str, &'static str)], clave: &str) -> Option<&'static str> {
    lista.iter().find(|(k, _)| *k == clave).map(|(_, n)| *n)
}

fn motivos_json(lista: &[MotivoDecision]) -> Value {
    lista.iter().map(|m| json!({ "clave": m.clave, "nombre": m.nombre, "explicacion": m.explicacion })).collect()
}

fn pares_json(lista: &[(&str, &str)]) -> Value {
    lista.iter().map(|(k, n)| json!({ "clave": k, "nombre": n })).collect()
}

/// Nombre y explicación de una decisión, para quien publicó.
fn explicar(estado: &str, motivo: &str, nota: &str) -> Value {
    let lista: &'static [MotivoDecision] = if estado == "retirado" { &RETIRO } else { &RESTAURACION };
    let m = buscar(lista, motivo);
    json!({
        "motivo": motivo,
        "nombre": m.map(|m| m.nombre).unwrap_or(motivo),
        "explicacion": m.map(|m| m.explicacion).unwrap_or(""),
        "nota": nota,
    })
}

// ---------- estado del módulo (uno por app) ----------

struct LimitesOp {
    panel: Mutex<Limitador<IpAddr>>,
    borrar: Mutex<Limitador<IpAddr>>,
    vincular: Mutex<Limitador<i64>>,
    apelar: Mutex<Limitador<i64>>,
    oficial: Mutex<Limitador<i64>>,
    datos: Mutex<Limitador<i64>>,
    frenados: Mutex<Limitador<i64>>,
}

pub struct Modulo {
    /// Huella SHA-256 del token del operador; sin token, el panel está apagado.
    token: Option<[u8; 32]>,
    numeros: Value,
    limites: LimitesOp,
    fallos: Mutex<HashMap<IpAddr, (u32, f64)>>,
    llamadas: AtomicU32,
}

fn huella(s: &str) -> [u8; 32] {
    let mut h = [0u8; 32];
    h.copy_from_slice(&Sha256::digest(s.as_bytes()));
    h
}

/// Comparación en tiempo constante (las huellas miden siempre 32 bytes).
fn iguales(a: &[u8; 32], b: &[u8; 32]) -> bool {
    let mut d = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        d |= x ^ y;
    }
    std::hint::black_box(d) == 0
}

fn cubeta<K: Eq + std::hash::Hash>(capacidad: f64, cada_seg: f64) -> Mutex<Limitador<K>> {
    Mutex::new(Limitador::new(Cubeta { capacidad, por_segundo: 1.0 / cada_seg }))
}

impl Modulo {
    pub fn desde_entorno() -> Modulo {
        let token = std::env::var("SOSPECHOSO_OPERADOR_TOKEN").ok();
        let numeros = std::env::var("SOSPECHOSO_NUMEROS_LOCALES").ok().filter(|r| !r.trim().is_empty()).map(|ruta| {
            std::fs::read_to_string(ruta.trim()).unwrap_or_else(|e| {
                tracing::warn!("SOSPECHOSO_NUMEROS_LOCALES: no se pudo leer {ruta}: {e}");
                String::new()
            })
        });
        Modulo::nuevo(token.as_deref(), numeros.as_deref())
    }

    /// token: el de SOSPECHOSO_OPERADOR_TOKEN; numeros: el contenido del archivo JSON.
    pub fn nuevo(token: Option<&str>, numeros: Option<&str>) -> Modulo {
        let token = token.map(str::trim).filter(|t| !t.is_empty()).and_then(|t| {
            if t.chars().count() < 32 {
                tracing::warn!("SOSPECHOSO_OPERADOR_TOKEN tiene menos de 32 caracteres: el panel del operador queda apagado");
                None
            } else {
                Some(huella(t))
            }
        });
        let vacio = || json!({ "zona": null, "numeros": [] });
        let numeros = match numeros.filter(|n| !n.trim().is_empty()) {
            None => vacio(),
            Some(texto) => leer_numeros(texto).unwrap_or_else(|e| {
                tracing::warn!("SOSPECHOSO_NUMEROS_LOCALES: {e}");
                vacio()
            }),
        };
        Modulo {
            token,
            numeros,
            limites: LimitesOp {
                panel: cubeta(120.0, 0.5),
                borrar: cubeta(5.0, 180.0),
                vincular: cubeta(5.0, 600.0),
                apelar: cubeta(5.0, 600.0),
                oficial: cubeta(30.0, 20.0),
                datos: cubeta(20.0, 30.0),
                frenados: cubeta(20.0, 60.0),
            },
            fallos: Mutex::new(HashMap::new()),
            llamadas: AtomicU32::new(0),
        }
    }

    /// Cada tanto libera la memoria de los limitadores.
    fn mantener(&self) {
        if self.llamadas.fetch_add(1, Ordering::Relaxed) % 512 != 511 {
            return;
        }
        let t = ahora_f();
        let l = &self.limites;
        for x in [&l.panel, &l.borrar] {
            if let Ok(mut x) = x.lock() {
                x.limpiar(t, 3600.0);
            }
        }
        for x in [&l.vincular, &l.apelar, &l.oficial, &l.datos, &l.frenados] {
            if let Ok(mut x) = x.lock() {
                x.limpiar(t, 3600.0);
            }
        }
        if let Ok(mut f) = self.fallos.lock() {
            f.retain(|_, (_, desde)| t - *desde < VENTANA_FALLOS);
        }
    }

    fn bloqueada(&self, ip: IpAddr, t: f64) -> bool {
        self.fallos
            .lock()
            .map(|f| matches!(f.get(&ip), Some((n, desde)) if *n >= FALLOS_MAX && t - desde < VENTANA_FALLOS))
            .unwrap_or(false)
    }

    fn fallo(&self, ip: IpAddr, t: f64) {
        if let Ok(mut f) = self.fallos.lock() {
            let e = f.entry(ip).or_insert((0, t));
            if t - e.1 >= VENTANA_FALLOS {
                *e = (0, t);
            }
            e.0 += 1;
        }
    }
}

fn ip_de(parts: &Parts) -> IpAddr {
    ip_limite(parts).unwrap_or(IpAddr::from([0, 0, 0, 0]))
}

/// Quien pasó la verificación de [exigir_operador].
///
/// Con cuentas lleva la cuenta y la huella de su sesión, para el registro de
/// auditoría y para que nadie decida sobre lo que publicó. Con token, vacío.
pub struct Operador(Option<(i64, String)>);

impl Operador {
    /// Quien modera no decide sobre avisos que publicó desde sus teléfonos.
    fn sin_conflicto(&self, c: &Connection, incidente: i64) -> Result<(), ErrorApi> {
        let Some((cuenta, _)) = &self.0 else { return Ok(()) };
        let propio: bool = c.query_row(
            "SELECT EXISTS(SELECT 1 FROM reportes r JOIN cuenta_dispositivos x ON x.dispositivo_id = r.dispositivo_id
              WHERE r.incidente_id = ?1 AND x.cuenta_id = ?2)",
            [incidente, *cuenta],
            |r| r.get(0),
        )?;
        if propio { Err(ErrorApi::new(StatusCode::FORBIDDEN, "Tú participaste en este aviso: tiene que decidir otra persona del equipo.")) } else { Ok(()) }
    }

    /// Deja en la auditoría encadenada qué cuenta actuó.
    fn anotar(&self, c: &Connection, accion: &str, detalle: Value, t: i64) -> rusqlite::Result<()> {
        use crate::identidad::auditoria::{self, Entrada};
        let Some((cuenta, sesion)) = &self.0 else { return Ok(()) };
        auditoria::registrar(c, Entrada { actor: Some(*cuenta), sesion, accion, objetivo: None, detalle, origen: "" }, t)
    }
}

impl FromRequestParts<Estado> for Operador {
    type Rejection = ErrorApi;

    async fn from_request_parts(parts: &mut Parts, estado: &Estado) -> Result<Self, Self::Rejection> {
        use crate::identidad::{Alcance, Permiso, hay_administradores, sesion::permiso_en};
        // Con cuentas: sesión con permiso de moderar. El token queda de respaldo
        // solo mientras la instancia no tenga administradores con cuenta.
        let falla = match permiso_en(parts, estado, Permiso::ModerarDenuncias, Alcance::Instancia).await {
            Ok(s) => return Ok(Operador(Some((s.cuenta, s.huella())))),
            Err(f) => f,
        };
        let db = estado.db.clone();
        let hay = bloqueante(move || db.con(|c| hay_administradores(c, crate::estado::ahora()))).await?.unwrap_or(true);
        if hay { Err(falla.a_error_api()) } else { exigir_operador(parts) }
    }
}

/// Único lugar que decide quién entra al panel del operador.
///
/// Hoy: token de SOSPECHOSO_OPERADOR_TOKEN en «Authorization: Bearer …»,
/// comparado en tiempo constante, con límite de ritmo por IP y bloqueo de 15
/// minutos tras 5 intentos fallidos. Cuando existan cuentas con roles, esta
/// función pasa a pedir el permiso de moderación y el resto del módulo no cambia.
pub fn exigir_operador(parts: &Parts) -> Result<Operador, ErrorApi> {
    let m = parts.extensions.get::<Arc<Modulo>>().cloned().ok_or_else(|| ErrorApi::new(StatusCode::INTERNAL_SERVER_ERROR, "Error interno"))?;
    m.mantener();
    let Some(esperado) = m.token else {
        return Err(ErrorApi::new(StatusCode::NOT_FOUND, "El panel del operador está apagado en este servidor."));
    };
    let ip = ip_de(parts);
    let t = ahora_f();
    if m.bloqueada(ip, t) {
        return Err(ErrorApi::new(StatusCode::TOO_MANY_REQUESTS, "Demasiados intentos con un token incorrecto. Espera 15 minutos."));
    }
    limitar(&m.limites.panel, ip)?;
    let dado = parts
        .headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(str::trim)
        .unwrap_or("");
    if dado.is_empty() {
        return Err(ErrorApi::new(StatusCode::UNAUTHORIZED, "Falta el token del operador."));
    }
    if !iguales(&huella(dado), &esperado) {
        m.fallo(ip, t);
        return Err(ErrorApi::new(StatusCode::UNAUTHORIZED, "Ese token no es el del operador."));
    }
    Ok(Operador(None))
}

/// La cuenta oficial con la que actúa un dispositivo: (id, nombre visible).
///
/// Único lugar que resuelve quién es cuenta oficial. Hoy la marca se liga al
/// dispositivo que escribió el código de vinculación; con cuentas y roles, se
/// buscará también por oficiales.cuenta_id.
pub fn oficial_de(c: &Connection, dispositivo: i64) -> rusqlite::Result<Option<(i64, String)>> {
    c.prepare_cached(
        "SELECT id, nombre FROM oficiales WHERE dispositivo_id = ?1
            OR cuenta_id = (SELECT cuenta_id FROM cuenta_dispositivos WHERE dispositivo_id = ?1)
         ORDER BY dispositivo_id IS ?1 DESC LIMIT 1",
    )?
        .query_row([dispositivo], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()
}

// ---------- utilidades ----------

fn dia_de(t: i64) -> i64 {
    t - t.rem_euclid(DIA)
}

/// Lunes (00:00 UTC) de la semana de t.
pub fn semana_de(t: i64) -> i64 {
    t - (t - LUNES_0).rem_euclid(SEMANA)
}

/// Suma 1 a una cifra semanal del informe público.
pub fn contar(c: &Connection, clave: &str, ahora: i64) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO cifras_moderacion(semana, clave, n) VALUES (?1, ?2, 1) ON CONFLICT(semana, clave) DO UPDATE SET n = n + 1",
        params![semana_de(ahora), clave],
    )?;
    Ok(())
}

/// Código al azar en grupos de 4 (por ejemplo ABCD-EFGH-JKMN).
fn codigo(largo: usize) -> String {
    let mut s = String::with_capacity(largo + largo / 4);
    let mut k = 0;
    let mut buf = [0u8; 64];
    while k < largo {
        rand::fill(&mut buf);
        for b in buf {
            // 248 = 31 × 8: sin sesgo hacia las primeras letras.
            if k == largo || b >= 248 {
                continue;
            }
            if k > 0 && k % 4 == 0 {
                s.push('-');
            }
            s.push(ALFABETO[(b % 31) as usize] as char);
            k += 1;
        }
    }
    s
}

fn normalizar_codigo(c: &str) -> String {
    c.chars().filter(|ch| ch.is_ascii_alphanumeric()).map(|ch| ch.to_ascii_uppercase()).collect()
}

fn huella_codigo(c: &str) -> String {
    hex::encode(Sha256::digest(normalizar_codigo(c).as_bytes()))
}

fn malo(m: &str) -> ErrorApi {
    ErrorApi::new(StatusCode::BAD_REQUEST, m)
}

fn sin_cache(v: impl IntoResponse) -> Response {
    let mut r = v.into_response();
    r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}

fn cache_publico(v: impl IntoResponse, segundos: u32) -> Response {
    let mut r = v.into_response();
    if let Ok(h) = HeaderValue::from_str(&format!("public, max-age={segundos}")) {
        r.headers_mut().insert(header::CACHE_CONTROL, h);
    }
    r
}

fn texto_limpio(s: &str, min: usize, max: usize) -> Option<String> {
    let t = s.trim();
    let n = t.chars().count();
    (n >= min && n <= max && !t.chars().any(|c| c.is_control() && c != '\n')).then(|| t.to_string())
}

fn lista(c: &Connection, sql: &str, p: impl rusqlite::Params, f: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<Value>) -> rusqlite::Result<Vec<Value>> {
    c.prepare_cached(sql)?.query_map(p, f)?.collect()
}

fn valor(v: ValueRef<'_>) -> Value {
    match v {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => json!(i),
        ValueRef::Real(f) => json!(f),
        ValueRef::Text(t) => json!(String::from_utf8_lossy(t)),
        ValueRef::Blob(b) => json!(hex::encode(b)),
    }
}

fn familia_clave(f: Familia) -> Value {
    serde_json::to_value(f).unwrap_or(Value::Null)
}

// ---------- números locales ----------

/// Lee el JSON de SOSPECHOSO_NUMEROS_LOCALES (ver docs/numeros-locales.ejemplo.json).
/// Las entradas con un número que no se puede marcar se saltan con una advertencia.
pub fn leer_numeros(texto: &str) -> Result<Value, String> {
    #[derive(Deserialize)]
    struct Archivo {
        zona: Option<String>,
        numeros: Vec<Entrada>,
    }
    #[derive(Deserialize)]
    struct Entrada {
        numero: String,
        nombre: String,
        #[serde(default)]
        detalle: String,
    }
    let a: Archivo = serde_json::from_str(texto).map_err(|e| format!("el archivo no es un JSON válido: {e}"))?;
    let zona = a.zona.as_deref().and_then(|z| texto_limpio(z, 1, 60));
    let mut salida = Vec::new();
    for (i, e) in a.numeros.iter().enumerate().take(12) {
        let numero = e.numero.trim();
        let valido = numero.chars().count() <= 24 && numero.chars().all(|c| c.is_ascii_digit() || " +*#()-".contains(c));
        let marcar: String = numero.chars().filter(|c| c.is_ascii_digit() || "+*#".contains(*c)).collect();
        let digitos = marcar.chars().filter(|c| c.is_ascii_digit()).count();
        let nombre = texto_limpio(&e.nombre, 1, 60);
        let detalle = texto_limpio(&e.detalle, 0, 120);
        match (valido && digitos >= 3, nombre, detalle) {
            (true, Some(nombre), Some(detalle)) => salida.push(json!({ "numero": numero, "marcar": marcar, "nombre": nombre, "detalle": detalle })),
            _ => tracing::warn!("SOSPECHOSO_NUMEROS_LOCALES: la entrada {} no es válida y no se muestra (revisa número, nombre y detalle)", i + 1),
        }
    }
    Ok(json!({ "zona": zona, "numeros": salida }))
}

async fn numeros_locales(Extension(m): Extension<Arc<Modulo>>) -> Response {
    cache_publico(Json(m.numeros.clone()), 3600)
}

// ---------- enganches para api.rs, db.rs, denuncias.rs y estado.rs ----------

/// Marca el último uso del dispositivo, a lo más una vez al día (y solo el día, no la hora).
pub fn tocar(c: &Connection, id: i64, uso: i64) -> rusqlite::Result<()> {
    let hoy = dia_de(ahora());
    if uso < hoy {
        c.execute("UPDATE dispositivos SET ultimo_uso = ?2 WHERE id = ?1", params![id, hoy])?;
    }
    Ok(())
}

/// Cifras del informe al registrar una denuncia.
pub fn al_denunciar(c: &Connection, motivo: &str, nueva: bool, pasa_a_revision: bool, ahora: i64) -> rusqlite::Result<()> {
    if nueva {
        contar(c, &format!("denuncia.{motivo}"), ahora)?;
    }
    if pasa_a_revision {
        contar(c, "revision", ahora)?;
    }
    Ok(())
}

fn claves_frenado(v: &Veredicto) -> Vec<String> {
    let mut claves: Vec<String> = v
        .hallazgos
        .iter()
        .filter(|h| h.gravedad == Gravedad::Bloqueo)
        .filter_map(|h| serde_json::to_value(h.motivo).ok()?.as_str().map(str::to_string))
        .collect();
    claves.sort();
    claves.dedup();
    claves
}

fn contar_frenado(c: &Connection, claves: &[String], t: i64) -> rusqlite::Result<()> {
    contar(c, "frenado", t)?;
    for k in claves {
        contar(c, &format!("frenado.{k}"), t)?;
    }
    Ok(())
}

/// El servidor frenó un aviso al publicar: suma a las cifras por motivo.
pub async fn frenado(db: &Db, v: &Veredicto) {
    let claves = claves_frenado(v);
    let db = db.clone();
    let t = ahora();
    if let Ok(Err(e)) = bloqueante(move || db.con(|c| contar_frenado(c, &claves, t))).await {
        tracing::warn!("cifras de moderación: {e}");
    }
}

/// Después de un reporte: si lo publicó una cuenta oficial, el aviso lleva su
/// nombre y queda confirmado. Devuelve la fila al día.
pub fn tras_reportar(db: &Db, dispositivo: i64, fila: Fila, nuevo: bool, t: i64) -> rusqlite::Result<(Fila, bool)> {
    let id = fila.inc.id;
    let marcado = db.con(|c| -> rusqlite::Result<bool> {
        let Some((oficial, nombre)) = oficial_de(c, dispositivo)? else { return Ok(false) };
        let n = c.execute(
            "INSERT INTO avisos_oficiales(incidente_id, oficial_id, nombre, creado) VALUES (?1, ?2, ?3, ?4) ON CONFLICT(incidente_id) DO NOTHING",
            params![id, oficial, nombre, t],
        )?;
        if n > 0 {
            c.execute("UPDATE incidentes SET peso = peso + ?2, retenido = 0 WHERE id = ?1", params![id, PESO_OFICIAL])?;
            crate::db::recontar(c, id)?;
        }
        Ok(n > 0)
    })?;
    if !marcado {
        return Ok((fila, nuevo));
    }
    let liberado = fila.liberado || (fila.retenido && !nuevo);
    let fila = db.incidente(id)?.unwrap_or(fila);
    Ok((Fila { liberado, ..fila }, nuevo))
}

/// Mantención de cada minuto (estado.rs): vencimiento por inactividad y limpieza.
pub fn mantencion(db: &Db, t: i64) -> rusqlite::Result<()> {
    vencer_inactivos(db, t)?;
    db.con(|c| {
        c.execute("DELETE FROM codigos_oficiales WHERE vence < ?1", [t])?;
        c.execute("DELETE FROM programados WHERE fin < ?1", [t - 7 * DIA])?;
        c.execute(
            "DELETE FROM apelaciones WHERE incidente_id IN (SELECT id FROM incidentes WHERE liquidado = 1 AND actualizado < ?1)",
            [t - RETENCION_DETALLE_SEG],
        )?;
        c.execute("DELETE FROM decisiones WHERE creado < ?1", [t - RETENCION_REGISTRO_SEG])?;
        Ok(())
    })
}

/// Borra (con todo lo suyo) los dispositivos sin uso en 13 meses.
pub fn vencer_inactivos(db: &Db, t: i64) -> rusqlite::Result<usize> {
    let limite = t - INACTIVIDAD_SEG;
    let ids: Vec<i64> = db.con(|c| {
        c.prepare_cached("SELECT id FROM dispositivos WHERE ultimo_uso < ?1 AND creado < ?1 LIMIT 500")?
            .query_map([limite], |r| r.get::<_, i64>(0))?
            .collect::<rusqlite::Result<Vec<i64>>>()
    })?;
    for id in &ids {
        db.borrar_dispositivo(*id)?;
    }
    if !ids.is_empty() {
        tracing::info!("{} dispositivos borrados por 13 meses sin uso", ids.len());
    }
    Ok(ids.len())
}

// ---------- anotaciones para /cerca ----------

#[derive(Debug, Clone, Serialize)]
pub struct Gestion {
    /// en_gestion | resuelto
    pub marca: &'static str,
    pub texto: &'static str,
    pub nombre: String,
    pub desde: i64,
}

/// Un aviso público con lo que agrega este módulo.
#[derive(Debug, Clone, Serialize)]
pub struct Anotado {
    #[serde(flatten)]
    pub incidente: IncidentePublico,
    /// Nombre de la cuenta oficial que lo publicó o lo confirmó.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub oficial: Option<String>,
    /// El municipio ya lo tiene o lo resolvió.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gestion: Option<Gestion>,
}

fn gestion(marca: &str, nombre: String, desde: i64) -> Option<Gestion> {
    let (marca, texto) = match marca {
        "en_gestion" => ("en_gestion", "El municipio ya lo tiene"),
        "resuelto" => ("resuelto", "Resuelto por el municipio"),
        _ => return None,
    };
    Some(Gestion { marca, texto, nombre, desde })
}

fn anotar_uno(c: &Connection, inc: IncidentePublico) -> rusqlite::Result<Anotado> {
    let oficial: Option<String> = c
        .prepare_cached("SELECT nombre FROM avisos_oficiales WHERE incidente_id = ?1")?
        .query_row([inc.id], |r| r.get(0))
        .optional()?;
    let marca: Option<(String, String, i64)> = c
        .prepare_cached("SELECT marca, nombre, creado FROM marcas_oficiales WHERE incidente_id = ?1")?
        .query_row([inc.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?;
    Ok(Anotado { incidente: inc, oficial, gestion: marca.and_then(|(m, n, d)| gestion(&m, n, d)) })
}

/// Agrega la fuente oficial y la gestión municipal a los avisos, y suma los
/// avisos programados que tocan la zona.
pub fn anotar(db: &Db, lista: Vec<IncidentePublico>, punto: &Punto, radio: f64, t: i64) -> rusqlite::Result<(Vec<Anotado>, Vec<Value>)> {
    db.con(|c| {
        let anotados = lista.into_iter().map(|i| anotar_uno(c, i)).collect::<rusqlite::Result<Vec<_>>>()?;
        Ok((anotados, programados_cerca(c, punto, radio, t)?))
    })
}

const COLUMNAS_PROGRAMADO: &str = "p.id, p.nombre, p.tipo, p.texto, p.lat, p.lon, p.radio, p.inicio, p.fin";

fn programado_json(r: &rusqlite::Row<'_>, desde: Option<&Punto>, t: i64) -> rusqlite::Result<(Value, f64, i64)> {
    let tipo: String = r.get(2)?;
    let lat: f64 = r.get(4)?;
    let lon: f64 = r.get(5)?;
    let radio: i64 = r.get(6)?;
    let inicio: i64 = r.get(7)?;
    let fin: i64 = r.get(8)?;
    let distancia = desde.map(|p| p.distancia_m(&Punto { lat, lon })).unwrap_or(0.0);
    let mut v = json!({
        "id": r.get::<_, i64>(0)?,
        "fuente": r.get::<_, String>(1)?,
        "tipo": tipo,
        "nombre": nombre_en(&TIPOS_PROGRAMADO, &tipo).unwrap_or("Aviso programado"),
        "texto": r.get::<_, String>(3)?,
        "lat": lat,
        "lon": lon,
        "radio": radio,
        "inicio": inicio,
        "fin": fin,
        "en_curso": inicio <= t && t < fin,
    });
    if desde.is_some() {
        v["distancia_m"] = json!(distancia.round() as i64);
        v["te_afecta"] = json!(distancia <= radio as f64);
    }
    Ok((v, distancia, radio))
}

/// Avisos programados vigentes o de los próximos 7 días cuyo círculo toca la zona.
fn programados_cerca(c: &Connection, punto: &Punto, radio: f64, t: i64) -> rusqlite::Result<Vec<Value>> {
    let mut st = c.prepare_cached(&format!(
        "SELECT {COLUMNAS_PROGRAMADO} FROM programados p WHERE p.fin > ?1 AND p.inicio < ?2 ORDER BY p.inicio LIMIT 500"
    ))?;
    let filas = st.query_map(params![t, t + 7 * DIA], |r| programado_json(r, Some(punto), t))?;
    let mut v = Vec::new();
    for f in filas {
        let (j, d, r) = f?;
        if d <= r as f64 + radio {
            v.push(j);
        }
    }
    Ok(v)
}

#[derive(Deserialize)]
struct Zona {
    lat: f64,
    lon: f64,
    radio: Option<f64>,
}

async fn programados_publicos(State(e): State<Estado>, Query(z): Query<Zona>) -> Result<Response, ErrorApi> {
    let punto = Punto::new(z.lat, z.lon).ok_or_else(|| malo("Ubicación inválida"))?;
    let radio = z.radio.unwrap_or(1500.0).clamp(100.0, 5000.0);
    let db = e.db.clone();
    let t = ahora();
    let v = bloqueante(move || db.con(|c| programados_cerca(c, &punto, radio, t))).await??;
    Ok(cache_publico(Json(json!({ "ahora": t, "programados": v })), 60))
}

// ---------- derechos sobre los datos ----------

/// Tablas que exportar_con() recorre a mano; el resto se busca por sus claves foráneas.
const TABLAS_PROPIAS: [&str; 10] =
    ["dispositivos", "reportes", "votos", "denuncias", "bloqueos", "consentimientos", "codigos_borrado", "oficiales", "programados", "apelaciones"];

/// Columnas que dirían quién actuó sobre ti (quién te bloqueó, quién reportó lo
/// tuyo): no se exportan, para proteger a esa otra persona.
fn columna_de_otro(tabla: &str, columna: &str) -> bool {
    columna == "bloqueado" || (columna == "autor_id" && (tabla.contains("reporte") || tabla.contains("denuncia")))
}

/// Todo lo que el servidor guarda de un dispositivo, en JSON.
pub fn exportar_con(c: &Connection, d: i64, t: i64) -> rusqlite::Result<Value> {
    let dispositivo = c.query_row("SELECT creado, puntos, historial, ultimo_uso, token_hash, avisos FROM dispositivos WHERE id = ?1", [d], |r| {
        let historial: String = r.get(2)?;
        Ok(json!({
            "creado": r.get::<_, i64>(0)?,
            "puntos": r.get::<_, i64>(1)?,
            "historial": serde_json::from_str::<Value>(&historial).unwrap_or(Value::Null),
            "ultimo_uso_dia": r.get::<_, i64>(3)?,
            "huella_del_codigo": r.get::<_, String>(4)?,
            "aviso_sin_cuenta_usado": r.get::<_, i64>(5)? > 0,
        }))
    })?;
    let avisos = lista(
        c,
        "SELECT r.incidente_id, r.texto, r.creado, i.categoria, i.lat, i.lon, i.texto, i.revision, i.resuelto
         FROM reportes r JOIN incidentes i ON i.id = r.incidente_id WHERE r.dispositivo_id = ?1 ORDER BY r.creado",
        [d],
        |r| {
            Ok(json!({
                "aviso": r.get::<_, i64>(0)?,
                "texto_enviado": r.get::<_, String>(1)?,
                "enviado": r.get::<_, i64>(2)?,
                "categoria": r.get::<_, String>(3)?,
                "celda_lat": r.get::<_, f64>(4)?,
                "celda_lon": r.get::<_, f64>(5)?,
                "texto_publico_del_aviso": r.get::<_, String>(6)?,
                "en_revision": r.get::<_, i64>(7)? != 0,
                "resuelto": r.get::<_, i64>(8)? != 0,
            }))
        },
    )?;
    let votos = lista(c, "SELECT incidente_id, voto, creado FROM votos WHERE dispositivo_id = ?1 ORDER BY creado", [d], |r| {
        Ok(json!({ "aviso": r.get::<_, i64>(0)?, "voto": r.get::<_, String>(1)?, "creado": r.get::<_, i64>(2)? }))
    })?;
    let denuncias = lista(c, "SELECT incidente_id, motivo, creado FROM denuncias WHERE dispositivo_id = ?1 ORDER BY creado", [d], |r| {
        Ok(json!({ "aviso": r.get::<_, i64>(0)?, "motivo": r.get::<_, String>(1)?, "creado": r.get::<_, i64>(2)? }))
    })?;
    let bloqueos = lista(c, "SELECT creado FROM bloqueos WHERE bloqueador = ?1 ORDER BY creado", [d], |r| Ok(json!({ "creado": r.get::<_, i64>(0)? })))?;
    let consentimientos = lista(c, "SELECT version, aceptado FROM consentimientos WHERE dispositivo_id = ?1 ORDER BY aceptado", [d], |r| {
        Ok(json!({ "version": r.get::<_, String>(0)?, "aceptado": r.get::<_, i64>(1)? }))
    })?;
    let codigo_borrado = c
        .query_row("SELECT creado, huella FROM codigos_borrado WHERE dispositivo_id = ?1", [d], |r| {
            Ok(json!({ "creado": r.get::<_, i64>(0)?, "huella": r.get::<_, String>(1)? }))
        })
        .optional()?;
    let oficial = c
        .query_row("SELECT nombre, desde FROM oficiales WHERE dispositivo_id = ?1", [d], |r| {
            Ok(json!({ "nombre": r.get::<_, String>(0)?, "desde": r.get::<_, i64>(1)? }))
        })
        .optional()?;
    let programados = lista(
        c,
        &format!("SELECT {COLUMNAS_PROGRAMADO} FROM programados p JOIN oficiales o ON o.id = p.oficial_id WHERE o.dispositivo_id = ?1 ORDER BY p.inicio"),
        [d],
        |r| programado_json(r, None, t).map(|(v, _, _)| v),
    )?;
    let apelaciones = lista(
        c,
        "SELECT incidente_id, texto, creado, resultado, motivo, nota, respondido FROM apelaciones WHERE dispositivo_id = ?1 ORDER BY creado",
        [d],
        |r| {
            Ok(json!({
                "aviso": r.get::<_, i64>(0)?,
                "texto": r.get::<_, String>(1)?,
                "creado": r.get::<_, i64>(2)?,
                "resultado": r.get::<_, Option<String>>(3)?,
                "motivo": r.get::<_, Option<String>>(4)?,
                "nota": r.get::<_, Option<String>>(5)?,
                "respondido": r.get::<_, Option<i64>>(6)?,
            }))
        },
    )?;
    Ok(json!({
        "formato": 1,
        "generado": t,
        "explicacion": "Todo lo que este servidor de SOSpechoso guarda asociado al código de tu app. Las fechas son segundos desde el 1 de enero de 1970 (UTC). Los avisos guardan el centro de una celda de unos 100 m, nunca tu ubicación exacta.",
        "dispositivo": dispositivo,
        "avisos_que_publicaste": avisos,
        "votos": votos,
        "denuncias_que_hiciste": denuncias,
        "personas_que_dejaste_de_ver": bloqueos,
        "consentimientos": consentimientos,
        "codigo_de_borrado": codigo_borrado,
        "cuenta_oficial": oficial,
        "avisos_programados": programados,
        "apelaciones": apelaciones,
        "otras_funciones": Value::Object(otras_tablas(c, d)?),
        "no_incluye": [
            "Quién denunció o dejó de ver tus avisos: nunca se muestra, para proteger a esas personas.",
            "A quién dejaste de ver: solo la fecha, porque el código de la otra persona es un dato suyo.",
            "Tu ubicación exacta, tus contactos de confianza y tus ajustes: quedan solo en tu teléfono.",
            "Tu dirección IP: el servidor la usa solo en memoria para frenar abusos y no la guarda.",
        ],
    }))
}

/// Filas de las tablas de los módulos (modulos/*.rs) que apuntan a este
/// dispositivo, sin las columnas que identifican dispositivos.
fn otras_tablas(c: &Connection, d: i64) -> rusqlite::Result<Map<String, Value>> {
    let tablas: Vec<String> = c
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")?
        .query_map([], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    let mut salida = Map::new();
    for t in tablas.iter().filter(|t| !TABLAS_PROPIAS.contains(&t.as_str())) {
        let claves: Vec<String> = c
            .prepare("SELECT \"from\" FROM pragma_foreign_key_list(?1) WHERE \"table\" = 'dispositivos'")?
            .query_map([t], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let mut filas = Vec::new();
        for col in claves.iter().filter(|col| !columna_de_otro(t, col)) {
            let sql = format!("SELECT * FROM \"{}\" WHERE \"{}\" = ?1 LIMIT 5000", t.replace('"', "\"\""), col.replace('"', "\"\""));
            let mut st = c.prepare(&sql)?;
            let nombres: Vec<String> = st.column_names().map(|s| s.to_string()).collect();
            let mut rs = st.query([d])?;
            while let Some(r) = rs.next()? {
                let mut fila = Map::new();
                for (i, n) in nombres.iter().enumerate() {
                    if !claves.contains(n) {
                        fila.insert(n.clone(), valor(r.get_ref(i)?));
                    }
                }
                filas.push(Value::Object(fila));
            }
        }
        if !filas.is_empty() {
            salida.insert(t.clone(), Value::Array(filas));
        }
    }
    Ok(salida)
}

async fn exportar(State(e): State<Estado>, Extension(m): Extension<Arc<Modulo>>, Dispositivo(d): Dispositivo) -> Result<Response, ErrorApi> {
    limitar(&m.limites.datos, d)?;
    let db = e.db.clone();
    let t = ahora();
    let v = bloqueante(move || db.con(|c| exportar_con(c, d, t))).await??;
    let mut r = sin_cache(Json(v));
    r.headers_mut().insert(header::CONTENT_DISPOSITION, HeaderValue::from_static("attachment; filename=\"mis-datos-sospechoso.json\""));
    Ok(r)
}

async fn resumen(State(e): State<Estado>, Dispositivo(d): Dispositivo) -> Result<Response, ErrorApi> {
    let db = e.db.clone();
    let v = bloqueante(move || {
        db.con(|c| -> rusqlite::Result<Value> {
            let (creado, uso): (i64, i64) = c.query_row("SELECT creado, ultimo_uso FROM dispositivos WHERE id = ?1", [d], |r| Ok((r.get(0)?, r.get(1)?)))?;
            let consentimiento = c
                .query_row("SELECT version, aceptado FROM consentimientos WHERE dispositivo_id = ?1 ORDER BY aceptado DESC LIMIT 1", [d], |r| {
                    Ok(json!({ "version": r.get::<_, String>(0)?, "aceptado": r.get::<_, i64>(1)? }))
                })
                .optional()?;
            let codigo = c
                .query_row("SELECT creado FROM codigos_borrado WHERE dispositivo_id = ?1", [d], |r| Ok(json!({ "creado": r.get::<_, i64>(0)? })))
                .optional()?;
            let oficial = c
                .query_row("SELECT nombre, desde FROM oficiales WHERE dispositivo_id = ?1", [d], |r| {
                    Ok(json!({ "nombre": r.get::<_, String>(0)?, "desde": r.get::<_, i64>(1)? }))
                })
                .optional()?;
            Ok(json!({
                "creado": creado,
                "ultimo_uso": uso.max(dia_de(creado)),
                "vence": uso.max(creado) + INACTIVIDAD_SEG,
                "consentimiento": consentimiento,
                "codigo_borrado": codigo,
                "oficial": oficial,
            }))
        })
    })
    .await??;
    Ok(sin_cache(Json(v)))
}

#[derive(Deserialize)]
struct Consentimiento {
    version: String,
}

async fn consentir(
    State(e): State<Estado>,
    Extension(m): Extension<Arc<Modulo>>,
    Dispositivo(d): Dispositivo,
    Json(b): Json<Consentimiento>,
) -> Result<(StatusCode, Json<Value>), ErrorApi> {
    limitar(&m.limites.datos, d)?;
    let version = b.version.trim().to_string();
    if version.is_empty() || version.len() > 32 || !version.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.') {
        return Err(malo("Versión de los términos inválida"));
    }
    let db = e.db.clone();
    let t = ahora();
    let v = bloqueante(move || {
        db.con(|c| -> rusqlite::Result<Value> {
            c.execute(
                "INSERT INTO consentimientos(dispositivo_id, version, aceptado) VALUES (?1, ?2, ?3) ON CONFLICT DO NOTHING",
                params![d, version, t],
            )?;
            let aceptado: i64 =
                c.query_row("SELECT aceptado FROM consentimientos WHERE dispositivo_id = ?1 AND version = ?2", params![d, version], |r| r.get(0))?;
            Ok(json!({ "version": version, "aceptado": aceptado }))
        })
    })
    .await??;
    Ok((StatusCode::CREATED, Json(v)))
}

async fn crear_codigo_borrado(State(e): State<Estado>, Extension(m): Extension<Arc<Modulo>>, Dispositivo(d): Dispositivo) -> Result<Response, ErrorApi> {
    limitar(&m.limites.datos, d)?;
    let nuevo = codigo(LARGO_CODIGO_BORRADO);
    let h = huella_codigo(&nuevo);
    let db = e.db.clone();
    let t = ahora();
    bloqueante(move || {
        db.con(|c| {
            c.execute(
                "INSERT INTO codigos_borrado(dispositivo_id, huella, creado) VALUES (?1, ?2, ?3)
                 ON CONFLICT(dispositivo_id) DO UPDATE SET huella = excluded.huella, creado = excluded.creado",
                params![d, h, t],
            )
        })
    })
    .await??;
    Ok(sin_cache((StatusCode::CREATED, Json(json!({ "codigo": nuevo, "creado": t })))))
}

async fn quitar_codigo_borrado(State(e): State<Estado>, Dispositivo(d): Dispositivo) -> Result<StatusCode, ErrorApi> {
    let db = e.db.clone();
    bloqueante(move || db.con(|c| c.execute("DELETE FROM codigos_borrado WHERE dispositivo_id = ?1", [d]))).await??;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct CodigoBody {
    codigo: String,
}

/// Borrado sin el teléfono: con el código de borrado que la persona anotó.
async fn borrar_con_codigo(
    State(e): State<Estado>,
    Extension(m): Extension<Arc<Modulo>>,
    IpLimite(ip): IpLimite,
    Json(b): Json<CodigoBody>,
) -> Result<Response, ErrorApi> {
    let ip = ip.unwrap_or(IpAddr::from([0, 0, 0, 0]));
    m.mantener();
    limitar(&m.limites.borrar, ip)?;
    let normal = normalizar_codigo(&b.codigo);
    let no_existe = || ErrorApi::new(StatusCode::NOT_FOUND, "No encontramos ese código. Revisa que esté bien escrito: son 16 letras y números.");
    if normal.len() != LARGO_CODIGO_BORRADO {
        return Err(no_existe());
    }
    let h = huella_codigo(&normal);
    let db = e.db.clone();
    let borrado = bloqueante(move || -> rusqlite::Result<bool> {
        let id: Option<i64> = db.con(|c| c.query_row("SELECT dispositivo_id FROM codigos_borrado WHERE huella = ?1", [&h], |r| r.get(0)).optional())?;
        match id {
            Some(id) => db.borrar_dispositivo(id).map(|_| true),
            None => Ok(false),
        }
    })
    .await??;
    if !borrado {
        return Err(no_existe());
    }
    Ok(sin_cache(Json(json!({ "borrado": true }))))
}

// ---------- moderación: lo que ve quien publicó ----------

fn motivos_de_denuncia(c: &Connection, incidente: i64) -> rusqlite::Result<Vec<(String, i64)>> {
    c.prepare_cached("SELECT motivo, COUNT(*) AS n FROM denuncias WHERE incidente_id = ?1 GROUP BY motivo ORDER BY n DESC, motivo")?
        .query_map([incidente], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect()
}

struct AvisoBase {
    id: i64,
    categoria: Categoria,
    texto: String,
    creado: i64,
    actualizado: i64,
    revision: bool,
    estado_mod: Option<String>,
    motivo_mod: Option<String>,
    nota_mod: Option<String>,
    decidido: Option<i64>,
}

const COLUMNAS_BASE: &str = "i.id, i.categoria, i.texto, i.creado, i.actualizado, i.revision, m.estado, m.motivo, m.nota, m.decidido";

fn leer_base(r: &rusqlite::Row<'_>) -> rusqlite::Result<AvisoBase> {
    let clave: String = r.get(1)?;
    Ok(AvisoBase {
        id: r.get(0)?,
        categoria: Categoria::desde_clave(&clave).unwrap_or(Categoria::Otro),
        texto: r.get(2)?,
        creado: r.get(3)?,
        actualizado: r.get(4)?,
        revision: r.get::<_, i64>(5)? != 0,
        estado_mod: r.get(6)?,
        motivo_mod: r.get(7)?,
        nota_mod: r.get(8)?,
        decidido: r.get(9)?,
    })
}

impl AvisoBase {
    /// en_revision | retirado | restaurado
    fn situacion(&self) -> &'static str {
        match (self.revision, self.estado_mod.as_deref()) {
            (_, Some("retirado")) => "retirado",
            (true, _) => "en_revision",
            (false, None) => "denunciado",
            _ => "restaurado",
        }
    }

    fn decision(&self) -> Value {
        match (&self.estado_mod, &self.motivo_mod, self.decidido) {
            (Some(estado), Some(motivo), Some(fecha)) => {
                let mut v = explicar(estado, motivo, self.nota_mod.as_deref().unwrap_or(""));
                v["estado"] = json!(estado);
                v["fecha"] = json!(fecha);
                v
            }
            _ => Value::Null,
        }
    }
}

fn mis_revisiones_con(c: &Connection, d: i64) -> rusqlite::Result<Vec<Value>> {
    let avisos: Vec<AvisoBase> = c
        .prepare_cached(&format!(
            "SELECT {COLUMNAS_BASE} FROM reportes r JOIN incidentes i ON i.id = r.incidente_id
             LEFT JOIN moderacion m ON m.incidente_id = i.id
             WHERE r.dispositivo_id = ?1 AND (i.revision = 1 OR m.incidente_id IS NOT NULL)
             ORDER BY i.actualizado DESC LIMIT 50"
        ))?
        .query_map([d], leer_base)?
        .collect::<rusqlite::Result<_>>()?;
    let mut salida = Vec::with_capacity(avisos.len());
    for a in avisos {
        let situacion = a.situacion();
        let motivos: Vec<Value> = motivos_de_denuncia(c, a.id)?
            .into_iter()
            .map(|(k, _)| json!({ "clave": k, "nombre": nombre_en(&DENUNCIA, &k).unwrap_or("Otro problema") }))
            .collect();
        let apelacion = c
            .query_row(
                "SELECT texto, creado, resultado, motivo, nota, respondido FROM apelaciones WHERE incidente_id = ?1 AND dispositivo_id = ?2",
                params![a.id, d],
                |r| {
                    let resultado: Option<String> = r.get(2)?;
                    let motivo: Option<String> = r.get(3)?;
                    let nota: Option<String> = r.get(4)?;
                    let respuesta = match (&resultado, &motivo) {
                        (Some(res), Some(mo)) => explicar(if res == "acogida" { "restaurado" } else { "retirado" }, mo, nota.as_deref().unwrap_or("")),
                        _ => Value::Null,
                    };
                    Ok(json!({
                        "texto": r.get::<_, String>(0)?,
                        "creado": r.get::<_, i64>(1)?,
                        "resultado": resultado,
                        "respuesta": respuesta,
                        "respondido": r.get::<_, Option<i64>>(5)?,
                    }))
                },
            )
            .optional()?;
        let puede_apelar = apelacion.is_none() && situacion != "restaurado";
        let explicacion = match situacion {
            "en_revision" => "Varios vecinos lo denunciaron. Mientras una persona lo revisa, el aviso está oculto y solo tú lo ves.",
            "retirado" => "Una persona lo revisó y lo retiró. Solo tú lo ves.",
            _ => "Una persona lo revisó y volvió a estar visible para todos.",
        };
        salida.push(json!({
            "id": a.id,
            "categoria": a.categoria.clave(),
            "nombre": a.categoria.nombre(),
            "familia": familia_clave(a.categoria.familia()),
            "texto": a.texto,
            "creado": a.creado,
            "actualizado": a.actualizado,
            "situacion": situacion,
            "explicacion": explicacion,
            "motivos_denuncia": motivos,
            "decision": a.decision(),
            "apelacion": apelacion,
            "puede_apelar": puede_apelar,
        }));
    }
    Ok(salida)
}

async fn mis_revisiones(State(e): State<Estado>, Dispositivo(d): Dispositivo) -> Result<Response, ErrorApi> {
    let db = e.db.clone();
    let v = bloqueante(move || db.con(|c| mis_revisiones_con(c, d))).await??;
    Ok(sin_cache(Json(json!({ "avisos": v }))))
}

#[derive(Deserialize)]
struct NuevaApelacion {
    texto: String,
}

async fn apelar(
    State(e): State<Estado>,
    Extension(m): Extension<Arc<Modulo>>,
    Dispositivo(d): Dispositivo,
    Path(id): Path<i64>,
    Json(b): Json<NuevaApelacion>,
) -> Result<(StatusCode, Json<Value>), ErrorApi> {
    limitar(&m.limites.apelar, d)?;
    let texto = texto_limpio(&b.texto, 10, 500).ok_or_else(|| malo("Cuéntalo en 10 a 500 caracteres."))?;
    let db = e.db.clone();
    let t = ahora();
    bloqueante(move || {
        db.con(|c| {
            transaccion(c, |c| -> Result<(), ErrorApi> {
                let revision: Option<i64> = c.query_row("SELECT revision FROM incidentes WHERE id = ?1", [id], |r| r.get(0)).optional()?;
                match revision {
                    None => return Err(ErrorApi::new(StatusCode::NOT_FOUND, "Este aviso no existe")),
                    Some(0) => return Err(ErrorApi::new(StatusCode::CONFLICT, "Este aviso no está en revisión.")),
                    _ => {}
                }
                let autor = c
                    .query_row("SELECT 1 FROM reportes WHERE incidente_id = ?1 AND dispositivo_id = ?2", params![id, d], |_| Ok(()))
                    .optional()?
                    .is_some();
                if !autor {
                    return Err(ErrorApi::new(StatusCode::FORBIDDEN, "Solo quien publicó el aviso puede apelar."));
                }
                let n = c.execute(
                    "INSERT INTO apelaciones(incidente_id, dispositivo_id, texto, creado) VALUES (?1, ?2, ?3, ?4) ON CONFLICT DO NOTHING",
                    params![id, d, texto, t],
                )?;
                if n == 0 {
                    return Err(ErrorApi::new(StatusCode::CONFLICT, "Ya apelaste este aviso. Te contaremos la respuesta aquí mismo."));
                }
                contar(c, "apelacion.recibida", t)?;
                Ok(())
            })
        })
    })
    .await??;
    Ok((StatusCode::CREATED, Json(json!({ "recibida": true }))))
}

#[derive(Deserialize)]
struct Frenado {
    motivos: Vec<String>,
}

/// La app avisa que su revisión previa frenó un texto cuando la persona quiso
/// seguir. Llegan solo los motivos, nunca el texto.
async fn frenado_app(
    State(e): State<Estado>,
    Extension(m): Extension<Arc<Modulo>>,
    Dispositivo(d): Dispositivo,
    Json(b): Json<Frenado>,
) -> Result<StatusCode, ErrorApi> {
    limitar(&m.limites.frenados, d)?;
    let mut claves: Vec<String> = b.motivos.into_iter().filter(|k| nombre_en(&FRENADO, k).is_some()).collect();
    claves.sort();
    claves.dedup();
    if claves.is_empty() {
        return Err(malo("Motivo desconocido"));
    }
    let db = e.db.clone();
    let t = ahora();
    bloqueante(move || db.con(|c| contar_frenado(c, &claves, t))).await??;
    Ok(StatusCode::NO_CONTENT)
}

// ---------- informe público ----------

fn por_clave(cifras: &HashMap<(i64, String), i64>, s: i64, prefijo: &str, claves: impl Iterator<Item = &'static str>) -> Value {
    let mut m = Map::new();
    for k in claves {
        m.insert(k.to_string(), json!(cifras.get(&(s, format!("{prefijo}.{k}"))).copied().unwrap_or(0)));
    }
    Value::Object(m)
}

pub fn informe(c: &Connection, t: i64) -> rusqlite::Result<Value> {
    let hasta = semana_de(t);
    let desde = hasta - (SEMANAS_INFORME - 1) * SEMANA;
    let mut cifras: HashMap<(i64, String), i64> = HashMap::new();
    let mut st = c.prepare_cached("SELECT semana, clave, n FROM cifras_moderacion WHERE semana >= ?1")?;
    for f in st.query_map([desde], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)))? {
        let (s, k, n) = f?;
        cifras.insert((s, k), n);
    }
    let cifra = |s: i64, k: &str| cifras.get(&(s, k.to_string())).copied().unwrap_or(0);
    let mut semanas = Vec::new();
    let mut s = hasta;
    while s >= desde {
        semanas.push(json!({
            "inicio": s,
            "fin": s + SEMANA - 1,
            "denuncias": por_clave(&cifras, s, "denuncia", DENUNCIA.iter().map(|(k, _)| *k)),
            "en_revision": cifra(s, "revision"),
            "retirados": por_clave(&cifras, s, "retirado", RETIRO.iter().map(|m| m.clave)),
            "restaurados": por_clave(&cifras, s, "restaurado", RESTAURACION.iter().map(|m| m.clave)),
            "apelaciones": {
                "recibidas": cifra(s, "apelacion.recibida"),
                "acogidas": cifra(s, "apelacion.acogida"),
                "rechazadas": cifra(s, "apelacion.rechazada"),
            },
            "frenados": {
                "total": cifra(s, "frenado"),
                "por_motivo": por_clave(&cifras, s, "frenado", FRENADO.iter().map(|(k, _)| *k)),
            },
        }));
        s -= SEMANA;
    }
    Ok(json!({
        "generado": t,
        "semanas": semanas,
        "motivos": {
            "denuncia": pares_json(&DENUNCIA),
            "retiro": motivos_json(&RETIRO),
            "restauracion": motivos_json(&RESTAURACION),
            "frenado": pares_json(&FRENADO),
        },
    }))
}

async fn transparencia(State(e): State<Estado>) -> Result<Response, ErrorApi> {
    let db = e.db.clone();
    let t = ahora();
    let v = bloqueante(move || db.con(|c| informe(c, t))).await??;
    Ok(cache_publico(Json(v), 300))
}

// ---------- cuentas oficiales: lo que hace la cuenta ----------

fn registrar(c: &Connection, incidente: Option<i64>, accion: &str, motivo: &str, nota: &str, t: i64) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO decisiones(incidente_id, accion, motivo, nota, creado) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![incidente, accion, motivo, nota, t],
    )?;
    Ok(())
}

async fn vincular(
    State(e): State<Estado>,
    Extension(m): Extension<Arc<Modulo>>,
    Dispositivo(d): Dispositivo,
    Json(b): Json<CodigoBody>,
) -> Result<Json<Value>, ErrorApi> {
    limitar(&m.limites.vincular, d)?;
    let no_existe = || ErrorApi::new(StatusCode::NOT_FOUND, "Ese código no existe o ya se usó. Revisa que tenga 12 letras y números.");
    let normal = normalizar_codigo(&b.codigo);
    if normal.len() != LARGO_CODIGO_OFICIAL {
        return Err(no_existe());
    }
    let h = huella_codigo(&normal);
    let db = e.db.clone();
    let t = ahora();
    // Un solo uso: el código se borra al leerlo, aunque haya vencido.
    let fila: Option<(String, i64)> = bloqueante(move || {
        db.con(|c| {
            transaccion(c, |c| -> rusqlite::Result<Option<(String, i64)>> {
                let fila: Option<(String, i64)> = c
                    .query_row("SELECT nombre, vence FROM codigos_oficiales WHERE huella = ?1", [&h], |r| Ok((r.get(0)?, r.get(1)?)))
                    .optional()?;
                c.execute("DELETE FROM codigos_oficiales WHERE huella = ?1", [&h])?;
                let Some((nombre, vence)) = fila else { return Ok(None) };
                if vence > t {
                    c.execute(
                        "INSERT INTO oficiales(nombre, desde, dispositivo_id) VALUES (?1, ?2, ?3)
                         ON CONFLICT(dispositivo_id) DO UPDATE SET nombre = excluded.nombre, desde = excluded.desde",
                        params![nombre, t, d],
                    )?;
                    registrar(c, None, "oficial_vinculada", "cuenta_oficial", &nombre, t)?;
                }
                Ok(Some((nombre, vence)))
            })
        })
    })
    .await??;
    match fila {
        None => Err(no_existe()),
        Some((_, vence)) if vence <= t => Err(ErrorApi::new(StatusCode::GONE, "Ese código venció. Pide uno nuevo a quien opera el servidor.")),
        Some((nombre, _)) => Ok(Json(json!({ "oficial": { "nombre": nombre, "desde": t } }))),
    }
}

async fn oficial_yo(State(e): State<Estado>, Dispositivo(d): Dispositivo) -> Result<Response, ErrorApi> {
    let db = e.db.clone();
    let v = bloqueante(move || {
        db.con(|c| {
            c.query_row("SELECT nombre, desde FROM oficiales WHERE dispositivo_id = ?1", [d], |r| {
                Ok(json!({ "nombre": r.get::<_, String>(0)?, "desde": r.get::<_, i64>(1)? }))
            })
            .optional()
        })
    })
    .await??;
    Ok(sin_cache(Json(json!({ "oficial": v }))))
}

async fn dejar_oficial(State(e): State<Estado>, Dispositivo(d): Dispositivo) -> Result<StatusCode, ErrorApi> {
    let db = e.db.clone();
    let t = ahora();
    bloqueante(move || {
        db.con(|c| -> rusqlite::Result<()> {
            if let Some((_, nombre)) = oficial_de(c, d)? {
                c.execute("DELETE FROM oficiales WHERE dispositivo_id = ?1", [d])?;
                registrar(c, None, "oficial_dejada", "cuenta_oficial", &nombre, t)?;
            }
            Ok(())
        })
    })
    .await??;
    Ok(StatusCode::NO_CONTENT)
}

fn exigir_oficial(c: &Connection, d: i64) -> Result<(i64, String), ErrorApi> {
    oficial_de(c, d)?.ok_or_else(|| ErrorApi::new(StatusCode::FORBIDDEN, "Solo las cuentas oficiales pueden hacer esto."))
}

#[derive(Deserialize)]
struct NuevoProgramado {
    tipo: String,
    #[serde(default)]
    texto: String,
    lat: f64,
    lon: f64,
    radio: f64,
    inicio: i64,
    fin: i64,
}

async fn programar(
    State(e): State<Estado>,
    Extension(m): Extension<Arc<Modulo>>,
    Dispositivo(d): Dispositivo,
    Json(b): Json<NuevoProgramado>,
) -> Result<(StatusCode, Json<Value>), ErrorApi> {
    limitar(&m.limites.oficial, d)?;
    if nombre_en(&TIPOS_PROGRAMADO, &b.tipo).is_none() {
        return Err(malo("Tipo de aviso programado desconocido"));
    }
    let punto = Punto::new(b.lat, b.lon).ok_or_else(|| malo("Ubicación inválida"))?;
    if !(100.0..=5000.0).contains(&b.radio) {
        return Err(malo("El radio va de 100 m a 5 km."));
    }
    let t = ahora();
    if b.fin <= b.inicio || b.fin <= t {
        return Err(malo("El término tiene que ser después del inicio y todavía no pasar."));
    }
    if b.fin - b.inicio > 14 * DIA || b.inicio > t + 30 * DIA {
        return Err(malo("Un aviso programado dura hasta 14 días y empieza dentro de los próximos 30."));
    }
    let texto = texto_limpio(&b.texto, 0, 300).ok_or_else(|| malo("El detalle va hasta 300 caracteres."))?;
    let texto = if texto.is_empty() {
        texto
    } else {
        let v = moderacion::revisar(&texto, Categoria::ServicioCortado);
        if !v.permitido {
            return Err(ErrorApi::new(StatusCode::UNPROCESSABLE_ENTITY, "Ajusta el detalle: describe el corte o el trabajo, sin datos de personas."));
        }
        v.texto_publico
    };
    let lat = (punto.lat * 1e4).round() / 1e4;
    let lon = (punto.lon * 1e4).round() / 1e4;
    let radio = b.radio.round() as i64;
    let db = e.db.clone();
    let v = bloqueante(move || {
        db.con(|c| -> Result<Value, ErrorApi> {
            let (oficial, nombre) = exigir_oficial(c, d)?;
            c.execute(
                "INSERT INTO programados(oficial_id, nombre, tipo, texto, lat, lon, radio, inicio, fin, creado) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![oficial, nombre, b.tipo, texto, lat, lon, radio, b.inicio, b.fin, t],
            )?;
            let id = c.last_insert_rowid();
            Ok(c.query_row(&format!("SELECT {COLUMNAS_PROGRAMADO} FROM programados p WHERE p.id = ?1"), [id], |r| programado_json(r, None, t))?.0)
        })
    })
    .await??;
    Ok((StatusCode::CREATED, Json(v)))
}

async fn mis_programados(State(e): State<Estado>, Dispositivo(d): Dispositivo) -> Result<Response, ErrorApi> {
    let db = e.db.clone();
    let t = ahora();
    let v = bloqueante(move || {
        db.con(|c| -> Result<Vec<Value>, ErrorApi> {
            let (oficial, _) = exigir_oficial(c, d)?;
            Ok(lista(
                c,
                &format!("SELECT {COLUMNAS_PROGRAMADO} FROM programados p WHERE p.oficial_id = ?1 AND p.fin > ?2 ORDER BY p.inicio"),
                params![oficial, t],
                |r| programado_json(r, None, t).map(|(v, _, _)| v),
            )?)
        })
    })
    .await??;
    Ok(sin_cache(Json(json!({ "programados": v }))))
}

async fn quitar_programado(State(e): State<Estado>, Dispositivo(d): Dispositivo, Path(id): Path<i64>) -> Result<StatusCode, ErrorApi> {
    let db = e.db.clone();
    let n = bloqueante(move || {
        db.con(|c| -> Result<usize, ErrorApi> {
            let (oficial, _) = exigir_oficial(c, d)?;
            Ok(c.execute("DELETE FROM programados WHERE id = ?1 AND oficial_id = ?2", params![id, oficial])?)
        })
    })
    .await??;
    if n == 0 {
        return Err(ErrorApi::new(StatusCode::NOT_FOUND, "Ese aviso programado no existe o no es tuyo."));
    }
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct NuevaMarca {
    incidente: i64,
    marca: String,
}

/// «El municipio ya lo tiene» o «Resuelto por el municipio», solo en problemas del barrio.
async fn marcar(
    State(e): State<Estado>,
    Extension(m): Extension<Arc<Modulo>>,
    Dispositivo(d): Dispositivo,
    Json(b): Json<NuevaMarca>,
) -> Result<Json<Value>, ErrorApi> {
    limitar(&m.limites.oficial, d)?;
    if gestion(&b.marca, String::new(), 0).is_none() {
        return Err(malo("Marca desconocida"));
    }
    let db = e.db.clone();
    let t = ahora();
    let id = b.incidente;
    let anotado = bloqueante(move || -> Result<Anotado, ErrorApi> {
        db.con(|c| {
            transaccion(c, |c| -> Result<(), ErrorApi> {
                let (oficial, nombre) = exigir_oficial(c, d)?;
                let fila: Option<(String, i64)> =
                    c.query_row("SELECT categoria, revision FROM incidentes WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional()?;
                let Some((cat, 0)) = fila else { return Err(ErrorApi::new(StatusCode::NOT_FOUND, "Este aviso no existe")) };
                if Categoria::desde_clave(&cat).map(|c| c.familia()) != Some(Familia::Barrio) {
                    return Err(ErrorApi::new(StatusCode::CONFLICT, "Solo se marcan problemas del barrio: luminarias, basurales, cortes y otros."));
                }
                c.execute(
                    "INSERT INTO marcas_oficiales(incidente_id, oficial_id, marca, nombre, creado) VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(incidente_id) DO UPDATE SET oficial_id = excluded.oficial_id, marca = excluded.marca, nombre = excluded.nombre, creado = excluded.creado",
                    params![id, oficial, b.marca, nombre, t],
                )?;
                if b.marca == "resuelto" {
                    c.execute("UPDATE incidentes SET resuelto = 1, actualizado = ?2 WHERE id = ?1", params![id, t])?;
                }
                Ok(())
            })
        })?;
        let fila = db.incidente(id)?.ok_or_else(|| ErrorApi::new(StatusCode::NOT_FOUND, "Este aviso no existe"))?;
        Ok(db.con(|c| anotar_uno(c, publico(&fila, t, None)))?)
    })
    .await??;
    let _ = e.eventos.send(EventoVivo { tipo: "actualizado", aviso: false, incidente: anotado.incidente.clone() });
    Ok(Json(json!({ "incidente": anotado })))
}

// ---------- panel del operador ----------

fn aviso_operador(c: &Connection, a: &AvisoBase) -> rusqlite::Result<Value> {
    let motivos = motivos_de_denuncia(c, a.id)?;
    let total: i64 = motivos.iter().map(|(_, n)| n).sum();
    let ultima: Option<i64> = c.query_row("SELECT MAX(creado) FROM denuncias WHERE incidente_id = ?1", [a.id], |r| r.get(0))?;
    let apelaciones = lista(c, "SELECT id, texto, creado, resultado FROM apelaciones WHERE incidente_id = ?1 ORDER BY creado", [a.id], |r| {
        Ok(json!({ "id": r.get::<_, i64>(0)?, "texto": r.get::<_, String>(1)?, "creado": r.get::<_, i64>(2)?, "resultado": r.get::<_, Option<String>>(3)? }))
    })?;
    let oficial: Option<String> = c.query_row("SELECT nombre FROM avisos_oficiales WHERE incidente_id = ?1", [a.id], |r| r.get(0)).optional()?;
    let (reporteros, confirmaciones, desmentidos): (i64, i64, i64) =
        c.query_row("SELECT reporteros, confirmaciones, desmentidos FROM incidentes WHERE id = ?1", [a.id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    Ok(json!({
        "id": a.id,
        "categoria": a.categoria.clave(),
        "nombre": a.categoria.nombre(),
        "familia": familia_clave(a.categoria.familia()),
        "texto": a.texto,
        "creado": a.creado,
        "actualizado": a.actualizado,
        "situacion": a.situacion(),
        "reporteros": reporteros,
        "confirmaciones": confirmaciones,
        "desmentidos": desmentidos,
        "denuncias": motivos.iter().map(|(k, n)| json!({ "clave": k, "nombre": nombre_en(&DENUNCIA, k).unwrap_or("Otro problema"), "n": n })).collect::<Vec<_>>(),
        "total_denuncias": total,
        "ultima_denuncia": ultima,
        "decision": a.decision(),
        "apelaciones": apelaciones,
        "oficial": oficial,
    }))
}

/// Ocultos por denuncias, y también los visibles que juntaron varias denuncias sin
/// peso suficiente para ocultarlos (defensa.rs): los mira una persona.
const EN_COLA: &str = "(i.revision = 1 OR (SELECT COUNT(*) FROM denuncias d WHERE d.incidente_id = i.id
    AND d.creado > COALESCE(m.decidido, 0)) >= 3) AND (m.estado IS NULL OR m.estado = 'restaurado')";
const _: () = assert!(crate::defensa::DENUNCIAS_A_COLA == 3);

fn cola_con(c: &Connection) -> rusqlite::Result<Vec<Value>> {
    let avisos: Vec<AvisoBase> = c
        .prepare_cached(&format!(
            "SELECT {COLUMNAS_BASE} FROM incidentes i LEFT JOIN moderacion m ON m.incidente_id = i.id
             WHERE {EN_COLA}
             ORDER BY (SELECT MAX(creado) FROM denuncias d WHERE d.incidente_id = i.id), i.id LIMIT 100"
        ))?
        .query_map([], leer_base)?
        .collect::<rusqlite::Result<_>>()?;
    avisos.iter().map(|a| aviso_operador(c, a)).collect()
}

fn contar_pendientes(c: &Connection) -> rusqlite::Result<(i64, i64, i64)> {
    c.query_row(
        &format!(
            "SELECT
               (SELECT COUNT(*) FROM incidentes i LEFT JOIN moderacion m ON m.incidente_id = i.id WHERE {EN_COLA}),
               (SELECT COUNT(*) FROM apelaciones WHERE resultado IS NULL),
               (SELECT COUNT(*) FROM oficiales)"
        ),
        [],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
    )
}

async fn op_estado(_: Operador, State(e): State<Estado>) -> Result<Response, ErrorApi> {
    let db = e.db.clone();
    let (cola, apelaciones, oficiales) = bloqueante(move || db.con(contar_pendientes)).await??;
    Ok(sin_cache(Json(json!({
        "activo": true,
        "cola": cola,
        "apelaciones": apelaciones,
        "oficiales": oficiales,
        "defensa": { "manual_hasta": e.defensa.manual_hasta(), "automatica_hasta": e.defensa.automatico_hasta() },
        "motivos": { "retiro": motivos_json(&RETIRO), "restauracion": motivos_json(&RESTAURACION) },
    }))))
}

#[derive(Deserialize)]
struct ModoDefensa {
    /// Cuántas horas dura (0 la apaga).
    horas: i64,
}

/// Enciende o apaga a mano la defensa: mientras dura, crear un teléfono exige
/// prueba de trabajo y lo que publican los recién llegados no suena.
async fn op_defensa(quien: Operador, State(e): State<Estado>, Json(b): Json<ModoDefensa>) -> Result<Json<Value>, ErrorApi> {
    if !(0..=24).contains(&b.horas) {
        return Err(malo("Elige entre 0 y 24 horas."));
    }
    let db = e.db.clone();
    let t = ahora();
    let (accion, nota) = if b.horas > 0 { ("defensa_encendida", format!("Por {} h", b.horas)) } else { ("defensa_apagada", String::new()) };
    let horas = b.horas;
    bloqueante(move || {
        db.con(|c| -> rusqlite::Result<()> {
            registrar(c, None, accion, "", &nota, t)?;
            quien.anotar(c, "moderacion.defensa", json!({ "horas": horas }), t)
        })
    })
    .await??;
    e.defensa.fijar_manual(if b.horas > 0 { t + b.horas * 3600 } else { 0 });
    Ok(Json(json!({ "manual_hasta": e.defensa.manual_hasta() })))
}

async fn op_cola(_: Operador, State(e): State<Estado>) -> Result<Response, ErrorApi> {
    let db = e.db.clone();
    let v = bloqueante(move || db.con(cola_con)).await??;
    Ok(sin_cache(Json(json!({ "avisos": v }))))
}

/// Qué decide el operador sobre un aviso en revisión o sobre una apelación.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Accion {
    Retirar,
    Restaurar,
}

/// Aplica una decisión y responde las apelaciones pendientes del aviso.
/// Retirar un aviso ya retirado solo sirve para responder (rechazar) apelaciones.
fn decidir(c: &Connection, quien: &Operador, id: i64, accion: Accion, motivo: &str, nota: &str, t: i64) -> Result<(), ErrorApi> {
    let lista: &'static [MotivoDecision] = if accion == Accion::Retirar { &RETIRO } else { &RESTAURACION };
    if buscar(lista, motivo).is_none() {
        return Err(malo("Elige un motivo de la lista."));
    }
    transaccion(c, |c| -> Result<(), ErrorApi> {
        quien.sin_conflicto(c, id)?;
        let fila: Option<(bool, Option<String>)> = c
            .query_row(
                &format!(
                    "SELECT i.revision = 1 OR ({EN_COLA}), m.estado FROM incidentes i LEFT JOIN moderacion m ON m.incidente_id = i.id WHERE i.id = ?1"
                ),
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((por_revisar, estado)) = fila else { return Err(ErrorApi::new(StatusCode::NOT_FOUND, "Este aviso no existe")) };
        if !por_revisar {
            return Err(ErrorApi::new(StatusCode::CONFLICT, "Este aviso ya no está en revisión."));
        }
        let ya_retirado = estado.as_deref() == Some("retirado");
        if !(accion == Accion::Retirar && ya_retirado) {
            let estado = if accion == Accion::Retirar { "retirado" } else { "restaurado" };
            let base: i64 = c.query_row(&format!("SELECT {}", crate::defensa::PESO_DENUNCIAS), [id], |r| r.get(0))?;
            c.execute(
                "INSERT INTO moderacion(incidente_id, estado, motivo, nota, decidido, base_denuncias) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(incidente_id) DO UPDATE SET estado = excluded.estado, motivo = excluded.motivo, nota = excluded.nota,
                   decidido = excluded.decidido, base_denuncias = excluded.base_denuncias",
                params![id, estado, motivo, nota, t, base],
            )?;
            c.execute("UPDATE incidentes SET revision = ?2 WHERE id = ?1", params![id, accion == Accion::Retirar])?;
            contar(c, &format!("{estado}.{motivo}"), t)?;
        }
        let resultado = if accion == Accion::Restaurar { "acogida" } else { "rechazada" };
        let respondidas = c.execute(
            "UPDATE apelaciones SET resultado = ?2, motivo = ?3, nota = ?4, respondido = ?5 WHERE incidente_id = ?1 AND resultado IS NULL",
            params![id, resultado, motivo, nota, t],
        )?;
        if accion == Accion::Retirar && ya_retirado && respondidas == 0 {
            return Err(ErrorApi::new(StatusCode::CONFLICT, "Este aviso ya está retirado."));
        }
        for _ in 0..respondidas {
            contar(c, &format!("apelacion.{resultado}"), t)?;
        }
        let registro = match (accion, ya_retirado) {
            (Accion::Retirar, true) => "mantener",
            (Accion::Retirar, false) => "retirar",
            (Accion::Restaurar, _) => "restaurar",
        };
        registrar(c, Some(id), registro, motivo, nota, t)?;
        quien.anotar(c, &format!("moderacion.{registro}"), json!({ "aviso": id, "motivo": motivo }), t)?;
        Ok(())
    })
}

#[derive(Deserialize)]
struct Decision {
    decision: String,
    motivo: String,
    #[serde(default)]
    nota: String,
}

async fn aplicar(e: &Estado, quien: Operador, id: i64, accion: Accion, motivo: String, nota: String) -> Result<Json<Value>, ErrorApi> {
    let nota = texto_limpio(&nota, 0, 300).ok_or_else(|| malo("La nota va hasta 300 caracteres."))?;
    let db = e.db.clone();
    let t = ahora();
    let fila = bloqueante(move || -> Result<Fila, ErrorApi> {
        db.con(|c| decidir(c, &quien, id, accion, &motivo, &nota, t))?;
        db.incidente(id)?.ok_or_else(|| ErrorApi::new(StatusCode::NOT_FOUND, "Este aviso no existe"))
    })
    .await??;
    if accion == Accion::Restaurar {
        let _ = e.eventos.send(EventoVivo { tipo: "actualizado", aviso: false, incidente: publico(&fila, t, None) });
    }
    Ok(Json(json!({ "ok": true, "id": id, "visible": !fila.revision })))
}

async fn op_decidir(quien: Operador, State(e): State<Estado>, Path(id): Path<i64>, Json(b): Json<Decision>) -> Result<Json<Value>, ErrorApi> {
    let accion = match b.decision.as_str() {
        "retirar" => Accion::Retirar,
        "restaurar" => Accion::Restaurar,
        _ => return Err(malo("Decide restaurar o retirar.")),
    };
    aplicar(&e, quien, id, accion, b.motivo, b.nota).await
}

fn apelaciones_con(c: &Connection) -> rusqlite::Result<Vec<Value>> {
    let pendientes: Vec<(i64, i64, String, i64)> = c
        .prepare_cached("SELECT id, incidente_id, texto, creado FROM apelaciones WHERE resultado IS NULL ORDER BY creado LIMIT 100")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut salida = Vec::new();
    for (id, inc, texto, creado) in pendientes {
        let base = c
            .query_row(
                &format!("SELECT {COLUMNAS_BASE} FROM incidentes i LEFT JOIN moderacion m ON m.incidente_id = i.id WHERE i.id = ?1"),
                [inc],
                leer_base,
            )
            .optional()?;
        let Some(base) = base else { continue };
        salida.push(json!({ "id": id, "texto": texto, "creado": creado, "aviso": aviso_operador(c, &base)? }));
    }
    Ok(salida)
}

async fn op_apelaciones(_: Operador, State(e): State<Estado>) -> Result<Response, ErrorApi> {
    let db = e.db.clone();
    let v = bloqueante(move || db.con(apelaciones_con)).await??;
    Ok(sin_cache(Json(json!({ "apelaciones": v }))))
}

#[derive(Deserialize)]
struct Respuesta {
    resultado: String,
    motivo: String,
    #[serde(default)]
    nota: String,
}

async fn op_responder(quien: Operador, State(e): State<Estado>, Path(id): Path<i64>, Json(b): Json<Respuesta>) -> Result<Json<Value>, ErrorApi> {
    let accion = match b.resultado.as_str() {
        "acogida" => Accion::Restaurar,
        "rechazada" => Accion::Retirar,
        _ => return Err(malo("Responde acoger o rechazar.")),
    };
    let db = e.db.clone();
    let apelacion: Option<(i64, Option<String>)> = bloqueante(move || {
        db.con(|c| c.query_row("SELECT incidente_id, resultado FROM apelaciones WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?))).optional())
    })
    .await??;
    match apelacion {
        None => Err(ErrorApi::new(StatusCode::NOT_FOUND, "Esta apelación no existe")),
        Some((_, Some(_))) => Err(ErrorApi::new(StatusCode::CONFLICT, "Esta apelación ya tiene respuesta.")),
        Some((inc, None)) => aplicar(&e, quien, inc, accion, b.motivo, b.nota).await,
    }
}

async fn op_oficiales(_: Operador, State(e): State<Estado>) -> Result<Response, ErrorApi> {
    let db = e.db.clone();
    let t = ahora();
    let v = bloqueante(move || {
        db.con(|c| -> rusqlite::Result<Value> {
            let cuentas = lista(
                c,
                "SELECT o.id, o.nombre, o.desde, (SELECT COUNT(*) FROM programados p WHERE p.oficial_id = o.id AND p.fin > ?1),
                        (SELECT COUNT(*) FROM avisos_oficiales a WHERE a.oficial_id = o.id)
                 FROM oficiales o ORDER BY o.desde DESC",
                [t],
                |r| {
                    Ok(json!({
                        "id": r.get::<_, i64>(0)?,
                        "nombre": r.get::<_, String>(1)?,
                        "desde": r.get::<_, i64>(2)?,
                        "programados": r.get::<_, i64>(3)?,
                        "avisos": r.get::<_, i64>(4)?,
                    }))
                },
            )?;
            let codigos = lista(c, "SELECT nombre, creado, vence FROM codigos_oficiales WHERE vence > ?1 ORDER BY creado DESC", [t], |r| {
                Ok(json!({ "nombre": r.get::<_, String>(0)?, "creado": r.get::<_, i64>(1)?, "vence": r.get::<_, i64>(2)? }))
            })?;
            Ok(json!({ "cuentas": cuentas, "codigos": codigos }))
        })
    })
    .await??;
    Ok(sin_cache(Json(v)))
}

#[derive(Deserialize)]
struct NuevoCodigoOficial {
    nombre: String,
}

async fn op_codigo_oficial(quien: Operador, State(e): State<Estado>, Json(b): Json<NuevoCodigoOficial>) -> Result<Response, ErrorApi> {
    let nombre = texto_limpio(&b.nombre, 3, 60).filter(|n| !n.contains('\n')).ok_or_else(|| malo("El nombre visible va de 3 a 60 caracteres."))?;
    let nuevo = codigo(LARGO_CODIGO_OFICIAL);
    let h = huella_codigo(&nuevo);
    let db = e.db.clone();
    let t = ahora();
    let vence = t + VIGENCIA_CODIGO_OFICIAL;
    let n2 = nombre.clone();
    bloqueante(move || {
        db.con(|c| -> rusqlite::Result<()> {
            c.execute("INSERT INTO codigos_oficiales(huella, nombre, creado, vence) VALUES (?1, ?2, ?3, ?4)", params![h, n2, t, vence])?;
            registrar(c, None, "oficial_codigo", "cuenta_oficial", &n2, t)?;
            quien.anotar(c, "moderacion.oficial_codigo", json!({ "nombre": n2 }), t)
        })
    })
    .await??;
    Ok(sin_cache((StatusCode::CREATED, Json(json!({ "codigo": nuevo, "nombre": nombre, "vence": vence })))))
}

async fn op_revocar(quien: Operador, State(e): State<Estado>, Path(id): Path<i64>) -> Result<StatusCode, ErrorApi> {
    let db = e.db.clone();
    let t = ahora();
    let n = bloqueante(move || {
        db.con(|c| -> rusqlite::Result<usize> {
            let nombre: Option<String> = c.query_row("SELECT nombre FROM oficiales WHERE id = ?1", [id], |r| r.get(0)).optional()?;
            let n = c.execute("DELETE FROM oficiales WHERE id = ?1", [id])?;
            if let Some(nombre) = nombre {
                registrar(c, None, "oficial_revocada", "cuenta_oficial", &nombre, t)?;
                quien.anotar(c, "moderacion.oficial_revocada", json!({ "nombre": nombre }), t)?;
            }
            Ok(n)
        })
    })
    .await??;
    if n == 0 {
        return Err(ErrorApi::new(StatusCode::NOT_FOUND, "Esa cuenta oficial no existe."));
    }
    Ok(StatusCode::NO_CONTENT)
}

fn nombre_motivo(accion: &str, motivo: &str) -> &'static str {
    let lista: &'static [MotivoDecision] = match accion {
        "retirar" | "mantener" => &RETIRO,
        "restaurar" => &RESTAURACION,
        "defensa_encendida" | "defensa_apagada" => return "Defensa contra ataques",
        _ => return "Cuenta oficial",
    };
    buscar(lista, motivo).map(|m| m.nombre).unwrap_or("Otro")
}

async fn op_registro(_: Operador, State(e): State<Estado>) -> Result<Response, ErrorApi> {
    let db = e.db.clone();
    let v = bloqueante(move || {
        db.con(|c| {
            lista(c, "SELECT id, incidente_id, accion, motivo, nota, creado FROM decisiones ORDER BY id DESC LIMIT 200", [], |r| {
                let accion: String = r.get(2)?;
                let motivo: String = r.get(3)?;
                Ok(json!({
                    "id": r.get::<_, i64>(0)?,
                    "aviso": r.get::<_, Option<i64>>(1)?,
                    "accion": accion,
                    "motivo": motivo,
                    "nombre_motivo": nombre_motivo(&accion, &motivo),
                    "nota": r.get::<_, String>(4)?,
                    "creado": r.get::<_, i64>(5)?,
                }))
            })
        })
    })
    .await??;
    Ok(sin_cache(Json(json!({ "decisiones": v }))))
}

// ---------- rutas ----------

pub fn rutas() -> Router<Estado> {
    Router::new()
        // derechos sobre los datos
        .route("/dispositivos/yo/datos", get(exportar))
        .route("/dispositivos/yo/resumen", get(resumen))
        .route("/dispositivos/yo/consentimiento", post(consentir))
        .route("/dispositivos/yo/codigo-borrado", post(crear_codigo_borrado).delete(quitar_codigo_borrado))
        .route("/borrar", post(borrar_con_codigo))
        // moderación: quien publicó
        .route("/moderacion/mios", get(mis_revisiones))
        .route("/moderacion/frenado", post(frenado_app))
        .route("/incidentes/{id}/apelacion", post(apelar))
        // público
        .route("/transparencia", get(transparencia))
        .route("/numeros-locales", get(numeros_locales))
        .route("/programados", get(programados_publicos))
        // cuentas oficiales
        .route("/oficiales/vincular", post(vincular))
        .route("/oficiales/yo", get(oficial_yo).delete(dejar_oficial))
        .route("/oficiales/programados", get(mis_programados).post(programar))
        .route("/oficiales/programados/{id}", delete(quitar_programado))
        .route("/oficiales/marcas", post(marcar))
        // panel del operador (acceso: exigir_operador)
        .route("/operador/estado", get(op_estado))
        .route("/operador/defensa", post(op_defensa))
        .route("/operador/cola", get(op_cola))
        .route("/operador/avisos/{id}/decision", post(op_decidir))
        .route("/operador/apelaciones", get(op_apelaciones))
        .route("/operador/apelaciones/{id}", post(op_responder))
        .route("/operador/oficiales", get(op_oficiales))
        .route("/operador/oficiales/codigos", post(op_codigo_oficial))
        .route("/operador/oficiales/{id}/revocar", post(op_revocar))
        .route("/operador/registro", get(op_registro))
        .layer(Extension(Arc::new(Modulo::desde_entorno())))
}
