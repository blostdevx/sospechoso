//! Rutas de cuenta y de sesión (bajo /api/v1).
//!
//! Crear cuenta: POST /cuenta deja la cuenta «pendiente» con una sesión de
//! registro que solo sirve para enrolar un factor. Con la primera passkey (o
//! contraseña + app de códigos) la cuenta se activa, se entregan los 10 códigos
//! de recuperación y la sesión se rota a una completa. Sin factor, la cuenta
//! se borra sola a los 30 minutos. Esa vía solo se abre con
//! SOSPECHOSO_REGISTRO_CLAVE=1: lo normal es Google o correo (externa.rs).

use super::auditoria::{self, Entrada};
use super::config::config;
use super::contrasena::{self, Hash};
use super::limites::{self, PorOrigen};
use super::passkeys::{self, Ceremonia, Paso};
use super::recuperacion;
use super::roles;
use super::sesion::{self, Canal, Contexto, Sesion, SesionAlguna, StepUp, Tipo};
use super::totp;
use super::{Falla, Res, bloq, cuenta_de_dispositivo};
use crate::db::transaccion;
use crate::estado::{Estado, ahora};
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Extension, Json, Router};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use webauthn_rs::prelude::{CredentialID, PublicKeyCredential, RegisterPublicKeyCredential, Uuid};

#[path = "externa.rs"]
mod externa;

pub const PENDIENTE_SEG: i64 = 1800;
pub const DESAFIO_SEG: i64 = 300;
pub const DESAFIO_INTENTOS: u32 = 5;
const MAX_DESAFIOS: usize = 20_000;
/// Tiempo mínimo de las respuestas de entrada: parejo exista o no la cuenta.
const PAREJO: Duration = Duration::from_millis(600);

pub fn rutas() -> Router<Estado> {
    Router::new()
        .route("/cuenta/estado", get(estado_servicio))
        .route("/cuenta", post(registro).get(yo))
        .route("/cuenta/borrar", post(borrar_cuenta))
        .route("/cuenta/passkeys/inicio", post(passkey_registro_inicio))
        .route("/cuenta/passkeys/fin", post(passkey_registro_fin))
        .route("/cuenta/passkeys/{id}", delete(borrar_passkey))
        .route("/cuenta/totp/inicio", post(totp_inicio))
        .route("/cuenta/totp/fin", post(totp_fin))
        .route("/cuenta/totp", delete(borrar_totp))
        .route("/cuenta/recuperacion", post(nuevos_codigos))
        .route("/cuenta/contrasena", put(cambiar_contrasena))
        .route("/cuenta/sesiones", get(sesiones).delete(cerrar_sesiones))
        .route("/cuenta/sesiones/{id}", delete(cerrar_sesion))
        .route("/cuenta/accesos", get(accesos))
        .route("/cuenta/dispositivos/{id}", delete(desligar))
        .route("/cuenta/reforzar/inicio", post(reforzar_inicio))
        .route("/cuenta/reforzar", post(reforzar))
        .route("/sesion", delete(salir))
        .route("/sesion/contrasena", post(entrar_contrasena))
        .route("/sesion/segundo-factor", post(segundo_factor))
        .route("/sesion/recuperacion", post(recuperar))
        .route("/sesion/passkey/inicio", post(entrar_passkey_inicio))
        .route("/sesion/passkey/fin", post(entrar_passkey_fin))
        .merge(externa::rutas())
        .layer(Extension(Arc::new(Modulo::nuevo())))
}

#[derive(Clone)]
struct Desafio {
    cuenta: i64,
    vence: i64,
    intentos: u32,
    dispositivo: Option<i64>,
    conocido: bool,
}

pub struct Modulo {
    limites: PorOrigen,
    desafios: Mutex<HashMap<String, Desafio>>,
    externas: externa::Externas,
}

impl Modulo {
    fn nuevo() -> Modulo {
        Modulo { limites: PorOrigen::nuevo(), desafios: Mutex::new(HashMap::new()), externas: externa::Externas::default() }
    }
    fn desafios(&self) -> std::sync::MutexGuard<'_, HashMap<String, Desafio>> {
        self.desafios.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn nuevo_desafio(&self, d: Desafio, t: i64) -> String {
        let id = hex::encode(super::aleatorio::<32>());
        let mut m = self.desafios();
        m.retain(|_, x| x.vence > t);
        // Solo llega aquí quien acertó la clave, pero igual hay un tope de memoria.
        if m.len() >= MAX_DESAFIOS
            && let Some(viejo) = m.iter().min_by_key(|(_, x)| x.vence).map(|(k, _)| k.clone())
        {
            m.remove(&viejo);
        }
        m.insert(id.clone(), d);
        id
    }
    fn ver(&self, id: &str, t: i64) -> Option<Desafio> {
        self.desafios().get(id).filter(|d| d.vence > t).cloned()
    }
    fn fallo(&self, id: &str) {
        let mut m = self.desafios();
        if let Some(d) = m.get_mut(id) {
            d.intentos += 1;
            if d.intentos >= DESAFIO_INTENTOS {
                m.remove(id);
            }
        }
    }
    fn quitar(&self, id: &str) {
        self.desafios().remove(id);
    }
}

async fn parejo(inicio: Instant) {
    if let Some(falta) = PAREJO.checked_sub(inicio.elapsed()) {
        tokio::time::sleep(falta).await;
    }
}

/// Argon2id con turno (como mucho dos a la vez).
pub(super) async fn con_turno<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Res<T> {
    let _turno = contrasena::turno().acquire().await.map_err(|_| Falla::interna())?;
    bloq(f).await
}

fn llaves() -> Res<&'static super::config::Llaves> {
    config().llaves.as_ref().ok_or_else(Falla::sin_llaves)
}

fn huella_token(token: &str) -> String {
    hex::encode(&sesion::hash_token(token)[..4])
}

#[allow(clippy::too_many_arguments)]
pub(super) fn anotar(c: &Connection, actor: Option<i64>, sesion: &str, accion: &str, objetivo: Option<i64>, detalle: Value, ctx: &Contexto, t: i64) -> rusqlite::Result<()> {
    let origen = auditoria::origen_anonimo(&ctx.origen, t);
    auditoria::registrar(c, Entrada { actor, sesion, accion, objetivo, detalle, origen: &origen }, t)
}

const RESERVADOS: &[&str] = &[
    "admin", "administrador", "administracion", "root", "soporte", "ayuda", "sospechoso", "oficial", "municipalidad", "municipio",
    "carabineros", "pdi", "bomberos", "samu", "moderador", "moderacion", "auditor", "auditoria", "sistema", "consola", "seguridad", "gobierno",
];

/// (como se muestra, clave única). Sin correo ni teléfono, por privacidad.
pub fn validar_usuario(s: &str) -> Result<(String, String), &'static str> {
    let u = contrasena::normalizar(s.trim());
    let n = u.chars().count();
    if !(3..=32).contains(&n) {
        return Err("El apodo debe tener entre 3 y 32 caracteres.");
    }
    if !u.chars().all(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-')) {
        return Err("Usa letras, números, punto, guion o guion bajo. Sin espacios ni @.");
    }
    if u.chars().filter(|c| c.is_ascii_digit()).count() > 6 {
        return Err("El apodo no puede parecer un teléfono ni un RUT: usa menos números.");
    }
    let clave = u.to_lowercase();
    let sin_signos: String = clave.chars().filter(|c| c.is_alphanumeric()).collect();
    if RESERVADOS.iter().any(|r| sin_signos == *r || sin_signos.starts_with(&format!("{r}de"))) {
        return Err("Ese nombre está reservado. Prueba con otro.");
    }
    Ok((u, clave))
}

fn ligar(c: &Connection, cuenta: i64, dispositivo: Option<i64>, t: i64) -> rusqlite::Result<()> {
    if let Some(d) = dispositivo {
        let antes: Option<i64> = c.query_row("SELECT cuenta_id FROM cuenta_dispositivos WHERE dispositivo_id = ?1", [d], |r| r.get(0)).optional()?;
        if let Some(antes) = antes.filter(|a| *a != cuenta) {
            crate::defensa::consolidar(c, antes, d)?;
        }
        c.execute(
            "INSERT INTO cuenta_dispositivos(dispositivo_id, cuenta_id, vinculado) VALUES (?1, ?2, ?3)
             ON CONFLICT(dispositivo_id) DO UPDATE SET cuenta_id = excluded.cuenta_id, vinculado = excluded.vinculado",
            params![d, cuenta, t],
        )?;
    }
    Ok(())
}

type Codigos = (Vec<String>, Vec<recuperacion::Guardado>);

fn codigos_nuevos(l: &super::config::Llaves) -> Codigos {
    let codigos = recuperacion::generar();
    let guardados = codigos.iter().map(|c| recuperacion::guardar(l, c)).collect();
    (codigos.iter().map(|c| recuperacion::mostrar(c)).collect(), guardados)
}

