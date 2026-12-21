//! Administración de la instancia: personas, roles con regla de dos personas,
//! auditoría y el enrolamiento del primer administrador.
//!
//! - Nadie se asigna un rol a sí mismo; todo rol de la instancia lo pide un
//!   administrador y lo aprueba otro distinto (ni quien pidió ni quien recibe).
//! - Pedir, aprobar, rechazar y quitar exigen passkey verificada en los últimos
//!   5 minutos (StepUpFuerte) y quedan en la auditoría.
//! - Quien recibe un rol debe tener passkey. Los roles pueden vencer.
//! - El primer administrador entra con un enlace de un solo uso que genera la
//!   consola del servidor (sospechoso-server admin invitar) y vence en 15 min.

use super::auditoria;
use super::cuentas::{anotar, otros_admins};
use super::roles::{self, Alcance, Rol};
use super::sesion::{Contexto, RequierePermiso, Sesion, p};
use super::{Falla, Res, bloq, sha256};
use crate::db::transaccion;
use crate::estado::{Estado, ahora};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

pub const SOLICITUD_SEG: i64 = 72 * 3600;

type Solicitud = (i64, String, String, Option<String>, Option<i64>, i64);

pub fn rutas() -> Router<Estado> {
    Router::new()
        .route("/identidad/matriz", get(matriz))
        .route("/identidad/oficiales", get(oficiales))
        .route("/admin/personas", get(personas))
        .route("/admin/roles", post(pedir_rol))
        .route("/admin/roles/{id}", delete(revocar))
        .route("/admin/solicitudes", get(solicitudes))
        .route("/admin/solicitudes/{id}/aprobar", post(aprobar))
        .route("/admin/solicitudes/{id}/rechazar", post(rechazar))
        .route("/admin/auditoria", get(auditoria_lista))
        .route("/admin/auditoria/verificar", get(verificar))
        .route("/admin/enrolar", post(enrolar))
}

async fn matriz() -> Json<Value> {
    Json(roles::matriz_json())
}

async fn oficiales(State(e): State<Estado>) -> Res<Json<Value>> {
    let db = e.db.clone();
    let v = bloq(move || {
        db.con(|c| -> rusqlite::Result<Vec<Value>> {
            c.prepare_cached("SELECT etiqueta, alcance FROM roles_asignados WHERE rol = 'cuenta_oficial' AND (vence IS NULL OR vence > ?1) ORDER BY etiqueta")?
                .query_map([ahora()], |r| Ok(json!({ "nombre": r.get::<_, Option<String>>(0)?, "alcance": r.get::<_, String>(1)? })))?
                .collect()
        })
    })
    .await??;
    Ok(Json(json!({ "oficiales": v })))
}

#[derive(Deserialize)]
struct Buscar {
    q: Option<String>,
}

