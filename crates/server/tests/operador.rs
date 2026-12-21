//! Panel del operador, apelaciones, informe de moderación, cuentas oficiales,
//! números locales y derechos sobre los datos (modulos/operador.rs).

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sospechoso_ai::Asistente;
use sospechoso_server::db::Db;
use sospechoso_server::modulos::operador;
use sospechoso_server::{Estado, crear_app};
use std::sync::Once;
use tower::ServiceExt;

const LAT: f64 = -33.45612;
const LON: f64 = -70.61234;
const TOKEN_OP: &str = "prueba-operador-0123456789abcdefghijklmnopqrstuvwxyz";
const NUMEROS: &str = r#"{
  "zona": "Comuna de prueba",
  "numeros": [
    { "numero": "+56 2 0000 0000", "nombre": "Seguridad Municipal", "detalle": "Patrullaje comunal" },
    { "numero": "[número de emergencias comunales]", "nombre": "Emergencias comunales" },
    { "numero": "1400", "nombre": "Mesa de ayuda", "detalle": "" }
  ]
}"#;

static ENTORNO: Once = Once::new();

/// El token y los números se leen del entorno al crear la app. Se fijan una
/// sola vez, antes de crear cualquier app de este binario de pruebas.
fn entorno() {
    ENTORNO.call_once(|| {
        let ruta = std::env::temp_dir().join(format!("sospechoso-numeros-{}.json", std::process::id()));
        std::fs::write(&ruta, NUMEROS).unwrap();
        // SAFETY: se escribe una sola vez, dentro de call_once y antes de que
        // cualquier prueba lea el entorno; nada más en este binario lo modifica.
        unsafe {
            std::env::set_var("SOSPECHOSO_OPERADOR_TOKEN", TOKEN_OP);
            std::env::set_var("SOSPECHOSO_NUMEROS_LOCALES", &ruta);
        }
    });
}

