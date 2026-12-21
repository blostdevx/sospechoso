use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sospechoso_ai::Asistente;
use sospechoso_server::db::Db;
use sospechoso_server::{Estado, crear_app};
use tower::ServiceExt;

const LAT: f64 = -33.45612;
const LON: f64 = -70.61234;

fn app() -> (Router, Db) {
    let db = Db::en_memoria();
    (crear_app(Estado::con(db.clone(), Asistente::Reglas)), db)
}

async fn llamar(app: &Router, metodo: &str, ruta: &str, token: Option<&str>, cuerpo: Option<Value>) -> (StatusCode, Value, axum::http::HeaderMap) {
    let mut req = Request::builder().method(metodo).uri(ruta);
    if let Some(t) = token {
        req = req.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    let req = match cuerpo {
        Some(c) => req.header(header::CONTENT_TYPE, "application/json").body(Body::from(c.to_string())).unwrap(),
        None => req.body(Body::empty()).unwrap(),
    };
    let res = app.clone().oneshot(req).await.unwrap();
    let estado = res.status();
    let headers = res.headers().clone();
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    let v = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (estado, v, headers)
}

async fn token(app: &Router) -> String {
    let (s, v, _) = llamar(app, "POST", "/api/v1/dispositivos", None, None).await;
    assert_eq!(s, StatusCode::CREATED);
    v["token"].as_str().unwrap().to_string()
}

fn reporte(cat: &str, texto: &str, lat: f64, lon: f64) -> Value {
    json!({ "categoria": cat, "texto": texto, "lat": lat, "lon": lon })
}

#[tokio::test]
async fn salud_y_cabeceras_de_seguridad() {
    let (app, _) = app();
    let (s, v, h) = llamar(&app, "GET", "/api/v1/salud", None, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["ia"], "reglas");
    assert!(h.get(header::CONTENT_SECURITY_POLICY).is_some());
    assert_eq!(h.get(header::REFERRER_POLICY).unwrap(), "no-referrer");
}

#[tokio::test]
async fn sin_token_no_se_reporta() {
    let (app, _) = app();
    let (s, _, _) = llamar(&app, "POST", "/api/v1/reportes", None, Some(reporte("robo", "Me robaron la bici", LAT, LON))).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _, _) = llamar(&app, "POST", "/api/v1/reportes", Some(&"f".repeat(64)), Some(reporte("robo", "Me robaron la bici", LAT, LON))).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn perfilamiento_se_rechaza_con_explicacion() {
    let (app, _) = app();
    let t = token(&app).await;
    let (s, v, _) = llamar(&app, "POST", "/api/v1/reportes", Some(&t), Some(reporte("conducta_rara", "Un venezolano con pinta rara mirando", LAT, LON))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let motivos: Vec<&str> = v["detalle"]["hallazgos"].as_array().unwrap().iter().map(|h| h["motivo"].as_str().unwrap()).collect();
    assert!(motivos.contains(&"origen"), "{motivos:?}");
    assert!(motivos.contains(&"estigma"), "{motivos:?}");
}

#[tokio::test]
async fn ubicacion_exacta_nunca_se_publica() {
    let (app, _) = app();
    let t = token(&app).await;
    let (s, v, _) = llamar(&app, "POST", "/api/v1/reportes", Some(&t), Some(reporte("luminaria", "Poste apagado frente a la plaza", LAT, LON))).await;
    assert_eq!(s, StatusCode::CREATED);
    let (lat, lon) = (v["incidente"]["lat"].as_f64().unwrap(), v["incidente"]["lon"].as_f64().unwrap());
    assert!((lat - LAT).abs() > 1e-6 || (lon - LON).abs() > 1e-6, "se publicó la ubicación exacta");
    assert!((lat - LAT).abs() < 0.001 && (lon - LON).abs() < 0.0015);
}

#[tokio::test]
async fn mismo_hecho_se_agrupa_y_se_confirma() {
    let (app, _) = app();
    let (a, b, c) = (token(&app).await, token(&app).await, token(&app).await);
    let (_, v1, _) = llamar(&app, "POST", "/api/v1/reportes", Some(&a), Some(reporte("disparos", "Se escuchan disparos", LAT, LON))).await;
    assert_eq!(v1["nuevo"], true);
    assert_eq!(v1["incidente"]["estado"], "sin_confirmar");
    assert_eq!(v1["numeros"][0]["numero"], "133");
    let id = v1["incidente"]["id"].as_i64().unwrap();

    let (_, v2, _) = llamar(&app, "POST", "/api/v1/reportes", Some(&b), Some(reporte("disparos", "Balazos hacia el norte", LAT + 0.001, LON))).await;
    assert_eq!(v2["nuevo"], false);
    assert_eq!(v2["incidente"]["id"].as_i64().unwrap(), id);
    assert_eq!(v2["incidente"]["reporteros"], 2);

    let (s, _, _) = llamar(&app, "POST", &format!("/api/v1/incidentes/{id}/votos"), Some(&a), Some(json!({ "voto": "lo_vi", "lat": LAT, "lon": LON }))).await;
    assert_eq!(s, StatusCode::CONFLICT, "no se confirma el propio reporte");

    let (s, v3, _) = llamar(&app, "POST", &format!("/api/v1/incidentes/{id}/votos"), Some(&c), Some(json!({ "voto": "lo_vi", "lat": LAT, "lon": LON }))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v3["confirmaciones"], 1);
    assert_eq!(v3["estado"], "confirmado");

    let (_, cerca, _) = llamar(&app, "GET", &format!("/api/v1/cerca?lat={LAT}&lon={LON}"), Some(&c), None).await;
    let lista = cerca["incidentes"].as_array().unwrap();
    assert_eq!(lista.len(), 1);
    assert_eq!(lista[0]["mi_voto"], "lo_vi");
    assert!(lista[0]["distancia_m"].as_u64().unwrap() < 200);
}

#[tokio::test]
async fn falsa_alarma_se_descarta_sin_castigar_puntos() {
    let (app, db) = app();
    let (a, b, c) = (token(&app).await, token(&app).await, token(&app).await);
    let (_, v, _) = llamar(&app, "POST", "/api/v1/reportes", Some(&a), Some(reporte("robo_en_curso", "Están asaltando el almacén", LAT, LON))).await;
    let id = v["incidente"]["id"].as_i64().unwrap();
    for t in [&b, &c] {
        llamar(&app, "POST", &format!("/api/v1/incidentes/{id}/votos"), Some(t), Some(json!({ "voto": "falsa_alarma", "lat": LAT, "lon": LON }))).await;
    }
    let (_, inc, _) = llamar(&app, "GET", &format!("/api/v1/incidentes/{id}"), None, None).await;
    assert_eq!(inc["estado"], "descartado");

    let ahora = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    assert_eq!(db.liquidar(ahora).unwrap(), 1);
    assert_eq!(db.liquidar(ahora).unwrap(), 0, "se liquida una sola vez");

    let (_, pa, _) = llamar(&app, "GET", "/api/v1/perfil", Some(&a), None).await;
    assert_eq!(pa["historial"]["reportes_descartados"], 1);
    assert_eq!(pa["puntos"], 3, "equivocarse de buena fe no resta: solo queda el saludo del primer aviso");
    assert!(pa["reputacion"].as_f64().unwrap() < 1.0, "la precisión sí baja");
    let (_, pb, _) = llamar(&app, "GET", "/api/v1/perfil", Some(&b), None).await;
    assert_eq!(pb["historial"]["desmentidos_acertados"], 1);
    assert_eq!(pb["puntos"], 8);
}

#[tokio::test]
async fn rumor_no_avisa_y_se_etiqueta() {
    let (app, _) = app();
    let t = token(&app).await;
    let (s, v, _) = llamar(&app, "POST", "/api/v1/reportes", Some(&t), Some(reporte("conducta_rara", "Compartan! una van blanca anda mirando colegios", LAT, LON))).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(v["incidente"]["rumor"], true);
    assert!(v["incidente"]["etiqueta"].as_str().unwrap().contains("rumor"));
}

#[tokio::test]
async fn limite_de_reportes() {
    let (app, _) = app();
    let t = token(&app).await;
    let mut codigos = vec![];
    for i in 0..6 {
        let (s, _, _) = llamar(&app, "POST", "/api/v1/reportes", Some(&t), Some(reporte("basural", "Botaron escombros en la vereda", LAT + i as f64 * 0.01, LON))).await;
        codigos.push(s);
    }
    assert_eq!(codigos[..5], [StatusCode::CREATED; 5]);
    assert_eq!(codigos[5], StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn resumen_y_categorias() {
    let (app, _) = app();
    let t = token(&app).await;
    llamar(&app, "POST", "/api/v1/reportes", Some(&t), Some(reporte("mascota_perdida", "Se perdió mi perrita café", LAT, LON))).await;
    let (s, r, _) = llamar(&app, "GET", &format!("/api/v1/resumen?lat={LAT}&lon={LON}"), None, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(r["total"], 1);
    assert_eq!(r["tendencia"], "sin_historia");
    let (_, cats, _) = llamar(&app, "GET", "/api/v1/categorias", None, None).await;
    assert_eq!(cats.as_array().unwrap().len(), sospechoso_core::Categoria::TODAS.len());
    assert!(cats.as_array().unwrap().iter().all(|c| c["clave"] != "persona_sospechosa"));
}

#[tokio::test]
async fn ordenar_con_reglas() {
    let (app, _) = app();
    let t = token(&app).await;
    let (s, v, _) = llamar(&app, "POST", "/api/v1/ordenar", Some(&t), Some(json!({"texto": "oye hay humo saliendo de la casa de la esquina"}))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["categoria"], "incendio");
    assert_eq!(v["motor"], "reglas");
}

#[tokio::test]
async fn coordenadas_invalidas() {
    let (app, _) = app();
    let t = token(&app).await;
    let (s, _, _) = llamar(&app, "POST", "/api/v1/reportes", Some(&t), Some(reporte("robo", "Me robaron la bici", 123.0, LON))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _, _) = llamar(&app, "GET", "/api/v1/cerca?lat=999&lon=0", None, None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}
