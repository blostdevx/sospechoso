//! Números de emergencia de Chile. La app nunca reemplaza la llamada.

use crate::Categoria;
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Numero {
    pub nombre: &'static str,
    pub numero: &'static str,
    pub cuando: &'static str,
}

pub const CARABINEROS: Numero = Numero { nombre: "Carabineros", numero: "133", cuando: "Delito en curso o peligro" };
pub const SAMU: Numero = Numero { nombre: "SAMU (ambulancia)", numero: "131", cuando: "Personas heridas o enfermas" };
pub const BOMBEROS: Numero = Numero { nombre: "Bomberos", numero: "132", cuando: "Fuego, humo o rescate" };
pub const PDI: Numero = Numero { nombre: "PDI", numero: "134", cuando: "Investigación de delitos" };
pub const DENUNCIA_SEGURO: Numero = Numero {
    nombre: "Denuncia Seguro (anónimo)",
    numero: "*4242",
    cuando: "Si sabes quién fue: denuncia sin dar tu nombre",
};

/// Qué números mostrar, en orden, para cada categoría.
pub fn numeros_para(categoria: Categoria) -> Vec<Numero> {
    match categoria {
        Categoria::RoboEnCurso | Categoria::Encerrona | Categoria::Violencia | Categoria::Disparos => vec![CARABINEROS, SAMU],
        Categoria::Incendio => vec![BOMBEROS, SAMU],
        Categoria::Accidente => vec![SAMU, CARABINEROS, BOMBEROS],
        Categoria::Robo | Categoria::RoboVehiculo => vec![CARABINEROS, PDI, DENUNCIA_SEGURO],
        Categoria::ConductaRara => vec![CARABINEROS, DENUNCIA_SEGURO],
        _ => vec![],
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn urgentes_tienen_numero() {
        for c in Categoria::TODAS {
            if c.es_urgente() {
                assert!(!numeros_para(c).is_empty(), "{c:?} sin número");
            }
        }
    }

    #[test]
    fn incendio_parte_por_bomberos() {
        assert_eq!(numeros_para(Categoria::Incendio)[0].numero, "132");
    }
}
