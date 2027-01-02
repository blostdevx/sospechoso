//! Cuenta con Google o con correo. Son las dos únicas formas de registrarse.
//!
//! - Google: OAuth por redirección (código + PKCE) y solo el permiso «openid».
//!   Google no nos manda correo, nombre ni foto: llega un identificador.
//! - Correo: mandamos un código de 6 dígitos y quien lo escribe demuestra que
//!   la casilla es suya. Entrar y crear cuenta son el mismo paso, así que la
//!   respuesta no revela si ese correo ya tiene cuenta.
//! - De los dos se guarda solo una huella (HMAC con una subclave de la clave
//!   maestra). El correo vive en memoria lo que dura el envío.
//! - Al borrar la cuenta, la huella queda en reposo 30 días y se borra: así
//!   nadie borra y crea cuentas para limpiar su reputación.

use super::*;
use crate::identidad::config::Llaves;
use crate::identidad::{aleatorio, iguales, sha256};
use base64ct::{Base64UrlUnpadded, Encoding};
use sospechoso_core::limitador::{Cubeta, Limitador};

const COOKIE_GOOGLE: &str = "__Host-sosp_google";
const IDA_SEG: i64 = 600;
const CODIGO_SEG: i64 = 600;
const CODIGO_INTENTOS: u32 = 5;
const MAX_IDAS: usize = 10_000;
pub const REPOSO_SEG: i64 = 30 * 86_400;

struct Ida {
    estado: String,
    nonce: String,
    verificador: String,
    vence: i64,
    sub: Option<String>,
}

/// Un código en camino. El pedido (256 bits) queda en el aparato que lo pidió:
/// el código solo, sin él, no sirve.
struct Carta {
    huellas: Vec<String>,
    codigo: [u8; 32],
    vence: i64,
    intentos: u32,
    probado: bool,
}

#[derive(Default)]
struct Enviados {
    dia: i64,
    total: u32,
    por_red: HashMap<String, u32>,
}

impl Enviados {
    /// Una red no se lleva el día entero, y el último tercio queda para quienes
    /// casi no han pedido.
    fn gastar(&mut self, dia: i64, red: &str, tope: u32) -> bool {
        if self.dia != dia {
            *self = Enviados { dia, ..Enviados::default() };
        }
        let suyos = self.por_red.get(red).copied().unwrap_or(0);
        let cabe = if self.total < tope - tope / 3 { suyos < (tope / 5).max(1) } else { suyos < 2 };
        if self.total >= tope || !cabe {
            return false;
        }
        self.total += 1;
        *self.por_red.entry(red.to_string()).or_insert(0) += 1;
        true
    }
}

pub(super) struct Externas {
    idas: Mutex<HashMap<String, Ida>>,
    cartas: Mutex<HashMap<String, Carta>>,
    por_origen: Mutex<Limitador<String>>,
    /// Una dirección desde una misma red, y la dirección desde cualquiera: nadie
    /// deja afuera a otra persona pidiendo códigos a su nombre.
    por_correo: Mutex<Limitador<String>>,
    por_correo_total: Mutex<Limitador<String>>,
    /// (día, enviados): el proveedor cobra o corta, y nadie de afuera decide cuánto.
    enviados: Mutex<Enviados>,
}

impl Default for Externas {
    fn default() -> Externas {
        Externas {
            idas: Mutex::default(),
            cartas: Mutex::default(),
            por_origen: Mutex::new(Limitador::new(Cubeta { capacidad: 6.0, por_segundo: 1.0 / 180.0 })),
            por_correo: Mutex::new(Limitador::new(Cubeta { capacidad: 4.0, por_segundo: 1.0 / 1200.0 })),
            por_correo_total: Mutex::new(Limitador::new(Cubeta { capacidad: 12.0, por_segundo: 1.0 / 600.0 })),
            enviados: Mutex::default(),
        }
    }
}

/// De dónde viene la identidad. El nombre arma la tabla y el propósito de la huella.
#[derive(Clone, Copy, PartialEq)]
enum Via {
    Google,
    Correo,
}

impl Via {
    fn clave(self) -> &'static str {
        match self {
            Via::Google => "google",
            Via::Correo => "correo",
        }
    }
}

