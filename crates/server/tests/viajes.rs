//! Llegué bien (viajes compartidos), encerrona y «Avisar a la cuadra».

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use sospechoso_ai::Asistente;
use sospechoso_server::db::Db;
use sospechoso_server::{Estado, crear_app};
use tower::ServiceExt;

const LAT: f64 = -33.437_849;
const LON: f64 = -70.650_512;

fn app() -> (Router, Db) {
    let db = Db::en_memoria();
    (crear_app(Estado::con(db.clone(), Asistente::Reglas)), db)
}

struct Resp {
    estado: StatusCode,
    cuerpo: Value,
    cache: Option<String>,
}

async fn pedir(app: &Router, metodo: &str, ruta: &str, token: Option<&str>, clave: Option<&str>, cuerpo: Option<Value>) -> Resp {
    let mut req = Request::builder().method(metodo).uri(ruta);
    if let Some(t) = token {
        req = req.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    if let Some(k) = clave {
        req = req.header("x-clave", k);
    }
    let req = match cuerpo {
        Some(c) => req.header(header::CONTENT_TYPE, "application/json").body(Body::from(c.to_string())).unwrap(),
        None => req.body(Body::empty()).unwrap(),
    };
    let res = app.clone().oneshot(req).await.unwrap();
    let estado = res.status();
    let cache = res.headers().get(header::CACHE_CONTROL).map(|v| v.to_str().unwrap().to_string());
    let bytes = res.into_body().collect().await.unwrap().to_bytes();
    Resp { estado, cuerpo: serde_json::from_slice(&bytes).unwrap_or(Value::Null), cache }
}

async fn token(app: &Router) -> String {
    let r = pedir(app, "POST", "/api/v1/dispositivos", None, None, None).await;
    assert_eq!(r.estado, StatusCode::CREATED);
    r.cuerpo["token"].as_str().unwrap().to_string()
}

/// Crea un viaje y devuelve (id, clave).
async fn viaje(app: &Router, t: &str, minutos: i64) -> (String, String) {
    let r = pedir(app, "POST", "/api/v1/viajes", Some(t), None, Some(json!({ "minutos": minutos, "lat": LAT, "lon": LON }))).await;
    assert_eq!(r.estado, StatusCode::CREATED, "{}", r.cuerpo);
    (r.cuerpo["id"].as_str().unwrap().to_string(), r.cuerpo["clave"].as_str().unwrap().to_string())
}

fn mover(db: &Db, id: &str, columna: &str, valor: i64) {
    db.con(|c| c.execute(&format!("UPDATE viajes SET {columna} = ?2 WHERE id = ?1"), rusqlite::params![id, valor])).unwrap();
}

fn ahora() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64
}

#[tokio::test]
async fn crear_entrega_id_al_azar_y_guarda_solo_el_hash_de_la_clave() {
    let (app, db) = app();
    let t = token(&app).await;
    let r = pedir(&app, "POST", "/api/v1/viajes", Some(&t), None, Some(json!({ "minutos": 30 }))).await;
    assert_eq!(r.estado, StatusCode::CREATED);
    assert_eq!(r.cache.as_deref(), Some("no-store"));
    let id = r.cuerpo["id"].as_str().unwrap();
    let clave = r.cuerpo["clave"].as_str().unwrap();
    assert_eq!(id.len(), 16, "id de 64 bits en hex");
    assert_eq!(clave.len(), 32, "clave de 128 bits en hex");
    assert_ne!(id, "0000000000000001");
    assert_eq!(r.cuerpo["estado"], "en_camino");
    assert_eq!(r.cuerpo["vence"].as_i64().unwrap() - r.cuerpo["creado"].as_i64().unwrap(), 30 * 60);
    assert!(r.cuerpo["ubicacion"].is_null());

    let (guardada, filas): (String, i64) = db
        .con(|c| c.query_row("SELECT clave_hash, (SELECT COUNT(*) FROM viajes) FROM viajes WHERE id = ?1", [id], |f| Ok((f.get(0)?, f.get(1)?))))
        .unwrap();
    assert_eq!(filas, 1);
    assert_ne!(guardada, clave, "la clave no se guarda tal cual");
    assert_eq!(guardada, hex::encode(Sha256::digest(clave.as_bytes())));

    let otro = token(&app).await;
    let (id2, _) = viaje(&app, &otro, 15).await;
    assert_ne!(id, id2);
}

