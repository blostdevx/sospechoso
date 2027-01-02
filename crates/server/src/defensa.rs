//! Defensas contra bots y brigadas: lo que frena una cuenta falsa que el límite
//! por dispositivo no ve, porque crear otro dispositivo es gratis.
//!
//! - Sin cuenta se publica **un** aviso, una sola vez (api.rs). Para el siguiente
//!   hace falta una cuenta.
//! - Sin cuenta, o con una cuenta de menos de `ESTRENO_SEG`, se participa, pero
//!   entre todos suman como **uno** al avisar, confirmar, desmentir o denunciar.
//! - Cada cuenta con historia suma por separado, según su nivel (juego.rs).
//! - Si el servidor no tiene cuentas (falta la clave maestra) no se le puede pedir
//!   una a nadie: ahí decide la antigüedad del dispositivo.
//! - Desde una misma red cuentan a lo más `POR_RED` dispositivos por aviso.
//! - Quien vota sin estar cerca, o sin decir dónde está, pesa como recién llegado.
//! - El aviso de un recién llegado se publica siempre. Si hay ráfaga (en la zona,
//!   en la red o en todo el servidor) espera a otro vecino para sonar en los
//!   teléfonos: queda «retenido».
//! - Con demasiadas altas se pide una prueba de trabajo en vez de cerrar la puerta.
//!
//! Privacidad: la dirección IP no se guarda. Para comparar redes se guarda una
//! huella por aviso, hecha con una clave que vive en memoria y cambia en cada
//! arranque: no permite volver a la IP ni juntar lo de un aviso con lo de otro.

