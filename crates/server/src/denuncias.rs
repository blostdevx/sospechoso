//! Denunciar avisos y bloquear a quien los publica (lo que Google Play exige a
//! una app con contenido de usuarios).
//!
//! - Una denuncia por dispositivo y aviso: repetirla no suma.
//! - Con denuncias de `UMBRAL_REVISION` dispositivos distintos, el aviso queda
//!   en revisión: deja de salir en /cerca, en el SSE, en el resumen y no recibe
//!   votos ni reportes nuevos.
//! - Bloquear guarda el par (bloqueador, bloqueado). El servidor resuelve quién
//!   publicó el aviso y nunca lo expone.
//! - Nadie ve quién denunció ni a quién bloqueó. «Borrar mis datos» borra
//!   denuncias y bloqueos en ambas direcciones (ver `Db::borrar_dispositivo`).

use crate::api::{Dispositivo, ErrorApi, bloqueante, limitar};
use crate::db::{Db, transaccion};
use crate::defensa::{self, Red};
use crate::estado::{Estado, ahora};
use crate::identidad::sesion::IpLimite;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use std::collections::HashSet;

/// Denuncias de dispositivos distintos que dejan un aviso oculto y en revisión.
pub const UMBRAL_REVISION: i64 = 3;

const ESQUEMA: &str = "
CREATE INDEX IF NOT EXISTS reportes_dispositivo ON reportes(dispositivo_id);
CREATE TABLE IF NOT EXISTS denuncias(
  incidente_id INTEGER NOT NULL REFERENCES incidentes(id) ON DELETE CASCADE,
  dispositivo_id INTEGER NOT NULL REFERENCES dispositivos(id) ON DELETE CASCADE,
  motivo TEXT NOT NULL,
  creado INTEGER NOT NULL,
  PRIMARY KEY(incidente_id, dispositivo_id)
);
CREATE INDEX IF NOT EXISTS denuncias_dispositivo ON denuncias(dispositivo_id);
CREATE TABLE IF NOT EXISTS bloqueos(
  bloqueador INTEGER NOT NULL REFERENCES dispositivos(id) ON DELETE CASCADE,
  bloqueado INTEGER NOT NULL REFERENCES dispositivos(id) ON DELETE CASCADE,
  creado INTEGER NOT NULL,
  PRIMARY KEY(bloqueador, bloqueado)
);
CREATE INDEX IF NOT EXISTS bloqueos_bloqueado ON bloqueos(bloqueado);
";

/// Tablas nuevas y la columna `incidentes.revision` (también en bases antiguas).
pub fn esquema(c: &Connection) -> rusqlite::Result<()> {
    let tiene: i64 = c.query_row("SELECT COUNT(*) FROM pragma_table_info('incidentes') WHERE name = 'revision'", [], |r| r.get(0))?;
    if tiene == 0 {
        c.execute_batch("ALTER TABLE incidentes ADD COLUMN revision INTEGER NOT NULL DEFAULT 0")?;
    }
    c.execute_batch(ESQUEMA)
}

/// Por qué un vecino denuncia un aviso.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Motivo {
    ApuntaAPersona,
    Discriminacion,
    Falso,
    DatosPersonales,
    Otro,
}

impl Motivo {
    pub const TODOS: [Motivo; 5] = [Motivo::ApuntaAPersona, Motivo::Discriminacion, Motivo::Falso, Motivo::DatosPersonales, Motivo::Otro];

    pub fn clave(self) -> &'static str {
        match self {
            Motivo::ApuntaAPersona => "apunta_a_persona",
            Motivo::Discriminacion => "discriminacion",
            Motivo::Falso => "falso",
            Motivo::DatosPersonales => "datos_personales",
            Motivo::Otro => "otro",
        }
    }

    pub fn desde_clave(s: &str) -> Option<Motivo> {
        Motivo::TODOS.into_iter().find(|m| m.clave() == s)
    }
}

#[derive(Debug)]
pub enum ErrorModeracion {
    NoExiste,
    /// El aviso es de quien denuncia o bloquea.
    Propio,
    Db(rusqlite::Error),
}

