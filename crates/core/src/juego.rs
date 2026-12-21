//! Gamificación que premia precisión y ayuda, nunca la cantidad de reportes.
//!
//! Premiar reportes por montón empuja a reportar personas por cómo se ven.
//! Aquí los puntos llegan cuando otros vecinos confirman que tenías razón,
//! cuando desmientes una falsa alarma o cuando ayudas (mascotas, luminarias).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Accion {
    ReporteConfirmado,
    ReporteDescartado,
    ConfirmacionAcertada,
    ConfirmacionErrada,
    DesmentidoAcertado,
    MascotaReencontrada,
    ArregloVerificado,
    PrimerAviso,
}

pub fn puntos(accion: Accion) -> i64 {
    match accion {
        Accion::ReporteConfirmado => 10,
        // Equivocarse de buena fe no resta puntos: lo refleja la reputación.
        Accion::ReporteDescartado => 0,
        Accion::ConfirmacionAcertada => 5,
        Accion::ConfirmacionErrada => 0,
        Accion::DesmentidoAcertado => 8,
        Accion::MascotaReencontrada => 20,
        Accion::ArregloVerificado => 6,
        Accion::PrimerAviso => 3,
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Historial {
    pub reportes_confirmados: u32,
    pub reportes_descartados: u32,
    pub confirmaciones_acertadas: u32,
    pub confirmaciones_erradas: u32,
    pub desmentidos_acertados: u32,
    pub mascotas: u32,
    pub arreglos: u32,
}

impl Historial {
    pub fn registrar(&mut self, accion: Accion) {
        match accion {
            Accion::ReporteConfirmado => self.reportes_confirmados += 1,
            Accion::ReporteDescartado => self.reportes_descartados += 1,
            Accion::ConfirmacionAcertada => self.confirmaciones_acertadas += 1,
            Accion::ConfirmacionErrada => self.confirmaciones_erradas += 1,
            Accion::DesmentidoAcertado => self.desmentidos_acertados += 1,
            Accion::MascotaReencontrada => self.mascotas += 1,
            Accion::ArregloVerificado => self.arreglos += 1,
            Accion::PrimerAviso => {}
        }
    }

    /// Reputación entre 0,5 y 1,5: cuánto pesa tu palabra al confirmar.
    /// Empieza en 1 y se mueve con la precisión, con suavizado para pocos datos.
    pub fn reputacion(&self) -> f64 {
        let aciertos = (self.reportes_confirmados + self.confirmaciones_acertadas + self.desmentidos_acertados) as f64;
        let errores = (self.reportes_descartados + self.confirmaciones_erradas) as f64;
        let precision = (aciertos + 2.0) / (aciertos + errores + 4.0);
        (0.5 + precision).clamp(0.5, 1.5)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Nivel {
    VecinoNuevo,
    VecinoConocido,
    VecinoConfiable,
    VecinoPulento,
    LeyendaDelBarrio,
}

impl Nivel {
    pub fn desde_puntos(puntos: i64) -> Nivel {
        match puntos {
            p if p >= 600 => Nivel::LeyendaDelBarrio,
            p if p >= 250 => Nivel::VecinoPulento,
            p if p >= 100 => Nivel::VecinoConfiable,
            p if p >= 30 => Nivel::VecinoConocido,
            _ => Nivel::VecinoNuevo,
        }
    }

    pub fn nombre(self) -> &'static str {
        match self {
            Nivel::VecinoNuevo => "Vecino nuevo",
            Nivel::VecinoConocido => "Vecino conocido",
            Nivel::VecinoConfiable => "Vecino confiable",
            Nivel::VecinoPulento => "Vecino pulento",
            Nivel::LeyendaDelBarrio => "Leyenda del barrio",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Logro {
    OjoDeLince,
    Calma,
    Rescatista,
    Farol,
    PalabraDeOro,
}

impl Logro {
    pub fn nombre(self) -> &'static str {
        match self {
            Logro::OjoDeLince => "Ojo de lince",
            Logro::Calma => "Mente fría",
            Logro::Rescatista => "Rescatista",
            Logro::Farol => "Farol del barrio",
            Logro::PalabraDeOro => "Palabra de oro",
        }
    }

    pub fn descripcion(self) -> &'static str {
        match self {
            Logro::OjoDeLince => "5 confirmaciones acertadas",
            Logro::Calma => "3 falsas alarmas desmentidas a tiempo",
            Logro::Rescatista => "Ayudaste a que una mascota volviera a casa",
            Logro::Farol => "3 arreglos del barrio verificados",
            Logro::PalabraDeOro => "10 reportes confirmados sin ninguna falsa alarma",
        }
    }
}

pub fn logros(h: &Historial) -> Vec<Logro> {
    let mut out = Vec::new();
    if h.confirmaciones_acertadas >= 5 {
        out.push(Logro::OjoDeLince);
    }
    if h.desmentidos_acertados >= 3 {
        out.push(Logro::Calma);
    }
    if h.mascotas >= 1 {
        out.push(Logro::Rescatista);
    }
    if h.arreglos >= 3 {
        out.push(Logro::Farol);
    }
    if h.reportes_confirmados >= 10 && h.reportes_descartados == 0 {
        out.push(Logro::PalabraDeOro);
    }
    out
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn reportar_mucho_no_da_puntos_por_si_solo() {
        assert_eq!(puntos(Accion::PrimerAviso), 3);
        assert_eq!(puntos(Accion::ReporteDescartado), 0, "la falsa alarma honesta no se castiga");
        assert_eq!(puntos(Accion::ConfirmacionErrada), 0);
        assert!(puntos(Accion::ReporteConfirmado) > 0);
    }

    #[test]
    fn reputacion_sube_con_precision_y_baja_con_errores() {
        let nuevo = Historial::default();
        assert!((nuevo.reputacion() - 1.0).abs() < 1e-9);
        let preciso = Historial { reportes_confirmados: 20, ..Default::default() };
        let errado = Historial { reportes_descartados: 20, ..Default::default() };
        assert!(preciso.reputacion() > 1.3);
        assert!(errado.reputacion() < 0.7);
        assert!(errado.reputacion() >= 0.5);
    }

    #[test]
    fn niveles_y_logros() {
        assert_eq!(Nivel::desde_puntos(0), Nivel::VecinoNuevo);
        assert_eq!(Nivel::desde_puntos(260), Nivel::VecinoPulento);
        let h = Historial { mascotas: 1, confirmaciones_acertadas: 5, ..Default::default() };
        let l = logros(&h);
        assert!(l.contains(&Logro::Rescatista) && l.contains(&Logro::OjoDeLince));
    }
}
