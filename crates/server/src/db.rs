//! SQLite con un pequeño pool de conexiones (modo WAL).
//!
//! Privacidad por diseño: nunca se guarda la ubicación exacta (solo el centro
//! de una celda de 100 m), y el vínculo entre dispositivo y reporte, voto o
//! denuncia se borra a los 30 días de cerrado el incidente.

use crate::defensa::{self, Red};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use sospechoso_core::Categoria;
use sospechoso_core::geo::Punto;
use sospechoso_core::incidente::{self, Estado as EstadoInc, Incidente, Voto};
use sospechoso_core::juego::{self, Accion, Historial};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

pub const CELDA_M: f64 = 100.0;
const RETENCION_DETALLE_SEG: i64 = 30 * 24 * 3600;
const RETENCION_INCIDENTE_SEG: i64 = 180 * 24 * 3600;
const SEMANA: i64 = 7 * 24 * 3600;

#[derive(Clone)]
pub struct Db {
    inner: Arc<Interior>,
}

struct Interior {
    conexiones: Vec<Mutex<Connection>>,
    siguiente: AtomicUsize,
}

/// Incidente con lo que se muestra al público.
#[derive(Debug, Clone)]
pub struct Fila {
    pub inc: Incidente,
    pub texto: String,
    pub rumor: bool,
    pub resoluciones: u32,
    /// Oculto por denuncias (ver `denuncias.rs`): no sale en /cerca, en el SSE ni en el resumen.
    pub revision: bool,
    /// Publicado, pero sin sonar en los teléfonos hasta que otro vecino lo confirme (defensa.rs).
    pub retenido: bool,
    /// Este reporte acaba de liberar un aviso retenido. No es una columna.
    pub liberado: bool,
}

/// Un aviso por publicar. `punto` ya debe venir difuminado.
pub struct NuevoAviso<'a> {
    pub categoria: Categoria,
    pub punto: Punto,
    pub texto: &'a str,
    pub rumor: bool,
    pub unir_a: Option<i64>,
    pub retenido: bool,
    pub red: Red,
}

#[derive(Debug)]
pub enum ErrorVoto {
    NoExiste,
    Propio,
    Cerrado,
    Db(rusqlite::Error),
}

impl From<rusqlite::Error> for ErrorVoto {
    fn from(e: rusqlite::Error) -> Self {
        ErrorVoto::Db(e)
    }
}

const ESQUEMA: &str = "
CREATE TABLE IF NOT EXISTS dispositivos(
  id INTEGER PRIMARY KEY,
  token_hash TEXT NOT NULL UNIQUE,
  creado INTEGER NOT NULL,
  puntos INTEGER NOT NULL DEFAULT 0,
  historial TEXT NOT NULL DEFAULT '{}'
);
CREATE TABLE IF NOT EXISTS incidentes(
  id INTEGER PRIMARY KEY,
  categoria TEXT NOT NULL,
  lat REAL NOT NULL,
  lon REAL NOT NULL,
  creado INTEGER NOT NULL,
  actualizado INTEGER NOT NULL,
  reporteros INTEGER NOT NULL DEFAULT 1,
  confirmaciones INTEGER NOT NULL DEFAULT 0,
  desmentidos INTEGER NOT NULL DEFAULT 0,
  resoluciones INTEGER NOT NULL DEFAULT 0,
  resuelto INTEGER NOT NULL DEFAULT 0,
  peso REAL NOT NULL DEFAULT 1,
  texto TEXT NOT NULL,
  rumor INTEGER NOT NULL DEFAULT 0,
  liquidado INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS incidentes_geo ON incidentes(lat, lon);
CREATE INDEX IF NOT EXISTS incidentes_abiertos ON incidentes(liquidado, actualizado);
CREATE TABLE IF NOT EXISTS reportes(
  id INTEGER PRIMARY KEY,
  incidente_id INTEGER NOT NULL REFERENCES incidentes(id) ON DELETE CASCADE,
  dispositivo_id INTEGER NOT NULL REFERENCES dispositivos(id) ON DELETE CASCADE,
  texto TEXT NOT NULL,
  creado INTEGER NOT NULL,
  UNIQUE(incidente_id, dispositivo_id)
);
CREATE TABLE IF NOT EXISTS votos(
  incidente_id INTEGER NOT NULL REFERENCES incidentes(id) ON DELETE CASCADE,
  dispositivo_id INTEGER NOT NULL REFERENCES dispositivos(id) ON DELETE CASCADE,
  voto TEXT NOT NULL,
  creado INTEGER NOT NULL,
  PRIMARY KEY(incidente_id, dispositivo_id)
);
";

// secure_delete: lo borrado se pisa con ceros en vez de quedar en páginas libres.
fn configurar(c: &Connection) -> rusqlite::Result<()> {
    c.busy_timeout(std::time::Duration::from_secs(5))?;
    c.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL; PRAGMA foreign_keys=ON; PRAGMA temp_store=MEMORY; PRAGMA secure_delete=ON;")
}

fn hash_token(token: &str) -> String {
    hex::encode(Sha256::digest(token.as_bytes()))
}

fn voto_clave(v: Voto) -> &'static str {
    match v {
        Voto::LoVi => "lo_vi",
        Voto::FalsaAlarma => "falsa_alarma",
        Voto::Resuelto => "resuelto",
    }
}

