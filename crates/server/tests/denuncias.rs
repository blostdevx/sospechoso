//! Denunciar y bloquear: lo que Google Play exige a una app con contenido de usuarios.

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sospechoso_ai::Asistente;
use sospechoso_server::db::Db;
use sospechoso_server::{Estado, crear_app};
use std::time::Duration;
use tower::ServiceExt;

const LAT: f64 = -33.45612;
const LON: f64 = -70.61234;

fn app() -> (Router, Db) {
    let db = Db::en_memoria();
    (crear_app(Estado::con(db.clone(), Asistente::Reglas)), db)
}

async fn llamar(app: &Router, metodo: &str, ruta: &str, token: Option<&str>, cuerpo: Option<Value>) -> (StatusCode, Value) {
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
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    (estado, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

async fn token(app: &Router) -> String {
    let (s, v) = llamar(app, "POST", "/api/v1/dispositivos", None, None).await;
    assert_eq!(s, StatusCode::CREATED);
    v["token"].as_str().unwrap().to_string()
}

async fn publicar(app: &Router, t: &str, cat: &str, texto: &str, lat: f64, lon: f64) -> i64 {
    let (s, v) = llamar(app, "POST", "/api/v1/reportes", Some(t), Some(json!({ "categoria": cat, "texto": texto, "lat": lat, "lon": lon }))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    v["incidente"]["id"].as_i64().unwrap()
}

async fn denunciar(app: &Router, t: &str, id: i64, motivo: &str) -> (StatusCode, Value) {
    llamar(app, "POST", &format!("/api/v1/incidentes/{id}/denuncias"), Some(t), Some(json!({ "motivo": motivo }))).await
}

async fn ids_cerca(app: &Router, t: Option<&str>) -> Vec<i64> {
    let (s, v) = llamar(app, "GET", &format!("/api/v1/cerca?lat={LAT}&lon={LON}&radio=5000"), t, None).await;
    assert_eq!(s, StatusCode::OK);
    v["incidentes"].as_array().unwrap().iter().map(|i| i["id"].as_i64().unwrap()).collect()
}

/// Lee lo que llegue por el SSE durante `ms` milisegundos.
async fn leer_sse(cuerpo: &mut Body, ms: u64) -> String {
    let fin = tokio::time::Instant::now() + Duration::from_millis(ms);
    let mut texto = String::new();
    while let Ok(Some(Ok(trozo))) = tokio::time::timeout_at(fin, cuerpo.frame()).await {
        if let Ok(datos) = trozo.into_data() {
            texto.push_str(&String::from_utf8_lossy(&datos));
        }
    }
    texto
}

fn ids_sse(texto: &str) -> Vec<i64> {
    texto
        .lines()
        .filter_map(|l| l.strip_prefix("data:"))
        .filter_map(|d| serde_json::from_str::<Value>(d.trim()).ok())
        .filter_map(|v| v["incidente"]["id"].as_i64())
        .collect()
}

#[tokio::test]
async fn tres_denuncias_distintas_dejan_el_aviso_en_revision() {
    let (app, _) = app();
    let autor = token(&app).await;
    let (b, c, d) = (token(&app).await, token(&app).await, token(&app).await);
    let id = publicar(&app, &autor, "conducta_rara", "Alguien prueba las manillas de los autos estacionados", LAT, LON).await;

    let (s, v) = denunciar(&app, &b, id, "apunta_a_persona").await;
    assert_eq!(s, StatusCode::ACCEPTED);
    assert_eq!(v, json!({ "recibida": true }), "la respuesta no revela cuántas denuncias lleva ni quién denunció");

    // Repetir no suma, ni siquiera con otro motivo.
    for motivo in ["apunta_a_persona", "falso", "otro"] {
        let (s, v) = denunciar(&app, &b, id, motivo).await;
        assert_eq!(s, StatusCode::ACCEPTED);
        assert_eq!(v, json!({ "recibida": true }));
    }
    let (s, _) = denunciar(&app, &c, id, "discriminacion").await;
    assert_eq!(s, StatusCode::ACCEPTED);
    assert!(ids_cerca(&app, None).await.contains(&id), "con 2 dispositivos todavía se ve");

    let (s, _) = denunciar(&app, &d, id, "datos_personales").await;
    assert_eq!(s, StatusCode::ACCEPTED);
    assert!(!ids_cerca(&app, None).await.contains(&id), "con 3 dispositivos queda en revisión");
    assert!(!ids_cerca(&app, Some(&autor)).await.contains(&id), "tampoco lo ve quien lo publicó");
    let (s, _) = llamar(&app, "GET", &format!("/api/v1/incidentes/{id}"), None, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = llamar(&app, "POST", &format!("/api/v1/incidentes/{id}/votos"), Some(&b), Some(json!({ "voto": "lo_vi", "lat": LAT, "lon": LON }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "no se vota un aviso en revisión");

    // Un reporte nuevo del mismo hecho no se suma al aviso oculto: abre otro.
    let otro = publicar(&app, &c, "conducta_rara", "Alguien prueba las manillas de los autos en el pasaje", LAT, LON).await;
    assert_ne!(otro, id);
    let (_, r) = llamar(&app, "GET", &format!("/api/v1/resumen?lat={LAT}&lon={LON}"), None, None).await;
    assert_eq!(r["total"], 1, "el resumen tampoco cuenta el aviso en revisión");
}

#[tokio::test]
async fn denuncia_valida_motivo_aviso_y_autor() {
    let (app, _) = app();
    let autor = token(&app).await;
    let b = token(&app).await;
    let id = publicar(&app, &autor, "luminaria", "Poste apagado frente a la plaza", LAT, LON).await;

    let (s, _) = denunciar(&app, &b, id, "me_cae_mal").await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = denunciar(&app, &b, id + 999, "falso").await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = denunciar(&app, &autor, id, "falso").await;
    assert_eq!(s, StatusCode::CONFLICT, "no se denuncia el propio aviso");
    let (s, _) = llamar(&app, "POST", &format!("/api/v1/incidentes/{id}/denuncias"), None, Some(json!({ "motivo": "falso" }))).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn denuncias_usan_el_limite_de_ritmo() {
    let (app, _) = app();
    let autor = token(&app).await;
    let b = token(&app).await;
    let id = publicar(&app, &autor, "basural", "Botaron escombros en la vereda", LAT, LON).await;
    let mut codigos = vec![];
    for _ in 0..11 {
        codigos.push(denunciar(&app, &b, id, "falso").await.0);
    }
    assert_eq!(codigos[..10], [StatusCode::ACCEPTED; 10]);
    assert_eq!(codigos[10], StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn aviso_en_revision_no_sale_en_el_sse() {
    let (app, _) = app();
    let autor = token(&app).await;
    let (b, c, d, e) = (token(&app).await, token(&app).await, token(&app).await, token(&app).await);
    let res = app
        .clone()
        .oneshot(Request::get(format!("/api/v1/eventos?lat={LAT}&lon={LON}&radio=3000")).body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let mut sse = res.into_body();

    let id = publicar(&app, &autor, "ruidos", "Música muy fuerte desde las 2 de la mañana", LAT, LON).await;
    assert!(ids_sse(&leer_sse(&mut sse, 300).await).contains(&id), "antes de la revisión, el aviso sale en vivo");

    for t in [&b, &c, &d] {
        denunciar(&app, t, id, "otro").await;
    }
    let (s, _) = llamar(&app, "POST", &format!("/api/v1/incidentes/{id}/votos"), Some(&e), Some(json!({ "voto": "lo_vi", "lat": LAT, "lon": LON }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let nuevo = publicar(&app, &e, "ruidos", "Música muy fuerte en el pasaje", LAT, LON).await;
    let despues = ids_sse(&leer_sse(&mut sse, 300).await);
    assert!(despues.contains(&nuevo), "el SSE sigue funcionando: {despues:?}");
    assert!(!despues.contains(&id), "el aviso en revisión ya no sale en el SSE: {despues:?}");
}

#[tokio::test]
async fn bloquear_oculta_lo_que_publica_solo_esa_persona() {
    let (app, _) = app();
    let (a, b, c) = (token(&app).await, token(&app).await, token(&app).await);
    let x1 = publicar(&app, &a, "luminaria", "Poste apagado frente a la plaza", LAT, LON).await;
    let x2 = publicar(&app, &a, "mascota_perdida", "Se perdió una perrita café chica con collar rojo", LAT + 0.004, LON).await;
    let x3 = publicar(&app, &a, "basural", "Botaron escombros en la vereda del pasaje", LAT - 0.004, LON).await;
    // C también reportó el basural: ya no lo publicó solo A.
    assert_eq!(publicar(&app, &c, "basural", "Hay escombros botados en la vereda", LAT - 0.004, LON).await, x3);
    let propio = publicar(&app, &b, "ruidos", "Música muy fuerte desde las 2 de la mañana", LAT + 0.008, LON).await;

    let (s, v) = llamar(&app, "POST", "/api/v1/bloqueos", Some(&b), Some(json!({ "incidente": x1 }))).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(v, Value::Null, "no se expone a quién se bloqueó");
    // Repetir no falla.
    let (s, _) = llamar(&app, "POST", "/api/v1/bloqueos", Some(&b), Some(json!({ "incidente": x2 }))).await;
    assert_eq!(s, StatusCode::NO_CONTENT);

    let vistos_b = ids_cerca(&app, Some(&b)).await;
    assert!(!vistos_b.contains(&x1) && !vistos_b.contains(&x2), "B no ve lo que publicó A: {vistos_b:?}");
    assert!(vistos_b.contains(&x3), "si otro vecino también lo reportó, se ve");
    assert!(vistos_b.contains(&propio));
    let sin_token = ids_cerca(&app, None).await;
    assert!(sin_token.contains(&x1) && sin_token.contains(&x2), "sin token no se filtra nada");
    let vistos_c = ids_cerca(&app, Some(&c)).await;
    assert!(vistos_c.contains(&x1), "el bloqueo de B no afecta a C");

    let (s, _) = llamar(&app, "POST", "/api/v1/bloqueos", Some(&b), Some(json!({ "incidente": propio }))).await;
    assert_eq!(s, StatusCode::CONFLICT, "no te bloqueas a ti");
    let (s, _) = llamar(&app, "POST", "/api/v1/bloqueos", Some(&b), Some(json!({ "incidente": x1 + 999 }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = llamar(&app, "POST", "/api/v1/bloqueos", None, Some(json!({ "incidente": x1 }))).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn borrar_mis_datos_borra_denuncias_y_bloqueos_en_ambas_direcciones() {
    let (app, db) = app();
    let (a, b, c, d, e) = (token(&app).await, token(&app).await, token(&app).await, token(&app).await, token(&app).await);
    let xa = publicar(&app, &a, "luminaria", "Poste apagado frente a la plaza", LAT, LON).await;
    let xb = publicar(&app, &b, "ruidos", "Música muy fuerte desde las 2 de la mañana", LAT + 0.004, LON).await;
    let id_a = db.dispositivo(&a).unwrap().unwrap();
    let id_b = db.dispositivo(&b).unwrap().unwrap();

    // B denuncia y bloquea a A; A bloquea a B.
    denunciar(&app, &b, xa, "falso").await;
    llamar(&app, "POST", "/api/v1/bloqueos", Some(&b), Some(json!({ "incidente": xa }))).await;
    llamar(&app, "POST", "/api/v1/bloqueos", Some(&a), Some(json!({ "incidente": xb }))).await;
    assert!(!ids_cerca(&app, Some(&a)).await.contains(&xb));
    assert!(db.rastros(id_b).unwrap() > 1);

    let (s, _) = llamar(&app, "DELETE", "/api/v1/dispositivos/yo", Some(&b), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(db.rastros(id_b).unwrap(), 0, "no queda ninguna fila que mencione a B");
    assert_eq!(db.rastros(id_a).unwrap(), 2, "a A solo le quedan su dispositivo y su reporte");

    // La denuncia de B ya no cuenta: hacen falta otras 3.
    denunciar(&app, &c, xa, "falso").await;
    denunciar(&app, &d, xa, "falso").await;
    assert!(ids_cerca(&app, None).await.contains(&xa));
    denunciar(&app, &e, xa, "falso").await;
    assert!(!ids_cerca(&app, None).await.contains(&xa));
}

#[tokio::test]
async fn olvidar_borra_las_denuncias_viejas() {
    let (app, db) = app();
    let (a, b) = (token(&app).await, token(&app).await);
    let x = publicar(&app, &a, "ruidos", "Música muy fuerte desde las 2 de la mañana", LAT, LON).await;
    denunciar(&app, &b, x, "otro").await;
    let id_b = db.dispositivo(&b).unwrap().unwrap();
    assert_eq!(db.rastros(id_b).unwrap(), 2);

    // 31 días después el aviso ya se cerró y se liquidó: el vínculo se olvida.
    let ahora = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let despues = ahora + 31 * 24 * 3600;
    db.liquidar(ahora + 24 * 3600).unwrap();
    db.olvidar(despues).unwrap();
    assert_eq!(db.rastros(id_b).unwrap(), 1, "solo queda el dispositivo de B");
}
