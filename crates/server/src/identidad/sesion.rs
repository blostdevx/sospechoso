//! Sesiones de cuenta y los extractores para el resto del servidor.
//!
//! - Token de 256 bits al azar; en la base solo su SHA-256. Nunca se acepta un
//!   identificador elegido por el cliente (sin fijación de sesión) y se rota al
//!   activar la cuenta y al reforzar (step-up).
//! - Web (mismo origen): cookie __Host-sosp_sesion HttpOnly; Secure;
//!   SameSite=Strict; Path=/. Toda petición que cambia algo lleva además
//!   X-SOSP-CSRF (HMAC del token con una subclave) y, si el navegador manda
//!   Origin, debe ser el de la instancia.
//! - APK (otro origen): el token viaja en X-SOSP-Sesion, nunca en la URL ni en
//!   Authorization (que sigue siendo del dispositivo anónimo). Un token emitido
//!   para un canal no sirve en el otro.
//! - Plazos (NIST SP 800-63B-4): 1 h sin uso y 24 h en total; con un rol de la
//!   instancia, 15 min y 12 h. Step-up: haber verificado un factor en los
//!   últimos 5 minutos (con passkey, para lo administrativo).

use super::config::config;
use super::roles::{self, Alcance, Permiso};
use super::{Falla, Res, bloq};
use crate::estado::{Estado, ahora};
use axum::Json;
use axum::extract::connect_info::ConnectInfo;
use axum::extract::{FromRequestParts, OptionalFromRequestParts};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::marker::PhantomData;
use std::net::{IpAddr, SocketAddr};

pub const COOKIE: &str = "__Host-sosp_sesion";
pub const CABECERA: &str = "x-sosp-sesion";
pub const CABECERA_CSRF: &str = "x-sosp-csrf";
pub const CABECERA_CLIENTE: &str = "x-sosp-cliente";
pub const REFUERZO: i64 = 300;
pub const MAX_SESIONES: i64 = 10;

#[derive(Clone, Copy, Debug)]
pub struct Plazos {
    pub inactividad: i64,
    pub absoluta: i64,
}
pub const NORMAL: Plazos = Plazos { inactividad: 3600, absoluta: 86_400 };
pub const ADMIN: Plazos = Plazos { inactividad: 900, absoluta: 43_200 };
pub const REGISTRO: Plazos = Plazos { inactividad: 1800, absoluta: 1800 };

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Canal {
    Web,
    App,
}