fn voto_desde(s: &str) -> Option<Voto> {
    match s {
        "lo_vi" => Some(Voto::LoVi),
        "falsa_alarma" => Some(Voto::FalsaAlarma),
        "resuelto" => Some(Voto::Resuelto),
        _ => None,
    }
}

const COLUMNAS: &str = "id, categoria, lat, lon, creado, actualizado, reporteros, confirmaciones, desmentidos, resuelto, peso, texto, rumor, resoluciones, revision, retenido, favor, contra, firmes_favor, firmes_contra";

fn leer_fila(r: &rusqlite::Row) -> rusqlite::Result<Fila> {
    let clave: String = r.get(1)?;
    let categoria = Categoria::desde_clave(&clave).unwrap_or(Categoria::Otro);
    Ok(Fila {
        inc: Incidente {
            id: r.get(0)?,
            categoria,
            centro: Punto { lat: r.get(2)?, lon: r.get(3)? },
            creado: r.get(4)?,
            actualizado: r.get(5)?,
            reporteros: r.get(6)?,
            confirmaciones: r.get(7)?,
            desmentidos: r.get(8)?,
            resuelto: r.get::<_, i64>(9)? != 0,
            peso: r.get(10)?,
            favor: r.get(16)?,
            contra: r.get(17)?,
            firmes_favor: r.get(18)?,
            firmes_contra: r.get(19)?,
        },
        texto: r.get(11)?,
        rumor: r.get::<_, i64>(12)? != 0,
        resoluciones: r.get(13)?,
        revision: r.get::<_, i64>(14)? != 0,
        retenido: r.get::<_, i64>(15)? != 0,
        liberado: false,
    })
}

/// BEGIN IMMEDIATE ... COMMIT, con ROLLBACK si algo falla.
pub(crate) fn transaccion<T, E: From<rusqlite::Error>>(c: &Connection, f: impl FnOnce(&Connection) -> Result<T, E>) -> Result<T, E> {
    c.execute_batch("BEGIN IMMEDIATE")?;
    match f(c) {
        Ok(v) => {
            c.execute_batch("COMMIT")?;
            Ok(v)
        }
        Err(e) => {
            let _ = c.execute_batch("ROLLBACK");
            Err(e)
        }
    }
}

impl Db {
    pub fn abrir(ruta: &str) -> rusqlite::Result<Db> {
        let n = if ruta == ":memory:" { 1 } else { 4 };
        // Una base nueva nace legible solo por el usuario del servidor (-wal y -shm la imitan).
        if ruta != ":memory:" && !ruta.starts_with("file:") {
            use std::os::unix::fs::OpenOptionsExt;
            let _ = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(ruta);
        }
        let mut conexiones = Vec::with_capacity(n);
        for i in 0..n {
            let c = Connection::open(ruta)?;
            configurar(&c)?;
            if i == 0 {
                c.execute_batch(ESQUEMA)?;
                crate::denuncias::esquema(&c)?;
                crate::modulos::esquema(&c)?;
                crate::defensa::esquema(&c)?;
            }
            conexiones.push(Mutex::new(c));
        }
        Ok(Db { inner: Arc::new(Interior { conexiones, siguiente: AtomicUsize::new(0) }) })
    }

    /// Para pruebas: los dispositivos nacen con dos días, como vecinos con historia.
    pub fn en_memoria() -> Db {
        let db = Db::en_memoria_estricta();
        db.con(|c| {
            c.execute_batch(
                "CREATE TEMP TRIGGER con_historia AFTER INSERT ON main.dispositivos
                 BEGIN UPDATE dispositivos SET creado = creado - 172800 WHERE id = NEW.id; END",
            )
        })
        .expect("gatillo de prueba");
        db
    }

    /// Para pruebas: igual que en producción, los dispositivos parten recién llegados.
    pub fn en_memoria_estricta() -> Db {
        Db::abrir(":memory:").expect("SQLite en memoria")
    }

