//! Resumen semanal de la cuadra: contexto en vez de alarma.
//!
//! Las apps de vigilancia inflan la sensación de peligro mostrando cada
//! incidente suelto. El resumen compara con lo normal del barrio y destaca
//! también lo bueno (mascotas que volvieron, luminarias arregladas).

use crate::incidente::Estado;
use crate::{Categoria, Familia};
use serde::Serialize;
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Tendencia {
    MasTranquila,
    Normal,
    MasMovida,
    SinHistoria,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Resumen {
    pub total: u32,
    pub normal: Option<f64>,
    pub tendencia: Tendencia,
    pub titular: String,
    pub detalle: Vec<String>,
    pub buenas_noticias: u32,
    pub consejo: Option<&'static str>,
}

/// `semana`: hechos de esta semana (ya agrupados). `previas`: totales de semanas anteriores.
pub fn resumir(semana: &[(Categoria, Estado)], previas: &[u32]) -> Resumen {
    let validos: Vec<&(Categoria, Estado)> = semana.iter().filter(|(_, e)| *e != Estado::Descartado).collect();
    let total = validos.iter().filter(|(c, _)| c.familia() != Familia::Mascotas || *c == Categoria::MascotaPerdida).count() as u32;
    let buenas = semana
        .iter()
        .filter(|(c, e)| *c == Categoria::MascotaEncontrada || *e == Estado::Resuelto)
        .count() as u32;
    let falsas = semana.iter().filter(|(_, e)| *e == Estado::Descartado).count();

    let normal = (!previas.is_empty()).then(|| previas.iter().sum::<u32>() as f64 / previas.len() as f64);
    let tendencia = match normal {
        None => Tendencia::SinHistoria,
        Some(n) if (total as f64) <= n * 0.8 => Tendencia::MasTranquila,
        Some(n) if (total as f64) >= (n * 1.3).max(n + 2.0) => Tendencia::MasMovida,
        Some(_) => Tendencia::Normal,
    };

    let avisos = if total == 1 { "1 aviso".to_string() } else { format!("{total} avisos") };
    let titular = match (tendencia, normal) {
        (Tendencia::MasTranquila, Some(n)) => format!("Semana más tranquila que lo normal: {avisos} (lo normal son {:.0})", n),
        (Tendencia::MasMovida, Some(n)) => format!("Semana más movida: {avisos} (lo normal son {:.0})", n),
        (Tendencia::Normal, Some(n)) => format!("Semana normal: {avisos} (lo normal son {:.0})", n),
        _ => format!("{avisos} esta semana"),
    };

    let mut por_categoria: BTreeMap<Categoria, u32> = BTreeMap::new();
    for (c, _) in &validos {
        *por_categoria.entry(*c).or_default() += 1;
    }
    let mut orden: Vec<(Categoria, u32)> = por_categoria.into_iter().collect();
    orden.sort_by_key(|&(c, n)| (std::cmp::Reverse(n), c.nombre()));
    let mut detalle: Vec<String> = orden
        .iter()
        .take(4)
        .map(|(c, n)| format!("{}: {}", c.nombre(), n))
        .collect();
    if falsas > 0 {
        detalle.push(if falsas == 1 {
            "1 falsa alarma desmentida por vecinos".to_string()
        } else {
            format!("{falsas} falsas alarmas desmentidas por vecinos")
        });
    }

    let consejo = if tendencia == Tendencia::MasMovida {
        Some(consejo_para(&orden))
    } else {
        None
    };

    Resumen { total, normal, tendencia, titular, detalle, buenas_noticias: buenas, consejo }
}

/// Consejos de prevención situacional (iluminación, cuidado del espacio común).
fn consejo_para(orden: &[(Categoria, u32)]) -> &'static str {
    match orden.first().map(|(c, _)| *c) {
        Some(Categoria::Robo | Categoria::RoboEnCurso | Categoria::ConductaRara) => {
            "Coordinen con la junta de vecinos: revisar luminarias y puntos ciegos ayuda más que vigilar personas."
        }
        Some(Categoria::RoboVehiculo) => "Estacionen en lugares iluminados y avisen al municipio de los puntos oscuros.",
        Some(Categoria::Luminaria | Categoria::Basural) => "Junten los reportes y llévenlos al municipio: varios vecinos pesan más.",
        Some(Categoria::Ruidos) => "Conversar con la junta suele resolver más que reportar.",
        _ => "Cuídense entre vecinos y confirmen antes de compartir.",
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn semana_tranquila() {
        let semana = vec![(Categoria::Robo, Estado::Confirmado), (Categoria::Luminaria, Estado::SinConfirmar)];
        let r = resumir(&semana, &[5, 6, 4]);
        assert_eq!(r.tendencia, Tendencia::MasTranquila);
        assert!(r.titular.contains("más tranquila"));
        assert!(r.consejo.is_none());
    }

    #[test]
    fn falsas_alarmas_no_cuentan() {
        let semana = vec![(Categoria::Disparos, Estado::Descartado); 5];
        let r = resumir(&semana, &[2, 2]);
        assert_eq!(r.total, 0);
        assert!(r.detalle.iter().any(|d| d.contains("falsa")));
    }

    #[test]
    fn semana_movida_trae_consejo() {
        let semana = vec![(Categoria::Robo, Estado::Confirmado); 9];
        let r = resumir(&semana, &[3, 4, 3]);
        assert_eq!(r.tendencia, Tendencia::MasMovida);
        assert!(r.consejo.is_some());
    }

    #[test]
    fn buenas_noticias_se_cuentan() {
        let semana = vec![(Categoria::MascotaEncontrada, Estado::Confirmado), (Categoria::Luminaria, Estado::Resuelto)];
        assert_eq!(resumir(&semana, &[]).buenas_noticias, 2);
        assert_eq!(resumir(&semana, &[]).tendencia, Tendencia::SinHistoria);
    }
}
