//! Cuenta con Google o con un código al correo, con un Google y una casilla de mentira.

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use axum::{Router, routing::post};
use base64ct::{Base64UrlUnpadded, Encoding};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sospechoso_ai::Asistente;
use sospechoso_server::db::Db;
use sospechoso_server::estado::ahora;
use sospechoso_server::{Estado, crear_app};
use std::sync::{Mutex, Once, OnceLock};
use tower::ServiceExt;

const ORIGEN: &str = "http://localhost:8080";
/// Lo que el Google de mentira va a contestar: (sub, nonce).
static IDENTIDAD: OnceLock<Mutex<(String, String)>> = OnceLock::new();
/// Lo último que «llegó» por correo.
static CASILLA: OnceLock<Mutex<Vec<Value>>> = OnceLock::new();
/// Las pruebas comparten ese Google y esa casilla: de a una.
static TURNO: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn escena() -> (Router, Db) {
    static ENV: Once = Once::new();
    ENV.call_once(|| {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.set_nonblocking(true).unwrap();
        let puerto = l.local_addr().unwrap().port();
        IDENTIDAD.set(Mutex::default()).unwrap();
        CASILLA.set(Mutex::default()).unwrap();
        std::thread::spawn(move || {
            tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap().block_on(async move {
                let r = Router::new().route("/token", post(|| async {
                    let (sub, nonce) = IDENTIDAD.get().unwrap().lock().unwrap().clone();
                    let v = json!({ "iss": "https://accounts.google.com", "aud": "cliente", "exp": ahora() + 300, "nonce": nonce, "sub": sub });
                    json!({ "id_token": format!("x.{}.y", Base64UrlUnpadded::encode_string(v.to_string().as_bytes())) }).to_string()
                })).route("/emails", post(|h: axum::http::HeaderMap, cuerpo: String| async move {
                    let v: Value = serde_json::from_str(&cuerpo).unwrap();
                    if h[header::AUTHORIZATION] != "Bearer llave" || v["to"][0] == "caida@correo.cl" {
                        return StatusCode::FORBIDDEN;
                    }
                    CASILLA.get().unwrap().lock().unwrap().push(v);
                    StatusCode::OK
                }));
                axum::serve(tokio::net::TcpListener::from_std(l).unwrap(), r).await.unwrap();
            })
        });
        for (k, v) in [
            ("CLAVE_MAESTRA", "k1:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"),
            ("ORIGEN", ORIGEN),
            ("GOOGLE_ID", "cliente"),
            ("GOOGLE_SECRETO", "x"),
            ("GOOGLE_CANJE_PRUEBA", &format!("http://127.0.0.1:{puerto}/token")),
            ("CORREO_CLAVE", "llave"),
            ("CORREO_DE", "SOSpechoso <hola@prueba.cl>"),
            ("CORREO_API_PRUEBA", &format!("http://127.0.0.1:{puerto}/emails")),
        ] {
            unsafe { std::env::set_var(format!("SOSPECHOSO_{k}"), v) };
        }
    });
    let db = Db::en_memoria();
    (crear_app(Estado::con(db.clone(), Asistente::Reglas)), db)
}

/// Un navegador: guarda cookies y el CSRF.
struct Navegador {
    app: Router,
    cookies: Vec<(String, String)>,
    csrf: String,
}

