//! Registro de auditoría a prueba de manipulación.
//!
//! - Solo se agregan filas: disparadores de SQLite abortan UPDATE y DELETE.
//! - Cada fila guarda el hash de la anterior (cadena SHA-256): borrar, cambiar
//!   o reordenar una fila rompe la cadena desde ahí.
//! - Además, cada hash va sellado con HMAC usando una subclave de la clave
//!   maestra: quien solo tenga la base no puede rehacer la cadena entera.
//! - Quién, qué, sobre quién, cuándo y desde qué sesión (prefijo del hash de la
//!   sesión, nunca el token). La IP no se guarda: solo un hash de su prefijo con
//!   una sal que rota cada día y vive solo en memoria.

use super::config::config;
use rusqlite::{Connection, params};
use serde_json::{Value, json};
use std::sync::Mutex;

pub const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

pub struct Entrada<'a> {
    pub actor: Option<i64>,
    pub sesion: &'a str,
    pub accion: &'a str,
    pub objetivo: Option<i64>,
    pub detalle: Value,
    pub origen: &'a str,
}

#[allow(clippy::too_many_arguments)]
fn contenido(id: i64, creado: i64, actor: Option<i64>, sesion: &str, accion: &str, objetivo: Option<i64>, detalle: &str, origen: &str) -> String {
    json!([id, creado, actor, sesion, accion, objetivo, detalle, origen]).to_string()
}

fn encadenar(anterior: &str, contenido: &str) -> String {
    hex::encode(super::sha256(format!("{anterior}|{contenido}").as_bytes()))
}

fn sellar(clave_id: &str, hash: &str) -> Option<String> {
    let k = config().llaves.as_ref()?.derivar(clave_id, "auditoria")?;
    Some(hex::encode(super::hmac256(&k[..], &[hash.as_bytes()])))
}

/// Hash del prefijo de IP con la sal del día (solo en memoria).
pub fn origen_anonimo(prefijo: &str, ahora: i64) -> String {
    static SAL: Mutex<(i64, [u8; 32])> = Mutex::new((-1, [0; 32]));
    let dia = ahora.div_euclid(86_400);
    let sal = {
        let mut g = SAL.lock().unwrap_or_else(|e| e.into_inner());
        if g.0 != dia {
            *g = (dia, super::aleatorio());
        }
        g.1
    };
    hex::encode(&super::hmac256(&sal, &[prefijo.as_bytes()])[..6])
}

/// Agrega una fila. Si no hay transacción abierta, abre una (BEGIN IMMEDIATE)
/// para que dos escrituras no tomen el mismo «anterior».
pub fn registrar(c: &Connection, e: Entrada, ahora: i64) -> rusqlite::Result<()> {
    if c.is_autocommit() {
        return crate::db::transaccion(c, |c| registrar_en(c, e, ahora));
    }
    registrar_en(c, e, ahora)
}