impl From<rusqlite::Error> for ErrorModeracion {
    fn from(e: rusqlite::Error) -> Self {
        ErrorModeracion::Db(e)
    }
}

impl From<ErrorModeracion> for ErrorApi {
    fn from(e: ErrorModeracion) -> Self {
        match e {
            ErrorModeracion::NoExiste => ErrorApi::new(StatusCode::NOT_FOUND, "Este aviso no existe"),
            ErrorModeracion::Propio => ErrorApi::new(StatusCode::CONFLICT, "Es tu propio aviso. Si te equivocaste, márcalo como resuelto."),
            ErrorModeracion::Db(e) => e.into(),
        }
    }
}

fn existe(c: &Connection, incidente: i64) -> rusqlite::Result<bool> {
    Ok(c.query_row("SELECT 1 FROM incidentes WHERE id = ?1", [incidente], |_| Ok(())).optional()?.is_some())
}

fn es_autor(c: &Connection, incidente: i64, dispositivo: i64) -> rusqlite::Result<bool> {
    Ok(c
        .query_row("SELECT 1 FROM reportes WHERE incidente_id = ?1 AND dispositivo_id = ?2", params![incidente, dispositivo], |_| Ok(()))
        .optional()?
        .is_some())
}

impl Db {
    /// Registra la denuncia (repetirla no suma). Devuelve `true` si con esta
    /// el aviso pasó a revisión. Los recién llegados pesan, entre todos, una
    /// (defensa.rs): crear teléfonos no sirve para ocultar avisos ajenos. Y lo
    /// que muchos vecinos vieron necesita otras tantas denuncias para ocultarse.
    pub fn denunciar(&self, dispositivo: i64, incidente: i64, motivo: Motivo, red: &Red, ahora: i64) -> Result<bool, ErrorModeracion> {
        self.con(|c| {
            transaccion(c, |c| {
                if !existe(c, incidente)? {
                    return Err(ErrorModeracion::NoExiste);
                }
                if es_autor(c, incidente, dispositivo)? {
                    return Err(ErrorModeracion::Propio);
                }
                let huella = red.huella(incidente);
                let vale = defensa::vale(c, dispositivo, incidente, huella.as_deref(), ahora)?;
                let nueva = c.execute(
                    "INSERT INTO denuncias(incidente_id, dispositivo_id, motivo, creado, vale, red, cuenta_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                     ON CONFLICT(incidente_id, dispositivo_id) DO NOTHING",
                    params![incidente, dispositivo, motivo.clave(), ahora, vale, huella, crate::identidad::cuenta_de_dispositivo(c, dispositivo)?],
                )?;
                // Si el operador ya lo restauró, solo cuentan las denuncias posteriores (modulos/operador.rs).
                let pasa = c.execute(
                    &format!(
                        "UPDATE incidentes SET revision = 1 WHERE id = ?1 AND revision = 0
                           AND {} - (SELECT COALESCE(MAX(base_denuncias), 0) FROM moderacion WHERE incidente_id = ?1)
                             >= MAX(?2, reporteros - 1 + confirmaciones)",
                        defensa::PESO_DENUNCIAS
                    ),
                    params![incidente, UMBRAL_REVISION],
                )?;
                crate::modulos::operador::al_denunciar(c, motivo.clave(), nueva > 0, pasa > 0, ahora)?;
                Ok(pasa > 0)
            })
        })
    }

    /// Bloquea a quien publicó el aviso (el primer reporte). Si ese vínculo ya se
    /// olvidó o la persona borró sus datos, no hay nada que guardar.
    pub fn bloquear(&self, bloqueador: i64, incidente: i64, ahora: i64) -> Result<(), ErrorModeracion> {
        self.con(|c| {
            transaccion(c, |c| {
                if !existe(c, incidente)? {
                    return Err(ErrorModeracion::NoExiste);
                }
                let autor: Option<i64> = c
                    .query_row("SELECT dispositivo_id FROM reportes WHERE incidente_id = ?1 ORDER BY id LIMIT 1", [incidente], |r| r.get(0))
                    .optional()?;
                match autor {
                    None => Ok(()),
                    Some(a) if a == bloqueador => Err(ErrorModeracion::Propio),
                    Some(a) => {
                        c.execute(
                            "INSERT INTO bloqueos(bloqueador, bloqueado, creado) VALUES (?1, ?2, ?3) ON CONFLICT DO NOTHING",
                            params![bloqueador, a, ahora],
                        )?;
                        Ok(())
                    }
                }
            })
        })
    }

