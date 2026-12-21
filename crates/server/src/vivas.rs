//! Cupo de conexiones en vivo (SSE): cada una ocupa memoria mientras dura, así
//! que hay un tope total y otro por dirección. El de dirección es holgado
//! porque los celulares de una misma compañía suelen salir por la misma IP.
//!
//! Las direcciones viven solo en memoria y se olvidan al cerrar la conexión.

use crate::api::ErrorApi;
use axum::http::StatusCode;
use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Arc, Mutex, MutexGuard};

pub const TOTAL: usize = 5000;
pub const POR_IP: u32 = 300;

#[derive(Default)]
struct Cuenta {
    total: usize,
    por_ip: HashMap<IpAddr, u32>,
}

pub struct Vivas {
    cuenta: Mutex<Cuenta>,
    max_total: usize,
    max_ip: u32,
}

impl Vivas {
    pub fn nuevas(max_total: usize, max_ip: u32) -> Vivas {
        Vivas { cuenta: Mutex::default(), max_total, max_ip }
    }

    /// SOSPECHOSO_MAX_VIVAS y SOSPECHOSO_MAX_VIVAS_IP cambian los topes.
    pub fn desde_entorno() -> Vivas {
        let n = |k: &str| std::env::var(k).ok().and_then(|v| v.trim().parse::<u32>().ok()).filter(|n| *n > 0);
        Vivas::nuevas(n("SOSPECHOSO_MAX_VIVAS").map_or(TOTAL, |n| n as usize), n("SOSPECHOSO_MAX_VIVAS_IP").unwrap_or(POR_IP))
    }

    fn cuenta(&self) -> MutexGuard<'_, Cuenta> {
        self.cuenta.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn abiertas(&self) -> usize {
        self.cuenta().total
    }

    /// El cupo se devuelve solo al soltar el valor (cuando se corta la conexión).
    pub fn entrar(self: &Arc<Self>, ip: Option<IpAddr>) -> Result<Cupo, ErrorApi> {
        // Desde el propio equipo no se cuenta por dirección: sería un proxy local sin configurar.
        let ip = ip.filter(|i| !i.is_loopback());
        let mut c = self.cuenta();
        if c.total >= self.max_total {
            return Err(ErrorApi::new(StatusCode::SERVICE_UNAVAILABLE, "El servidor está lleno por ahora. La lista de avisos sigue funcionando."));
        }
        if let Some(ip) = ip {
            let n = c.por_ip.entry(ip).or_insert(0);
            if *n >= self.max_ip {
                return Err(ErrorApi::new(StatusCode::TOO_MANY_REQUESTS, "Hay demasiadas conexiones en vivo desde tu red."));
            }
            *n += 1;
        }
        c.total += 1;
        drop(c);
        Ok(Cupo { vivas: self.clone(), ip })
    }
}

pub struct Cupo {
    vivas: Arc<Vivas>,
    ip: Option<IpAddr>,
}

impl Drop for Cupo {
    fn drop(&mut self) {
        let mut c = self.vivas.cuenta();
        c.total = c.total.saturating_sub(1);
        if let Some(ip) = self.ip
            && let Some(n) = c.por_ip.get_mut(&ip)
        {
            *n = n.saturating_sub(1);
            if *n == 0 {
                c.por_ip.remove(&ip);
            }
        }
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn topes_y_devolucion() {
        let v = Arc::new(Vivas::nuevas(3, 2));
        let a: Option<IpAddr> = Some([200, 1, 1, 1].into());
        let b: Option<IpAddr> = Some([200, 1, 1, 2].into());
        let c1 = v.entrar(a).ok().unwrap();
        let _c2 = v.entrar(a).ok().unwrap();
        assert!(v.entrar(a).is_err(), "tope por dirección");
        let _c3 = v.entrar(b).ok().unwrap();
        assert!(v.entrar(b).is_err(), "tope total");
        drop(c1);
        assert_eq!(v.abiertas(), 2);
        let c4 = v.entrar(a).ok().unwrap();
        drop((_c2, _c3, c4));
        assert_eq!(v.abiertas(), 0);
        assert!(v.cuenta().por_ip.is_empty(), "no quedan direcciones en memoria");
    }

    #[test]
    fn el_propio_equipo_solo_cuenta_en_el_total() {
        let v = Arc::new(Vivas::nuevas(3, 1));
        let yo: Option<IpAddr> = Some([127, 0, 0, 1].into());
        let _c: Vec<Cupo> = (0..3).map(|_| v.entrar(yo).ok().unwrap()).collect();
        assert!(v.entrar(None).is_err());
    }
}
