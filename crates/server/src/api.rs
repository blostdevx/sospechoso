//! API JSON v1.

use crate::db::{CELDA_M, ErrorVoto, Fila, NuevoAviso};
use crate::defensa;
use crate::estado::{Estado, ahora, ahora_f};
use crate::identidad::sesion::IpLimite;
use axum::extract::{FromRequestParts, Path, Query, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::Stream;
use serde::{Deserialize, Serialize};
use sospechoso_core::emergencia::{self, Numero};
use sospechoso_core::geo::Punto;
use sospechoso_core::incidente::{Estado as EstadoInc, Voto};
use sospechoso_core::juego::{self, Nivel};
use sospechoso_core::moderacion::{self, Veredicto};
use sospechoso_core::resumen::{self, Resumen};
use sospechoso_core::{Categoria, Familia};
use std::collections::{HashMap, HashSet};
use std::convert::Infallible;
use tokio_stream::StreamExt;
use tokio_stream::wrappers::BroadcastStream;

pub fn rutas() -> Router<Estado> {
    Router::new()
        .route("/salud", get(salud))
        .route("/categorias", get(categorias))
        .route("/dispositivos", post(alta))
        .route("/dispositivos/yo", axum::routing::delete(baja))
        .route("/revisar", post(revisar))
        .route("/ordenar", post(ordenar))
        .route("/reportes", post(reportar))
        .route("/cerca", get(cerca))
        .route("/incidentes/{id}", get(ver))
        .route("/incidentes/{id}/votos", post(votar))
        .route("/resumen", get(resumen_semanal))
        .route("/perfil", get(perfil))
        .route("/eventos", get(eventos))
        .merge(crate::denuncias::rutas())
}

// ---------- errores ----------

#[derive(Debug)]
pub struct ErrorApi {
    estado: StatusCode,
    mensaje: String,
    detalle: Option<serde_json::Value>,
}

impl ErrorApi {
    pub fn new(estado: StatusCode, mensaje: impl Into<String>) -> Self {
        ErrorApi { estado, mensaje: mensaje.into(), detalle: None }
    }

    pub fn con_detalle(estado: StatusCode, mensaje: impl Into<String>, detalle: serde_json::Value) -> Self {
        ErrorApi { estado, mensaje: mensaje.into(), detalle: Some(detalle) }
    }
}

impl IntoResponse for ErrorApi {
    fn into_response(self) -> Response {
        let cuerpo = serde_json::json!({ "error": self.mensaje, "detalle": self.detalle });
        (self.estado, Json(cuerpo)).into_response()
    }
}

impl From<rusqlite::Error> for ErrorApi {
    fn from(e: rusqlite::Error) -> Self {
        tracing::error!("db: {e}");
        ErrorApi::new(StatusCode::INTERNAL_SERVER_ERROR, "Error interno, intenta de nuevo")
    }
}

pub async fn bloqueante<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Result<T, ErrorApi> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|_| ErrorApi::new(StatusCode::INTERNAL_SERVER_ERROR, "Error interno"))
}

pub fn limitar<K: Eq + std::hash::Hash>(l: &std::sync::Mutex<sospechoso_core::limitador::Limitador<K>>, clave: K) -> Result<(), ErrorApi> {
    let permitido = l.lock().unwrap_or_else(|e| e.into_inner()).permitir(clave, ahora_f());
    if permitido {
        Ok(())
    } else {
        Err(ErrorApi::new(StatusCode::TOO_MANY_REQUESTS, "Vas muy rápido. Espera un poco."))
    }
}

// ---------- identidad anónima ----------

/// Dispositivo autenticado por un token aleatorio (sin correo, sin teléfono).
pub struct Dispositivo(pub i64);

impl FromRequestParts<Estado> for Dispositivo {
    type Rejection = ErrorApi;

