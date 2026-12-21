//! Geografía mínima y privacidad de ubicación.

use serde::{Deserialize, Serialize};

const METROS_POR_GRADO: f64 = 111_320.0;
const RADIO_TIERRA_M: f64 = 6_371_000.0;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Punto {
    pub lat: f64,
    pub lon: f64,
}

impl Punto {
    /// Valida rangos. Devuelve None con coordenadas imposibles.
    pub fn new(lat: f64, lon: f64) -> Option<Punto> {
        let valido = lat.is_finite() && lon.is_finite() && (-90.0..=90.0).contains(&lat) && (-180.0..=180.0).contains(&lon);
        valido.then_some(Punto { lat, lon })
    }

    /// Distancia en metros (haversine).
    pub fn distancia_m(&self, otro: &Punto) -> f64 {
        let (la1, la2) = (self.lat.to_radians(), otro.lat.to_radians());
        let dla = la2 - la1;
        let dlo = (otro.lon - self.lon).to_radians();
        let a = (dla / 2.0).sin().powi(2) + la1.cos() * la2.cos() * (dlo / 2.0).sin().powi(2);
        2.0 * RADIO_TIERRA_M * a.sqrt().asin()
    }

    /// Rumbo en grados desde este punto hacia otro (0 = norte, 90 = este).
    pub fn rumbo_grados(&self, otro: &Punto) -> f64 {
        let (la1, la2) = (self.lat.to_radians(), otro.lat.to_radians());
        let dlo = (otro.lon - self.lon).to_radians();
        let y = dlo.sin() * la2.cos();
        let x = la1.cos() * la2.sin() - la1.sin() * la2.cos() * dlo.cos();
        (y.atan2(x).to_degrees() + 360.0) % 360.0
    }

    /// Celda de una grilla de `lado_m` metros. Dos puntos en la misma celda
    /// comparten centro, así nunca se publica la ubicación exacta.
    pub fn celda(&self, lado_m: f64) -> (i64, i64) {
        let dlat = lado_m / METROS_POR_GRADO;
        let fila = (self.lat / dlat).floor() as i64;
        let lat_fila = (fila as f64 + 0.5) * dlat;
        let dlon = lado_m / (METROS_POR_GRADO * lat_fila.to_radians().cos().max(0.01));
        let col = (self.lon / dlon).floor() as i64;
        (fila, col)
    }

    /// Centro de la celda: la ubicación pública de un reporte.
    pub fn difuminar(&self, lado_m: f64) -> Punto {
        let (fila, col) = self.celda(lado_m);
        let dlat = lado_m / METROS_POR_GRADO;
        let lat = (fila as f64 + 0.5) * dlat;
        let dlon = lado_m / (METROS_POR_GRADO * lat.to_radians().cos().max(0.01));
        let lon = (col as f64 + 0.5) * dlon;
        Punto { lat, lon }
    }

    /// Caja aproximada que contiene un círculo de `radio_m`, para consultas.
    pub fn caja(&self, radio_m: f64) -> (f64, f64, f64, f64) {
        let dlat = radio_m / METROS_POR_GRADO;
        let dlon = radio_m / (METROS_POR_GRADO * self.lat.to_radians().cos().max(0.01));
        (self.lat - dlat, self.lat + dlat, self.lon - dlon, self.lon + dlon)
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    const PLAZA_DE_ARMAS: Punto = Punto { lat: -33.4378, lon: -70.6505 };
    const LA_MONEDA: Punto = Punto { lat: -33.4429, lon: -70.6539 };

    #[test]
    fn distancia_conocida() {
        let d = PLAZA_DE_ARMAS.distancia_m(&LA_MONEDA);
        assert!((600.0..700.0).contains(&d), "{d}");
        assert_eq!(PLAZA_DE_ARMAS.distancia_m(&PLAZA_DE_ARMAS), 0.0);
    }

    #[test]
    fn rechaza_coordenadas_imposibles() {
        assert!(Punto::new(91.0, 0.0).is_none());
        assert!(Punto::new(0.0, f64::NAN).is_none());
        assert!(Punto::new(-33.4, -70.6).is_some());
    }

    #[test]
    fn difuminar_esconde_pero_no_aleja() {
        let p = Punto { lat: -33.45678, lon: -70.61234 };
        let q = p.difuminar(150.0);
        assert!(p.distancia_m(&q) <= 110.0, "{}", p.distancia_m(&q));
        assert_ne!(p, q);
        // Vecinos de la misma celda quedan en el mismo punto público.
        let vecino = Punto { lat: p.lat + 0.0001, lon: p.lon + 0.0001 };
        if vecino.celda(150.0) == p.celda(150.0) {
            assert_eq!(vecino.difuminar(150.0), q);
        }
    }

    #[test]
    fn rumbo_norte_y_este() {
        let norte = Punto { lat: PLAZA_DE_ARMAS.lat + 0.01, lon: PLAZA_DE_ARMAS.lon };
        let este = Punto { lat: PLAZA_DE_ARMAS.lat, lon: PLAZA_DE_ARMAS.lon + 0.01 };
        assert!(PLAZA_DE_ARMAS.rumbo_grados(&norte) < 1.0 || PLAZA_DE_ARMAS.rumbo_grados(&norte) > 359.0);
        assert!((PLAZA_DE_ARMAS.rumbo_grados(&este) - 90.0).abs() < 1.0);
    }
}
