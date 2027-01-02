//! Cuentas con MFA, sesiones, roles con regla de dos personas y cargos de junta.
//!
//! La clave maestra de abajo es solo de prueba (bytes evidentes, nunca se usa fuera).

use axum::Router;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sospechoso_ai::Asistente;
use sospechoso_server::db::Db;
use sospechoso_server::estado::ahora;
use sospechoso_server::identidad::{auditoria, sha256, totp};
use sospechoso_server::{Estado, crear_app};
use std::sync::Once;
use tower::ServiceExt;

const ORIGEN: &str = "http://localhost:8080";

fn app() -> (Router, Db) {
    static ENV: Once = Once::new();
    ENV.call_once(|| unsafe {
        std::env::set_var("SOSPECHOSO_CLAVE_MAESTRA", "k1:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef");
        std::env::set_var("SOSPECHOSO_ORIGEN", ORIGEN);
        std::env::set_var("SOSPECHOSO_REGISTRO_CLAVE", "1");
        std::env::remove_var("SOSPECHOSO_PEPPER");
    });
    let db = Db::en_memoria();
    (crear_app(Estado::con(db.clone(), Asistente::Reglas)), db)
}

#[derive(Default, Clone, Copy)]
struct Con<'a> {
    dispositivo: Option<&'a str>,
    sesion: Option<&'a str>,
}

