//! Límite de ritmo por dispositivo (cubeta de fichas), contra spam y abuso.

use std::collections::HashMap;
use std::hash::Hash;

/// Tope de claves: quien inventa claves no debe poder llenar la memoria.
const MAX_CLAVES: usize = 100_000;

#[derive(Debug, Clone, Copy)]
pub struct Cubeta {
    pub capacidad: f64,
    pub por_segundo: f64,
}

#[derive(Debug)]
pub struct Limitador<K> {
    regla: Cubeta,
    estado: HashMap<K, (f64, f64)>,
}

impl<K: Eq + Hash> Limitador<K> {
    pub fn new(regla: Cubeta) -> Self {
        Limitador { regla, estado: HashMap::new() }
    }

    /// `ahora` en segundos (con decimales). Devuelve si se permite la acción.
    pub fn permitir(&mut self, clave: K, ahora: f64) -> bool {
        let regla = self.regla;
        if self.estado.len() >= MAX_CLAVES && !self.estado.contains_key(&clave) {
            self.hacer_lugar(ahora);
        }
        let (fichas, ultimo) = self.estado.entry(clave).or_insert((regla.capacidad, ahora));
        *fichas = (*fichas + (ahora - *ultimo).max(0.0) * regla.por_segundo).min(regla.capacidad);
        *ultimo = ahora;
        if *fichas >= 1.0 {
            *fichas -= 1.0;
            true
        } else {
            false
        }
    }

    /// Saca las claves que ya recuperaron todo (olvidarlas no cambia nada) y, si
    /// no alcanza, la mitad con el uso más antiguo.
    fn hacer_lugar(&mut self, ahora: f64) {
        let r = self.regla;
        self.estado.retain(|_, (fichas, ultimo)| *fichas + (ahora - *ultimo) * r.por_segundo < r.capacidad);
        if self.estado.len() >= MAX_CLAVES {
            let mut usos: Vec<f64> = self.estado.values().map(|v| v.1).collect();
            let (_, corte, _) = usos.select_nth_unstable_by(MAX_CLAVES / 2, f64::total_cmp);
            let corte = *corte;
            self.estado.retain(|_, v| v.1 > corte);
        }
    }

    /// Libera memoria de claves inactivas.
    pub fn limpiar(&mut self, ahora: f64, inactivo_seg: f64) {
        self.estado.retain(|_, (_, ultimo)| ahora - *ultimo < inactivo_seg);
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn la_memoria_tiene_tope() {
        let mut l = Limitador::new(Cubeta { capacidad: 2.0, por_segundo: 0.001 });
        for i in 0..(MAX_CLAVES + 500) {
            l.permitir(i, i as f64 * 0.001);
        }
        assert!(l.estado.len() <= MAX_CLAVES);
        assert!(l.estado.contains_key(&(MAX_CLAVES + 499)));
    }

    #[test]
    fn limita_y_recupera() {
        let mut l = Limitador::new(Cubeta { capacidad: 3.0, por_segundo: 1.0 / 60.0 });
        assert!(l.permitir("a", 0.0));
        assert!(l.permitir("a", 0.0));
        assert!(l.permitir("a", 0.0));
        assert!(!l.permitir("a", 1.0));
        assert!(l.permitir("b", 1.0));
        assert!(l.permitir("a", 61.0));
        l.limpiar(10_000.0, 60.0);
        assert!(l.estado.is_empty());
    }
}