impl Canal {
    pub fn clave(self) -> &'static str {
        match self {
            Canal::Web => "web",
            Canal::App => "app",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tipo {
    Registro,
    Completa,
}

/// Sesión de cuenta válida (tipo completo: la cuenta ya pasó MFA).
#[derive(Clone, Debug)]
pub struct Sesion {
    pub id: i64,
    pub cuenta: i64,
    pub tipo: Tipo,
    pub canal: Canal,
    pub metodo: String,
    pub resistente: bool,
    pub reforzada: i64,
    pub reforzada_passkey: i64,
    pub creada: i64,
    pub vence: i64,
    pub dispositivo: Option<i64>,
    pub hash: [u8; 32],
    pub admin: bool,
}

impl Sesion {
    /// Lo que va al registro de auditoría: prefijo del hash, nunca el token.
    pub fn huella(&self) -> String {
        hex::encode(&self.hash[..4])
    }
    pub fn plazos(&self) -> Plazos {
        match (self.tipo, self.admin) {
            (Tipo::Registro, _) => REGISTRO,
            (_, true) => ADMIN,
            _ => NORMAL,
        }
    }
    pub fn exigir_refuerzo(&self, t: i64) -> Res<()> {
        if self.reforzada >= t - REFUERZO {
            Ok(())
        } else {
            Err(Falla::new(StatusCode::FORBIDDEN, "reforzar", "Por seguridad, confirma que eres tú con tu passkey o un código de tu app."))
        }
    }
    pub fn exigir_refuerzo_fuerte(&self, t: i64) -> Res<()> {
        if self.reforzada_passkey >= t - REFUERZO {
            Ok(())
        } else {
            Err(Falla::new(StatusCode::FORBIDDEN, "reforzar_passkey", "Para tareas de administración, confirma que eres tú con tu passkey."))
        }
    }
    /// Permiso con alcance (por ejemplo, una comuna). Lo de la instancia exige
    /// una sesión con passkey (resistente a phishing).
    pub async fn exigir(&self, estado: &Estado, permiso: Permiso, alcance: Alcance) -> Res<()> {
        if self.tipo != Tipo::Completa {
            return Err(Falla::sin_sesion());
        }
        if permiso.de_instancia() && !self.resistente {
            return Err(Falla::new(StatusCode::FORBIDDEN, "reforzar_passkey", "Las tareas de administración piden entrar o confirmar con passkey."));
        }
        let (db, cuenta) = (estado.db.clone(), self.cuenta);
        if bloq(move || db.con(|c| roles::tiene(c, cuenta, permiso, &alcance, ahora()))).await?? {
            Ok(())
        } else {
            Err(Falla::prohibido("Tu cuenta no tiene permiso para esto."))
        }
    }
}

// ---------- contexto de la petición ----------

/// Prefijo de IP (/24 o /48), resumen del navegador, canal y dispositivo anónimo.
#[derive(Clone, Debug)]
pub struct Contexto {
    pub origen: String,
    pub agente: String,
    pub canal: Canal,
    pub dispositivo: Option<i64>,
    pub origin_ok: bool,
}

pub fn prefijo_ip(ip: IpAddr) -> String {
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(IpAddr::V6(v6)),
        v4 => v4,
    };
    match ip {
        IpAddr::V4(a) => {
            let o = a.octets();
            format!("{}.{}.{}.x", o[0], o[1], o[2])
        }
        IpAddr::V6(a) => {
            let s = a.segments();
            format!("{:x}:{:x}:{:x}::/48", s[0], s[1], s[2])
        }
    }
}

/// IP de quien llama. Solo se cree en una cabecera si el servidor dice estar
/// detrás de un proxy propio; de X-Forwarded-For vale el último salto.
fn ip_de(parts: &Parts) -> Option<IpAddr> {
    let cfg = config();
    let directa = parts.extensions.get::<ConnectInfo<SocketAddr>>().map(|c| c.0.ip());
    if cfg.proxy_confiable { ip_cabecera(&parts.headers, &cfg.proxy_cabecera).or(directa) } else { directa }
}

fn ip_cabecera(h: &HeaderMap, nombre: &str) -> Option<IpAddr> {
    // Puede venir repetida: la última línea es la que agregó nuestro proxy.
    h.get_all(nombre).iter().next_back()?.to_str().ok()?.rsplit(',').next()?.trim().parse().ok()
}

/// La misma IP para limitar abusos: IPv6 por bloque /64, que es lo que recibe
/// una sola casa (si no, bastaría con cambiar de dirección). Nunca se guarda.
pub struct IpLimite(pub Option<IpAddr>);

pub fn ip_limite(parts: &Parts) -> Option<IpAddr> {
    ip_de(parts).map(bloque)
}

fn bloque(ip: IpAddr) -> IpAddr {
    match ip.to_canonical() {
        IpAddr::V6(a) => IpAddr::from((u128::from(a) >> 64 << 64).to_be_bytes()),
        v4 => v4,
    }
}

impl<E: Send + Sync> FromRequestParts<E> for IpLimite {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &E) -> Result<Self, Self::Rejection> {
        Ok(IpLimite(ip_limite(parts)))
    }
}

pub fn agente_corto(h: &HeaderMap, canal: Canal) -> String {
    let ua = h.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("");
    let so = [("Android", "Android"), ("iPhone", "iPhone"), ("iPad", "iPad"), ("Windows", "Windows"), ("Mac OS", "Mac"), ("CrOS", "ChromeOS"), ("Linux", "Linux")]
        .iter()
        .find(|(k, _)| ua.contains(k))
        .map(|x| x.1)
        .unwrap_or("Otro sistema");
    let nav = if canal == Canal::App {
        "app SOSpechoso"
    } else {
        [("Edg/", "Edge"), ("Firefox/", "Firefox"), ("Chrome/", "Chrome"), ("CriOS", "Chrome"), ("Safari/", "Safari"), ("curl/", "curl")]
            .iter()
            .find(|(k, _)| ua.contains(k))
            .map(|x| x.1)
            .unwrap_or("navegador")
    };
    format!("{so} · {nav}")
}