async fn personas(State(e): State<Estado>, _: RequierePermiso<p::VerPersonas>, Query(b): Query<Buscar>) -> Res<Json<Value>> {
    let q = b.q.unwrap_or_default().trim().to_lowercase().chars().filter(|c| c.is_alphanumeric() || matches!(c, '.' | '_' | '-')).take(32).collect::<String>();
    let db = e.db.clone();
    let v = bloq(move || {
        db.con(|c| -> rusqlite::Result<Vec<Value>> {
            let t = ahora();
            let filas: Vec<(i64, String, String, i64, i64)> = c
                .prepare_cached(
                    "SELECT k.id, k.usuario, k.estado, k.creada, (SELECT COUNT(*) FROM cuenta_passkeys p WHERE p.cuenta_id = k.id)
                       FROM cuentas k WHERE k.estado != 'pendiente' AND k.usuario_clave LIKE ?1 || '%' ORDER BY k.usuario_clave LIMIT 50",
                )?
                .query_map([&q], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
                .collect::<rusqlite::Result<_>>()?;
            filas
                .into_iter()
                .map(|(id, usuario, estado, creada, pk)| {
                    Ok(json!({ "id": id, "usuario": usuario, "estado": estado, "creada": creada, "con_passkey": pk > 0, "roles": roles::roles_de(c, id, t)? }))
                })
                .collect()
        })
    })
    .await??;
    Ok(Json(json!({ "personas": v })))
}

/// Reglas comunes al pedir y al aprobar: passkey, alcance, separación de funciones.
fn validar_destino(c: &Connection, cuenta: i64, rol: Rol, alcance: &Alcance, t: i64) -> Res<()> {
    let estado: Option<String> = c.query_row("SELECT estado FROM cuentas WHERE id = ?1", [cuenta], |r| r.get(0)).optional()?;
    if estado.as_deref() != Some("activa") {
        return Err(Falla::new(StatusCode::NOT_FOUND, "no_existe", "No hay una cuenta activa con ese nombre."));
    }
    if !rol.admite(alcance) {
        return Err(Falla::mala("Ese cargo no se puede dar con ese alcance (operación municipal pide una comuna)."));
    }
    let pk: bool = c.query_row("SELECT EXISTS(SELECT 1 FROM cuenta_passkeys WHERE cuenta_id = ?1)", [cuenta], |r| r.get(0))?;
    if !pk {
        return Err(Falla::new(StatusCode::CONFLICT, "sin_passkey", "Esa persona necesita una passkey antes de recibir un cargo de administración."));
    }
    for a in roles::roles_de(c, cuenta, t)? {
        if a.rol.incompatible(rol) {
            return Err(Falla::new(StatusCode::CONFLICT, "incompatible", format!("No se puede tener a la vez {} y {}: separamos esas funciones.", a.rol.nombre(), rol.nombre())));
        }
        if a.rol == rol && a.alcance == alcance.texto() {
            return Err(Falla::new(StatusCode::CONFLICT, "repetido", "Esa persona ya tiene ese cargo."));
        }
    }
    Ok(())
}

#[derive(Deserialize)]
struct PedirRol {
    usuario: String,
    rol: String,
    alcance: Option<String>,
    etiqueta: Option<String>,
    vence_dias: Option<i64>,
}

async fn pedir_rol(State(e): State<Estado>, ctx: Contexto, a: RequierePermiso<p::AsignarRoles>, Json(b): Json<PedirRol>) -> Res<(StatusCode, Json<Value>)> {
    let s = a.0;
    let t = ahora();
    s.exigir_refuerzo_fuerte(t)?;
    let rol = Rol::desde(&b.rol).ok_or_else(|| Falla::mala("Ese cargo no existe."))?;
    let alcance = Alcance::leer(b.alcance.as_deref().unwrap_or("")).ok_or_else(|| Falla::mala("Revisa el alcance (por ejemplo, comuna:Ñuñoa)."))?;
    let etiqueta = b.etiqueta.map(|x| x.chars().filter(|c| !c.is_control()).take(60).collect::<String>().trim().to_string()).filter(|x| !x.is_empty());
    if rol == Rol::CuentaOficial && etiqueta.as_ref().is_none_or(|x| x.chars().count() < 3) {
        return Err(Falla::mala("Una cuenta oficial necesita su nombre visible (por ejemplo, Municipalidad de Ñuñoa)."));
    }
    let vence = b.vence_dias.filter(|d| (1..=730).contains(d)).map(|d| t + d * 86_400);
    let usuario = b.usuario.trim().to_lowercase();
    let db = e.db.clone();
    let id = bloq(move || {
        db.con(|c| {
            transaccion(c, |c| -> Res<i64> {
                let cuenta: i64 = c
                    .query_row("SELECT id FROM cuentas WHERE usuario_clave = ?1", [&usuario], |r| r.get(0))
                    .optional()?
                    .ok_or_else(|| Falla::new(StatusCode::NOT_FOUND, "no_existe", "No hay una cuenta activa con ese nombre."))?;
                if cuenta == s.cuenta {
                    return Err(Falla::prohibido("Nadie se asigna un cargo a sí mismo: pídeselo a otra persona que administre."));
                }
                validar_destino(c, cuenta, rol, &alcance, t)?;
                let ya: bool = c.query_row(
                    "SELECT EXISTS(SELECT 1 FROM solicitudes_rol WHERE cuenta_id = ?1 AND rol = ?2 AND alcance = ?3 AND estado = 'pendiente' AND caduca > ?4)",
                    params![cuenta, rol.clave(), alcance.texto(), t],
                    |r| r.get(0),
                )?;
                if ya {
                    return Err(Falla::new(StatusCode::CONFLICT, "repetido", "Ya hay una solicitud igual esperando aprobación."));
                }
                c.execute(
                    "INSERT INTO solicitudes_rol(cuenta_id, rol, alcance, etiqueta, vence, pedido_por, creado, caduca) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                    params![cuenta, rol.clave(), alcance.texto(), etiqueta, vence, s.cuenta, t, t + SOLICITUD_SEG],
                )?;
                let id = c.last_insert_rowid();
                anotar(c, Some(s.cuenta), &s.huella(), "rol.solicitado", Some(cuenta), json!({ "solicitud": id, "rol": rol.clave(), "alcance": alcance.texto(), "vence": vence }), &ctx, t)?;
                Ok(id)
            })
        })
    })
    .await??;
    Ok((StatusCode::ACCEPTED, Json(json!({ "solicitud": id, "estado": "pendiente", "mensaje": "Listo. Otra persona que administre tiene que aprobarlo." }))))
}

async fn solicitudes(State(e): State<Estado>, a: RequierePermiso<p::AprobarRoles>) -> Res<Json<Value>> {
    let (db, yo) = (e.db.clone(), a.0.cuenta);
    let v = bloq(move || {
        db.con(|c| -> rusqlite::Result<Vec<Value>> {
            c.prepare_cached(
                "SELECT s.id, s.rol, s.alcance, s.etiqueta, s.vence, s.creado, s.caduca, k.usuario, p.usuario, s.pedido_por, s.cuenta_id
                   FROM solicitudes_rol s JOIN cuentas k ON k.id = s.cuenta_id LEFT JOIN cuentas p ON p.id = s.pedido_por
                  WHERE s.estado = 'pendiente' AND s.caduca > ?1 ORDER BY s.id",
            )?
            .query_map([ahora()], |r| {
                let (pedido, destino): (i64, i64) = (r.get(9)?, r.get(10)?);
                Ok(json!({
                    "id": r.get::<_, i64>(0)?, "rol": r.get::<_, String>(1)?, "alcance": r.get::<_, String>(2)?, "etiqueta": r.get::<_, Option<String>>(3)?,
                    "vence": r.get::<_, Option<i64>>(4)?, "creado": r.get::<_, i64>(5)?, "caduca": r.get::<_, i64>(6)?,
                    "usuario": r.get::<_, String>(7)?, "pedido_por": r.get::<_, Option<String>>(8)?,
                    "puedes_aprobar": pedido != yo && destino != yo,
                }))
            })?
            .collect()
        })
    })
    .await??;
    Ok(Json(json!({ "solicitudes": v })))
}

async fn resolver(e: Estado, ctx: Contexto, s: Sesion, id: i64, aprobar: bool) -> Res<Json<Value>> {
    let t = ahora();
    s.exigir_refuerzo_fuerte(t)?;
    let db = e.db.clone();
    bloq(move || {
        db.con(|c| {
            transaccion(c, |c| -> Res<Json<Value>> {
                let fila: Option<Solicitud> = c
                    .query_row(
                        "SELECT cuenta_id, rol, alcance, etiqueta, vence, pedido_por FROM solicitudes_rol WHERE id = ?1 AND estado = 'pendiente' AND caduca > ?2",
                        params![id, t],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
                    )
                    .optional()?;
                let (cuenta, rol, alcance, etiqueta, vence, pedido) = fila.ok_or_else(|| Falla::new(StatusCode::NOT_FOUND, "no_existe", "Esa solicitud ya no está pendiente."))?;
                if s.cuenta == cuenta {
                    return Err(Falla::prohibido("No puedes resolver una solicitud sobre tu propia cuenta."));
                }
                if aprobar && s.cuenta == pedido {
                    return Err(Falla::prohibido("La aprueba otra persona: la regla es de dos personas."));
                }
                let (rol_e, alc) = (Rol::desde(&rol).ok_or_else(Falla::interna)?, Alcance::leer(&alcance).ok_or_else(Falla::interna)?);
                if aprobar {
                    validar_destino(c, cuenta, rol_e, &alc, t)?;
                    c.execute(
                        "INSERT INTO roles_asignados(cuenta_id, rol, alcance, etiqueta, otorgado_por, aprobado_por, creado, vence) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                        params![cuenta, rol, alcance, etiqueta, pedido, s.cuenta, t, vence],
                    )?;
                }
                let estado = if aprobar { "aprobada" } else { "rechazada" };
                c.execute("UPDATE solicitudes_rol SET estado = ?2, resuelto_por = ?3, resuelto = ?4 WHERE id = ?1", params![id, estado, s.cuenta, t])?;
                // El rol nuevo acorta los plazos: se cierran las sesiones de esa cuenta.
                if aprobar {
                    c.execute("DELETE FROM sesiones WHERE cuenta_id = ?1", [cuenta])?;
                }
                let accion = if aprobar { "rol.aprobado" } else { "rol.rechazado" };
                anotar(c, Some(s.cuenta), &s.huella(), accion, Some(cuenta), json!({ "solicitud": id, "rol": rol, "alcance": alcance, "pedido_por": pedido }), &ctx, t)?;
                Ok(Json(json!({ "estado": estado })))
            })
        })
    })
    .await?
}

async fn aprobar(State(e): State<Estado>, ctx: Contexto, a: RequierePermiso<p::AprobarRoles>, Path(id): Path<i64>) -> Res<Json<Value>> {
    resolver(e, ctx, a.0, id, true).await
}

async fn rechazar(State(e): State<Estado>, ctx: Contexto, a: RequierePermiso<p::AprobarRoles>, Path(id): Path<i64>) -> Res<Json<Value>> {
    resolver(e, ctx, a.0, id, false).await
}

async fn revocar(State(e): State<Estado>, ctx: Contexto, a: RequierePermiso<p::RevocarRoles>, Path(id): Path<i64>) -> Res<StatusCode> {
    let s = a.0;
    let t = ahora();
    s.exigir_refuerzo_fuerte(t)?;
    let db = e.db.clone();
    bloq(move || {
        db.con(|c| {
            transaccion(c, |c| -> Res<()> {
                let (cuenta, rol, alcance): (i64, String, String) = c
                    .query_row("SELECT cuenta_id, rol, alcance FROM roles_asignados WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                    .optional()?
                    .ok_or_else(|| Falla::new(StatusCode::NOT_FOUND, "no_existe", "Ese cargo ya no existe."))?;
                if rol == Rol::Administrador.clave() && otros_admins(c, cuenta, t)? == 0 {
                    return Err(Falla::new(StatusCode::CONFLICT, "ultimo_admin", "No se puede quitar a la última persona que administra."));
                }
                c.execute("DELETE FROM roles_asignados WHERE id = ?1", [id])?;
                c.execute("DELETE FROM sesiones WHERE cuenta_id = ?1 AND id != ?2", params![cuenta, s.id])?;
                anotar(c, Some(s.cuenta), &s.huella(), "rol.revocado", Some(cuenta), json!({ "rol": rol, "alcance": alcance }), &ctx, t)?;
                Ok(())
            })
        })
    })
    .await??;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct Pagina {
    antes: Option<i64>,
    limite: Option<i64>,
    cuenta: Option<i64>,
}

async fn auditoria_lista(State(e): State<Estado>, _: RequierePermiso<p::VerAuditoria>, Query(q): Query<Pagina>) -> Res<Json<Value>> {
    let db = e.db.clone();
    let v = bloq(move || db.con(|c| auditoria::listar(c, q.antes, q.limite.unwrap_or(50), q.cuenta))).await??;
    Ok(Json(json!({ "filas": v })))
}

async fn verificar(State(e): State<Estado>, _: RequierePermiso<p::VerificarAuditoria>) -> Res<Json<auditoria::Verificacion>> {
    let db = e.db.clone();
    Ok(Json(bloq(move || db.con(auditoria::verificar)).await??))
}

#[derive(Deserialize)]
struct Enrolar {
    token: String,
}

async fn enrolar(State(e): State<Estado>, ctx: Contexto, s: Sesion, Json(b): Json<Enrolar>) -> Res<Json<Value>> {
    let t = ahora();
    s.exigir_refuerzo_fuerte(t)?;
    let token = b.token.trim().to_string();
    let hash = sha256(token.as_bytes()).to_vec();
    let db = e.db.clone();
    bloq(move || {
        db.con(|c| {
            transaccion(c, |c| -> Res<Json<Value>> {
                let malo = || Falla::new(StatusCode::NOT_FOUND, "enlace", "Ese enlace no sirve o ya venció. Pide uno nuevo en la consola del servidor.");
                let rol: String = c
                    .query_row("SELECT rol FROM invitaciones_admin WHERE hash = ?1 AND usada IS NULL AND vence > ?2", params![hash, t], |r| r.get(0))
                    .optional()?
                    .ok_or_else(malo)?;
                let rol_e = Rol::desde(&rol).ok_or_else(malo)?;
                validar_destino(c, s.cuenta, rol_e, &Alcance::Instancia, t)?;
                c.execute("UPDATE invitaciones_admin SET usada = ?2, usada_por = ?3 WHERE hash = ?1", params![hash, t, s.cuenta])?;
                c.execute("INSERT INTO roles_asignados(cuenta_id, rol, alcance, creado) VALUES (?1, ?2, '', ?3)", params![s.cuenta, rol, t])?;
                anotar(c, Some(s.cuenta), &s.huella(), "rol.enrolado_consola", Some(s.cuenta), json!({ "rol": rol }), &ctx, t)?;
                Ok(Json(json!({ "rol": rol, "nombre": rol_e.nombre() })))
            })
        })
    })
    .await?
}
