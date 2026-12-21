//! Qué se puede reportar. No existe la categoría "persona sospechosa":
//! se reportan conductas y problemas del barrio, nunca personas.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Categoria {
    RoboEnCurso,
    Robo,
    RoboVehiculo,
    /// Te cierran el paso con otro auto para robarte el tuyo.
    Encerrona,
    Disparos,
    Incendio,
    Accidente,
    Violencia,
    ConductaRara,
    Ruidos,
    MascotaPerdida,
    MascotaEncontrada,
    Luminaria,
    Basural,
    ServicioCortado,
    Otro,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Familia {
    Delito,
    Emergencia,
    Convivencia,
    Mascotas,
    Barrio,
}

impl Categoria {
    pub const TODAS: [Categoria; 16] = [
        Categoria::RoboEnCurso,
        Categoria::Robo,
        Categoria::RoboVehiculo,
        Categoria::Encerrona,
        Categoria::Disparos,
        Categoria::Incendio,
        Categoria::Accidente,
        Categoria::Violencia,
        Categoria::ConductaRara,
        Categoria::Ruidos,
        Categoria::MascotaPerdida,
        Categoria::MascotaEncontrada,
        Categoria::Luminaria,
        Categoria::Basural,
        Categoria::ServicioCortado,
        Categoria::Otro,
    ];

