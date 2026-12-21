//! Pruebas de integración del módulo comunidad: novedades, mensajes de «La vi»
//! y datos abiertos.

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sospechoso_ai::Asistente;
use sospechoso_server::db::Db;
use sospechoso_server::{Estado, crear_app};
use tower::ServiceExt;

const LAT: f64 = -33.4378;
const LON: f64 = -70.6505;

fn app() -> (Router, Db) {
    let db = Db::en_memoria();
    (crear_app(Estado::con(db.clone(), Asistente::Reglas)), db)
}

async fn crudo(app: &Router, metodo: &str, ruta: &str, token: Option<&str>, cuerpo: Option<Value>) -> (StatusCode, String, axum::http::HeaderMap) {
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
    (estado, String::from_utf8_lossy(&bytes).into_owned(), headers)
}

async fn llamar(app: &Router, metodo: &str, ruta: &str, token: Option<&str>, cuerpo: Option<Value>) -> (StatusCode, Value) {
    let (s, texto, _) = crudo(app, metodo, ruta, token, cuerpo).await;
    (s, serde_json::from_str(&texto).unwrap_or(Value::Null))
}

async fn token(app: &Router) -> String {
    let (s, v) = llamar(app, "POST", "/api/v1/dispositivos", None, None).await;
    assert_eq!(s, StatusCode::CREATED);
    v["token"].as_str().unwrap().to_string()
}

async fn avisar(app: &Router, t: &str, cat: &str, texto: &str) -> i64 {
    let (s, v) = llamar(app, "POST", "/api/v1/reportes", Some(t), Some(json!({ "categoria": cat, "texto": texto, "lat": LAT, "lon": LON }))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    v["incidente"]["id"].as_i64().unwrap()
}

async fn novedad(app: &Router, t: &str, id: i64, texto: &str) -> (StatusCode, Value) {
    llamar(app, "POST", &format!("/api/v1/incidentes/{id}/novedades"), Some(t), Some(json!({ "texto": texto }))).await
}

#[tokio::test]
async fn novedades_se_publican_y_se_ven_como_linea_de_tiempo() {
    let (app, _) = app();
    let (duena, vecino) = (token(&app).await, token(&app).await);
    let id = avisar(&app, &duena, "incendio", "Sale humo negro de una casa en el pasaje").await;

    let (s, v) = novedad(&app, &vecino, id, "  Llegaron los bomberos  ").await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["novedad"]["texto"], "Llegaron los bomberos");
    assert_eq!(v["novedad"]["de_quien_aviso"], false);
    let (s, _) = novedad(&app, &duena, id, "Ya se fueron").await;
    assert_eq!(s, StatusCode::CREATED);

    // Sin token se leen igual (los avisos son públicos), pero nada es «mía».
    let (s, v) = llamar(&app, "GET", &format!("/api/v1/incidentes/{id}/novedades"), None, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["activo"], true);
    let lista = v["novedades"].as_array().unwrap();
    assert_eq!(lista.len(), 2);
    assert_eq!(lista[0]["texto"], "Llegaron los bomberos");
    assert_eq!(lista[1]["texto"], "Ya se fueron");
    assert_eq!(lista[1]["de_quien_aviso"], true, "la escribió quien avisó");
    assert!(lista.iter().all(|n| n.get("mia").is_none()));
    assert!(lista.iter().all(|n| n.get("dispositivo_id").is_none()), "no se expone quién escribió");

    let (_, v) = llamar(&app, "GET", &format!("/api/v1/incidentes/{id}/novedades"), Some(&vecino), None).await;
    assert_eq!(v["novedades"][0]["mia"], true);
    assert!(v["novedades"][1].get("mia").is_none());

    // Resumen para la estación de la línea.
    let (s, v) = llamar(&app, "GET", &format!("/api/v1/comunidad/estaciones?ids={id},999"), None, None).await;
    assert_eq!(s, StatusCode::OK);
    let r: Vec<&Value> = v.as_array().unwrap().iter().filter(|e| e["id"] == id).collect();
    assert_eq!(r[0]["novedades"], 2);
    assert_eq!(r[0]["ultima"]["texto"], "Ya se fueron");
    assert!(r[0].get("mensajes").is_none());
}

