//! Alertas con la app cerrada: rutas, borrado y envío de punta a punta contra
//! un receptor Web Push local que descifra como lo haría el navegador.

use axum::Router;
use axum::body::{Body, Bytes};
use axum::extract::Path;
use axum::http::{HeaderMap, Request, StatusCode, header};
use axum::routing::post;
use base64ct::{Base64UrlUnpadded, Encoding};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sospechoso_ai::Asistente;
use sospechoso_core::Categoria;
use sospechoso_core::geo::Punto;
use sospechoso_core::incidente::Estado as EstadoInc;
use sospechoso_server::api::{EventoVivo, publico};
use sospechoso_server::db::Db;
use sospechoso_server::estado::ahora;
use sospechoso_server::modulos::push::{self, Contenido, Contexto, NuevaSuscripcion, Perfil, Politica, Resultado, Silencio};
use sospechoso_server::{Estado, crear_app};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tower::ServiceExt;
use web_push_native::p256;
use web_push_native::p256::elliptic_curve::Generate;
use web_push_native::p256::elliptic_curve::sec1::ToSec1Point;

const LAT: f64 = -33.438;
const LON: f64 = -70.651;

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

/// Un navegador de mentira: su par de claves y su secreto de autenticación.
struct Navegador {
    secreta: p256::SecretKey,
    auth: [u8; 16],
}

impl Navegador {
    fn nuevo() -> Navegador {
        let mut auth = [0u8; 16];
        rand::fill(&mut auth);
        Navegador { secreta: p256::SecretKey::generate(), auth }
    }

    fn claves(&self) -> Value {
        json!({
            "p256dh": Base64UrlUnpadded::encode_string(self.secreta.public_key().to_sec1_point(false).as_bytes()),
            "auth": Base64UrlUnpadded::encode_string(&self.auth),
        })
    }

    fn abrir(&self, cuerpo: &[u8]) -> Contenido {
        let claro = web_push_native::decrypt(cuerpo.to_vec(), &self.secreta, &self.auth).expect("descifra");
        serde_json::from_slice(&claro).unwrap()
    }
}

type Llegada = (String, HeaderMap, Bytes);

/// Servicio de push local: responde 410 a /push/vencida, 500 a /push/cae y 201 al resto.
async fn receptor() -> (String, mpsc::UnboundedReceiver<Llegada>) {
    let (tx, rx) = mpsc::unbounded_channel();
    let app = Router::new().route(
        "/push/{id}",
        post(move |Path(id): Path<String>, h: HeaderMap, cuerpo: Bytes| {
            let tx = tx.clone();
            async move {
                let estado = match id.as_str() {
                    "vencida" => StatusCode::GONE,
                    "cae" => StatusCode::INTERNAL_SERVER_ERROR,
                    _ => StatusCode::CREATED,
                };
                let _ = tx.send((id, h, cuerpo));
                estado
            }
        }),
    );
    let escucha = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", escucha.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(escucha, app).await.unwrap() });
    (base, rx)
}

async fn esperar(rx: &mut mpsc::UnboundedReceiver<Llegada>) -> Llegada {
    tokio::time::timeout(Duration::from_secs(5), rx.recv()).await.expect("llega a tiempo").unwrap()
}

async fn nada_mas(rx: &mut mpsc::UnboundedReceiver<Llegada>) {
    assert!(tokio::time::timeout(Duration::from_millis(300), rx.recv()).await.is_err(), "no debía llegar nada más");
}

fn suscribir_local(db: &Db, dispositivo: i64, endpoint: &str, nav: &Navegador, perfil: Perfil, silencio: Option<(&str, &str)>) {
    let b: NuevaSuscripcion = serde_json::from_value(json!({
        "endpoint": endpoint,
        "keys": nav.claves(),
        "zonas": [{ "lat": LAT, "lon": LON, "radio": 1500 }, { "lat": -33.45, "lon": -70.60, "radio": 800 }],
        "perfil": perfil,
        "silencio": silencio.map(|(d, h)| Silencio { desde: d.into(), hasta: h.into() }),
    }))
    .unwrap();
    let v = push::validar(b, Politica { permitir_local: true }).unwrap();
    db.con(|c| push::guardar(c, dispositivo, &v, ahora())).unwrap();
}

