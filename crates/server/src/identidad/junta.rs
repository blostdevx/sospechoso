//! Cargos de una junta de vecinos o grupo (alcance: ese grupo).
//!
//! El cargo va por miembro (dispositivo con alias), así funciona también sin
//! cuenta para el vecino común. Los cargos con poder (presidencia, secretaría y
//! tesorería) solo se dan a quien tiene el teléfono ligado a una cuenta con MFA,
//! y lo sensible (sacar, traspasar, cambiar el código, asignar cargos) pide
//! step-up de esa cuenta. Quien administra el grupo en grupos.rs (admin = 1) es
//! la presidencia mientras no tenga otro cargo escrito aquí.

use super::roles::{Cargo, Permiso};
use super::sesion::{Contexto, StepUp};
use super::{Falla, Res, bloq, cuenta_de_dispositivo};
use crate::api::Dispositivo;
use crate::estado::{Estado, ahora};
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get};
use axum::{Json, Router};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

pub fn rutas() -> Router<Estado> {
    Router::new()
        .route("/identidad/grupos/{id}/cargos", get(listar).post(asignar))
        .route("/identidad/grupos/{id}/cargos/{miembro}", delete(quitar))
}

/// El cargo de un miembro. Úsalo desde grupos.rs en \`puede\`.
pub fn cargo_de(c: &Connection, miembro: i64, admin: bool, t: i64) -> rusqlite::Result<Cargo> {
    let escrito: Option<String> = c
        .query_row("SELECT cargo FROM grupo_cargos WHERE miembro_id = ?1 AND (vence IS NULL OR vence > ?2)", params![miembro, t], |r| r.get(0))
        .optional()?;
    Ok(match escrito.as_deref().and_then(Cargo::desde) {
        Some(c) => c,
        None if admin => Cargo::Presidente,
        None => Cargo::Miembro,
    })
}

/// Para lo sensible: ¿la sesión reforzada es de la cuenta ligada a este dispositivo?
pub fn paso_valido(c: &Connection, dispositivo: i64, paso: Option<&StepUp>) -> rusqlite::Result<bool> {
    Ok(match paso {
        Some(StepUp(s)) => cuenta_de_dispositivo(c, dispositivo)? == Some(s.cuenta),
        None => false,
    })
}