impl Navegador {
    fn nuevo(app: &Router) -> Navegador {
        Navegador { app: app.clone(), cookies: vec![], csrf: String::new() }
    }
    async fn ir(&mut self, metodo: &str, ruta: &str, cuerpo: Option<Value>) -> (StatusCode, Value, String) {
        let galletas: Vec<String> = self.cookies.iter().map(|(k, v)| format!("{k}={v}")).collect();
        let req = Request::builder().method(metodo).uri(format!("/api/v1{ruta}")).header("origin", ORIGEN).header("cookie", galletas.join("; ")).header("x-sosp-csrf", &self.csrf);
        let req = match cuerpo {
            Some(c) => req.header(header::CONTENT_TYPE, "application/json").body(Body::from(c.to_string())).unwrap(),
            None => req.body(Body::empty()).unwrap(),
        };
        let res = self.app.clone().oneshot(req).await.unwrap();
        for v in res.headers().get_all(header::SET_COOKIE) {
            let (k, v) = v.to_str().unwrap().split(';').next().unwrap().split_once('=').unwrap();
            self.cookies.retain(|(x, _)| x != k);
            if !v.is_empty() {
                self.cookies.push((k.into(), v.into()));
            }
        }
        let destino = res.headers().get(header::LOCATION).map(|v| v.to_str().unwrap().to_string()).unwrap_or_default();
        let s = res.status();
        let v: Value = serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap_or(Value::Null);
        if let Some(c) = v["csrf"].as_str() {
            self.csrf = c.into();
        }
        (s, v, destino)
    }
    async fn google(&mut self, sub: &str) -> String {
        let (s, v, _) = self.ir("POST", "/cuenta/google/inicio", None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let u = v["url"].as_str().unwrap();
        assert!(u.contains("scope=openid&"), "no se pide correo ni perfil: {u}");
        let dato = |k: &str| u.split('&').find_map(|p| p.strip_prefix(&format!("{k}="))).unwrap().to_string();
        *IDENTIDAD.get().unwrap().lock().unwrap() = (sub.into(), dato("nonce"));
        self.ir("GET", &format!("/cuenta/google/vuelta?code=c&state={}", dato("state")), None).await.2
    }
    async fn pedir_codigo(&mut self, correo: &str) -> (String, String) {
        let (s, v, _) = self.ir("POST", "/cuenta/correo/inicio", Some(json!({ "correo": correo }))).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        let carta = CASILLA.get().unwrap().lock().unwrap().last().unwrap().clone();
        assert_eq!(carta["to"][0], correo);
        let codigo = carta["subject"].as_str().unwrap()[..6].to_string();
        assert!(!v.to_string().contains(&codigo), "el código no puede volver en la respuesta");
        (v["pedido"].as_str().unwrap().into(), codigo)
    }
    async fn correo_fin(&mut self, pedido: &str, codigo: &str, usuario: Option<&str>) -> (StatusCode, Value) {
        let (s, v, _) = self.ir("POST", "/cuenta/correo/fin", Some(json!({ "pedido": pedido, "codigo": codigo, "usuario": usuario }))).await;
        (s, v)
    }
    async fn crear(&mut self, sub: &str, usuario: &str) -> (StatusCode, Value) {
        assert_eq!(self.google(sub).await, "/#google");
        let (s, v, _) = self.ir("POST", "/cuenta/google/fin", Some(json!({ "usuario": usuario }))).await;
        (s, v)
    }
}

#[tokio::test]
async fn con_google_se_crea_al_tiro_y_se_guarda_solo_la_huella() {
    let _t = TURNO.lock().await;
    let (app, db) = escena();
    let mut n = Navegador::nuevo(&app);
    assert_eq!(n.google("g-1").await, "/#google");
    let (_, v, _) = n.ir("POST", "/cuenta/google/fin", Some(json!({}))).await;
    assert_eq!(v["nueva"], true);
    let (s, v, _) = n.ir("POST", "/cuenta/google/fin", Some(json!({ "usuario": "admin" }))).await;
    assert_eq!((s, v["codigo"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("usuario")), "con un apodo malo se puede corregir");
    let (s, v, _) = n.ir("POST", "/cuenta/google/fin", Some(json!({ "usuario": "vecina.uno" }))).await;
    assert_eq!((s, v["cuenta"]["estado"].as_str()), (StatusCode::CREATED, Some("activa")), "{v}");
    let (s, v, _) = n.ir("GET", "/cuenta", None).await;
    assert_eq!((s, v["google"].as_bool(), v["correo"].as_bool(), v["sesion"]["tipo"].as_str()), (StatusCode::OK, Some(true), Some(false), Some("completa")));
    db.con(|c| {
        let g: String = c.query_row("SELECT huella FROM cuenta_externa", [], |r| r.get(0)).unwrap();
        assert!(g.starts_with("k1:") && g.len() == 67);
    });

    // Volver a entrar con el mismo Google abre la misma cuenta.
    let mut otro = Navegador::nuevo(&app);
    otro.google("g-1").await;
    let (s, v, _) = otro.ir("POST", "/cuenta/google/fin", Some(json!({}))).await;
    assert_eq!((s, v["ok"].as_bool()), (StatusCode::OK, Some(true)), "{v}");
    let (_, v, _) = otro.ir("GET", "/cuenta", None).await;
    assert_eq!(v["usuario"], "vecina.uno");

    // Borrarla no la deja crear otra al tiro para limpiar su historia.
    let borrar = |u: &str| Some(json!({ "usuario": u }));
    assert_eq!(otro.ir("DELETE", "/cuenta", None).await.0, StatusCode::METHOD_NOT_ALLOWED, "sin atajos");
    let (s, v, _) = otro.ir("POST", "/cuenta/borrar", borrar("vecina.dos")).await;
    assert_eq!((s, v["codigo"].as_str()), (StatusCode::UNPROCESSABLE_ENTITY, Some("usuario")));
    assert_eq!(otro.ir("POST", "/cuenta/borrar", borrar("Vecina.Uno")).await.0, StatusCode::NO_CONTENT);
    assert_eq!(n.ir("GET", "/cuenta", None).await.0, StatusCode::UNAUTHORIZED, "se cierra en todas partes");
    let pendiente = || db.con(|c| c.query_row("SELECT borrar_en - unixepoch() FROM cuentas", [], |r| r.get::<_, Option<i64>>(0)).unwrap());
    assert!((7 * 86400 - 60..=7 * 86400).contains(&pendiente().unwrap()));
    db.con(|c| sospechoso_server::identidad::olvidar(c, sospechoso_server::estado::ahora())).unwrap();

    // Volver a entrar lo cancela, y no se puede pedir de nuevo al tiro.
    let mut otro = Navegador::nuevo(&app);
    otro.google("g-1").await;
    assert_eq!(otro.ir("POST", "/cuenta/google/fin", Some(json!({}))).await.0, StatusCode::OK);
    assert_eq!(pendiente(), None);
    assert_eq!(otro.ir("POST", "/cuenta/borrar", borrar("vecina.uno")).await.0, StatusCode::TOO_MANY_REQUESTS);
    db.con(|c| c.execute("UPDATE cuentas SET borrar_desde = borrar_desde - 86401", [])).unwrap();
    assert_eq!(otro.ir("POST", "/cuenta/borrar", borrar("vecina.uno")).await.0, StatusCode::NO_CONTENT);
    db.con(|c| sospechoso_server::identidad::olvidar(c, sospechoso_server::estado::ahora() + 7 * 86400 + 1)).unwrap();
    assert_eq!(db.con(|c| c.query_row("SELECT COUNT(*) FROM cuentas", [], |r| r.get::<_, i64>(0))).unwrap(), 0);
    let (s, v) = Navegador::nuevo(&app).crear("g-1", "vecina.nueva").await;
    assert_eq!((s, v["codigo"].as_str()), (StatusCode::CONFLICT, Some("reposo")));
    assert_eq!(Navegador::nuevo(&app).crear("g-2", "vecina.nueva").await.0, StatusCode::CREATED);
}

#[tokio::test]
async fn la_vuelta_de_google_no_se_puede_falsificar() {
    let _t = TURNO.lock().await;
    let (app, _) = escena();
    let mut n = Navegador::nuevo(&app);
    // Sin cookie, o con el estado cambiado, no sirve.
    assert_eq!(n.ir("GET", "/cuenta/google/vuelta?code=c&state=x", None).await.2, "/#google-error");
    n.ir("POST", "/cuenta/google/inicio", None).await;
    assert_eq!(n.ir("GET", "/cuenta/google/vuelta?code=c&state=x", None).await.2, "/#google-error");
    let (s, v, _) = n.ir("POST", "/cuenta/google/fin", Some(json!({ "usuario": "intruso" }))).await;
    assert_eq!((s, v["codigo"].as_str()), (StatusCode::UNAUTHORIZED, Some("google_vencido")));
}

#[tokio::test]
async fn con_correo_se_crea_y_se_vuelve_a_entrar() {
    let _t = TURNO.lock().await;
    let (app, db) = escena();
    let mut n = Navegador::nuevo(&app);
    let (pedido, codigo) = n.pedir_codigo("vecina.uno@gmail.com").await;
    let (s, v) = n.correo_fin(&pedido, "x", None).await;
    assert_eq!((s, v["codigo"].as_str()), (StatusCode::UNAUTHORIZED, Some("correo_codigo")));
    // El código sin el pedido del aparato que lo pidió no sirve.
    assert_eq!(n.correo_fin(&"0".repeat(64), &codigo, None).await.1["codigo"], "correo_vencido");
    assert_eq!(n.correo_fin(&pedido, &codigo, None).await.1["nueva"], true);
    let (s, v) = n.correo_fin(&pedido, &codigo, Some("vecina.correo")).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!(n.correo_fin(&pedido, &codigo, None).await.0, StatusCode::UNAUTHORIZED, "sirve una sola vez");

    // La misma casilla, escrita distinto, es la misma cuenta.
    let mut otro = Navegador::nuevo(&app);
    let (pedido, codigo) = otro.pedir_codigo("VecinaUno+dos@gmail.com").await;
    assert_eq!(otro.correo_fin(&pedido, &codigo, None).await.1["ok"], true);
    let (_, v, _) = otro.ir("GET", "/cuenta", None).await;
    assert_eq!((v["usuario"].as_str(), v["correo"].as_bool()), (Some("vecina.correo"), Some(true)));

    // En la base no queda el correo por ninguna parte.
    db.con(|c| {
        let tablas: Vec<String> = c.prepare("SELECT name FROM sqlite_master WHERE type = 'table'").unwrap().query_map([], |r| r.get(0)).unwrap().map(Result::unwrap).collect();
        for t in tablas {
            let mut q = c.prepare(&format!("SELECT * FROM \"{t}\"")).unwrap();
            let n = q.column_count();
            let mut filas = q.query([]).unwrap();
            while let Some(f) = filas.next().unwrap() {
                for i in 0..n {
                    let x = format!("{:?}", f.get_ref(i).unwrap());
                    let texto = f.get::<_, String>(i).unwrap_or(x).to_lowercase();
                    assert!(!texto.contains("gmail") && !texto.contains("vecinauno"), "{t}: {texto}");
                }
            }
        }
    });
}

#[tokio::test]
async fn el_codigo_del_correo_no_se_adivina_ni_se_usa_para_molestar() {
    let _t = TURNO.lock().await;
    let (app, _) = escena();
    let mut n = Navegador::nuevo(&app);
    let (pedido, codigo) = n.pedir_codigo("ana@correo.cl").await;
    for i in 0..5 {
        assert_eq!(n.correo_fin(&pedido, "abc", None).await.1["codigo"], if i < 4 { "correo_codigo" } else { "correo_vencido" });
    }
    assert_eq!(n.correo_fin(&pedido, &codigo, None).await.0, StatusCode::UNAUTHORIZED, "tras 5 fallos ni el bueno sirve");

    for (malo, estado) in [("no-es-correo", 422), ("a@yopmail.com", 422), ("caida@correo.cl", 502)] {
        assert_eq!(n.ir("POST", "/cuenta/correo/inicio", Some(json!({ "correo": malo }))).await.0.as_u16(), estado, "{malo}");
    }
    // Una casilla ajena no se llena de correos: 4 seguidos y a esperar.
    let mut otra = Navegador::nuevo(&app);
    for _ in 0..3 {
        otra.pedir_codigo("ana@correo.cl").await;
    }
    let (s, v, _) = otra.ir("POST", "/cuenta/correo/inicio", Some(json!({ "correo": "ana@correo.cl" }))).await;
    assert_eq!(s, StatusCode::TOO_MANY_REQUESTS, "{v}");
}

#[tokio::test]
async fn sin_google_ni_correo_no_hay_registro() {
    let (app, _) = escena();
    let (s, v, _) = Navegador::nuevo(&app).ir("POST", "/cuenta", Some(json!({ "usuario": "vecina.tres", "contrasena": "cerro santa lucía al atardecer" }))).await;
    assert_eq!((s, v["codigo"].as_str()), (StatusCode::FORBIDDEN, Some("registro_cerrado")), "{v}");
}
