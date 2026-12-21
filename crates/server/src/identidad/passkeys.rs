//! Passkeys (WebAuthn nivel 3 / FIDO2) con webauthn-rs.
//!
//! - Siempre con verificación de usuario (PIN o huella): una passkey ya es MFA
//!   y es resistente a phishing (el navegador la ata al origen).
//! - El estado de cada ceremonia (el desafío) vive solo en el servidor, en
//!   memoria, se usa una vez y vence en 5 minutos: no se puede repetir.
//! - Contador de firmas: si retrocede, webauthn-rs rechaza (posible clon).

use super::config::config;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use webauthn_rs::prelude::*;

pub const VIGENCIA: i64 = 300;
const MAX_CEREMONIAS: usize = 20_000;

pub fn webauthn() -> Option<&'static Webauthn> {
    static W: OnceLock<Option<Webauthn>> = OnceLock::new();
    W.get_or_init(|| {
        let cfg = config();
        let url = Url::parse(&cfg.origen).ok()?;
        match WebauthnBuilder::new(&cfg.rp_id, &url).and_then(|b| b.rp_name("SOSpechoso").build()) {
            Ok(w) => Some(w),
            Err(e) => {
                tracing::warn!("passkeys apagadas: origen {} no sirve para WebAuthn ({e:?})", cfg.origen);
                None
            }
        }
    })
    .as_ref()
}

pub enum Paso {
    Registro(PasskeyRegistration),
    Entrada(DiscoverableAuthentication),
    Verificar(PasskeyAuthentication),
}

pub struct Ceremonia {
    pub paso: Paso,
    pub cuenta: Option<i64>,
    pub sesion: Option<i64>,
    pub desafio: Option<String>,
    pub vence: i64,
}

fn almacen() -> &'static Mutex<HashMap<String, Ceremonia>> {
    static A: OnceLock<Mutex<HashMap<String, Ceremonia>>> = OnceLock::new();
    A.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn guardar(c: Ceremonia, ahora: i64) -> String {
    let id = hex::encode(super::aleatorio::<16>());
    let mut a = almacen().lock().unwrap_or_else(|e| e.into_inner());
    a.retain(|_, x| x.vence > ahora);
    if a.len() >= MAX_CEREMONIAS {
        // Con demasiadas a medias, se descartan las más antiguas.
        let mut v: Vec<(String, i64)> = a.iter().map(|(k, x)| (k.clone(), x.vence)).collect();
        v.sort_by_key(|x| x.1);
        for (k, _) in v.into_iter().take(MAX_CEREMONIAS / 10) {
            a.remove(&k);
        }
    }
    a.insert(id.clone(), c);
    id
}

/// La saca (un solo uso). None si no existe o venció.
pub fn tomar(id: &str, ahora: i64) -> Option<Ceremonia> {
    almacen().lock().unwrap_or_else(|e| e.into_inner()).remove(id).filter(|c| c.vence > ahora)
}

/// Opciones para navigator.credentials.create(). `residente`: exigir llave
/// descubrible (cuentas sin contraseña: así se entra sin escribir el usuario).
pub fn opciones_registro(ccr: &CreationChallengeResponse, residente: bool) -> Value {
    let mut v = serde_json::to_value(ccr).unwrap_or(Value::Null);
    if let Some(sel) = v.pointer_mut("/publicKey/authenticatorSelection").and_then(Value::as_object_mut) {
        sel.insert("residentKey".into(), Value::from(if residente { "required" } else { "preferred" }));
        sel.insert("requireResidentKey".into(), Value::from(residente));
    }
    v
}

/// Entrada modal (no condicional): un botón «Entrar con passkey».
pub fn opciones_entrada(rcr: &RequestChallengeResponse) -> Value {
    let mut v = serde_json::to_value(rcr).unwrap_or(Value::Null);
    if let Some(o) = v.as_object_mut() {
        o.remove("mediation");
    }
    v
}

pub struct Guardada {
    pub id: i64,
    pub clave: Passkey,
}

pub fn de_cuenta(c: &Connection, cuenta: i64) -> rusqlite::Result<Vec<Guardada>> {
    let mut st = c.prepare_cached("SELECT id, datos FROM cuenta_passkeys WHERE cuenta_id = ?1 ORDER BY id")?;
    let filas = st.query_map([cuenta], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
    let mut v = Vec::new();
    for f in filas {
        let (id, datos) = f?;
        if let Ok(clave) = serde_json::from_str::<Passkey>(&datos) {
            v.push(Guardada { id, clave });
        }
    }
    Ok(v)
}

/// (cuenta, passkey) por id de credencial, solo si la cuenta calza con el user handle.
pub fn buscar(c: &Connection, cred_id: &[u8], webauthn_id: &[u8]) -> rusqlite::Result<Option<(i64, Guardada)>> {
    let fila: Option<(i64, i64, String)> = c
        .query_row(
            "SELECT p.id, p.cuenta_id, p.datos FROM cuenta_passkeys p JOIN cuentas k ON k.id = p.cuenta_id
              WHERE p.cred_id = ?1 AND k.webauthn_id = ?2 AND k.estado = 'activa'",
            params![cred_id, webauthn_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()?;
    Ok(fila.and_then(|(id, cuenta, datos)| serde_json::from_str::<Passkey>(&datos).ok().map(|clave| (cuenta, Guardada { id, clave }))))
}

/// Guarda el contador nuevo y la fecha de uso.
pub fn actualizar(c: &Connection, g: &mut Guardada, res: &AuthenticationResult, ahora: i64) -> rusqlite::Result<()> {
    g.clave.update_credential(res);
    let datos = serde_json::to_string(&g.clave).unwrap_or_default();
    c.execute("UPDATE cuenta_passkeys SET datos = ?2, ultimo_uso = ?3 WHERE id = ?1", params![g.id, datos, ahora]).map(|_| ())
}
