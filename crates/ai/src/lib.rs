//! Asistente de SOSpechoso: ordena un aviso dictado o escrito a la rápida.
//!
//! Tres motores:
//! - **Reglas** (por defecto): sin red, sin enviar datos a nadie.
//! - **Claude** (opcional, `--features claude` y `SOSPECHOSO_IA=claude`): entiende mejor el lenguaje
//!   coloquial y reescribe en clave de conductas.
//! - **Groq** (opcional, `SOSPECHOSO_IA=groq`): lo mismo, con un modelo abierto.
//!
//! Pase lo que pase, el resultado vuelve a revisarse con el moderador por reglas
//! del núcleo, y la persona confirma antes de publicar: la IA nunca publica sola.

#[cfg(feature = "claude")]
mod claude;
mod groq;
mod indicaciones;
mod reglas;

use serde::Serialize;
use sospechoso_core::moderacion::{self, Veredicto};
use sospechoso_core::Categoria;

#[cfg(feature = "claude")]
pub use claude::Claude;
pub use groq::Groq;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Ordenado {
    pub categoria: Categoria,
    /// Propuesta de texto: conductas, sin señas de personas ni datos personales.
    pub texto: String,
    pub urgente: bool,
    /// Qué motor lo produjo: "reglas", "claude" o "groq".
    pub motor: &'static str,
    /// Revisión del moderador sobre la propuesta.
    pub veredicto: Veredicto,
}

pub enum Asistente {
    Reglas,
    #[cfg(feature = "claude")]
    Claude(Claude),
    Groq(Groq),
}

impl Asistente {
    /// Lee `SOSPECHOSO_IA` (`claude`, `groq` o `reglas`) y `SOSPECHOSO_MODELO`.
    pub fn desde_entorno() -> Asistente {
        match std::env::var("SOSPECHOSO_IA").as_deref() {
            #[cfg(feature = "claude")]
            Ok("claude") => match Claude::desde_entorno() {
                Ok(c) => Asistente::Claude(c),
                Err(e) => {
                    tracing::warn!("IA desactivada: no hay credenciales de Claude ({e})");
                    Asistente::Reglas
                }
            },
            Ok("groq") => match Groq::desde_entorno() {
                Ok(g) => Asistente::Groq(g),
                Err(e) => {
                    tracing::warn!("IA desactivada: Groq no está listo ({e})");
                    Asistente::Reglas
                }
            },
            _ => Asistente::Reglas,
        }
    }

    pub fn motor(&self) -> &'static str {
        match self {
            Asistente::Reglas => "reglas",
            #[cfg(feature = "claude")]
            Asistente::Claude(_) => "claude",
            Asistente::Groq(_) => "groq",
        }
    }

    /// Nunca falla: si la IA no responde, rechaza o propone algo inválido, usa reglas.
    pub async fn ordenar(&self, texto: &str, sugerida: Option<Categoria>) -> Ordenado {
        if !matches!(self, Asistente::Reglas) {
            // A la IA solo le llega el texto con teléfonos, RUT, correos y patentes ya ocultos.
            let filtrado = moderacion::revisar(texto, Categoria::Otro).texto_publico;
            let respuesta = match self {
                #[cfg(feature = "claude")]
                Asistente::Claude(c) => c.ordenar(&filtrado, sugerida).await,
                Asistente::Groq(g) => g.ordenar(&filtrado, sugerida).await,
                Asistente::Reglas => Err("sin IA".into()),
            };
            match respuesta {
                Ok((categoria, propuesta, urgente)) => {
                    let veredicto = moderacion::revisar(&propuesta, categoria);
                    if veredicto.permitido {
                        return Ordenado { categoria, texto: veredicto.texto_publico.clone(), urgente, motor: self.motor(), veredicto };
                    }
                    tracing::info!("la propuesta de la IA no pasó la moderación; uso reglas");
                }
                Err(e) => tracing::warn!("IA ({}) no disponible: {e}", self.motor()),
            }
        }
        let categoria = sugerida.unwrap_or_else(|| reglas::clasificar(texto));
        let propuesta = reglas::limpiar(texto);
        let veredicto = moderacion::revisar(&propuesta, categoria);
        Ordenado {
            categoria,
            texto: veredicto.texto_publico.clone(),
            urgente: categoria.es_urgente(),
            motor: "reglas",
            veredicto,
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[tokio::test]
    async fn reglas_ordenan_un_dictado() {
        let a = Asistente::Reglas;
        let o = a.ordenar("oye están tirando balazos en la esquina de mi casa", None).await;
        assert_eq!(o.categoria, Categoria::Disparos);
        assert!(o.urgente);
        assert_eq!(o.motor, "reglas");
    }

    #[tokio::test]
    async fn categoria_sugerida_manda() {
        let a = Asistente::Reglas;
        let o = a.ordenar("se cortó la luz en todo el pasaje", Some(Categoria::ServicioCortado)).await;
        assert_eq!(o.categoria, Categoria::ServicioCortado);
    }
}