fn origin_calza(h: &HeaderMap) -> Option<bool> {
    h.get(header::ORIGIN).map(|o| o.to_str().is_ok_and(|o| o.trim_end_matches('/') == config().origen))
}

fn sitio_ajeno(h: &HeaderMap) -> bool {
    h.get("sec-fetch-site").and_then(|v| v.to_str().ok()).is_some_and(|v| v == "cross-site" || v == "same-site")
}

fn bearer_dispositivo(h: &HeaderMap) -> Option<String> {
    h.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()).and_then(|v| v.strip_prefix("Bearer ")).map(|t| t.trim().to_string())
}

impl FromRequestParts<Estado> for Contexto {
    type Rejection = Falla;

    async fn from_request_parts(parts: &mut Parts, estado: &Estado) -> Result<Self, Self::Rejection> {
        let canal = if parts.headers.get(CABECERA_CLIENTE).and_then(|v| v.to_str().ok()) == Some("app") { Canal::App } else { Canal::Web };
        let dispositivo = match bearer_dispositivo(&parts.headers) {
            Some(t) => {
                let db = estado.db.clone();
                bloq(move || db.dispositivo(&t)).await?.ok().flatten()
            }
            None => None,
        };
        Ok(Contexto {
            origen: ip_de(parts).map(prefijo_ip).unwrap_or_else(|| "sin ip".into()),
            agente: agente_corto(&parts.headers, canal),
            canal,
            dispositivo,
            // Web: el navegador siempre manda Origin en un POST; tiene que ser el nuestro.
            origin_ok: canal == Canal::App || (origin_calza(&parts.headers) == Some(true) && !sitio_ajeno(&parts.headers)),
        })
    }
}

impl Contexto {
    pub fn exigir_origen(&self) -> Res<()> {
        if self.origin_ok {
            Ok(())
        } else {
            Err(Falla::prohibido("Esta petición no viene de la app de este servidor."))
        }
    }
}

// ---------- tokens ----------