    /// Una conexión del pool (para los módulos en `modulos/`).
    pub fn con<T>(&self, f: impl FnOnce(&Connection) -> T) -> T {
        let n = self.inner.conexiones.len();
        let inicio = self.inner.siguiente.fetch_add(1, Ordering::Relaxed);
        for k in 0..n {
            if let Ok(g) = self.inner.conexiones[(inicio + k) % n].try_lock() {
                return f(&g);
            }
        }
        let g = self.inner.conexiones[inicio % n].lock().unwrap_or_else(|e| e.into_inner());
        f(&g)
    }

    pub fn crear_dispositivo(&self, ahora: i64) -> rusqlite::Result<String> {
        let mut bytes = [0u8; 32];
        rand::fill(&mut bytes);
        let token = hex::encode(bytes);
        self.con(|c| {
            c.execute("INSERT INTO dispositivos(token_hash, creado) VALUES (?1, ?2)", params![hash_token(&token), ahora])
        })?;
        Ok(token)
    }

    pub fn dispositivo(&self, token: &str) -> rusqlite::Result<Option<i64>> {
        if token.len() != 64 || !token.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Ok(None);
        }
        self.con(|c| {
            let fila: Option<(i64, i64)> = c
                .query_row("SELECT id, ultimo_uso FROM dispositivos WHERE token_hash = ?1", [hash_token(token)], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?;
            // Último uso, a lo más una vez al día: vence a los 13 meses sin uso (modulos/operador.rs).
            if let Some((id, uso)) = fila {
                crate::modulos::operador::tocar(c, id, uso)?;
            }
            Ok(fila.map(|(id, _)| id))
        })
    }

    pub fn perfil(&self, dispositivo: i64) -> rusqlite::Result<(i64, Historial)> {
        self.con(|c| {
            let q = defensa::quien(c, dispositivo)?;
            Ok((q.puntos, q.historial))
        })
    }

    /// Gasta el único aviso que se puede publicar sin cuenta. `false` si ya se usó.
    pub fn gastar_aviso_sin_cuenta(&self, dispositivo: i64) -> rusqlite::Result<bool> {
        self.con(|c| Ok(c.execute("UPDATE dispositivos SET avisos = 1 WHERE id = ?1 AND avisos = 0", [dispositivo])? > 0))
    }

    /// El mismo aviso que este teléfono ya publicó: pasa cuando la respuesta se
    /// perdió en el camino y la app lo manda de nuevo.
    pub fn repetido(&self, dispositivo: i64, categoria: Categoria, punto: &Punto, texto: &str, desde: i64) -> rusqlite::Result<Option<Fila>> {
        self.con(|c| {
            let id: Option<i64> = c
                .prepare_cached("SELECT incidente_id FROM reportes WHERE dispositivo_id = ?1 AND texto = ?2 AND creado >= ?3 ORDER BY id DESC LIMIT 1")?
                .query_row(params![dispositivo, texto, desde], |r| r.get(0))
                .optional()?;
            let Some(id) = id else { return Ok(None) };
            let fila = c.query_row(&format!("SELECT {COLUMNAS} FROM incidentes WHERE id = ?1 AND revision = 0"), [id], leer_fila).optional()?;
            Ok(fila.filter(|f| f.inc.categoria.familia() == categoria.familia() && f.inc.centro.distancia_m(punto) <= 1500.0))
        })
    }

    /// Lo devuelve si el aviso no se alcanzó a publicar.
    pub fn devolver_aviso_sin_cuenta(&self, dispositivo: i64) -> rusqlite::Result<()> {
        self.con(|c| c.execute("UPDATE dispositivos SET avisos = 0 WHERE id = ?1", [dispositivo]).map(|_| ()))
    }

    fn cerca_con(c: &Connection, punto: &Punto, radio_m: f64, desde: i64) -> rusqlite::Result<Vec<Fila>> {
        let (la0, la1, lo0, lo1) = punto.caja(radio_m);
        let mut st = c.prepare_cached(&format!(
            "SELECT {COLUMNAS} FROM incidentes WHERE lat BETWEEN ?1 AND ?2 AND lon BETWEEN ?3 AND ?4 AND actualizado >= ?5 AND revision = 0 ORDER BY actualizado DESC LIMIT 300"
        ))?;
        let filas = st
            .query_map(params![la0, la1, lo0, lo1, desde], leer_fila)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(filas.into_iter().filter(|f| f.inc.centro.distancia_m(punto) <= radio_m).collect())
    }

