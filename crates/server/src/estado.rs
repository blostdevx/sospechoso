use crate::db::Db;
use sospechoso_ai::Asistente;
use sospechoso_core::limitador::{Cubeta, Limitador};
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::broadcast;

#[derive(Clone)]
pub struct Estado {
    pub db: Db,
    pub asistente: Arc<Asistente>,
    pub eventos: broadcast::Sender<crate::api::EventoVivo>,
    pub limites: Arc<Limites>,
    pub vivas: Arc<crate::vivas::Vivas>,
    pub defensa: Arc<crate::defensa::Defensa>,
}

pub struct Limites {
    pub reportes: Mutex<Limitador<i64>>,
    pub votos: Mutex<Limitador<i64>>,
    pub ordenar: Mutex<Limitador<i64>>,
    pub altas: Mutex<Limitador<IpAddr>>,
    pub bajas: Mutex<Limitador<IpAddr>>,
    pub denuncias: Mutex<Limitador<i64>>,
    pub bloqueos: Mutex<Limitador<i64>>,
}

pub fn ahora() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

pub fn ahora_f() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

impl Estado {
    pub fn abrir(ruta: &str) -> Result<Estado, rusqlite::Error> {
        Ok(Estado::con(Db::abrir(ruta)?, Asistente::desde_entorno()))
    }

    pub fn con(db: Db, asistente: Asistente) -> Estado {
        let (eventos, _) = broadcast::channel(256);
        Estado {
            db,
            asistente: Arc::new(asistente),
            eventos,
            defensa: Arc::new(crate::defensa::Defensa::desde_entorno()),
            vivas: Arc::new(crate::vivas::Vivas::desde_entorno()),
            limites: Arc::new(Limites {
                reportes: Mutex::new(Limitador::new(Cubeta { capacidad: 5.0, por_segundo: 1.0 / 1200.0 })),
                votos: Mutex::new(Limitador::new(Cubeta { capacidad: 30.0, por_segundo: 1.0 / 20.0 })),
                ordenar: Mutex::new(Limitador::new(Cubeta { capacidad: 10.0, por_segundo: 1.0 / 60.0 })),
                // Pasado esto no se cierra la puerta: se pide prueba de trabajo (defensa.rs).
                altas: Mutex::new(Limitador::new(Cubeta { capacidad: 10.0, por_segundo: 1.0 / 300.0 })),
                // «Borrar mis datos» borra en cascada: nadie necesita hacerlo seguido.
                bajas: Mutex::new(Limitador::new(Cubeta { capacidad: 5.0, por_segundo: 1.0 / 900.0 })),
                denuncias: Mutex::new(Limitador::new(Cubeta { capacidad: 10.0, por_segundo: 1.0 / 120.0 })),
                bloqueos: Mutex::new(Limitador::new(Cubeta { capacidad: 10.0, por_segundo: 1.0 / 120.0 })),
            }),
        }
    }

    /// Cada minuto: liquida incidentes cerrados (puntos y reputación),
    /// borra datos viejos y libera memoria de los limitadores.
    pub fn lanzar_mantencion(&self) {
        let estado = self.clone();
        tokio::spawn(async move {
            let mut intervalo = tokio::time::interval(std::time::Duration::from_secs(60));
            loop {
                intervalo.tick().await;
                let db = estado.db.clone();
                let r = tokio::task::spawn_blocking(move || {
                    let t = ahora();
                    db.liquidar(t)?;
                    crate::modulos::operador::mantencion(&db, t)?;
                    db.olvidar(t)
                })
                .await;
                if let Ok(Err(e)) = r {
                    tracing::warn!("mantención: {e}");
                }
                let db = estado.db.clone();
                let _ = tokio::task::spawn_blocking(move || crate::modulos::fotos::limpiar(&db, ahora())).await;
                let db = estado.db.clone();
                let _ = tokio::task::spawn_blocking(move || db.con(|c| crate::modulos::viajes::olvidar(c, ahora()))).await;
                let db = estado.db.clone();
                let _ = tokio::task::spawn_blocking(move || db.con(|c| crate::identidad::olvidar(c, ahora()))).await;
                estado.defensa.limpiar();
                let t = ahora_f();
                for l in [&estado.limites.reportes, &estado.limites.votos, &estado.limites.ordenar, &estado.limites.denuncias, &estado.limites.bloqueos] {
                    if let Ok(mut l) = l.lock() {
                        l.limpiar(t, 3600.0);
                    }
                }
                for l in [&estado.limites.altas, &estado.limites.bajas] {
                    if let Ok(mut l) = l.lock() {
                        l.limpiar(t, 5400.0);
                    }
                }
            }
        });
    }
}