fn token_valido(t: &str) -> bool {
    t.len() == 64 && t.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn hash_token(t: &str) -> [u8; 32] {
    super::sha256(t.as_bytes())
}

pub fn csrf_de(token: &str) -> String {
    match &config().llaves {
        Some(l) => hex::encode(super::hmac256(&l.derivar_activa("csrf")[..], &[token.as_bytes()])),
        None => String::new(),
    }
}

fn token_de(parts: &Parts) -> Option<(String, Canal)> {
    if let Some(t) = parts.headers.get(CABECERA).and_then(|v| v.to_str().ok()) {
        return Some((t.trim().to_string(), Canal::App));
    }
    for v in parts.headers.get_all(header::COOKIE) {
        for par in v.to_str().unwrap_or("").split(';') {
            if let Some((k, val)) = par.trim().split_once('=')
                && k == COOKIE
            {
                return Some((val.trim().to_string(), Canal::Web));
            }
        }
    }
    None
}

fn seguro(m: &Method) -> bool {
    matches!(*m, Method::GET | Method::HEAD | Method::OPTIONS)
}

/// Busca y valida la sesión de la petición. Ok(None): no venía ninguna.
pub async fn cargar(parts: &Parts, estado: &Estado) -> Res<Option<Sesion>> {
    let Some((token, canal)) = token_de(parts) else { return Ok(None) };
    if !token_valido(&token) || config().llaves.is_none() {
        return Err(Falla::sin_sesion());
    }
    if canal == Canal::Web && !seguro(&parts.method) {
        let dado = parts.headers.get(CABECERA_CSRF).and_then(|v| v.to_str().ok()).unwrap_or("");
        if !super::iguales(dado.as_bytes(), csrf_de(&token).as_bytes()) || origin_calza(&parts.headers) == Some(false) || sitio_ajeno(&parts.headers) {
            return Err(Falla::new(StatusCode::FORBIDDEN, "csrf", "Esta petición no viene de la app. Recarga la página y vuelve a intentar."));
        }
    }
    let db = estado.db.clone();
    let hash = hash_token(&token);
    let s = bloq(move || db.con(|c| leer(c, &hash, canal, ahora()))).await??;
    s.map(Some).ok_or_else(Falla::sin_sesion)
}

pub fn leer(c: &Connection, hash: &[u8; 32], canal: Canal, t: i64) -> rusqlite::Result<Option<Sesion>> {
    let fila = c
        .query_row(
            "SELECT s.id, s.cuenta_id, s.tipo, s.canal, s.metodo, s.resistente, s.reforzada, s.reforzada_passkey, s.creada, s.vence,
                    s.dispositivo_id, s.ultimo_uso, k.estado
               FROM sesiones s JOIN cuentas k ON k.id = s.cuenta_id WHERE s.token_hash = ?1",
            [&hash[..]],
            |r| {
                Ok((
                    r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?,
                    r.get::<_, bool>(5)?, r.get::<_, i64>(6)?, r.get::<_, i64>(7)?, r.get::<_, i64>(8)?, r.get::<_, i64>(9)?,
                    r.get::<_, Option<i64>>(10)?, r.get::<_, i64>(11)?, r.get::<_, String>(12)?,
                ))
            },
        )
        .optional()?;
    let Some((id, cuenta, tipo, canal_g, metodo, resistente, reforzada, reforzada_passkey, creada, vence, dispositivo, ultimo, estado_c)) = fila else {
        return Ok(None);
    };
    let tipo = if tipo == "completa" { Tipo::Completa } else { Tipo::Registro };
    if canal_g != canal.clave() || estado_c == "suspendida" || (tipo == Tipo::Completa && estado_c != "activa") {
        return Ok(None);
    }
    let admin = !roles::roles_de(c, cuenta, t)?.is_empty();
    let s = Sesion { id, cuenta, tipo, canal, metodo, resistente, reforzada, reforzada_passkey, creada, vence, dispositivo, hash: *hash, admin };
    let p = s.plazos();
    if t >= vence || t >= creada + p.absoluta || t >= ultimo + p.inactividad {
        c.execute("DELETE FROM sesiones WHERE id = ?1", [id])?;
        return Ok(None);
    }
    if t - ultimo >= 30 {
        c.execute("UPDATE sesiones SET ultimo_uso = ?2 WHERE id = ?1", params![id, t])?;
    }
    Ok(Some(s))
}

pub struct Nueva {
    pub id: i64,
    pub token: String,
}

#[allow(clippy::too_many_arguments)]
pub fn emitir(c: &Connection, cuenta: i64, tipo: Tipo, metodo: &str, resistente: bool, ctx: &Contexto, t: i64) -> rusqlite::Result<Nueva> {
    let token = hex::encode(super::aleatorio::<32>());
    let (tipo_s, plazo, reforzada) = match tipo {
        Tipo::Registro => ("registro", REGISTRO.absoluta, 0),
        Tipo::Completa => ("completa", NORMAL.absoluta, t),
    };
    c.execute(
        "INSERT INTO sesiones(cuenta_id, token_hash, tipo, canal, metodo, resistente, creada, ultimo_uso, vence, reforzada, reforzada_passkey, dispositivo_id, agente, origen)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![
            cuenta, &hash_token(&token)[..], tipo_s, ctx.canal.clave(), metodo, resistente, t, t + plazo, reforzada,
            if resistente { reforzada } else { 0 }, ctx.dispositivo, ctx.agente, ctx.origen
        ],
    )?;
    let id = c.last_insert_rowid();
    if tipo == Tipo::Completa {
        // Volver a entrar deja sin efecto un borrado pedido.
        c.execute("UPDATE cuentas SET borrar_en = NULL WHERE id = ?1 AND borrar_en IS NOT NULL", [cuenta])?;
    }
    c.execute(
        "DELETE FROM sesiones WHERE cuenta_id = ?1 AND id NOT IN (SELECT id FROM sesiones WHERE cuenta_id = ?1 ORDER BY ultimo_uso DESC, id DESC LIMIT ?2)",
        params![cuenta, MAX_SESIONES],
    )?;
    Ok(Nueva { id, token })
}

/// Token nuevo para la misma sesión (el anterior deja de servir).
pub fn rotar(c: &Connection, sesion: i64) -> rusqlite::Result<String> {
    let token = hex::encode(super::aleatorio::<32>());
    c.execute("UPDATE sesiones SET token_hash = ?2 WHERE id = ?1", params![sesion, &hash_token(&token)[..]])?;
    Ok(token)
}

