//! Respaldos de la base: copia consistente, siempre cifrada.
//!
//! - A mano: sospechoso-server admin respaldar <archivo> y admin restaurar <archivo> <base nueva>.
//! - Solos: con SOSPECHOSO_RESPALDOS=/carpeta se hace uno al día y se guardan
//!   los últimos SOSPECHOSO_RESPALDOS_CANTIDAD (7 por defecto).
//!
//! Se cifran con una subclave de la clave maestra (XChaCha20-Poly1305). Sin esa
//! clave no hay respaldo ni forma de abrirlo: nunca se escribe uno en claro. La
//! copia intermedia vive un momento junto al destino, con permisos 0600, y se borra.
//!
//! Formato: firma, largo e id de la clave, 16 bytes al azar, y trozos de hasta
//! 1 MiB precedidos por su largo. Cada trozo va atado al encabezado, a su lugar
//! y a si es el último: cortar, repetir o reordenar el archivo se nota.

use crate::db::Db;
use crate::estado::ahora;
use crate::identidad::auditoria::{self, Entrada};
use crate::identidad::config::{Llaves, config};
use rusqlite::{Connection, OpenFlags};
use serde_json::json;
use std::fs::{self, File, OpenOptions};
use std::io::{BufReader, BufWriter, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use zeroize::Zeroizing;

const FIRMA: &[u8; 8] = b"SOSPRES1";
const TROZO: usize = 1024 * 1024;
const PROPOSITO: &str = "respaldo";
const DIA: u64 = 86_400;
const PREFIJO: &str = "respaldo-";
const EXTENSION: &str = ".sosp";

/// Borra el archivo al salir, pase lo que pase.
struct Temporal(PathBuf);

impl Drop for Temporal {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn junto_a(destino: &Path, sufijo: &str) -> PathBuf {
    let mut n = destino.as_os_str().to_owned();
    n.push(sufijo);
    n.into()
}

/// Crea un archivo que no existía, solo para su dueño.
fn crear(ruta: &Path) -> Result<File, String> {
    OpenOptions::new().write(true).create_new(true).mode(0o600).open(ruta).map_err(|e| format!("no se pudo crear {}: {e}", ruta.display()))
}

fn aad(encabezado: &[u8], lugar: u64, ultimo: bool) -> Vec<u8> {
    let mut a = encabezado.to_vec();
    a.extend_from_slice(&lugar.to_be_bytes());
    a.push(ultimo as u8);
    a
}

/// Lee hasta llenar el trozo o llegar al final.
fn leer_trozo(r: &mut impl Read) -> std::io::Result<Zeroizing<Vec<u8>>> {
    let mut b = Zeroizing::new(Vec::with_capacity(TROZO));
    r.by_ref().take(TROZO as u64).read_to_end(&mut b)?;
    Ok(b)
}

fn cifrar(l: &Llaves, r: &mut impl Read, w: &mut impl Write) -> std::io::Result<()> {
    let id = l.activa().as_bytes();
    let mut enc = FIRMA.to_vec();
    enc.push(id.len() as u8);
    enc.extend_from_slice(id);
    enc.extend_from_slice(&crate::identidad::aleatorio::<16>());
    w.write_all(&enc)?;
    let mut actual = leer_trozo(r)?;
    let mut lugar = 0u64;
    loop {
        let siguiente = leer_trozo(r)?;
        let ultimo = siguiente.is_empty();
        let (_, blob) = l.cifrar(PROPOSITO, &aad(&enc, lugar, ultimo), &actual);
        w.write_all(&(blob.len() as u32).to_be_bytes())?;
        w.write_all(&blob)?;
        if ultimo {
            return w.flush();
        }
        actual = siguiente;
        lugar += 1;
    }
}

fn descifrar(l: &Llaves, r: &mut impl Read, w: &mut impl Write) -> Result<(), String> {
    let cortado = |_| "el respaldo está cortado o dañado".to_string();
    let mut firma = [0u8; 9];
    r.read_exact(&mut firma).map_err(cortado)?;
    if &firma[..8] != FIRMA || firma[8] == 0 || firma[8] > 8 {
        return Err("no es un respaldo de SOSpechoso".into());
    }
    let mut resto = vec![0u8; firma[8] as usize + 16];
    r.read_exact(&mut resto).map_err(cortado)?;
    let id = String::from_utf8(resto[..firma[8] as usize].to_vec()).map_err(|_| "no es un respaldo de SOSpechoso")?;
    if !l.ids().contains(&id.as_str()) {
        return Err(format!("se cifró con la clave {id}, que no está en SOSPECHOSO_CLAVE_MAESTRA"));
    }
    let enc = [&firma[..], &resto[..]].concat();
    let mut lugar = 0u64;
    loop {
        let mut largo = [0u8; 4];
        r.read_exact(&mut largo).map_err(cortado)?;
        let largo = u32::from_be_bytes(largo) as usize;
        if largo > TROZO + 40 {
            return Err("el respaldo está cortado o dañado".into());
        }
        let mut blob = vec![0u8; largo];
        r.read_exact(&mut blob).map_err(cortado)?;
        let (claro, ultimo) = match l.descifrar(&id, PROPOSITO, &aad(&enc, lugar, false), &blob) {
            Some(c) => (c, false),
            None => (l.descifrar(&id, PROPOSITO, &aad(&enc, lugar, true), &blob).ok_or("el respaldo está alterado o la clave no es la misma")?, true),
        };
        w.write_all(&claro).map_err(|e| e.to_string())?;
        if ultimo {
            let mut sobra = [0u8; 1];
            return match r.read(&mut sobra) {
                Ok(0) => w.flush().map_err(|e| e.to_string()),
                _ => Err("el respaldo tiene datos de más al final".into()),
            };
        }
        lugar += 1;
    }
}

/// Copia cifrada de la base en destino. No pisa un archivo que ya exista.
pub fn respaldar(db: &Db, l: &Llaves, destino: &Path) -> Result<u64, String> {
    if destino.exists() {
        return Err(format!("{} ya existe", destino.display()));
    }
    let claro = junto_a(destino, ".claro");
    let _ = fs::remove_file(&claro);
    crear(&claro)?;
    let _borrar_claro = Temporal(claro.clone());
    let ruta = claro.to_str().ok_or("la ruta debe ser UTF-8")?;
    db.con(|c| c.execute("VACUUM INTO ?1", [ruta])).map_err(|e| format!("no se pudo copiar la base: {e}"))?;

    let parcial = junto_a(destino, ".parcial");
    let _ = fs::remove_file(&parcial);
    let salida = crear(&parcial)?;
    let _borrar_parcial = Temporal(parcial.clone());
    let mut w = BufWriter::new(salida);
    let mut r = BufReader::new(File::open(&claro).map_err(|e| e.to_string())?);
    cifrar(l, &mut r, &mut w).map_err(|e| format!("no se pudo escribir el respaldo: {e}"))?;
    w.get_ref().sync_all().map_err(|e| e.to_string())?;
    fs::rename(&parcial, destino).map_err(|e| e.to_string())?;
    fs::metadata(destino).map(|m| m.len()).map_err(|e| e.to_string())
}

/// Deja el respaldo como una base nueva. Nunca pisa una que ya exista.
/// Las sesiones, invitaciones y tickets del respaldo se anulan: todos vuelven a entrar.
pub fn restaurar(l: &Llaves, origen: &Path, destino: &Path) -> Result<(), String> {
    for sufijo in ["", "-wal", "-shm"] {
        let r = junto_a(destino, sufijo);
        if r.exists() {
            return Err(format!("{} ya existe: muévelo antes de restaurar", r.display()));
        }
    }
    let parcial = junto_a(destino, ".parcial");
    let _ = fs::remove_file(&parcial);
    let mut w = BufWriter::new(crear(&parcial)?);
    let _borrar = Temporal(parcial.clone());
    let mut r = BufReader::new(File::open(origen).map_err(|e| format!("no se pudo leer {}: {e}", origen.display()))?);
    descifrar(l, &mut r, &mut w)?;
    w.get_ref().sync_all().map_err(|e| e.to_string())?;
    drop(w);
    let bien: String = Connection::open_with_flags(&parcial, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .and_then(|c| c.query_row("PRAGMA integrity_check", [], |r| r.get(0)))
        .map_err(|e| format!("la base restaurada no se puede leer: {e}"))?;
    if bien != "ok" {
        return Err(format!("la base restaurada está dañada: {bien}"));
    }
    fs::rename(&parcial, destino).map_err(|e| e.to_string())?;
    let db = Db::abrir(destino.to_str().ok_or("la ruta debe ser UTF-8")?).map_err(|e| e.to_string())?;
    db.con(|c| {
        crate::db::transaccion(c, |c| {
            c.execute_batch("DELETE FROM sesiones; DELETE FROM invitaciones_admin; DELETE FROM grupo_tickets;")?;
            anotar(c, "consola.restaurar")
        })
    })
    .map_err(|e: rusqlite::Error| e.to_string())
}

pub fn anotar(c: &Connection, accion: &str) -> rusqlite::Result<()> {
    auditoria::registrar(c, Entrada { actor: None, sesion: "consola", accion, objetivo: None, detalle: json!({}), origen: "consola" }, ahora())?;
    Ok(())
}

/// Los respaldos de la carpeta, del más nuevo al más viejo (el nombre lleva la fecha).
fn existentes(carpeta: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut v: Vec<PathBuf> = fs::read_dir(carpeta)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(PREFIJO) && n.ends_with(EXTENSION)))
        .collect();
    v.sort_unstable_by(|a, b| b.cmp(a));
    Ok(v)
}

/// Hace el respaldo del día si toca y borra los que sobran. Devuelve el nuevo.
pub fn del_dia(db: &Db, l: &Llaves, carpeta: &Path, guardar: usize, t: i64) -> Result<Option<PathBuf>, String> {
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new().recursive(true).mode(0o700).create(carpeta).map_err(|e| format!("no se pudo crear {}: {e}", carpeta.display()))?;
    let nombre = |t: i64| -> Result<PathBuf, String> {
        let f = jiff::Timestamp::from_second(t).map_err(|e| e.to_string())?.strftime("%Y%m%dT%H%M%SZ");
        Ok(carpeta.join(format!("{PREFIJO}{f}{EXTENSION}")))
    };
    // Un nombre del último día ya cubre hoy.
    let limite = nombre(t - DIA as i64)?;
    if existentes(carpeta).map_err(|e| e.to_string())?.first().is_some_and(|p| *p > limite) {
        return Ok(None);
    }
    // Restos de un corte a medias: la copia en claro no se puede quedar ahí.
    for p in fs::read_dir(carpeta).map_err(|e| e.to_string())?.filter_map(|e| e.ok().map(|e| e.path())) {
        if p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(PREFIJO) && (n.ends_with(".claro") || n.ends_with(".parcial"))) {
            let _ = fs::remove_file(p);
        }
    }
    let nuevo = nombre(t)?;
    respaldar(db, l, &nuevo)?;
    for viejo in existentes(carpeta).map_err(|e| e.to_string())?.into_iter().skip(guardar.max(1)) {
        let _ = fs::remove_file(viejo);
    }
    Ok(Some(nuevo))
}