    /// Avisos que este dispositivo no debe ver: los publicados solo por
    /// dispositivos que bloqueó (si otro vecino también lo reportó, se ve).
    pub fn ocultos(&self, dispositivo: i64) -> rusqlite::Result<HashSet<i64>> {
        self.con(|c| {
            c.prepare_cached(
                "SELECT DISTINCT r.incidente_id FROM bloqueos b JOIN reportes r ON r.dispositivo_id = b.bloqueado
                 WHERE b.bloqueador = ?1
                   AND NOT EXISTS (
                     SELECT 1 FROM reportes o WHERE o.incidente_id = r.incidente_id
                       AND o.dispositivo_id NOT IN (SELECT bloqueado FROM bloqueos WHERE bloqueador = ?1))",
            )?
            .query_map([dispositivo], |r| r.get(0))?
            .collect()
        })
    }

    /// Filas que todavía mencionan a un dispositivo (para comprobar el borrado).
    pub fn rastros(&self, dispositivo: i64) -> rusqlite::Result<i64> {
        self.con(|c| {
            c.query_row(
                "SELECT (SELECT COUNT(*) FROM dispositivos WHERE id = ?1)
                      + (SELECT COUNT(*) FROM reportes WHERE dispositivo_id = ?1)
                      + (SELECT COUNT(*) FROM votos WHERE dispositivo_id = ?1)
                      + (SELECT COUNT(*) FROM denuncias WHERE dispositivo_id = ?1)
                      + (SELECT COUNT(*) FROM bloqueos WHERE bloqueador = ?1 OR bloqueado = ?1)",
                [dispositivo],
                |r| r.get(0),
            )
        })
    }
}

pub fn rutas() -> Router<Estado> {
    Router::new()
        .route("/incidentes/{id}/denuncias", post(denunciar))
        .route("/bloqueos", post(bloquear))
}

#[derive(Deserialize)]
struct NuevaDenuncia {
    motivo: String,
}

/// Responde lo mismo sea la primera denuncia o una repetida, y nunca cuántas
/// lleva el aviso ni quién más lo denunció.
async fn denunciar(
    State(e): State<Estado>,
    Dispositivo(d): Dispositivo,
    IpLimite(ip): IpLimite,
    Path(id): Path<i64>,
    Json(b): Json<NuevaDenuncia>,
) -> Result<(StatusCode, Json<serde_json::Value>), ErrorApi> {
    limitar(&e.limites.denuncias, d)?;
    let motivo = Motivo::desde_clave(&b.motivo).ok_or_else(|| ErrorApi::new(StatusCode::BAD_REQUEST, "Motivo desconocido"))?;
    let db = e.db.clone();
    let t = ahora();
    let red = e.defensa.red(ip);
    if bloqueante(move || db.denunciar(d, id, motivo, &red, t)).await?? {
        tracing::info!("aviso {id} en revisión por denuncias");
    }
    Ok((StatusCode::ACCEPTED, Json(serde_json::json!({ "recibida": true }))))
}

#[derive(Deserialize)]
struct NuevoBloqueo {
    incidente: i64,
}

async fn bloquear(State(e): State<Estado>, Dispositivo(d): Dispositivo, Json(b): Json<NuevoBloqueo>) -> Result<StatusCode, ErrorApi> {
    limitar(&e.limites.bloqueos, d)?;
    let db = e.db.clone();
    let t = ahora();
    bloqueante(move || db.bloquear(d, b.incidente, t)).await??;
    Ok(StatusCode::NO_CONTENT)
}
