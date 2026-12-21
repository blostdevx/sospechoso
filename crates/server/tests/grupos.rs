//! Grupos de vecinos: invitación, alias, sirena en vivo con ticket, anuncios y baja.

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

/// Crea un grupo y devuelve (id, código).
async fn crear(app: &Router, t: &str, nombre: &str, alias: &str) -> (i64, String) {
    let (s, v) = llamar(app, "POST", "/api/v1/grupos", Some(t), Some(json!({ "nombre": nombre, "alias": alias }))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    (v["id"].as_i64().unwrap(), v["codigo"].as_str().unwrap().to_string())
}

async fn unirse(app: &Router, t: &str, codigo: &str, alias: &str) -> (StatusCode, Value) {
    llamar(app, "POST", "/api/v1/grupos/unirse", Some(t), Some(json!({ "codigo": codigo, "alias": alias }))).await
}

async fn ver(app: &Router, t: &str, id: i64) -> Value {
    let (s, v) = llamar(app, "GET", &format!("/api/v1/grupos/{id}"), Some(t), None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    v
}

fn aliases(v: &Value) -> Vec<String> {
    v["miembros"].as_array().unwrap().iter().map(|m| m["alias"].as_str().unwrap().to_string()).collect()
}

fn admin(v: &Value) -> String {
    v["miembros"].as_array().unwrap().iter().find(|m| m["admin"] == true).unwrap()["alias"].as_str().unwrap().to_string()
}

/// Abre el flujo en vivo con un ticket nuevo y devuelve su cuerpo.
async fn flujo(app: &Router, t: &str) -> Body {
    let (s, v) = llamar(app, "POST", "/api/v1/grupos/vivo/ticket", Some(t), None).await;
    assert_eq!(s, StatusCode::CREATED);
    let ticket = v["ticket"].as_str().unwrap();
    let res = app.clone().oneshot(Request::get(format!("/api/v1/grupos/vivo?ticket={ticket}")).body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert_eq!(res.headers()[header::CONTENT_TYPE], "text/event-stream");
    let mut cuerpo = res.into_body();
    assert_eq!(evento(&mut cuerpo).await.0, "listo");
    cuerpo
}

/// Siguiente evento SSE (tipo, datos), o None si no llega en medio segundo.
async fn evento_o_nada(cuerpo: &mut Body, espera: Duration) -> Option<(String, Value)> {
    let fin = tokio::time::Instant::now() + espera;
    let mut buf = String::new();
    loop {
        if let Some(i) = buf.find("\n\n") {
            let bloque: String = buf.drain(..i + 2).collect();
            let mut tipo = String::new();
            let mut datos = String::new();
            for linea in bloque.lines() {
                if let Some(x) = linea.strip_prefix("event: ") {
                    tipo = x.to_string();
                } else if let Some(x) = linea.strip_prefix("data: ") {
                    datos.push_str(x);
                }
            }
            if !tipo.is_empty() {
                return Some((tipo, serde_json::from_str(&datos).unwrap_or(Value::Null)));
            }
            continue;
        }
        let frame = tokio::time::timeout_at(fin, cuerpo.frame()).await.ok()??.ok()?;
        if let Some(d) = frame.data_ref() {
            buf.push_str(std::str::from_utf8(d).unwrap());
        }
    }
}

async fn evento(cuerpo: &mut Body) -> (String, Value) {
    evento_o_nada(cuerpo, Duration::from_secs(3)).await.expect("no llegó el evento")
}

#[tokio::test]
async fn crear_invitar_y_unirse_con_alias() {
    let (app, _) = app();
    let (a, b) = (token(&app).await, token(&app).await);
    let (id, codigo) = crear(&app, &a, "  Pasaje   Los Aromos ", "Tía Marta").await;
    assert_eq!(codigo.len(), 8);
    assert!(!codigo.contains(['0', 'O', '1', 'I', 'L']), "{codigo}");

    // Vista previa antes de unirse: nombre y cuántos son, sin alias de nadie.
    let (s, prev) = llamar(&app, "GET", &format!("/api/v1/grupos/invitacion/{}", codigo.to_lowercase()), Some(&b), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(prev["nombre"], "Pasaje Los Aromos");
    assert_eq!(prev["miembros"], 1);
    assert_eq!(prev["ya_eres_parte"], false);
    assert!(prev.get("miembros_alias").is_none());

    // El código se acepta con guion y en minúsculas.
    let con_guion = format!("{}-{}", &codigo[..4], &codigo[4..]).to_lowercase();
    let (s, v) = unirse(&app, &b, &con_guion, "Casa azul").await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["id"].as_i64().unwrap(), id);
    let (s, v) = unirse(&app, &b, &codigo, "Otra vez").await;
    assert_eq!(s, StatusCode::OK, "unirse dos veces no duplica");
    assert_eq!(v["nuevo"], false);

    let g = ver(&app, &b, id).await;
    assert_eq!(aliases(&g), ["Tía Marta", "Casa azul"]);
    assert_eq!(admin(&g), "Tía Marta");
    assert_eq!(g["yo"]["alias"], "Casa azul");
    assert!(g["invitacion"].is_null(), "solo quien administra ve el código");
    assert_eq!(g["yo"]["puede"], json!(["pedir_ayuda"]), "la web recibe lo que cada uno puede hacer");
    let puede_a = ver(&app, &a, id).await["yo"]["puede"].clone();
    for accion in ["invitar", "cambiar_codigo", "sacar", "traspasar", "publicar", "quitar_anuncio", "probar_con_el_grupo", "calmar_ajena"] {
        assert!(puede_a.as_array().unwrap().iter().any(|x| x == accion), "{accion}: {puede_a}");
    }
    assert_eq!(ver(&app, &a, id).await["invitacion"]["codigo"], codigo.as_str());
    // Nada que identifique al dispositivo.
    let texto = g.to_string();
    assert!(!texto.contains("dispositivo") && !texto.contains("token"), "{texto}");

    let (_, lista) = llamar(&app, "GET", "/api/v1/grupos", Some(&b), None).await;
    assert_eq!(lista["grupos"][0]["nombre"], "Pasaje Los Aromos");
    assert_eq!(lista["grupos"][0]["miembros"], 2);
    assert_eq!(lista["grupos"][0]["admin"], false);

    // Un tercero que no es parte no ve nada.
    let c = token(&app).await;
    let (s, _) = llamar(&app, "GET", &format!("/api/v1/grupos/{id}"), Some(&c), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = llamar(&app, "GET", "/api/v1/grupos", None, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn alias_y_nombres_se_revisan() {
    let (app, _) = app();
    let (a, b) = (token(&app).await, token(&app).await);
    let (s, _) = llamar(&app, "POST", "/api/v1/grupos", Some(&a), Some(json!({ "nombre": "Pasaje Los Aromos", "alias": "+56 9 8765 4321" }))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "el teléfono no puede ser alias");
    let (s, _) = llamar(&app, "POST", "/api/v1/grupos", Some(&a), Some(json!({ "nombre": "Los venecos del pasaje", "alias": "Tía Marta" }))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, _) = llamar(&app, "POST", "/api/v1/grupos", Some(&a), Some(json!({ "nombre": "Pasaje Los Aromos", "alias": "" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);

    let (_, codigo) = crear(&app, &a, "Pasaje Los Aromos", "Tía Marta").await;
    let (s, v) = unirse(&app, &b, &codigo, "tía marta").await;
    assert_eq!(s, StatusCode::CONFLICT, "alias repetido en el mismo grupo: {v}");
    let (s, _) = unirse(&app, &b, "K7MP-3QX0", "Casa azul").await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "el cero no existe en los códigos");
    let (s, _) = unirse(&app, &b, "K7MP-3QXA", "Casa azul").await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn codigo_vence_y_se_rota() {
    let (app, db) = app();
    let (a, b, c) = (token(&app).await, token(&app).await, token(&app).await);
    let (id, codigo) = crear(&app, &a, "Block 4", "Conserje").await;
    let (_, v) = llamar(&app, "GET", &format!("/api/v1/grupos/invitacion/{codigo}"), Some(&b), None).await;
    let semana = 7 * 24 * 3600;
    assert!((v["vence"].as_i64().unwrap() - v["ahora"].as_i64().unwrap() - semana).abs() <= 2, "vence en 7 días: {v}");

    db.con(|c| c.execute("UPDATE grupos SET codigo_vence = 1 WHERE id = ?1", [id])).unwrap();
    let (s, v) = unirse(&app, &b, &codigo, "Depto 21").await;
    assert_eq!(s, StatusCode::GONE, "{v}");
    assert!(v["error"].as_str().unwrap().contains("venció"));

    let (s, _) = llamar(&app, "POST", &format!("/api/v1/grupos/{id}/codigo"), Some(&b), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "quien no es parte no rota");
    let (s, nuevo) = llamar(&app, "POST", &format!("/api/v1/grupos/{id}/codigo"), Some(&a), None).await;
    assert_eq!(s, StatusCode::OK);
    let nuevo = nuevo["codigo"].as_str().unwrap().to_string();
    assert_ne!(nuevo, codigo);
    assert_eq!(unirse(&app, &b, &nuevo, "Depto 21").await.0, StatusCode::CREATED);
    assert_eq!(unirse(&app, &c, &codigo, "Depto 33").await.0, StatusCode::NOT_FOUND, "el código viejo ya no sirve");
    let (s, _) = llamar(&app, "POST", &format!("/api/v1/grupos/{id}/codigo"), Some(&b), None).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "un miembro no rota el código");
}

#[tokio::test]
async fn administrar_sacar_traspasar_y_salir() {
    let (app, _) = app();
    let (a, b, c) = (token(&app).await, token(&app).await, token(&app).await);
    let (id, codigo) = crear(&app, &a, "Villa Las Rosas", "Presidenta").await;
    unirse(&app, &b, &codigo, "Casa 5").await;
    unirse(&app, &c, &codigo, "Casa 9").await;
    let g = ver(&app, &a, id).await;
    let id_de = |alias: &str| g["miembros"].as_array().unwrap().iter().find(|m| m["alias"] == alias).unwrap()["id"].as_i64().unwrap();
    let (m_a, m_b, m_c) = (id_de("Presidenta"), id_de("Casa 5"), id_de("Casa 9"));

    let (s, _) = llamar(&app, "DELETE", &format!("/api/v1/grupos/{id}/miembros/{m_c}"), Some(&b), None).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "un miembro no saca a nadie");
    let (s, _) = llamar(&app, "DELETE", &format!("/api/v1/grupos/{id}/miembros/{m_a}"), Some(&a), None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "para salir se usa salir");

    let mut vivo_c = flujo(&app, &c).await;
    let (s, _) = llamar(&app, "DELETE", &format!("/api/v1/grupos/{id}/miembros/{m_c}"), Some(&a), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (tipo, datos) = evento(&mut vivo_c).await;
    assert_eq!((tipo.as_str(), datos["grupo"].as_str()), ("expulsado", Some("Villa Las Rosas")));
    assert_eq!(llamar(&app, "GET", &format!("/api/v1/grupos/{id}"), Some(&c), None).await.0, StatusCode::NOT_FOUND);

    let (s, v) = llamar(&app, "POST", &format!("/api/v1/grupos/{id}/admin"), Some(&a), Some(json!({ "miembro": m_b }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(admin(&ver(&app, &a, id).await), "Casa 5");
    let (s, _) = llamar(&app, "POST", &format!("/api/v1/grupos/{id}/codigo"), Some(&a), None).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "ya no administra");

    // Sale quien administra: pasa al más antiguo que queda.
    let (s, v) = llamar(&app, "DELETE", &format!("/api/v1/grupos/{id}/yo"), Some(&b), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["nuevo_admin"], "Presidenta");
    assert_eq!(v["grupo_borrado"], false);
    // Sale la última: el grupo se borra.
    let (_, v) = llamar(&app, "DELETE", &format!("/api/v1/grupos/{id}/yo"), Some(&a), None).await;
    assert_eq!(v["grupo_borrado"], true);
    assert_eq!(unirse(&app, &c, &codigo, "Casa 9").await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn limites_de_grupos_y_miembros() {
    let (app, db) = app();
    let a = token(&app).await;
    let (id, codigo) = crear(&app, &a, "Pasaje número 1", "Yo").await;
    // Otros 9 directo en la base (crear tiene su propio límite de ritmo).
    db.con(|c| -> rusqlite::Result<()> {
        for i in 2..=10 {
            c.execute("INSERT INTO grupos(nombre, codigo, codigo_vence, creado) VALUES (?1, ?2, 9999999999, 0)", rusqlite::params![format!("Pasaje número {i}"), format!("RELLENO{i}")])?;
            c.execute(
                "INSERT INTO grupo_miembros(grupo_id, dispositivo_id, alias, admin, unido)
                 SELECT last_insert_rowid(), dispositivo_id, 'Yo', 1, 0 FROM grupo_miembros WHERE grupo_id = ?1",
                [id],
            )?;
        }
        Ok(())
    })
    .unwrap();
    let (_, lista) = llamar(&app, "GET", "/api/v1/grupos", Some(&a), None).await;
    assert_eq!(lista["grupos"].as_array().unwrap().len(), 10);
    let (s, v) = llamar(&app, "POST", "/api/v1/grupos", Some(&a), Some(json!({ "nombre": "Uno más", "alias": "Yo" }))).await;
    assert_eq!(s, StatusCode::CONFLICT, "máximo 10 grupos por dispositivo: {v}");

    // Se llena un grupo hasta 200 directo en la base.
    db.con(|c| -> rusqlite::Result<()> {
        for i in 0..199 {
            c.execute("INSERT INTO dispositivos(token_hash, creado) VALUES (?1, 0)", [format!("relleno-{i}")])?;
            c.execute(
                "INSERT INTO grupo_miembros(grupo_id, dispositivo_id, alias, admin, unido) VALUES (?1, last_insert_rowid(), ?2, 0, 1)",
                rusqlite::params![id, format!("Vecino {i}")],
            )?;
        }
        Ok(())
    })
    .unwrap();
    let b = token(&app).await;
    let (s, v) = unirse(&app, &b, &codigo, "El 201").await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
    assert!(v["error"].as_str().unwrap().contains("200"));
}

#[tokio::test]
async fn el_flujo_en_vivo_pide_ticket_de_un_solo_uso() {
    let (app, db) = app();
    let a = token(&app).await;
    let (s, _) = llamar(&app, "GET", "/api/v1/grupos/vivo", None, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "sin ticket no hay flujo");
    let (s, _) = llamar(&app, "GET", &format!("/api/v1/grupos/vivo?ticket={a}"), None, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "el token permanente no sirve como ticket");
    let (s, _) = llamar(&app, "POST", "/api/v1/grupos/vivo/ticket", None, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "el ticket se pide con el token");

    let (_, v) = llamar(&app, "POST", "/api/v1/grupos/vivo/ticket", Some(&a), None).await;
    let ticket = v["ticket"].as_str().unwrap().to_string();
    assert_eq!(v["vence_en"], 60);
    assert_ne!(ticket, a);
    let res = app.clone().oneshot(Request::get(format!("/api/v1/grupos/vivo?ticket={ticket}")).body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let (s, _) = llamar(&app, "GET", &format!("/api/v1/grupos/vivo?ticket={ticket}"), None, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "un ticket abre un solo flujo");

    // Vencido: no sirve.
    let (_, v) = llamar(&app, "POST", "/api/v1/grupos/vivo/ticket", Some(&a), None).await;
    let viejo = v["ticket"].as_str().unwrap().to_string();
    db.con(|c| c.execute("UPDATE grupo_tickets SET vence = 1", [])).unwrap();
    let (s, _) = llamar(&app, "GET", &format!("/api/v1/grupos/vivo?ticket={viejo}"), None, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    // En la base no queda el ticket en claro.
    let guardados: i64 = db.con(|c| c.query_row("SELECT COUNT(*) FROM grupo_tickets WHERE hash = ?1", [&viejo], |r| r.get(0))).unwrap();
    assert_eq!(guardados, 0);
}

#[tokio::test]
async fn la_sirena_llega_al_instante_a_los_miembros() {
    let (app, _) = app();
    let (a, b, c, fuera) = (token(&app).await, token(&app).await, token(&app).await, token(&app).await);
    let (id, codigo) = crear(&app, &a, "Pasaje Los Aromos", "Tía Marta").await;
    unirse(&app, &b, &codigo, "Casa azul").await;
    unirse(&app, &c, &codigo, "Depto 3").await;
    let mut vivo_a = flujo(&app, &a).await;
    let mut vivo_c = flujo(&app, &c).await;
    let mut vivo_fuera = flujo(&app, &fuera).await;
    // Avisos de que se unieron otros: se ignoran aquí.

    let (s, v) = llamar(&app, "POST", &format!("/api/v1/grupos/{id}/sirena"), Some(&b), Some(json!({}))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["avisados"], 2);
    assert_eq!(v["en_linea"], 2, "a y c tienen el flujo abierto");
    assert_eq!(v["prueba"], false);
    let sirena = v["id"].as_i64().unwrap();

    for vivo in [&mut vivo_a, &mut vivo_c] {
        let (tipo, d) = evento(vivo).await;
        assert_eq!(tipo, "sirena");
        assert_eq!(d["grupo"], "Pasaje Los Aromos");
        assert_eq!(d["alias"], "Casa azul");
        assert_eq!(d["prueba"], false);
    }
    assert!(evento_o_nada(&mut vivo_fuera, Duration::from_millis(300)).await.is_none(), "a quien no es parte no le llega");

    // Doble toque en un minuto: no se repite.
    let (_, v) = llamar(&app, "POST", &format!("/api/v1/grupos/{id}/sirena"), Some(&b), Some(json!({}))).await;
    assert_eq!(v["repetida"], true);
    assert_eq!(v["id"].as_i64().unwrap(), sirena);
    assert!(evento_o_nada(&mut vivo_a, Duration::from_millis(300)).await.is_none());

    let (_, g) = llamar(&app, "GET", "/api/v1/grupos", Some(&a), None).await;
    assert_eq!(g["grupos"][0]["alerta"]["alias"], "Casa azul");
    assert_eq!(g["grupos"][0]["alerta"]["mia"], false);

    // Quien pidió ayuda avisa que ya está bien.
    let (s, _) = llamar(&app, "POST", &format!("/api/v1/grupos/{id}/sirena/{sirena}/calma"), Some(&c), None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = llamar(&app, "POST", &format!("/api/v1/grupos/{id}/sirena/{sirena}/calma"), Some(&b), None).await;
    assert_eq!(s, StatusCode::OK);
    let (tipo, d) = evento(&mut vivo_a).await;
    assert_eq!((tipo.as_str(), d["alias"].as_str()), ("calma", Some("Casa azul")));
    assert!(ver(&app, &a, id).await["alerta"]["calma"].is_i64());
}

#[tokio::test]
async fn la_sirena_tiene_limite() {
    let (app, db) = app();
    let (a, b) = (token(&app).await, token(&app).await);
    let (id, codigo) = crear(&app, &a, "Pasaje Los Aromos", "Tía Marta").await;
    unirse(&app, &b, &codigo, "Casa azul").await;
    for _ in 0..5 {
        let (s, v) = llamar(&app, "POST", &format!("/api/v1/grupos/{id}/sirena"), Some(&b), Some(json!({}))).await;
        assert_eq!(s, StatusCode::OK);
        assert_eq!(v["repetida"], false);
        // Simula que pasó más de un minuto.
        db.con(|c| c.execute("UPDATE grupo_sirenas SET creado = creado - 61", [])).unwrap();
    }
    let (s, v) = llamar(&app, "POST", &format!("/api/v1/grupos/{id}/sirena"), Some(&b), Some(json!({}))).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS);
    assert!(v["error"].as_str().unwrap().contains("133"), "el límite siempre recuerda el 133");
    let (s, _) = llamar(&app, "POST", &format!("/api/v1/grupos/{id}/sirena"), Some(&token(&app).await), Some(json!({}))).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "solo miembros activan la sirena");
}

#[tokio::test]
async fn prueba_de_sirena_rotulada_y_una_vez_al_mes() {
    let (app, _) = app();
    let (a, b) = (token(&app).await, token(&app).await);
    let (id, codigo) = crear(&app, &a, "Pasaje Los Aromos", "Tía Marta").await;
    unirse(&app, &b, &codigo, "Casa azul").await;
    let mut vivo_a = flujo(&app, &a).await;
    let mut vivo_b = flujo(&app, &b).await;

    // Un miembro prueba solo en su teléfono: a nadie más le llega.
    let (s, v) = llamar(&app, "POST", &format!("/api/v1/grupos/{id}/sirena"), Some(&b), Some(json!({ "prueba": true }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!((v["prueba"].as_bool(), v["solo_tu"].as_bool(), v["avisados"].as_i64()), (Some(true), Some(true), Some(0)));
    let (tipo, d) = evento(&mut vivo_b).await;
    assert_eq!((tipo.as_str(), d["prueba"].as_bool(), d["solo_tu"].as_bool()), ("sirena", Some(true), Some(true)));
    assert!(evento_o_nada(&mut vivo_a, Duration::from_millis(300)).await.is_none());

    // Quien administra prueba con todo el grupo, una vez al mes.
    assert_eq!(ver(&app, &a, id).await["prueba"]["con_el_grupo"], true);
    let (s, v) = llamar(&app, "POST", &format!("/api/v1/grupos/{id}/sirena"), Some(&a), Some(json!({ "prueba": true }))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!((v["solo_tu"].as_bool(), v["avisados"].as_i64()), (Some(false), Some(1)));
    for vivo in [&mut vivo_a, &mut vivo_b] {
        let (tipo, d) = evento(vivo).await;
        assert_eq!((tipo.as_str(), d["prueba"].as_bool()), ("sirena", Some(true)), "rotulada como prueba");
    }
    // La segunda del mes ya no molesta al grupo: llega solo a quien la hace.
    let (s, v) = llamar(&app, "POST", &format!("/api/v1/grupos/{id}/sirena"), Some(&a), Some(json!({ "prueba": true }))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!((v["solo_tu"].as_bool(), v["avisados"].as_i64()), (Some(true), Some(0)), "{v}");
    let mes = 30 * 24 * 3600;
    assert!(v["proxima_prueba_con_el_grupo"].as_i64().unwrap() >= v["creado"].as_i64().unwrap() + mes - 2);
    assert_eq!(evento(&mut vivo_a).await.1["solo_tu"], true);
    assert!(evento_o_nada(&mut vivo_b, Duration::from_millis(300)).await.is_none(), "a los demás no les llega");
    let g = ver(&app, &a, id).await;
    assert!(g["prueba"]["disponible_desde"].as_i64().unwrap() > g["ahora"].as_i64().unwrap());
    assert_eq!(g["alerta"]["prueba"], true);
}

#[tokio::test]
async fn anuncios_solo_de_quien_administra_y_moderados() {
    let (app, _) = app();
    let (a, b) = (token(&app).await, token(&app).await);
    let (id, codigo) = crear(&app, &a, "Junta Villa Sur", "Directiva").await;
    unirse(&app, &b, &codigo, "Casa 14").await;
    let mut vivo_b = flujo(&app, &b).await;

    let texto = "Reunión de la junta el sábado a las 11 en la sede. Escriban al +56 9 1234 5678.";
    let (s, _) = llamar(&app, "POST", &format!("/api/v1/grupos/{id}/anuncios"), Some(&b), Some(json!({ "texto": texto }))).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "los miembros solo leen");
    let (s, v) = llamar(&app, "POST", &format!("/api/v1/grupos/{id}/anuncios"), Some(&a), Some(json!({ "texto": texto }))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert!(!v["anuncio"]["texto"].as_str().unwrap().contains("1234 5678"), "el teléfono se oculta");
    assert_eq!(v["anuncio"]["autor"], "Directiva");
    let (tipo, d) = evento(&mut vivo_b).await;
    assert_eq!((tipo.as_str(), d["grupo"].as_str()), ("anuncio", Some("Junta Villa Sur")));

    let (s, v) = llamar(&app, "POST", &format!("/api/v1/grupos/{id}/anuncios"), Some(&a), Some(json!({ "texto": "Ojo con los venezolanos que arriendan en el pasaje" }))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(v["detalle"]["hallazgos"].as_array().unwrap().iter().any(|h| h["motivo"] == "origen"), "{v}");

    let g = ver(&app, &b, id).await;
    let anuncios = g["anuncios"].as_array().unwrap();
    assert_eq!(anuncios.len(), 1);
    let aid = anuncios[0]["id"].as_i64().unwrap();
    assert_eq!(llamar(&app, "DELETE", &format!("/api/v1/grupos/{id}/anuncios/{aid}"), Some(&b), None).await.0, StatusCode::FORBIDDEN);
    assert_eq!(llamar(&app, "DELETE", &format!("/api/v1/grupos/{id}/anuncios/{aid}"), Some(&a), None).await.0, StatusCode::NO_CONTENT);
    assert!(ver(&app, &b, id).await["anuncios"].as_array().unwrap().is_empty());
}

#[tokio::test]
async fn borrar_mis_datos_te_saca_de_todos_los_grupos() {
    let (app, db) = app();
    let (a, b, c) = (token(&app).await, token(&app).await, token(&app).await);
    let (compartido, codigo) = crear(&app, &a, "Pasaje Los Aromos", "Tía Marta").await;
    unirse(&app, &b, &codigo, "Casa azul").await;
    unirse(&app, &c, &codigo, "Depto 3").await;
    let (solo, _) = crear(&app, &a, "Mi casa", "Yo").await;
    llamar(&app, "POST", &format!("/api/v1/grupos/{compartido}/anuncios"), Some(&a), Some(json!({ "texto": "Corte de agua programado el martes en la mañana" }))).await;
    llamar(&app, "POST", &format!("/api/v1/grupos/{compartido}/sirena"), Some(&a), Some(json!({}))).await;

    let (s, _) = llamar(&app, "DELETE", "/api/v1/dispositivos/yo", Some(&a), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);

    let g = ver(&app, &b, compartido).await;
    assert_eq!(aliases(&g), ["Casa azul", "Depto 3"], "ya no aparece");
    assert_eq!(admin(&g), "Casa azul", "la administración pasa al miembro más antiguo");
    assert!(g["anuncios"].as_array().unwrap().is_empty(), "sus anuncios se borran con sus datos");
    let quedan = |sql: &str, id: i64| db.con(|c| c.query_row(sql, [id], |r| r.get::<_, i64>(0))).unwrap();
    assert_eq!(quedan("SELECT COUNT(*) FROM grupos WHERE id = ?1", solo), 0, "el grupo que quedó vacío se borra");
    assert_eq!(quedan("SELECT COUNT(*) FROM grupo_sirenas WHERE grupo_id = ?1", compartido), 0);
    let total: i64 = db.con(|c| c.query_row("SELECT COUNT(*) FROM grupo_miembros", [], |r| r.get(0))).unwrap();
    assert_eq!(total, 2);
}
