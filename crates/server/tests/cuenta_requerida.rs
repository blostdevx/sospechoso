//! Sin cuenta, un solo aviso. Los teléfonos sin cuenta suman, entre todos, uno;
//! cada cuenta suma según su nivel. Aquí el servidor sí tiene clave maestra.

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sospechoso_ai::Asistente;
use sospechoso_server::db::Db;
use sospechoso_server::{Estado, crear_app};
use std::net::SocketAddr;
use std::sync::Once;
use tower::ServiceExt;

const LAT: f64 = -33.45612;
const LON: f64 = -70.61234;
const DIA: i64 = 24 * 3600;

struct Escena {
    app: Router,
    db: Db,
}

fn escena() -> Escena {
    static ENV: Once = Once::new();
    ENV.call_once(|| unsafe {
        std::env::set_var("SOSPECHOSO_CLAVE_MAESTRA", "k1:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef");
        std::env::set_var("SOSPECHOSO_REGISTRO_CLAVE", "1");
        std::env::set_var("SOSPECHOSO_ORIGEN", "http://localhost:8080");
    });
    let db = Db::en_memoria();
    Escena { app: crear_app(Estado::con(db.clone(), Asistente::Reglas)), db }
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

    /// Teléfono con dos días en la app, pero sin cuenta.
    async fn anonimo(&self, ip: &str) -> String {
        let (s, v) = self.llamar(ip, "POST", "/dispositivos", "", None).await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        v["token"].as_str().unwrap().to_string()
    }

    /// Liga el último teléfono creado a una cuenta activa hace `dias`.
    fn ligar(&self, usuario: &str, dias: i64, puntos: i64) {
        self.db
            .con(|c| {
                c.execute(
                    "INSERT INTO cuentas(usuario, usuario_clave, webauthn_id, estado, creada, activada)
                     VALUES (?1, ?1, randomblob(16), 'activa', unixepoch() - ?2, unixepoch() - ?2) ON CONFLICT(usuario_clave) DO NOTHING",
                    rusqlite::params![usuario, dias * DIA],
                )?;
                c.execute(
                    "INSERT INTO cuenta_dispositivos SELECT (SELECT MAX(id) FROM dispositivos), id, creada FROM cuentas WHERE usuario = ?1",
                    [usuario],
                )?;
                c.execute("UPDATE dispositivos SET puntos = ?1 WHERE id = (SELECT MAX(id) FROM dispositivos)", [puntos])
            })
            .unwrap();
    }

    async fn vecino(&self, ip: &str, usuario: &str, puntos: i64) -> String {
        let t = self.anonimo(ip).await;
        self.ligar(usuario, 2, puntos);
        t
    }

    async fn reportar(&self, ip: &str, t: &str, lat: f64) -> (StatusCode, Value) {
        let cuerpo = json!({ "categoria": "incendio", "texto": "Sale humo negro del pasaje", "lat": lat, "lon": LON });
        self.llamar(ip, "POST", "/reportes", t, Some(cuerpo)).await
    }

    async fn vi(&self, ip: &str, t: &str, id: i64) -> Value {
        let (s, v) = self.llamar(ip, "POST", &format!("/incidentes/{id}/votos"), t, Some(json!({ "voto": "lo_vi", "lat": LAT, "lon": LON }))).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        v
    }
}

#[tokio::test]
async fn sin_cuenta_un_solo_aviso_para_siempre() {
    let e = escena();
    let t = e.anonimo("200.1.0.1").await;
    assert_eq!(e.reportar("200.1.0.1", &t, LAT).await.0, StatusCode::CREATED);
    let (s, v) = e.reportar("200.1.0.1", &t, LAT + 0.1).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert_eq!(v["detalle"]["codigo"], "cuenta_requerida", "{v}");
    // Ni el paso del tiempo ni el olvido de los avisos viejos lo devuelven.
    e.db.con(|c| c.execute_batch("DELETE FROM reportes; UPDATE dispositivos SET creado = creado - 86400 * 90")).unwrap();
    assert_eq!(e.reportar("200.1.0.1", &t, LAT + 0.2).await.0, StatusCode::FORBIDDEN);
    let (_, p) = e.llamar("200.1.0.1", "GET", "/perfil", &t, None).await;
    assert_eq!((p["con_cuenta"].as_bool(), p["aviso_usado"].as_bool()), (Some(false), Some(true)));
    // Al crear la cuenta puede seguir.
    e.ligar("vecina", 0, 3);
    assert_eq!(e.reportar("200.1.0.1", &t, LAT + 0.2).await.0, StatusCode::CREATED);
}