    /// Incidentes dentro de `radio_m` actualizados desde `desde`, sin los que están en revisión.
    pub fn cerca(&self, punto: &Punto, radio_m: f64, desde: i64) -> rusqlite::Result<Vec<Fila>> {
        self.con(|c| Db::cerca_con(c, punto, radio_m, desde))
    }

    pub fn incidente(&self, id: i64) -> rusqlite::Result<Option<Fila>> {
        self.con(|c| {
            c.query_row(&format!("SELECT {COLUMNAS} FROM incidentes WHERE id = ?1"), [id], leer_fila).optional()
        })
    }

    pub fn mi_voto(&self, incidente: i64, dispositivo: i64) -> rusqlite::Result<Option<Voto>> {
        self.con(|c| {
            let v: Option<String> = c
                .query_row(
                    "SELECT voto FROM votos WHERE incidente_id = ?1 AND dispositivo_id = ?2",
                    params![incidente, dispositivo],
                    |r| r.get(0),
                )
                .optional()?;
            Ok(v.and_then(|s| voto_desde(&s)))
        })
    }

    /// Borra el dispositivo con sus reportes, votos y denuncias, y los bloqueos
    /// en ambas direcciones (los que hizo y los que otros le hicieron).
    pub fn borrar_dispositivo(&self, dispositivo: i64) -> rusqlite::Result<()> {
        self.con(|c| {
            transaccion(c, |c| {
                c.execute("DELETE FROM denuncias WHERE dispositivo_id = ?1", [dispositivo])?;
                c.execute("DELETE FROM bloqueos WHERE bloqueador = ?1 OR bloqueado = ?1", [dispositivo])?;
                c.execute("DELETE FROM dispositivos WHERE id = ?1", [dispositivo]).map(|_| ())
            })
        })
    }