    async fn from_request_parts(parts: &mut Parts, estado: &Estado) -> Result<Self, Self::Rejection> {
        let token = parts
            .headers
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .map(str::to_string)
            .ok_or_else(|| ErrorApi::new(StatusCode::UNAUTHORIZED, "Falta el token del dispositivo"))?;
        let db = estado.db.clone();
        match bloqueante(move || db.dispositivo(&token)).await?? {
            Some(id) => Ok(Dispositivo(id)),
            None => Err(ErrorApi::new(StatusCode::UNAUTHORIZED, "Token inválido")),
        }
    }
}

impl axum::extract::OptionalFromRequestParts<Estado> for Dispositivo {
    type Rejection = ErrorApi;

    async fn from_request_parts(parts: &mut Parts, estado: &Estado) -> Result<Option<Self>, Self::Rejection> {
        if parts.headers.contains_key(header::AUTHORIZATION) {
            Ok(<Dispositivo as FromRequestParts<Estado>>::from_request_parts(parts, estado).await.ok())
        } else {
            Ok(None)
        }
    }
}

// ---------- vista pública de un incidente ----------

#[derive(Debug, Clone, Serialize)]
pub struct IncidentePublico {
    pub id: i64,
    pub categoria: Categoria,
    pub nombre: &'static str,
    pub urgente: bool,
    pub lat: f64,
    pub lon: f64,
    pub texto: String,
    pub estado: EstadoInc,
    pub etiqueta: &'static str,
    pub confianza: f64,
    pub reporteros: u32,
    pub confirmaciones: u32,
    pub desmentidos: u32,
    pub creado: i64,
    pub actualizado: i64,
    pub rumor: bool,
    pub consejo: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub distancia_m: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rumbo: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mi_voto: Option<Voto>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub mio: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct EventoVivo {
    pub tipo: &'static str,
    /// Si corresponde notificar (urgente y no es posible rumor).
    pub aviso: bool,
    pub incidente: IncidentePublico,
}

fn consejo(c: Categoria) -> &'static str {
    match c.familia() {
        Familia::Delito => "No te acerques ni enfrentes a nadie. Mira desde un lugar seguro y, si hay peligro, llama al 133.",
        Familia::Emergencia => "Deja libre el paso a Bomberos y SAMU. No grabes a personas heridas.",
        Familia::Convivencia => "Conversar con la junta de vecinos suele funcionar mejor que discutir.",
        Familia::Mascotas => "Si la ves, avisa aquí y no la persigas: se asusta y arranca.",
        Familia::Barrio => "Mientras más vecinos confirmen, más peso tiene ante el municipio.",
    }
}

pub fn publico(f: &Fila, ahora: i64, desde: Option<&Punto>) -> IncidentePublico {
    let estado = f.inc.estado(ahora);
    let rumor_vivo = f.rumor && f.inc.confirmaciones < 2;
    IncidentePublico {
        id: f.inc.id,
        categoria: f.inc.categoria,
        nombre: f.inc.categoria.nombre(),
        urgente: f.inc.categoria.es_urgente(),
        lat: (f.inc.centro.lat * 1e5).round() / 1e5,
        lon: (f.inc.centro.lon * 1e5).round() / 1e5,
        texto: f.texto.clone(),
        estado,
        etiqueta: if rumor_vivo && estado.activo() { "Sin confirmar · posible rumor" } else { estado.etiqueta() },
        confianza: (f.inc.confianza() * 100.0).round() / 100.0,
        reporteros: f.inc.reporteros,
        confirmaciones: f.inc.confirmaciones,
        desmentidos: f.inc.desmentidos,
        creado: f.inc.creado,
        actualizado: f.inc.actualizado,
        rumor: rumor_vivo,
        consejo: consejo(f.inc.categoria),
        distancia_m: desde.map(|p| p.distancia_m(&f.inc.centro).round() as u32),
        rumbo: desde.map(|p| p.rumbo_grados(&f.inc.centro).round() as u16 % 360),
        mi_voto: None,
        mio: false,
    }
}

// ---------- rutas ----------