fn abrir<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn rutas() -> Router<Estado> {
    Router::new()
        .route("/cuenta/google/inicio", post(google_inicio))
        .route("/cuenta/google/vuelta", get(google_vuelta))
        .route("/cuenta/google/fin", post(google_fin))
        .route("/cuenta/correo/inicio", post(correo_inicio))
        .route("/cuenta/correo/fin", post(correo_fin))
}

fn tiene(c: &Connection, cuenta: i64, via: Via) -> rusqlite::Result<bool> {
    c.query_row("SELECT EXISTS(SELECT 1 FROM cuenta_externa WHERE cuenta_id = ?1 AND via = ?2)", params![cuenta, via.clave()], |r| r.get(0))
}

pub(super) fn tiene_google(c: &Connection, cuenta: i64) -> rusqlite::Result<bool> {
    tiene(c, cuenta, Via::Google)
}

pub(super) fn tiene_correo(c: &Connection, cuenta: i64) -> rusqlite::Result<bool> {
    tiene(c, cuenta, Via::Correo)
}

/// Antes de borrar la cuenta: guarda su huella por un tiempo.
pub(super) fn reposar(c: &Connection, cuenta: i64, t: i64) -> rusqlite::Result<()> {
    c.execute(
        "INSERT OR REPLACE INTO externa_reposo(huella, hasta) SELECT huella, ?2 FROM cuenta_externa WHERE cuenta_id = ?1",
        params![cuenta, t + REPOSO_SEG],
    )?;
    Ok(())
}

/// Huella con cada clave vigente (la primera es la activa), para poder rotar.
fn huellas(l: &Llaves, via: Via, valor: &str) -> Vec<String> {
    l.ids()
        .iter()
        .filter_map(|id| {
            let k = l.derivar(id, via.clave())?;
            Some(format!("{id}:{}", hex::encode(crate::identidad::hmac256(&k[..], &[valor.as_bytes()]))))
        })
        .collect()
}

fn buscar(c: &Connection, sql: &str, huellas: &[String]) -> rusqlite::Result<Option<i64>> {
    for h in huellas {
        if let Some(x) = c.query_row(sql, [h], |r| r.get(0)).optional()? {
            return Ok(Some(x));
        }
    }
    Ok(None)
}

fn url(s: &str) -> String {
    s.bytes().fold(String::new(), |mut o, b| {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            o.push(b as char);
        } else {
            o.push_str(&format!("%{b:02X}"));
        }
        o
    })
}

fn http() -> Option<&'static reqwest::Client> {
    static HTTP: std::sync::OnceLock<Option<reqwest::Client>> = std::sync::OnceLock::new();
    HTTP.get_or_init(|| reqwest::Client::builder().timeout(Duration::from_secs(8)).redirect(reqwest::redirect::Policy::none()).build().ok()).as_ref()
}