pub fn cerrar_otras(c: &Connection, cuenta: i64, excepto: Option<i64>) -> rusqlite::Result<usize> {
    c.execute("DELETE FROM sesiones WHERE cuenta_id = ?1 AND id != ?2", params![cuenta, excepto.unwrap_or(-1)])
}

pub fn anotar_acceso(c: &Connection, cuenta: i64, resultado: &str, metodo: &str, ctx: &Contexto, t: i64) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO cuenta_accesos(cuenta_id, creado, resultado, metodo, agente, origen) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![cuenta, t, resultado, metodo, ctx.agente, ctx.origen],
    )?;
    Ok(())
}

pub fn cookie(token: &str) -> HeaderValue {
    HeaderValue::from_str(&format!("{COOKIE}={token}; Path=/; Max-Age={}; HttpOnly; Secure; SameSite=Strict", NORMAL.absoluta))
        .expect("token hex")
}

pub fn cookie_vacia() -> HeaderValue {
    HeaderValue::from_str(&format!("{COOKIE}=; Path=/; Max-Age=0; HttpOnly; Secure; SameSite=Strict")).expect("ascii")
}

/// Respuesta que entrega una sesión: cookie en la web, token en el cuerpo en la APK.
pub fn entregar(token: &str, canal: Canal, estado: StatusCode, mut cuerpo: Value) -> Response {
    if let Some(o) = cuerpo.as_object_mut() {
        o.insert("csrf".into(), if canal == Canal::Web { Value::from(csrf_de(token)) } else { Value::Null });
        if canal == Canal::App {
            o.insert("token".into(), Value::from(token));
        }
    }
    let mut r = (estado, Json(cuerpo)).into_response();
    r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if canal == Canal::Web {
        r.headers_mut().insert(header::SET_COOKIE, cookie(token));
    }
    r
}

// ---------- extractores ----------

/// Sesión de cualquier tipo (también la de registro, que solo sirve para enrolar factores).
pub struct SesionAlguna(pub Sesion);

impl FromRequestParts<Estado> for SesionAlguna {
    type Rejection = Falla;
    async fn from_request_parts(parts: &mut Parts, estado: &Estado) -> Result<Self, Self::Rejection> {
        cargar(parts, estado).await?.map(SesionAlguna).ok_or_else(Falla::sin_sesion)
    }
}

impl FromRequestParts<Estado> for Sesion {
    type Rejection = Falla;
    async fn from_request_parts(parts: &mut Parts, estado: &Estado) -> Result<Self, Self::Rejection> {
        match cargar(parts, estado).await? {
            Some(s) if s.tipo == Tipo::Completa => Ok(s),
            Some(_) => Err(Falla::new(StatusCode::FORBIDDEN, "falta_factor", "Termina de activar tu cuenta: falta tu passkey o tu app de códigos.")),
            None => Err(Falla::sin_sesion()),
        }
    }
}

impl OptionalFromRequestParts<Estado> for Sesion {
    type Rejection = Falla;
    async fn from_request_parts(parts: &mut Parts, estado: &Estado) -> Result<Option<Self>, Self::Rejection> {
        Ok(<Sesion as FromRequestParts<Estado>>::from_request_parts(parts, estado).await.ok())
    }
}

/// Sesión con un factor verificado en los últimos 5 minutos.
pub struct StepUp(pub Sesion);

impl FromRequestParts<Estado> for StepUp {
    type Rejection = Falla;
    async fn from_request_parts(parts: &mut Parts, estado: &Estado) -> Result<Self, Self::Rejection> {
        let s = <Sesion as FromRequestParts<Estado>>::from_request_parts(parts, estado).await?;
        s.exigir_refuerzo(ahora())?;
        Ok(StepUp(s))
    }
}

impl OptionalFromRequestParts<Estado> for StepUp {
    type Rejection = Falla;
    async fn from_request_parts(parts: &mut Parts, estado: &Estado) -> Result<Option<Self>, Self::Rejection> {
        Ok(<StepUp as FromRequestParts<Estado>>::from_request_parts(parts, estado).await.ok())
    }
}

/// Sesión con passkey verificada en los últimos 5 minutos (tareas administrativas).
pub struct StepUpFuerte(pub Sesion);

