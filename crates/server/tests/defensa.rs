//! Ataques de bots y brigadas, con los dispositivos naciendo como en producción.
//! La IP llega por ConnectInfo, igual que en el servidor real.

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sospechoso_ai::Asistente;
use sospechoso_server::api::EventoVivo;
use sospechoso_server::db::Db;
use sospechoso_server::{Estado, crear_app};
use std::net::SocketAddr;
use tower::ServiceExt;

const LAT: f64 = -33.45612;
const LON: f64 = -70.61234;

struct Escena {
    app: Router,
    db: Db,
    vivo: tokio::sync::broadcast::Receiver<EventoVivo>,
}

fn escena() -> Escena {
    let db = Db::en_memoria_estricta();
    let estado = Estado::con(db.clone(), Asistente::Reglas);
    let vivo = estado.eventos.subscribe();
    Escena { app: crear_app(estado), db, vivo }
}

impl Escena {
    async fn llamar(&self, ip: &str, metodo: &str, ruta: &str, token: &str, cuerpo: Option<Value>) -> (StatusCode, Value) {
        let mut req = Request::builder().method(metodo).uri(format!("/api/v1{ruta}"));
        if !token.is_empty() {
            req = req.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        let mut req = match cuerpo {
            Some(c) => req.header(header::CONTENT_TYPE, "application/json").body(Body::from(c.to_string())).unwrap(),
            None => req.body(Body::empty()).unwrap(),
        };
        req.extensions_mut().insert(ConnectInfo(SocketAddr::new(ip.parse().unwrap(), 40000)));
        let res = self.app.clone().oneshot(req).await.unwrap();
        let estado = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        (estado, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    /// Un teléfono recién creado.
    async fn bot(&self, ip: &str) -> String {
        let (s, v) = self.llamar(ip, "POST", "/dispositivos", "", None).await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        v["token"].as_str().unwrap().to_string()
    }

    /// Un vecino con dos días de historia.
    async fn vecino(&self, ip: &str) -> String {
        let t = self.bot(ip).await;
        self.db
            .con(|c| c.execute("UPDATE dispositivos SET creado = creado - 172800 WHERE id = (SELECT MAX(id) FROM dispositivos)", []))
            .unwrap();
        t
    }

    async fn publicar(&self, ip: &str, t: &str, cat: &str, texto: &str, lat: f64, lon: f64) -> i64 {
        let (s, v) = self.llamar(ip, "POST", "/reportes", t, Some(json!({ "categoria": cat, "texto": texto, "lat": lat, "lon": lon }))).await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        v["incidente"]["id"].as_i64().unwrap()
    }

    async fn votar(&self, ip: &str, t: &str, id: i64, voto: &str) -> Value {
        let (s, v) = self.llamar(ip, "POST", &format!("/incidentes/{id}/votos"), t, Some(json!({ "voto": voto, "lat": LAT, "lon": LON }))).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    }

    async fn denunciar(&self, ip: &str, t: &str, id: i64) {
        let (s, v) = self.llamar(ip, "POST", &format!("/incidentes/{id}/denuncias"), t, Some(json!({ "motivo": "falso" }))).await;
        assert_eq!(s, StatusCode::ACCEPTED, "{v}");
    }

    async fn visible(&self, id: i64) -> bool {
        self.llamar("200.50.0.1", "GET", &format!("/incidentes/{id}"), "", None).await.0 == StatusCode::OK
    }

    fn sonaron(&mut self) -> Vec<i64> {
        let mut v = Vec::new();
        while let Ok(e) = self.vivo.try_recv() {
            if e.aviso {
                v.push(e.incidente.id);
            }
        }
        v
    }

    fn retenido(&self, id: i64) -> bool {
        self.db.con(|c| c.query_row("SELECT retenido FROM incidentes WHERE id = ?1", [id], |r| r.get::<_, i64>(0))).unwrap() == 1
    }
}

#[tokio::test]
async fn diez_bots_no_borran_una_emergencia_real() {
    let e = escena();
    let vecina = e.vecino("200.1.0.1").await;
    let id = e.publicar("200.1.0.1", &vecina, "robo_en_curso", "Están asaltando el almacén", LAT, LON).await;
    for i in 0..10 {
        let ip = format!("200.2.{i}.1");
        let b = e.bot(&ip).await;
        let v = e.votar(&ip, &b, id, "falsa_alarma").await;
        assert_eq!(v["desmentidos"], 1, "todos los recién llegados suman uno");
        assert_ne!(v["estado"], "descartado");
        let v = e.votar(&ip, &b, id, "resuelto").await;
        assert_ne!(v["estado"], "resuelto");
    }
}

#[tokio::test]
async fn diez_bots_no_ocultan_un_aviso_pero_llega_al_operador() {
    let e = escena();
    let vecina = e.vecino("200.1.0.1").await;
    let id = e.publicar("200.1.0.1", &vecina, "luminaria", "Poste apagado frente a la plaza", LAT, LON).await;
    for i in 0..10 {
        let ip = format!("200.2.{i}.1");
        let b = e.bot(&ip).await;
        e.denunciar(&ip, &b, id).await;
    }
    assert!(e.visible(id).await);
    // Dos vecinos con historia más todos los nuevos: ahí sí.
    for i in 0..2 {
        let ip = format!("200.3.{i}.1");
        let v = e.vecino(&ip).await;
        e.denunciar(&ip, &v, id).await;
    }
    assert!(!e.visible(id).await);
}

#[tokio::test]
async fn desde_una_misma_red_cuentan_dos() {
    let e = escena();
    let vecina = e.vecino("200.1.0.1").await;
    let id = e.publicar("200.1.0.1", &vecina, "luminaria", "Poste apagado frente a la plaza", LAT, LON).await;
    let mut ultimo = Value::Null;
    for _ in 0..6 {
        let t = e.vecino("200.9.9.9").await;
        ultimo = e.votar("200.9.9.9", &t, id, "lo_vi").await;
    }
    assert_eq!(ultimo["confirmaciones"], 3, "dos por la red y uno por todo el resto");
    let filas: Vec<String> = e
        .db
        .con(|c| {
            c.prepare("SELECT DISTINCT red FROM votos WHERE incidente_id = ?1")?.query_map([id], |r| r.get(0))?.collect::<rusqlite::Result<_>>()
        })
        .unwrap();
    assert_eq!(filas.len(), 1);
    assert!(!filas[0].contains("200.9"), "no se guarda la IP");
}

#[tokio::test]
async fn votar_desde_lejos_o_sin_ubicacion_pesa_como_nuevo() {
    let e = escena();
    let vecina = e.vecino("200.1.0.1").await;
    let id = e.publicar("200.1.0.1", &vecina, "luminaria", "Poste apagado frente a la plaza", LAT, LON).await;
    for (i, cuerpo) in [json!({ "voto": "falsa_alarma" }), json!({ "voto": "falsa_alarma", "lat": -20.2, "lon": -70.1 })].into_iter().enumerate() {
        let ip = format!("200.3.{i}.1");
        let t = e.vecino(&ip).await;
        let (s, v) = e.llamar(&ip, "POST", &format!("/incidentes/{id}/votos"), &t, Some(cuerpo)).await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(v["desmentidos"], 1);
    }
}

#[tokio::test]
async fn sumarse_a_un_aviso_no_permite_apagarlo() {
    let e = escena();
    let vecina = e.vecino("200.1.0.1").await;
    let id = e.publicar("200.1.0.1", &vecina, "robo_en_curso", "Están asaltando el almacén", LAT, LON).await;
    let b = e.bot("200.2.0.1").await;
    assert_eq!(e.publicar("200.2.0.1", &b, "robo_en_curso", "Asaltan el almacén", LAT, LON).await, id);
    assert_ne!(e.votar("200.2.0.1", &b, id, "resuelto").await["estado"], "resuelto");
    assert_eq!(e.votar("200.1.0.1", &vecina, id, "resuelto").await["estado"], "resuelto", "quien publicó sí");
}

#[tokio::test]
async fn una_rafaga_se_publica_pero_deja_de_sonar_hasta_que_un_vecino_confirma() {
    let mut e = escena();
    let textos = ["Choque con heridos en la avenida", "Pelea a golpes en la plaza", "Volcó una camioneta", "Se están pegando afuera del local"];
    let cats = ["accidente", "violencia", "accidente", "violencia"];
    let mut ids = Vec::new();
    for i in 0..4 {
        let ip = format!("200.2.{i}.1");
        let b = e.bot(&ip).await;
        ids.push(e.publicar(&ip, &b, cats[i], textos[i], if i < 2 { LAT } else { LAT - 0.0025 }, LON).await);
    }
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 4, "son avisos distintos");
    assert_eq!(e.sonaron(), ids[..2], "los dos primeros suenan; el resto espera");
    assert!(e.visible(ids[3]).await, "nada se esconde");
    assert!(e.retenido(ids[3]));

    let b = e.bot("200.4.0.1").await;
    e.votar("200.4.0.1", &b, ids[3], "lo_vi").await;
    assert!(e.retenido(ids[3]), "otro recién llegado no lo libera");
    let v = e.vecino("200.5.0.1").await;
    e.votar("200.5.0.1", &v, ids[3], "lo_vi").await;
    assert!(!e.retenido(ids[3]));
    assert_eq!(e.sonaron(), [ids[3]], "al confirmarlo un vecino, suena");
}

#[tokio::test]
async fn un_telefono_no_avisa_en_dos_ciudades_a_la_vez() {
    let e = escena();
    let v = e.vecino("200.1.0.1").await;
    let a = e.publicar("200.1.0.1", &v, "incendio", "Humo saliendo de una casa", LAT, LON).await;
    let b = e.publicar("200.1.0.1", &v, "incendio", "Se quema una bodega", -20.21, -70.15).await;
    assert!(!e.retenido(a));
    assert!(e.retenido(b));
}

#[tokio::test]
async fn crear_muchos_telefonos_exige_trabajo() {
    let e = escena();
    for _ in 0..10 {
        e.bot("200.2.0.1").await;
    }
    let (s, v) = e.llamar("200.2.0.1", "POST", "/dispositivos", "", None).await;
    assert_eq!(s, StatusCode::PRECONDITION_REQUIRED);
    assert!(v["detalle"]["reto"].is_string() && v["detalle"]["bits"].is_number(), "{v}");
    let (s, _) = e.llamar("200.2.0.1", "POST", "/dispositivos", "", Some(json!({ "reto": v["detalle"]["reto"], "solucion": "0" }))).await;
    assert_eq!(s, StatusCode::PRECONDITION_REQUIRED);
    e.bot("200.3.0.1").await;
}

#[tokio::test]
async fn la_api_frena_a_un_programa_sin_afectar_a_otros() {
    let e = escena();
    let mut frenado = false;
    for _ in 0..1500 {
        frenado |= e.llamar("200.2.0.1", "GET", "/categorias", "", None).await.0 == StatusCode::TOO_MANY_REQUESTS;
    }
    assert!(frenado);
    assert_ne!(e.llamar("200.3.0.1", "GET", "/categorias", "", None).await.0, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn dos_telefonos_propios_no_suben_la_reputacion() {
    let e = escena();
    let autor = e.vecino("200.1.0.1").await;
    let id = e.publicar("200.1.0.1", &autor, "luminaria", "Poste apagado frente a la plaza", LAT, LON).await;
    let otro = e.bot("200.1.0.1").await;
    e.votar("200.1.0.1", &otro, id, "lo_vi").await;
    e.votar("200.1.0.1", &autor, id, "resuelto").await;
    e.db.liquidar(sospechoso_server::estado::ahora() + 40 * 24 * 3600).unwrap();
    let despues: String = e.db.con(|c| c.query_row("SELECT historial FROM dispositivos ORDER BY id LIMIT 1", [], |r| r.get(0))).unwrap();
    assert!(despues.contains("\"reportes_confirmados\":0"), "{despues}");
}