/// Con la identidad ya comprobada: abre la cuenta que existe, o la crea si llega
/// un apodo. El segundo valor dice si ya se puede olvidar la comprobación.
async fn terminar(e: &Estado, m: &Modulo, ctx: &Contexto, via: Via, hs: Vec<String>, apodo: Option<String>) -> Res<(Response, bool)> {
    let t = ahora();
    let (db, hs2) = (e.db.clone(), hs.clone());
    let hallada = bloq(move || {
        db.con(|c| -> rusqlite::Result<Option<(i64, bool, bool)>> {
            let Some(id) = buscar(c, "SELECT cuenta_id FROM cuenta_externa WHERE huella = ?1", &hs2)? else {
                return Ok(None);
            };
            let totp = c.query_row("SELECT EXISTS(SELECT 1 FROM cuenta_totp WHERE cuenta_id = ?1 AND confirmado = 1)", [id], |r| r.get(0))?;
            Ok(Some((id, totp, !roles::roles_de(c, id, t)?.is_empty())))
        })
    })
    .await??;
    if let Some((id, totp, con_cargo)) = hallada {
        if con_cargo {
            return Err(Falla::new(StatusCode::FORBIDDEN, "cargo_con_passkey", "Tu cuenta tiene un cargo: entra con tu passkey."));
        }
        if totp {
            let desafio = m.nuevo_desafio(Desafio { cuenta: id, vence: t + DESAFIO_SEG, intentos: 0, dispositivo: ctx.dispositivo, conocido: false }, t);
            return Ok((Json(json!({ "desafio": desafio, "metodos": ["totp"] })).into_response(), true));
        }
        return Ok((abrir_sesion(e, id, via.clave(), false, false, ctx, json!({}), t).await?, true));
    }
    let Some(apodo) = apodo.filter(|u| !u.trim().is_empty()) else {
        return Ok((Json(json!({ "nueva": true })).into_response(), false));
    };
    let (usuario, clave_u) = validar_usuario(&apodo).map_err(|m| Falla::new(StatusCode::UNPROCESSABLE_ENTITY, "usuario", m))?;
    PorOrigen::permitir(&m.limites.crear, &ctx.origen)?;
    let (db, ctx2, u2) = (e.db.clone(), ctx.clone(), usuario.clone());
    let s = bloq(move || {
        db.con(|c| {
            transaccion(c, |c| -> Res<sesion::Nueva> {
                if buscar(c, "SELECT hasta FROM externa_reposo WHERE huella = ?1", &hs)?.is_some_and(|hasta| hasta > t) {
                    return Err(Falla::new(StatusCode::CONFLICT, "reposo", "Con esta identidad se borró una cuenta hace poco. Puedes crear otra 30 días después de borrarla."));
                }
                if c.query_row("SELECT EXISTS(SELECT 1 FROM cuentas WHERE usuario_clave = ?1)", [&clave_u], |r| r.get(0))? {
                    return Err(Falla::new(StatusCode::CONFLICT, "usuario_ocupado", "Ese nombre ya está en uso. Prueba con otro."));
                }
                c.execute(
                    "INSERT INTO cuentas(usuario, usuario_clave, webauthn_id, estado, creada, activada) VALUES (?1, ?2, ?3, 'activa', ?4, ?4)",
                    params![u2, clave_u, &aleatorio::<16>()[..], t],
                )?;
                let id = c.last_insert_rowid();
                c.execute("INSERT INTO cuenta_externa(cuenta_id, via, huella) VALUES (?1, ?2, ?3)", params![id, via.clave(), hs[0]])?;
                let s = sesion::emitir(c, id, Tipo::Completa, via.clave(), false, &ctx2, t)?;
                ligar(c, id, ctx2.dispositivo, t)?;
                sesion::anotar_acceso(c, id, "ok", via.clave(), &ctx2, t)?;
                anotar(c, Some(id), &huella_token(&s.token), "cuenta.creada", Some(id), json!({ "via": via.clave() }), &ctx2, t)?;
                Ok(s)
            })
        })
    })
    .await??;
    Ok((sesion::entregar(&s.token, ctx.canal, StatusCode::CREATED, json!({ "ok": true, "cuenta": { "usuario": usuario, "estado": "activa" } })), true))
}

// ---------- Google ----------

fn cookie_google(h: &HeaderMap) -> Option<String> {
    h.get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .filter_map(|p| p.trim().split_once('='))
        .find(|(k, _)| *k == COOKIE_GOOGLE)
        .map(|(_, v)| hex::encode(sha256(v.as_bytes())))
}

/// Lax (no Strict): tiene que volver cuando Google nos devuelve a la persona.
fn poner_cookie(r: &mut Response, valor: &str, dura: i64) {
    let v = format!("{COOKIE_GOOGLE}={valor}; Path=/; Max-Age={dura}; HttpOnly; Secure; SameSite=Lax");
    r.headers_mut().append(header::SET_COOKIE, v.parse().expect("ascii"));
}

fn sin_google() -> Falla {
    Falla::new(StatusCode::NOT_FOUND, "sin_google", "Este servidor no tiene activada la entrada con Google.")
}

fn vuelta_uri() -> String {
    format!("{}/api/v1/cuenta/google/vuelta", config().origen)
}