impl FromRequestParts<Estado> for StepUpFuerte {
    type Rejection = Falla;
    async fn from_request_parts(parts: &mut Parts, estado: &Estado) -> Result<Self, Self::Rejection> {
        let s = <Sesion as FromRequestParts<Estado>>::from_request_parts(parts, estado).await?;
        s.exigir_refuerzo_fuerte(ahora())?;
        Ok(StepUpFuerte(s))
    }
}

/// Un permiso fijo de la instancia, como tipo: RequierePermiso<p::VerAuditoria>.
pub trait PermisoFijo {
    const P: Permiso;
}

macro_rules! permisos_fijos {
    ($($n:ident),* $(,)?) => {
        /// Marcadores para [RequierePermiso].
        pub mod p {
            $(pub struct $n; impl super::PermisoFijo for $n { const P: super::Permiso = super::Permiso::$n; })*
        }
    };
}
permisos_fijos!(
    VerPersonas, AsignarRoles, AprobarRoles, RevocarRoles, ConfigurarInstancia, ModerarDenuncias, ResolverApelaciones,
    GestionarZona, VerDatosZona, PublicarOficial, VerAuditoria, VerificarAuditoria, VerTransparencia,
);

/// Sesión con el permiso P en toda la instancia (y passkey, por ser administrativo).
pub struct RequierePermiso<P: PermisoFijo>(pub Sesion, PhantomData<P>);

impl<P: PermisoFijo> RequierePermiso<P> {
    pub fn sesion(&self) -> &Sesion {
        &self.0
    }
}

impl<P: PermisoFijo + Send + Sync> FromRequestParts<Estado> for RequierePermiso<P> {
    type Rejection = Falla;
    async fn from_request_parts(parts: &mut Parts, estado: &Estado) -> Result<Self, Self::Rejection> {
        let s = <Sesion as FromRequestParts<Estado>>::from_request_parts(parts, estado).await?;
        s.exigir(estado, P::P, Alcance::Instancia).await?;
        Ok(RequierePermiso(s, PhantomData))
    }
}

/// Para quien tiene Parts a mano (operador.rs): ¿esta petición trae una sesión con el permiso?
pub async fn permiso_en(parts: &Parts, estado: &Estado, permiso: Permiso, alcance: Alcance) -> Res<Sesion> {
    let s = match cargar(parts, estado).await? {
        Some(s) if s.tipo == Tipo::Completa => s,
        _ => return Err(Falla::sin_sesion()),
    };
    s.exigir(estado, permiso, alcance).await?;
    Ok(s)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn ip_del_proxy_y_bloque() {
        let mut h = HeaderMap::new();
        assert_eq!(ip_cabecera(&h, "x-forwarded-for"), None);
        h.append("x-forwarded-for", HeaderValue::from_static("1.1.1.1, 200.1.2.3"));
        assert_eq!(ip_cabecera(&h, "x-forwarded-for"), Some(IpAddr::from([200, 1, 2, 3])));
        h.append("x-forwarded-for", HeaderValue::from_static("200.9.9.9"));
        assert_eq!(ip_cabecera(&h, "x-forwarded-for"), Some(IpAddr::from([200, 9, 9, 9])), "vale lo que agregó el último salto");
        let a: IpAddr = "2800:300:1:2:aaaa::1".parse().unwrap();
        let b: IpAddr = "2800:300:1:2:bbbb::9".parse().unwrap();
        assert_eq!(bloque(a), bloque(b));
        assert_eq!(bloque("::ffff:200.1.2.3".parse().unwrap()), IpAddr::from([200, 1, 2, 3]));
    }

    #[test]
    fn ip_truncada() {
        assert_eq!(prefijo_ip("190.22.14.77".parse().unwrap()), "190.22.14.x");
        assert_eq!(prefijo_ip("2800:150:1:2::9".parse().unwrap()), "2800:150:1::/48");
        assert_eq!(prefijo_ip("::ffff:10.1.2.3".parse().unwrap()), "10.1.2.x");
    }

    #[test]
    fn formato_de_token() {
        assert!(token_valido(&"a".repeat(64)));
        assert!(!token_valido(&"a".repeat(63)));
        assert!(!token_valido(&"g".repeat(64)));
    }
}
