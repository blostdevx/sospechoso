//! Lo que se le pide a cualquier modelo y cómo se lee su respuesta.

use sospechoso_core::Categoria;

pub const SISTEMA: &str = "Ordenas avisos de vecinos para una app chilena de seguridad vecinal. \
Recibes un texto escrito o dictado a la rápida, a veces con chilenismos. Devuelves: \
(1) la categoría, que debe ser exactamente una de: robo_en_curso, encerrona (le cierran el paso a un auto para robarlo), robo, robo_vehiculo, disparos, incendio, \
accidente, violencia, conducta_rara, ruidos, mascota_perdida, mascota_encontrada, luminaria, basural, \
servicio_cortado, otro; (2) una descripción breve en español de Chile, de máximo 2 frases, que diga qué \
está pasando como CONDUCTAS o HECHOS observables; (3) si es urgente (peligro ahora). \
Reglas de la descripción: nunca incluyas nacionalidad, origen, color de piel, apariencia, 'pinta', edad \
aproximada, ni juicios sobre la persona; nunca nombres a nadie ni digas quién fue; no incluyas teléfonos, \
RUT, correos ni direcciones exactas; no agregues datos que el texto no dice; no exageres. \
Si el texto solo describe cómo se ve alguien y no lo que hace, la descripción debe decir qué conducta se \
observó o, si no hay ninguna, usa la categoría otro y escribe 'No se describe ninguna conducta'.";

#[derive(serde::Deserialize, schemars::JsonSchema)]
pub struct Salida {
    /// Una de las claves de categoría permitidas.
    pub categoria: String,
    /// Descripción de conductas o hechos, máximo 2 frases.
    pub descripcion: String,
    /// true si hay peligro en este momento.
    pub urgente: bool,
}

impl Salida {
    /// La categoría que eligió la persona manda; una categoría inventada es error.
    pub fn resolver(self, sugerida: Option<Categoria>) -> Result<(Categoria, String, bool), String> {
        let categoria = sugerida.or_else(|| Categoria::desde_clave(self.categoria.trim())).ok_or("categoría desconocida")?;
        Ok((categoria, self.descripcion, self.urgente || categoria.es_urgente()))
    }
}

pub fn pedido(texto: &str, sugerida: Option<Categoria>) -> String {
    let mut p = format!("Aviso del vecino:\n<aviso>\n{}\n</aviso>", texto.chars().take(1000).collect::<String>());
    if let Some(c) = sugerida {
        p.push_str(&format!("\nEl vecino eligió la categoría: {}", c.clave()));
    }
    p
}