async fn google_inicio(Extension(m): Extension<Arc<Modulo>>, ctx: Contexto) -> Res<Response> {
    llaves()?;
    ctx.exigir_origen()?;
    if ctx.canal != Canal::Web {
        return Err(sin_google());
    }
    let g = config().google.as_ref().ok_or_else(sin_google)?;
    PorOrigen::permitir(&m.limites.entrar, &ctx.origen)?;
    let t = ahora();
    let galleta = hex::encode(aleatorio::<32>());
    let ida = Ida {
        estado: hex::encode(aleatorio::<32>()),
        nonce: hex::encode(aleatorio::<32>()),
        verificador: hex::encode(aleatorio::<32>()),
        vence: t + IDA_SEG,
        sub: None,
    };
    let reto = Base64UrlUnpadded::encode_string(&sha256(ida.verificador.as_bytes()));
    let destino = format!(
        "https://accounts.google.com/o/oauth2/v2/auth?response_type=code&scope=openid&prompt=select_account&client_id={}&redirect_uri={}&state={}&nonce={}&code_challenge={reto}&code_challenge_method=S256",
        url(&g.id), url(&vuelta_uri()), ida.estado, ida.nonce
    );
    {
        let mut idas = abrir(&m.externas.idas);
        idas.retain(|_, x| x.vence > t);
        if idas.len() >= MAX_IDAS {
            return Err(Falla::frenado(60));
        }
        idas.insert(hex::encode(sha256(galleta.as_bytes())), ida);
    }
    let mut r = Json(json!({ "url": destino })).into_response();
    poner_cookie(&mut r, &galleta, IDA_SEG);
    Ok(r)
}

#[derive(Deserialize)]
struct Vuelta {
    code: Option<String>,
    state: Option<String>,
}

fn ir_a(hash: &str) -> Response {
    let mut r = StatusCode::SEE_OTHER.into_response();
    r.headers_mut().insert(header::LOCATION, format!("/#{hash}").parse().expect("ascii"));
    r.headers_mut().insert(header::CACHE_CONTROL, axum::http::HeaderValue::from_static("no-store"));
    r
}

async fn google_vuelta(Extension(m): Extension<Arc<Modulo>>, h: HeaderMap, Query(q): Query<Vuelta>) -> Response {
    match canjear(&m, &h, q).await {
        Some(()) => ir_a("google"),
        None => ir_a("google-error"),
    }
}

async fn canjear(m: &Modulo, h: &HeaderMap, q: Vuelta) -> Option<()> {
    let g = config().google.as_ref()?;
    let (k, t) = (cookie_google(h)?, ahora());
    let (codigo, estado) = (q.code?, q.state?);
    // El verificador se saca: cada ida se canjea una sola vez.
    let (verificador, nonce) = {
        let mut idas = abrir(&m.externas.idas);
        let ida = idas.get_mut(&k).filter(|x| x.vence > t && x.sub.is_none())?;
        if ida.verificador.is_empty() || !iguales(ida.estado.as_bytes(), estado.as_bytes()) {
            return None;
        }
        (std::mem::take(&mut ida.verificador), ida.nonce.clone())
    };
    let cuerpo = format!(
        "grant_type=authorization_code&code={}&client_id={}&client_secret={}&redirect_uri={}&code_verifier={verificador}",
        url(&codigo), url(&g.id), url(&g.secreto), url(&vuelta_uri())
    );
    let r = http()?.post(&g.canje).header(header::CONTENT_TYPE, "application/x-www-form-urlencoded").body(cuerpo).send().await.ok()?;
    if !r.status().is_success() {
        tracing::warn!("google rechazó el canje: {}", r.status());
        return None;
    }
    let v: Value = serde_json::from_slice(&r.bytes().await.ok()?).ok()?;
    let sub = leer_id(v["id_token"].as_str()?, &g.id, &nonce, t)?;
    let mut idas = abrir(&m.externas.idas);
    idas.get_mut(&k)?.sub = Some(sub);
    Some(())
}