async fn salud(State(e): State<Estado>) -> Json<serde_json::Value> {
    Json(serde_json::json!({ "ok": true, "version": env!("CARGO_PKG_VERSION"), "ia": e.asistente.motor() }))
}

#[derive(Serialize)]
struct CategoriaInfo {
    clave: &'static str,
    nombre: &'static str,
    familia: Familia,
    urgente: bool,
    avisa_al_instante: bool,
    numeros: Vec<Numero>,
}

async fn categorias() -> Json<Vec<CategoriaInfo>> {
    Json(
        Categoria::TODAS
            .into_iter()
            .map(|c| CategoriaInfo {
                clave: c.clave(),
                nombre: c.nombre(),
                familia: c.familia(),
                urgente: c.es_urgente(),
                avisa_al_instante: c.avisa_al_instante(),
                numeros: emergencia::numeros_para(c),
            })
            .collect(),
    )
}

/// Respuesta al reto que entrega un 428 (defensa.rs). Lo normal es que no haga falta.
#[derive(Deserialize)]
struct PruebaDeTrabajo {
    reto: String,
    solucion: String,
}

async fn alta(State(e): State<Estado>, IpLimite(ip): IpLimite, cuerpo: axum::body::Bytes) -> Result<(StatusCode, Json<serde_json::Value>), ErrorApi> {
    let prueba: Option<PruebaDeTrabajo> = serde_json::from_slice(&cuerpo).ok();
    let holgado = ip.is_none_or(|ip| limitar(&e.limites.altas, ip).is_ok());
    e.defensa.alta(ip, holgado, prueba.as_ref().map(|p| (p.reto.as_str(), p.solucion.as_str())))?;
    let db = e.db.clone();
    let token = bloqueante(move || db.crear_dispositivo(ahora())).await??;
    Ok((StatusCode::CREATED, Json(serde_json::json!({ "token": token }))))
}