/// Respaldo diario, solo si está configurada la carpeta.
pub fn lanzar(db: &Db) {
    let Some(carpeta) = std::env::var("SOSPECHOSO_RESPALDOS").ok().filter(|c| !c.trim().is_empty()).map(PathBuf::from) else {
        tracing::warn!("sin respaldos automáticos: define SOSPECHOSO_RESPALDOS=/carpeta");
        return;
    };
    if config().llaves.is_none() {
        tracing::error!("sin respaldos: van siempre cifrados y falta SOSPECHOSO_CLAVE_MAESTRA");
        return;
    }
    let guardar = std::env::var("SOSPECHOSO_RESPALDOS_CANTIDAD").ok().and_then(|n| n.trim().parse().ok()).unwrap_or(7);
    let db = db.clone();
    tokio::spawn(async move {
        // Cada hora: si uno falla, se reintenta a la hora siguiente.
        let mut cada = tokio::time::interval(std::time::Duration::from_secs(3600));
        loop {
            cada.tick().await;
            let (db, carpeta) = (db.clone(), carpeta.clone());
            let r = tokio::task::spawn_blocking(move || {
                let l = config().llaves.as_ref().ok_or("falta la clave maestra")?;
                del_dia(&db, l, &carpeta, guardar, ahora())
            })
            .await;
            match r {
                Ok(Ok(Some(p))) => tracing::info!("respaldo listo: {}", p.display()),
                Ok(Ok(None)) => {}
                Ok(Err(e)) => tracing::error!("respaldo fallido: {e}"),
                Err(e) => tracing::error!("respaldo fallido: {e}"),
            }
        }
    });
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::identidad::config::generar;
    use std::os::unix::fs::PermissionsExt;

    struct Carpeta(PathBuf);
    impl Carpeta {
        fn nueva() -> Carpeta {
            let p = std::env::temp_dir().join(format!("sosp-respaldo-{}", hex::encode(crate::identidad::aleatorio::<8>())));
            fs::create_dir(&p).unwrap();
            Carpeta(p)
        }
    }
    impl Drop for Carpeta {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn llaves() -> Llaves {
        Llaves::leer(&generar("k1")).unwrap()
    }

    #[test]
    fn ida_y_vuelta() {
        let d = Carpeta::nueva();
        let l = llaves();
        let db = Db::abrir(d.0.join("a.db").to_str().unwrap()).unwrap();
        let token = db.crear_dispositivo(ahora()).unwrap();
        // Más de un trozo, para probar la costura.
        db.con(|c| c.execute_batch("CREATE TABLE relleno(b BLOB); INSERT INTO relleno VALUES (randomblob(2500000));")).unwrap();
        let res = d.0.join("copia.sosp");
        respaldar(&db, &l, &res).unwrap();
        assert_eq!(fs::metadata(&res).unwrap().permissions().mode() & 0o777, 0o600);
        let crudo = fs::read(&res).unwrap();
        assert!(!crudo.windows(15).any(|v| v == b"SQLite format 3"), "va cifrado");
        assert!(respaldar(&db, &l, &res).is_err(), "no pisa");
        let quedan = fs::read_dir(&d.0).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().starts_with("copia.sosp.")).count();
        assert_eq!(quedan, 0, "no queda la copia en claro");

        let nueva = d.0.join("b.db");
        restaurar(&l, &res, &nueva).unwrap();
        assert_eq!(fs::metadata(&nueva).unwrap().permissions().mode() & 0o777, 0o600);
        let otra = Db::abrir(nueva.to_str().unwrap()).unwrap();
        let (n, largo): (i64, i64) = otra.con(|c| c.query_row("SELECT (SELECT count(*) FROM dispositivos), (SELECT length(b) FROM relleno)", [], |r| Ok((r.get(0)?, r.get(1)?)))).unwrap();
        assert_eq!((n, largo), (1, 2_500_000));
        assert!(!token.is_empty());
        assert!(restaurar(&l, &res, &nueva).is_err(), "no pisa una base");
    }

    #[test]
    fn nota_los_cambios() {
        let l = llaves();
        let claro: Vec<u8> = (0..TROZO * 2 + 10).map(|i| (i % 251) as u8).collect();
        let mut bueno = Vec::new();
        cifrar(&l, &mut &claro[..], &mut bueno).unwrap();
        let abrir = |l: &Llaves, b: &[u8]| {
            let mut s = Vec::new();
            descifrar(l, &mut &b[..], &mut s).map(|_| s)
        };
        assert!(abrir(&l, &bueno).unwrap() == claro);
        let enc = 8 + 1 + 2 + 16;
        let trozo = 4 + 24 + TROZO + 16;
        assert!(abrir(&l, &bueno[..enc + trozo * 2]).is_err(), "cortado justo entre trozos");
        assert!(abrir(&l, &[&bueno[..], b"x"].concat()).is_err(), "con datos de más");
        let cambiado = [&bueno[..enc], &bueno[enc + trozo..enc + 2 * trozo], &bueno[enc..enc + trozo], &bueno[enc + 2 * trozo..]].concat();
        assert!(abrir(&l, &cambiado).is_err(), "trozos en otro orden");
        let mut tocado = bueno.clone();
        tocado[enc + 100] ^= 1;
        assert!(abrir(&l, &tocado).is_err());
        assert!(abrir(&llaves(), &bueno).is_err(), "otra clave");
        assert!(abrir(&l, b"hola").is_err());
        // Vacío también vuelve igual.
        let mut vacio = Vec::new();
        cifrar(&l, &mut &b""[..], &mut vacio).unwrap();
        assert!(abrir(&l, &vacio).unwrap().is_empty());
    }

    #[test]
    fn uno_al_dia_y_rota() {
        let d = Carpeta::nueva();
        let l = llaves();
        let db = Db::en_memoria();
        let carpeta = d.0.join("res");
        let t = 1_800_000_000;
        assert!(del_dia(&db, &l, &carpeta, 2, t).unwrap().is_some());
        assert!(del_dia(&db, &l, &carpeta, 2, t + 3600).unwrap().is_none(), "ya hay uno de hoy");
        fs::write(carpeta.join("respaldo-x.sosp.claro"), b"resto").unwrap();
        fs::write(carpeta.join("ajeno.txt"), b"no es mio").unwrap();
        for dia in 1..4 {
            assert!(del_dia(&db, &l, &carpeta, 2, t + dia * DIA as i64 + 1).unwrap().is_some());
        }
        assert_eq!(existentes(&carpeta).unwrap().len(), 2);
        assert!(carpeta.join("ajeno.txt").exists());
        assert!(!carpeta.join("respaldo-x.sosp.claro").exists());
        assert_eq!(fs::metadata(&carpeta).unwrap().permissions().mode() & 0o777, 0o700);
    }
}