/// El token llega directo de Google por TLS, así que su firma no hace falta
/// (OpenID Connect Core 3.1.3.7); el resto de las reglas sí se revisa.
fn leer_id(token: &str, cliente: &str, nonce: &str, t: i64) -> Option<String> {
    let datos = Base64UrlUnpadded::decode_vec(token.split('.').nth(1)?).ok()?;
    let v: Value = serde_json::from_slice(&datos).ok()?;
    let emisor = matches!(v["iss"].as_str()?, "https://accounts.google.com" | "accounts.google.com");
    let vale = emisor && v["aud"].as_str()? == cliente && v["exp"].as_i64()? > t && iguales(v["nonce"].as_str()?.as_bytes(), nonce.as_bytes());
    v["sub"].as_str().filter(|s| vale && !s.is_empty() && s.len() <= 255).map(str::to_string)
}

#[derive(Deserialize)]
struct GoogleFin {
    usuario: Option<String>,
}

async fn google_fin(State(e): State<Estado>, Extension(m): Extension<Arc<Modulo>>, ctx: Contexto, h: HeaderMap, Json(b): Json<GoogleFin>) -> Res<Response> {
    let l = llaves()?;
    ctx.exigir_origen()?;
    PorOrigen::permitir(&m.limites.entrar, &ctx.origen)?;
    let t = ahora();
    let vencida = || Falla::new(StatusCode::UNAUTHORIZED, "google_vencido", "Se venció la entrada con Google. Vuelve a intentarlo.");
    let k = cookie_google(&h).ok_or_else(vencida)?;
    let sub = abrir(&m.externas.idas).get(&k).filter(|x| x.vence > t).and_then(|x| x.sub.clone()).ok_or_else(vencida)?;
    let (mut r, lista) = terminar(&e, &m, &ctx, Via::Google, huellas(l, Via::Google, &sub), b.usuario).await?;
    if lista {
        abrir(&m.externas.idas).remove(&k);
        poner_cookie(&mut r, "", 0);
    }
    Ok(r)
}

// ---------- correo ----------

/// Casillas de usar y botar: no sirven para volver a entrar y abaratan las cuentas falsas.
const DESECHABLES: &[&str] = &[
    "10minutemail.com", "dispostable.com", "fakeinbox.com", "getnada.com", "grr.la", "guerrillamail.com", "mailinator.com", "maildrop.cc",
    "mailnesia.com", "moakt.com", "sharklasers.com", "temp-mail.org", "tempmail.com", "throwawaymail.com", "trashmail.com", "yopmail.com",
];

