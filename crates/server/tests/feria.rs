//! Pruebas de integración de la feria del barrio.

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
/// Unos 330 m al sur.
const LAT_VECINO: f64 = -33.4408;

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

fn nueva(tipo: &str, titulo: &str, texto: &str) -> Value {
    json!({ "tipo": tipo, "titulo": titulo, "texto": texto, "lat": LAT, "lon": LON })
}

async fn publicar(app: &Router, t: &str, cuerpo: Value) -> (StatusCode, Value) {
    llamar(app, "POST", "/api/v1/feria/publicaciones", Some(t), Some(cuerpo)).await
}

async fn publicar_ok(app: &Router, t: &str, tipo: &str, titulo: &str) -> i64 {
    let (s, v) = publicar(app, t, nueva(tipo, titulo, "Retiro en el pasaje, de día.")).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    v["id"].as_i64().unwrap()
}

async fn lista(app: &Router, t: Option<&str>, extra: &str) -> Value {
    let (s, v) = llamar(app, "GET", &format!("/api/v1/feria?lat={LAT_VECINO}&lon={LON}{extra}"), t, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v
}

fn ids(v: &Value) -> Vec<i64> {
    v["publicaciones"].as_array().unwrap().iter().map(|p| p["id"].as_i64().unwrap()).collect()
}

fn cuenta(db: &Db, sql: &str) -> i64 {
    db.con(|c| c.query_row(sql, [], |r| r.get(0)).unwrap())
}

fn vencer(db: &Db, id: i64) {
    // Venció hace una hora y se creó hace 8 días.
    db.con(|c| {
        c.execute(
            "UPDATE feria_publicaciones SET vence = unixepoch() - 3600, creado = unixepoch() - 8 * 86400 WHERE id = ?1",
            [id],
        )
        .unwrap()
    });
}

#[tokio::test]
async fn seis_tipos_se_publican_y_se_filtran() {
    let (app, _) = app();
    let (a, b) = (token(&app).await, token(&app).await);
    publicar_ok(&app, &a, "regalo", "Silla de madera").await;
    publicar_ok(&app, &a, "necesito", "Escalera prestada por un día").await;
    let (s, v) = publicar(&app, &a, json!({ "tipo": "vendo", "titulo": "Bicicleta aro 26", "texto": "Con cambios.", "precio": 45000, "lat": LAT, "lon": LON })).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["precio"], 45000);
    assert_eq!(v["nombre"], "Se vende");
    assert_eq!(v["vence"].as_i64().unwrap() - v["creado"].as_i64().unwrap(), 7 * 24 * 3600);
    // B publica las otras tres (máximo 3 activas por dispositivo).
    let (s, v) = publicar(&app, &b, json!({ "tipo": "trueque", "titulo": "Cambio libros", "precio": 9990, "lat": LAT, "lon": LON })).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert!(v.get("precio").is_none(), "solo Se vende lleva precio: {v}");
    publicar_ok(&app, &b, "perdido", "Llaves con llavero").await;
    let (s, v) = publicar(&app, &b, json!({ "tipo": "encontrado", "titulo": "Billetera café", "texto": "En el paradero.", "pregunta": "¿Qué marca es?", "lat": LAT, "lon": LON })).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");

    let c = token(&app).await;
    let todo = lista(&app, Some(&c), "").await;
    let pubs = todo["publicaciones"].as_array().unwrap();
    assert_eq!(pubs.len(), 6);
    for p in pubs {
        // Solo la distancia: nunca coordenadas.
        assert!(p.get("lat").is_none() && p.get("lon").is_none(), "{p}");
        let d = p["distancia_m"].as_u64().unwrap();
        assert!((250..=450).contains(&d) && d % 50 == 0, "{d}");
        assert!(p.get("mia").is_none());
    }
    let vendo = lista(&app, Some(&c), "&tipo=vendo").await;
    assert_eq!(vendo["publicaciones"].as_array().unwrap().len(), 1);
    assert_eq!(vendo["publicaciones"][0]["titulo"], "Bicicleta aro 26");
    let (s, _) = llamar(&app, "GET", &format!("/api/v1/feria?lat={LAT}&lon={LON}&tipo=armas"), None, None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    // Sin token también se lee: la feria no tiene límite de lectura.
    assert_eq!(ids(&lista(&app, None, "").await).len(), 6);
    let mias = lista(&app, Some(&a), "").await;
    assert_eq!(mias["mis_activas"], 3);
    assert_eq!(mias["publicaciones"].as_array().unwrap().iter().filter(|p| p["mia"] == true).count(), 3);
}

#[tokio::test]
async fn sin_token_no_se_publica_y_lejos_no_se_ve() {
    let (app, _) = app();
    let (s, _) = llamar(&app, "POST", "/api/v1/feria/publicaciones", None, Some(nueva("regalo", "Silla", ""))).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let a = token(&app).await;
    publicar_ok(&app, &a, "regalo", "Silla de madera").await;
    // Viña del Mar: fuera de cualquier radio.
    let (_, v) = llamar(&app, "GET", "/api/v1/feria?lat=-33.0245&lon=-71.5518&radio=5000", None, None).await;
    assert_eq!(v["publicaciones"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn el_moderador_y_lo_prohibido_se_explican() {
    let (app, _) = app();
    let a = token(&app).await;
    let (s, v) = publicar(&app, &a, nueva("encontrado", "Carnet en la plaza", "Rut 12.345.678-9, documento A012345678, llamar al +56 9 8765 4321")).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "falta la pregunta: {v}");
    let (s, v) = publicar(&app, &a, json!({
        "tipo": "encontrado", "titulo": "Carnet en la plaza",
        "texto": "Rut 12.345.678-9, documento A012345678, llamar al +56 9 8765 4321",
        "pregunta": "¿En qué mes es tu cumpleaños?", "lat": LAT, "lon": LON
    })).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let texto = v["texto"].as_str().unwrap();
    for dato in ["12.345.678", "012345678", "8765"] {
        assert!(!texto.contains(dato), "{texto}");
    }
    for (tipo, titulo, motivo) in [
        ("vendo", "Pistola a fogueo", "prohibido_armas"),
        ("regalo", "Remedios para la presión", "prohibido_medicamentos"),
        ("vendo", "Cachorros de 2 meses", "prohibido_animales"),
        ("vendo", "Celular robado barato", "prohibido_procedencia"),
        ("necesito", "Marihuana para un amigo", "prohibido_drogas"),
    ] {
        let (s, v) = publicar(&app, &a, nueva(tipo, titulo, "")).await;
        assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{titulo}");
        let h = v["detalle"]["hallazgos"].as_array().unwrap().iter().find(|h| h["motivo"] == motivo).cloned();
        let h = h.unwrap_or_else(|| panic!("{titulo}: {v}"));
        assert_eq!(h["gravedad"], "bloqueo");
        assert!(h["consejo"].as_str().unwrap().len() > 20, "explica por qué: {h}");
    }
    // Perfilamiento: el mismo moderador de los avisos.
    let (s, v) = publicar(&app, &a, nueva("perdido", "Mochila azul", "Un venezolano con pinta rara la tomó")).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(v["detalle"]["hallazgos"].as_array().unwrap().iter().any(|h| h["motivo"] == "origen"), "{v}");
    // Revisar en vivo, sin guardar.
    let (s, v) = llamar(&app, "POST", "/api/v1/feria/revisar", None, Some(json!({ "tipo": "regalo", "titulo": "Doy en adopción gatita" }))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["permitido"], true);
    assert!(v["hallazgos"].as_array().unwrap().iter().any(|h| h["motivo"] == "adopcion"), "{v}");
    let (s, _) = publicar(&app, &a, json!({ "tipo": "vendo", "titulo": "Bicicleta", "precio": -5, "lat": LAT, "lon": LON })).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn maximo_tres_activas_vencen_y_se_renuevan() {
    let (app, db) = app();
    let a = token(&app).await;
    let uno = publicar_ok(&app, &a, "regalo", "Silla uno").await;
    let dos = publicar_ok(&app, &a, "regalo", "Silla dos").await;
    publicar_ok(&app, &a, "regalo", "Silla tres").await;
    let (s, v) = publicar(&app, &a, nueva("regalo", "Silla cuatro", "")).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    assert!(v["error"].as_str().unwrap().contains("3 publicaciones"));

    // Cerrar una libera el cupo y la saca de la lista.
    let (s, v) = llamar(&app, "POST", &format!("/api/v1/feria/publicaciones/{uno}/cerrar"), Some(&a), Some(json!({ "resultado": "entregado" }))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["estado"], "cerrada");
    assert!(!ids(&lista(&app, None, "").await).contains(&uno));
    publicar_ok(&app, &a, "regalo", "Silla cuatro").await;

    // Una vencida no cuenta como activa, no sale en la lista y se puede renovar si hay cupo.
    vencer(&db, dos);
    assert!(!ids(&lista(&app, None, "").await).contains(&dos));
    let (_, mias) = llamar(&app, "GET", "/api/v1/feria/mias", Some(&a), None).await;
    assert_eq!(mias["activas"], 2);
    let estados: Vec<&str> = mias["publicaciones"].as_array().unwrap().iter().map(|p| p["estado"].as_str().unwrap()).collect();
    assert!(estados.contains(&"vencida") && estados.contains(&"cerrada"), "{estados:?}");
    publicar_ok(&app, &a, "regalo", "Silla cinco").await;
    let (s, _) = llamar(&app, "POST", &format!("/api/v1/feria/publicaciones/{dos}/renovar"), Some(&a), None).await;
    assert_eq!(s, StatusCode::CONFLICT, "ya hay 3 activas");
    let (_, mias) = llamar(&app, "GET", "/api/v1/feria/mias", Some(&a), None).await;
    let otra = mias["publicaciones"][0]["id"].as_i64().unwrap();
    llamar(&app, "POST", &format!("/api/v1/feria/publicaciones/{otra}/cerrar"), Some(&a), None).await;
    let (s, v) = llamar(&app, "POST", &format!("/api/v1/feria/publicaciones/{dos}/renovar"), Some(&a), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["estado"], "activa");
    assert!(ids(&lista(&app, None, "").await).contains(&dos));
    // Nadie más puede renovar ni cerrar lo ajeno.
    let b = token(&app).await;
    let (s, _) = llamar(&app, "POST", &format!("/api/v1/feria/publicaciones/{dos}/cerrar"), Some(&b), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn limite_de_tasa_al_publicar() {
    let (app, _) = app();
    let a = token(&app).await;
    for i in 0..6 {
        let id = publicar_ok(&app, &a, "regalo", &format!("Cosa número {i}")).await;
        llamar(&app, "POST", &format!("/api/v1/feria/publicaciones/{id}/cerrar"), Some(&a), None).await;
    }
    let (s, _) = publicar(&app, &a, nueva("regalo", "Una más", "")).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn me_interesa_abre_una_conversacion_privada() {
    let (app, db) = app();
    let (a, b, c) = (token(&app).await, token(&app).await, token(&app).await);
    let id = publicar_ok(&app, &a, "vendo", "Mesa de centro").await;
    let (s, _) = llamar(&app, "POST", &format!("/api/v1/feria/publicaciones/{id}/interes"), Some(&a), None).await;
    assert_eq!(s, StatusCode::CONFLICT, "no hay conversación con uno mismo");

    let (s, conv) = llamar(&app, "POST", &format!("/api/v1/feria/publicaciones/{id}/interes"), Some(&b), Some(json!({ "mensaje": "Hola, ¿sigue disponible?" }))).await;
    assert_eq!(s, StatusCode::CREATED, "{conv}");
    let cid = conv["id"].as_i64().unwrap();
    assert_eq!(conv["rol"], "interesado");
    assert_eq!(conv["puede_escribir"], true);
    // Repetir no crea otra.
    let (s, otra) = llamar(&app, "POST", &format!("/api/v1/feria/publicaciones/{id}/interes"), Some(&b), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(otra["id"], cid);
    assert_eq!(lista(&app, Some(&b), "").await["publicaciones"][0]["conversacion"], cid);

    // A tiene un mensaje nuevo, sin saber quién es B.
    let (_, r) = llamar(&app, "GET", &format!("/api/v1/feria/resumen?lat={LAT}&lon={LON}"), Some(&a), None).await;
    assert_eq!(r["nuevos"], 1);
    assert_eq!(r["publicaciones"], 1);
    let (_, lista_a) = llamar(&app, "GET", "/api/v1/feria/conversaciones", Some(&a), None).await;
    assert_eq!(lista_a["nuevos"], 1);
    assert_eq!(lista_a["conversaciones"][0]["rol"], "dueno");
    let (s, vista) = llamar(&app, "GET", &format!("/api/v1/feria/conversaciones/{cid}"), Some(&a), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(vista["mensajes"].as_array().unwrap().len(), 1);
    assert_eq!(vista["mensajes"][0]["mio"], false);
    let (_, r) = llamar(&app, "GET", &format!("/api/v1/feria/resumen?lat={LAT}&lon={LON}"), Some(&a), None).await;
    assert_eq!(r["nuevos"], 0, "abrirla la marca como leída");

    // Los mensajes pasan por el moderador: el teléfono no sale.
    let (s, v) = llamar(&app, "POST", &format!("/api/v1/feria/conversaciones/{cid}/mensajes"), Some(&a), Some(json!({ "texto": "Sí. Llámame al +56 9 8765 4321" }))).await;
    assert_eq!(s, StatusCode::CREATED);
    let ultimo = v["mensajes"].as_array().unwrap().last().unwrap().clone();
    assert!(!ultimo["texto"].as_str().unwrap().contains("8765"), "{ultimo}");
    let (s, v) = llamar(&app, "POST", &format!("/api/v1/feria/conversaciones/{cid}/mensajes"), Some(&b), Some(json!({ "texto": "Ese es el de la casa 14, un flaite" }))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    let (s, _) = llamar(&app, "POST", &format!("/api/v1/feria/conversaciones/{cid}/mensajes"), Some(&b), Some(json!({ "texto": "x".repeat(301) }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    // Un tercero no ve ni escribe.
    let (s, _) = llamar(&app, "GET", &format!("/api/v1/feria/conversaciones/{cid}"), Some(&c), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = llamar(&app, "POST", &format!("/api/v1/feria/conversaciones/{cid}/mensajes"), Some(&c), Some(json!({ "texto": "Hola" }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // Cerrar la publicación borra la conversación y sus mensajes.
    llamar(&app, "POST", &format!("/api/v1/feria/publicaciones/{id}/cerrar"), Some(&a), Some(json!({ "resultado": "entregado" }))).await;
    let (s, _) = llamar(&app, "GET", &format!("/api/v1/feria/conversaciones/{cid}"), Some(&b), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(cuenta(&db, "SELECT COUNT(*) FROM feria_conversaciones"), 0);
    assert_eq!(cuenta(&db, "SELECT COUNT(*) FROM feria_mensajes"), 0);
    let (_, r) = llamar(&app, "GET", &format!("/api/v1/feria/resumen?lat={LAT}&lon={LON}"), None, None).await;
    assert_eq!(r["entregados_mes"], 1);
}

#[tokio::test]
async fn la_conversacion_se_borra_cuando_vence_la_publicacion() {
    let (app, db) = app();
    let (a, b) = (token(&app).await, token(&app).await);
    let id = publicar_ok(&app, &a, "regalo", "Plantas de interior").await;
    let (_, conv) = llamar(&app, "POST", &format!("/api/v1/feria/publicaciones/{id}/interes"), Some(&b), None).await;
    let cid = conv["id"].as_i64().unwrap();
    assert_eq!(conv["mensajes"][0]["tipo"], "interes");
    vencer(&db, id);
    let (s, _) = llamar(&app, "GET", &format!("/api/v1/feria/conversaciones/{cid}"), Some(&a), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert_eq!(cuenta(&db, "SELECT COUNT(*) FROM feria_mensajes"), 0);
    let (_, lista_b) = llamar(&app, "GET", "/api/v1/feria/conversaciones", Some(&b), None).await;
    assert_eq!(lista_b["conversaciones"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn objeto_encontrado_se_entrega_solo_si_la_respuesta_coincide() {
    let (app, _) = app();
    let (quien_encontro, impostor, dueno) = (token(&app).await, token(&app).await, token(&app).await);
    let (s, v) = publicar(&app, &quien_encontro, json!({
        "tipo": "encontrado", "titulo": "Llaves con llavero", "texto": "En la banca de la plaza.",
        "pregunta": "¿De qué color es el llavero?", "lat": LAT, "lon": LON
    })).await;
    assert_eq!(s, StatusCode::CREATED);
    let id = v["id"].as_i64().unwrap();
    assert_eq!(lista(&app, None, "").await["publicaciones"][0]["pregunta"], "¿De qué color es el llavero?");

    let ruta = format!("/api/v1/feria/publicaciones/{id}/interes");
    let (s, _) = llamar(&app, "POST", &ruta, Some(&impostor), Some(json!({ "mensaje": "Es mío" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "sin responder la pregunta no se reclama");
    let (s, conv) = llamar(&app, "POST", &ruta, Some(&impostor), Some(json!({ "respuesta": "Azul" }))).await;
    assert_eq!(s, StatusCode::CREATED);
    let falso = conv["id"].as_i64().unwrap();
    assert_eq!(conv["verificacion"], "pendiente");
    assert_eq!(conv["puede_escribir"], false);
    assert_eq!(conv["mensajes"][0]["tipo"], "respuesta");
    let escribir = |cid: i64| format!("/api/v1/feria/conversaciones/{cid}/mensajes");
    let (s, _) = llamar(&app, "POST", &escribir(falso), Some(&impostor), Some(json!({ "texto": "¿Y?" }))).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, _) = llamar(&app, "POST", &escribir(falso), Some(&quien_encontro), Some(json!({ "texto": "Hola" }))).await;
    assert_eq!(s, StatusCode::CONFLICT, "primero se revisa la respuesta");
    let (s, _) = llamar(&app, "POST", &format!("/api/v1/feria/conversaciones/{falso}/verificar"), Some(&impostor), Some(json!({ "coincide": true }))).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "no se verifica uno mismo");
    let (s, v) = llamar(&app, "POST", &format!("/api/v1/feria/conversaciones/{falso}/verificar"), Some(&quien_encontro), Some(json!({ "coincide": false }))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["verificacion"], "no_coincide");
    // Un solo intento: volver a reclamar devuelve la misma conversación cerrada.
    let (s, v) = llamar(&app, "POST", &ruta, Some(&impostor), Some(json!({ "respuesta": "Rojo" }))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["verificacion"], "no_coincide");
    let (s, _) = llamar(&app, "POST", &escribir(falso), Some(&impostor), Some(json!({ "texto": "Era rojo" }))).await;
    assert_eq!(s, StatusCode::CONFLICT);

    let (_, conv) = llamar(&app, "POST", &ruta, Some(&dueno), Some(json!({ "respuesta": "Verde, con una chapita de fútbol" }))).await;
    let real = conv["id"].as_i64().unwrap();
    let (_, v) = llamar(&app, "POST", &format!("/api/v1/feria/conversaciones/{real}/verificar"), Some(&quien_encontro), Some(json!({ "coincide": true }))).await;
    assert_eq!(v["verificacion"], "coincide");
    assert_eq!(v["puede_escribir"], true);
    let (s, _) = llamar(&app, "POST", &escribir(real), Some(&quien_encontro), Some(json!({ "texto": "¡Son tuyas! Juntémonos en la plaza a las 11" }))).await;
    assert_eq!(s, StatusCode::CREATED);
    let (s, v) = llamar(&app, "POST", &escribir(real), Some(&dueno), Some(json!({ "texto": "Gracias, ahí estaré" }))).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(v["mensajes"].as_array().unwrap().len(), 3);
}

#[tokio::test]
async fn tres_reportes_ocultan_una_publicacion() {
    let (app, db) = app();
    let a = token(&app).await;
    let id = publicar_ok(&app, &a, "vendo", "Zapatillas nuevas").await;
    let ruta = format!("/api/v1/feria/publicaciones/{id}/reportes");
    let (s, _) = llamar(&app, "POST", &ruta, Some(&a), Some(json!({ "motivo": "estafa" }))).await;
    assert_eq!(s, StatusCode::CONFLICT, "lo propio no se reporta");
    let b = token(&app).await;
    llamar(&app, "POST", &format!("/api/v1/feria/publicaciones/{id}/interes"), Some(&b), None).await;
    let (s, _) = llamar(&app, "POST", &ruta, Some(&b), Some(json!({ "motivo": "no_existe" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    for _ in 0..2 {
        let (s, v) = llamar(&app, "POST", &ruta, Some(&b), Some(json!({ "motivo": "estafa" }))).await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(v["oculta"], false, "repetir no suma");
    }
    let c = token(&app).await;
    llamar(&app, "POST", &ruta, Some(&c), Some(json!({ "motivo": "prohibido" }))).await;
    assert!(ids(&lista(&app, None, "").await).contains(&id));
    let d = token(&app).await;
    let (_, v) = llamar(&app, "POST", &ruta, Some(&d), Some(json!({ "motivo": "estafa" }))).await;
    assert_eq!(v["oculta"], true);
    assert!(!ids(&lista(&app, None, "").await).contains(&id));
    assert_eq!(cuenta(&db, "SELECT COUNT(*) FROM feria_conversaciones"), 0);
    let (_, mias) = llamar(&app, "GET", "/api/v1/feria/mias", Some(&a), None).await;
    assert_eq!(mias["publicaciones"][0]["estado"], "oculta");
    let (s, _) = llamar(&app, "POST", &format!("/api/v1/feria/publicaciones/{id}/renovar"), Some(&a), None).await;
    assert_eq!(s, StatusCode::CONFLICT);
}

#[tokio::test]
async fn reportar_mensajes_los_oculta_y_pausa_a_quien_acumula_tres() {
    let (app, _) = app();
    let molesto = token(&app).await;
    let propia = publicar_ok(&app, &molesto, "regalo", "Revistas viejas").await;
    let mut vecinos = Vec::new();
    for i in 0..3 {
        let v = token(&app).await;
        let id = publicar_ok(&app, &v, "regalo", &format!("Libro {i}")).await;
        let (_, conv) = llamar(&app, "POST", &format!("/api/v1/feria/publicaciones/{id}/interes"), Some(&molesto), Some(json!({ "mensaje": "Paga antes por transferencia" }))).await;
        let msj = conv["mensajes"][0]["id"].as_i64().unwrap();
        vecinos.push((v, conv["id"].as_i64().unwrap(), msj));
    }
    let (v0, c0, m0) = &vecinos[0];
    let (s, _) = llamar(&app, "POST", &format!("/api/v1/feria/mensajes/{m0}/reportes"), Some(&molesto), Some(json!({ "motivo": "estafa" }))).await;
    assert_eq!(s, StatusCode::CONFLICT, "el propio mensaje no se reporta");
    let (s, _) = llamar(&app, "POST", &format!("/api/v1/feria/mensajes/{m0}/reportes"), Some(v0), Some(json!({ "motivo": "estafa" }))).await;
    assert_eq!(s, StatusCode::OK);
    let (_, vista) = llamar(&app, "GET", &format!("/api/v1/feria/conversaciones/{c0}"), Some(&molesto), None).await;
    assert_eq!(vista["mensajes"][0]["oculto"], true);
    assert_eq!(vista["mensajes"][0]["texto"], "");
    // Un tercero que no está en la conversación no puede reportar.
    let extra = token(&app).await;
    let (s, _) = llamar(&app, "POST", &format!("/api/v1/feria/mensajes/{m0}/reportes"), Some(&extra), Some(json!({ "motivo": "estafa" }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    for (v, _, m) in &vecinos[1..] {
        llamar(&app, "POST", &format!("/api/v1/feria/mensajes/{m}/reportes"), Some(v), Some(json!({ "motivo": "estafa" }))).await;
    }
    let (s, v) = publicar(&app, &molesto, nueva("regalo", "Otra cosa", "")).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{v}");
    assert!(!ids(&lista(&app, None, "").await).contains(&propia), "sus publicaciones dejan de verse");
}

#[tokio::test]
async fn bloquear_corta_la_conversacion_y_esconde_en_ambos_sentidos() {
    let (app, db) = app();
    let (a, b) = (token(&app).await, token(&app).await);
    let de_a = publicar_ok(&app, &a, "regalo", "Cajas de mudanza").await;
    let de_b = publicar_ok(&app, &b, "necesito", "Alguien que preste un taladro").await;
    let (_, conv) = llamar(&app, "POST", &format!("/api/v1/feria/publicaciones/{de_a}/interes"), Some(&b), None).await;
    let cid = conv["id"].as_i64().unwrap();
    let (s, _) = llamar(&app, "POST", &format!("/api/v1/feria/conversaciones/{cid}/bloquear"), Some(&a), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(cuenta(&db, "SELECT COUNT(*) FROM feria_conversaciones"), 0);
    assert!(!ids(&lista(&app, Some(&a), "").await).contains(&de_b));
    assert!(!ids(&lista(&app, Some(&b), "").await).contains(&de_a));
    let (s, _) = llamar(&app, "POST", &format!("/api/v1/feria/publicaciones/{de_a}/interes"), Some(&b), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // Otros vecinos siguen viendo ambas.
    let c = token(&app).await;
    let vistas = ids(&lista(&app, Some(&c), "").await);
    assert!(vistas.contains(&de_a) && vistas.contains(&de_b));
    // Bloquear desde una publicación, sin conversación.
    let (s, _) = llamar(&app, "POST", &format!("/api/v1/feria/publicaciones/{de_b}/bloquear"), Some(&c), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert!(!ids(&lista(&app, Some(&c), "").await).contains(&de_b));
}

#[tokio::test]
async fn buena_onda_sin_nombres_con_limite_y_reportes() {
    let (app, _) = app();
    let a = token(&app).await;
    let gracias = |texto: &str| json!({ "texto": texto, "lat": LAT, "lon": LON });
    let (s, v) = llamar(&app, "POST", "/api/v1/feria/gracias", Some(&a), Some(gracias("Gracias a Pedro por ayudarme con la rueda"))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(v["detalle"]["hallazgos"].as_array().unwrap().iter().any(|h| h["motivo"] == "nombre"), "{v}");
    let (s, v) = llamar(&app, "POST", "/api/v1/feria/gracias", Some(&a), Some(gracias("Gracias al vecino que me ayudó con la rueda"))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let gid = v["id"].as_i64().unwrap();
    let l = lista(&app, None, "").await;
    assert_eq!(l["gracias_mes"], 1);
    assert_eq!(l["gracias"][0]["texto"], "Gracias al vecino que me ayudó con la rueda");
    assert!(l["gracias"][0].get("lat").is_none());
    let (_, r) = llamar(&app, "GET", &format!("/api/v1/feria/resumen?lat={LAT}&lon={LON}"), None, None).await;
    assert_eq!(r["gracias_mes"], 1);
    for texto in ["Gracias a quien devolvió mi gato", "Gracias por barrer la vereda"] {
        let (s, _) = llamar(&app, "POST", "/api/v1/feria/gracias", Some(&a), Some(gracias(texto))).await;
        assert_eq!(s, StatusCode::CREATED);
    }
    let (s, _) = llamar(&app, "POST", "/api/v1/feria/gracias", Some(&a), Some(gracias("Gracias por todo, vecinos"))).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    for _ in 0..3 {
        let t = token(&app).await;
        llamar(&app, "POST", &format!("/api/v1/feria/gracias/{gid}/reportes"), Some(&t), Some(json!({ "motivo": "ofensivo" }))).await;
    }
    assert_eq!(lista(&app, None, "").await["gracias_mes"], 2);
}

#[tokio::test]
async fn borrar_mis_datos_borra_la_feria() {
    let (app, db) = app();
    let (a, b) = (token(&app).await, token(&app).await);
    let id = publicar_ok(&app, &a, "regalo", "Juguetes de guagua").await;
    llamar(&app, "POST", &format!("/api/v1/feria/publicaciones/{id}/interes"), Some(&b), Some(json!({ "mensaje": "Me sirven" }))).await;
    llamar(&app, "POST", "/api/v1/feria/gracias", Some(&a), Some(json!({ "texto": "Gracias a quien me prestó la escalera", "lat": LAT, "lon": LON }))).await;
    let (s, _) = llamar(&app, "DELETE", "/api/v1/dispositivos/yo", Some(&a), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    for tabla in ["feria_publicaciones", "feria_conversaciones", "feria_mensajes", "feria_gracias"] {
        assert_eq!(cuenta(&db, &format!("SELECT COUNT(*) FROM {tabla}")), 0, "{tabla}");
    }
}