async fn baja(State(e): State<Estado>, IpLimite(ip): IpLimite, Dispositivo(d): Dispositivo) -> Result<StatusCode, ErrorApi> {
    if let Some(ip) = ip {
        limitar(&e.limites.bajas, ip)?;
    }
    let db = e.db.clone();
    bloqueante(move || db.borrar_dispositivo(d)).await??;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct TextoCategoria {
    texto: String,
    categoria: String,
}

fn categoria(clave: &str) -> Result<Categoria, ErrorApi> {
    Categoria::desde_clave(clave).ok_or_else(|| ErrorApi::new(StatusCode::BAD_REQUEST, "Categoría desconocida"))
}

async fn revisar(Json(b): Json<TextoCategoria>) -> Result<Json<Veredicto>, ErrorApi> {
    Ok(Json(moderacion::revisar(&b.texto, categoria(&b.categoria)?)))
}

#[derive(Deserialize)]
struct Ordenar {
    texto: String,
    categoria: Option<String>,
}

async fn ordenar(State(e): State<Estado>, Dispositivo(d): Dispositivo, IpLimite(ip): IpLimite, Json(b): Json<Ordenar>) -> Result<Json<sospechoso_ai::Ordenado>, ErrorApi> {
    limitar(&e.limites.ordenar, d)?;
    if b.texto.trim().is_empty() || b.texto.chars().count() > 1000 {
        return Err(ErrorApi::new(StatusCode::BAD_REQUEST, "Texto vacío o muy largo"));
    }
    let sugerida = b.categoria.as_deref().map(categoria).transpose()?;
    // Sin cupo del día (o de la red), ordenan las reglas locales: nadie se queda sin servicio.
    let con_ia = e.asistente.motor() == "reglas" || e.defensa.gastar_ia(ip);
    let asistente = if con_ia { &*e.asistente } else { &sospechoso_ai::Asistente::Reglas };
    Ok(Json(asistente.ordenar(&b.texto, sugerida).await))
}

#[derive(Deserialize)]
struct NuevoReporte {
    categoria: String,
    texto: String,
    lat: f64,
    lon: f64,
    unir_a: Option<i64>,
    /// La app no pudo leer el GPS y el punto se marcó a mano.
    #[serde(default)]
    sin_gps: bool,
}

#[derive(Serialize)]
struct Reportado {
    incidente: IncidentePublico,
    nuevo: bool,
    numeros: Vec<Numero>,
    veredicto: Veredicto,
}

/// `motivo`: `usado`, `red` o `lugar`. La app lo explica con estas mismas palabras.
fn cuenta_requerida(motivo: &str, mensaje: &str) -> ErrorApi {
    ErrorApi::con_detalle(StatusCode::FORBIDDEN, mensaje, serde_json::json!({ "codigo": "cuenta_requerida", "motivo": motivo }))
}

fn es_app(h: &HeaderMap) -> bool {
    h.get(crate::identidad::sesion::CABECERA_CLIENTE).and_then(|v| v.to_str().ok()) == Some("app")
}

async fn reportar(State(e): State<Estado>, Dispositivo(d): Dispositivo, IpLimite(ip): IpLimite, cabeceras: HeaderMap, Json(b): Json<NuevoReporte>) -> Result<(StatusCode, Json<Reportado>), ErrorApi> {
    let cat = categoria(&b.categoria)?;
    let punto = Punto::new(b.lat, b.lon).ok_or_else(|| ErrorApi::new(StatusCode::BAD_REQUEST, "Ubicación inválida"))?;
    let veredicto = moderacion::revisar(&b.texto, cat);
    if !veredicto.permitido {
        crate::modulos::operador::frenado(&e.db, &veredicto).await;
        return Err(ErrorApi {
            estado: StatusCode::UNPROCESSABLE_ENTITY,
            mensaje: "Hay que ajustar el texto antes de publicar".into(),
            detalle: serde_json::to_value(&veredicto).ok(),
        });
    }
    let db = e.db.clone();
    let cuenta = bloqueante(move || db.con(|c| crate::identidad::cuenta_de_dispositivo(c, d))).await??;
    // Con cuenta, el tope es de la cuenta: usar varios teléfonos no lo multiplica.
    limitar(&e.limites.reportes, cuenta.map_or(d, |c| -c))?;
    let sin_cuenta = cuenta.is_none() && defensa::cuentas_para(es_app(&cabeceras));
    let publico_punto = punto.difuminar(CELDA_M);
    let rumor = veredicto.es_rumor();
    let texto = veredicto.texto_publico.clone();
    let t = ahora();
    let mut callado = false;
    if sin_cuenta {
        if b.sin_gps {
            return Err(cuenta_requerida("lugar", "Sin GPS no podemos saber si estás cerca. Crea una cuenta gratis para marcar el lugar a mano."));
        }
        let db = e.db.clone();
        if !bloqueante(move || db.gastar_aviso_sin_cuenta(d)).await?? {
            // ¿Es el mismo de antes, que llegó pero cuya respuesta se perdió?
            let (db, igual) = (e.db.clone(), texto.clone());
            if let Some(fila) = bloqueante(move || db.repetido(d, cat, &publico_punto, &igual, t - 24 * 3600)).await?? {
                let mut inc = publico(&fila, t, None);
                inc.mio = true;
                return Ok((StatusCode::OK, Json(Reportado { incidente: inc, nuevo: false, numeros: emergencia::numeros_para(cat), veredicto })));
            }
            return Err(cuenta_requerida("usado", "Ya usaste tu aviso sin cuenta. Crea una gratis para seguir avisando."));
        }
        match e.defensa.sin_cuenta(ip, cat.avisa_al_instante()) {
            defensa::Cupo::Libre => {}
            defensa::Cupo::Callado => callado = true,
            defensa::Cupo::Lleno => {
                let db = e.db.clone();
                bloqueante(move || db.devolver_aviso_sin_cuenta(d)).await??;
                return Err(cuenta_requerida("red", "Desde tu conexión ya se publicaron varios avisos sin cuenta. Crea una gratis para avisar."));
            }
        }
    }
    let db = e.db.clone();
    let (defensa, red) = (e.defensa.clone(), e.defensa.red(ip));
    // Si publica una cuenta oficial, el aviso queda con su nombre y confirmado (modulos/operador.rs).
    let hecho = bloqueante(move || {
        // El aviso se publica siempre; esto decide si además suena. Lo que no es
        // urgente, de un recién llegado, espera a otro vecino.
        let (nuevo_vecino, salto) = db.con(|c| -> rusqlite::Result<_> {
            Ok((defensa::recien_llegado(c, d, t)?, defensa::salto_imposible(c, d, &publico_punto, t)?))
        })?;
        let retenido = if cat.avisa_al_instante() {
            defensa.retener(&defensa::Contexto { nuevo_vecino, salto, punto: &publico_punto, ip, texto: &texto }) || callado
        } else {
            nuevo_vecino
        };
        let datos = NuevoAviso { categoria: cat, punto: publico_punto, texto: &texto, rumor, unir_a: b.unir_a, retenido, red };
        let (f, n) = db.publicar(d, &datos, t)?;
        // Ya está publicado: si falla lo que sigue, el aviso no se pierde ni se cobra dos veces.
        Ok::<_, rusqlite::Error>(crate::modulos::operador::tras_reportar(&db, d, f.clone(), n, t).unwrap_or((f, n)))
    })
    .await
    .and_then(|r| r.map_err(ErrorApi::from));
    if hecho.is_err() && sin_cuenta {
        let db = e.db.clone();
        let _ = bloqueante(move || db.devolver_aviso_sin_cuenta(d)).await;
    }
    let (fila, nuevo) = hecho?;
    let mut inc = publico(&fila, t, None);
    inc.mio = true;
    let _ = e.eventos.send(EventoVivo {
        tipo: if nuevo { "nuevo" } else { "actualizado" },
        aviso: (nuevo || fila.liberado) && cat.avisa_al_instante() && !inc.rumor && !fila.retenido,
        incidente: inc.clone(),
    });
    Ok((StatusCode::CREATED, Json(Reportado { incidente: inc, nuevo, numeros: emergencia::numeros_para(cat), veredicto })))
}

#[derive(Deserialize)]
struct Zona {
    lat: f64,
    lon: f64,
    radio: Option<f64>,
}

impl Zona {
    fn punto(&self) -> Result<(Punto, f64), ErrorApi> {
        let p = Punto::new(self.lat, self.lon).ok_or_else(|| ErrorApi::new(StatusCode::BAD_REQUEST, "Ubicación inválida"))?;
        Ok((p, self.radio.unwrap_or(1500.0).clamp(100.0, 5000.0)))
    }
}

#[derive(Serialize)]
struct Cerca {
    ahora: i64,
    /// Con la fuente oficial y la gestión municipal (modulos/operador.rs).
    incidentes: Vec<crate::modulos::operador::Anotado>,
    /// Cortes y trabajos anunciados por cuentas oficiales.
    programados: Vec<serde_json::Value>,
}

async fn cerca(State(e): State<Estado>, quien: Option<Dispositivo>, Query(z): Query<Zona>) -> Result<Json<Cerca>, ErrorApi> {
    let (punto, radio) = z.punto()?;
    let t = ahora();
    let db = e.db.clone();
    let quien = quien.map(|d| d.0);
    let (filas, votos, mios, ocultos) = bloqueante(move || -> rusqlite::Result<_> {
        let filas = db.cerca(&punto, radio, t - 31 * 24 * 3600)?;
        let (votos, mios, ocultos) = match quien {
            Some(d) => {
                let (votos, mios) = db.mios(d)?;
                (votos, mios, db.ocultos(d)?)
            }
            None => (HashMap::new(), HashSet::new(), HashSet::new()),
        };
        Ok((filas, votos, mios, ocultos))
    })
    .await??;
    let mut lista: Vec<IncidentePublico> = filas
        .iter()
        // Con token se omiten los avisos publicados solo por quienes bloqueaste.
        .filter(|f| !ocultos.contains(&f.inc.id))
        .map(|f| {
            let mut p = publico(f, t, Some(&punto));
            p.mi_voto = votos.get(&f.inc.id).copied();
            p.mio = mios.contains(&f.inc.id);
            p
        })
        .filter(|p| p.estado.activo() || t - p.actualizado < 24 * 3600)
        .collect();
    lista.sort_by_key(|p| (!p.estado.activo(), !(p.urgente && p.estado.activo()), -p.actualizado));
    let db = e.db.clone();
    let (incidentes, programados) = bloqueante(move || crate::modulos::operador::anotar(&db, lista, &punto, radio, t)).await??;
    Ok(Json(Cerca { ahora: t, incidentes, programados }))
}

async fn ver(State(e): State<Estado>, Path(id): Path<i64>) -> Result<Json<IncidentePublico>, ErrorApi> {
    let db = e.db.clone();
    let fila = bloqueante(move || db.incidente(id))
        .await??
        .filter(|f| !f.revision)
        .ok_or_else(|| ErrorApi::new(StatusCode::NOT_FOUND, "No existe"))?;
    Ok(Json(publico(&fila, ahora(), None)))
}

#[derive(Deserialize)]
struct NuevoVoto {
    voto: Voto,
    /// Ubicación redondeada: sirve para saber si estás cerca. No se guarda.
    lat: Option<f64>,
    lon: Option<f64>,
}

async fn votar(State(e): State<Estado>, Dispositivo(d): Dispositivo, IpLimite(ip): IpLimite, Path(id): Path<i64>, Json(b): Json<NuevoVoto>) -> Result<Json<IncidentePublico>, ErrorApi> {
    limitar(&e.limites.votos, d)?;
    let db = e.db.clone();
    let t = ahora();
    let desde = b.lat.zip(b.lon).and_then(|(lat, lon)| Punto::new(lat, lon));
    let red = e.defensa.red(ip);
    let (fila, liberado) = bloqueante(move || db.votar(d, id, b.voto, desde, &red, t)).await?.map_err(|err| match err {
        ErrorVoto::NoExiste => ErrorApi::new(StatusCode::NOT_FOUND, "Este aviso no existe"),
        ErrorVoto::Propio => ErrorApi::new(StatusCode::CONFLICT, "Ya lo reportaste tú: espera que otros vecinos confirmen"),
        ErrorVoto::Cerrado => ErrorApi::new(StatusCode::CONFLICT, "Este aviso ya se cerró"),
        ErrorVoto::Db(e) => e.into(),
    })?;
    let mut inc = publico(&fila, t, None);
    inc.mi_voto = Some(b.voto);
    // Un aviso retenido suena recién cuando otro vecino lo confirma.
    let aviso = liberado && t - inc.creado <= 2 * 3600 && inc.estado.activo() && inc.categoria.avisa_al_instante() && !inc.rumor;
    let _ = e.eventos.send(EventoVivo { tipo: "actualizado", aviso, incidente: inc.clone() });
    Ok(Json(inc))
}

#[derive(Serialize)]
struct Linea {
    familia: Familia,
    semana: u32,
    /// Promedio semanal de las 4 semanas previas (None sin historia).
    normal: Option<f64>,
}

#[derive(Serialize)]
struct ResumenConLineas {
    #[serde(flatten)]
    resumen: Resumen,
    lineas: Vec<Linea>,
}

const FAMILIAS: [Familia; 5] = [Familia::Delito, Familia::Emergencia, Familia::Convivencia, Familia::Mascotas, Familia::Barrio];

async fn resumen_semanal(State(e): State<Estado>, Query(z): Query<Zona>) -> Result<Json<ResumenConLineas>, ErrorApi> {
    let (punto, _) = z.punto()?;
    let db = e.db.clone();
    let t = ahora();
    let (semana, previas, previas_cat) = bloqueante(move || db.semanas(&punto, t)).await??;
    let hay_historia = !previas.is_empty();
    let lineas = FAMILIAS
        .into_iter()
        .map(|f| Linea {
            familia: f,
            semana: semana.iter().filter(|(c, s)| c.familia() == f && *s != EstadoInc::Descartado).count() as u32,
            normal: hay_historia.then(|| previas_cat.iter().filter(|c| c.familia() == f).count() as f64 / 4.0),
        })
        .collect();
    Ok(Json(ResumenConLineas { resumen: resumen::resumir(&semana, &previas), lineas }))
}

#[derive(Serialize)]
struct LogroInfo {
    nombre: &'static str,
    descripcion: &'static str,
}

#[derive(Serialize)]
struct Perfil {
    /// Los puntos se juntan siempre; el nivel solo pesa con una cuenta.
    con_cuenta: bool,
    cuentas_disponibles: bool,
    /// Sin cuenta: ¿ya usó su único aviso?
    aviso_usado: bool,
    /// Cuánto suma hoy su palabra. `None`: cuenta junto a los demás sin peso propio.
    peso: Option<f64>,
    puntos: i64,
    nivel: &'static str,
    siguiente_nivel_en: Option<i64>,
    reputacion: f64,
    logros: Vec<LogroInfo>,
    historial: juego::Historial,
}

async fn perfil(State(e): State<Estado>, Dispositivo(d): Dispositivo, cabeceras: HeaderMap) -> Result<Json<Perfil>, ErrorApi> {
    let db = e.db.clone();
    let t = ahora();
    let (q, peso, usado) = bloqueante(move || {
        db.con(|c| -> rusqlite::Result<_> {
            let peso = if defensa::recien_llegado(c, d, t)? { None } else { Some(defensa::peso(c, d, t)?) };
            let usado: bool = c.query_row("SELECT avisos > 0 FROM dispositivos WHERE id = ?1", [d], |r| r.get(0))?;
            Ok((defensa::quien(c, d)?, peso, usado))
        })
    })
    .await??;
    let (con_cuenta, puntos, historial) = (q.cuenta.is_some(), q.puntos, q.historial);
    let nivel = Nivel::desde_puntos(puntos);
    let siguiente = [30, 100, 250, 600].into_iter().find(|u| *u > puntos);
    Ok(Json(Perfil {
        con_cuenta,
        cuentas_disponibles: defensa::cuentas_para(es_app(&cabeceras)),
        aviso_usado: usado && !con_cuenta,
        peso: peso.map(|p| (p * 10.0).round() / 10.0),
        puntos,
        nivel: nivel.nombre(),
        siguiente_nivel_en: siguiente.map(|u| u - puntos),
        reputacion: (historial.reputacion() * 100.0).round() / 100.0,
        logros: juego::logros(&historial)
            .into_iter()
            .map(|l| LogroInfo { nombre: l.nombre(), descripcion: l.descripcion() })
            .collect(),
        historial,
    }))
}

async fn eventos(State(e): State<Estado>, IpLimite(ip): IpLimite, Query(z): Query<Zona>) -> Result<Sse<impl Stream<Item = Result<Event, Infallible>>>, ErrorApi> {
    let (punto, radio) = z.punto()?;
    let cupo = e.vivas.entrar(ip)?;
    let flujo = BroadcastStream::new(e.eventos.subscribe()).filter_map(move |m| {
        let _cupo = &cupo;
        let mut ev = m.ok()?;
        let d = punto.distancia_m(&Punto { lat: ev.incidente.lat, lon: ev.incidente.lon });
        if d > radio {
            return None;
        }
        ev.incidente.distancia_m = Some(d.round() as u32);
        ev.incidente.rumbo = Some(punto.rumbo_grados(&Punto { lat: ev.incidente.lat, lon: ev.incidente.lon }).round() as u16 % 360);
        ev.incidente.mio = false;
        let datos = serde_json::to_string(&ev).ok()?;
        Some(Ok(Event::default().event(ev.tipo).data(datos)))
    });
    Ok(Sse::new(flujo).keep_alive(KeepAlive::default()))
}
