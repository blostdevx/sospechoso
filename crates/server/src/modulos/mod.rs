//! Funciones agregadas como módulos. Cada una trae sus rutas (bajo /api/v1)
//! y su esquema, y vive en su propio archivo para que se puedan desarrollar
//! en paralelo sin pisarse.

pub mod direcciones;
pub mod mapa;
pub mod operador;
pub mod push;
pub mod viajes;
pub mod comunidad;
pub mod feria;
pub mod fotos;
pub mod grupos;

use crate::estado::Estado;
use axum::Router;
use rusqlite::Connection;

pub fn rutas() -> Router<Estado> {
    Router::new()
        .merge(mapa::rutas())
        .merge(direcciones::rutas())
        .merge(viajes::rutas())
        .merge(comunidad::rutas())
        .merge(grupos::rutas())
        .merge(fotos::rutas())
        .merge(push::rutas())
        .merge(feria::rutas())
        .merge(operador::rutas())
        .merge(crate::identidad::rutas())
}

/// Se corre una vez al abrir la base. Usa CREATE TABLE IF NOT EXISTS y claves
/// foráneas con ON DELETE CASCADE hacia dispositivos(id): así «Borrar mis datos»
/// borra también lo de cada módulo.
pub fn esquema(c: &Connection) -> rusqlite::Result<()> {
    mapa::esquema(c)?;
    viajes::esquema(c)?;
    comunidad::esquema(c)?;
    grupos::esquema(c)?;
    fotos::esquema(c)?;
    push::esquema(c)?;
    feria::esquema(c)?;
    operador::esquema(c)?;
    // Al final: los cargos de junta apuntan a grupo_miembros.
    crate::identidad::esquema(c)?;
    Ok(())
}