#[tokio::test]
async fn novedad_vacia_o_larga_se_rechaza() {
    let (app, _) = app();
    let t = token(&app).await;
    let id = avisar(&app, &t, "luminaria", "Poste apagado frente a la plaza").await;
    let (s, _) = novedad(&app, &t, id, "  ").await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, v) = novedad(&app, &t, id, &"a".repeat(141)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(v["error"].as_str().unwrap().contains("140"));
    let (s, _) = novedad(&app, &t, id, &"á".repeat(140)).await;
    assert_eq!(s, StatusCode::CREATED, "140 caracteres con tilde caben");
    let (s, _) = novedad(&app, &t, 424242, "Ya pasó").await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = llamar(&app, "POST", &format!("/api/v1/incidentes/{id}/novedades"), None, Some(json!({ "texto": "Ya pasó" }))).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn novedad_pasa_por_el_moderador_con_la_categoria_del_aviso() {
    let (app, _) = app();
    let (a, b) = (token(&app).await, token(&app).await);
    let id = avisar(&app, &a, "robo", "Rompieron el vidrio de un auto estacionado").await;

    let (s, v) = novedad(&app, &b, id, "Fue un venezolano, hay que ir a buscarlo").await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(v["error"].as_str().unwrap().contains("ajustar"));
    let motivos: Vec<&str> = v["detalle"]["hallazgos"].as_array().unwrap().iter().map(|h| h["motivo"].as_str().unwrap()).collect();
    assert!(motivos.contains(&"origen"), "{motivos:?}");
    assert!(v["detalle"]["hallazgos"][0]["consejo"].as_str().is_some_and(|c| !c.is_empty()), "se explica por qué");

    // Una frase corta sin conducta es válida como novedad.
    let (s, _) = novedad(&app, &b, id, "Llegó Carabineros").await;
    assert_eq!(s, StatusCode::CREATED);

    // Los datos personales se ocultan, como en los avisos.
    let (s, v) = novedad(&app, &b, id, "Si saben algo llamen al +56 9 1234 5678").await;
    assert_eq!(s, StatusCode::CREATED);
    assert!(!v["novedad"]["texto"].as_str().unwrap().contains("1234 5678"), "{v}");
}

#[tokio::test]
async fn novedades_tienen_limite_de_tasa() {
    let (app, _) = app();
    let (a, b) = (token(&app).await, token(&app).await);
    let id = avisar(&app, &a, "accidente", "Choque entre dos autos en la esquina").await;
    for texto in ["Llegó la ambulancia", "Cortaron el tránsito", "Llegó Carabineros"] {
        let (s, _) = novedad(&app, &b, id, texto).await;
        assert_eq!(s, StatusCode::CREATED);
    }
    let (s, v) = novedad(&app, &b, id, "Ya se despejó").await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    assert!(v["error"].as_str().unwrap().contains("Espera"));
    // Otro vecino no queda bloqueado por el primero.
    let (s, _) = novedad(&app, &a, id, "Ya se despejó").await;
    assert_eq!(s, StatusCode::CREATED);
}

#[tokio::test]
async fn aviso_cerrado_no_recibe_novedades_y_se_borran_con_el_aviso() {
    let (app, db) = app();
    let t = token(&app).await;
    let id = avisar(&app, &t, "basural", "Dejaron un colchón y escombros en la esquina").await;
    let (s, _) = novedad(&app, &t, id, "Siguen botando cosas").await;
    assert_eq!(s, StatusCode::CREATED);

    let (s, _) = llamar(&app, "POST", &format!("/api/v1/incidentes/{id}/votos"), Some(&t), Some(json!({ "voto": "resuelto", "lat": LAT, "lon": LON }))).await;
    assert_eq!(s, StatusCode::OK);
    let (s, v) = novedad(&app, &t, id, "Ya lo limpiaron").await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    let (_, v) = llamar(&app, "GET", &format!("/api/v1/incidentes/{id}/novedades"), None, None).await;
    assert_eq!(v["activo"], false);
    assert_eq!(v["novedades"].as_array().unwrap().len(), 1);

    db.con(|c| c.execute("DELETE FROM incidentes WHERE id = ?1", [id])).unwrap();
    let quedan: i64 = db.con(|c| c.query_row("SELECT COUNT(*) FROM comunidad_novedades", [], |r| r.get(0))).unwrap();
    assert_eq!(quedan, 0, "las novedades se borran con el aviso");
    let (s, _) = llamar(&app, "GET", &format!("/api/v1/incidentes/{id}/novedades"), None, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn la_vi_le_llega_solo_a_quien_aviso_sin_telefonos() {
    let (app, db) = app();
    let (duena, vecina, otro) = (token(&app).await, token(&app).await, token(&app).await);
    let id = avisar(&app, &duena, "mascota_perdida", "Se perdió Canela, perrita café chica con collar rojo").await;
    let ruta = format!("/api/v1/incidentes/{id}/mensajes");

    let (s, v) = llamar(&app, "POST", &ruta, Some(&vecina), Some(json!({ "texto": "La vi recién en la plaza, iba hacia el norte. Mi número: +56 9 8765 4321" }))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v, json!({ "enviado": true }), "la respuesta no trae datos de nadie");

    // Quien avisó lo lee tal cual (el número lo dejó quien escribe, por su voluntad).
    let (s, v) = llamar(&app, "GET", &ruta, Some(&duena), None).await;
    assert_eq!(s, StatusCode::OK);
    let lista = v["mensajes"].as_array().unwrap();
    assert_eq!(lista.len(), 1);
    assert!(lista[0]["texto"].as_str().unwrap().contains("8765 4321"));
    assert!(lista[0].get("dispositivo_id").is_none());

    // Nadie más puede leerlos, ni sin token.
    let (s, _) = llamar(&app, "GET", &ruta, Some(&otro), None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = llamar(&app, "GET", &ruta, None, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);

    // Quien avisó no se escribe a sí misma.
    let (s, _) = llamar(&app, "POST", &ruta, Some(&duena), Some(json!({ "texto": "Probando si me llega a mí" }))).await;
    assert_eq!(s, StatusCode::CONFLICT);

    // El moderador también cuida los mensajes privados.
    let (s, v) = llamar(&app, "POST", &ruta, Some(&otro), Some(json!({ "texto": "La tiene un peruano de la toma, hay que ir a quitársela" }))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");

    // La estación le cuenta los mensajes solo a quien avisó.
    let (_, v) = llamar(&app, "GET", &format!("/api/v1/comunidad/estaciones?ids={id}"), Some(&duena), None).await;
    assert_eq!(v[0]["mensajes"], 1);
    let (_, v) = llamar(&app, "GET", &format!("/api/v1/comunidad/estaciones?ids={id}"), Some(&vecina), None).await;
    assert!(v[0].get("mensajes").is_none());

    // Límite: 3 por hora y por aviso.
    for _ in 0..2 {
        let (s, _) = llamar(&app, "POST", &ruta, Some(&vecina), Some(json!({ "texto": "La volví a ver cerca del almacén" }))).await;
        assert_eq!(s, StatusCode::CREATED);
    }
    let (s, _) = llamar(&app, "POST", &ruta, Some(&vecina), Some(json!({ "texto": "La volví a ver cerca del almacén" }))).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);

    // Borrar mis datos (vecina) borra sus mensajes; borrar el aviso borra el resto.
    let (s, _) = llamar(&app, "DELETE", "/api/v1/dispositivos/yo", Some(&vecina), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let n: i64 = db.con(|c| c.query_row("SELECT COUNT(*) FROM comunidad_mensajes", [], |r| r.get(0))).unwrap();
    assert_eq!(n, 0);
}

#[tokio::test]
async fn mensajes_privados_solo_en_avisos_de_mascotas() {
    let (app, _) = app();
    let (a, b) = (token(&app).await, token(&app).await);
    let id = avisar(&app, &a, "robo", "Me robaron la bicicleta afuera del almacén").await;
    let (s, _) = llamar(&app, "POST", &format!("/api/v1/incidentes/{id}/mensajes"), Some(&b), Some(json!({ "texto": "Vi la bicicleta en la feria" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn datos_abiertos_sin_textos_ni_identificadores_y_con_k_anonimato() {
    let (app, db) = app();
    let t = token(&app).await;
    // Un aviso de esta semana: no se publica todavía.
    avisar(&app, &t, "robo", "Rompieron el vidrio de un auto estacionado").await;
    let ahora = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let semana_pasada = sospechoso_server::modulos::comunidad::lunes(ahora) - 5 * 24 * 3600;
    let insertar = |cat: &str, lat: f64, lon: f64, n: usize| {
        for _ in 0..n {
            db.con(|c| {
                c.execute(
                    "INSERT INTO incidentes(categoria, lat, lon, creado, actualizado, texto) VALUES (?1, ?2, ?3, ?4, ?4, 'texto secreto del aviso')",
                    rusqlite::params![cat, lat, lon, semana_pasada],
                )
            })
            .unwrap();
        }
    };
    insertar("robo_vehiculo", LAT, LON, 3);
    insertar("robo", LAT + 0.0003, LON, 3); // misma celda de 1 km y familia: suman 6
    insertar("ruidos", LAT, LON, 4); // 4 < 5: se suprime
    insertar("mascota_perdida", -33.50, -70.60, 1); // celda con un solo aviso: se suprime

    let (s, csv, h) = crudo(&app, "GET", "/api/v1/datos/semanas.csv", None, None).await;
    assert_eq!(s, StatusCode::OK);
    assert!(h.get(header::CONTENT_TYPE).unwrap().to_str().unwrap().starts_with("text/csv"));
    let lineas: Vec<&str> = csv.lines().collect();
    assert_eq!(lineas[0], "semana,inicio,lat,lon,familia,avisos");
    assert_eq!(lineas.len(), 2, "{csv}");
    assert!(lineas[1].ends_with(",delito,6"), "{csv}");
    assert!(!csv.contains("secreto"));

    let (s, v) = llamar(&app, "GET", "/api/v1/datos/semanas.json", None, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["minimo_por_fila"], 5);
    assert_eq!(v["licencia"]["estado"], "por confirmar");
    let filas = v["filas"].as_array().unwrap();
    assert_eq!(filas.len(), 1);
    let mut claves: Vec<&String> = filas[0].as_object().unwrap().keys().collect();
    claves.sort();
    assert_eq!(claves, ["avisos", "familia", "inicio", "lat", "lon", "semana"], "solo conteos, sin ids ni textos");
    assert_eq!(filas[0]["avisos"], 6);
    assert!(!v.to_string().contains("secreto"));
}