async fn llamar(app: &Router, metodo: &str, ruta: &str, con: Con<'_>, cuerpo: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(metodo).uri(ruta).header("x-sosp-cliente", "app");
    if let Some(t) = con.dispositivo {
        req = req.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    if let Some(s) = con.sesion {
        req = req.header("x-sosp-sesion", s);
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

async fn dispositivo(app: &Router) -> String {
    let (s, v) = llamar(app, "POST", "/api/v1/dispositivos", Con::default(), None).await;
    assert_eq!(s, StatusCode::CREATED);
    v["token"].as_str().unwrap().to_string()
}

fn base32(s: &str) -> Vec<u8> {
    let (mut bits, mut n, mut out) = (0u32, 0u32, Vec::new());
    for c in s.chars().filter(|c| !c.is_whitespace()) {
        let v = "ABCDEFGHIJKLMNOPQRSTUVWXYZ234567".find(c).unwrap() as u32;
        bits = (bits << 5) | v;
        n += 5;
        if n >= 8 {
            n -= 8;
            out.push((bits >> n) as u8);
        }
    }
    out
}

struct Cuenta {
    token: String,
    secreto: Vec<u8>,
    codigos: Vec<String>,
}

const CLAVE: &str = "cerro santa lucía al atardecer";

/// Crea una cuenta con contraseña + app de códigos y deja la sesión completa.
async fn crear_cuenta(app: &Router, usuario: &str, disp: Option<&str>) -> Cuenta {
    let (s, v) = llamar(app, "POST", "/api/v1/cuenta", Con { dispositivo: disp, sesion: None }, Some(json!({ "usuario": usuario, "contrasena": CLAVE }))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let registro = v["token"].as_str().unwrap().to_string();
    let con = Con { dispositivo: disp, sesion: Some(&registro) };
    let (s, v) = llamar(app, "GET", "/api/v1/cuenta", con, None).await;
    assert_eq!((s, v["estado"].as_str()), (StatusCode::OK, Some("pendiente")));
    let (s, v) = llamar(app, "POST", "/api/v1/sesion/../cuenta/recuperacion", con, None).await;
    assert_ne!(s, StatusCode::OK, "la sesión de registro no sirve para lo demás: {v}");
    let (s, v) = llamar(app, "POST", "/api/v1/cuenta/totp/inicio", con, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let secreto = base32(v["secreto"].as_str().unwrap());
    assert!(v["uri"].as_str().unwrap().starts_with("otpauth://totp/"));
    let (s, v) = llamar(app, "POST", "/api/v1/cuenta/totp/fin", con, Some(json!({ "codigo": "000000" }))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    let (s, v) = llamar(app, "POST", "/api/v1/cuenta/totp/fin", con, Some(json!({ "codigo": totp::codigo(&secreto, ahora()) }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let codigos: Vec<String> = v["codigos"].as_array().unwrap().iter().map(|c| c.as_str().unwrap().to_string()).collect();
    assert_eq!(codigos.len(), 10);
    let token = v["token"].as_str().unwrap().to_string();
    assert_ne!(token, registro, "al activar se rota el token");
    let (s, _) = llamar(app, "GET", "/api/v1/cuenta", Con { dispositivo: disp, sesion: Some(&registro) }, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "el token de registro ya no sirve");
    Cuenta { token, secreto, codigos }
}

async fn entrar(app: &Router, usuario: &str, clave: &str) -> (StatusCode, Value) {
    llamar(app, "POST", "/api/v1/sesion/contrasena", Con::default(), Some(json!({ "usuario": usuario, "contrasena": clave }))).await
}

#[tokio::test]
async fn registro_totp_recuperacion_y_sin_enumerar() {
    let (app, db) = app();
    let k = crear_cuenta(&app, "Vecina.Pulenta", None).await;
    let (s, v) = llamar(&app, "GET", "/api/v1/cuenta", Con { dispositivo: None, sesion: Some(&k.token) }, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!((v["estado"].as_str(), v["totp"].as_bool(), v["codigos_restantes"].as_i64()), (Some("activa"), Some(true), Some(10)));

    // Mismo nombre (otra mayúscula): ocupado. Contraseña filtrada: rechazada.
    let (s, _) = llamar(&app, "POST", "/api/v1/cuenta", Con::default(), Some(json!({ "usuario": "vecina.pulenta", "contrasena": CLAVE }))).await;
    assert_eq!(s, StatusCode::CONFLICT);
    let (s, v) = llamar(&app, "POST", "/api/v1/cuenta", Con::default(), Some(json!({ "usuario": "otra.vecina", "contrasena": "colocolo1234" }))).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");

    // Sin enumerar: usuario inexistente y contraseña mala responden igual.
    let (s1, v1) = entrar(&app, "nadie.existe", CLAVE).await;
    let (s2, v2) = entrar(&app, "vecina.pulenta", "otra clave larga cualquiera").await;
    assert_eq!((s1, &v1), (s2, &v2));
    assert_eq!(s1, StatusCode::UNAUTHORIZED);

    // Contraseña buena: falta el segundo factor; el código de la app sirve una sola vez.
    let (s, v) = entrar(&app, "VECINA.PULENTA", CLAVE).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v["token"].is_null() && v["metodos"].as_array().unwrap().contains(&json!("totp")));
    let codigo = totp::codigo(&k.secreto, ahora() + totp::PASO);
    let (s, v) = llamar(&app, "POST", "/api/v1/sesion/segundo-factor", Con::default(), Some(json!({ "desafio": v["desafio"], "codigo": codigo }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert!(v["token"].as_str().is_some_and(|t| t.len() >= 43));
    let (_, d) = entrar(&app, "vecina.pulenta", CLAVE).await;
    let (s, _) = llamar(&app, "POST", "/api/v1/sesion/segundo-factor", Con::default(), Some(json!({ "desafio": d["desafio"], "codigo": codigo }))).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "un código TOTP no se reusa");

    // Código de recuperación: una sola vez, y cierra las demás sesiones.
    let (s, v) = llamar(&app, "POST", "/api/v1/sesion/segundo-factor", Con::default(), Some(json!({ "desafio": d["desafio"], "recuperacion": k.codigos[3].to_lowercase() }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["codigos_restantes"], 9);
    let (s, _) = llamar(&app, "GET", "/api/v1/cuenta", Con { dispositivo: None, sesion: Some(&k.token) }, None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "entrar con recuperación cierra las otras sesiones");
    let (_, d) = entrar(&app, "vecina.pulenta", CLAVE).await;
    let (s, _) = llamar(&app, "POST", "/api/v1/sesion/segundo-factor", Con::default(), Some(json!({ "desafio": d["desafio"], "recuperacion": k.codigos[3] }))).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED, "el código de recuperación ya se usó");

    // Nada en claro en la base: ni contraseña, ni secreto TOTP, ni tokens.
    let crudo: String = db
        .con(|c| c.query_row("SELECT hex(clave_hash) || (SELECT hex(cifrado) FROM cuenta_totp) || (SELECT group_concat(hex(token_hash)) FROM sesiones) FROM cuentas", [], |r| r.get(0)))
        .unwrap();
    assert!(!crudo.contains(&hex_mayus(CLAVE.as_bytes())) && !crudo.contains(&hex_mayus(&k.secreto)));
    assert!(db.con(auditoria::verificar).unwrap().ok);
}

fn hex_mayus(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02X}")).collect()
}

#[tokio::test]
async fn sesiones_ajenas_step_up_y_cambio_de_clave() {
    let (app, db) = app();
    let a = crear_cuenta(&app, "casa.cinco", None).await;
    let b = crear_cuenta(&app, "casa.nueve", None).await;
    let ca = Con { dispositivo: None, sesion: Some(&a.token) };
    let cb = Con { dispositivo: None, sesion: Some(&b.token) };
    let (_, v) = llamar(&app, "GET", "/api/v1/cuenta/sesiones", ca, None).await;
    let id_a = v["sesiones"][0]["id"].as_i64().unwrap();
    let (s, _) = llamar(&app, "DELETE", &format!("/api/v1/cuenta/sesiones/{id_a}"), cb, None).await;
    assert_eq!(s, StatusCode::NOT_FOUND, "no se cierra la sesión de otra cuenta");
    assert_eq!(llamar(&app, "GET", "/api/v1/cuenta", ca, None).await.0, StatusCode::OK);

    // Sin confirmar en los últimos 5 minutos, lo sensible se niega.
    db.con(|c| c.execute("UPDATE sesiones SET reforzada = 0, reforzada_passkey = 0", [])).unwrap();
    let (s, v) = llamar(&app, "POST", "/api/v1/cuenta/recuperacion", ca, None).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{v}");
    let (s, v) = llamar(&app, "POST", "/api/v1/cuenta/reforzar", ca, Some(json!({ "codigo": totp::codigo(&a.secreto, ahora() + totp::PASO) }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let nuevo = v["token"].as_str().unwrap().to_string();
    assert_eq!(llamar(&app, "GET", "/api/v1/cuenta", ca, None).await.0, StatusCode::UNAUTHORIZED, "el step-up rota el token");
    let ca = Con { dispositivo: None, sesion: Some(&nuevo) };
    let (s, v) = llamar(&app, "POST", "/api/v1/cuenta/recuperacion", ca, None).await;
    assert_eq!((s, v["codigos"].as_array().map(Vec::len)), (StatusCode::OK, Some(10)));
    let (s, _) = llamar(&app, "DELETE", "/api/v1/cuenta/totp", ca, None).await;
    assert_eq!(s, StatusCode::CONFLICT, "no se quita el único segundo factor");

    // Cambiar la contraseña cierra las demás sesiones.
    let (_, d) = entrar(&app, "casa.cinco", CLAVE).await;
    let (_, otra) = llamar(&app, "POST", "/api/v1/sesion/segundo-factor", Con::default(), Some(json!({ "desafio": d["desafio"], "recuperacion": a.codigos[0] }))).await;
    // (esos códigos ya se renovaron: el viejo no sirve)
    assert!(otra["token"].is_null());
    let (s, v) = llamar(&app, "PUT", "/api/v1/cuenta/contrasena", ca, Some(json!({ "nueva": "micro amarilla por vicuña mackenna" }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(entrar(&app, "casa.cinco", CLAVE).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(llamar(&app, "GET", "/api/v1/cuenta", cb, None).await.0, StatusCode::OK, "la otra cuenta no se toca");
}

fn passkey_falsa(db: &Db, usuario: &str) {
    db.con(|c| {
        c.execute(
            "INSERT INTO cuenta_passkeys(cuenta_id, cred_id, nombre, datos, creada) SELECT id, randomblob(16), 'prueba', '{}', 0 FROM cuentas WHERE usuario_clave = ?1",
            [usuario],
        )
    })
    .unwrap();
}

fn reforzar_con_passkey(db: &Db) {
    db.con(|c| c.execute("UPDATE sesiones SET reforzada = ?1, reforzada_passkey = ?1, resistente = 1", [ahora()])).unwrap();
}

fn invitacion(db: &Db, token: &str) {
    db.con(|c| c.execute("INSERT INTO invitaciones_admin(hash, rol, creada, vence) VALUES (?1, 'administrador', ?2, ?2 + 900)", (sha256(token.as_bytes()).to_vec(), ahora()))).unwrap();
}

#[tokio::test]
async fn roles_con_dos_personas_y_separacion() {
    let (app, db) = app();
    let uno = crear_cuenta(&app, "admin.uno", None).await;
    let dos = crear_cuenta(&app, "admin.dos", None).await;
    let tres = crear_cuenta(&app, "vecino.tres", None).await;
    for u in ["admin.uno", "admin.dos", "vecino.tres"] {
        passkey_falsa(&db, u);
    }
    reforzar_con_passkey(&db);
    let c1 = Con { dispositivo: None, sesion: Some(&uno.token) };
    let c2 = Con { dispositivo: None, sesion: Some(&dos.token) };
    let c3 = Con { dispositivo: None, sesion: Some(&tres.token) };
    assert_eq!(llamar(&app, "GET", "/api/v1/admin/personas", c1, None).await.0, StatusCode::FORBIDDEN);

    // La consola es la raíz de confianza: enlaces de un solo uso.
    invitacion(&db, "enlace-de-prueba-uno");
    invitacion(&db, "enlace-de-prueba-dos");
    assert_eq!(llamar(&app, "POST", "/api/v1/admin/enrolar", c1, Some(json!({ "token": "enlace-de-prueba-uno" }))).await.0, StatusCode::OK);
    assert_eq!(llamar(&app, "POST", "/api/v1/admin/enrolar", c2, Some(json!({ "token": "enlace-de-prueba-uno" }))).await.0, StatusCode::NOT_FOUND, "un solo uso");
    assert_eq!(llamar(&app, "POST", "/api/v1/admin/enrolar", c2, Some(json!({ "token": "enlace-de-prueba-dos" }))).await.0, StatusCode::OK);
    reforzar_con_passkey(&db);

    // Nadie se asigna nada; quien pide no aprueba.
    let (s, _) = llamar(&app, "POST", "/api/v1/admin/roles", c1, Some(json!({ "usuario": "admin.uno", "rol": "auditor" }))).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, v) = llamar(&app, "POST", "/api/v1/admin/roles", c1, Some(json!({ "usuario": "vecino.tres", "rol": "moderador" }))).await;
    assert_eq!(s, StatusCode::ACCEPTED, "{v}");
    let sol = v["solicitud"].as_i64().unwrap();
    assert_eq!(llamar(&app, "POST", &format!("/api/v1/admin/solicitudes/{sol}/aprobar"), c1, None).await.0, StatusCode::FORBIDDEN);
    assert_eq!(llamar(&app, "POST", &format!("/api/v1/admin/solicitudes/{sol}/aprobar"), c3, None).await.0, StatusCode::FORBIDDEN);
    let (s, v) = llamar(&app, "POST", &format!("/api/v1/admin/solicitudes/{sol}/aprobar"), c2, None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(llamar(&app, "GET", "/api/v1/cuenta", c3, None).await.0, StatusCode::UNAUTHORIZED, "el rol nuevo cierra sus sesiones");

    // Separación de funciones: moderar y administrar no van juntas.
    let (s, _) = llamar(&app, "POST", "/api/v1/admin/roles", c1, Some(json!({ "usuario": "vecino.tres", "rol": "administrador" }))).await;
    assert_eq!(s, StatusCode::CONFLICT);
    // Operación municipal pide comuna; sin step-up con passkey no se pide nada.
    let (s, _) = llamar(&app, "POST", "/api/v1/admin/roles", c1, Some(json!({ "usuario": "vecino.tres", "rol": "operador_municipal" }))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    db.con(|c| c.execute("UPDATE sesiones SET reforzada_passkey = 0", [])).unwrap();
    let (s, _) = llamar(&app, "POST", "/api/v1/admin/roles", c1, Some(json!({ "usuario": "admin.dos", "rol": "auditor" }))).await;
    assert_eq!(s, StatusCode::FORBIDDEN);

    // Con administradores, el token del operador ya no abre el panel.
    let (s, _) = llamar(&app, "GET", "/api/v1/cuenta/estado", Con::default(), None).await;
    assert_eq!(s, StatusCode::OK);
    let v = db.con(auditoria::verificar).unwrap();
    assert!(v.ok && v.filas >= 8, "{:?}", v.falla);
}

#[tokio::test]
async fn cargos_de_junta_con_y_sin_cuenta() {
    let (app, db) = app();
    let (da, db_) = (dispositivo(&app).await, dispositivo(&app).await);
    let pa = Con { dispositivo: Some(&da), sesion: None };
    let pb = Con { dispositivo: Some(&db_), sesion: None };
    let (s, v) = llamar(&app, "POST", "/api/v1/grupos", pa, Some(json!({ "nombre": "Pasaje Los Aromos", "alias": "Presidenta" }))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let (id, codigo) = (v["id"].as_i64().unwrap(), v["codigo"].as_str().unwrap().to_string());
    llamar(&app, "POST", "/api/v1/grupos/unirse", pb, Some(json!({ "codigo": codigo, "alias": "Casa 5" }))).await;
    let (_, v) = llamar(&app, "GET", &format!("/api/v1/identidad/grupos/{id}/cargos"), pa, None).await;
    assert_eq!(v["yo"]["cargo"], "presidente");
    let m_b = v["miembros"].as_array().unwrap().iter().find(|m| m["alias"] == "Casa 5").unwrap()["miembro"].as_i64().unwrap();

    // Asignar cargos pide la cuenta de la presidencia ligada a su teléfono.
    let ruta = format!("/api/v1/identidad/grupos/{id}/cargos");
    assert_eq!(llamar(&app, "POST", &ruta, pa, Some(json!({ "miembro": m_b, "cargo": "delegado" }))).await.0, StatusCode::UNAUTHORIZED);
    let k = crear_cuenta(&app, "presidenta.aromos", Some(&da)).await;
    let ka = Con { dispositivo: Some(&da), sesion: Some(&k.token) };
    let (s, _) = llamar(&app, "POST", &ruta, ka, Some(json!({ "miembro": m_b, "cargo": "secretario" }))).await;
    assert_eq!(s, StatusCode::CONFLICT, "secretaría pide cuenta con MFA");
    let (s, v) = llamar(&app, "POST", &ruta, ka, Some(json!({ "miembro": m_b, "cargo": "delegado" }))).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let (_, v) = llamar(&app, "GET", &format!("/api/v1/grupos/{id}"), pb, None).await;
    assert!(v["yo"]["puede"].as_array().unwrap().contains(&json!("invitar")), "{v}");
    assert_eq!(llamar(&app, "POST", &format!("/api/v1/grupos/{id}/codigo"), pb, None).await.0, StatusCode::FORBIDDEN, "delegación no cambia el código");

    // Con el teléfono ligado, sacar o cambiar el código pide step-up.
    assert_eq!(llamar(&app, "POST", &format!("/api/v1/grupos/{id}/codigo"), pa, None).await.0, StatusCode::FORBIDDEN);
    assert_eq!(llamar(&app, "POST", &format!("/api/v1/grupos/{id}/codigo"), ka, None).await.0, StatusCode::OK);
    db.con(|c| c.execute("UPDATE sesiones SET reforzada = 0", [])).unwrap();
    assert_eq!(llamar(&app, "DELETE", &format!("/api/v1/grupos/{id}/miembros/{m_b}"), ka, None).await.0, StatusCode::FORBIDDEN);
}

/// Deja la cuenta como si se hubiera creado solo con passkey.
fn solo_passkey(db: &Db, usuario: &str) {
    passkey_falsa(db, usuario);
    db.con(|c| {
        c.execute("DELETE FROM cuenta_totp WHERE cuenta_id = (SELECT id FROM cuentas WHERE usuario_clave = ?1)", [usuario])?;
        c.execute("UPDATE cuentas SET clave_hash = NULL, clave_sal = NULL WHERE usuario_clave = ?1", [usuario])
    })
    .unwrap();
}

async fn recuperar(app: &Router, usuario: &str, codigo: &str) -> (StatusCode, Value) {
    llamar(app, "POST", "/api/v1/sesion/recuperacion", Con::default(), Some(json!({ "usuario": usuario, "codigo": codigo }))).await
}

#[tokio::test]
async fn recuperar_cuenta_solo_con_passkey() {
    let (app, db) = app();
    let k = crear_cuenta(&app, "vecina.llave", None).await;
    let con_clave = crear_cuenta(&app, "vecino.clave", None).await;
    solo_passkey(&db, "vecina.llave");

    // No existe, tiene contraseña o código malo: la misma respuesta.
    let (s1, v1) = recuperar(&app, "nadie.aqui", &k.codigos[0]).await;
    let (s2, v2) = recuperar(&app, "vecino.clave", &con_clave.codigos[0]).await;
    let (s3, v3) = recuperar(&app, "vecina.llave", &con_clave.codigos[1]).await;
    assert_eq!((s1, s2, s3), (StatusCode::UNAUTHORIZED, StatusCode::UNAUTHORIZED, StatusCode::UNAUTHORIZED));
    assert!(v1 == v2 && v2 == v3, "{v1} {v2} {v3}");

    // Con un código bueno: sesión de registro y las demás se cierran.
    let (s, v) = recuperar(&app, "vecina.llave", &k.codigos[0]).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["siguiente"], "passkey");
    let tk = v["token"].as_str().unwrap().to_string();
    let r = Con { dispositivo: None, sesion: Some(&tk) };
    assert_eq!(llamar(&app, "GET", "/api/v1/cuenta", Con { dispositivo: None, sesion: Some(&k.token) }, None).await.0, StatusCode::UNAUTHORIZED);
    let (_, yo) = llamar(&app, "GET", "/api/v1/cuenta", r, None).await;
    assert_eq!((yo["estado"].as_str(), yo["sesion"]["tipo"].as_str()), (Some("activa"), Some("registro")), "{yo}");

    // Esa sesión solo sirve para crear una passkey.
    for (m, ruta) in [("GET", "/api/v1/cuenta/sesiones"), ("GET", "/api/v1/cuenta/accesos"), ("DELETE", "/api/v1/cuenta"), ("POST", "/api/v1/cuenta/recuperacion")] {
        assert!(!llamar(&app, m, ruta, r, None).await.0.is_success(), "{m} {ruta}");
    }
    assert_eq!(llamar(&app, "POST", "/api/v1/cuenta/totp/inicio", r, Some(json!({}))).await.0, StatusCode::CONFLICT);
    assert_eq!(llamar(&app, "POST", "/api/v1/cuenta/totp/fin", r, Some(json!({ "codigo": "123456" }))).await.0, StatusCode::CONFLICT);

    // Cada código sirve una vez.
    assert_eq!(recuperar(&app, "vecina.llave", &k.codigos[0]).await.0, StatusCode::UNAUTHORIZED);
    assert!(db.con(auditoria::verificar).unwrap().ok);
}

#[tokio::test]
async fn con_cargo_un_codigo_no_basta() {
    let (app, db) = app();
    let k = crear_cuenta(&app, "admin.llave", None).await;
    solo_passkey(&db, "admin.llave");
    db.con(|c| c.execute("INSERT INTO roles_asignados(cuenta_id, rol, alcance, creado) SELECT id, 'administrador', '', ?1 FROM cuentas WHERE usuario_clave = 'admin.llave'", [ahora()])).unwrap();
    let (s, v) = recuperar(&app, "admin.llave", &k.codigos[0]).await;
    assert_eq!((s, v["codigo"].as_str()), (StatusCode::FORBIDDEN, Some("cargo")), "{v}");
    assert!(v["token"].is_null());
}

#[tokio::test]
async fn recuperacion_frena_los_intentos() {
    let (app, db) = app();
    crear_cuenta(&app, "vecina.freno", None).await;
    solo_passkey(&db, "vecina.freno");
    for _ in 0..5 {
        assert_eq!(recuperar(&app, "vecina.freno", "0000-0000-0000-0000").await.0, StatusCode::UNAUTHORIZED);
    }
    assert_eq!(recuperar(&app, "vecina.freno", "0000-0000-0000-0000").await.0, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn quien_modera_no_decide_sobre_su_propio_aviso_y_queda_registrado() {
    let (app, db) = app();
    let suyo = dispositivo(&app).await;
    let ajeno = dispositivo(&app).await;
    let mut ids = Vec::new();
    for (t, lat) in [(&suyo, -33.45), (&ajeno, -33.60)] {
        let con = Con { dispositivo: Some(t), sesion: None };
        let cuerpo = json!({ "categoria": "luminaria", "texto": "Poste apagado frente a la plaza", "lat": lat, "lon": -70.6 });
        let (s, v) = llamar(&app, "POST", "/api/v1/reportes", con, Some(cuerpo)).await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        ids.push(v["incidente"]["id"].as_i64().unwrap());
    }
    let m = crear_cuenta(&app, "mod.uno", Some(&suyo)).await;
    db.con(|c| c.execute("INSERT INTO roles_asignados(cuenta_id, rol, creado) SELECT id, 'moderador', 0 FROM cuentas", [])).unwrap();
    db.con(|c| c.execute("UPDATE incidentes SET revision = 1", [])).unwrap();
    reforzar_con_passkey(&db);
    let con = Con { dispositivo: None, sesion: Some(&m.token) };
    let (_, lista) = llamar(&app, "GET", "/api/v1/operador/cola", con, None).await;
    let motivo = llamar(&app, "GET", "/api/v1/operador/estado", con, None).await.1["motivos"]["retiro"][0]["clave"].as_str().unwrap_or("falso").to_string();
    let decidir = |id: i64| (format!("/api/v1/operador/avisos/{id}/decision"), json!({ "decision": "retirar", "motivo": motivo }));
    let (ruta, cuerpo) = decidir(ids[0]);
    let (s, v) = llamar(&app, "POST", &ruta, con, Some(cuerpo)).await;
    assert_eq!(s, StatusCode::FORBIDDEN, "{v} {lista}");
    let (ruta, cuerpo) = decidir(ids[1]);
    let (s, v) = llamar(&app, "POST", &ruta, con, Some(cuerpo)).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let n: i64 = db.con(|c| c.query_row("SELECT COUNT(*) FROM auditoria WHERE accion = 'moderacion.retirar' AND actor IS NOT NULL", [], |r| r.get(0))).unwrap();
    assert_eq!(n, 1);
    assert!(db.con(auditoria::verificar).unwrap().ok);
}