fn yo_en(c: &Connection, grupo: i64, d: i64) -> Res<(i64, Cargo)> {
    let fila: Option<(i64, bool)> = c
        .query_row("SELECT id, admin FROM grupo_miembros WHERE grupo_id = ?1 AND dispositivo_id = ?2", params![grupo, d], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    let (m, admin) = fila.ok_or_else(|| Falla::new(StatusCode::NOT_FOUND, "no_miembro", "No eres parte de este grupo o el grupo ya no existe."))?;
    Ok((m, cargo_de(c, m, admin, ahora())?))
}

async fn listar(State(e): State<Estado>, Dispositivo(d): Dispositivo, Path(grupo): Path<i64>) -> Res<Json<Value>> {
    let db = e.db.clone();
    let v = bloq(move || {
        db.con(|c| -> Res<Value> {
            let (_, yo) = yo_en(c, grupo, d)?;
            let t = ahora();
            let filas: Vec<(i64, String, bool)> = c
                .prepare_cached("SELECT id, alias, admin FROM grupo_miembros WHERE grupo_id = ?1 ORDER BY unido, id")?
                .query_map([grupo], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                .collect::<rusqlite::Result<_>>()?;
            let mut lista = Vec::new();
            for (m, alias, admin) in filas {
                let cargo = cargo_de(c, m, admin, t)?;
                lista.push(json!({ "miembro": m, "alias": alias, "cargo": cargo.clave(), "nombre": cargo.nombre() }));
            }
            Ok(json!({ "yo": { "cargo": yo.clave(), "permisos": yo.permisos() }, "miembros": lista }))
        })
    })
    .await??;
    Ok(Json(v))
}

#[derive(Deserialize)]
struct Asignar {
    miembro: i64,
    cargo: String,
    vence_dias: Option<i64>,
}

async fn asignar(State(e): State<Estado>, ctx: Contexto, Dispositivo(d): Dispositivo, paso: StepUp, Path(grupo): Path<i64>, Json(b): Json<Asignar>) -> Res<Json<Value>> {
    let cargo = Cargo::desde(&b.cargo).filter(|c| *c != Cargo::Presidente).ok_or_else(|| Falla::mala("Ese cargo no existe. La presidencia se pasa con «Traspasar»."))?;
    let db = e.db.clone();
    let t = ahora();
    bloq(move || {
        db.con(|c| {
            crate::db::transaccion(c, |c| -> Res<Json<Value>> {
                let (yo, mio) = yo_en(c, grupo, d)?;
                if !mio.puede(Permiso::AsignarCargos) {
                    return Err(Falla::prohibido("Solo la presidencia del grupo asigna cargos."));
                }
                if !paso_valido(c, d, Some(&paso))? {
                    return Err(Falla::prohibido("Confirma con la cuenta ligada a este teléfono."));
                }
                if b.miembro == yo {
                    return Err(Falla::prohibido("Nadie se asigna un cargo a sí mismo."));
                }
                let destino: Option<i64> = c
                    .query_row("SELECT dispositivo_id FROM grupo_miembros WHERE id = ?1 AND grupo_id = ?2", params![b.miembro, grupo], |r| r.get(0))
                    .optional()?;
                let destino = destino.ok_or_else(|| Falla::new(StatusCode::NOT_FOUND, "no_existe", "Ese vecino no está en el grupo."))?;
                if cargo.con_poder() && cuenta_de_dispositivo(c, destino)?.is_none() {
                    return Err(Falla::new(StatusCode::CONFLICT, "sin_cuenta", "Para ese cargo, la persona necesita una cuenta con verificación en dos pasos ligada a su teléfono."));
                }
                let vence = b.vence_dias.filter(|x| (1..=1460).contains(x)).map(|x| t + x * 86_400);
                c.execute(
                    "INSERT INTO grupo_cargos(miembro_id, grupo_id, cargo, otorgado_por, creado, vence) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                     ON CONFLICT(miembro_id) DO UPDATE SET cargo = excluded.cargo, otorgado_por = excluded.otorgado_por, creado = excluded.creado, vence = excluded.vence",
                    params![b.miembro, grupo, cargo.clave(), paso.0.cuenta, t, vence],
                )?;
                super::cuentas::anotar(c, Some(paso.0.cuenta), &paso.0.huella(), "junta.cargo_asignado", None, json!({ "grupo": grupo, "miembro": b.miembro, "cargo": cargo.clave() }), &ctx, t)?;
                Ok(Json(json!({ "cargo": cargo.clave(), "nombre": cargo.nombre() })))
            })
        })
    })
    .await?
}

async fn quitar(State(e): State<Estado>, ctx: Contexto, Dispositivo(d): Dispositivo, paso: Option<StepUp>, Path((grupo, miembro)): Path<(i64, i64)>) -> Res<StatusCode> {
    let db = e.db.clone();
    let t = ahora();
    bloq(move || {
        db.con(|c| -> Res<()> {
            let (yo, mio) = yo_en(c, grupo, d)?;
            // Renunciar al propio cargo no pide nada más; quitar uno ajeno, presidencia y step-up.
            if miembro != yo && !(mio.puede(Permiso::AsignarCargos) && paso_valido(c, d, paso.as_ref())?) {
                return Err(Falla::prohibido("Solo la presidencia, confirmando con su cuenta, quita cargos."));
            }
            if c.execute("DELETE FROM grupo_cargos WHERE miembro_id = ?1 AND grupo_id = ?2", params![miembro, grupo])? == 0 {
                return Err(Falla::new(StatusCode::NOT_FOUND, "no_existe", "Ese vecino no tenía cargo."));
            }
            let actor = paso.as_ref().map(|p| p.0.cuenta);
            let huella = paso.as_ref().map(|p| p.0.huella()).unwrap_or_default();
            super::cuentas::anotar(c, actor, &huella, "junta.cargo_quitado", None, json!({ "grupo": grupo, "miembro": miembro }), &ctx, t)?;
            Ok(())
        })
    })
    .await??;
    Ok(StatusCode::NO_CONTENT)
}