/// (a dónde se manda, forma única). La forma única quita lo que permite tener
/// mil direcciones con una sola casilla: «+algo» y, en Gmail, los puntos.
fn leer_correo(s: &str) -> Option<(String, String)> {
    let s = s.trim();
    let (local, dominio) = s.rsplit_once('@')?;
    let dominio = dominio.to_ascii_lowercase();
    let local_vale = (1..=64).contains(&local.len())
        && local.bytes().all(|b| b.is_ascii_alphanumeric() || b"._+-%'".contains(&b))
        && !local.starts_with('.') && !local.ends_with('.') && !local.contains("..");
    let partes: Vec<&str> = dominio.split('.').collect();
    let dominio_vale = dominio.len() <= 190
        && partes.len() >= 2
        && partes.iter().all(|p| (1..=63).contains(&p.len()) && !p.starts_with('-') && !p.ends_with('-') && p.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'))
        && partes.last()?.bytes().any(|b| b.is_ascii_alphabetic());
    if !local_vale || !dominio_vale {
        return None;
    }
    let base = local.split('+').next().filter(|x| !x.is_empty())?.to_ascii_lowercase();
    let unica = match dominio.as_str() {
        "gmail.com" | "googlemail.com" => format!("{}@gmail.com", base.replace('.', "")),
        _ => format!("{base}@{dominio}"),
    };
    Some((format!("{local}@{dominio}"), unica))
}

fn huella_codigo(pedido: &str, codigo: &str) -> [u8; 32] {
    sha256(format!("{pedido}:{codigo}").as_bytes())
}

#[derive(Deserialize)]
struct CorreoInicio {
    correo: String,
}

async fn correo_inicio(Extension(m): Extension<Arc<Modulo>>, ctx: Contexto, Json(b): Json<CorreoInicio>) -> Res<Json<Value>> {
    let l = llaves()?;
    ctx.exigir_origen()?;
    let cfg = config().correo.as_ref().ok_or_else(|| Falla::new(StatusCode::NOT_FOUND, "sin_correo", "Este servidor no tiene activada la entrada con correo."))?;
    let (para, unica) = leer_correo(&b.correo).ok_or_else(|| Falla::new(StatusCode::UNPROCESSABLE_ENTITY, "correo", "Revisa el correo: parece que le falta algo."))?;
    let dominio = unica.rsplit('@').next().unwrap_or_default();
    if DESECHABLES.iter().any(|d| dominio == *d || dominio.ends_with(&format!(".{d}"))) {
        return Err(Falla::new(StatusCode::UNPROCESSABLE_ENTITY, "correo", "Ese es un correo desechable. Usa uno al que puedas volver a entrar."));
    }
    let hs = huellas(l, Via::Correo, &unica);
    PorOrigen::permitir(&m.externas.por_origen, &ctx.origen)?;
    PorOrigen::permitir(&m.externas.por_correo, &format!("{} {}", ctx.origen, hs[0])).map_err(|_| Falla::frenado(1200))?;
    PorOrigen::permitir(&m.externas.por_correo_total, &hs[0]).map_err(|_| Falla::frenado(600))?;
    let t = ahora();
    let pedido = hex::encode(aleatorio::<32>());
    let codigo = format!("{:06}", rand::random_range(0..1_000_000u32));
    {
        let mut cartas = abrir(&m.externas.cartas);
        cartas.retain(|_, x| x.vence > t);
        if cartas.len() >= MAX_IDAS {
            return Err(Falla::frenado(60));
        }
        cartas.insert(hex::encode(sha256(pedido.as_bytes())), Carta { huellas: hs, codigo: huella_codigo(&pedido, &codigo), vence: t + CODIGO_SEG, intentos: 0, probado: false });
    }
    {
        if !abrir(&m.externas.enviados).gastar(t / 86_400, &ctx.origen, cfg.tope_diario) {
            tracing::error!("sin cupo de correos por hoy (tope {})", cfg.tope_diario);
            abrir(&m.externas.cartas).remove(&hex::encode(sha256(pedido.as_bytes())));
            return Err(Falla::new(StatusCode::SERVICE_UNAVAILABLE, "correo_tope", "Hoy ya mandamos todos los correos que podíamos. Entra con Google o intenta mañana."));
        }
    }
    if !mandar(cfg, &para, &codigo).await {
        abrir(&m.externas.cartas).remove(&hex::encode(sha256(pedido.as_bytes())));
        return Err(Falla::new(StatusCode::BAD_GATEWAY, "correo_caido", "No pudimos mandar el correo. Intenta de nuevo en un rato."));
    }
    Ok(Json(json!({ "pedido": pedido, "vence": t + CODIGO_SEG })))
}

/// Un POST con JSON {from, to, subject, text, html}: el formato de Resend.
/// Nunca escribe la dirección en el registro.
async fn mandar(cfg: &crate::identidad::config::Correo, para: &str, codigo: &str) -> bool {
    let texto = format!(
        "Tu código para entrar a SOSpechoso es {codigo}\n\nEscríbelo en la pantalla donde lo pediste. Dura 10 minutos y sirve una sola vez.\n\nNo se lo des a nadie: nadie de SOSpechoso te lo va a pedir.\n\n¿No lo pediste? No hagas nada: sin el código nadie entra.\n\nSOSpechoso no guarda tu dirección de correo. Software libre mantenido por la comunidad, hecho en Chile por Vigoris Tech."
    );
    let html = include_str!("carta.html").replace("{{codigo}}", codigo);
    let mut cuerpo = json!({
        "from": cfg.de, "to": [para], "subject": format!("{codigo} es tu código de SOSpechoso"), "text": texto, "html": html,
        // Es un aviso automático, y cada código va en su propia conversación.
        "headers": { "Auto-Submitted": "auto-generated", "X-Entity-Ref-ID": hex::encode(aleatorio::<8>()) },
    });
    if let Some(r) = &cfg.responder {
        cuerpo["reply_to"] = json!(r);
    }
    let Some(http) = http() else { return false };
    let r = http
        .post(&cfg.api)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::AUTHORIZATION, format!("Bearer {}", *cfg.clave))
        .body(cuerpo.to_string())
        .send()
        .await;
    match r {
        Ok(r) if r.status().is_success() => true,
        Ok(r) => {
            tracing::error!("el proveedor de correo respondió {}", r.status());
            false
        }
        Err(_) => {
            tracing::error!("no se pudo hablar con el proveedor de correo");
            false
        }
    }
}