#[tokio::test]
async fn un_texto_frenado_no_gasta_el_aviso() {
    let e = escena();
    let t = e.anonimo("200.1.0.1").await;
    let malo = json!({ "categoria": "conducta_rara", "texto": "Llamen al +56 9 1234 5678", "lat": LAT, "lon": LON });
    assert_eq!(e.llamar("200.1.0.1", "POST", "/reportes", &t, Some(malo)).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(e.reportar("200.1.0.1", &t, LAT).await.0, StatusCode::CREATED);
}

#[tokio::test]
async fn estrenar_telefonos_en_la_misma_red_se_topa() {
    let e = escena();
    let mut pasaron = 0;
    for i in 0..14 {
        let t = e.anonimo(&format!("200.4.{i}.1")).await;
        let cuerpo = json!({ "categoria": "conducta_rara", "texto": "Alguien prueba las puertas de los autos", "lat": LAT + f64::from(i) * 0.1, "lon": LON });
        let (s, v) = e.llamar("200.1.0.1", "POST", "/reportes", &t, Some(cuerpo)).await;
        pasaron += i32::from(s == StatusCode::CREATED);
        if s != StatusCode::CREATED {
            assert_eq!(v["detalle"]["motivo"], "red", "{v}");
        }
    }
    assert_eq!(pasaron, 10);
    // Lo urgente se publica igual: mucha gente comparte la dirección de su compañía.
    let t = e.anonimo("200.5.0.1").await;
    let robo = json!({ "categoria": "robo_en_curso", "texto": "Están entrando a una casa", "lat": LAT - 1.0, "lon": LON });
    assert_eq!(e.llamar("200.1.0.1", "POST", "/reportes", &t, Some(robo)).await.0, StatusCode::CREATED);
    assert_eq!(e.db.con(|c| c.query_row("SELECT retenido FROM incidentes ORDER BY id DESC LIMIT 1", [], |r| r.get::<_, i64>(0))).unwrap(), 1);
}

#[tokio::test]
async fn reenviar_el_mismo_aviso_no_pide_cuenta() {
    let e = escena();
    let t = e.anonimo("200.1.0.1").await;
    let cuerpo = json!({ "categoria": "conducta_rara", "texto": "Alguien prueba las puertas de los autos", "lat": LAT, "lon": LON });
    let (_, uno) = e.llamar("200.1.0.1", "POST", "/reportes", &t, Some(cuerpo.clone())).await;
    let (s, otro) = e.llamar("200.1.0.1", "POST", "/reportes", &t, Some(cuerpo)).await;
    assert_eq!((s, &otro["nuevo"]), (StatusCode::OK, &json!(false)), "{otro}");
    assert_eq!(uno["incidente"]["id"], otro["incidente"]["id"]);
}

#[tokio::test]
async fn sin_gps_el_lugar_a_mano_pide_cuenta_y_no_gasta() {
    let e = escena();
    let t = e.anonimo("200.1.0.1").await;
    let cuerpo = json!({ "categoria": "conducta_rara", "texto": "Alguien prueba las puertas de los autos", "lat": LAT, "lon": LON, "sin_gps": true });
    let (s, v) = e.llamar("200.1.0.1", "POST", "/reportes", &t, Some(cuerpo)).await;
    assert_eq!((s, &v["detalle"]["motivo"]), (StatusCode::FORBIDDEN, &json!("lugar")), "{v}");
    assert_eq!(e.reportar("200.1.0.1", &t, LAT).await.0, StatusCode::CREATED);
}

#[tokio::test]
async fn cien_sin_cuenta_en_un_lugar_cuentan_como_uno() {
    let e = escena();
    let mut ultimo = Value::Null;
    for i in 0..100 {
        let ip = format!("200.2.{i}.1");
        let t = e.anonimo(&ip).await;
        let (s, v) = e.reportar(&ip, &t, LAT).await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        ultimo = v;
    }
    let id = ultimo["incidente"]["id"].as_i64().unwrap();
    assert_eq!(ultimo["incidente"]["reporteros"], 1);
    for i in 0..20 {
        let ip = format!("200.3.{i}.1");
        let t = e.anonimo(&ip).await;
        assert_eq!(e.vi(&ip, &t, id).await["estado"], "sin_confirmar");
    }
    // Con cuentas la cosa cambia: cada una suma.
    let a = e.vecino("200.4.0.1", "ana", 0).await;
    assert_eq!(e.reportar("200.4.0.1", &a, LAT).await.1["incidente"]["reporteros"], 2);
    let b = e.vecino("200.4.1.1", "beto", 0).await;
    assert_eq!(e.vi("200.4.1.1", &b, id).await["confirmaciones"], 1);
}

#[tokio::test]
async fn el_nivel_de_la_cuenta_pesa() {
    let mut confianza = Vec::new();
    for puntos in [0, 100, 600] {
        let e = escena();
        let t = e.anonimo("200.2.0.1").await;
        let id = e.reportar("200.2.0.1", &t, LAT).await.1["incidente"]["id"].as_i64().unwrap();
        let v = e.vecino("200.4.0.1", "ana", puntos).await;
        e.vi("200.4.0.1", &v, id).await;
        confianza.push(e.db.incidente(id).unwrap().unwrap().inc.confianza());
        let (_, p) = e.llamar("200.4.0.1", "GET", "/perfil", &v, None).await;
        assert_eq!(p["peso"], json!([1.0, 1.5, 2.0][confianza.len() - 1]));
    }
    assert!(confianza[0] < confianza[1] && confianza[1] < confianza[2], "{confianza:?}");
}

#[tokio::test]
async fn una_cuenta_nueva_no_pesa_hasta_el_dia_siguiente() {
    let e = escena();
    let t = e.anonimo("200.4.0.1").await;
    e.ligar("nueva", 0, 600);
    let (_, p) = e.llamar("200.4.0.1", "GET", "/perfil", &t, None).await;
    assert_eq!((p["con_cuenta"].as_bool(), p["peso"].is_null()), (Some(true), true));
}

#[tokio::test]
async fn el_tope_y_los_puntos_son_de_la_cuenta_no_del_telefono() {
    let e = escena();
    let a = e.vecino("200.4.0.1", "ana", 20).await;
    let b = e.vecino("200.4.0.2", "ana", 15).await;
    let (_, p) = e.llamar("200.4.0.2", "GET", "/perfil", &b, None).await;
    assert_eq!((p["puntos"].as_i64(), p["nivel"].as_str()), (Some(35), Some("Vecino conocido")));
    let mut pasaron = 0;
    for i in 0..10 {
        let (t, ip) = if i % 2 == 0 { (&a, "200.4.0.1") } else { (&b, "200.4.0.2") };
        pasaron += i32::from(e.reportar(ip, t, LAT + f64::from(i) * 0.1).await.0 == StatusCode::CREATED);
    }
    assert_eq!(pasaron, 5);
}
