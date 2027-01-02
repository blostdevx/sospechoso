//! Identidad: cuentas opcionales con MFA, sesiones, roles con alcance y
//! registro de auditoría encadenado.
//!
//! Leer y usar SOS nunca piden cuenta: cada teléfono es un dispositivo anónimo
//! con su token (api::Dispositivo). Sin cuenta se publica un solo aviso; con
//! cuenta (Google o correo) se sigue publicando y el voto pesa por nivel.
//! También sirve para cargos (junta de vecinos, moderación, municipio).
//!
//! Mapa del módulo (detalle y tabla de cumplimiento en docs/seguridad-identidad.md):
//! - config: clave maestra (SOSPECHOSO_CLAVE_MAESTRA o archivo 0600), pepper, origen.
//! - contrasena: Argon2id, largo mínimo 12, lista local de filtradas.
//! - totp (RFC 6238), recuperacion (10 códigos de un uso), passkeys (WebAuthn).
//! - sesion: tokens de 256 bits guardados como hash, cookie o cabecera, CSRF,
//!   plazos, step-up y los extractores Sesion, StepUp, StepUpFuerte y RequierePermiso.
//! - roles: Permiso, Rol, Cargo y la matriz, en un solo lugar.
//! - auditoria: filas que solo se agregan, encadenadas por hash y selladas.
//! - cuentas, admin, junta: rutas HTTP. cli: subcomandos del binario.

pub mod admin;
pub mod auditoria;
pub mod cli;
pub mod config;
pub mod contrasena;
pub mod cuentas;
pub mod junta;
pub mod limites;
pub mod passkeys;
pub mod recuperacion;
pub mod roles;
pub mod sesion;
pub mod totp;

use crate::estado::Estado;
use axum::Json;
use axum::Router;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use rusqlite::Connection;
use std::borrow::Cow;

pub use roles::{Alcance, Cargo, Permiso, Rol};
pub use sesion::{RequierePermiso, Sesion, StepUp, StepUpFuerte};

pub fn rutas() -> Router<Estado> {
    Router::new().merge(cuentas::rutas()).merge(admin::rutas()).merge(junta::rutas())
}

const ESQUEMA: &str = include_str!("esquema.sql");

/// Corre después de los demás módulos: cargos de junta apunta a grupo_miembros.
pub fn esquema(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(ESQUEMA)?;
    // Borrado con espera: cuándo se pidió y cuándo se cumple.
    for columna in ["borrar_desde", "borrar_en"] {
        let hay: i64 = c.query_row("SELECT COUNT(*) FROM pragma_table_info('cuentas') WHERE name = ?1", [columna], |r| r.get(0))?;
        if hay == 0 {
            c.execute_batch(&format!("ALTER TABLE cuentas ADD COLUMN {columna} INTEGER"))?;
        }
    }
    Ok(())
}

// ---------- errores ----------

/// Error con un código estable para la web y, si corresponde, segundos de espera.
#[derive(Debug)]
pub struct Falla {
    pub estado: StatusCode,
    pub codigo: &'static str,
    pub mensaje: Cow<'static, str>,
    pub espera: Option<i64>,
}

impl Falla {
    pub fn new(estado: StatusCode, codigo: &'static str, mensaje: impl Into<Cow<'static, str>>) -> Falla {
        Falla { estado, codigo, mensaje: mensaje.into(), espera: None }
    }
    pub fn interna() -> Falla {
        Falla::new(StatusCode::INTERNAL_SERVER_ERROR, "interno", "Error interno, intenta de nuevo")
    }
    pub fn sin_sesion() -> Falla {
        Falla::new(StatusCode::UNAUTHORIZED, "sin_sesion", "Tu sesión terminó. Vuelve a entrar a tu cuenta.")
    }
    pub fn prohibido(mensaje: impl Into<Cow<'static, str>>) -> Falla {
        Falla::new(StatusCode::FORBIDDEN, "sin_permiso", mensaje)
    }
    pub fn mala(mensaje: impl Into<Cow<'static, str>>) -> Falla {
        Falla::new(StatusCode::BAD_REQUEST, "solicitud", mensaje)
    }
    pub fn frenado(espera: i64) -> Falla {
        let mut f = Falla::new(
            StatusCode::TOO_MANY_REQUESTS,
            "frenado",
            format!("Demasiados intentos. Espera {} y vuelve a probar.", limites::espera_txt(espera)),
        );
        f.espera = Some(espera);
        f
    }
    pub fn sin_llaves() -> Falla {
        Falla::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "sin_clave_maestra",
            "Este servidor todavía no puede crear ni abrir cuentas: falta configurar su clave maestra. El resto de la app funciona igual.",
        )
    }
    /// Para quienes usan ErrorApi (operador.rs, grupos.rs).
    pub fn a_error_api(&self) -> crate::api::ErrorApi {
        crate::api::ErrorApi::new(self.estado, self.mensaje.to_string())
    }
}

