//! Núcleo de SOSpechoso: reglas puras, sin red ni base de datos.
//!
//! Todo lo que decide qué se publica, cómo se agrupan los reportes y cuánta
//! confianza merecen vive aquí, para poder probarlo a fondo y reutilizarlo
//! en el servidor, en la app o en WASM.

pub mod categoria;
pub mod emergencia;
pub mod geo;
pub mod incidente;
pub mod juego;
pub mod limitador;
pub mod moderacion;
pub mod resumen;
pub mod texto;

pub use categoria::{Categoria, Familia};
pub use geo::Punto;
