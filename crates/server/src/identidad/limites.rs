//! Freno a la fuerza bruta.
//!
//! - Por origen (prefijo de IP), en memoria: cubetas de fichas.
//! - Por cuenta, en la base (sobrevive a reinicios): 5 intentos libres y luego
//!   una espera que se duplica hasta 15 minutos. Tras 100 fallos seguidos se
//!   cierra la entrada con contraseña desde aparatos desconocidos (NIST 800-63B
//!   pide no más de 100) hasta entrar con passkey o desde un teléfono ligado.
//! - Para que nadie bloquee una cuenta ajena a voluntad, el contador va por
//!   cuenta y por aparato: los teléfonos ya ligados a la cuenta tienen su propio
//!   contador (patrón «device cookie» de OWASP) y las passkeys no se frenan por
//!   fallos de contraseña.
//! - Un usuario que no existe usa la misma regla con una clave sintética: la
//!   respuesta no revela si la cuenta existe.

use rusqlite::{Connection, OptionalExtension, params};
use sospechoso_core::limitador::{Cubeta, Limitador};
use std::sync::Mutex;

pub const LIBRES: i64 = 5;
pub const TOPE: i64 = 900;
pub const MAX_SEGUIDOS: i64 = 100;
/// Espera que se muestra cuando se llegó al máximo desde aparatos desconocidos.
pub const BLOQUEO: i64 = 24 * 3600;

pub fn espera_de(fallos: i64) -> i64 {
    if fallos < LIBRES { 0 } else { (1i64 << (fallos - LIBRES + 1).min(12)).min(TOPE) }
}

pub fn espera_txt(seg: i64) -> String {
    match seg {
        s if s < 60 => format!("{} segundos", s.max(1)),
        s if s < 3600 => {
            let m = (s + 59) / 60;
            if m == 1 { "1 minuto".into() } else { format!("{m} minutos") }
        }
        s => format!("{} horas", (s + 3599) / 3600),
    }
}

/// Clave del contador. `quien`: "c:<id>" o "u:<usuario normalizado>"; `aparato`: teléfono ligado a la cuenta.
pub fn clave(tipo: &str, quien: &str, aparato: Option<i64>) -> Vec<u8> {
    let a = aparato.map(|d| format!("d{d}")).unwrap_or_else(|| "x".into());
    super::sha256(format!("{tipo}|{quien}|{a}").as_bytes()).to_vec()
}

/// Segundos que faltan para poder intentar de nuevo (0: puede).
pub fn espera(c: &Connection, clave: &[u8], ahora: i64, desconocido: bool) -> rusqlite::Result<i64> {
    Ok(espera_con(leer(c, clave)?, ahora, desconocido))
}

fn leer(c: &Connection, clave: &[u8]) -> rusqlite::Result<Option<(i64, i64)>> {
    c.query_row("SELECT fallos, ultimo FROM identidad_intentos WHERE clave = ?1", [clave], |r| Ok((r.get(0)?, r.get(1)?))).optional()
}

fn espera_con(fila: Option<(i64, i64)>, ahora: i64, desconocido: bool) -> i64 {
    match fila {
        None => 0,
        Some((f, _)) if desconocido && f >= MAX_SEGUIDOS => BLOQUEO,
        Some((f, u)) => (u + espera_de(f) - ahora).max(0),
    }
}

pub fn fallo(c: &Connection, clave: &[u8], ahora: i64) -> rusqlite::Result<i64> {
    c.query_row(
        "INSERT INTO identidad_intentos(clave, fallos, ultimo) VALUES (?1, 1, ?2)
         ON CONFLICT(clave) DO UPDATE SET fallos = fallos + 1, ultimo = ?2 RETURNING fallos",
        params![clave, ahora],
        |r| r.get(0),
    )
}

/// Cuenta el intento ANTES de verificarlo y devuelve los segundos de espera
/// (0: puede seguir). Si se leyera la espera primero y se anotara el fallo
/// después, muchas peticiones a la vez pasarían todas con el mismo contador.
/// Quien acierta llama a [exito], que lo borra.
pub fn reservar(c: &Connection, clave: &[u8], ahora: i64, desconocido: bool) -> rusqlite::Result<i64> {
    for _ in 0..64 {
        // Una sola lectura: la espera y la comparación usan el mismo contador.
        let fila = leer(c, clave)?;
        let falta = espera_con(fila, ahora, desconocido);
        if falta > 0 {
            return Ok(falta);
        }
        let leidos = fila.map_or(0, |(f, _)| f);
        // Otra conexión ganó la carrera si `fallos` ya cambió: se vuelve a leer.
        let n = c.execute(
            "INSERT INTO identidad_intentos(clave, fallos, ultimo) VALUES (?1, 1, ?2)
             ON CONFLICT(clave) DO UPDATE SET fallos = fallos + 1, ultimo = ?2 WHERE fallos = ?3",
            params![clave, ahora, leidos],
        )?;
        if n == 1 {
            return Ok(0);
        }
    }
    Ok(1)
}