impl IntoResponse for Falla {
    fn into_response(self) -> Response {
        let cuerpo = serde_json::json!({ "error": self.mensaje, "codigo": self.codigo, "espera": self.espera });
        let mut r = (self.estado, Json(cuerpo)).into_response();
        if let Some(s) = self.espera
            && let Ok(v) = HeaderValue::from_str(&s.max(1).to_string())
        {
            r.headers_mut().insert(header::RETRY_AFTER, v);
        }
        r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        r
    }
}

impl From<rusqlite::Error> for Falla {
    fn from(e: rusqlite::Error) -> Self {
        tracing::error!("identidad db: {e}");
        Falla::interna()
    }
}

pub type Res<T> = Result<T, Falla>;

/// spawn_blocking con nuestro error.
pub async fn bloq<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Res<T> {
    tokio::task::spawn_blocking(f).await.map_err(|_| Falla::interna())
}

// ---------- utilidades ----------

pub fn aleatorio<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    rand::fill(&mut b);
    b
}

pub fn sha256(datos: &[u8]) -> [u8; 32] {
    use sha2::Digest;
    sha2::Sha256::digest(datos).into()
}

pub fn hmac256(clave: &[u8], partes: &[&[u8]]) -> [u8; 32] {
    use hmac::{KeyInit, Mac};
    let mut m = <hmac::Hmac<sha2::Sha256> as KeyInit>::new_from_slice(clave).expect("HMAC acepta cualquier largo");
    for p in partes {
        m.update(&(p.len() as u64).to_be_bytes());
        m.update(p);
    }
    m.finalize().into_bytes().into()
}

/// Comparación en tiempo constante.
pub fn iguales(a: &[u8], b: &[u8]) -> bool {
    use subtle::ConstantTimeEq;
    a.len() == b.len() && bool::from(a.ct_eq(b))
}

/// ¿Hay al menos un administrador de la instancia con rol vigente?
pub fn hay_administradores(c: &Connection, ahora: i64) -> rusqlite::Result<bool> {
    c.query_row(
        "SELECT EXISTS(SELECT 1 FROM roles_asignados r JOIN cuentas k ON k.id = r.cuenta_id
          WHERE r.rol = 'administrador' AND k.estado = 'activa' AND k.borrar_en IS NULL AND (r.vence IS NULL OR r.vence > ?1))",
        [ahora],
        |r| r.get(0),
    )
}

/// Cuenta ligada a un dispositivo anónimo, si la hay y está activa.
pub fn cuenta_de_dispositivo(c: &Connection, dispositivo: i64) -> rusqlite::Result<Option<i64>> {
    use rusqlite::OptionalExtension;
    c.query_row(
        "SELECT d.cuenta_id FROM cuenta_dispositivos d JOIN cuentas k ON k.id = d.cuenta_id WHERE d.dispositivo_id = ?1 AND k.estado = 'activa' AND k.borrar_en IS NULL",
        [dispositivo],
        |r| r.get(0),
    )
    .optional()
}

/// Para la mantención periódica: borra lo vencido (sesiones, cuentas a medio crear, accesos viejos).
pub fn olvidar(c: &Connection, ahora: i64) -> rusqlite::Result<()> {
    c.execute("DELETE FROM sesiones WHERE vence <= ?1", [ahora])?;
    c.execute("DELETE FROM cuentas WHERE estado = 'pendiente' AND creada < ?1", [ahora - cuentas::PENDIENTE_SEG])?;
    cuentas::cumplir_borrados(c, ahora)?;
    c.execute("DELETE FROM externa_reposo WHERE hasta <= ?1", [ahora])?;
    c.execute("DELETE FROM cuenta_accesos WHERE creado < ?1", [ahora - 90 * 86400])?;
    c.execute("DELETE FROM identidad_intentos WHERE ultimo < ?1", [ahora - 7 * 86400])?;
    c.execute("UPDATE solicitudes_rol SET estado = 'vencida' WHERE estado = 'pendiente' AND caduca <= ?1", [ahora])?;
    Ok(())
}