fn guardar_codigos(c: &Connection, cuenta: i64, g: &[recuperacion::Guardado]) -> rusqlite::Result<()> {
    c.execute("DELETE FROM cuenta_recuperacion WHERE cuenta_id = ?1", [cuenta])?;
    for x in g {
        c.execute(
            "INSERT INTO cuenta_recuperacion(cuenta_id, pista, sal, hash, clave_id) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![cuenta, x.pista, x.sal, x.hash, x.clave_id],
        )?;
    }
    Ok(())
}

fn tiene_contrasena(c: &Connection, cuenta: i64) -> rusqlite::Result<bool> {
    c.query_row("SELECT clave_hash IS NOT NULL FROM cuentas WHERE id = ?1", [cuenta], |r| r.get(0))
}

/// Después de quitar algo, ¿queda MFA? (passkey, o contraseña + app de códigos)
fn mfa_si_quito(c: &Connection, cuenta: i64, passkey: Option<i64>, sin_totp: bool) -> Res<()> {
    let passkeys: i64 = c.query_row("SELECT COUNT(*) FROM cuenta_passkeys WHERE cuenta_id = ?1 AND id != ?2", params![cuenta, passkey.unwrap_or(-1)], |r| r.get(0))?;
    let totp: bool = !sin_totp && c.query_row("SELECT EXISTS(SELECT 1 FROM cuenta_totp WHERE cuenta_id = ?1 AND confirmado = 1)", [cuenta], |r| r.get(0))?;
    if !(passkeys > 0 || (tiene_contrasena(c, cuenta)? && totp) || externa::tiene_google(c, cuenta)? || externa::tiene_correo(c, cuenta)?) {
        return Err(Falla::new(StatusCode::CONFLICT, "ultimo_factor", "Es tu única forma de confirmar que eres tú. Agrega otra antes de quitar esta."));
    }
    if passkeys == 0 && !roles::roles_de(c, cuenta, ahora())?.is_empty() {
        return Err(Falla::new(StatusCode::CONFLICT, "admin_sin_passkey", "Con un cargo de administración necesitas al menos una passkey."));
    }
    Ok(())
}

/// Activa una cuenta pendiente: códigos de recuperación y sesión completa con token nuevo.
/// También cierra la recuperación de una cuenta que ya estaba activa (ver [recuperar]).
fn activar(c: &Connection, s: &Sesion, metodo: &str, resistente: bool, guardados: &[recuperacion::Guardado], ctx: &Contexto, t: i64) -> Res<String> {
    c.execute("UPDATE cuentas SET borrar_en = NULL WHERE id = ?1", [s.cuenta])?;
    let nueva = c.execute("UPDATE cuentas SET estado = 'activa', activada = ?2 WHERE id = ?1 AND estado = 'pendiente'", params![s.cuenta, t])? == 1;
    sesion::cerrar_otras(c, s.cuenta, Some(s.id))?;
    guardar_codigos(c, s.cuenta, guardados)?;
    c.execute(
        "UPDATE sesiones SET tipo = 'completa', metodo = ?2, resistente = ?3, reforzada = ?4, reforzada_passkey = ?5, vence = creada + ?6 WHERE id = ?1",
        params![s.id, metodo, resistente, t, if resistente { t } else { 0 }, sesion::NORMAL.absoluta],
    )?;
    let token = sesion::rotar(c, s.id)?;
    ligar(c, s.cuenta, ctx.dispositivo, t)?;
    sesion::anotar_acceso(c, s.cuenta, "ok", metodo, ctx, t)?;
    anotar(c, Some(s.cuenta), &huella_token(&token), if nueva { "cuenta.activada" } else { "cuenta.recuperada" }, Some(s.cuenta), json!({ "metodo": metodo }), ctx, t)?;
    Ok(token)
}

async fn estado_servicio() -> Json<Value> {
    let cfg = config();
    Json(json!({
        "disponible": cfg.llaves.is_some(),
        "motivo": if cfg.llaves.is_some() { Value::Null } else { Value::from("Falta configurar la clave maestra del servidor (SOSPECHOSO_CLAVE_MAESTRA).") },
        "passkeys": passkeys::webauthn().is_some(),
        "google": cfg.llaves.is_some() && cfg.google.is_some(),
        "correo": cfg.llaves.is_some() && cfg.correo.is_some(),
        "origen": cfg.origen,
    }))
}

#[derive(Deserialize)]
struct Registro {
    usuario: String,
    contrasena: Option<String>,
}

async fn registro(State(e): State<Estado>, Extension(m): Extension<Arc<Modulo>>, ctx: Contexto, Json(b): Json<Registro>) -> Res<Response> {
    let inicio = Instant::now();
    llaves()?;
    ctx.exigir_origen()?;
    if !config().registro_clave {
        return Err(Falla::new(StatusCode::FORBIDDEN, "registro_cerrado", "Las cuentas se crean con Google o con correo."));
    }
    PorOrigen::permitir(&m.limites.crear, &ctx.origen)?;
    let (usuario, clave_u) = validar_usuario(&b.usuario).map_err(|m| Falla::new(StatusCode::UNPROCESSABLE_ENTITY, "usuario", m))?;
    let clave = b.contrasena.filter(|x| !x.is_empty());
    if let Some(p) = &clave {
        contrasena::evaluar(p, &usuario).map_err(|r| Falla::new(StatusCode::UNPROCESSABLE_ENTITY, "contrasena", r.mensaje()))?;
    }
    let hash = match clave {
        Some(p) => Some(con_turno(move || contrasena::hashear(&p)).await?),
        None => None,
    };
    let t = ahora();
    let (db, ctx2, u2) = (e.db.clone(), ctx.clone(), usuario.clone());
    let r = bloq(move || {
        db.con(|c| {
            transaccion(c, |c| -> Res<sesion::Nueva> {
                c.execute("DELETE FROM cuentas WHERE estado = 'pendiente' AND creada < ?1", [t - PENDIENTE_SEG])?;
                let ocupado: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM cuentas WHERE usuario_clave = ?1)", [&clave_u], |r| r.get(0))?;
                if ocupado {
                    return Err(Falla::new(StatusCode::CONFLICT, "usuario_ocupado", "Ese nombre ya está en uso. Prueba con otro."));
                }
                let h = hash.as_ref();
                c.execute(
                    "INSERT INTO cuentas(usuario, usuario_clave, webauthn_id, clave_hash, clave_sal, clave_params, clave_pepper, creada)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![u2, clave_u, &super::aleatorio::<16>()[..], h.map(|h| &h.hash), h.map(|h| &h.sal), h.map(|h| &h.params), h.map(|h| &h.pepper), t],
                )?;
                let id = c.last_insert_rowid();
                let s = sesion::emitir(c, id, Tipo::Registro, "registro", false, &ctx2, t)?;
                anotar(c, Some(id), &huella_token(&s.token), "cuenta.creada", Some(id), json!({ "con_contrasena": h.is_some() }), &ctx2, t)?;
                Ok(s)
            })
        })
    })
    .await?;
    parejo(inicio).await;
    let s = r?;
    Ok(sesion::entregar(&s.token, ctx.canal, StatusCode::CREATED, json!({ "cuenta": { "usuario": usuario, "estado": "pendiente" }, "siguiente": "factor" })))
}

fn csrf_actual(h: &HeaderMap) -> Option<String> {
    h.get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|p| p.trim().split_once('='))
        .find(|(k, _)| *k == sesion::COOKIE)
        .map(|(_, v)| sesion::csrf_de(v.trim()))
}