pub fn exito(c: &Connection, clave: &[u8]) -> rusqlite::Result<()> {
    c.execute("DELETE FROM identidad_intentos WHERE clave = ?1", [clave]).map(|_| ())
}

/// Entrada con passkey o desde un teléfono ligado: también libera la de aparatos desconocidos.
pub fn liberar_cuenta(c: &Connection, cuenta: i64) -> rusqlite::Result<()> {
    exito(c, &clave("clave", &format!("c:{cuenta}"), None))?;
    exito(c, &clave("factor", &format!("c:{cuenta}"), None))
}

pub struct PorOrigen {
    pub entrar: Mutex<Limitador<String>>,
    pub crear: Mutex<Limitador<String>>,
}

impl PorOrigen {
    pub fn nuevo() -> PorOrigen {
        PorOrigen {
            entrar: Mutex::new(Limitador::new(Cubeta { capacidad: 30.0, por_segundo: 1.0 / 20.0 })),
            crear: Mutex::new(Limitador::new(Cubeta { capacidad: 5.0, por_segundo: 1.0 / 720.0 })),
        }
    }

    pub fn permitir(l: &Mutex<Limitador<String>>, origen: &str) -> Result<(), super::Falla> {
        let t = crate::estado::ahora_f();
        let mut l = l.lock().unwrap_or_else(|e| e.into_inner());
        l.limpiar(t, 3600.0);
        let ok = l.permitir(origen.to_string(), t);
        if ok { Ok(()) } else { Err(super::Falla::frenado(60)) }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn base() -> Connection {
        let c = Connection::open_in_memory().unwrap();
        c.execute_batch("CREATE TABLE identidad_intentos(clave BLOB PRIMARY KEY, fallos INTEGER NOT NULL, ultimo INTEGER NOT NULL);").unwrap();
        c
    }

    #[test]
    fn espera_creciente_con_tope() {
        assert_eq!((0..5).map(espera_de).collect::<Vec<_>>(), vec![0; 5]);
        assert_eq!(espera_de(5), 2);
        assert_eq!(espera_de(6), 4);
        assert_eq!(espera_de(9), 32);
        assert_eq!(espera_de(30), TOPE);
    }

    #[test]
    fn reservar_no_deja_pasar_de_mas_en_paralelo() {
        let ruta = std::env::temp_dir().join(format!("sosp-freno-{}-{}.db", std::process::id(), hex::encode(crate::identidad::aleatorio::<8>())));
        let abrir = || {
            let c = Connection::open(&ruta).unwrap();
            c.busy_timeout(std::time::Duration::from_secs(10)).unwrap();
            c
        };
        let c = abrir();
        c.execute_batch("PRAGMA journal_mode=WAL; CREATE TABLE identidad_intentos(clave BLOB PRIMARY KEY, fallos INTEGER NOT NULL, ultimo INTEGER NOT NULL);").unwrap();
        let k = clave("clave", "c:1", None);
        let pasaron: usize = std::thread::scope(|s| {
            let hilos: Vec<_> = (0..24)
                .map(|_| {
                    s.spawn(|| {
                        let c = abrir();
                        (reservar(&c, &k, 1000, true).unwrap() == 0) as usize
                    })
                })
                .collect();
            hilos.into_iter().map(|h| h.join().unwrap()).sum()
        });
        assert_eq!(pasaron as i64, LIBRES);
        exito(&c, &k).unwrap();
        assert_eq!(reservar(&c, &k, 1000, true).unwrap(), 0);
        drop(c);
        for sufijo in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{sufijo}", ruta.display()));
        }
    }

    #[test]
    fn contador_por_aparato_no_bloquea_al_dueno() {
        let c = base();
        let ajeno = clave("clave", "c:7", None);
        let propio = clave("clave", "c:7", Some(3));
        for i in 0..MAX_SEGUIDOS {
            fallo(&c, &ajeno, 1000 + i).unwrap();
        }
        assert_eq!(espera(&c, &ajeno, 10_000_000, true).unwrap(), BLOQUEO);
        // El teléfono ligado de la dueña no se ve afectado.
        assert_eq!(espera(&c, &propio, 10_000_000, false).unwrap(), 0);
        liberar_cuenta(&c, 7).unwrap();
        assert_eq!(espera(&c, &ajeno, 10_000_000, true).unwrap(), 0);
    }
}