    pub fn clave(self) -> &'static str {
        match self {
            Categoria::RoboEnCurso => "robo_en_curso",
            Categoria::Robo => "robo",
            Categoria::RoboVehiculo => "robo_vehiculo",
            Categoria::Encerrona => "encerrona",
            Categoria::Disparos => "disparos",
            Categoria::Incendio => "incendio",
            Categoria::Accidente => "accidente",
            Categoria::Violencia => "violencia",
            Categoria::ConductaRara => "conducta_rara",
            Categoria::Ruidos => "ruidos",
            Categoria::MascotaPerdida => "mascota_perdida",
            Categoria::MascotaEncontrada => "mascota_encontrada",
            Categoria::Luminaria => "luminaria",
            Categoria::Basural => "basural",
            Categoria::ServicioCortado => "servicio_cortado",
            Categoria::Otro => "otro",
        }
    }

    pub fn desde_clave(clave: &str) -> Option<Categoria> {
        Categoria::TODAS.into_iter().find(|c| c.clave() == clave)
    }

    pub fn nombre(self) -> &'static str {
        match self {
            Categoria::RoboEnCurso => "Robo en curso",
            Categoria::Robo => "Robo (ya pasó)",
            Categoria::RoboVehiculo => "Robo de vehículo",
            Categoria::Encerrona => "Encerrona",
            Categoria::Disparos => "Disparos",
            Categoria::Incendio => "Incendio",
            Categoria::Accidente => "Accidente",
            Categoria::Violencia => "Pelea o violencia",
            Categoria::ConductaRara => "Algo raro está pasando",
            Categoria::Ruidos => "Ruidos molestos",
            Categoria::MascotaPerdida => "Mascota perdida",
            Categoria::MascotaEncontrada => "Mascota encontrada",
            Categoria::Luminaria => "Luminaria apagada",
            Categoria::Basural => "Microbasural",
            Categoria::ServicioCortado => "Corte de luz o agua",
            Categoria::Otro => "Otro",
        }
    }

    pub fn familia(self) -> Familia {
        match self {
            Categoria::RoboEnCurso
            | Categoria::Robo
            | Categoria::RoboVehiculo
            | Categoria::Encerrona
            | Categoria::Disparos
            | Categoria::Violencia
            | Categoria::ConductaRara => Familia::Delito,
            Categoria::Incendio | Categoria::Accidente => Familia::Emergencia,
            Categoria::Ruidos => Familia::Convivencia,
            Categoria::MascotaPerdida | Categoria::MascotaEncontrada => Familia::Mascotas,
            Categoria::Luminaria
            | Categoria::Basural
            | Categoria::ServicioCortado
            | Categoria::Otro => Familia::Barrio,
        }
    }

    /// Si es urgente, la app muestra primero el botón para llamar.
    pub fn es_urgente(self) -> bool {
        matches!(
            self,
            Categoria::RoboEnCurso
                | Categoria::Encerrona
                | Categoria::Disparos
                | Categoria::Incendio
                | Categoria::Accidente
                | Categoria::Violencia
        )
    }

    /// Notifica al instante a los vecinos cercanos (el resto llega al resumen).
    pub fn avisa_al_instante(self) -> bool {
        self.es_urgente() || matches!(self, Categoria::RoboVehiculo | Categoria::MascotaPerdida)
    }

    /// Ventana en minutos para considerar que dos reportes son el mismo hecho.
    pub fn ventana_min(self) -> i64 {
        match self {
            Categoria::Disparos | Categoria::RoboEnCurso | Categoria::Encerrona | Categoria::Violencia => 30,
            Categoria::Incendio | Categoria::Accidente => 90,
            Categoria::ConductaRara | Categoria::Ruidos => 60,
            Categoria::Robo | Categoria::RoboVehiculo => 180,
            Categoria::MascotaPerdida | Categoria::MascotaEncontrada => 72 * 60,
            Categoria::Luminaria | Categoria::Basural | Categoria::ServicioCortado => 14 * 24 * 60,
            Categoria::Otro => 60,
        }
    }

    /// Radio en metros para agrupar reportes del mismo hecho.
    pub fn radio_m(self) -> f64 {
        match self {
            Categoria::Disparos => 600.0,
            // El auto se mueve: dos avisos a pocas cuadras suelen ser la misma encerrona.
            Categoria::Incendio | Categoria::Encerrona => 400.0,
            Categoria::ServicioCortado => 800.0,
            Categoria::Ruidos => 200.0,
            Categoria::Luminaria | Categoria::Basural => 60.0,
            Categoria::MascotaPerdida | Categoria::MascotaEncontrada => 1500.0,
            _ => 250.0,
        }
    }

    /// Cuánto tiempo sigue visible un incidente sin novedades.
    pub fn vida_horas(self) -> i64 {
        match self.familia() {
            Familia::Delito | Familia::Emergencia | Familia::Convivencia => 12,
            Familia::Mascotas => 7 * 24,
            Familia::Barrio => 30 * 24,
        }
    }

    /// Solo en robo de vehículo y encerrona se puede publicar la patente
    /// (la del auto robado, para que los vecinos lo reconozcan).
    pub fn permite_patente(self) -> bool {
        matches!(self, Categoria::RoboVehiculo | Categoria::Encerrona)
    }

    /// Exige describir una acción concreta.
    pub fn exige_conducta(self) -> bool {
        matches!(self, Categoria::ConductaRara)
    }

    /// Las señas físicas solo tienen sentido mientras el peligro está activo,
    /// y aun así la app sugiere dárselas a Carabineros.
    pub fn tolera_senas(self) -> bool {
        matches!(self, Categoria::RoboEnCurso | Categoria::Violencia | Categoria::Disparos)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn claves_ida_y_vuelta() {
        for c in Categoria::TODAS {
            assert_eq!(Categoria::desde_clave(c.clave()), Some(c));
            let json = serde_json::to_string(&c).unwrap();
            assert_eq!(json, format!("\"{}\"", c.clave()));
        }
        assert_eq!(Categoria::desde_clave("persona_sospechosa"), None);
    }

    #[test]
    fn urgentes_avisan_al_instante() {
        for c in Categoria::TODAS {
            if c.es_urgente() {
                assert!(c.avisa_al_instante());
            }
        }
        assert!(!Categoria::Luminaria.avisa_al_instante());
    }

    #[test]
    fn encerrona_es_delito_urgente_con_patente() {
        let c = Categoria::Encerrona;
        assert_eq!(Categoria::desde_clave("encerrona"), Some(c));
        assert_eq!(c.familia(), Familia::Delito);
        assert!(c.es_urgente());
        assert!(c.avisa_al_instante());
        assert!(c.permite_patente());
        assert!(!c.exige_conducta());
        assert_eq!(c.vida_horas(), 12);
        assert_eq!(crate::emergencia::numeros_para(c)[0].numero, "133");
    }

    #[test]
    fn encerrona_publica_la_patente_y_el_auto() {
        use crate::moderacion::revisar;
        // Lo que arma la app con un toque y los datos opcionales del auto.
        let v = revisar("Encerrona recién en este sector. Auto Toyota gris, patente GHTX45.", Categoria::Encerrona);
        assert!(v.permitido, "{v:?}");
        assert!(v.texto_publico.contains("GHTX45"), "{}", v.texto_publico);
        let negro = revisar("Encerrona recién en este sector. Auto Hyundai negro, patente BBCL21.", Categoria::Encerrona);
        assert!(negro.permitido, "{negro:?}");
        // Sin escribir nada más: el texto corto basta porque es urgente.
        assert!(revisar("Encerrona", Categoria::Encerrona).permitido);
        // En otra categoría la patente se sigue ocultando.
        assert!(!revisar("Auto GHTX45 estacionado hace días", Categoria::Basural).texto_publico.contains("GHTX45"));
    }

    #[test]
    fn encerrona_no_abre_la_puerta_al_perfilamiento() {
        let v = crate::moderacion::revisar("Encerrona, eran unos venezolanos", Categoria::Encerrona);
        assert!(!v.permitido, "{v:?}");
    }
}