fn app() -> (Router, Db) {
    entorno();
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

async fn op(app: &Router, metodo: &str, ruta: &str, cuerpo: Option<Value>) -> (StatusCode, Value) {
    llamar(app, metodo, &format!("/api/v1/operador{ruta}"), Some(TOKEN_OP), cuerpo).await
}

async fn token(app: &Router) -> String {
    let (s, v) = llamar(app, "POST", "/api/v1/dispositivos", None, None).await;
    assert_eq!(s, StatusCode::CREATED);
    v["token"].as_str().unwrap().to_string()
}

async fn publicar(app: &Router, t: &str, cat: &str, texto: &str) -> i64 {
    let (s, v) = llamar(app, "POST", "/api/v1/reportes", Some(t), Some(json!({ "categoria": cat, "texto": texto, "lat": LAT, "lon": LON }))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    v["incidente"]["id"].as_i64().unwrap()
}

async fn cerca(app: &Router, t: Option<&str>) -> Value {
    let (s, v) = llamar(app, "GET", &format!("/api/v1/cerca?lat={LAT}&lon={LON}&radio=5000"), t, None).await;
    assert_eq!(s, StatusCode::OK);
    v
}

fn ids(v: &Value) -> Vec<i64> {
    v["incidentes"].as_array().unwrap().iter().map(|i| i["id"].as_i64().unwrap()).collect()
}

/// Publica un aviso y lo deja en revisión con tres denuncias de dispositivos distintos.
async fn en_revision(app: &Router, autor: &str, motivos: [&str; 3]) -> i64 {
    let id = publicar(app, autor, "conducta_rara", "Alguien prueba las manillas de los autos estacionados").await;
    for m in motivos {
        let d = token(app).await;
        let (s, _) = llamar(app, "POST", &format!("/api/v1/incidentes/{id}/denuncias"), Some(&d), Some(json!({ "motivo": m }))).await;
        assert_eq!(s, StatusCode::ACCEPTED);
    }
    id
}

async fn mis_revisiones(app: &Router, t: &str) -> Vec<Value> {
    let (s, v) = llamar(app, "GET", "/api/v1/moderacion/mios", Some(t), None).await;
    assert_eq!(s, StatusCode::OK);
    v["avisos"].as_array().unwrap().clone()
}

async fn semana(app: &Router) -> Value {
    let (s, v) = llamar(app, "GET", "/api/v1/transparencia", None, None).await;
    assert_eq!(s, StatusCode::OK);
    v["semanas"][0].clone()
}

#[tokio::test]
async fn el_panel_exige_el_token_y_frena_a_quien_adivina() {
    let (app, _) = app();
    let (s, _) = llamar(&app, "GET", "/api/v1/operador/estado", None, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _) = llamar(&app, "GET", "/api/v1/operador/estado", Some("un-token-cualquiera-que-no-es-el-del-operador"), None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    // Un token de dispositivo tampoco sirve.
    let t = token(&app).await;
    let (s, _) = llamar(&app, "GET", "/api/v1/operador/cola", Some(&t), None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, v) = op(&app, "GET", "/estado", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["activo"], true);
    assert_eq!(v["motivos"]["retiro"].as_array().unwrap().len(), 6);

    for _ in 0..3 {
        let (s, _) = llamar(&app, "GET", "/api/v1/operador/estado", Some("otro-intento-equivocado-de-token-xxxxxxxx"), None).await;
        assert_eq!(s, StatusCode::UNAUTHORIZED);
    }
    // Van 5 fallos desde esta IP: ahora ni el token correcto entra.
    let (s, v) = op(&app, "GET", "/estado", None).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS, "{v}");
}

#[tokio::test]
async fn la_cola_muestra_motivos_sin_revelar_quien_y_retirar_queda_registrado() {
    let (app, _) = app();
    let autor = token(&app).await;
    let id = en_revision(&app, &autor, ["apunta_a_persona", "apunta_a_persona", "falso"]).await;

    let (s, v) = op(&app, "GET", "/cola", None).await;
    assert_eq!(s, StatusCode::OK);
    let avisos = v["avisos"].as_array().unwrap();
    assert_eq!(avisos.len(), 1);
    let a = &avisos[0];
    assert_eq!(a["id"], id);
    assert_eq!(a["total_denuncias"], 3);
    assert_eq!(a["denuncias"][0], json!({ "clave": "apunta_a_persona", "nombre": "Apunta a una persona", "n": 2 }));
    assert_eq!(a["texto"], "Alguien prueba las manillas de los autos estacionados");
    let texto = v.to_string();
    assert!(!texto.contains("dispositivo") && !texto.contains(&autor), "la cola no identifica a nadie: {texto}");

    // Sin motivo de la lista no hay decisión.
    let (s, _) = op(&app, "POST", &format!("/avisos/{id}/decision"), Some(json!({ "decision": "retirar", "motivo": "porque_si" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = op(&app, "POST", &format!("/avisos/{id}/decision"), Some(json!({ "decision": "retirar", "motivo": "cumple_reglas" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "un motivo de restauración no sirve para retirar");
    let (s, v) =
        op(&app, "POST", &format!("/avisos/{id}/decision"), Some(json!({ "decision": "retirar", "motivo": "apunta_a_persona", "nota": "Describía a alguien." }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["visible"], false);

    let (_, v) = op(&app, "GET", "/cola", None).await;
    assert!(v["avisos"].as_array().unwrap().is_empty(), "lo retirado sale de la cola");
    let (_, v) = op(&app, "GET", "/registro", None).await;
    let d = &v["decisiones"][0];
    assert_eq!((d["aviso"].as_i64(), d["accion"].as_str(), d["motivo"].as_str()), (Some(id), Some("retirar"), Some("apunta_a_persona")));
    assert_eq!(d["nombre_motivo"], "Apunta a una persona");

    // Sigue oculto para todos, incluso para quien lo publicó en /cerca.
    assert!(!ids(&cerca(&app, None).await).contains(&id));
    assert!(!ids(&cerca(&app, Some(&autor)).await).contains(&id));
    // Pero quien lo publicó sabe por qué.
    let mios = mis_revisiones(&app, &autor).await;
    assert_eq!(mios.len(), 1);
    assert_eq!(mios[0]["situacion"], "retirado");
    assert_eq!(mios[0]["decision"]["nombre"], "Apunta a una persona");
    assert!(mios[0]["decision"]["explicacion"].as_str().unwrap().contains("conductas"));
    assert_eq!(mios[0]["decision"]["nota"], "Describía a alguien.");
    assert_eq!(mios[0]["puede_apelar"], true);

    // Una segunda decisión de retiro, sin apelaciones pendientes, no tiene sentido.
    let (s, _) = op(&app, "POST", &format!("/avisos/{id}/decision"), Some(json!({ "decision": "retirar", "motivo": "falso" }))).await;
    assert_eq!(s, StatusCode::CONFLICT);
}

#[tokio::test]
async fn restaurar_lo_devuelve_y_solo_cuentan_denuncias_nuevas() {
    let (app, _) = app();
    let autor = token(&app).await;
    let id = en_revision(&app, &autor, ["falso", "falso", "otro"]).await;
    assert!(!ids(&cerca(&app, None).await).contains(&id));
    let (s, _) = op(&app, "POST", &format!("/avisos/{id}/decision"), Some(json!({ "decision": "restaurar", "motivo": "denuncias_sin_base" }))).await;
    assert_eq!(s, StatusCode::OK);
    assert!(ids(&cerca(&app, None).await).contains(&id), "vuelve a verse para todos");
    let (s, _) = op(&app, "POST", &format!("/avisos/{id}/decision"), Some(json!({ "decision": "retirar", "motivo": "falso" }))).await;
    assert_eq!(s, StatusCode::CONFLICT, "ya no está en revisión");

    // Dos denuncias nuevas no bastan: las tres anteriores ya se revisaron.
    for _ in 0..2 {
        let d = token(&app).await;
        llamar(&app, "POST", &format!("/api/v1/incidentes/{id}/denuncias"), Some(&d), Some(json!({ "motivo": "falso" }))).await;
    }
    assert!(ids(&cerca(&app, None).await).contains(&id));
    let d = token(&app).await;
    llamar(&app, "POST", &format!("/api/v1/incidentes/{id}/denuncias"), Some(&d), Some(json!({ "motivo": "falso" }))).await;
    assert!(!ids(&cerca(&app, None).await).contains(&id), "con tres denuncias nuevas vuelve a revisión");
    let (_, v) = op(&app, "GET", "/cola", None).await;
    let a = &v["avisos"][0];
    assert_eq!(a["id"], id);
    assert_eq!(a["decision"]["estado"], "restaurado", "el operador ve que ya lo había restaurado");
}

#[tokio::test]
async fn quien_publico_ve_la_revision_y_puede_apelar_una_vez() {
    let (app, _) = app();
    let autor = token(&app).await;
    let id = en_revision(&app, &autor, ["discriminacion", "apunta_a_persona", "discriminacion"]).await;

    let mios = mis_revisiones(&app, &autor).await;
    assert_eq!(mios.len(), 1);
    assert_eq!(mios[0]["id"], id);
    assert_eq!(mios[0]["situacion"], "en_revision");
    assert_eq!(mios[0]["motivos_denuncia"][0]["nombre"], "Discrimina", "el motivo más repetido va primero");
    assert!(mios[0].get("n").is_none() && !mios[0].to_string().contains("\"n\":"), "no dice cuántas denuncias hubo");
    assert_eq!(mios[0]["puede_apelar"], true);
    // Otro dispositivo no ve nada.
    let otro = token(&app).await;
    assert!(mis_revisiones(&app, &otro).await.is_empty());

    let ruta = format!("/api/v1/incidentes/{id}/apelacion");
    let (s, _) = llamar(&app, "POST", &ruta, Some(&otro), Some(json!({ "texto": "No es mío pero quiero apelar igual" }))).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = llamar(&app, "POST", &ruta, Some(&autor), Some(json!({ "texto": "corto" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let (s, _) = llamar(&app, "POST", &ruta, Some(&autor), Some(json!({ "texto": "Describí lo que hacía, no cómo era. Lo vi desde mi ventana." }))).await;
    assert_eq!(s, StatusCode::CREATED);
    let (s, _) = llamar(&app, "POST", &ruta, Some(&autor), Some(json!({ "texto": "Insisto, por favor revisen de nuevo" }))).await;
    assert_eq!(s, StatusCode::CONFLICT);

    let (_, v) = op(&app, "GET", "/apelaciones", None).await;
    let ap = &v["apelaciones"][0];
    assert_eq!(ap["aviso"]["id"], id);
    assert_eq!(ap["aviso"]["situacion"], "en_revision");
    assert!(ap["texto"].as_str().unwrap().starts_with("Describí"));
    let ap_id = ap["id"].as_i64().unwrap();
    let (s, _) = op(&app, "POST", &format!("/apelaciones/{ap_id}"), Some(json!({ "resultado": "acogida", "motivo": "apunta_a_persona" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "acoger pide un motivo de restauración");
    let (s, _) = op(&app, "POST", &format!("/apelaciones/{ap_id}"), Some(json!({ "resultado": "acogida", "motivo": "contexto_aclarado" }))).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = op(&app, "POST", &format!("/apelaciones/{ap_id}"), Some(json!({ "resultado": "rechazada", "motivo": "falso" }))).await;
    assert_eq!(s, StatusCode::CONFLICT, "una apelación se responde una vez");

    assert!(ids(&cerca(&app, None).await).contains(&id));
    let mios = mis_revisiones(&app, &autor).await;
    assert_eq!(mios[0]["situacion"], "restaurado");
    assert_eq!(mios[0]["apelacion"]["resultado"], "acogida");
    assert!(mios[0]["apelacion"]["respuesta"]["explicacion"].as_str().unwrap().contains("Tu explicación"));
    assert_eq!(mios[0]["puede_apelar"], false);
}

#[tokio::test]
async fn apelar_un_retiro_y_el_informe_publico_lo_cuenta_sin_textos() {
    let (app, _) = app();
    let autor = token(&app).await;
    let id = en_revision(&app, &autor, ["datos_personales", "datos_personales", "otro"]).await;
    let (s, _) = op(&app, "POST", &format!("/avisos/{id}/decision"), Some(json!({ "decision": "retirar", "motivo": "datos_personales" }))).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = llamar(&app, "POST", &format!("/api/v1/incidentes/{id}/apelacion"), Some(&autor), Some(json!({ "texto": "No puse ningún dato, revisen por favor." }))).await;
    assert_eq!(s, StatusCode::CREATED);
    let (_, v) = op(&app, "GET", "/apelaciones", None).await;
    let ap = &v["apelaciones"][0];
    assert_eq!(ap["aviso"]["situacion"], "retirado");
    let ap_id = ap["id"].as_i64().unwrap();
    let (s, _) = op(&app, "POST", &format!("/apelaciones/{ap_id}"), Some(json!({ "resultado": "rechazada", "motivo": "datos_personales", "nota": "Se leía una patente." }))).await;
    assert_eq!(s, StatusCode::OK);
    assert!(!ids(&cerca(&app, None).await).contains(&id), "rechazar mantiene el retiro");
    let mios = mis_revisiones(&app, &autor).await;
    assert_eq!(mios[0]["apelacion"]["resultado"], "rechazada");
    assert_eq!(mios[0]["apelacion"]["respuesta"]["nota"], "Se leía una patente.");
    let (_, v) = op(&app, "GET", "/registro", None).await;
    assert_eq!(v["decisiones"][0]["accion"], "mantener");

    let s0 = semana(&app).await;
    assert_eq!(s0["denuncias"]["datos_personales"], 2);
    assert_eq!(s0["denuncias"]["otro"], 1);
    assert_eq!(s0["en_revision"], 1);
    assert_eq!(s0["retirados"]["datos_personales"], 1);
    assert_eq!(s0["apelaciones"], json!({ "recibidas": 1, "acogidas": 0, "rechazadas": 1 }));
    let (_, todo) = llamar(&app, "GET", "/api/v1/transparencia", None, None).await;
    assert_eq!(todo["semanas"].as_array().unwrap().len(), 12);
    let texto = todo.to_string();
    assert!(!texto.contains("manillas") && !texto.contains("Se leía") && !texto.contains("revisen por favor"), "solo cifras: {texto}");
}

#[tokio::test]
async fn el_informe_cuenta_lo_que_el_moderador_frena() {
    let (app, _) = app();
    let t = token(&app).await;
    let (s, _) = llamar(&app, "POST", "/api/v1/reportes", Some(&t), Some(json!({ "categoria": "conducta_rara", "texto": "Un tipo venezolano anda mirando las casas", "lat": LAT, "lon": LON }))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY);
    let (s, _) = llamar(&app, "POST", "/api/v1/moderacion/frenado", Some(&t), Some(json!({ "motivos": ["senas_fisicas", "origen", "inventado"] }))).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = llamar(&app, "POST", "/api/v1/moderacion/frenado", Some(&t), Some(json!({ "motivos": ["inventado"] }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    let s0 = semana(&app).await;
    assert_eq!(s0["frenados"]["total"], 2);
    assert_eq!(s0["frenados"]["por_motivo"]["origen"], 2);
    assert_eq!(s0["frenados"]["por_motivo"]["senas_fisicas"], 1);
}

#[tokio::test]
async fn las_cuentas_oficiales_se_vinculan_con_un_codigo_de_un_solo_uso() {
    let (app, db) = app();
    let (s, v) = op(&app, "POST", "/oficiales/codigos", Some(json!({ "nombre": "Seguridad Municipal" }))).await;
    assert_eq!(s, StatusCode::CREATED);
    let codigo = v["codigo"].as_str().unwrap().to_string();
    assert_eq!(codigo.len(), 14, "12 letras y números en grupos de 4: {codigo}");
    let muni = token(&app).await;
    let vecino = token(&app).await;
    let (s, v) = llamar(&app, "GET", "/api/v1/oficiales/yo", Some(&muni), None).await;
    assert_eq!((s, v["oficial"].clone()), (StatusCode::OK, Value::Null));
    // Minúsculas y sin guiones también sirven.
    let escrito = codigo.replace('-', " ").to_lowercase();
    let (s, v) = llamar(&app, "POST", "/api/v1/oficiales/vincular", Some(&muni), Some(json!({ "codigo": escrito }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["oficial"]["nombre"], "Seguridad Municipal");
    let (s, _) = llamar(&app, "POST", "/api/v1/oficiales/vincular", Some(&vecino), Some(json!({ "codigo": codigo }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "un solo uso");

    // Un código vencido no sirve y se borra.
    let (_, v) = op(&app, "POST", "/oficiales/codigos", Some(json!({ "nombre": "Aguas del Barrio" }))).await;
    let viejo = v["codigo"].as_str().unwrap().to_string();
    db.con(|c| c.execute("UPDATE codigos_oficiales SET vence = 1", [])).unwrap();
    let (s, _) = llamar(&app, "POST", "/api/v1/oficiales/vincular", Some(&vecino), Some(json!({ "codigo": viejo }))).await;
    assert_eq!(s, StatusCode::GONE);
    let (s, _) = llamar(&app, "POST", "/api/v1/oficiales/vincular", Some(&vecino), Some(json!({ "codigo": viejo }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // Su aviso lleva la marca y queda confirmado al tiro.
    let id = publicar(&app, &muni, "conducta_rara", "Alguien prueba las manillas de los autos estacionados").await;
    let v = cerca(&app, None).await;
    let a = v["incidentes"].as_array().unwrap().iter().find(|i| i["id"] == id).unwrap();
    assert_eq!(a["oficial"], "Seguridad Municipal");
    assert_eq!(a["estado"], "confirmado");
    let comun = publicar(&app, &vecino, "ruidos", "Música muy fuerte desde las 2 de la mañana").await;
    let v = cerca(&app, None).await;
    let b = v["incidentes"].as_array().unwrap().iter().find(|i| i["id"] == comun).unwrap();
    assert!(b.get("oficial").is_none());

    let (_, v) = op(&app, "GET", "/oficiales", None).await;
    let cuenta = &v["cuentas"][0];
    assert_eq!((cuenta["nombre"].as_str(), cuenta["avisos"].as_i64()), (Some("Seguridad Municipal"), Some(1)));
    let (_, v) = op(&app, "GET", "/registro", None).await;
    assert!(v["decisiones"].as_array().unwrap().iter().any(|d| d["accion"] == "oficial_vinculada"));

    // Revocar le quita la marca a lo que haga desde ahora.
    let oficial_id = cuenta["id"].as_i64().unwrap();
    let (s, _) = op(&app, "POST", &format!("/oficiales/{oficial_id}/revocar"), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (_, v) = llamar(&app, "GET", "/api/v1/oficiales/yo", Some(&muni), None).await;
    assert_eq!(v["oficial"], Value::Null);
    let (s, _) = llamar(&app, "POST", "/api/v1/oficiales/marcas", Some(&muni), Some(json!({ "incidente": comun, "marca": "en_gestion" }))).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}

async fn oficial(app: &Router, nombre: &str) -> String {
    let (_, v) = op(app, "POST", "/oficiales/codigos", Some(json!({ "nombre": nombre }))).await;
    let t = token(app).await;
    let (s, _) = llamar(app, "POST", "/api/v1/oficiales/vincular", Some(&t), Some(json!({ "codigo": v["codigo"] }))).await;
    assert_eq!(s, StatusCode::OK);
    t
}

#[tokio::test]
async fn una_cuenta_oficial_programa_cortes_y_marca_problemas_del_barrio() {
    let (app, _) = app();
    let muni = oficial(&app, "Municipalidad de Prueba").await;
    let vecino = token(&app).await;
    let ahora = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let corte = json!({ "tipo": "corte_agua", "texto": "Cambio de matriz en el pasaje", "lat": LAT + 0.003, "lon": LON, "radio": 800, "inicio": ahora + 3600, "fin": ahora + 6 * 3600 });
    let (s, _) = llamar(&app, "POST", "/api/v1/oficiales/programados", Some(&vecino), Some(corte.clone())).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "solo cuentas oficiales");
    let (s, v) = llamar(&app, "POST", "/api/v1/oficiales/programados", Some(&muni), Some(corte)).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!((v["nombre"].as_str(), v["fuente"].as_str()), (Some("Corte de agua"), Some("Municipalidad de Prueba")));
    let pid = v["id"].as_i64().unwrap();
    let malo = json!({ "tipo": "corte_luz", "lat": LAT, "lon": LON, "radio": 800, "inicio": ahora + 7200, "fin": ahora + 3600 });
    let (s, _) = llamar(&app, "POST", "/api/v1/oficiales/programados", Some(&muni), Some(malo)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "el fin va después del inicio");
    let lejos = json!({ "tipo": "corte_luz", "lat": LAT + 0.5, "lon": LON, "radio": 300, "inicio": ahora, "fin": ahora + 3600 });
    let (s, _) = llamar(&app, "POST", "/api/v1/oficiales/programados", Some(&muni), Some(lejos)).await;
    assert_eq!(s, StatusCode::CREATED);

    // Sale en /cerca (para pintarlo en el mapa) y en /programados, solo si toca la zona.
    let v = cerca(&app, None).await;
    let progs = v["programados"].as_array().unwrap();
    assert_eq!(progs.len(), 1);
    assert_eq!(progs[0]["id"], pid);
    assert_eq!(progs[0]["te_afecta"], true);
    assert_eq!(progs[0]["en_curso"], false);
    assert!(progs[0]["lat"].is_number() && progs[0]["radio"] == 800);
    let (_, v) = llamar(&app, "GET", &format!("/api/v1/programados?lat={LAT}&lon={LON}"), None, None).await;
    assert_eq!(v["programados"].as_array().unwrap().len(), 1);
    let (_, v) = llamar(&app, "GET", "/api/v1/oficiales/programados", Some(&muni), None).await;
    assert_eq!(v["programados"].as_array().unwrap().len(), 2);
    let (s, _) = llamar(&app, "DELETE", &format!("/api/v1/oficiales/programados/{pid}"), Some(&vecino), None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = llamar(&app, "DELETE", &format!("/api/v1/oficiales/programados/{pid}"), Some(&muni), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert!(cerca(&app, None).await["programados"].as_array().unwrap().is_empty());

    // Marcas en problemas del barrio.
    let poste = publicar(&app, &vecino, "luminaria", "Poste apagado frente a la plaza").await;
    let delito = publicar(&app, &vecino, "conducta_rara", "Alguien prueba las manillas de los autos estacionados").await;
    let (s, _) = llamar(&app, "POST", "/api/v1/oficiales/marcas", Some(&muni), Some(json!({ "incidente": delito, "marca": "en_gestion" }))).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, v) = llamar(&app, "POST", "/api/v1/oficiales/marcas", Some(&muni), Some(json!({ "incidente": poste, "marca": "en_gestion" }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["incidente"]["gestion"]["texto"], "El municipio ya lo tiene");
    let v = cerca(&app, None).await;
    let a = v["incidentes"].as_array().unwrap().iter().find(|i| i["id"] == poste).unwrap();
    assert_eq!(a["gestion"]["nombre"], "Municipalidad de Prueba");
    let (s, v) = llamar(&app, "POST", "/api/v1/oficiales/marcas", Some(&muni), Some(json!({ "incidente": poste, "marca": "resuelto" }))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["incidente"]["estado"], "resuelto");
    assert_eq!(v["incidente"]["gestion"]["texto"], "Resuelto por el municipio");
}

#[tokio::test]
async fn los_numeros_locales_vienen_del_archivo_y_se_filtran() {
    let (app, _) = app();
    let (s, v) = llamar(&app, "GET", "/api/v1/numeros-locales", None, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["zona"], "Comuna de prueba");
    let n = v["numeros"].as_array().unwrap();
    assert_eq!(n.len(), 2, "el marcador sin número no se muestra: {v}");
    assert_eq!(n[0]["marcar"], "+56200000000");
    assert_eq!(n[1]["numero"], "1400");
    assert!(operador::leer_numeros("no es json").is_err());
}

#[tokio::test]
async fn exportar_trae_todo_lo_del_dispositivo_sin_delatar_a_otros() {
    let (app, db) = app();
    let yo = token(&app).await;
    let otro = token(&app).await;
    let mio = publicar(&app, &yo, "luminaria", "Poste apagado frente a la plaza").await;
    let ajeno = publicar(&app, &otro, "ruidos", "Música muy fuerte desde las 2 de la mañana").await;
    llamar(&app, "POST", &format!("/api/v1/incidentes/{ajeno}/votos"), Some(&yo), Some(json!({ "voto": "lo_vi", "lat": LAT, "lon": LON }))).await;
    llamar(&app, "POST", &format!("/api/v1/incidentes/{ajeno}/denuncias"), Some(&yo), Some(json!({ "motivo": "falso" }))).await;
    llamar(&app, "POST", "/api/v1/bloqueos", Some(&yo), Some(json!({ "incidente": ajeno }))).await;
    // El otro me bloquea a mí: eso no debe aparecer en mi exportación.
    llamar(&app, "POST", "/api/v1/bloqueos", Some(&otro), Some(json!({ "incidente": mio }))).await;
    let (s, v) = llamar(&app, "POST", "/api/v1/dispositivos/yo/consentimiento", Some(&yo), Some(json!({ "version": "2026-12-19" }))).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(v["version"], "2026-12-19");
    let (s, _) = llamar(&app, "POST", "/api/v1/dispositivos/yo/consentimiento", Some(&yo), Some(json!({ "version": "<script>" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    llamar(&app, "POST", "/api/v1/dispositivos/yo/codigo-borrado", Some(&yo), None).await;

    let (s, v) = llamar(&app, "GET", "/api/v1/dispositivos/yo/datos", Some(&yo), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["avisos_que_publicaste"][0]["aviso"], mio);
    assert_eq!(v["avisos_que_publicaste"][0]["texto_enviado"], "Poste apagado frente a la plaza");
    assert_eq!(v["votos"][0]["voto"], "lo_vi");
    assert_eq!(v["denuncias_que_hiciste"][0]["motivo"], "falso");
    assert_eq!(v["personas_que_dejaste_de_ver"].as_array().unwrap().len(), 1);
    assert_eq!(v["consentimientos"][0]["version"], "2026-12-19");
    assert!(v["codigo_de_borrado"]["creado"].is_number());
    assert!(v["dispositivo"]["huella_del_codigo"].as_str().unwrap().len() == 64);
    assert!(v["otras_funciones"].is_object());
    let id_otro = db.dispositivo(&otro).unwrap().unwrap();
    let texto = v.to_string();
    assert!(!texto.contains(&otro) && !texto.contains(&yo), "nunca el código en claro");
    assert!(!texto.contains(&format!("\"bloqueador\":{id_otro}")) && !texto.contains("\"bloqueado\""), "no dice quién te bloqueó: {texto}");

    let (s, v) = llamar(&app, "GET", "/api/v1/dispositivos/yo/resumen", Some(&yo), None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v["consentimiento"]["version"], "2026-12-19");
    assert!(v["codigo_borrado"]["creado"].is_number());
    assert!(v["vence"].as_i64().unwrap() - v["ultimo_uso"].as_i64().unwrap() >= operador::INACTIVIDAD_SEG - 86_400);
}

#[tokio::test]
async fn el_codigo_de_borrado_borra_todo_sin_el_telefono() {
    let (app, db) = app();
    let t = token(&app).await;
    publicar(&app, &t, "luminaria", "Poste apagado frente a la plaza").await;
    let id = db.dispositivo(&t).unwrap().unwrap();
    let (s, v) = llamar(&app, "POST", "/api/v1/dispositivos/yo/codigo-borrado", Some(&t), None).await;
    assert_eq!(s, StatusCode::CREATED);
    let codigo = v["codigo"].as_str().unwrap().to_string();
    assert_eq!(codigo.len(), 19, "16 letras y números en grupos de 4: {codigo}");
    // Pedir otro reemplaza al anterior.
    let (_, v) = llamar(&app, "POST", "/api/v1/dispositivos/yo/codigo-borrado", Some(&t), None).await;
    let nuevo = v["codigo"].as_str().unwrap().to_string();
    assert_ne!(codigo, nuevo);
    let (s, _) = llamar(&app, "POST", "/api/v1/borrar", None, Some(json!({ "codigo": codigo }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "el código viejo ya no sirve");
    let (s, _) = llamar(&app, "POST", "/api/v1/borrar", None, Some(json!({ "codigo": "ABCD" }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let escrito = format!("  {}  ", nuevo.replace('-', " ").to_lowercase());
    let (s, v) = llamar(&app, "POST", "/api/v1/borrar", None, Some(json!({ "codigo": escrito }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(db.rastros(id).unwrap(), 0);
    let (s, _) = llamar(&app, "GET", "/api/v1/dispositivos/yo/resumen", Some(&t), None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _) = llamar(&app, "POST", "/api/v1/borrar", None, Some(json!({ "codigo": nuevo }))).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "un solo uso");
}

#[tokio::test]
async fn trece_meses_sin_uso_borran_el_dispositivo() {
    let (app, db) = app();
    let viejo = token(&app).await;
    let activo = token(&app).await;
    publicar(&app, &viejo, "luminaria", "Poste apagado frente a la plaza").await;
    let id_viejo = db.dispositivo(&viejo).unwrap().unwrap();
    let id_activo = db.dispositivo(&activo).unwrap().unwrap();
    let ahora = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let hoy = ahora - ahora.rem_euclid(86_400);
    let uso: i64 = db.con(|c| c.query_row("SELECT ultimo_uso FROM dispositivos WHERE id = ?1", [id_activo], |r| r.get(0))).unwrap();
    assert_eq!(uso, hoy, "se guarda el día, no la hora");

    let hace = ahora - operador::INACTIVIDAD_SEG - 86_400;
    db.con(|c| c.execute("UPDATE dispositivos SET ultimo_uso = ?1, creado = ?1 WHERE id = ?2", [hace, id_viejo])).unwrap();
    assert_eq!(operador::vencer_inactivos(&db, ahora).unwrap(), 1);
    assert_eq!(db.rastros(id_viejo).unwrap(), 0);
    assert!(db.rastros(id_activo).unwrap() > 0);
    let (s, _) = llamar(&app, "GET", "/api/v1/perfil", Some(&viejo), None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "el código viejo ya no existe: la app pedirá uno nuevo");
}