fn contexto(db: &Db) -> Arc<Contexto> {
    Contexto::con_espera(db.clone(), Politica { permitir_local: true }, Duration::from_millis(10)).unwrap()
}

fn suscripciones(db: &Db) -> i64 {
    db.con(|c| c.query_row("SELECT COUNT(*) FROM push_suscripciones", [], |r| r.get(0))).unwrap()
}

/// Publica un aviso directo en la base y arma su evento en vivo.
fn aviso(db: &Db, autor: i64, categoria: Categoria, lat: f64, lon: f64, texto: &str) -> EventoVivo {
    let t = ahora();
    let (fila, nuevo) = db.reportar(autor, categoria, Punto { lat, lon }, texto, false, None, t).unwrap();
    assert!(nuevo);
    EventoVivo { tipo: "nuevo", aviso: true, incidente: publico(&fila, t, None) }
}

async fn resultados(tareas: Vec<tokio::task::JoinHandle<Resultado>>) -> Vec<Resultado> {
    let mut r = Vec::new();
    for t in tareas {
        r.push(t.await.unwrap());
    }
    r
}

#[tokio::test]
async fn rutas_suscripcion_y_borrado() {
    let db = Db::en_memoria();
    let app = crear_app(Estado::con(db.clone(), Asistente::Reglas));

    let (s, v) = llamar(&app, "GET", "/api/v1/push/clave", None, None).await;
    assert_eq!(s, StatusCode::OK);
    let clave = Base64UrlUnpadded::decode_vec(v["clave"].as_str().unwrap()).unwrap();
    assert_eq!((clave.len(), clave[0]), (65, 4), "clave P-256 sin comprimir");
    assert_eq!(llamar(&app, "GET", "/api/v1/push/clave", None, None).await.1, v, "la misma en cada arranque");

    let nav = Navegador::nuevo();
    let cuerpo = json!({
        "endpoint": "https://updates.push.services.mozilla.com/wpush/v2/gAAAA",
        "keys": nav.claves(),
        "zonas": [{ "lat": -33.43781, "lon": -70.65049, "radio": 1500 }, { "lat": -33.5, "lon": -70.7 }],
        "perfil": "tranquilo",
        "silencio": { "desde": "23:00", "hasta": "07:00" },
        "zona_horaria": "America/Santiago",
    });
    assert_eq!(llamar(&app, "POST", "/api/v1/push/suscripciones", None, Some(cuerpo.clone())).await.0, StatusCode::UNAUTHORIZED);

    let t = token(&app).await;
    let (s, v) = llamar(&app, "POST", "/api/v1/push/suscripciones", Some(&t), Some(cuerpo.clone())).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(v["zonas"][0], json!({ "lat": -33.438, "lon": -70.65, "radio": 1500.0 }), "redondeada a ~100 m");
    assert_eq!(v["perfil"], "tranquilo");
    assert_eq!(v["silencio"], json!({ "desde": "23:00", "hasta": "07:00" }));
    assert_eq!(v["tope_diario"], 0);
    let guardadas: String = db.con(|c| c.query_row("SELECT zonas FROM push_suscripciones", [], |r| r.get(0))).unwrap();
    assert_eq!(guardadas, "-33.438,-70.650,1500;-33.500,-70.700,1500", "el servidor nunca guarda la ubicación exacta");

    let (s, v2) = llamar(&app, "GET", "/api/v1/push/suscripciones", Some(&t), None).await;
    assert_eq!((s, &v2["perfil"]), (StatusCode::OK, &json!("tranquilo")));
    assert!(v2.get("endpoint").is_none() && v2.get("keys").is_none(), "no devuelve las claves");

    // Cambiar el perfil reemplaza, no duplica.
    let mut otro = cuerpo.clone();
    otro["perfil"] = json!("normal");
    assert_eq!(llamar(&app, "POST", "/api/v1/push/suscripciones", Some(&t), Some(otro)).await.0, StatusCode::CREATED);
    assert_eq!(suscripciones(&db), 1);

    // Errores claros.
    for (campo, valor) in [
        ("endpoint", json!("http://updates.push.services.mozilla.com/x")),
        ("endpoint", json!("https://169.254.169.254/latest/meta-data")),
        ("zonas", json!([])),
        ("zonas", json!(vec![json!({ "lat": -33.4, "lon": -70.6 }); 7])),
        ("silencio", json!({ "desde": "23", "hasta": "07:00" })),
        ("zona_horaria", json!("Marte/Olympus")),
        ("keys", json!({ "p256dh": "AAAA", "auth": "BBBB" })),
    ] {
        let mut mal = cuerpo.clone();
        mal[campo] = valor;
        let (s, v) = llamar(&app, "POST", "/api/v1/push/suscripciones", Some(&t), Some(mal)).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{campo}: {v}");
        assert!(v["error"].as_str().is_some_and(|m| !m.is_empty()));
    }

    // Prueba sin suscripción: 404 con explicación.
    let t2 = token(&app).await;
    let (s, v) = llamar(&app, "POST", "/api/v1/push/prueba", Some(&t2), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "{v}");

    // Darse de baja.
    assert_eq!(llamar(&app, "DELETE", "/api/v1/push/suscripciones", Some(&t), None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(llamar(&app, "GET", "/api/v1/push/suscripciones", Some(&t), None).await.0, StatusCode::NOT_FOUND);
    assert_eq!(suscripciones(&db), 0);

    // Borrar mis datos también borra la suscripción (ON DELETE CASCADE).
    assert_eq!(llamar(&app, "POST", "/api/v1/push/suscripciones", Some(&t), Some(cuerpo)).await.0, StatusCode::CREATED);
    assert_eq!(suscripciones(&db), 1);
    assert_eq!(llamar(&app, "DELETE", "/api/v1/dispositivos/yo", Some(&t), None).await.0, StatusCode::NO_CONTENT);
    assert_eq!(suscripciones(&db), 0);
}

#[tokio::test]
async fn de_punta_a_punta_un_aviso_llega_cifrado() {
    let db = Db::en_memoria();
    let estado = Estado::con(db.clone(), Asistente::Reglas);
    let app = crear_app(estado.clone());
    let (base, mut rx) = receptor().await;
    push::lanzar_con(&estado, contexto(&db));

    let vecina = token(&app).await;
    let autor = token(&app).await;
    let (id_vecina, id_autor) = (db.dispositivo(&vecina).unwrap().unwrap(), db.dispositivo(&autor).unwrap().unwrap());
    let nav = Navegador::nuevo();
    let nav_autor = Navegador::nuevo();
    suscribir_local(&db, id_vecina, &format!("{base}/push/vecina"), &nav, Perfil::Tranquilo, Some(("00:00", "23:59")));
    suscribir_local(&db, id_autor, &format!("{base}/push/autor"), &nav_autor, Perfil::Alerta, None);

    // Alguien avisa una encerrona por la API normal.
    let (s, v) = llamar(&app, "POST", "/api/v1/reportes", Some(&autor), Some(json!({ "categoria": "encerrona", "texto": "Encerrona recién en este sector.", "lat": LAT, "lon": LON }))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let id = v["incidente"]["id"].as_i64().unwrap();

    let (quien, h, cuerpo) = esperar(&mut rx).await;
    assert_eq!(quien, "vecina", "quien publicó no recibe su propio aviso");
    assert_eq!(h["content-encoding"], "aes128gcm");
    assert_eq!((h["urgency"].to_str().unwrap(), h["ttl"].to_str().unwrap(), h["topic"].to_str().unwrap()), ("high", "1800", &*format!("aviso-{id}")));
    let (_, clave) = llamar(&app, "GET", "/api/v1/push/clave", None, None).await;
    assert!(h["authorization"].to_str().unwrap().ends_with(&format!(", k={}", clave["clave"].as_str().unwrap())));
    let c = nav.abrir(&cuerpo);
    assert_eq!((c.tipo.as_str(), c.id, c.titulo.as_str(), c.urgente), ("aviso", Some(id), "Encerrona", true));
    assert_eq!(c.linea, "Sin confirmar. Si hay peligro, llama al 133.");
    assert_eq!((c.zona, c.ruta.as_str()), (Some(0), &*format!("/?aviso={id}")));
    assert!(c.metros.unwrap().is_multiple_of(100));
    assert!(!String::from_utf8_lossy(&web_push_native::decrypt(cuerpo.to_vec(), &nav.secreta, &nav.auth).unwrap()).contains("-33."), "sin coordenadas");
    nada_mas(&mut rx).await;
}

#[tokio::test]
async fn el_perfil_y_el_tope_diario_se_respetan_en_el_servidor() {
    let db = Db::en_memoria();
    let estado = Estado::con(db.clone(), Asistente::Reglas);
    let app = crear_app(estado.clone());
    let (base, mut rx) = receptor().await;
    let ctx = contexto(&db);

    let autor = db.dispositivo(&token(&app).await).unwrap().unwrap();
    let mut navs = Vec::new();
    for (nombre, perfil, silencio) in [
        ("tranquila", Perfil::Tranquilo, None),
        ("normal", Perfil::Normal, None),
        ("alerta", Perfil::Alerta, None),
        ("durmiendo", Perfil::Alerta, Some(("00:00", "23:59"))),
    ] {
        let d = db.dispositivo(&token(&app).await).unwrap().unwrap();
        let nav = Navegador::nuevo();
        suscribir_local(&db, d, &format!("{base}/push/{nombre}"), &nav, perfil, silencio);
        navs.push(nav);
    }

    // Cinco robos de vehículo en distintas cuadras (avisan al instante, no son urgencias).
    let mut llegadas: std::collections::HashMap<String, usize> = Default::default();
    for k in 0..5 {
        let ev = aviso(&db, autor, Categoria::RoboVehiculo, LAT + 0.003 * k as f64, LON, "Se llevaron un auto estacionado en el pasaje");
        let r = resultados(push::procesar(&ctx, ev).await).await;
        assert!(r.iter().all(|r| *r == Resultado::Entregado));
        while let Ok((quien, _, _)) = rx.try_recv() {
            *llegadas.entry(quien).or_default() += 1;
        }
    }
    // Una luminaria: solo el perfil alerta (y no en su horario tranquilo).
    let r = resultados(push::procesar(&ctx, aviso(&db, autor, Categoria::Luminaria, LAT, LON + 0.004, "Poste apagado frente a la plaza")).await).await;
    assert_eq!(r.len(), 1);
    // Quien eligió solo la línea de mascotas no recibe ruidos, pero sí urgencias.
    let solo_mascotas = db.dispositivo(&token(&app).await).unwrap().unwrap();
    let b: NuevaSuscripcion = serde_json::from_value(json!({ "endpoint": format!("{base}/push/mascotas"), "keys": Navegador::nuevo().claves(), "zonas": [{ "lat": LAT, "lon": LON }], "perfil": "alerta", "lineas": ["mascotas"] })).unwrap();
    db.con(|c| push::guardar(c, solo_mascotas, &push::validar(b, Politica { permitir_local: true }).unwrap(), ahora())).unwrap();
    let r = resultados(push::procesar(&ctx, aviso(&db, autor, Categoria::Ruidos, LAT + 0.002, LON + 0.002, "Música muy fuerte en el pasaje")).await).await;
    assert_eq!(r.len(), 1, "solo alerta (todas sus líneas)");
    while let Ok((quien, _, _)) = rx.try_recv() {
        assert_ne!(quien, "mascotas");
        *llegadas.entry(quien).or_default() += 1;
    }
    db.con(|c| c.execute("DELETE FROM push_suscripciones WHERE dispositivo_id = ?1", [solo_mascotas])).unwrap();
    // Un incendio: urgencia, llega a todos, también en horario tranquilo.
    let r = resultados(push::procesar(&ctx, aviso(&db, autor, Categoria::Incendio, LAT - 0.004, LON, "Sale humo negro de una casa del pasaje")).await).await;
    assert_eq!(r.len(), 4);
    // Fuera de todas las zonas: a nadie.
    let r = resultados(push::procesar(&ctx, aviso(&db, autor, Categoria::Incendio, -33.6, -70.9, "Sale humo de un galpón")).await).await;
    assert!(r.is_empty());
    tokio::time::sleep(Duration::from_millis(50)).await;
    while let Ok((quien, _, _)) = rx.try_recv() {
        *llegadas.entry(quien).or_default() += 1;
    }
    let n = |k: &str| llegadas.get(k).copied().unwrap_or(0);
    assert_eq!(n("tranquila"), 1, "solo el incendio");
    assert_eq!(n("normal"), 3 + 1, "tope de 3 al día más el incendio");
    assert_eq!(n("alerta"), 5 + 1 + 1 + 1, "todo");
    assert_eq!(n("durmiendo"), 1, "en horario tranquilo solo urgencias");

    // Un evento repetido (o un voto) no vuelve a avisar.
    let ev = aviso(&db, autor, Categoria::Encerrona, LAT, LON - 0.003, "Encerrona recién en este sector.");
    assert_eq!(resultados(push::procesar(&ctx, ev.clone()).await).await.len(), 4);
    assert!(push::procesar(&ctx, ev.clone()).await.is_empty());
    let mut voto = ev.clone();
    voto.tipo = "actualizado";
    assert!(push::procesar(&ctx, voto.clone()).await.is_empty());
    while rx.try_recv().is_ok() {}

    // Falsa alarma: «Ya pasó» a quienes lo recibieron, una sola vez.
    voto.incidente.estado = EstadoInc::Descartado;
    let r = resultados(push::procesar(&ctx, voto.clone()).await).await;
    assert_eq!(r.len(), 4);
    let (quien, h, cuerpo) = esperar(&mut rx).await;
    let nav = &navs[["tranquila", "normal", "alerta", "durmiendo"].iter().position(|q| *q == quien).unwrap()];
    let c = nav.abrir(&cuerpo);
    assert_eq!((c.tipo.as_str(), c.titulo.as_str()), ("cierre", "Ya pasó: Encerrona"));
    assert_eq!(h["urgency"], "low");
    assert!(push::procesar(&ctx, voto).await.is_empty());
}

#[tokio::test]
async fn suscripciones_vencidas_se_borran_y_los_fallos_se_reintentan() {
    let db = Db::en_memoria();
    let app = crear_app(Estado::con(db.clone(), Asistente::Reglas));
    let (base, mut rx) = receptor().await;
    let ctx = contexto(&db);
    let autor = db.dispositivo(&token(&app).await).unwrap().unwrap();
    let vencida = db.dispositivo(&token(&app).await).unwrap().unwrap();
    let cae = db.dispositivo(&token(&app).await).unwrap().unwrap();
    suscribir_local(&db, vencida, &format!("{base}/push/vencida"), &Navegador::nuevo(), Perfil::Normal, None);
    suscribir_local(&db, cae, &format!("{base}/push/cae"), &Navegador::nuevo(), Perfil::Normal, None);

    let mut r = resultados(push::procesar(&ctx, aviso(&db, autor, Categoria::Disparos, LAT, LON, "Se escucharon varios disparos hacia la plaza")).await).await;
    r.sort_by_key(|r| format!("{r:?}"));
    assert_eq!(r, vec![Resultado::Fallo, Resultado::Vencida]);
    let mut intentos = std::collections::HashMap::<String, usize>::new();
    while let Ok((quien, _, _)) = rx.try_recv() {
        *intentos.entry(quien).or_default() += 1;
    }
    assert_eq!(intentos["vencida"], 1, "410: se borra sin reintentar");
    assert_eq!(intentos["cae"], 3, "500: reintentos acotados");
    let quedan: Vec<(String, i64)> = db
        .con(|c| -> rusqlite::Result<Vec<(String, i64)>> { c.prepare("SELECT endpoint, fallos FROM push_suscripciones")?.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?.collect() })
        .unwrap();
    assert_eq!(quedan, vec![(format!("{base}/push/cae"), 1)]);
}