pub fn resumen(c: &Connection, s: &Sesion, t: i64) -> rusqlite::Result<Value> {
    let (usuario, estado, creada, con_clave): (String, String, i64, bool) =
        c.query_row("SELECT usuario, estado, creada, clave_hash IS NOT NULL FROM cuentas WHERE id = ?1", [s.cuenta], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?;
    let passkeys: Vec<Value> = c
        .prepare_cached("SELECT id, nombre, creada, ultimo_uso, sincronizada FROM cuenta_passkeys WHERE cuenta_id = ?1 ORDER BY id")?
        .query_map([s.cuenta], |r| {
            Ok(json!({ "id": r.get::<_, i64>(0)?, "nombre": r.get::<_, String>(1)?, "creada": r.get::<_, i64>(2)?, "ultimo_uso": r.get::<_, Option<i64>>(3)?, "sincronizada": r.get::<_, bool>(4)? }))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let totp: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM cuenta_totp WHERE cuenta_id = ?1 AND confirmado = 1)", [s.cuenta], |r| r.get(0))?;
    let codigos: i64 = c.query_row("SELECT COUNT(*) FROM cuenta_recuperacion WHERE cuenta_id = ?1 AND usado IS NULL", [s.cuenta], |r| r.get(0))?;
    let dispositivos: Vec<Value> = c
        .prepare_cached("SELECT dispositivo_id, vinculado FROM cuenta_dispositivos WHERE cuenta_id = ?1 ORDER BY vinculado")?
        .query_map([s.cuenta], |r| Ok(json!({ "id": r.get::<_, i64>(0)?, "vinculado": r.get::<_, i64>(1)? })))?
        .collect::<rusqlite::Result<_>>()?;
    let puntos: i64 = c.query_row(
        "SELECT (SELECT puntos FROM cuentas WHERE id = ?1) + COALESCE(SUM(d.puntos), 0) FROM dispositivos d JOIN cuenta_dispositivos x ON x.dispositivo_id = d.id WHERE x.cuenta_id = ?1",
        [s.cuenta],
        |r| r.get(0),
    )?;
    let roles = roles::roles_de(c, s.cuenta, t)?;
    let permisos = roles::permisos_de(c, s.cuenta, t)?;
    let p = s.plazos();
    Ok(json!({
        "usuario": usuario, "estado": estado, "creada": creada, "con_contrasena": con_clave,
        "google": externa::tiene_google(c, s.cuenta)?, "correo": externa::tiene_correo(c, s.cuenta)?,
        "passkeys": passkeys, "totp": totp, "codigos_restantes": codigos,
        "dispositivos": dispositivos, "este_dispositivo": s.dispositivo, "puntos": puntos,
        "roles": roles, "permisos": permisos,
        "sesion": {
            "id": s.id, "tipo": if s.tipo == Tipo::Completa { "completa" } else { "registro" }, "canal": s.canal.clave(),
            "metodo": s.metodo, "con_passkey": s.resistente,
            "reforzada_hasta": if s.reforzada > 0 { s.reforzada + sesion::REFUERZO } else { 0 },
            "reforzada_passkey_hasta": if s.reforzada_passkey > 0 { s.reforzada_passkey + sesion::REFUERZO } else { 0 },
            "inactividad": p.inactividad, "vence": s.vence.min(s.creada + p.absoluta),
        },
        "ahora": t,
    }))
}

async fn yo(State(e): State<Estado>, SesionAlguna(s): SesionAlguna, h: HeaderMap) -> Res<Response> {
    let db = e.db.clone();
    let mut v = bloq(move || db.con(|c| resumen(c, &s, ahora()))).await??;
    v["csrf"] = csrf_actual(&h).map(Value::from).unwrap_or(Value::Null);
    let mut r = Json(v).into_response();
    r.headers_mut().insert(header::CACHE_CONTROL, axum::http::HeaderValue::from_static("no-store"));
    Ok(r)
}

pub(super) fn otros_admins(c: &Connection, cuenta: i64, t: i64) -> rusqlite::Result<i64> {
    c.query_row(
        "SELECT COUNT(DISTINCT r.cuenta_id) FROM roles_asignados r JOIN cuentas k ON k.id = r.cuenta_id
          WHERE r.rol = 'administrador' AND r.cuenta_id != ?1 AND k.estado = 'activa' AND k.borrar_en IS NULL AND (r.vence IS NULL OR r.vence > ?2)",
        params![cuenta, t],
        |r| r.get(0),
    )
}

/// Días para arrepentirse: la cuenta deja de contar al tiro y se borra después.
pub const ESPERA_BORRADO_SEG: i64 = 7 * 86400;
/// Entre un pedido de borrado y el siguiente, para que no se use como martillo.
const ENTRE_BORRADOS_SEG: i64 = 86400;
/// Cuántas cuentas se borran por minuto, a lo más: una avalancha no tranca la base.
const BORRADOS_POR_PASADA: i64 = 50;

#[derive(Deserialize)]
struct Despedida {
    usuario: String,
}

/// Pide borrar la cuenta: hay que escribir el nombre de usuario. Quien tiene
/// passkey o app de códigos, además confirma con ella.
async fn borrar_cuenta(State(e): State<Estado>, ctx: Contexto, s: Sesion, Json(b): Json<Despedida>) -> Res<Response> {
    let db = e.db.clone();
    let canal = s.canal;
    bloq(move || {
        db.con(|c| {
            transaccion(c, |c| -> Res<()> {
                let t = ahora();
                let (clave, desde, con_factor): (String, Option<i64>, bool) = c.query_row(
                    "SELECT usuario_clave, borrar_desde, EXISTS(SELECT 1 FROM cuenta_totp WHERE cuenta_id = ?1 AND confirmado = 1)
                       OR EXISTS(SELECT 1 FROM cuenta_passkeys WHERE cuenta_id = ?1) FROM cuentas WHERE id = ?1",
                    [s.cuenta],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )?;
                if !validar_usuario(&b.usuario).is_ok_and(|(_, k)| k == clave) {
                    return Err(Falla::new(StatusCode::UNPROCESSABLE_ENTITY, "usuario", "Ese no es tu nombre de usuario. Escríbelo tal como aparece."));
                }
                if con_factor {
                    s.exigir_refuerzo(t)?;
                }
                let roles = roles::roles_de(c, s.cuenta, t)?;
                if roles.iter().any(|a| a.rol == roles::Rol::Administrador) && otros_admins(c, s.cuenta, t)? == 0 {
                    return Err(Falla::new(StatusCode::CONFLICT, "ultimo_admin", "Eres la única persona que administra esta instancia. Invita a otra antes de borrar tu cuenta."));
                }
                if let Some(falta) = desde.map(|d| d + ENTRE_BORRADOS_SEG - t).filter(|f| *f > 0) {
                    return Err(Falla::frenado(falta));
                }
                c.execute("UPDATE cuentas SET borrar_desde = ?2, borrar_en = ?3 WHERE id = ?1", params![s.cuenta, t, t + ESPERA_BORRADO_SEG])?;
                anotar(c, Some(s.cuenta), &s.huella(), "cuenta.borrado_pedido", Some(s.cuenta), json!({}), &ctx, t)?;
                sesion::cerrar_otras(c, s.cuenta, None)?;
                Ok(())
            })
        })
    })
    .await??;
    Ok(salida(canal))
}

/// Borra de verdad las cuentas a las que se les cumplió la espera.
pub(super) fn cumplir_borrados(c: &Connection, t: i64) -> rusqlite::Result<usize> {
    let ids: Vec<i64> = c
        .prepare_cached("SELECT id FROM cuentas WHERE borrar_en <= ?1 ORDER BY borrar_en LIMIT ?2")?
        .query_map(params![t, BORRADOS_POR_PASADA], |r| r.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    for id in &ids {
        transaccion(c, |c| -> rusqlite::Result<()> {
            externa::reposar(c, *id, t)?;
            c.execute("DELETE FROM cuentas WHERE id = ?1", [id]).map(|_| ())
        })?;
    }
    Ok(ids.len())
}

fn salida(canal: Canal) -> Response {
    let mut r = StatusCode::NO_CONTENT.into_response();
    if canal == Canal::Web {
        r.headers_mut().insert(header::SET_COOKIE, sesion::cookie_vacia());
    }
    r
}

async fn passkey_registro_inicio(State(e): State<Estado>, SesionAlguna(s): SesionAlguna) -> Res<Json<Value>> {
    llaves()?;
    let t = ahora();
    if s.tipo == Tipo::Completa {
        s.exigir_refuerzo(t)?;
    }
    let w = passkeys::webauthn().ok_or_else(|| Falla::new(StatusCode::SERVICE_UNAVAILABLE, "sin_passkeys", "Este servidor no tiene bien configurado su origen para passkeys."))?;
    let (db, cuenta) = (e.db.clone(), s.cuenta);
    let (usuario, wid, con_clave, existentes) = bloq(move || {
        db.con(|c| -> rusqlite::Result<_> {
            let (u, w, k): (String, Vec<u8>, bool) =
                c.query_row("SELECT usuario, webauthn_id, clave_hash IS NOT NULL FROM cuentas WHERE id = ?1", [cuenta], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            Ok((u, w, k, passkeys::de_cuenta(c, cuenta)?))
        })
    })
    .await??;
    let excluir: Vec<CredentialID> = existentes.iter().map(|g| g.clave.cred_id().clone()).collect();
    let uuid = Uuid::from_slice(&wid).map_err(|_| Falla::interna())?;
    let (ccr, st) = w.start_passkey_registration(uuid, &usuario, &usuario, Some(excluir)).map_err(|_| Falla::interna())?;
    let id = passkeys::guardar(Ceremonia { paso: Paso::Registro(st), cuenta: Some(s.cuenta), sesion: Some(s.id), desafio: None, vence: t + passkeys::VIGENCIA }, t);
    Ok(Json(json!({ "ceremonia": id, "opciones": passkeys::opciones_registro(&ccr, !con_clave) })))
}

#[derive(Deserialize)]
struct PasskeyNueva {
    ceremonia: String,
    nombre: Option<String>,
    credencial: RegisterPublicKeyCredential,
}

fn nombre_limpio(n: Option<&str>, otro: &str) -> String {
    let n: String = n.unwrap_or("").chars().filter(|c| !c.is_control()).take(40).collect::<String>().trim().to_string();
    if n.is_empty() { otro.to_string() } else { n }
}

fn codigos_vista(c: &Option<Codigos>) -> Value {
    c.as_ref().map(|(v, _)| json!(v)).unwrap_or(Value::Null)
}

async fn passkey_registro_fin(State(e): State<Estado>, ctx: Contexto, SesionAlguna(s): SesionAlguna, Json(b): Json<PasskeyNueva>) -> Res<Response> {
    let l = llaves()?;
    let t = ahora();
    let w = passkeys::webauthn().ok_or_else(Falla::interna)?;
    let mala = || Falla::new(StatusCode::BAD_REQUEST, "passkey", "No pudimos guardar tu passkey. Vuelve a intentarlo.");
    let cer = passkeys::tomar(&b.ceremonia, t).ok_or_else(mala)?;
    let Paso::Registro(st) = cer.paso else { return Err(mala()) };
    if cer.cuenta != Some(s.cuenta) || cer.sesion != Some(s.id) {
        return Err(mala());
    }
    let pk = w.finish_passkey_registration(&b.credencial, &st).map_err(|_| mala())?;
    let datos = serde_json::to_value(&pk).map_err(|_| Falla::interna())?;
    let sincronizada = datos.pointer("/cred/backup_eligible").and_then(Value::as_bool).unwrap_or(false);
    let cred_id = AsRef::<[u8]>::as_ref(pk.cred_id()).to_vec();
    let nombre = nombre_limpio(b.nombre.as_deref(), if sincronizada { "Passkey sincronizada" } else { "Llave de este aparato" });
    let codigos = if s.tipo == Tipo::Registro { Some(con_turno(move || codigos_nuevos(l)).await?) } else { None };
    let vista = codigos_vista(&codigos);
    let (db, canal) = (e.db.clone(), s.canal);
    let token = bloq(move || {
        db.con(|c| {
            transaccion(c, |c| -> Res<Option<String>> {
                let usada: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM cuenta_passkeys WHERE cred_id = ?1)", [&cred_id], |r| r.get(0))?;
                if usada {
                    return Err(Falla::new(StatusCode::CONFLICT, "passkey_repetida", "Esa passkey ya está registrada."));
                }
                c.execute(
                    "INSERT INTO cuenta_passkeys(cuenta_id, cred_id, nombre, datos, sincronizada, creada) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                    params![s.cuenta, cred_id, nombre, datos.to_string(), sincronizada, t],
                )?;
                let pid = c.last_insert_rowid();
                if let Some((_, g)) = &codigos {
                    return Ok(Some(activar(c, &s, "passkey", true, g, &ctx, t)?));
                }
                sesion::cerrar_otras(c, s.cuenta, Some(s.id))?;
                anotar(c, Some(s.cuenta), &s.huella(), "factor.passkey.agregada", Some(s.cuenta), json!({ "passkey": pid }), &ctx, t)?;
                Ok(None)
            })
        })
    })
    .await??;
    let cuerpo = json!({ "ok": true, "codigos": vista });
    Ok(match token {
        Some(tk) => sesion::entregar(&tk, canal, StatusCode::CREATED, cuerpo),
        None => (StatusCode::CREATED, Json(cuerpo)).into_response(),
    })
}

async fn borrar_passkey(State(e): State<Estado>, ctx: Contexto, StepUp(s): StepUp, Path(id): Path<i64>) -> Res<StatusCode> {
    let db = e.db.clone();
    bloq(move || {
        db.con(|c| {
            transaccion(c, |c| -> Res<()> {
                let mia: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM cuenta_passkeys WHERE id = ?1 AND cuenta_id = ?2)", params![id, s.cuenta], |r| r.get(0))?;
                if !mia {
                    return Err(Falla::new(StatusCode::NOT_FOUND, "no_existe", "Esa passkey no está en tu cuenta."));
                }
                mfa_si_quito(c, s.cuenta, Some(id), false)?;
                c.execute("DELETE FROM cuenta_passkeys WHERE id = ?1 AND cuenta_id = ?2", params![id, s.cuenta])?;
                sesion::cerrar_otras(c, s.cuenta, Some(s.id))?;
                anotar(c, Some(s.cuenta), &s.huella(), "factor.passkey.quitada", Some(s.cuenta), json!({ "passkey": id }), &ctx, ahora())?;
                Ok(())
            })
        })
    })
    .await??;
    Ok(StatusCode::NO_CONTENT)
}

fn aad_totp(cuenta: i64) -> Vec<u8> {
    format!("sospechoso/totp/{cuenta}").into_bytes()
}

async fn totp_inicio(State(e): State<Estado>, SesionAlguna(s): SesionAlguna) -> Res<Json<Value>> {
    let l = llaves()?;
    let t = ahora();
    if s.tipo == Tipo::Completa {
        s.exigir_refuerzo(t)?;
    }
    let secreto = zeroize::Zeroizing::new(super::aleatorio::<{ totp::LARGO_SECRETO }>());
    let (kid, blob) = l.cifrar("totp", &aad_totp(s.cuenta), &secreto[..]);
    let (db, cuenta) = (e.db.clone(), s.cuenta);
    let usuario = bloq(move || {
        db.con(|c| -> Res<String> {
            if !(tiene_contrasena(c, cuenta)? || externa::tiene_google(c, cuenta)? || externa::tiene_correo(c, cuenta)?) {
                return Err(Falla::new(StatusCode::CONFLICT, "sin_contrasena", "La app de códigos es un segundo paso y tu cuenta entra solo con passkey."));
            }
            c.execute("DELETE FROM cuenta_totp WHERE cuenta_id = ?1 AND confirmado = 0", [cuenta])?;
            c.execute("INSERT INTO cuenta_totp(cuenta_id, cifrado, clave_id, creado) VALUES (?1, ?2, ?3, ?4)", params![cuenta, blob, kid, t])?;
            Ok(c.query_row("SELECT usuario FROM cuentas WHERE id = ?1", [cuenta], |r| r.get(0))?)
        })
    })
    .await??;
    let b32 = totp::base32(&secreto[..]);
    let grupos: Vec<String> = b32.as_bytes().chunks(4).map(|x| String::from_utf8_lossy(x).into_owned()).collect();
    Ok(Json(json!({ "secreto": grupos.join(" "), "uri": totp::uri(&secreto[..], &usuario), "usuario": usuario })))
}

type Secreto = (i64, zeroize::Zeroizing<Vec<u8>>, i64);

/// Lee y descifra el secreto TOTP (pendiente o confirmado).
fn secreto_totp(c: &Connection, cuenta: i64, confirmado: bool) -> Res<Option<Secreto>> {
    let fila: Option<(i64, Vec<u8>, String, i64)> = c
        .query_row(
            "SELECT id, cifrado, clave_id, ultimo_paso FROM cuenta_totp WHERE cuenta_id = ?1 AND confirmado = ?2",
            params![cuenta, confirmado],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?;
    let Some((id, blob, kid, ultimo)) = fila else { return Ok(None) };
    let s = llaves()?.descifrar(&kid, "totp", &aad_totp(cuenta), &blob).ok_or_else(|| {
        tracing::error!("no se pudo descifrar el TOTP de la cuenta {cuenta} (clave {kid})");
        Falla::interna()
    })?;
    Ok(Some((id, s, ultimo)))
}

/// Verifica y consume un código TOTP confirmado (sin reuso, incluso en carrera).
fn usar_totp(c: &Connection, cuenta: i64, codigo: &str, t: i64) -> Res<bool> {
    let Some((id, secreto, ultimo)) = secreto_totp(c, cuenta, true)? else {
        let _ = totp::verificar(b"sin-secreto-totp-0000", codigo, t, 0);
        return Ok(false);
    };
    match totp::verificar(&secreto, codigo, t, ultimo) {
        Some(paso) => Ok(c.execute("UPDATE cuenta_totp SET ultimo_paso = ?2 WHERE id = ?1 AND ultimo_paso < ?2", params![id, paso])? == 1),
        None => Ok(false),
    }
}

#[derive(Deserialize)]
struct Codigo {
    codigo: String,
}

async fn totp_fin(State(e): State<Estado>, ctx: Contexto, SesionAlguna(s): SesionAlguna, Json(b): Json<Codigo>) -> Res<Response> {
    let l = llaves()?;
    let t = ahora();
    let pendiente = s.tipo == Tipo::Registro;
    if !pendiente {
        s.exigir_refuerzo(t)?;
    }
    let (db, cuenta) = (e.db.clone(), s.cuenta);
    let sin_codigos: bool = bloq(move || db.con(|c| c.query_row("SELECT NOT EXISTS(SELECT 1 FROM cuenta_recuperacion WHERE cuenta_id = ?1 AND usado IS NULL)", [cuenta], |r| r.get(0)))).await??;
    // Quien entra con Google o correo recién ahora necesita códigos: si pierde la app, son su salida.
    let codigos = if pendiente || sin_codigos { Some(con_turno(move || codigos_nuevos(l)).await?) } else { None };
    let vista = codigos_vista(&codigos);
    let (db, canal) = (e.db.clone(), s.canal);
    let token = bloq(move || {
        db.con(|c| {
            let k = limites::clave("enrolar", &format!("c:{}", s.cuenta), None);
            let espera = limites::reservar(c, &k, t, false)?;
            if espera > 0 {
                return Err(Falla::frenado(espera));
            }
            let Some((id, secreto, _)) = secreto_totp(c, s.cuenta, false)? else {
                return Err(Falla::new(StatusCode::CONFLICT, "sin_totp", "Primero pide un código QR nuevo."));
            };
            let Some(paso) = totp::verificar(&secreto, &b.codigo, t, 0) else {
                return Err(Falla::new(StatusCode::UNPROCESSABLE_ENTITY, "codigo", "Ese código no calza. Escribe el que muestra tu app ahora (cambia cada 30 segundos)."));
            };
            transaccion(c, |c| -> Res<Option<String>> {
                limites::exito(c, &k)?;
                c.execute("DELETE FROM cuenta_totp WHERE cuenta_id = ?1 AND confirmado = 1", [s.cuenta])?;
                c.execute("UPDATE cuenta_totp SET confirmado = 1, ultimo_paso = ?2 WHERE id = ?1", params![id, paso])?;
                if let Some((_, g)) = &codigos {
                    if pendiente {
                        return Ok(Some(activar(c, &s, "contrasena+totp", false, g, &ctx, t)?));
                    }
                    guardar_codigos(c, s.cuenta, g)?;
                }
                sesion::cerrar_otras(c, s.cuenta, Some(s.id))?;
                anotar(c, Some(s.cuenta), &s.huella(), "factor.totp.agregado", Some(s.cuenta), json!({}), &ctx, t)?;
                Ok(None)
            })
        })
    })
    .await??;
    let cuerpo = json!({ "ok": true, "codigos": vista });
    Ok(match token {
        Some(tk) => sesion::entregar(&tk, canal, StatusCode::OK, cuerpo),
        None => Json(cuerpo).into_response(),
    })
}

async fn borrar_totp(State(e): State<Estado>, ctx: Contexto, StepUp(s): StepUp) -> Res<StatusCode> {
    let db = e.db.clone();
    bloq(move || {
        db.con(|c| {
            transaccion(c, |c| -> Res<()> {
                mfa_si_quito(c, s.cuenta, None, true)?;
                c.execute("DELETE FROM cuenta_totp WHERE cuenta_id = ?1", [s.cuenta])?;
                sesion::cerrar_otras(c, s.cuenta, Some(s.id))?;
                anotar(c, Some(s.cuenta), &s.huella(), "factor.totp.quitado", Some(s.cuenta), json!({}), &ctx, ahora())?;
                Ok(())
            })
        })
    })
    .await??;
    Ok(StatusCode::NO_CONTENT)
}

async fn nuevos_codigos(State(e): State<Estado>, ctx: Contexto, StepUp(s): StepUp) -> Res<Json<Value>> {
    let l = llaves()?;
    let (vista, guardados) = con_turno(move || codigos_nuevos(l)).await?;
    let db = e.db.clone();
    bloq(move || {
        db.con(|c| {
            transaccion(c, |c| -> Res<()> {
                guardar_codigos(c, s.cuenta, &guardados)?;
                anotar(c, Some(s.cuenta), &s.huella(), "factor.codigos.renovados", Some(s.cuenta), json!({}), &ctx, ahora())?;
                Ok(())
            })
        })
    })
    .await??;
    Ok(Json(json!({ "codigos": vista })))
}

#[derive(Deserialize)]
struct NuevaClave {
    nueva: String,
}

async fn cambiar_contrasena(State(e): State<Estado>, ctx: Contexto, StepUp(s): StepUp, Json(b): Json<NuevaClave>) -> Res<Response> {
    let db = e.db.clone();
    let cuenta = s.cuenta;
    let usuario = bloq(move || db.con(|c| c.query_row("SELECT usuario FROM cuentas WHERE id = ?1", [cuenta], |r| r.get::<_, String>(0)))).await??;
    contrasena::evaluar(&b.nueva, &usuario).map_err(|r| Falla::new(StatusCode::UNPROCESSABLE_ENTITY, "contrasena", r.mensaje()))?;
    let nueva = b.nueva;
    let h: Hash = con_turno(move || contrasena::hashear(&nueva)).await?;
    let (db, canal) = (e.db.clone(), s.canal);
    let token = bloq(move || {
        db.con(|c| {
            transaccion(c, |c| -> Res<String> {
                c.execute(
                    "UPDATE cuentas SET clave_hash = ?2, clave_sal = ?3, clave_params = ?4, clave_pepper = ?5 WHERE id = ?1",
                    params![s.cuenta, h.hash, h.sal, h.params, h.pepper],
                )?;
                sesion::cerrar_otras(c, s.cuenta, Some(s.id))?;
                let tk = sesion::rotar(c, s.id)?;
                anotar(c, Some(s.cuenta), &huella_token(&tk), "factor.contrasena.cambiada", Some(s.cuenta), json!({}), &ctx, ahora())?;
                Ok(tk)
            })
        })
    })
    .await??;
    Ok(sesion::entregar(&token, canal, StatusCode::OK, json!({ "ok": true })))
}

async fn sesiones(State(e): State<Estado>, s: Sesion) -> Res<Json<Value>> {
    let db = e.db.clone();
    let v = bloq(move || {
        db.con(|c| -> rusqlite::Result<Vec<Value>> {
            c.prepare_cached("SELECT id, canal, metodo, creada, ultimo_uso, agente, origen, resistente FROM sesiones WHERE cuenta_id = ?1 AND tipo = 'completa' ORDER BY ultimo_uso DESC")?
                .query_map([s.cuenta], |r| {
                    let id: i64 = r.get(0)?;
                    Ok(json!({
                        "id": id, "canal": r.get::<_, String>(1)?, "metodo": r.get::<_, String>(2)?, "creada": r.get::<_, i64>(3)?,
                        "ultimo_uso": r.get::<_, i64>(4)?, "agente": r.get::<_, String>(5)?, "origen": r.get::<_, String>(6)?,
                        "con_passkey": r.get::<_, bool>(7)?, "actual": id == s.id,
                    }))
                })?
                .collect()
        })
    })
    .await??;
    Ok(Json(json!({ "sesiones": v })))
}

async fn cerrar_sesion(State(e): State<Estado>, ctx: Contexto, s: Sesion, Path(id): Path<i64>) -> Res<Response> {
    let db = e.db.clone();
    let canal = s.canal;
    let propia = id == s.id;
    bloq(move || {
        db.con(|c| {
            transaccion(c, |c| -> Res<()> {
                // Solo de la misma cuenta: el id de otra persona responde igual que uno que no existe.
                if c.execute("DELETE FROM sesiones WHERE id = ?1 AND cuenta_id = ?2", params![id, s.cuenta])? == 0 {
                    return Err(Falla::new(StatusCode::NOT_FOUND, "no_existe", "Esa sesión ya no existe."));
                }
                anotar(c, Some(s.cuenta), &s.huella(), "sesion.cerrada_remota", Some(s.cuenta), json!({ "sesion": id }), &ctx, ahora())?;
                Ok(())
            })
        })
    })
    .await??;
    Ok(if propia { salida(canal) } else { StatusCode::NO_CONTENT.into_response() })
}

#[derive(Deserialize)]
struct Todas {
    incluida: Option<u8>,
}

async fn cerrar_sesiones(State(e): State<Estado>, ctx: Contexto, s: Sesion, Query(q): Query<Todas>) -> Res<Response> {
    let db = e.db.clone();
    let todas = q.incluida == Some(1);
    let canal = s.canal;
    let n = bloq(move || {
        db.con(|c| {
            transaccion(c, |c| -> Res<usize> {
                let n = sesion::cerrar_otras(c, s.cuenta, if todas { None } else { Some(s.id) })?;
                anotar(c, Some(s.cuenta), &s.huella(), "sesion.cerrar_todas", Some(s.cuenta), json!({ "cerradas": n, "incluida": todas }), &ctx, ahora())?;
                Ok(n)
            })
        })
    })
    .await??;
    if todas {
        return Ok(salida(canal));
    }
    Ok(Json(json!({ "cerradas": n })).into_response())
}

async fn accesos(State(e): State<Estado>, s: Sesion) -> Res<Json<Value>> {
    let db = e.db.clone();
    let v = bloq(move || {
        db.con(|c| -> rusqlite::Result<Vec<Value>> {
            c.prepare_cached("SELECT creado, resultado, metodo, agente, origen FROM cuenta_accesos WHERE cuenta_id = ?1 ORDER BY id DESC LIMIT 50")?
                .query_map([s.cuenta], |r| {
                    Ok(json!({ "creado": r.get::<_, i64>(0)?, "resultado": r.get::<_, String>(1)?, "metodo": r.get::<_, String>(2)?, "agente": r.get::<_, String>(3)?, "origen": r.get::<_, String>(4)? }))
                })?
                .collect()
        })
    })
    .await??;
    Ok(Json(json!({ "accesos": v })))
}

async fn desligar(State(e): State<Estado>, ctx: Contexto, s: Sesion, Path(id): Path<i64>) -> Res<StatusCode> {
    let db = e.db.clone();
    bloq(move || {
        db.con(|c| {
            transaccion(c, |c| -> Res<()> {
                if c.execute("DELETE FROM cuenta_dispositivos WHERE dispositivo_id = ?1 AND cuenta_id = ?2", params![id, s.cuenta])? == 0 {
                    return Err(Falla::new(StatusCode::NOT_FOUND, "no_existe", "Ese teléfono no está ligado a tu cuenta."));
                }
                crate::defensa::consolidar(c, s.cuenta, id)?;
                anotar(c, Some(s.cuenta), &s.huella(), "cuenta.telefono_desligado", Some(s.cuenta), json!({ "dispositivo": id }), &ctx, ahora())?;
                Ok(())
            })
        })
    })
    .await??;
    Ok(StatusCode::NO_CONTENT)
}

async fn salir(State(e): State<Estado>, ctx: Contexto, SesionAlguna(s): SesionAlguna) -> Res<Response> {
    let db = e.db.clone();
    let canal = s.canal;
    bloq(move || {
        db.con(|c| -> rusqlite::Result<()> {
            c.execute("DELETE FROM sesiones WHERE id = ?1", [s.id])?;
            sesion::anotar_acceso(c, s.cuenta, "cierre", &s.metodo, &ctx, ahora())
        })
    })
    .await??;
    Ok(salida(canal))
}

async fn reforzar_inicio(State(e): State<Estado>, s: Sesion) -> Res<Json<Value>> {
    let t = ahora();
    let w = passkeys::webauthn().ok_or_else(|| Falla::new(StatusCode::SERVICE_UNAVAILABLE, "sin_passkeys", "Las passkeys no están disponibles en este servidor."))?;
    let (db, cuenta) = (e.db.clone(), s.cuenta);
    let claves = bloq(move || db.con(|c| passkeys::de_cuenta(c, cuenta))).await??;
    if claves.is_empty() {
        return Err(Falla::new(StatusCode::CONFLICT, "sin_passkey", "Tu cuenta no tiene passkeys. Usa un código de tu app."));
    }
    let lista: Vec<_> = claves.into_iter().map(|g| g.clave).collect();
    let (rcr, st) = w.start_passkey_authentication(&lista).map_err(|_| Falla::interna())?;
    let id = passkeys::guardar(Ceremonia { paso: Paso::Verificar(st), cuenta: Some(s.cuenta), sesion: Some(s.id), desafio: None, vence: t + passkeys::VIGENCIA }, t);
    Ok(Json(json!({ "ceremonia": id, "opciones": rcr })))
}

#[derive(Deserialize)]
struct Refuerzo {
    codigo: Option<String>,
    ceremonia: Option<String>,
    credencial: Option<PublicKeyCredential>,
}

/// Verifica una passkey de una ceremonia «Verificar» de esta cuenta y guarda el contador.
async fn verificar_passkey(e: &Estado, ceremonia: &str, credencial: &PublicKeyCredential, cuenta: i64, sesion_id: Option<i64>, t: i64) -> Res<()> {
    let w = passkeys::webauthn().ok_or_else(Falla::interna)?;
    let mala = || Falla::new(StatusCode::UNAUTHORIZED, "passkey", "No pudimos verificar tu passkey. Prueba otra vez.");
    let cer = passkeys::tomar(ceremonia, t).ok_or_else(mala)?;
    let Paso::Verificar(st) = cer.paso else { return Err(mala()) };
    if cer.cuenta != Some(cuenta) || (sesion_id.is_some() && cer.sesion != sesion_id) {
        return Err(mala());
    }
    let res = w.finish_passkey_authentication(credencial, &st).map_err(|_| mala())?;
    if !res.user_verified() {
        return Err(mala());
    }
    let db = e.db.clone();
    let id_cred = AsRef::<[u8]>::as_ref(res.cred_id()).to_vec();
    bloq(move || {
        db.con(|c| -> Res<()> {
            let mut claves = passkeys::de_cuenta(c, cuenta)?;
            let g = claves.iter_mut().find(|g| AsRef::<[u8]>::as_ref(g.clave.cred_id()) == id_cred.as_slice()).ok_or_else(mala)?;
            passkeys::actualizar(c, g, &res, t)?;
            Ok(())
        })
    })
    .await?
}

async fn reforzar(State(e): State<Estado>, ctx: Contexto, s: Sesion, Json(b): Json<Refuerzo>) -> Res<Response> {
    let inicio = Instant::now();
    let t = ahora();
    let con_passkey = match (&b.ceremonia, &b.credencial, &b.codigo) {
        (Some(cer), Some(cred), _) => {
            verificar_passkey(&e, cer, cred, s.cuenta, Some(s.id), t).await?;
            true
        }
        (_, _, Some(codigo)) => {
            let (db, codigo, cuenta, dispositivo) = (e.db.clone(), codigo.clone(), s.cuenta, s.dispositivo);
            let ok = bloq(move || {
                db.con(|c| -> Res<bool> {
                    let k = limites::clave("reforzar", &format!("c:{cuenta}"), dispositivo);
                    let espera = limites::reservar(c, &k, t, false)?;
                    if espera > 0 {
                        return Err(Falla::frenado(espera));
                    }
                    let ok = usar_totp(c, cuenta, &codigo, t)?;
                    if ok {
                        limites::exito(c, &k)?;
                    }
                    Ok(ok)
                })
            })
            .await??;
            if !ok {
                parejo(inicio).await;
                return Err(Falla::new(StatusCode::UNAUTHORIZED, "codigo", "Ese código no sirve. Usa el que muestra tu app ahora."));
            }
            false
        }
        _ => return Err(Falla::mala("Falta el código o la passkey.")),
    };
    let (db, canal) = (e.db.clone(), s.canal);
    let token = bloq(move || {
        db.con(|c| {
            transaccion(c, |c| -> Res<String> {
                c.execute(
                    "UPDATE sesiones SET reforzada = ?2, reforzada_passkey = CASE WHEN ?3 THEN ?2 ELSE reforzada_passkey END, resistente = (resistente OR ?3) WHERE id = ?1",
                    params![s.id, t, con_passkey],
                )?;
                let tk = sesion::rotar(c, s.id)?;
                anotar(c, Some(s.cuenta), &huella_token(&tk), "sesion.reforzada", Some(s.cuenta), json!({ "con_passkey": con_passkey }), &ctx, t)?;
                Ok(tk)
            })
        })
    })
    .await??;
    Ok(sesion::entregar(&token, canal, StatusCode::OK, json!({ "reforzada_hasta": t + sesion::REFUERZO, "con_passkey": con_passkey })))
}

#[derive(Deserialize)]
struct Entrar {
    usuario: String,
    contrasena: String,
}

type FilaClave = (i64, String, Option<Vec<u8>>, Option<Vec<u8>>, Option<String>, Option<String>);

async fn entrar_contrasena(State(e): State<Estado>, Extension(m): Extension<Arc<Modulo>>, ctx: Contexto, Json(b): Json<Entrar>) -> Res<Json<Value>> {
    let inicio = Instant::now();
    llaves()?;
    ctx.exigir_origen()?;
    PorOrigen::permitir(&m.limites.entrar, &ctx.origen)?;
    let clave_u = validar_usuario(&b.usuario).map(|x| x.1).unwrap_or_else(|_| contrasena::normalizar(b.usuario.trim()).to_lowercase());
    let t = ahora();
    let (db, dev) = (e.db.clone(), ctx.dispositivo);
    let (fila, k, conocido, espera) = bloq(move || {
        db.con(|c| -> rusqlite::Result<(Option<FilaClave>, Vec<u8>, bool, i64)> {
            let fila: Option<FilaClave> = c
                .query_row(
                    "SELECT id, estado, clave_hash, clave_sal, clave_params, clave_pepper FROM cuentas WHERE usuario_clave = ?1",
                    [&clave_u],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
                )
                .optional()?;
            let conocido = match (&fila, dev) {
                (Some(f), Some(d)) => cuenta_de_dispositivo(c, d)? == Some(f.0),
                _ => false,
            };
            let quien = fila.as_ref().map(|f| format!("c:{}", f.0)).unwrap_or_else(|| format!("u:{clave_u}"));
            let k = limites::clave("clave", &quien, if conocido { dev } else { None });
            let espera = limites::reservar(c, &k, t, !conocido)?;
            Ok((fila, k, conocido, espera))
        })
    })
    .await??;
    let cuenta = fila.as_ref().map(|f| f.0);
    if espera > 0 {
        if let Some(id) = cuenta {
            let (db, ctx2) = (e.db.clone(), ctx.clone());
            let _ = bloq(move || db.con(|c| sesion::anotar_acceso(c, id, "frenado", "contrasena", &ctx2, t))).await;
        }
        parejo(inicio).await;
        return Err(Falla::frenado(espera));
    }
    let h = fila.as_ref().and_then(|f| Some(Hash { hash: f.2.clone()?, sal: f.3.clone()?, params: f.4.clone()?, pepper: f.5.clone().unwrap_or_default() }));
    let activa = fila.as_ref().is_some_and(|f| f.1 == "activa");
    let clave = b.contrasena;
    let (ok, rehash, clave) = con_turno(move || match &h {
        Some(h) => {
            let ok = contrasena::verificar(&clave, h);
            (ok, ok && contrasena::necesita_rehash(h), clave)
        }
        None => {
            contrasena::verificar_falso();
            (false, false, clave)
        }
    })
    .await?;
    let db = e.db.clone();
    if !(ok && activa) {
        let ctx2 = ctx.clone();
        let _ = bloq(move || {
            db.con(|c| -> rusqlite::Result<()> {
                if let Some(id) = cuenta {
                    sesion::anotar_acceso(c, id, "fallo", "contrasena", &ctx2, t)?;
                }
                Ok(())
            })
        })
        .await;
        parejo(inicio).await;
        return Err(Falla::new(StatusCode::UNAUTHORIZED, "credenciales", "Usuario o contraseña incorrectos."));
    }
    let id = cuenta.unwrap_or_default();
    let nuevo = if rehash { Some(con_turno(move || contrasena::hashear(&clave)).await?) } else { None };
    let metodos = bloq(move || {
        db.con(|c| -> rusqlite::Result<Vec<&'static str>> {
            limites::exito(c, &k)?;
            if let Some(h) = nuevo {
                c.execute("UPDATE cuentas SET clave_hash = ?2, clave_sal = ?3, clave_params = ?4, clave_pepper = ?5 WHERE id = ?1", params![id, h.hash, h.sal, h.params, h.pepper])?;
            }
            let mut v = Vec::new();
            if c.query_row("SELECT EXISTS(SELECT 1 FROM cuenta_passkeys WHERE cuenta_id = ?1)", [id], |r| r.get::<_, bool>(0))? {
                v.push("passkey");
            }
            if c.query_row("SELECT EXISTS(SELECT 1 FROM cuenta_totp WHERE cuenta_id = ?1 AND confirmado = 1)", [id], |r| r.get::<_, bool>(0))? {
                v.push("totp");
            }
            v.push("recuperacion");
            Ok(v)
        })
    })
    .await??;
    let desafio = m.nuevo_desafio(Desafio { cuenta: id, vence: t + DESAFIO_SEG, intentos: 0, dispositivo: ctx.dispositivo, conocido }, t);
    parejo(inicio).await;
    Ok(Json(json!({ "desafio": desafio, "metodos": metodos })))
}

#[derive(Deserialize)]
struct Segundo {
    desafio: String,
    codigo: Option<String>,
    recuperacion: Option<String>,
}

/// Consume un código de recuperación. Devuelve cuántos quedan, o None si no calzó.
async fn usar_recuperacion(e: &Estado, cuenta: i64, entrada: &str, t: i64) -> Res<Option<i64>> {
    let l = llaves()?;
    let db = e.db.clone();
    let filas: Vec<(i64, recuperacion::Guardado)> = bloq(move || {
        db.con(|c| -> rusqlite::Result<Vec<_>> {
            c.prepare_cached("SELECT id, pista, sal, hash, clave_id FROM cuenta_recuperacion WHERE cuenta_id = ?1 AND usado IS NULL")?
                .query_map([cuenta], |r| Ok((r.get(0)?, recuperacion::Guardado { pista: r.get(1)?, sal: r.get(2)?, hash: r.get(3)?, clave_id: r.get(4)? })))?
                .collect()
        })
    })
    .await??;
    let entrada = entrada.to_string();
    let hallado = con_turno(move || {
        let Some(cod) = recuperacion::normalizar(&entrada) else {
            recuperacion::calza_falso();
            return None;
        };
        let candidatos: Vec<&(i64, recuperacion::Guardado)> = filas.iter().filter(|(_, g)| recuperacion::pista(l, &g.clave_id, &cod) == Some(g.pista)).collect();
        if candidatos.is_empty() {
            recuperacion::calza_falso();
        }
        candidatos.into_iter().find(|(_, g)| recuperacion::calza(l, &cod, g)).map(|(id, _)| *id)
    })
    .await?;
    let Some(id) = hallado else { return Ok(None) };
    let db = e.db.clone();
    Ok(bloq(move || {
        db.con(|c| -> rusqlite::Result<Option<i64>> {
            if c.execute("UPDATE cuenta_recuperacion SET usado = ?2 WHERE id = ?1 AND usado IS NULL", params![id, t])? != 1 {
                return Ok(None);
            }
            Ok(Some(c.query_row("SELECT COUNT(*) FROM cuenta_recuperacion WHERE cuenta_id = ?1 AND usado IS NULL", [cuenta], |r| r.get(0))?))
        })
    })
    .await??)
}

/// Crea la sesión completa después de verificar todos los factores.
#[allow(clippy::too_many_arguments)]
async fn abrir_sesion(e: &Estado, cuenta: i64, metodo: &'static str, resistente: bool, cerrar_otras: bool, ctx: &Contexto, extra: Value, t: i64) -> Res<Response> {
    let (db, ctx2) = (e.db.clone(), ctx.clone());
    let s = bloq(move || {
        db.con(|c| {
            transaccion(c, |c| -> Res<sesion::Nueva> {
                let estado: String = c.query_row("SELECT estado FROM cuentas WHERE id = ?1", [cuenta], |r| r.get(0))?;
                if estado != "activa" {
                    return Err(Falla::new(StatusCode::UNAUTHORIZED, "credenciales", "No pudimos abrir tu cuenta."));
                }
                if resistente {
                    limites::liberar_cuenta(c, cuenta)?;
                }
                let s = sesion::emitir(c, cuenta, Tipo::Completa, metodo, resistente, &ctx2, t)?;
                if cerrar_otras {
                    sesion::cerrar_otras(c, cuenta, Some(s.id))?;
                }
                ligar(c, cuenta, ctx2.dispositivo, t)?;
                sesion::anotar_acceso(c, cuenta, "ok", metodo, &ctx2, t)?;
                anotar(c, Some(cuenta), &huella_token(&s.token), "sesion.iniciada", Some(cuenta), json!({ "metodo": metodo }), &ctx2, t)?;
                Ok(s)
            })
        })
    })
    .await??;
    let mut cuerpo = json!({ "ok": true, "metodo": metodo });
    if let (Some(o), Some(x)) = (cuerpo.as_object_mut(), extra.as_object()) {
        o.extend(x.clone());
    }
    Ok(sesion::entregar(&s.token, ctx.canal, StatusCode::OK, cuerpo))
}

async fn segundo_factor(State(e): State<Estado>, Extension(m): Extension<Arc<Modulo>>, ctx: Contexto, Json(b): Json<Segundo>) -> Res<Response> {
    let inicio = Instant::now();
    llaves()?;
    ctx.exigir_origen()?;
    PorOrigen::permitir(&m.limites.entrar, &ctx.origen)?;
    if b.codigo.is_none() && b.recuperacion.is_none() {
        return Err(Falla::mala("Falta el código."));
    }
    let t = ahora();
    let Some(d) = m.ver(&b.desafio, t) else {
        parejo(inicio).await;
        return Err(Falla::new(StatusCode::UNAUTHORIZED, "desafio_vencido", "Tu intento venció. Vuelve a escribir tu contraseña."));
    };
    let k = limites::clave("factor", &format!("c:{}", d.cuenta), if d.conocido { d.dispositivo } else { None });
    let (db, k2) = (e.db.clone(), k.clone());
    let espera = bloq(move || db.con(|c| limites::reservar(c, &k2, t, !d.conocido))).await??;
    if espera > 0 {
        parejo(inicio).await;
        return Err(Falla::frenado(espera));
    }
    let resultado: Option<(&'static str, Option<i64>)> = if let Some(codigo) = b.codigo.clone() {
        let db = e.db.clone();
        let ok = bloq(move || db.con(|c| usar_totp(c, d.cuenta, &codigo, t))).await??;
        ok.then_some(("contrasena+totp", None))
    } else if let Some(r) = &b.recuperacion {
        usar_recuperacion(&e, d.cuenta, r, t).await?.map(|n| ("contrasena+recuperacion", Some(n)))
    } else {
        return Err(Falla::mala("Falta el código."));
    };
    let Some((metodo, restantes)) = resultado else {
        m.fallo(&b.desafio);
        let (db, ctx2) = (e.db.clone(), ctx.clone());
        let _ = bloq(move || db.con(|c| sesion::anotar_acceso(c, d.cuenta, "fallo", "segundo factor", &ctx2, t))).await;
        parejo(inicio).await;
        return Err(Falla::new(StatusCode::UNAUTHORIZED, "codigo", "Ese código no sirve. Usa el código nuevo que muestra tu app (cambia cada 30 segundos)."));
    };
    m.quitar(&b.desafio);
    let db = e.db.clone();
    let _ = bloq(move || db.con(|c| limites::exito(c, &k))).await;
    // Con un código de recuperación se cierran las demás sesiones: puede que hayan robado el teléfono.
    abrir_sesion(&e, d.cuenta, metodo, false, restantes.is_some(), &ctx, json!({ "codigos_restantes": restantes }), t).await
}

#[derive(Deserialize)]
struct Recuperar {
    usuario: String,
    codigo: String,
}

/// Recuperación de una cuenta SIN contraseña que perdió su passkey.
///
/// Un código solo es un único factor, así que no abre la cuenta: entrega una
/// sesión de registro (30 minutos) que solo sirve para crear una passkey nueva.
/// Con contraseña, el código va como segundo factor en [segundo_factor]. A quien
/// tiene un cargo de administración no le basta un código: primero le quitan el
/// cargo. La respuesta es la misma si la cuenta no existe o tiene contraseña.
async fn recuperar(State(e): State<Estado>, Extension(m): Extension<Arc<Modulo>>, ctx: Contexto, Json(b): Json<Recuperar>) -> Res<Response> {
    let inicio = Instant::now();
    llaves()?;
    ctx.exigir_origen()?;
    PorOrigen::permitir(&m.limites.entrar, &ctx.origen)?;
    let clave_u = validar_usuario(&b.usuario).map(|x| x.1).unwrap_or_else(|_| contrasena::normalizar(b.usuario.trim()).to_lowercase());
    let t = ahora();
    let db = e.db.clone();
    let (cuenta, k, espera) = bloq(move || {
        db.con(|c| -> rusqlite::Result<(Option<i64>, Vec<u8>, i64)> {
            let cuenta: Option<i64> = c.query_row("SELECT id FROM cuentas WHERE usuario_clave = ?1 AND estado = 'activa' AND clave_hash IS NULL", [&clave_u], |r| r.get(0)).optional()?;
            let quien = cuenta.map(|id| format!("c:{id}")).unwrap_or_else(|| format!("u:{clave_u}"));
            let k = limites::clave("recuperacion", &quien, None);
            // Sin cierre a los 100 fallos: el código tiene 80 bits y es la última puerta de su dueño.
            let espera = limites::reservar(c, &k, t, false)?;
            Ok((cuenta, k, espera))
        })
    })
    .await??;
    if espera > 0 {
        parejo(inicio).await;
        return Err(Falla::frenado(espera));
    }
    // Cuenta 0: no existe, así que hace el mismo trabajo y no calza nada.
    let calzo = usar_recuperacion(&e, cuenta.unwrap_or(0), &b.codigo, t).await?;
    let (Some(id), Some(restantes)) = (cuenta, calzo) else {
        if let Some(id) = cuenta {
            let (db, ctx2) = (e.db.clone(), ctx.clone());
            let _ = bloq(move || db.con(|c| sesion::anotar_acceso(c, id, "fallo", "recuperacion", &ctx2, t))).await;
        }
        parejo(inicio).await;
        return Err(Falla::new(StatusCode::UNAUTHORIZED, "recuperacion", "Ese usuario o código no sirve. Si tu cuenta tiene contraseña, entra con ella y usa el código en el segundo paso."));
    };
    let (db, ctx2) = (e.db.clone(), ctx.clone());
    let r = bloq(move || {
        db.con(|c| {
            transaccion(c, |c| -> Res<Option<sesion::Nueva>> {
                limites::exito(c, &k)?;
                if !roles::roles_de(c, id, t)?.is_empty() {
                    sesion::anotar_acceso(c, id, "negado", "recuperacion", &ctx2, t)?;
                    anotar(c, Some(id), "", "cuenta.recuperacion_negada", Some(id), json!({ "restantes": restantes }), &ctx2, t)?;
                    return Ok(None);
                }
                sesion::cerrar_otras(c, id, None)?;
                let s = sesion::emitir(c, id, Tipo::Registro, "recuperacion", false, &ctx2, t)?;
                sesion::anotar_acceso(c, id, "ok", "recuperacion", &ctx2, t)?;
                anotar(c, Some(id), &huella_token(&s.token), "cuenta.recuperacion_iniciada", Some(id), json!({ "restantes": restantes }), &ctx2, t)?;
                Ok(Some(s))
            })
        })
    })
    .await??;
    parejo(inicio).await;
    let s = r.ok_or_else(|| Falla::new(StatusCode::FORBIDDEN, "cargo", "Tu cuenta tiene un cargo de administración y un código no basta. Pide que te quiten el cargo y prueba con otro de tus códigos."))?;
    Ok(sesion::entregar(&s.token, ctx.canal, StatusCode::OK, json!({ "ok": true, "siguiente": "passkey", "codigos_restantes": restantes })))
}

#[derive(Deserialize)]
struct PasskeyInicio {
    desafio: Option<String>,
}

async fn entrar_passkey_inicio(State(e): State<Estado>, Extension(m): Extension<Arc<Modulo>>, ctx: Contexto, Json(b): Json<PasskeyInicio>) -> Res<Json<Value>> {
    llaves()?;
    ctx.exigir_origen()?;
    PorOrigen::permitir(&m.limites.entrar, &ctx.origen)?;
    let w = passkeys::webauthn().ok_or_else(|| Falla::new(StatusCode::SERVICE_UNAVAILABLE, "sin_passkeys", "Las passkeys no están disponibles en este servidor."))?;
    let t = ahora();
    if let Some(dz) = b.desafio {
        let d = m.ver(&dz, t).ok_or_else(|| Falla::new(StatusCode::UNAUTHORIZED, "desafio_vencido", "Tu intento venció. Vuelve a escribir tu contraseña."))?;
        let db = e.db.clone();
        let claves = bloq(move || db.con(|c| passkeys::de_cuenta(c, d.cuenta))).await??;
        if claves.is_empty() {
            return Err(Falla::new(StatusCode::CONFLICT, "sin_passkey", "Tu cuenta no tiene passkeys. Usa un código de tu app."));
        }
        let lista: Vec<_> = claves.into_iter().map(|g| g.clave).collect();
        let (rcr, st) = w.start_passkey_authentication(&lista).map_err(|_| Falla::interna())?;
        let id = passkeys::guardar(Ceremonia { paso: Paso::Verificar(st), cuenta: Some(d.cuenta), sesion: None, desafio: Some(dz), vence: t + passkeys::VIGENCIA }, t);
        return Ok(Json(json!({ "ceremonia": id, "opciones": rcr })));
    }
    let (rcr, st) = w.start_discoverable_authentication().map_err(|_| Falla::interna())?;
    let id = passkeys::guardar(Ceremonia { paso: Paso::Entrada(st), cuenta: None, sesion: None, desafio: None, vence: t + passkeys::VIGENCIA }, t);
    Ok(Json(json!({ "ceremonia": id, "opciones": passkeys::opciones_entrada(&rcr) })))
}

#[derive(Deserialize)]
struct PasskeyFin {
    ceremonia: String,
    credencial: PublicKeyCredential,
}

async fn entrar_passkey_fin(State(e): State<Estado>, Extension(m): Extension<Arc<Modulo>>, ctx: Contexto, Json(b): Json<PasskeyFin>) -> Res<Response> {
    ctx.exigir_origen()?;
    PorOrigen::permitir(&m.limites.entrar, &ctx.origen)?;
    let w = passkeys::webauthn().ok_or_else(Falla::interna)?;
    let t = ahora();
    let mala = || Falla::new(StatusCode::UNAUTHORIZED, "passkey", "No pudimos verificar tu passkey. Prueba otra vez.");
    let cer = passkeys::tomar(&b.ceremonia, t).ok_or_else(mala)?;
    let (cuenta, metodo) = match cer.paso {
        Paso::Entrada(st) => {
            let (uuid, cred) = w.identify_discoverable_authentication(&b.credencial).map_err(|_| mala())?;
            let (cred, uuid) = (cred.to_vec(), uuid.as_bytes().to_vec());
            let db = e.db.clone();
            let (cuenta, mut g) = bloq(move || db.con(|c| passkeys::buscar(c, &cred, &uuid))).await??.ok_or_else(mala)?;
            let res = w.finish_discoverable_authentication_v2(&b.credencial, st, &g.clave).map_err(|_| mala())?;
            if !res.user_verified() {
                return Err(mala());
            }
            let db = e.db.clone();
            bloq(move || db.con(|c| passkeys::actualizar(c, &mut g, &res, t))).await??;
            (cuenta, "passkey")
        }
        Paso::Verificar(st) => {
            let (cuenta, dz) = (cer.cuenta.ok_or_else(mala)?, cer.desafio.clone().ok_or_else(mala)?);
            if m.ver(&dz, t).is_none() {
                return Err(mala());
            }
            let id = passkeys::guardar(Ceremonia { paso: Paso::Verificar(st), cuenta: Some(cuenta), sesion: None, desafio: Some(dz.clone()), vence: cer.vence }, t);
            verificar_passkey(&e, &id, &b.credencial, cuenta, None, t).await?;
            m.quitar(&dz);
            (cuenta, "contrasena+passkey")
        }
        Paso::Registro(_) => return Err(mala()),
    };
    abrir_sesion(&e, cuenta, metodo, true, false, &ctx, json!({}), t).await
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn nombres_de_usuario() {
        assert!(validar_usuario("tía_marta").is_ok());
        assert_eq!(validar_usuario("  Vecino.Pulento ").unwrap().1, "vecino.pulento");
        assert!(validar_usuario("ab").is_err());
        assert!(validar_usuario("ana@correo.cl").is_err());
        assert!(validar_usuario("ana 99").is_err());
        assert!(validar_usuario("56912345678").is_err());
        assert!(validar_usuario("Admin").is_err());
        assert!(validar_usuario("municipalidad-de-ñuñoa").is_err());
    }
}