use crate::api::ErrorApi;
use crate::estado::{ahora, ahora_f};
use axum::extract::{Request, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use hmac::{Hmac, KeyInit, Mac};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use sospechoso_core::Punto;
use sospechoso_core::juego::Historial;
use sospechoso_core::limitador::{Cubeta, Limitador};
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// Antes de este plazo, una cuenta es recién llegada.
pub const ESTRENO_SEG: i64 = 24 * 3600;
/// Dispositivos de una misma red que cuentan por separado en un aviso. No es uno
/// porque una familia, o los celulares de una compañía, comparten dirección.
pub const POR_RED: i64 = 2;
/// Con menos que esto, quien se equivoca seguido pesa como recién llegado.
const REPUTACION_MINIMA: f64 = 0.7;
/// Hasta dónde se cree que alguien vio el hecho (la ubicación viene redondeada).
pub const CERCA_M: f64 = 3000.0;
/// Dos avisos del mismo teléfono más separados que esto, a esta velocidad, no calzan.
const SALTO_M: f64 = 50_000.0;
const SALTO_M_POR_SEG: f64 = 85.0;
/// El mismo texto largo repetido en una hora: a la tercera deja de sonar.
const REPETIDOS: u32 = 3;
const LARGO_REPETIDO: usize = 25;
const CELDA_ZONA_M: f64 = 1000.0;
/// Denuncias que mandan un aviso visible a la cola del operador, pesen o no.
pub const DENUNCIAS_A_COLA: i64 = 3;

const BITS: u32 = 16;
const BITS_ATAQUE: u32 = 18;
const VIGENCIA_RETO: i64 = 300;
const ATAQUE_AUTOMATICO_SEG: i64 = 900;
const IA_POR_DIA: u32 = 500;

/// Denuncias que pesan: cada vecino con historia vale una; todos los nuevos juntos, una.
pub const PESO_DENUNCIAS: &str =
    "(SELECT COALESCE(SUM(vale), 0) + MIN(1, COALESCE(SUM(1 - vale), 0)) FROM denuncias WHERE incidente_id = ?1)";

pub fn esquema(c: &Connection) -> rusqlite::Result<()> {
    for (tabla, columna, tipo) in [
        ("reportes", "vale", "INTEGER NOT NULL DEFAULT 1"),
        ("reportes", "red", "TEXT"),
        ("votos", "vale", "INTEGER NOT NULL DEFAULT 1"),
        ("votos", "red", "TEXT"),
        ("denuncias", "vale", "INTEGER NOT NULL DEFAULT 1"),
        ("denuncias", "red", "TEXT"),
        ("feria_reportes", "vale", "INTEGER NOT NULL DEFAULT 1"),
        ("incidentes", "retenido", "INTEGER NOT NULL DEFAULT 0"),
        ("incidentes", "favor", "REAL NOT NULL DEFAULT 0"),
        ("incidentes", "contra", "REAL NOT NULL DEFAULT 0"),
        ("votos", "peso", "REAL NOT NULL DEFAULT 1"),
        ("dispositivos", "avisos", "INTEGER NOT NULL DEFAULT 0"),
        // Con qué cuenta participó: desligar el teléfono no da otro voto.
        ("reportes", "cuenta_id", "INTEGER REFERENCES cuentas(id) ON DELETE SET NULL"),
        ("votos", "cuenta_id", "INTEGER REFERENCES cuentas(id) ON DELETE SET NULL"),
        ("denuncias", "cuenta_id", "INTEGER REFERENCES cuentas(id) ON DELETE SET NULL"),
        // Lo que dejaron en la cuenta los teléfonos que ya no están ligados.
        ("cuentas", "puntos", "INTEGER NOT NULL DEFAULT 0"),
        ("cuentas", "historial", "TEXT NOT NULL DEFAULT '{}'"),
        ("incidentes", "firmes_favor", "INTEGER NOT NULL DEFAULT 0"),
        ("incidentes", "firmes_contra", "INTEGER NOT NULL DEFAULT 0"),
    ] {
        let hay: i64 = c.query_row("SELECT COUNT(*) FROM pragma_table_info(?1) WHERE name = ?2", [tabla, columna], |r| r.get(0))?;
        if hay == 0 {
            c.execute_batch(&format!("ALTER TABLE {tabla} ADD COLUMN {columna} {tipo}"))?;
            // Una base anterior ya tiene votos contados: parten pesando uno cada uno.
            match columna {
                "favor" => c.execute_batch("UPDATE incidentes SET favor = confirmaciones")?,
                "contra" => c.execute_batch("UPDATE incidentes SET contra = desmentidos")?,
                "firmes_favor" => c.execute_batch("UPDATE incidentes SET firmes_favor = reporteros + confirmaciones")?,
                "firmes_contra" => c.execute_batch("UPDATE incidentes SET firmes_contra = desmentidos")?,
                _ => {}
            }
        }
    }
    Ok(())
}

// ---------- cuánto pesa cada quien ----------

/// La red desde la que llega una petición. No se imprime ni se guarda tal cual.
#[derive(Clone, Default)]
pub struct Red {
    clave: [u8; 32],
    ip: Option<IpAddr>,
}

impl Red {
    /// Huella de la red en un aviso puntual (distinta en cada aviso).
    pub fn huella(&self, incidente: i64) -> Option<String> {
        let ip = self.ip?;
        let mut h = Sha256::new();
        h.update(self.clave);
        h.update(incidente.to_be_bytes());
        h.update(ip.to_string().as_bytes());
        Some(hex::encode(&h.finalize()[..8]))
    }
}

/// ¿Este servidor tiene cuentas? Sin clave maestra están apagadas.
pub fn con_cuentas() -> bool {
    cuentas_para(false)
}

/// ¿Se puede crear una cuenta desde aquí? La app de Android no entra con Google.
/// Si no se puede, el tope de un aviso dejaría al vecino sin salida.
pub fn cuentas_para(app: bool) -> bool {
    let c = crate::identidad::config::config();
    c.llaves.is_some() && ((c.google.is_some() && !app) || c.correo.is_some() || c.registro_clave)
}

/// Lo que se sabe de quien participa. Con cuenta, junta todos sus teléfonos.
pub struct Quien {
    pub cuenta: Option<i64>,
    /// Desde cuándo tiene historia: la cuenta activa o, sin ella, el dispositivo.
    pub desde: i64,
    pub puntos: i64,
    pub historial: Historial,
}

pub fn quien(c: &Connection, dispositivo: i64) -> rusqlite::Result<Quien> {
    let (creado, puntos, historial): (i64, i64, String) = c
        .prepare_cached("SELECT creado, puntos, historial FROM dispositivos WHERE id = ?1")?
        .query_row([dispositivo], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let mut q = Quien { cuenta: None, desde: creado, puntos, historial: serde_json::from_str(&historial).unwrap_or_default() };
    let Some(cuenta) = crate::identidad::cuenta_de_dispositivo(c, dispositivo)? else { return Ok(q) };
    q.cuenta = Some(cuenta);
    let (desde, puntos, historial): (i64, i64, String) = c
        .prepare_cached("SELECT COALESCE(activada, creada), puntos, historial FROM cuentas WHERE id = ?1")?
        .query_row([cuenta], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    q.desde = desde;
    q.puntos += puntos;
    q.historial.sumar(&serde_json::from_str(&historial).unwrap_or_default());
    let mut st = c.prepare_cached(
        "SELECT d.puntos, d.historial FROM cuenta_dispositivos v JOIN dispositivos d ON d.id = v.dispositivo_id
         WHERE v.cuenta_id = ?1 AND d.id <> ?2",
    )?;
    for otro in st.query_map([cuenta, dispositivo], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
        let (puntos, historial) = otro?;
        q.puntos += puntos;
        q.historial.sumar(&serde_json::from_str(&historial).unwrap_or_default());
    }
    Ok(q)
}

/// Deja en la cuenta los puntos y el historial de un teléfono que se va de ella:
/// ni se pierde lo ganado ni se borran los errores.
pub fn consolidar(c: &Connection, cuenta: i64, dispositivo: i64) -> rusqlite::Result<()> {
    let leer = |tabla: &str, id: i64| -> rusqlite::Result<(i64, Historial)> {
        c.query_row(&format!("SELECT puntos, historial FROM {tabla} WHERE id = ?1"), [id], |r| {
            Ok((r.get(0)?, serde_json::from_str(&r.get::<_, String>(1)?).unwrap_or_default()))
        })
    };
    let (puntos, mut h) = leer("cuentas", cuenta)?;
    let (mas, otro) = leer("dispositivos", dispositivo)?;
    h.sumar(&otro);
    c.execute(
        "UPDATE cuentas SET puntos = ?2, historial = ?3 WHERE id = ?1",
        params![cuenta, puntos + mas, serde_json::to_string(&h).unwrap_or_else(|_| "{}".into())],
    )?;
    c.execute("UPDATE dispositivos SET puntos = 0, historial = '{}' WHERE id = ?1", [dispositivo])?;
    Ok(())
}

/// Sin cuenta, sin antigüedad o con muchos errores: participa, pero no decide.
pub fn recien_llegado(c: &Connection, dispositivo: i64, t: i64) -> rusqlite::Result<bool> {
    let Some(q) = quien(c, dispositivo).optional()? else { return Ok(true) };
    Ok((con_cuentas() && q.cuenta.is_none()) || t - q.desde < ESTRENO_SEG || q.historial.reputacion() < REPUTACION_MINIMA)
}

/// Cuánto suma quien avisa o vota: por su nivel si ya tiene peso propio; si no, a lo más uno.
pub fn peso(c: &Connection, dispositivo: i64, t: i64) -> rusqlite::Result<f64> {
    let q = quien(c, dispositivo)?;
    if recien_llegado(c, dispositivo, t)? {
        return Ok(q.historial.reputacion().min(1.0));
    }
    let puntos = if q.cuenta.is_some() { q.puntos } else { 0 };
    Ok(sospechoso_core::juego::peso(puntos, &q.historial))
}

/// ¿Cuenta por sí solo en este aviso? Mira antigüedad, historial, cuántos de su
/// misma red ya opinaron y si otro teléfono de su misma cuenta ya lo hizo.
pub fn vale(c: &Connection, dispositivo: i64, incidente: i64, red: Option<&str>, t: i64) -> rusqlite::Result<bool> {
    if recien_llegado(c, dispositivo, t)? {
        return Ok(false);
    }
    const OTROS: &str = "SELECT dispositivo_id, red, vale, cuenta_id FROM reportes WHERE incidente_id = ?1
        UNION SELECT dispositivo_id, red, vale, cuenta_id FROM votos WHERE incidente_id = ?1
        UNION SELECT dispositivo_id, red, vale, cuenta_id FROM denuncias WHERE incidente_id = ?1";
    if let Some(red) = red {
        let n: i64 = c
            .prepare_cached(&format!("SELECT COUNT(DISTINCT dispositivo_id) FROM ({OTROS}) WHERE red = ?2 AND vale = 1 AND dispositivo_id <> ?3"))?
            .query_row(params![incidente, red, dispositivo], |r| r.get(0))?;
        if n >= POR_RED {
            return Ok(false);
        }
    }
    let misma_cuenta: i64 = c
        .prepare_cached(&format!(
            // La cuenta con que participó o la que tiene ahora: desligar no da otro voto.
            "SELECT COUNT(*) FROM ({OTROS}) o LEFT JOIN cuenta_dispositivos a ON a.dispositivo_id = o.dispositivo_id
             JOIN cuenta_dispositivos b ON b.dispositivo_id = ?2 AND b.cuenta_id IN (o.cuenta_id, a.cuenta_id) WHERE o.dispositivo_id <> ?2"
        ))?
        .query_row(params![incidente, dispositivo], |r| r.get(0))?;
    Ok(misma_cuenta == 0)
}

/// Un teléfono no avisa en dos ciudades a la vez.
pub fn salto_imposible(c: &Connection, dispositivo: i64, punto: &Punto, t: i64) -> rusqlite::Result<bool> {
    let previo: Option<(f64, f64, i64)> = c
        .prepare_cached(
            "SELECT i.lat, i.lon, r.creado FROM reportes r JOIN incidentes i ON i.id = r.incidente_id
             WHERE r.dispositivo_id = ?1 AND r.creado > ?2 ORDER BY r.id DESC LIMIT 1",
        )?
        .query_row(params![dispositivo, t - 6 * 3600], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
        .optional()?;
    Ok(previo.is_some_and(|(lat, lon, antes)| {
        let d = Punto { lat, lon }.distancia_m(punto);
        d > SALTO_M && d / (t - antes).max(1) as f64 > SALTO_M_POR_SEG
    }))
}

// ---------- estado en memoria ----------

struct Memoria {
    zona: Limitador<(i64, i64)>,
    zona_nuevos: Limitador<(i64, i64)>,
    red_nuevos: Limitador<IpAddr>,
    red_sin_cuenta: Limitador<IpAddr>,
    red_urgente: Limitador<IpAddr>,
    todos_nuevos: Limitador<()>,
    altas_red: Limitador<IpAddr>,
    altas_todas: Limitador<()>,
    api: Limitador<IpAddr>,
    ia_red: Limitador<IpAddr>,
    ia_dia: (i64, u32),
    /// Huella del texto -> (primera vez, cuántas).
    textos: HashMap<[u8; 8], (i64, u32)>,
    /// Retos ya canjeados -> cuándo vencen.
    retos: HashMap<String, i64>,
}

pub struct Defensa {
    clave: [u8; 32],
    ia_max: u32,
    /// Encendido a mano por el operador, hasta esta hora.
    manual: AtomicI64,
    /// Encendido solo por exceso de altas: únicamente pide la prueba de trabajo.
    automatico: AtomicI64,
    memoria: Mutex<Memoria>,
}

fn cubeta(capacidad: f64, cada_seg: f64) -> Cubeta {
    Cubeta { capacidad, por_segundo: 1.0 / cada_seg }
}

/// Solo una dirección pública dice algo de quien llama. Una interna es la del
/// proxy sin configurar, y ahí todos los vecinos se verían como uno.
fn publica(ip: Option<IpAddr>) -> Option<IpAddr> {
    ip.filter(|ip| match ip.to_canonical() {
        IpAddr::V4(a) => !(a.is_loopback() || a.is_private() || a.is_link_local() || a.is_unspecified()),
        IpAddr::V6(a) => !(a.is_loopback() || a.is_unspecified() || a.is_unique_local() || a.is_unicast_link_local()),
    })
}

fn normal(texto: &str) -> String {
    texto.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect()
}

/// Bits en cero al comienzo de SHA-256("reto.solucion").
fn ceros(reto: &str, solucion: &str) -> u32 {
    let h = Sha256::digest(format!("{reto}.{solucion}").as_bytes());
    let mut n = 0;
    for b in h.iter() {
        n += b.leading_zeros();
        if *b != 0 {
            break;
        }
    }
    n
}

/// Lo que puede hacer un aviso sin cuenta según cuántos van desde su red.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cupo {
    Libre,
    /// Se publica, pero espera a otro vecino antes de sonar.
    Callado,
    Lleno,
}

/// Qué se sabe de un aviso antes de publicarlo.
pub struct Contexto<'a> {
    pub nuevo_vecino: bool,
    pub salto: bool,
    pub punto: &'a Punto,
    pub ip: Option<IpAddr>,
    pub texto: &'a str,
}

impl Defensa {
    /// SOSPECHOSO_IA_DIA cambia cuántos textos al día van a la IA (0: ninguno).
    pub fn desde_entorno() -> Defensa {
        Defensa::nueva(std::env::var("SOSPECHOSO_IA_DIA").ok().and_then(|v| v.trim().parse().ok()).unwrap_or(IA_POR_DIA))
    }

    pub fn nueva(ia_max: u32) -> Defensa {
        let mut clave = [0u8; 32];
        rand::fill(&mut clave);
        Defensa {
            clave,
            ia_max,
            manual: AtomicI64::new(0),
            automatico: AtomicI64::new(0),
            memoria: Mutex::new(Memoria {
                zona: Limitador::new(cubeta(10.0, 360.0)),
                zona_nuevos: Limitador::new(cubeta(2.0, 1800.0)),
                red_nuevos: Limitador::new(cubeta(3.0, 1200.0)),
                red_sin_cuenta: Limitador::new(cubeta(10.0, 600.0)),
                red_urgente: Limitador::new(cubeta(20.0, 180.0)),
                todos_nuevos: Limitador::new(cubeta(40.0, 60.0)),
                altas_red: Limitador::new(cubeta(60.0, 30.0)),
                altas_todas: Limitador::new(cubeta(300.0, 2.0)),
                api: Limitador::new(Cubeta { capacidad: 600.0, por_segundo: 20.0 }),
                ia_red: Limitador::new(cubeta(30.0, 60.0)),
                ia_dia: (0, 0),
                textos: HashMap::new(),
                retos: HashMap::new(),
            }),
        }
    }

    fn memoria(&self) -> MutexGuard<'_, Memoria> {
        self.memoria.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn red(&self, ip: Option<IpAddr>) -> Red {
        Red { clave: self.clave, ip: publica(ip) }
    }

    /// Hasta cuándo rige el modo ataque que encendió el operador (0: apagado).
    pub fn manual_hasta(&self) -> i64 {
        let h = self.manual.load(Ordering::Relaxed);
        if h > ahora() { h } else { 0 }
    }

    pub fn automatico_hasta(&self) -> i64 {
        let h = self.automatico.load(Ordering::Relaxed);
        if h > ahora() { h } else { 0 }
    }

    pub fn fijar_manual(&self, hasta: i64) {
        self.manual.store(hasta, Ordering::Relaxed);
    }

    /// ¿El aviso espera a otro vecino antes de sonar en los teléfonos? Se publica igual.
    pub fn retener(&self, x: &Contexto) -> bool {
        let (t, tf) = (ahora(), ahora_f());
        let celda = x.punto.celda(CELDA_ZONA_M);
        let repetido = self.repetido(x.texto, t);
        let mut m = self.memoria();
        let mut retener = x.salto || repetido || !m.zona.permitir(celda, tf);
        if x.nuevo_vecino {
            // Se consultan los tres: una ráfaga gasta todos sus cupos, no solo el primero.
            let zona = m.zona_nuevos.permitir(celda, tf);
            let red = publica(x.ip).is_none_or(|ip| m.red_nuevos.permitir(ip, tf));
            let todos = m.todos_nuevos.permitir((), tf);
            retener |= !(zona && red && todos);
        }
        drop(m);
        retener || (x.nuevo_vecino && self.manual_hasta() > 0)
    }

    /// Avisos sin cuenta desde una misma red: diez seguidos y después uno cada 10
    /// minutos. Borrar la app para estrenar otro teléfono no salta este freno. Las
    /// redes móviles juntan a mucha gente en una dirección: pasado el freno, lo
    /// urgente igual se publica (con un tope más alto), pero sin sonar.
    pub fn sin_cuenta(&self, ip: Option<IpAddr>, urgente: bool) -> Cupo {
        let Some(ip) = publica(ip) else { return Cupo::Libre };
        let (mut m, t) = (self.memoria(), ahora_f());
        if m.red_sin_cuenta.permitir(ip, t) {
            Cupo::Libre
        } else if urgente && m.red_urgente.permitir(ip, t) {
            Cupo::Callado
        } else {
            Cupo::Lleno
        }
    }

    fn repetido(&self, texto: &str, t: i64) -> bool {
        let limpio = normal(texto);
        if limpio.chars().count() < LARGO_REPETIDO {
            return false;
        }
        let mut k = [0u8; 8];
        k.copy_from_slice(&Sha256::new().chain_update(self.clave).chain_update(limpio.as_bytes()).finalize()[..8]);
        let mut m = self.memoria();
        if m.textos.len() >= 20_000 {
            m.textos.clear();
        }
        let v = m.textos.entry(k).or_insert((t, 0));
        if t - v.0 > 3600 {
            *v = (t, 0);
        }
        v.1 += 1;
        v.1 >= REPETIDOS
    }

    /// ¿Se puede gastar una consulta a la IA? Si no, ordenan las reglas locales.
    pub fn gastar_ia(&self, ip: Option<IpAddr>) -> bool {
        let dia = ahora().div_euclid(24 * 3600);
        let mut m = self.memoria();
        if let Some(ip) = publica(ip)
            && !m.ia_red.permitir(ip, ahora_f())
        {
            return false;
        }
        if m.ia_dia.0 != dia {
            m.ia_dia = (dia, 0);
        }
        if m.ia_dia.1 >= self.ia_max {
            return false;
        }
        m.ia_dia.1 += 1;
        true
    }

    // ---------- altas ----------

    fn firma(&self, cuerpo: &str) -> String {
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.clave).expect("HMAC acepta cualquier largo");
        mac.update(b"reto");
        mac.update(cuerpo.as_bytes());
        hex::encode(&mac.finalize().into_bytes()[..16])
    }

    fn reto(&self, t: i64, bits: u32) -> String {
        let mut azar = [0u8; 12];
        rand::fill(&mut azar);
        let cuerpo = format!("{t}-{bits}-{}", hex::encode(azar));
        let firma = self.firma(&cuerpo);
        format!("{cuerpo}-{firma}")
    }

    /// Un reto nuestro, vigente, bien resuelto y sin usar.
    fn canjear(&self, reto: &str, solucion: &str, minimo: u32, t: i64) -> bool {
        if reto.len() > 120 || solucion.len() > 20 {
            return false;
        }
        let Some((cuerpo, firma)) = reto.rsplit_once('-') else { return false };
        if self.firma(cuerpo) != firma {
            return false;
        }
        let mut partes = cuerpo.split('-');
        let (Some(Ok(emitido)), Some(Ok(bits))) = (partes.next().map(str::parse::<i64>), partes.next().map(str::parse::<u32>)) else {
            return false;
        };
        if t - emitido > VIGENCIA_RETO || bits < minimo || ceros(reto, solucion) < bits {
            return false;
        }
        let mut m = self.memoria();
        if m.retos.len() >= 50_000 {
            m.retos.retain(|_, vence| *vence >= t);
        }
        m.retos.len() < 50_000 && m.retos.insert(reto.to_string(), emitido + VIGENCIA_RETO).is_none()
    }

    /// Permite crear un dispositivo. Lo normal pasa directo; con muchas altas en
    /// la red (`holgado` = false) o en el servidor hay que mostrar trabajo.
    pub fn alta(&self, ip: Option<IpAddr>, holgado: bool, prueba: Option<(&str, &str)>) -> Result<(), ErrorApi> {
        let (t, tf) = (ahora(), ahora_f());
        if !self.memoria().altas_todas.permitir((), tf) && self.automatico_hasta() == 0 {
            tracing::warn!("defensa: demasiadas altas, se pide prueba de trabajo por 15 minutos");
            self.automatico.store(t + ATAQUE_AUTOMATICO_SEG, Ordering::Relaxed);
        }
        let ataque = self.manual_hasta() > 0 || self.automatico_hasta() > 0;
        if holgado && !ataque {
            return Ok(());
        }
        let bits = if ataque { BITS_ATAQUE } else { BITS };
        // Un reto emitido justo antes de subir la dificultad sigue sirviendo.
        if !prueba.is_some_and(|(r, s)| self.canjear(r, s, BITS, t)) {
            return Err(ErrorApi::con_detalle(
                StatusCode::PRECONDITION_REQUIRED,
                "Hay muchos teléfonos nuevos a la vez. Actualiza la app e intenta de nuevo.",
                serde_json::json!({ "reto": self.reto(t, bits), "bits": bits }),
            ));
        }
        if let Some(ip) = publica(ip)
            && !self.memoria().altas_red.permitir(ip, tf)
        {
            return Err(ErrorApi::new(StatusCode::TOO_MANY_REQUESTS, "Hay demasiados teléfonos nuevos en tu red. Intenta en un rato."));
        }
        Ok(())
    }

    /// Libera memoria (cada minuto).
    pub fn limpiar(&self) {
        let (t, tf) = (ahora(), ahora_f());
        let mut m = self.memoria();
        m.zona.limpiar(tf, 7200.0);
        m.zona_nuevos.limpiar(tf, 7200.0);
        m.red_nuevos.limpiar(tf, 7200.0);
        m.red_sin_cuenta.limpiar(tf, 7200.0);
        m.red_urgente.limpiar(tf, 7200.0);
        m.altas_red.limpiar(tf, 3600.0);
        m.api.limpiar(tf, 60.0);
        m.ia_red.limpiar(tf, 3600.0);
        m.textos.retain(|_, v| t - v.0 <= 3600);
        m.retos.retain(|_, vence| *vence >= t);
    }
}

/// Freno general de la API por red. Es holgado: solo lo nota un programa.
pub async fn frenar(State(d): State<Arc<Defensa>>, req: Request, next: Next) -> Response {
    let (partes, cuerpo) = req.into_parts();
    let ip = publica(crate::identidad::sesion::ip_limite(&partes));
    if let Some(ip) = ip
        && !d.memoria().api.permitir(ip, ahora_f())
    {
        let mut r = ErrorApi::new(StatusCode::TOO_MANY_REQUESTS, "Hay demasiado tráfico desde tu red. Espera unos segundos.").into_response();
        r.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from_static("10"));
        return r;
    }
    next.run(Request::from_parts(partes, cuerpo)).await
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const IP: &str = "200.1.2.3";

    fn ip(s: &str) -> Option<IpAddr> {
        Some(s.parse().unwrap())
    }

    fn resolver(reto: &str, bits: u32) -> String {
        (0u64..).map(|n| n.to_string()).find(|n| ceros(reto, n) >= bits).unwrap()
    }

    #[test]
    fn la_prueba_de_trabajo_sirve_una_vez() {
        let d = Defensa::nueva(10);
        assert!(d.alta(ip(IP), true, None).is_ok(), "lo normal no pide nada");
        assert!(d.alta(ip(IP), false, None).is_err());
        let reto = d.reto(ahora(), BITS);
        let s = resolver(&reto, BITS);
        assert!(d.alta(ip(IP), false, Some((&reto, &s))).is_ok());
        assert!(d.alta(ip(IP), false, Some((&reto, &s))).is_err(), "no se reutiliza");
        let vencido = d.reto(ahora() - VIGENCIA_RETO - 1, BITS);
        assert!(!d.canjear(&vencido, &resolver(&vencido, BITS), BITS, ahora()));
        let ajeno = Defensa::nueva(10).reto(ahora(), 1);
        assert!(!d.canjear(&ajeno, "0", 0, ahora()), "los retos de otro servidor no sirven");
        let facil = d.reto(ahora(), 1);
        assert!(!d.canjear(&facil, &resolver(&facil, 1), BITS, ahora()), "ni los demasiado fáciles");
    }

    #[test]
    fn muchas_altas_encienden_la_defensa_sola() {
        let d = Defensa::nueva(10);
        for i in 0..300 {
            assert!(d.alta(ip(&format!("200.1.{}.{}", i / 250, i % 250)), true, None).is_ok());
        }
        assert!(d.alta(ip("200.9.9.9"), true, None).is_err());
        assert!(d.automatico_hasta() > 0);
        assert_eq!(d.manual_hasta(), 0, "sola no silencia avisos");
    }

    #[test]
    fn una_rafaga_de_nuevos_deja_de_sonar() {
        let d = Defensa::nueva(10);
        let p = Punto { lat: -33.45, lon: -70.61 };
        let aviso = |nuevo_vecino, texto| d.retener(&Contexto { nuevo_vecino, salto: false, punto: &p, ip: ip(IP), texto });
        assert!(!aviso(true, "Hay humo en la esquina"));
        assert!(!aviso(true, "Choque en la avenida"));
        assert!(aviso(true, "Balazos en la plaza"));
        assert!(!aviso(false, "Incendio en el pasaje"), "un vecino con historia sigue sonando");
        d.fijar_manual(ahora() + 60);
        let lejos = Punto { lat: -20.2, lon: -70.1 };
        assert!(d.retener(&Contexto { nuevo_vecino: true, salto: false, punto: &lejos, ip: ip("200.7.7.7"), texto: "Humo" }));
    }

    #[test]
    fn el_texto_copiado_se_retiene_a_la_tercera() {
        let d = Defensa::nueva(10);
        assert!(!d.repetido("Entraron a robar a la casa de la esquina", 100));
        assert!(!d.repetido("entraron a robar a la casa de la esquina!!", 200));
        assert!(d.repetido("Entraron a robar, a la casa de la esquina", 300));
        assert!(!d.repetido("Entraron a robar a la casa de la esquina", 9000));
        for _ in 0..5 {
            assert!(!d.repetido("Choque", 100), "lo corto se repite de verdad");
        }
    }

    #[test]
    fn la_ia_tiene_tope_diario() {
        let d = Defensa::nueva(2);
        assert!(d.gastar_ia(None) && d.gastar_ia(None));
        assert!(!d.gastar_ia(None));
    }

    #[test]
    fn la_huella_de_red_cambia_en_cada_aviso() {
        let d = Defensa::nueva(1);
        let r = d.red(ip(IP));
        assert_eq!(r.huella(1), d.red(ip(IP)).huella(1));
        assert_ne!(r.huella(1), r.huella(2));
        assert_ne!(r.huella(1), Defensa::nueva(1).red(ip(IP)).huella(1));
        assert!(d.red(ip("10.0.0.4")).huella(1).is_none(), "la IP de un proxy interno no agrupa a nadie");
    }
}