#[tokio::test]
async fn sin_token_o_con_tiempo_imposible_no_hay_viaje() {
    let (app, _) = app();
    let r = pedir(&app, "POST", "/api/v1/viajes", None, None, Some(json!({ "minutos": 30 }))).await;
    assert_eq!(r.estado, StatusCode::UNAUTHORIZED);
    let t = token(&app).await;
    for minutos in [0, 4, 241, 24 * 60] {
        let r = pedir(&app, "POST", "/api/v1/viajes", Some(&t), None, Some(json!({ "minutos": minutos }))).await;
        assert_eq!(r.estado, StatusCode::BAD_REQUEST, "{minutos} min");
    }
    let r = pedir(&app, "POST", "/api/v1/viajes", Some(&t), None, Some(json!({ "minutos": 30, "lat": 95.0, "lon": LON }))).await;
    assert_eq!(r.estado, StatusCode::BAD_REQUEST);
    let r = pedir(&app, "POST", "/api/v1/viajes", Some(&t), None, Some(json!({ "minutos": 240 }))).await;
    assert_eq!(r.estado, StatusCode::CREATED, "4 horas es el máximo permitido");
}

#[tokio::test]
async fn el_enlace_solo_se_ve_con_la_clave() {
    let (app, _) = app();
    let t = token(&app).await;
    let (id, clave) = viaje(&app, &t, 30).await;
    let ruta = format!("/api/v1/viajes/{id}");

    let r = pedir(&app, "GET", &ruta, None, Some(&clave), None).await;
    assert_eq!(r.estado, StatusCode::OK);
    assert_eq!(r.cache.as_deref(), Some("no-store"));
    assert_eq!(r.cuerpo["estado"], "en_camino");
    assert!(r.cuerpo.get("clave").is_none(), "la clave no vuelve a salir del servidor");

    // Sin clave, con una clave equivocada o con el token de otro: no existe.
    let ajena = token(&app).await;
    let mala = "0".repeat(32);
    for (tok, k) in [(None, None), (None, Some(mala.as_str())), (None, Some("corta")), (Some(ajena.as_str()), None)] {
        let r = pedir(&app, "GET", &ruta, tok, k, None).await;
        assert_eq!(r.estado, StatusCode::NOT_FOUND);
    }
    // Ids raros ni siquiera llegan a la base.
    let r = pedir(&app, "GET", "/api/v1/viajes/1", None, Some(&clave), None).await;
    assert_eq!(r.estado, StatusCode::NOT_FOUND);
    // La dueña lo ve con su token, sin necesitar la clave.
    let r = pedir(&app, "GET", &ruta, Some(&t), None, None).await;
    assert_eq!(r.estado, StatusCode::OK);
}