fn registrar_en(c: &Connection, e: Entrada, ahora: i64) -> rusqlite::Result<()> {
    let (ultimo, anterior): (i64, String) =
        c.query_row("SELECT COALESCE(MAX(id), 0), COALESCE((SELECT hash FROM auditoria ORDER BY id DESC LIMIT 1), ?1) FROM auditoria", [GENESIS], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    let id = ultimo + 1;
    let detalle = e.detalle.to_string();
    let hash = encadenar(&anterior, &contenido(id, ahora, e.actor, e.sesion, e.accion, e.objetivo, &detalle, e.origen));
    let clave_id = config().llaves.as_ref().map(|l| l.activa().to_string()).unwrap_or_default();
    let sello = sellar(&clave_id, &hash).unwrap_or_default();
    c.execute(
        "INSERT INTO auditoria(id, creado, actor, sesion, accion, objetivo, detalle, origen, anterior, hash, sello, clave_id)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        params![id, ahora, e.actor, e.sesion, e.accion, e.objetivo, detalle, e.origen, anterior, hash, sello, clave_id],
    )?;
    Ok(())
}

#[derive(Debug, serde::Serialize)]
pub struct Verificacion {
    pub ok: bool,
    pub filas: i64,
    pub ultimo_hash: String,
    pub falla: Option<Value>,
}

/// Recorre toda la cadena. Para notar si alguien cortó el final, compara
/// `filas` y `ultimo_hash` con una verificación anterior guardada fuera.
pub fn verificar(c: &Connection) -> rusqlite::Result<Verificacion> {
    let mut st = c.prepare("SELECT id, creado, actor, sesion, accion, objetivo, detalle, origen, anterior, hash, sello, clave_id FROM auditoria ORDER BY id")?;
    let mut filas = st.query([])?;
    let (mut previo, mut esperado_id, mut n) = (GENESIS.to_string(), 1i64, 0i64);
    let falla = |id: i64, motivo: &str| Some(json!({ "id": id, "motivo": motivo }));
    while let Some(r) = filas.next()? {
        let id: i64 = r.get(0)?;
        let (creado, actor, sesion, accion, objetivo): (i64, Option<i64>, String, String, Option<i64>) = (r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?);
        let (detalle, origen, anterior, hash, sello, clave_id): (String, String, String, String, String, String) =
            (r.get(6)?, r.get(7)?, r.get(8)?, r.get(9)?, r.get(10)?, r.get(11)?);
        let motivo = if id != esperado_id {
            Some("falta una fila o se reordenó")
        } else if anterior != previo {
            Some("la fila no sigue a la anterior")
        } else if encadenar(&anterior, &contenido(id, creado, actor, &sesion, &accion, objetivo, &detalle, &origen)) != hash {
            Some("el contenido no calza con su hash")
        } else if !clave_id.is_empty() && sellar(&clave_id, &hash).is_some_and(|s| !super::iguales(s.as_bytes(), sello.as_bytes())) {
            Some("el sello no calza: la cadena se rehízo sin la clave")
        } else {
            None
        };
        if let Some(m) = motivo {
            return Ok(Verificacion { ok: false, filas: n, ultimo_hash: previo, falla: falla(id, m) });
        }
        previo = hash;
        esperado_id += 1;
        n += 1;
    }
    Ok(Verificacion { ok: true, filas: n, ultimo_hash: previo, falla: None })
}

/// Filas para quien audita, de la más nueva a la más vieja.
pub fn listar(c: &Connection, antes: Option<i64>, limite: i64, cuenta: Option<i64>) -> rusqlite::Result<Vec<Value>> {
    let mut st = c.prepare_cached(
        "SELECT a.id, a.creado, a.actor, ka.usuario, a.sesion, a.accion, a.objetivo, ko.usuario, a.detalle, a.origen, a.hash
           FROM auditoria a LEFT JOIN cuentas ka ON ka.id = a.actor LEFT JOIN cuentas ko ON ko.id = a.objetivo
          WHERE a.id < ?1 AND (?2 IS NULL OR a.actor = ?2 OR a.objetivo = ?2) ORDER BY a.id DESC LIMIT ?3",
    )?;
    let filas = st.query_map(params![antes.unwrap_or(i64::MAX), cuenta, limite.clamp(1, 200)], |r| {
        let detalle: String = r.get(8)?;
        Ok(json!({
            "id": r.get::<_, i64>(0)?, "creado": r.get::<_, i64>(1)?, "actor": r.get::<_, Option<i64>>(2)?,
            "actor_usuario": r.get::<_, Option<String>>(3)?, "sesion": r.get::<_, String>(4)?, "accion": r.get::<_, String>(5)?,
            "objetivo": r.get::<_, Option<i64>>(6)?, "objetivo_usuario": r.get::<_, Option<String>>(7)?,
            "detalle": serde_json::from_str::<Value>(&detalle).unwrap_or(Value::Null), "origen": r.get::<_, String>(9)?,
            "hash": r.get::<_, String>(10)?,
        }))
    })?;
    filas.collect()
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn base() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch(include_str!("esquema.sql").split("-- Cargos de la junta").next().unwrap()).unwrap();
        c.execute_batch(include_str!("esquema.sql").split("-- Registro de auditoría").nth(1).unwrap().split_once('\n').unwrap().1).unwrap();
        c
    }

    fn anotar(c: &Connection, n: i64) {
        for i in 0..n {
            let e = Entrada { actor: Some(1), sesion: "ab12", accion: "rol.asignado", objetivo: Some(2), detalle: json!({ "i": i }), origen: "x" };
            registrar(c, e, 1_700_000_000 + i).unwrap();
        }
    }

    #[test]
    fn cadena_intacta_y_solo_agregar() {
        let c = base();
        anotar(&c, 5);
        let v = verificar(&c).unwrap();
        assert!(v.ok, "{v:?}");
        assert_eq!(v.filas, 5);
        assert!(c.execute("UPDATE auditoria SET accion = 'nada' WHERE id = 2", []).is_err());
        assert!(c.execute("DELETE FROM auditoria WHERE id = 2", []).is_err());
    }

    #[test]
    fn detecta_cambios_aunque_saquen_los_disparadores() {
        let c = base();
        anotar(&c, 5);
        c.execute_batch("DROP TRIGGER auditoria_sin_cambios; DROP TRIGGER auditoria_sin_borrar;").unwrap();
        c.execute("UPDATE auditoria SET detalle = '{\"i\":99}' WHERE id = 3", []).unwrap();
        let v = verificar(&c).unwrap();
        assert!(!v.ok);
        assert_eq!(v.falla.unwrap()["id"], 3);

        let c = base();
        anotar(&c, 5);
        c.execute_batch("DROP TRIGGER auditoria_sin_borrar;").unwrap();
        c.execute("DELETE FROM auditoria WHERE id = 2", []).unwrap();
        assert_eq!(verificar(&c).unwrap().falla.unwrap()["id"], 3);
    }

    #[test]
    fn origen_rota_cada_dia() {
        let a = origen_anonimo("190.22.14.x", 86_400 * 10);
        assert_eq!(a, origen_anonimo("190.22.14.x", 86_400 * 10 + 5));
        assert_ne!(a, origen_anonimo("190.22.15.x", 86_400 * 10 + 5));
        assert_eq!(a.len(), 12);
    }
}
