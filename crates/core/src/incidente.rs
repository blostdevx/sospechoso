//! Agrupar reportes del mismo hecho y estimar cuánta confianza merecen.
//!
//! Como en Waze: varios vecinos confirman o desmienten, y lo que nadie
//! confirma caduca solo. Así se frenan los rumores y las falsas alarmas.

use crate::{Categoria, Punto};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Incidente {
    pub id: i64,
    pub categoria: Categoria,
    /// Ubicación pública (difuminada).
    pub centro: Punto,
    pub creado: i64,
    pub actualizado: i64,
    /// Vecinos distintos que reportaron.
    pub reporteros: u32,
    pub confirmaciones: u32,
    pub desmentidos: u32,
    pub resuelto: bool,
    /// Suma de la reputación de quienes reportaron y confirmaron.
    pub peso: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Estado {
    SinConfirmar,
    Probable,
    Confirmado,
    Descartado,
    Resuelto,
    Caducado,
}

impl Estado {
    pub fn activo(self) -> bool {
        matches!(self, Estado::SinConfirmar | Estado::Probable | Estado::Confirmado)
    }

    pub fn etiqueta(self) -> &'static str {
        match self {
            Estado::SinConfirmar => "Sin confirmar",
            Estado::Probable => "Probable",
            Estado::Confirmado => "Confirmado por vecinos",
            Estado::Descartado => "Falsa alarma",
            Estado::Resuelto => "Resuelto",
            Estado::Caducado => "Ya pasó",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Voto {
    LoVi,
    FalsaAlarma,
    Resuelto,
}

impl Incidente {
    /// Confianza entre 0 y 1. Pesa más quien reporta con precisión histórica.
    pub fn confianza(&self) -> f64 {
        let a_favor = self.peso.max(self.reporteros as f64 * 0.5) + self.confirmaciones as f64 * 0.6;
        let en_contra = self.desmentidos as f64 * 0.9;
        let bruto = 0.25 + 0.22 * a_favor - 0.3 * en_contra;
        bruto.clamp(0.0, 1.0)
    }

    pub fn estado(&self, ahora: i64) -> Estado {
        if self.resuelto {
            return Estado::Resuelto;
        }
        let apoyo = self.reporteros + self.confirmaciones;
        if self.desmentidos >= 2 && self.desmentidos >= apoyo {
            return Estado::Descartado;
        }
        if ahora - self.actualizado > self.categoria.vida_horas() * 3600 {
            return Estado::Caducado;
        }
        match self.confianza() {
            c if c >= 0.75 => Estado::Confirmado,
            c if c >= 0.5 => Estado::Probable,
            c if c < 0.1 => Estado::Descartado,
            _ => Estado::SinConfirmar,
        }
    }

    /// ¿Este reporte nuevo es el mismo hecho?
    pub fn acepta(&self, categoria: Categoria, punto: &Punto, momento: i64) -> bool {
        let misma_familia = self.categoria == categoria
            || (self.categoria.familia() == categoria.familia() && self.categoria.es_urgente() == categoria.es_urgente());
        misma_familia
            && !self.resuelto
            && momento - self.actualizado <= self.categoria.ventana_min().max(categoria.ventana_min()) * 60
            && self.centro.distancia_m(punto) <= self.categoria.radio_m().max(categoria.radio_m())
    }
}

/// Elige el incidente abierto más cercano que corresponda al reporte nuevo.
pub fn agrupar<'a>(abiertos: &'a [Incidente], categoria: Categoria, punto: &Punto, momento: i64) -> Option<&'a Incidente> {
    abiertos
        .iter()
        .filter(|i| i.acepta(categoria, punto, momento) && i.estado(momento) != Estado::Descartado)
        .min_by(|a, b| a.centro.distancia_m(punto).total_cmp(&b.centro.distancia_m(punto)))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const AQUI: Punto = Punto { lat: -33.45, lon: -70.6 };
    const HORA: i64 = 3600;

    fn inc(categoria: Categoria) -> Incidente {
        Incidente {
            id: 1,
            categoria,
            centro: AQUI,
            creado: 0,
            actualizado: 0,
            reporteros: 1,
            confirmaciones: 0,
            desmentidos: 0,
            resuelto: false,
            peso: 1.0,
        }
    }

    #[test]
    fn un_solo_reporte_no_esta_confirmado() {
        assert_eq!(inc(Categoria::ConductaRara).estado(60), Estado::SinConfirmar);
    }

    #[test]
    fn confirmaciones_suben_el_estado() {
        let mut i = inc(Categoria::RoboEnCurso);
        i.confirmaciones = 1;
        assert_eq!(i.estado(60), Estado::Probable);
        i.confirmaciones = 3;
        assert_eq!(i.estado(60), Estado::Confirmado);
    }

    #[test]
    fn desmentidos_descartan() {
        let mut i = inc(Categoria::Disparos);
        i.desmentidos = 2;
        assert_eq!(i.estado(60), Estado::Descartado);
        assert!(!i.estado(60).activo());
    }

    #[test]
    fn caduca_sin_novedades() {
        let i = inc(Categoria::ConductaRara);
        assert_eq!(i.estado(13 * HORA), Estado::Caducado);
        let luz = inc(Categoria::Luminaria);
        assert!(luz.estado(13 * HORA).activo());
    }

    #[test]
    fn agrupa_mismo_hecho_cercano() {
        let abiertos = vec![inc(Categoria::Disparos)];
        let cerca = Punto { lat: -33.452, lon: -70.6 };
        assert!(agrupar(&abiertos, Categoria::Disparos, &cerca, 10 * 60).is_some());
        let lejos = Punto { lat: -33.47, lon: -70.6 };
        assert!(agrupar(&abiertos, Categoria::Disparos, &lejos, 10 * 60).is_none());
        assert!(agrupar(&abiertos, Categoria::Disparos, &cerca, 2 * HORA).is_none());
        assert!(agrupar(&abiertos, Categoria::Luminaria, &cerca, 10 * 60).is_none());
    }

    #[test]
    fn familia_urgente_se_agrupa() {
        let abiertos = vec![inc(Categoria::RoboEnCurso)];
        assert!(agrupar(&abiertos, Categoria::Violencia, &AQUI, 60).is_some());
        assert!(agrupar(&abiertos, Categoria::Robo, &AQUI, 60).is_none());
    }

    #[test]
    fn reputacion_alta_pesa_mas() {
        let mut confiable = inc(Categoria::ConductaRara);
        confiable.peso = 1.5;
        let mut nuevo = inc(Categoria::ConductaRara);
        nuevo.peso = 0.5;
        assert!(confiable.confianza() > nuevo.confianza());
    }
}
