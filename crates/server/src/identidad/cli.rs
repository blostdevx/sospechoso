//! Subcomandos de consola: sospechoso-server admin <orden>.
//!
//! Quien tiene acceso a la consola del servidor es la raíz de confianza: así
//! se crea el primer administrador sin contraseñas por defecto.

use super::auditoria::{self, Entrada};
use super::config::{self, config};
use crate::db::Db;
use crate::estado::ahora;
use rusqlite::params;
use serde_json::json;

const AYUDA: &str = "Uso: sospechoso-server admin <orden>
  generar-clave [id]      Muestra una clave nueva para SOSPECHOSO_CLAVE_MAESTRA (por defecto k1).
  invitar [rol]           Enlace de un solo uso, 15 minutos, para recibir un rol (administrador, moderador o auditor).
  verificar-auditoria     Revisa la cadena del registro de auditoría.
  rotar-clave             Vuelve a cifrar los secretos TOTP con la clave activa (la primera de la lista).
  respaldar <archivo>     Copia cifrada de la base, con el servidor andando. No incluye las fotos.
  restaurar <archivo> <base>  Deja el respaldo como una base nueva. No pisa una que exista y cierra todas las sesiones.";

/// None: no es un subcomando de admin y el servidor arranca normal.
pub fn ejecutar(args: &[String]) -> Option<i32> {
    if args.get(1).map(String::as_str) != Some("admin") {
        return None;
    }
    let orden = args.get(2).map(String::as_str).unwrap_or("ayuda");
    let r = match orden {
        "generar-clave" => {
            println!("{}", config::generar(args.get(3).map(String::as_str).unwrap_or("k1")));
            Ok(0)
        }
        "invitar" => invitar(args.get(3).map(String::as_str).unwrap_or("administrador")),
        "verificar-auditoria" => verificar(),
        "rotar-clave" => rotar(),
        "respaldar" => respaldar(args.get(3)),
        "restaurar" => restaurar(args.get(3), args.get(4)),
        _ => {
            println!("{AYUDA}");
            Ok(if orden == "ayuda" { 0 } else { 1 })
        }
    };
    Some(r.unwrap_or_else(|e| {
        eprintln!("Error: {e}");
        1
    }))
}

fn abrir() -> Result<Db, String> {
    let ruta = std::env::var("SOSPECHOSO_DB").unwrap_or_else(|_| "sospechoso.db".to_string());
    Db::abrir(&ruta).map_err(|e| format!("no se pudo abrir {ruta}: {e}"))
}

fn respaldar(destino: Option<&String>) -> Result<i32, String> {
    let destino = destino.ok_or("falta el archivo de destino")?;
    let l = config().llaves.as_ref().ok_or("los respaldos van cifrados y falta SOSPECHOSO_CLAVE_MAESTRA")?;
    let db = abrir()?;
    let n = crate::respaldo::respaldar(&db, l, destino.as_ref())?;
    db.con(|c| crate::db::transaccion(c, |c| crate::respaldo::anotar(c, "consola.respaldar"))).map_err(|e: rusqlite::Error| e.to_string())?;
    println!("Listo: {destino} ({n} bytes), cifrado con la clave {}.", l.activa());
    println!("Guarda la clave maestra en otro lugar: sin ella este respaldo no se puede abrir.");
    Ok(0)
}

fn restaurar(origen: Option<&String>, destino: Option<&String>) -> Result<i32, String> {
    let (origen, destino) = origen.zip(destino).ok_or("faltan el respaldo y la base nueva")?;
    let l = config().llaves.as_ref().ok_or("falta SOSPECHOSO_CLAVE_MAESTRA")?;
    crate::respaldo::restaurar(l, origen.as_ref(), destino.as_ref())?;
    println!("Listo: {destino}. Arranca el servidor con SOSPECHOSO_DB={destino}.");
    println!("Ojo: vuelve a aparecer lo que alguien haya borrado después de esa copia.");
    Ok(0)
}

fn invitar(rol: &str) -> Result<i32, String> {
    if !["administrador", "moderador", "auditor"].contains(&rol) {
        return Err("el rol debe ser administrador, moderador o auditor".into());
    }
    if config().llaves.is_none() {
        return Err(format!("las cuentas están desactivadas: {}", config().motivo_sin_llaves));
    }
    let db = abrir()?;
    let token = hex::encode(super::aleatorio::<32>());
    let t = ahora();
    db.con(|c| {
        crate::db::transaccion(c, |c| {
            c.execute(
                "INSERT INTO invitaciones_admin(hash, rol, creada, vence) VALUES (?1, ?2, ?3, ?4)",
                params![&super::sha256(token.as_bytes())[..], rol, t, t + 15 * 60],
            )?;
            auditoria::registrar(c, Entrada { actor: None, sesion: "consola", accion: "consola.invitacion", objetivo: None, detalle: json!({ "rol": rol }), origen: "consola" }, t)
        })
    })
    .map_err(|e| e.to_string())?;
    println!("Enlace para recibir el rol «{rol}» (un solo uso, vence en 15 minutos):");
    println!("{}/#cuenta/enrolar/{token}", config().origen);
    println!("Ábrelo con una cuenta que tenga passkey. No lo compartas por chats públicos.");
    Ok(0)
}

fn verificar() -> Result<i32, String> {
    let db = abrir()?;
    let v = db.con(auditoria::verificar).map_err(|e| e.to_string())?;
    println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
    Ok(if v.ok { 0 } else { 2 })
}

fn rotar() -> Result<i32, String> {
    let l = config().llaves.as_ref().ok_or("falta SOSPECHOSO_CLAVE_MAESTRA")?;
    let db = abrir()?;
    let n = db
        .con(|c| {
            crate::db::transaccion(c, |c| -> rusqlite::Result<usize> {
                let filas: Vec<(i64, i64, Vec<u8>, String)> = c
                    .prepare("SELECT id, cuenta_id, cifrado, clave_id FROM cuenta_totp WHERE clave_id != ?1")?
                    .query_map([l.activa()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                    .collect::<rusqlite::Result<_>>()?;
                let mut n = 0;
                for (id, cuenta, blob, kid) in filas {
                    let aad = format!("sospechoso/totp/{cuenta}").into_bytes();
                    let Some(s) = l.descifrar(&kid, "totp", &aad, &blob) else {
                        eprintln!("aviso: el TOTP {id} no se pudo descifrar con la clave {kid} (¿falta en la lista?)");
                        continue;
                    };
                    let (nuevo_id, nuevo) = l.cifrar("totp", &aad, &s);
                    c.execute("UPDATE cuenta_totp SET cifrado = ?2, clave_id = ?3 WHERE id = ?1", params![id, nuevo, nuevo_id])?;
                    n += 1;
                }
                auditoria::registrar(c, Entrada { actor: None, sesion: "consola", accion: "consola.rotar_clave", objetivo: None, detalle: json!({ "totp": n, "activa": l.activa() }), origen: "consola" }, ahora())?;
                Ok(n)
            })
        })
        .map_err(|e| e.to_string())?;
    println!("Listo: {n} secretos TOTP cifrados con la clave {}.", l.activa());
    println!("Los códigos de recuperación y sellos viejos siguen necesitando las claves anteriores en la lista.");
    Ok(0)
}