#[derive(Deserialize)]
struct CorreoFin {
    pedido: String,
    codigo: String,
    usuario: Option<String>,
}

async fn correo_fin(State(e): State<Estado>, Extension(m): Extension<Arc<Modulo>>, ctx: Contexto, Json(b): Json<CorreoFin>) -> Res<Response> {
    llaves()?;
    ctx.exigir_origen()?;
    PorOrigen::permitir(&m.limites.entrar, &ctx.origen)?;
    let t = ahora();
    let k = hex::encode(sha256(b.pedido.as_bytes()));
    let codigo: String = b.codigo.chars().filter(|c| !c.is_whitespace()).collect();
    let hs = {
        let mut cartas = abrir(&m.externas.cartas);
        let vencido = || Falla::new(StatusCode::UNAUTHORIZED, "correo_vencido", "Ese código ya no sirve. Pide uno nuevo.");
        let carta = cartas.get_mut(&k).filter(|x| x.vence > t).ok_or_else(vencido)?;
        if !iguales(&huella_codigo(&b.pedido, &codigo), &carta.codigo) {
            carta.intentos += 1;
            if carta.intentos >= CODIGO_INTENTOS {
                cartas.remove(&k);
                return Err(vencido());
            }
            return Err(Falla::new(StatusCode::UNAUTHORIZED, "correo_codigo", "El código no calza. Revisa el último correo que te mandamos."));
        }
        // Con el código bueno queda tiempo para elegir apodo, una sola vez.
        if !carta.probado {
            carta.probado = true;
            carta.vence = t + CODIGO_SEG;
        }
        carta.huellas.clone()
    };
    let (r, lista) = terminar(&e, &m, &ctx, Via::Correo, hs, b.usuario).await?;
    if lista {
        abrir(&m.externas.cartas).remove(&k);
    }
    Ok(r)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn el_token_de_google_se_revisa_entero() {
        let arma = |v: Value| format!("x.{}.y", Base64UrlUnpadded::encode_string(v.to_string().as_bytes()));
        let bueno = json!({ "iss": "https://accounts.google.com", "aud": "yo", "exp": 200, "nonce": "n", "sub": "123" });
        assert_eq!(leer_id(&arma(bueno.clone()), "yo", "n", 100).as_deref(), Some("123"));
        for (k, malo) in [("iss", json!("https://otro.cl")), ("aud", json!("otro")), ("exp", json!(99)), ("nonce", json!("m")), ("sub", json!(""))] {
            let mut v = bueno.clone();
            v[k] = malo;
            assert_eq!(leer_id(&arma(v), "yo", "n", 100), None, "{k}");
        }
        assert_eq!(leer_id("basura", "yo", "n", 100), None);
    }

    #[test]
    fn una_casilla_es_una_sola_cuenta() {
        let unica = |s: &str| leer_correo(s).map(|x| x.1);
        for s in ["vecina.uno@gmail.com", "VecinaUno@Gmail.com", " vecinauno+sosp@googlemail.com "] {
            assert_eq!(unica(s).as_deref(), Some("vecinauno@gmail.com"), "{s}");
        }
        assert_eq!(unica("ana.b+x@correo.cl").as_deref(), Some("ana.b@correo.cl"));
        assert_eq!(leer_correo("Ana.B+x@Correo.CL").unwrap().0, "Ana.B+x@correo.cl");
        for malo in ["", "ana", "ana@", "@correo.cl", "ana@correo", "ana @correo.cl", "a\r\nBcc: x@y.cl", "ana@-x.cl", "a..b@x.cl", "+x@y.cl", "ana@1.2.3.4", "a,b@x.cl", "ana@x.cl,otro@y.cl"] {
            assert_eq!(leer_correo(malo), None, "{malo:?}");
        }
    }
}