#[tokio::test]
async fn la_ubicacion_se_pisa_y_llega_redondeada() {
    let (app, db) = app();
    let t = token(&app).await;
    let (id, clave) = viaje(&app, &t, 60).await;
    let ruta = format!("/api/v1/viajes/{id}");

    let r = pedir(&app, "PUT", &ruta, Some(&t), None, Some(json!({ "lat": -33.441_234, "lon": -70.655_678 }))).await;
    assert_eq!(r.estado, StatusCode::OK, "{}", r.cuerpo);
    // POST hace lo mismo (para la APK, que pasa por CORS).
    let r = pedir(&app, "POST", &ruta, Some(&t), None, Some(json!({ "lat": -33.445_249, "lon": -70.660_111 }))).await;
    assert_eq!(r.estado, StatusCode::OK, "{}", r.cuerpo);

    let r = pedir(&app, "GET", &ruta, None, Some(&clave), None).await;
    assert_eq!(r.cuerpo["ubicacion"]["lat"], -33.445);
    assert_eq!(r.cuerpo["ubicacion"]["lon"], -70.66);
    assert!((ahora() - r.cuerpo["ubicacion"]["t"].as_i64().unwrap()).abs() < 5);

    let filas: i64 = db.con(|c| c.query_row("SELECT COUNT(*) FROM viajes", [], |f| f.get(0))).unwrap();
    assert_eq!(filas, 1, "solo la última ubicación: no hay historial");

    // Otro dispositivo no puede mover el viaje ajeno.
    let ajena = token(&app).await;
    let r = pedir(&app, "PUT", &ruta, Some(&ajena), None, Some(json!({ "lat": -33.0, "lon": -70.0 }))).await;
    assert_eq!(r.estado, StatusCode::NOT_FOUND);
    let r = pedir(&app, "PUT", &ruta, Some(&t), None, Some(json!({ "lat": f64::MAX, "lon": -70.0 }))).await;
    assert_eq!(r.estado, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn un_solo_viaje_activo() {
    let (app, _) = app();
    let t = token(&app).await;
    let (id1, clave1) = viaje(&app, &t, 30).await;
    let (id2, clave2) = viaje(&app, &t, 30).await;
    let r = pedir(&app, "GET", &format!("/api/v1/viajes/{id1}"), None, Some(&clave1), None).await;
    assert_eq!(r.estado, StatusCode::NOT_FOUND, "el nuevo reemplaza al que iba en camino");
    let r = pedir(&app, "GET", &format!("/api/v1/viajes/{id2}"), None, Some(&clave2), None).await;
    assert_eq!(r.estado, StatusCode::OK);
}

#[tokio::test]
async fn llegue_bien_apaga_la_ubicacion() {
    let (app, _) = app();
    let t = token(&app).await;
    let (id, clave) = viaje(&app, &t, 30).await;
    let ruta = format!("/api/v1/viajes/{id}");
    let ajena = token(&app).await;
    let r = pedir(&app, "POST", &format!("{ruta}/llegue"), Some(&ajena), None, None).await;
    assert_eq!(r.estado, StatusCode::NOT_FOUND, "solo la dueña avisa que llegó");

    let r = pedir(&app, "POST", &format!("{ruta}/llegue"), Some(&t), None, None).await;
    assert_eq!(r.estado, StatusCode::OK);
    assert_eq!(r.cuerpo["estado"], "llego");
    let llego = r.cuerpo["llego"].as_i64().unwrap();
    assert_eq!(r.cuerpo["se_borra"].as_i64().unwrap(), llego + 3600);

    let r = pedir(&app, "GET", &ruta, None, Some(&clave), None).await;
    assert_eq!(r.cuerpo["estado"], "llego");
    let r = pedir(&app, "PUT", &ruta, Some(&t), None, Some(json!({ "lat": LAT, "lon": LON }))).await;
    assert_eq!(r.estado, StatusCode::CONFLICT, "después de llegar ya no se comparte la ubicación");
    let r = pedir(&app, "POST", &format!("{ruta}/llegue"), Some(&t), None, None).await;
    assert_eq!(r.cuerpo["llego"].as_i64().unwrap(), llego, "avisar dos veces no cambia nada");
}

#[tokio::test]
async fn al_vencer_sin_confirmar_se_avisa_y_se_apaga_solo() {
    let (app, db) = app();
    let t = token(&app).await;
    let (id, clave) = viaje(&app, &t, 15).await;
    let ruta = format!("/api/v1/viajes/{id}");
    mover(&db, &id, "vence", ahora() - 60);

    let r = pedir(&app, "GET", &ruta, None, Some(&clave), None).await;
    assert_eq!(r.cuerpo["estado"], "vencido");
    let r = pedir(&app, "PUT", &ruta, Some(&t), None, Some(json!({ "lat": LAT, "lon": LON }))).await;
    assert_eq!(r.estado, StatusCode::CONFLICT, "se apaga solo: no sigue compartiendo");
    let r = pedir(&app, "POST", &format!("{ruta}/extender"), Some(&t), None, Some(json!({ "minutos": 15 }))).await;
    assert_eq!(r.estado, StatusCode::CONFLICT);
    // Igual puede avisar que llegó, aunque sea tarde.
    let r = pedir(&app, "POST", &format!("{ruta}/llegue"), Some(&t), None, None).await;
    assert_eq!(r.cuerpo["estado"], "llego");
}

#[tokio::test]
async fn todo_se_borra_una_hora_despues_de_terminar() {
    let (app, db) = app();
    let t = token(&app).await;
    let (vencido, clave_v) = viaje(&app, &t, 15).await;
    mover(&db, &vencido, "vence", ahora() - 3601);
    let r = pedir(&app, "GET", &format!("/api/v1/viajes/{vencido}"), None, Some(&clave_v), None).await;
    assert_eq!(r.estado, StatusCode::NOT_FOUND);

    let otra = token(&app).await;
    let (llegado, clave_l) = viaje(&app, &otra, 15).await;
    pedir(&app, "POST", &format!("/api/v1/viajes/{llegado}/llegue"), Some(&otra), None, None).await;
    mover(&db, &llegado, "llego", ahora() - 3601);
    let r = pedir(&app, "GET", &format!("/api/v1/viajes/{llegado}"), None, Some(&clave_l), None).await;
    assert_eq!(r.estado, StatusCode::NOT_FOUND);

    let filas: i64 = db.con(|c| c.query_row("SELECT COUNT(*) FROM viajes", [], |f| f.get(0))).unwrap();
    assert_eq!(filas, 0, "se borró de la base, no solo se escondió");
}

#[tokio::test]
async fn mas_tiempo_sin_pasar_de_cuatro_horas() {
    let (app, _) = app();
    let t = token(&app).await;
    let (id, _) = viaje(&app, &t, 230).await;
    let ruta = format!("/api/v1/viajes/{id}/extender");
    let r = pedir(&app, "POST", &ruta, Some(&t), None, Some(json!({ "minutos": 61 }))).await;
    assert_eq!(r.estado, StatusCode::BAD_REQUEST);
    let r = pedir(&app, "POST", &ruta, Some(&t), None, Some(json!({ "minutos": 15 }))).await;
    assert_eq!(r.estado, StatusCode::OK);
    assert_eq!(r.cuerpo["vence"].as_i64().unwrap() - r.cuerpo["creado"].as_i64().unwrap(), 4 * 3600);
}

#[tokio::test]
async fn dejar_de_compartir_y_borrar_mis_datos_borran_el_viaje() {
    let (app, db) = app();
    let t = token(&app).await;
    let (id, clave) = viaje(&app, &t, 30).await;
    let ajena = token(&app).await;
    let r = pedir(&app, "DELETE", &format!("/api/v1/viajes/{id}"), Some(&ajena), None, None).await;
    assert_eq!(r.estado, StatusCode::NOT_FOUND);
    let r = pedir(&app, "DELETE", &format!("/api/v1/viajes/{id}"), Some(&t), None, None).await;
    assert_eq!(r.estado, StatusCode::NO_CONTENT);
    let r = pedir(&app, "GET", &format!("/api/v1/viajes/{id}"), None, Some(&clave), None).await;
    assert_eq!(r.estado, StatusCode::NOT_FOUND);

    viaje(&app, &t, 30).await;
    let r = pedir(&app, "DELETE", "/api/v1/dispositivos/yo", Some(&t), None, None).await;
    assert_eq!(r.estado, StatusCode::NO_CONTENT);
    let filas: i64 = db.con(|c| c.query_row("SELECT COUNT(*) FROM viajes", [], |f| f.get(0))).unwrap();
    assert_eq!(filas, 0, "«Borrar mis datos» también borra el viaje");
}

#[tokio::test]
async fn encerrona_se_publica_urgente_con_la_patente() {
    let (app, _) = app();
    let r = pedir(&app, "GET", "/api/v1/categorias", None, None, None).await;
    let enc = r.cuerpo.as_array().unwrap().iter().find(|c| c["clave"] == "encerrona").expect("categoría encerrona").clone();
    assert_eq!(enc["familia"], "delito");
    assert_eq!(enc["urgente"], true);
    assert_eq!(enc["numeros"][0]["numero"], "133");

    let t = token(&app).await;
    let texto = "Encerrona recién en este sector. Auto Toyota gris, patente GHTX45. Si lo ves, no lo sigas: llama al 133.";
    let r = pedir(&app, "POST", "/api/v1/revisar", None, None, Some(json!({ "texto": texto, "categoria": "encerrona" }))).await;
    assert_eq!(r.cuerpo["permitido"], true, "{}", r.cuerpo);
    let r = pedir(&app, "POST", "/api/v1/reportes", Some(&t), None, Some(json!({ "categoria": "encerrona", "texto": texto, "lat": -33.438, "lon": -70.651 }))).await;
    assert_eq!(r.estado, StatusCode::CREATED, "{}", r.cuerpo);
    assert_eq!(r.cuerpo["incidente"]["urgente"], true);
    assert_eq!(r.cuerpo["incidente"]["nombre"], "Encerrona");
    assert!(r.cuerpo["incidente"]["texto"].as_str().unwrap().contains("GHTX45"));
    assert_eq!(r.cuerpo["numeros"][0]["numero"], "133");

    // Un toque, sin escribir: el texto mínimo también pasa.
    let otro = token(&app).await;
    let r = pedir(&app, "POST", "/api/v1/reportes", Some(&otro), None, Some(json!({ "categoria": "encerrona", "texto": "Encerrona recién en este sector.", "lat": -33.45, "lon": -70.6 }))).await;
    assert_eq!(r.estado, StatusCode::CREATED, "{}", r.cuerpo);
}

#[tokio::test]
async fn avisar_a_la_cuadra_publica_un_pedido_de_ayuda_urgente() {
    let (app, _) = app();
    for (cat, texto) in [
        ("robo_en_curso", "Un vecino pide ayuda: están robando aquí ahora."),
        ("violencia", "Un vecino pide ayuda: hay violencia o amenazas aquí ahora."),
        ("accidente", "Un vecino pide ayuda: hay una persona herida o enferma aquí."),
        ("incendio", "Un vecino pide ayuda: hay fuego aquí ahora."),
    ] {
        let t = token(&app).await;
        let r = pedir(&app, "POST", "/api/v1/reportes", Some(&t), None, Some(json!({ "categoria": cat, "texto": texto, "lat": -33.438, "lon": -70.651 }))).await;
        assert_eq!(r.estado, StatusCode::CREATED, "{cat}: {}", r.cuerpo);
        assert_eq!(r.cuerpo["incidente"]["urgente"], true, "{cat}");
    }
}
