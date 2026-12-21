//! Clasificación por palabras clave, sin red.

use sospechoso_core::texto::{contiene_frase, normalizar};
use sospechoso_core::Categoria;

/// Orden importa: lo más grave primero.
const MAPA: &[(Categoria, &[&str])] = &[
    (Categoria::Disparos, &["balazo", "balazos", "disparo", "disparos", "balacera", "tiroteo", "baleo", "tiros"]),
    (Categoria::Incendio, &["incendio", "fuego", "humo", "se quema", "quemando", "llamas"]),
    (Categoria::Accidente, &["choque", "chocaron", "atropello", "atropellaron", "accidente", "volcamiento", "herido", "heridos"]),
    (Categoria::Encerrona, &["encerrona", "portonazo", "me encerraron", "le cerraron el paso", "nos cerraron el paso"]),
    (Categoria::RoboEnCurso, &["asalto", "asaltando", "me estan robando", "estan robando", "robando ahora", "entraron a robar"]),
    (Categoria::Violencia, &["pelea", "peleando", "golpeando", "agrediendo", "agresion", "le estan pegando", "violencia", "cuchillo"]),
    (Categoria::RoboVehiculo, &["robaron el auto", "robaron mi auto", "robaron la camioneta", "auto robado", "moto robada", "robaron la moto", "se llevaron el auto"]),
    (Categoria::Robo, &["me robaron", "nos robaron", "robaron", "robo", "hurto", "se llevaron"]),
    (Categoria::MascotaEncontrada, &["perro encontrado", "gato encontrado", "encontre un perro", "encontre un gato", "aparecio un perro", "aparecio un gato", "perrito encontrado"]),
    (Categoria::MascotaPerdida, &["perro perdido", "gato perdido", "se perdio", "se escapo", "busco a mi", "mascota", "perrita", "perrito", "gatito"]),
    (Categoria::ServicioCortado, &["sin luz", "corte de luz", "se corto la luz", "sin agua", "corte de agua", "se corto el agua", "apagon"]),
    (Categoria::Luminaria, &["luminaria", "poste", "foco", "luz de la calle", "calle oscura", "plaza oscura"]),
    (Categoria::Basural, &["basura", "basural", "microbasural", "escombros", "colchones", "botaron"]),
    (Categoria::Ruidos, &["ruido", "ruidos", "musica fuerte", "fiesta", "carrete", "gritos toda la noche"]),
];

pub fn clasificar(texto: &str) -> Categoria {
    let norm = normalizar(texto);
    for (categoria, claves) in MAPA {
        if claves.iter().any(|c| contiene_frase(&norm, c)) {
            return *categoria;
        }
    }
    let veredicto = sospechoso_core::moderacion::revisar(texto, Categoria::ConductaRara);
    let describe_algo = !veredicto
        .hallazgos
        .iter()
        .any(|h| h.motivo == sospechoso_core::moderacion::Motivo::SinConducta);
    if describe_algo { Categoria::ConductaRara } else { Categoria::Otro }
}

/// Limpieza mínima de un dictado: muletillas al inicio y espacios.
pub fn limpiar(texto: &str) -> String {
    let mut t = texto.trim().to_string();
    for muletilla in ["oye ", "oiga ", "hola ", "eh ", "ya ", "weon ", "wn "] {
        if t.to_lowercase().starts_with(muletilla) {
            t = t[muletilla.len()..].trim_start().to_string();
        }
    }
    let mut chars = t.chars();
    match chars.next() {
        Some(primera) => primera.to_uppercase().chain(chars).collect(),
        None => t,
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn clasifica_casos_tipicos() {
        assert_eq!(clasificar("Hay humo saliendo de una casa"), Categoria::Incendio);
        assert_eq!(clasificar("me robaron la bici del antejardín"), Categoria::Robo);
        assert_eq!(clasificar("Se escapó mi perrita café"), Categoria::MascotaPerdida);
        assert_eq!(clasificar("encerrona en la esquina, rápido"), Categoria::Encerrona);
        assert_eq!(clasificar("dos personas intentando abrir autos"), Categoria::ConductaRara);
        assert_eq!(clasificar("hola"), Categoria::Otro);
    }

    #[test]
    fn limpia_muletillas() {
        assert_eq!(limpiar("oye  se cortó la luz"), "Se cortó la luz");
    }
}