    /// Votos y reportes propios recientes, para marcar la lista.
    pub fn mios(&self, dispositivo: i64) -> rusqlite::Result<(std::collections::HashMap<i64, Voto>, std::collections::HashSet<i64>)> {
        self.con(|c| {
            let votos = c
                .prepare_cached("SELECT incidente_id, voto FROM votos WHERE dispositivo_id = ?1")?
                .query_map([dispositivo], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
                .filter_map(|r| r.ok().and_then(|(id, v)| voto_desde(&v).map(|v| (id, v))))
                .collect();
            let mios = c
                .prepare_cached("SELECT incidente_id FROM reportes WHERE dispositivo_id = ?1")?
                .query_map([dispositivo], |r| r.get::<_, i64>(0))?
                .filter_map(Result::ok)
                .collect();
            Ok((votos, mios))
        })
    }

    /// Registra un reporte: se suma a un incidente del mismo hecho o crea uno.
    /// `punto` ya debe venir difuminado. Devuelve (incidente, es_nuevo).
    #[allow(clippy::too_many_arguments)]
    pub fn reportar(
        &self,
        dispositivo: i64,
        categoria: Categoria,
        punto: Punto,
        texto: &str,
        rumor: bool,
        unir_a: Option<i64>,
        ahora: i64,
    ) -> rusqlite::Result<(Fila, bool)> {
        self.publicar(dispositivo, &NuevoAviso { categoria, punto, texto, rumor, unir_a, retenido: false, red: Red::default() }, ahora)
    }

    /// Como `reportar`, con lo que decidió la defensa contra bots.
    pub fn publicar(&self, dispositivo: i64, n: &NuevoAviso, ahora: i64) -> rusqlite::Result<(Fila, bool)> {
        let NuevoAviso { categoria, punto, texto, rumor, unir_a, retenido, red } = n;
        let (categoria, punto, unir_a) = (*categoria, *punto, *unir_a);
        self.con(|c| {
            transaccion(c, |c| {
                let (puntos, historial): (i64, String) = c.query_row(
                    "SELECT puntos, historial FROM dispositivos WHERE id = ?1",
                    [dispositivo],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?;
                let historial: Historial = serde_json::from_str(&historial).unwrap_or_default();
                let peso = defensa::peso(c, dispositivo, ahora)?;
                let cuenta = crate::identidad::cuenta_de_dispositivo(c, dispositivo)?;

                let candidatos = Db::cerca_con(c, &punto, 1500.0, ahora - 3 * 24 * 3600)?;
                let abiertos: Vec<Incidente> = candidatos.iter().map(|f| f.inc.clone()).collect();
                let elegido = unir_a
                    .and_then(|id| abiertos.iter().find(|i| i.id == id && i.categoria.familia() == categoria.familia() && i.estado(ahora).activo()))
                    .or_else(|| incidente::agrupar(&abiertos, categoria, &punto, ahora))
                    .map(|i| i.id);

                let mut liberado = false;
                let (id, nuevo) = match elegido {
                    Some(id) => {
                        let ya: bool = c
                            .query_row(
                                "SELECT 1 FROM reportes WHERE incidente_id = ?1 AND dispositivo_id = ?2",
                                params![id, dispositivo],
                                |_| Ok(true),
                            )
                            .optional()?
                            .unwrap_or(false);
                        if !ya {
                            let huella = red.huella(id);
                            let vale = defensa::vale(c, dispositivo, id, huella.as_deref(), ahora)?;
                            // Sin cuenta, mil teléfonos en el mismo lugar cuentan como uno.
                            if vale || !apoyo_nuevo(c, id)? {
                                c.execute(
                                    "UPDATE incidentes SET reporteros = reporteros + 1, peso = peso + ?2, actualizado = ?3 WHERE id = ?1",
                                    params![id, if vale { peso } else { peso.min(1.0) }, ahora],
                                )?;
                            }
                            if vale {
                                liberado = c.execute("UPDATE incidentes SET retenido = 0 WHERE id = ?1 AND retenido = 1", [id])? > 0;
                            }
                            c.execute(
                                "INSERT INTO reportes(incidente_id, dispositivo_id, texto, creado, vale, red, cuenta_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                                params![id, dispositivo, texto, ahora, vale, huella, cuenta],
                            )?;
                            recontar(c, id)?;
                        }
                        (id, false)
                    }
                    None => {
                        c.execute(
                            "INSERT INTO incidentes(categoria, lat, lon, creado, actualizado, peso, texto, rumor, retenido) VALUES (?1, ?2, ?3, ?4, ?4, ?5, ?6, ?7, ?8)",
                            params![categoria.clave(), punto.lat, punto.lon, ahora, peso, texto, rumor, retenido],
                        )?;
                        let id = c.last_insert_rowid();
                        let vale = !defensa::recien_llegado(c, dispositivo, ahora)?;
                        c.execute(
                            "INSERT INTO reportes(incidente_id, dispositivo_id, texto, creado, vale, red, cuenta_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                            params![id, dispositivo, texto, ahora, vale, red.huella(id), cuenta],
                        )?;
                        recontar(c, id)?;
                        (id, true)
                    }
                };

                // Primer aviso: un pequeño saludo, una sola vez.
                if puntos == 0 && historial == Historial::default() {
                    c.execute(
                        "UPDATE dispositivos SET puntos = puntos + ?2 WHERE id = ?1 AND puntos = 0",
                        params![dispositivo, juego::puntos(Accion::PrimerAviso)],
                    )?;
                }

                let fila = c.query_row(&format!("SELECT {COLUMNAS} FROM incidentes WHERE id = ?1"), [id], leer_fila)?;
                Ok((Fila { liberado, ..fila }, nuevo))
            })
        })
    }

    /// `desde` es la ubicación redondeada de quien vota: se usa y se olvida.
    /// Devuelve también si este voto liberó un aviso retenido.
    pub fn votar(
        &self,
        dispositivo: i64,
        incidente_id: i64,
        voto: Voto,
        desde: Option<Punto>,
        red: &Red,
        ahora: i64,
    ) -> Result<(Fila, bool), ErrorVoto> {
        self.con(|c| {
            transaccion(c, |c| {
                let fila = c
                    .query_row(&format!("SELECT {COLUMNAS} FROM incidentes WHERE id = ?1"), [incidente_id], leer_fila)
                    .optional()?
                    .ok_or(ErrorVoto::NoExiste)?;
                if fila.revision {
                    return Err(ErrorVoto::NoExiste);
                }
                if !fila.inc.estado(ahora).activo() {
                    return Err(ErrorVoto::Cerrado);
                }
                let es_autor: bool = c
                    .query_row(
                        "SELECT 1 FROM reportes WHERE incidente_id = ?1 AND dispositivo_id = ?2",
                        params![incidente_id, dispositivo],
                        |_| Ok(true),
                    )
                    .optional()?
                    .unwrap_or(false);
                if es_autor && voto == Voto::LoVi {
                    return Err(ErrorVoto::Propio);
                }
                let anterior: Option<String> = c
                    .query_row(
                        "SELECT voto FROM votos WHERE incidente_id = ?1 AND dispositivo_id = ?2",
                        params![incidente_id, dispositivo],
                        |r| r.get(0),
                    )
                    .optional()?;
                let anterior = anterior.as_deref().and_then(voto_desde);
                let mut liberado = false;
                if anterior != Some(voto) {
                    let huella = red.huella(incidente_id);
                    let cerca = desde.is_some_and(|p| p.distancia_m(&fila.inc.centro) <= defensa::CERCA_M);
                    let vale = cerca && defensa::vale(c, dispositivo, incidente_id, huella.as_deref(), ahora)?;
                    let peso = if vale { defensa::peso(c, dispositivo, ahora)? } else { 1.0 };
                    c.execute(
                        "INSERT INTO votos(incidente_id, dispositivo_id, voto, creado, vale, red, peso, cuenta_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                         ON CONFLICT(incidente_id, dispositivo_id) DO UPDATE SET voto = excluded.voto, creado = excluded.creado,
                           vale = excluded.vale, red = excluded.red, peso = excluded.peso, cuenta_id = excluded.cuenta_id",
                        params![incidente_id, dispositivo, voto_clave(voto), ahora, vale, huella, peso, crate::identidad::cuenta_de_dispositivo(c, dispositivo)?],
                    )?;
                    recontar(c, incidente_id)?;
                    if voto == Voto::LoVi && vale {
                        liberado = c.execute("UPDATE incidentes SET retenido = 0 WHERE id = ?1 AND retenido = 1", [incidente_id])? > 0;
                        c.execute("UPDATE incidentes SET actualizado = ?2 WHERE id = ?1", params![incidente_id, ahora])?;
                    }
                    if voto == Voto::Resuelto {
                        // Solo cierra por su cuenta quien publicó primero: sumarse a un
                        // aviso ajeno no da derecho a apagarlo.
                        let publico: bool = c.query_row(
                            "SELECT ?2 = (SELECT dispositivo_id FROM reportes WHERE incidente_id = ?1 ORDER BY id LIMIT 1)",
                            params![incidente_id, dispositivo],
                            |r| Ok(r.get::<_, Option<bool>>(0)?.unwrap_or(false)),
                        )?;
                        c.execute(
                            "UPDATE incidentes SET resuelto = 1, actualizado = ?2 WHERE id = ?1
                               AND (?3 OR (SELECT COUNT(*) FROM votos WHERE incidente_id = ?1 AND voto = 'resuelto' AND vale = 1) >= 2)",
                            params![incidente_id, ahora, publico],
                        )?;
                    }
                }
                let fila = c.query_row(&format!("SELECT {COLUMNAS} FROM incidentes WHERE id = ?1"), [incidente_id], leer_fila)?;
                Ok((fila, liberado))
            })
        })
    }

    /// Hechos de los últimos 7 días y totales de las 4 semanas previas, a 1 km.
    #[allow(clippy::type_complexity)]
    pub fn semanas(&self, punto: &Punto, ahora: i64) -> rusqlite::Result<(Vec<(Categoria, EstadoInc)>, Vec<u32>, Vec<Categoria>)> {
        let filas = self.con(|c| {
            let (la0, la1, lo0, lo1) = punto.caja(1000.0);
            let mut st = c.prepare_cached(&format!(
                "SELECT {COLUMNAS} FROM incidentes WHERE lat BETWEEN ?1 AND ?2 AND lon BETWEEN ?3 AND ?4 AND creado >= ?5 AND revision = 0"
            ))?;
            st.query_map(params![la0, la1, lo0, lo1, ahora - 5 * SEMANA], leer_fila)?
                .collect::<rusqlite::Result<Vec<_>>>()
        })?;
        let mut semana = Vec::new();
        let mut previas = vec![0u32; 4];
        let mut previas_cat = Vec::new();
        for f in filas.iter().filter(|f| f.inc.centro.distancia_m(punto) <= 1000.0) {
            let estado = f.inc.estado(ahora);
            let hace = (ahora - f.inc.creado) / SEMANA;
            if hace == 0 {
                semana.push((f.inc.categoria, estado));
            } else if (1..=4).contains(&hace) && estado != EstadoInc::Descartado {
                previas[(hace - 1) as usize] += 1;
                previas_cat.push(f.inc.categoria);
            }
        }
        // Sin historia suficiente, no inventamos un "normal".
        let hay_historia = filas.iter().any(|f| ahora - f.inc.creado >= 2 * SEMANA);
        Ok(if hay_historia { (semana, previas, previas_cat) } else { (semana, vec![], vec![]) })
    }

    /// Reparte puntos cuando un incidente se cierra (una sola vez).
    pub fn liquidar(&self, ahora: i64) -> rusqlite::Result<usize> {
        self.con(|c| {
            let pendientes: Vec<Fila> = {
                let mut st = c.prepare_cached(&format!(
                    "SELECT {COLUMNAS} FROM incidentes WHERE liquidado = 0 AND actualizado >= ?1"
                ))?;
                st.query_map([ahora - 45 * 24 * 3600], leer_fila)?.collect::<rusqlite::Result<Vec<_>>>()?
            };
            let mut n = 0;
            for f in pendientes {
                let estado = f.inc.estado(ahora);
                if estado.activo() {
                    continue;
                }
                if f.revision {
                    // En revisión por denuncias: no reparte puntos, pero se cierra
                    // igual para que sus vínculos se olviden a tiempo.
                    c.execute("UPDATE incidentes SET liquidado = 1 WHERE id = ?1", [f.inc.id])?;
                    n += 1;
                    continue;
                }
                let acertado = if estado == EstadoInc::Descartado {
                    Some(false)
                } else if f.inc.confianza() >= 0.5 {
                    Some(true)
                } else {
                    None
                };
                transaccion(c, |c| -> rusqlite::Result<()> {
                    // Sin apoyo de otro vecino con historia no hay puntos: si no,
                    // dos teléfonos de la misma persona se subirían la reputación.
                    let respaldado: bool = c.query_row(
                        "SELECT EXISTS(SELECT 1 FROM votos WHERE incidente_id = ?1 AND voto IN ('lo_vi', 'resuelto') AND vale = 1
                                         AND dispositivo_id NOT IN (SELECT dispositivo_id FROM reportes WHERE incidente_id = ?1))
                             OR (SELECT COUNT(*) FROM reportes WHERE incidente_id = ?1 AND vale = 1) > 1
                             OR EXISTS(SELECT 1 FROM avisos_oficiales WHERE incidente_id = ?1)",
                        [f.inc.id],
                        |r| r.get(0),
                    )?;
                    let acertado = acertado.filter(|a| !*a || respaldado);
                    // Quien publicó primero y quien se sumó con peso propio, una vez por
                    // cuenta: juntar teléfonos no multiplica los puntos.
                    let autores: Vec<i64> = c
                        .prepare_cached(
                            "SELECT dispositivo_id FROM reportes r WHERE incidente_id = ?1
                               AND (vale = 1 OR id = (SELECT MIN(id) FROM reportes WHERE incidente_id = ?1))
                               AND NOT EXISTS(SELECT 1 FROM reportes o WHERE o.incidente_id = ?1 AND o.cuenta_id = r.cuenta_id AND o.id < r.id)",
                        )?
                        .query_map([f.inc.id], |r| r.get(0))?
                        .collect::<rusqlite::Result<_>>()?;
                    let votantes: Vec<(i64, String)> = c
                        .prepare_cached("SELECT dispositivo_id, voto FROM votos WHERE incidente_id = ?1 AND vale = 1")?
                        .query_map([f.inc.id], |r| Ok((r.get(0)?, r.get(1)?)))?
                        .collect::<rusqlite::Result<_>>()?;
                    for d in autores {
                        match acertado {
                            Some(true) => premiar(c, d, Accion::ReporteConfirmado)?,
                            Some(false) => premiar(c, d, Accion::ReporteDescartado)?,
                            None => {}
                        }
                    }
                    for (d, v) in votantes {
                        let accion = match (voto_desde(&v), acertado) {
                            (Some(Voto::LoVi), Some(true)) => Some(Accion::ConfirmacionAcertada),
                            (Some(Voto::LoVi), Some(false)) => Some(Accion::ConfirmacionErrada),
                            (Some(Voto::FalsaAlarma), Some(false)) => Some(Accion::DesmentidoAcertado),
                            (Some(Voto::FalsaAlarma), Some(true)) => Some(Accion::ConfirmacionErrada),
                            (Some(Voto::Resuelto), _) if f.inc.resuelto => match f.inc.categoria {
                                Categoria::MascotaPerdida => Some(Accion::MascotaReencontrada),
                                Categoria::Luminaria | Categoria::Basural | Categoria::ServicioCortado => Some(Accion::ArregloVerificado),
                                _ => None,
                            },
                            _ => None,
                        };
                        if let Some(a) = accion {
                            premiar(c, d, a)?;
                        }
                    }
                    c.execute("UPDATE incidentes SET liquidado = 1 WHERE id = ?1", [f.inc.id])?;
                    Ok(())
                })?;
                n += 1;
            }
            Ok(n)
        })
    }

    /// Minimización de datos: borra vínculos dispositivo-reporte viejos.
    pub fn olvidar(&self, ahora: i64) -> rusqlite::Result<()> {
        self.con(|c| {
            c.execute(
                "DELETE FROM reportes WHERE incidente_id IN (SELECT id FROM incidentes WHERE liquidado = 1 AND actualizado < ?1)",
                [ahora - RETENCION_DETALLE_SEG],
            )?;
            c.execute(
                "DELETE FROM votos WHERE incidente_id IN (SELECT id FROM incidentes WHERE liquidado = 1 AND actualizado < ?1)",
                [ahora - RETENCION_DETALLE_SEG],
            )?;
            c.execute(
                "DELETE FROM denuncias WHERE incidente_id IN (SELECT id FROM incidentes WHERE liquidado = 1 AND actualizado < ?1)",
                [ahora - RETENCION_DETALLE_SEG],
            )?;
            c.execute("DELETE FROM incidentes WHERE actualizado < ?1", [ahora - RETENCION_INCIDENTE_SEG])?;
            Ok(())
        })
    }
}

/// ¿Ya hay alguien sin peso propio (sin cuenta o recién llegado) apoyando el
/// aviso, contando a quien lo publicó? Entre todos ellos suman uno.
fn apoyo_nuevo(c: &Connection, incidente: i64) -> rusqlite::Result<bool> {
    c.query_row(
        "SELECT EXISTS(SELECT 1 FROM votos WHERE incidente_id = ?1 AND voto = 'lo_vi' AND vale = 0)
             OR EXISTS(SELECT 1 FROM reportes WHERE incidente_id = ?1 AND vale = 0)",
        [incidente],
        |r| r.get(0),
    )
}

/// Votos que cuentan: uno por vecino con historia y uno por todos los recién llegados.
pub(crate) fn recontar(c: &Connection, incidente: i64) -> rusqlite::Result<()> {
    let nuevo_ya_reporto: bool = c.query_row(
        "SELECT EXISTS(SELECT 1 FROM reportes WHERE incidente_id = ?1 AND vale = 0)",
        [incidente],
        |r| r.get(0),
    )?;
    // Personas (para mostrar) y peso (para decidir el estado).
    let contar = |voto: Voto, nuevos: i64| -> rusqlite::Result<(i64, f64)> {
        c.prepare_cached(
            "SELECT COALESCE(SUM(vale), 0) + MIN(?3, COALESCE(SUM(1 - vale), 0)),
                    COALESCE(SUM(vale * peso), 0.0) + MIN(?3, COALESCE(SUM(1 - vale), 0))
             FROM votos WHERE incidente_id = ?1 AND voto = ?2",
        )?
        .query_row(params![incidente, voto_clave(voto), nuevos], |r| Ok((r.get(0)?, r.get(1)?)))
    };
    let (vieron, favor) = contar(Voto::LoVi, i64::from(!nuevo_ya_reporto))?;
    let (niegan, contra) = contar(Voto::FalsaAlarma, 1)?;
    let (cierran, _) = contar(Voto::Resuelto, 1)?;
    c.execute(
        "UPDATE incidentes SET confirmaciones = ?2, desmentidos = ?3, resoluciones = ?4, favor = ?5, contra = ?6 WHERE id = ?1",
        params![incidente, vieron, niegan, cierran, favor, contra],
    )?;
    // Personas distintas con peso propio. Una fuente oficial confirma por sí misma.
    c.execute(
        "UPDATE incidentes SET
           firmes_favor = (SELECT COUNT(*) FROM (SELECT dispositivo_id FROM reportes WHERE incidente_id = ?1 AND vale = 1
                             UNION SELECT dispositivo_id FROM votos WHERE incidente_id = ?1 AND voto = 'lo_vi' AND vale = 1))
                          + 2 * EXISTS(SELECT 1 FROM avisos_oficiales WHERE incidente_id = ?1),
           firmes_contra = (SELECT COUNT(*) FROM votos WHERE incidente_id = ?1 AND voto = 'falsa_alarma' AND vale = 1)
         WHERE id = ?1",
        [incidente],
    )?;
    Ok(())
}

fn premiar(c: &Connection, dispositivo: i64, accion: Accion) -> rusqlite::Result<()> {
    let actual: Option<String> = c
        .query_row("SELECT historial FROM dispositivos WHERE id = ?1", [dispositivo], |r| r.get(0))
        .optional()?;
    let Some(actual) = actual else { return Ok(()) };
    let mut h: Historial = serde_json::from_str(&actual).unwrap_or_default();
    h.registrar(accion);
    c.execute(
        "UPDATE dispositivos SET puntos = MAX(puntos + ?2, 0), historial = ?3 WHERE id = ?1",
        params![dispositivo, juego::puntos(accion), serde_json::to_string(&h).unwrap_or_else(|_| "{}".into())],
    )?;
    Ok(())
}
