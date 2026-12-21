//! Feria del barrio: se regala, se necesita, se vende, trueque, objetos
//! perdidos y objetos encontrados. Va aparte de los avisos de seguridad para
//! no meter ruido en las alertas.
//!
//! - Cada texto pasa por el moderador (categoría «otro»), que oculta RUT,
//!   teléfonos, correos y patentes. Aquí además se ocultan números largos
//!   (los de un carnet encontrado, por ejemplo) y se frena lo prohibido:
//!   armas, drogas, medicamentos, animales a la venta (solo adopción),
//!   pirotecnia y cosas de dudosa procedencia, siempre explicando por qué.
//! - La ubicación se guarda en celdas de 100 m y solo se muestra la distancia.
//! - Máximo 3 publicaciones activas por dispositivo; vencen a los 7 días y se
//!   pueden renovar.
//! - «Me interesa» abre una conversación privada entre las dos partes, sin
//!   teléfonos. Se borra cuando la publicación vence, se cierra o se oculta.
//! - Objeto encontrado: quien lo reclama responde una pregunta que solo el
//!   dueño sabe, y quien lo encontró decide si coincide. Hay un solo intento.
//! - Reportes: 3 vecinos distintos ocultan una publicación o un agradecimiento.
//!   Un mensaje privado solo lo ven dos personas, así que se oculta apenas lo
//!   reportan; quien junta reportes de 3 vecinos distintos en sus mensajes queda
//!   en pausa en la feria por 30 días.
//! - Buena onda: agradecimientos cortos, sin nombres, visibles por 30 días.
//! - Nadie ve quién publicó, quién reportó ni a quién bloqueaste. Todo cuelga
//!   de dispositivos(id) con ON DELETE CASCADE: «Borrar mis datos» lo borra.

use crate::api::{Dispositivo, ErrorApi, bloqueante};
use crate::db::{CELDA_M, transaccion};
use crate::estado::{Estado, ahora};
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use sospechoso_core::Categoria;
use sospechoso_core::geo::Punto;
use sospechoso_core::moderacion::{self, Gravedad, Motivo};
use sospechoso_core::texto::{contiene_frase, normalizar};

const DIA: i64 = 24 * 3600;
/// Lo que dura una publicación antes de vencer (se puede renovar).
pub const DURACION: i64 = 7 * DIA;
/// Publicaciones activas a la vez por dispositivo.
pub const MAX_ACTIVAS: i64 = 3;
/// Reportes de vecinos distintos que ocultan algo (o pausan a quien escribe).
pub const UMBRAL_REPORTES: i64 = 3;
/// Lo cerrado o vencido se borra del todo pasado este plazo.
const RETENCION: i64 = 30 * DIA;
/// Lo cerrado o vencido sigue en «Mis publicaciones» este tiempo.
const VISIBLE_CERRADA: i64 = 7 * DIA;
const PUBLICACIONES_POR_DIA: i64 = 6;
const MENSAJES_POR_10_MIN: i64 = 20;
const INTERESES_POR_HORA: i64 = 10;
const GRACIAS_POR_DIA: i64 = 3;
const REPORTES_POR_HORA: i64 = 10;
const PRECIO_MAXIMO: i64 = 50_000_000;
const OCULTO: &str = "[dato oculto]";

pub fn rutas() -> Router<Estado> {
    Router::new()
        .route("/feria", get(listar))
        .route("/feria/resumen", get(resumen))
        .route("/feria/revisar", post(revisar))
        .route("/feria/publicaciones", post(publicar))
        .route("/feria/mias", get(mias))
        .route("/feria/publicaciones/{id}/renovar", post(renovar))
        .route("/feria/publicaciones/{id}/cerrar", post(cerrar))
        .route("/feria/publicaciones/{id}/interes", post(interes))
        .route("/feria/publicaciones/{id}/reportes", post(reportar_publicacion))
        .route("/feria/publicaciones/{id}/bloquear", post(bloquear_publicacion))
        .route("/feria/conversaciones", get(conversaciones))
        .route("/feria/conversaciones/{id}", get(ver_conversacion))
        .route("/feria/conversaciones/{id}/mensajes", post(escribir))
        .route("/feria/conversaciones/{id}/verificar", post(verificar))
        .route("/feria/conversaciones/{id}/bloquear", post(bloquear_conversacion))
        .route("/feria/mensajes/{id}/reportes", post(reportar_mensaje))
        .route("/feria/gracias", post(agradecer))
        .route("/feria/gracias/{id}/reportes", post(reportar_gracias))
}

const ESQUEMA: &str = "
CREATE TABLE IF NOT EXISTS feria_publicaciones(
  id INTEGER PRIMARY KEY,
  dispositivo_id INTEGER NOT NULL REFERENCES dispositivos(id) ON DELETE CASCADE,
  tipo TEXT NOT NULL,
  titulo TEXT NOT NULL,
  texto TEXT NOT NULL,
  precio INTEGER,
  pregunta TEXT,
  lat REAL NOT NULL,
  lon REAL NOT NULL,
  creado INTEGER NOT NULL,
  vence INTEGER NOT NULL,
  cerrada INTEGER,
  resultado TEXT,
  oculta INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS feria_pub_geo ON feria_publicaciones(lat, lon);
CREATE INDEX IF NOT EXISTS feria_pub_dispositivo ON feria_publicaciones(dispositivo_id, creado);
CREATE INDEX IF NOT EXISTS feria_pub_vence ON feria_publicaciones(vence);
CREATE TABLE IF NOT EXISTS feria_conversaciones(
  id INTEGER PRIMARY KEY,
  publicacion_id INTEGER NOT NULL REFERENCES feria_publicaciones(id) ON DELETE CASCADE,
  interesado_id INTEGER NOT NULL REFERENCES dispositivos(id) ON DELETE CASCADE,
  creado INTEGER NOT NULL,
  actualizado INTEGER NOT NULL,
  verificacion TEXT NOT NULL DEFAULT 'no_aplica',
  leido_dueno INTEGER NOT NULL DEFAULT 0,
  leido_interesado INTEGER NOT NULL DEFAULT 0,
  UNIQUE(publicacion_id, interesado_id)
);
CREATE INDEX IF NOT EXISTS feria_conv_interesado ON feria_conversaciones(interesado_id, creado);
CREATE TABLE IF NOT EXISTS feria_mensajes(
  id INTEGER PRIMARY KEY,
  conversacion_id INTEGER NOT NULL REFERENCES feria_conversaciones(id) ON DELETE CASCADE,
  autor_id INTEGER NOT NULL REFERENCES dispositivos(id) ON DELETE CASCADE,
  tipo TEXT NOT NULL DEFAULT 'texto',
  texto TEXT NOT NULL,
  creado INTEGER NOT NULL,
  oculto INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS feria_msj_conv ON feria_mensajes(conversacion_id);
CREATE INDEX IF NOT EXISTS feria_msj_autor ON feria_mensajes(autor_id, creado);
CREATE TABLE IF NOT EXISTS feria_reportes(
  tipo TEXT NOT NULL,
  objeto_id INTEGER NOT NULL,
  autor_id INTEGER NOT NULL REFERENCES dispositivos(id) ON DELETE CASCADE,
  reportante_id INTEGER NOT NULL REFERENCES dispositivos(id) ON DELETE CASCADE,
  motivo TEXT NOT NULL,
  creado INTEGER NOT NULL,
  PRIMARY KEY(tipo, objeto_id, reportante_id)
);
CREATE INDEX IF NOT EXISTS feria_rep_autor ON feria_reportes(autor_id, tipo, creado);
CREATE INDEX IF NOT EXISTS feria_rep_reportante ON feria_reportes(reportante_id, creado);
CREATE TABLE IF NOT EXISTS feria_bloqueos(
  bloqueador INTEGER NOT NULL REFERENCES dispositivos(id) ON DELETE CASCADE,
  bloqueado INTEGER NOT NULL REFERENCES dispositivos(id) ON DELETE CASCADE,
  creado INTEGER NOT NULL,
  PRIMARY KEY(bloqueador, bloqueado)
);
CREATE INDEX IF NOT EXISTS feria_bloq_bloqueado ON feria_bloqueos(bloqueado);
CREATE TABLE IF NOT EXISTS feria_gracias(
  id INTEGER PRIMARY KEY,
  dispositivo_id INTEGER NOT NULL REFERENCES dispositivos(id) ON DELETE CASCADE,
  texto TEXT NOT NULL,
  lat REAL NOT NULL,
  lon REAL NOT NULL,
  creado INTEGER NOT NULL,
  oculta INTEGER NOT NULL DEFAULT 0
);
CREATE INDEX IF NOT EXISTS feria_gracias_geo ON feria_gracias(lat, lon);
CREATE INDEX IF NOT EXISTS feria_gracias_dispositivo ON feria_gracias(dispositivo_id, creado);
";

pub fn esquema(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(ESQUEMA)
}

// ---------- tipos ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tipo {
    Regalo,
    Necesito,
    Vendo,
    Trueque,
    Perdido,
    Encontrado,
}

impl Tipo {
    pub const TODOS: [Tipo; 6] = [Tipo::Regalo, Tipo::Necesito, Tipo::Vendo, Tipo::Trueque, Tipo::Perdido, Tipo::Encontrado];

    pub fn clave(self) -> &'static str {
        match self {
            Tipo::Regalo => "regalo",
            Tipo::Necesito => "necesito",
            Tipo::Vendo => "vendo",
            Tipo::Trueque => "trueque",
            Tipo::Perdido => "perdido",
            Tipo::Encontrado => "encontrado",
        }
    }

    pub fn nombre(self) -> &'static str {
        match self {
            Tipo::Regalo => "Se regala",
            Tipo::Necesito => "Se necesita",
            Tipo::Vendo => "Se vende",
            Tipo::Trueque => "Trueque",
            Tipo::Perdido => "Objeto perdido",
            Tipo::Encontrado => "Objeto encontrado",
        }
    }

    pub fn desde(clave: &str) -> Option<Tipo> {
        Tipo::TODOS.into_iter().find(|t| t.clave() == clave)
    }

    /// Ofrece algo a cambio de dinero u otra cosa: ahí no caben animales ni
    /// cosas de dudosa procedencia.
    fn intercambia(self) -> bool {
        matches!(self, Tipo::Vendo | Tipo::Trueque | Tipo::Regalo)
    }
}

// ---------- errores ----------

/// Error de la API o texto que hay que ajustar (422 con el detalle).
pub enum Fallo {
    Api(ErrorApi),
    Revision(Box<Revision>),
}

impl From<ErrorApi> for Fallo {
    fn from(e: ErrorApi) -> Self {
        Fallo::Api(e)
    }
}

impl From<rusqlite::Error> for Fallo {
    fn from(e: rusqlite::Error) -> Self {
        Fallo::Api(e.into())
    }
}

impl IntoResponse for Fallo {
    fn into_response(self) -> Response {
        match self {
            Fallo::Api(e) => e.into_response(),
            Fallo::Revision(r) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(serde_json::json!({ "error": "Hay que ajustar el texto antes de publicar", "detalle": r })),
            )
                .into_response(),
        }
    }
}

fn falla(estado: StatusCode, mensaje: &str) -> Fallo {
    Fallo::Api(ErrorApi::new(estado, mensaje))
}

fn no_existe() -> Fallo {
    falla(StatusCode::NOT_FOUND, "Esta publicación ya no está disponible")
}

type Res<T> = Result<T, Fallo>;

/// Corre en el pool, después de limpiar lo vencido.
async fn en_db<T: Send + 'static>(e: &Estado, f: impl FnOnce(&Connection, i64) -> Res<T> + Send + 'static) -> Res<T> {
    let db = e.db.clone();
    bloqueante(move || {
        db.con(|c| {
            let t = ahora();
            purgar(c, t)?;
            f(c, t)
        })
    })
    .await?
}

/// Borra conversaciones de publicaciones vencidas, cerradas u ocultas, y todo
/// lo que pasó el plazo de retención.
pub fn purgar(c: &Connection, t: i64) -> rusqlite::Result<()> {
    c.execute(
        "DELETE FROM feria_conversaciones WHERE publicacion_id IN
           (SELECT id FROM feria_publicaciones WHERE cerrada IS NOT NULL OR oculta = 1 OR vence <= ?1)",
        [t],
    )?;
    c.execute("DELETE FROM feria_publicaciones WHERE COALESCE(cerrada, vence) < ?1", [t - RETENCION])?;
    c.execute("DELETE FROM feria_gracias WHERE creado < ?1", [t - RETENCION])?;
    c.execute("DELETE FROM feria_reportes WHERE creado < ?1", [t - RETENCION])?;
    Ok(())
}

// ---------- revisión de textos ----------

#[derive(Debug, Clone, Serialize)]
pub struct Pista {
    pub motivo: String,
    pub gravedad: &'static str,
    pub fragmento: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub titulo: Option<&'static str>,
    pub consejo: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Revision {
    pub permitido: bool,
    pub titulo: String,
    pub texto: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pregunta: Option<String>,
    pub hallazgos: Vec<Pista>,
}

fn pista(motivo: &str, bloqueo: bool, fragmento: &str, titulo: Option<&'static str>, consejo: &str) -> Pista {
    Pista {
        motivo: motivo.into(),
        gravedad: if bloqueo { "bloqueo" } else { "sugerencia" },
        fragmento: fragmento.into(),
        titulo,
        consejo: consejo.into(),
    }
}

fn agregar(pistas: &mut Vec<Pista>, p: Pista) {
    if !pistas.iter().any(|q| q.motivo == p.motivo && q.fragmento == p.fragmento) {
        pistas.push(p);
    }
}

/// Moderador del núcleo (sin su regla de largo: aquí cada campo tiene la suya)
/// más el ocultamiento de números largos. Devuelve el texto publicable.
fn moderar(texto: &str, pistas: &mut Vec<Pista>) -> String {
    let texto = texto.trim();
    if texto.is_empty() {
        return String::new();
    }
    let v = moderacion::revisar(texto, Categoria::Otro);
    for h in v.hallazgos {
        if h.motivo == Motivo::Largo {
            continue;
        }
        let motivo = serde_json::to_value(h.motivo).ok().and_then(|m| m.as_str().map(str::to_string)).unwrap_or_default();
        agregar(pistas, pista(&motivo, h.gravedad == Gravedad::Bloqueo, &h.fragmento, None, h.consejo));
    }
    ocultar_numeros(&v.texto_publico, pistas)
}

/// Oculta secuencias de 7 o más dígitos (con puntos, guiones o espacios), como
/// el número de un carnet o de una tarjeta. Respeta los montos con $.
pub fn ocultar_numeros(texto: &str, pistas: &mut Vec<Pista>) -> String {
    let cs: Vec<char> = texto.chars().collect();
    let mut salida = String::with_capacity(texto.len());
    let mut i = 0;
    while i < cs.len() {
        if !cs[i].is_ascii_digit() {
            salida.push(cs[i]);
            i += 1;
            continue;
        }
        let (mut j, mut fin, mut digitos) = (i, i, 0);
        while j < cs.len() && (cs[j].is_ascii_digit() || matches!(cs[j], '.' | '-' | ' ')) {
            if cs[j].is_ascii_digit() {
                digitos += 1;
                fin = j;
            }
            j += 1;
        }
        let monto = salida.trim_end().ends_with('$');
        let tramo: String = cs[i..=fin].iter().collect();
        if digitos >= 7 && !monto {
            // Una letra pegada adelante es parte del número (A012345678).
            let mut previas = salida.chars().rev();
            if previas.next().is_some_and(|c| c.is_ascii_alphabetic()) && previas.next().is_none_or(|c| !c.is_alphanumeric()) {
                salida.pop();
            }
            salida.push_str(OCULTO);
            agregar(pistas, pista("dato_personal", false, &tramo, None,
                "Ocultamos números largos: nunca publiques el número de un carnet, una tarjeta o una cuenta."));
        } else {
            salida.push_str(&tramo);
        }
        i = fin + 1;
    }
    salida
}

struct Regla {
    motivo: &'static str,
    titulo: &'static str,
    frases: &'static [&'static str],
    consejo: &'static str,
}

const ARMAS: Regla = Regla {
    motivo: "prohibido_armas",
    titulo: "Armas y municiones",
    frases: &[
        "arma de fuego", "armas de fuego", "arma blanca", "armas blancas", "un arma", "el arma", "arma hechiza",
        "armas hechizas", "pistola", "pistolas", "revolver", "revolveres", "escopeta", "escopetas", "rifle", "rifles",
        "fusil", "fusiles", "municion", "municiones", "balas", "manopla", "manoplas", "taser", "paralizador",
        "silenciador", "subametralladora", "replica de arma",
    ],
    consejo: "En Chile las armas, sus réplicas y las municiones solo se traspasan con permiso de la autoridad (Ley 17.798). Aquí no se publican.",
};

const DROGAS: Regla = Regla {
    motivo: "prohibido_drogas",
    titulo: "Drogas",
    frases: &[
        "droga", "drogas", "marihuana", "mariguana", "cannabis", "weed", "cogollo", "cogollos", "pasta base", "cocaina",
        "falopa", "tusi", "ketamina", "lsd", "extasis", "mdma", "hongos magicos", "porro", "porros", "thc",
    ],
    consejo: "Vender, regalar o cambiar drogas es delito (Ley 20.000). No se publica.",
};

const MEDICAMENTOS: Regla = Regla {
    motivo: "prohibido_medicamentos",
    titulo: "Medicamentos",
    frases: &[
        "medicamento", "medicamentos", "remedio", "remedios", "farmaco", "farmacos", "pastilla", "pastillas",
        "comprimidos", "antibiotico", "antibioticos", "insulina", "receta retenida", "clonazepam", "ravotril",
        "alprazolam", "zopiclona", "tramadol", "sildenafil", "viagra", "misoprostol", "ozempic", "morfina", "codeina",
        "anticonceptivos",
    ],
    consejo: "Los medicamentos solo se entregan en farmacias: de mano en mano pueden venir vencidos o mal guardados y hacer daño. Si te sobran, llévalos al contenedor de una farmacia.",
};

const PROCEDENCIA: Regla = Regla {
    motivo: "prohibido_procedencia",
    titulo: "Dudosa procedencia",
    frases: &[
        "robado", "robada", "robados", "robadas", "dudosa procedencia", "sin papeles", "reducido", "reducidos",
        "cayo del camion", "imei bloqueado", "celular bloqueado", "bloqueado por robo", "clonada", "clonadas",
        "clonado", "licencia medica", "licencias medicas", "carnet falso", "billetes falsos", "documentos falsos",
        "contrabando",
    ],
    consejo: "Nada que pueda ser robado, falsificado o de contrabando: comprarlo también es delito (receptación). Si algo te parece raro, no lo compres.",
};

const PIROTECNIA: Regla = Regla {
    motivo: "prohibido_pirotecnia",
    titulo: "Fuegos artificiales",
    frases: &["fuegos artificiales", "fuego artificial", "petardo", "petardos", "pirotecnia"],
    consejo: "Los fuegos artificiales están prohibidos para particulares en Chile (Ley 19.680) y causan quemaduras e incendios.",
};

/// Usos legítimos que contienen una palabra de la lista.
const EXCEPCIONES: &[&str] = &[
    "pistola de silicona", "pistola de calor", "pistola de pintura", "pistola para pintar", "pistola de agua",
    "pistolas de agua", "pistola de clavos", "pistola de impacto", "pistola de riego", "pistola de soldar",
    "pistola encoladora", "pistola de juguete", "pastillas de freno", "pastilla de freno", "pastillas para el freno",
    "pastillas de cloro", "pastillas para la piscina", "pastillas de menta", "rifle de juguete",
];

const ANIMALES: &[&str] = &[
    "perro", "perros", "perrito", "perritos", "perrita", "perritas", "cachorro", "cachorros", "cachorrito",
    "cachorritos", "cachorra", "cachorras", "gato", "gatos", "gatito", "gatitos", "gatita", "gatitas", "conejo",
    "conejos", "conejito", "conejitos", "hamster", "hamsters", "cuy", "cuyes", "huron", "hurones", "loro", "loros",
    "cotorra", "cotorras", "canario", "canarios", "pajaro", "pajaros", "aves", "pollito", "pollitos", "gallina",
    "gallinas", "pato", "patos", "tortuga", "tortugas", "pez", "peces", "iguana", "iguanas", "serpiente", "erizo",
    "chinchilla", "chinchillas", "mascota", "mascotas", "camada",
];

/// "cama para perro", "collar de gato": hablan de accesorios, no del animal.
const ACCESORIOS: &[&str] = &[
    "cama", "camas", "collar", "collares", "correa", "correas", "jaula", "jaulas", "comida", "alimento", "arena",
    "plato", "platos", "comedero", "bebedero", "transportador", "transportadora", "casita", "rascador", "juguete",
    "juguetes", "ropa", "acuario", "pecera", "terrario", "peluche", "peluches", "arnes", "pechera", "shampoo",
    "hidraulico", "parche", "polera", "taza", "cojin", "pasee", "pasear", "cuide", "cuidar",
];

const DOCUMENTOS: &[&str] = &[
    "carnet", "cedula", "documento", "documentos", "pasaporte", "licencia", "tarjeta", "tarjetas", "billetera",
    "credencial", "tne",
];

fn sin_excepciones(norm: &str) -> String {
    let mut s = format!(" {norm} ");
    for e in EXCEPCIONES {
        s = s.replace(&format!(" {e} "), " ");
    }
    s.trim().to_string()
}

fn aplicar(regla: &Regla, norm: &str, pistas: &mut Vec<Pista>) {
    if let Some(f) = regla.frases.iter().find(|f| contiene_frase(norm, f)) {
        agregar(pistas, pista(regla.motivo, true, f, Some(regla.titulo), regla.consejo));
    }
}

fn animal_en_venta(norm: &str) -> Option<String> {
    let palabras: Vec<&str> = norm.split(' ').collect();
    for (i, p) in palabras.iter().enumerate() {
        if !ANIMALES.contains(p) {
            continue;
        }
        let accesorio = palabras[i.saturating_sub(3)..i].iter().any(|q| ACCESORIOS.contains(q))
            || palabras.get(i + 1).is_some_and(|q| ACCESORIOS.contains(q));
        if !accesorio {
            return Some((*p).to_string());
        }
    }
    None
}

/// Lo prohibido según el tipo, más los consejos propios de cada uno.
fn prohibidos(tipo: Tipo, texto: &str, pistas: &mut Vec<Pista>) {
    let norm = sin_excepciones(&normalizar(texto));
    for regla in [&ARMAS, &DROGAS, &MEDICAMENTOS, &PIROTECNIA] {
        aplicar(regla, &norm, pistas);
    }
    if tipo.intercambia() {
        aplicar(&PROCEDENCIA, &norm, pistas);
    }
    if let Some(animal) = animal_en_venta(&norm) {
        match tipo {
            Tipo::Vendo | Tipo::Trueque => agregar(pistas, pista("prohibido_animales", true, &animal, Some("Animales a la venta"),
                "Los animales no se venden ni se cambian aquí. Si buscas un hogar para uno, publícalo en Se regala como adopción responsable.")),
            Tipo::Regalo => agregar(pistas, pista("adopcion", false, &animal, Some("Adopción responsable"),
                "Cuenta su edad, si tiene vacunas y si está esterilizado. Conoce a quien lo adopta antes de entregarlo.")),
            _ => {}
        }
    }
    if tipo == Tipo::Encontrado
        && let Some(d) = DOCUMENTOS.iter().find(|d| contiene_frase(&norm, d))
    {
        agregar(pistas, pista("documentos", false, d, Some("Documentos"),
            "No publiques nombres ni números: pregúntale al dueño algo que solo él sepa. También lo puedes entregar en Carabineros o en el Registro Civil."));
    }
    if tipo == Tipo::Perdido && ["robaron", "robo", "robada", "robado", "asaltaron"].iter().any(|w| contiene_frase(&norm, w)) {
        agregar(pistas, pista("robo", false, "", Some("Si te lo robaron"),
            "Haz la denuncia en Carabineros o en la Comisaría Virtual. Aquí puedes pedir que te avisen si alguien lo ve."));
    }
}

/// Mensajes privados: el moderador más armas y drogas.
fn prohibidos_mensaje(texto: &str, pistas: &mut Vec<Pista>) {
    let norm = sin_excepciones(&normalizar(texto));
    for regla in [&ARMAS, &DROGAS] {
        aplicar(regla, &norm, pistas);
    }
}

fn largo(texto: &str) -> usize {
    texto.trim().chars().count()
}

/// Revisa una publicación completa antes de guardarla.
pub fn revisar_publicacion(tipo: Tipo, titulo: &str, texto: &str, pregunta: Option<&str>) -> Revision {
    let mut pistas = Vec::new();
    if !(3..=60).contains(&largo(titulo)) {
        agregar(&mut pistas, pista("largo_titulo", true, "", None, "El título va entre 3 y 60 letras: qué es, en pocas palabras."));
    }
    if largo(texto) > 400 {
        agregar(&mut pistas, pista("largo", true, "", None, "El detalle va en menos de 400 letras."));
    }
    let titulo_pub = moderar(titulo, &mut pistas);
    let texto_pub = moderar(texto, &mut pistas);
    let pregunta_pub = if tipo == Tipo::Encontrado {
        let p = pregunta.unwrap_or("");
        if !(5..=120).contains(&largo(p)) {
            agregar(&mut pistas, pista("pregunta", true, "", None,
                "Escribe una pregunta que solo el dueño pueda responder, como «¿De qué color es el llavero?»."));
        }
        Some(moderar(p, &mut pistas))
    } else {
        None
    };
    prohibidos(tipo, &format!("{titulo} . {texto}"), &mut pistas);
    let permitido = !pistas.iter().any(|p| p.gravedad == "bloqueo");
    Revision { permitido, titulo: titulo_pub, texto: texto_pub, pregunta: pregunta_pub, hallazgos: pistas }
}

fn rechazo(texto: String, hallazgos: Vec<Pista>) -> Fallo {
    Fallo::Revision(Box::new(Revision { permitido: false, titulo: String::new(), texto, pregunta: None, hallazgos }))
}

/// Mensaje privado: corto, moderado y sin teléfonos.
fn revisar_mensaje(texto: &str, maximo: usize) -> Res<String> {
    let n = largo(texto);
    if n == 0 || n > maximo {
        return Err(falla(StatusCode::BAD_REQUEST, &format!("Escribe un mensaje de hasta {maximo} letras.")));
    }
    let mut pistas = Vec::new();
    let publico = moderar(texto, &mut pistas);
    prohibidos_mensaje(texto, &mut pistas);
    if pistas.iter().any(|p| p.gravedad == "bloqueo") {
        return Err(rechazo(publico, pistas));
    }
    Ok(publico)
}

const TRATAMIENTOS: &[&str] = &[
    "don", "dona", "senor", "senora", "sr", "sra", "srta", "tio", "tia", "vecino", "vecina", "joven", "caballero",
];
const LUGARES: &[&str] = &[
    "calle", "pasaje", "plaza", "avenida", "av", "villa", "poblacion", "parque", "metro", "estacion", "colegio",
    "liceo", "escuela", "cesfam", "consultorio", "feria", "junta", "club", "iglesia", "capilla", "cerro", "barrio",
];

/// Agradecimiento público: corto, moderado y sin nombres.
pub fn revisar_gracias(texto: &str) -> Revision {
    let mut pistas = Vec::new();
    if !(8..=140).contains(&largo(texto)) {
        agregar(&mut pistas, pista("largo", true, "", None, "Cuéntalo en una frase corta, de 8 a 140 letras."));
    }
    let publico = moderar(texto, &mut pistas);
    let palabras: Vec<&str> = texto.split_whitespace().collect();
    let limpia = |w: &str| w.trim_matches(|c: char| !c.is_alphanumeric()).to_string();
    for i in 1..palabras.len() {
        let p = limpia(palabras[i]);
        let mayuscula = p.chars().next().is_some_and(char::is_uppercase) && p.chars().count() > 1;
        if !mayuscula || palabras[i - 1].ends_with(['.', '!', '?']) {
            continue;
        }
        let previa = normalizar(&limpia(palabras[i - 1]));
        let lugar = (i.saturating_sub(3)..i).any(|k| LUGARES.contains(&normalizar(&limpia(palabras[k])).as_str()));
        if lugar {
            continue;
        }
        let nombre = TRATAMIENTOS.contains(&previa.as_str()) || matches!(previa.as_str(), "a" | "al" | "gracias");
        agregar(&mut pistas, pista("nombre", nombre, &p, Some("Sin nombres"),
            "Los agradecimientos van sin nombres: «Gracias al vecino que me ayudó con la rueda». Si es una calle o un lugar, escribe «calle» o «plaza» antes."));
    }
    let permitido = !pistas.iter().any(|p| p.gravedad == "bloqueo");
    Revision { permitido, titulo: String::new(), texto: publico, pregunta: None, hallazgos: pistas }
}

// ---------- lectura ----------

const COLS: &str = "p.id, p.dispositivo_id, p.tipo, p.titulo, p.texto, p.precio, p.pregunta, p.lat, p.lon, p.creado, p.vence, p.cerrada, p.resultado, p.oculta";

struct FilaPub {
    id: i64,
    dueno: i64,
    tipo: Tipo,
    titulo: String,
    texto: String,
    precio: Option<i64>,
    pregunta: Option<String>,
    punto: Punto,
    creado: i64,
    vence: i64,
    cerrada: Option<i64>,
    resultado: Option<String>,
    oculta: bool,
}

impl FilaPub {
    fn activa(&self, t: i64) -> bool {
        self.cerrada.is_none() && !self.oculta && self.vence > t
    }

    fn estado(&self, t: i64) -> &'static str {
        if self.oculta {
            "oculta"
        } else if self.cerrada.is_some() {
            "cerrada"
        } else if self.vence <= t {
            "vencida"
        } else {
            "activa"
        }
    }
}

fn leer_pub(r: &rusqlite::Row) -> rusqlite::Result<FilaPub> {
    Ok(FilaPub {
        id: r.get(0)?,
        dueno: r.get(1)?,
        tipo: Tipo::desde(&r.get::<_, String>(2)?).unwrap_or(Tipo::Regalo),
        titulo: r.get(3)?,
        texto: r.get(4)?,
        precio: r.get(5)?,
        pregunta: r.get(6)?,
        punto: Punto { lat: r.get(7)?, lon: r.get(8)? },
        creado: r.get(9)?,
        vence: r.get(10)?,
        cerrada: r.get(11)?,
        resultado: r.get(12)?,
        oculta: r.get::<_, i64>(13)? != 0,
    })
}

fn cargar_pub(c: &Connection, id: i64) -> rusqlite::Result<Option<FilaPub>> {
    c.query_row(&format!("SELECT {COLS} FROM feria_publicaciones p WHERE p.id = ?1"), [id], leer_pub).optional()
}

/// Distancia redondeada a 50 m: nunca más precisa que la celda.
fn distancia(desde: &Punto, hasta: &Punto) -> u32 {
    ((desde.distancia_m(hasta) / 50.0).round() * 50.0).max(50.0) as u32
}

#[derive(Debug, Serialize)]
pub struct Publicacion {
    id: i64,
    tipo: &'static str,
    nombre: &'static str,
    titulo: String,
    texto: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    precio: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pregunta: Option<String>,
    creado: i64,
    vence: i64,
    estado: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    resultado: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    distancia_m: Option<u32>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    mia: bool,
    /// Tu conversación con quien publicó, si ya tocaste «Me interesa».
    #[serde(skip_serializing_if = "Option::is_none")]
    conversacion: Option<i64>,
    /// Solo en las tuyas: cuántas conversaciones tiene y cuántos mensajes nuevos.
    #[serde(skip_serializing_if = "Option::is_none")]
    conversaciones: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    nuevos: Option<u32>,
}

fn publicacion(f: &FilaPub, t: i64, yo: i64, desde: Option<&Punto>) -> Publicacion {
    Publicacion {
        id: f.id,
        tipo: f.tipo.clave(),
        nombre: f.tipo.nombre(),
        titulo: f.titulo.clone(),
        texto: f.texto.clone(),
        precio: f.precio,
        pregunta: f.pregunta.clone(),
        creado: f.creado,
        vence: f.vence,
        estado: f.estado(t),
        resultado: f.resultado.clone(),
        distancia_m: desde.map(|p| distancia(p, &f.punto)),
        mia: f.dueno == yo,
        conversacion: None,
        conversaciones: None,
        nuevos: None,
    }
}

/// Excluye publicaciones de gente bloqueada (en ambos sentidos) y en pausa.
const VISIBLE: &str = "
  NOT EXISTS (SELECT 1 FROM feria_bloqueos b WHERE (b.bloqueador = :yo AND b.bloqueado = p.dispositivo_id)
                                               OR (b.bloqueador = p.dispositivo_id AND b.bloqueado = :yo))
  AND p.dispositivo_id NOT IN (SELECT autor_id FROM feria_reportes WHERE tipo = 'mensaje' AND creado > :desde_rep
                               GROUP BY autor_id
                               HAVING COUNT(DISTINCT CASE WHEN vale = 1 THEN reportante_id END) + MAX(1 - vale) >= 3)";

/// Vecinos que reportaron: los recién llegados suman, entre todos, uno (defensa.rs).
const VECINOS: &str = "COUNT(DISTINCT CASE WHEN vale = 1 THEN reportante_id END) + COALESCE(MAX(1 - vale), 0)";

fn en_pausa(c: &Connection, d: i64, t: i64) -> rusqlite::Result<bool> {
    let n: i64 = c.query_row(
        &format!("SELECT {VECINOS} FROM feria_reportes WHERE autor_id = ?1 AND tipo = 'mensaje' AND creado > ?2"),
        params![d, t - RETENCION],
        |r| r.get(0),
    )?;
    Ok(n >= UMBRAL_REPORTES)
}

fn exigir_sin_pausa(c: &Connection, d: i64, t: i64) -> Res<()> {
    if en_pausa(c, d, t)? {
        return Err(falla(StatusCode::FORBIDDEN,
            "Tu participación en la feria está en pausa por reportes de otros vecinos. Los avisos de seguridad siguen funcionando."));
    }
    Ok(())
}

fn bloqueados(c: &Connection, a: i64, b: i64) -> rusqlite::Result<bool> {
    c.query_row(
        "SELECT EXISTS(SELECT 1 FROM feria_bloqueos WHERE (bloqueador = ?1 AND bloqueado = ?2) OR (bloqueador = ?2 AND bloqueado = ?1))",
        params![a, b],
        |r| r.get(0),
    )
}

/// Límite de ritmo guardado en la base: cuenta lo hecho desde un momento.
fn tope(c: &Connection, sql: &str, d: i64, desde: i64, maximo: i64) -> Res<()> {
    let n: i64 = c.query_row(sql, params![d, desde], |r| r.get(0))?;
    if n >= maximo {
        return Err(falla(StatusCode::TOO_MANY_REQUESTS, "Vas muy rápido. Espera un poco."));
    }
    Ok(())
}

fn activas(c: &Connection, d: i64, t: i64) -> rusqlite::Result<i64> {
    c.query_row(
        "SELECT COUNT(*) FROM feria_publicaciones WHERE dispositivo_id = ?1 AND cerrada IS NULL AND oculta = 0 AND vence > ?2",
        params![d, t],
        |r| r.get(0),
    )
}

fn punto(lat: f64, lon: f64) -> Res<Punto> {
    Punto::new(lat, lon).ok_or_else(|| falla(StatusCode::BAD_REQUEST, "Ubicación inválida"))
}

// ---------- rutas: lista y resumen ----------

#[derive(Deserialize)]
struct Zona {
    lat: f64,
    lon: f64,
    radio: Option<f64>,
    tipo: Option<String>,
}

#[derive(Serialize)]
struct Gracia {
    id: i64,
    texto: String,
    creado: i64,
    distancia_m: u32,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    mia: bool,
}

#[derive(Serialize)]
struct Lista {
    ahora: i64,
    radio: f64,
    publicaciones: Vec<Publicacion>,
    gracias: Vec<Gracia>,
    gracias_mes: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    mis_activas: Option<i64>,
    maximo: i64,
}

type Caja = (f64, f64, f64, f64);

fn zona(z: &Zona) -> Res<(Punto, f64, Caja)> {
    let p = punto(z.lat, z.lon)?;
    let radio = z.radio.unwrap_or(1500.0).clamp(300.0, 5000.0);
    Ok((p, radio, p.caja(radio)))
}

fn gracias_cerca(c: &Connection, yo: i64, centro: &Punto, radio: f64, t: i64) -> rusqlite::Result<Vec<Gracia>> {
    let (la0, la1, lo0, lo1) = centro.caja(radio);
    let mut st = c.prepare_cached(
        "SELECT g.id, g.dispositivo_id, g.texto, g.lat, g.lon, g.creado FROM feria_gracias g
         WHERE g.lat BETWEEN ?1 AND ?2 AND g.lon BETWEEN ?3 AND ?4 AND g.oculta = 0 AND g.creado > ?5
           AND NOT EXISTS (SELECT 1 FROM feria_bloqueos b WHERE (b.bloqueador = ?6 AND b.bloqueado = g.dispositivo_id)
                                                        OR (b.bloqueador = g.dispositivo_id AND b.bloqueado = ?6))
         ORDER BY g.creado DESC LIMIT 200",
    )?;
    let filas = st.query_map(params![la0, la1, lo0, lo1, t - RETENCION, yo], |r| {
        let p = Punto { lat: r.get(3)?, lon: r.get(4)? };
        Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, p, r.get::<_, i64>(5)?))
    })?;
    let mut lista = Vec::new();
    for f in filas {
        let (id, autor, texto, p, creado) = f?;
        if centro.distancia_m(&p) <= radio {
            lista.push(Gracia { id, texto, creado, distancia_m: distancia(centro, &p), mia: autor == yo });
        }
    }
    Ok(lista)
}

async fn listar(State(e): State<Estado>, quien: Option<Dispositivo>, Query(z): Query<Zona>) -> Res<Json<Lista>> {
    let (centro, radio, (la0, la1, lo0, lo1)) = zona(&z)?;
    let tipo = match z.tipo.as_deref() {
        None | Some("") | Some("todo") => None,
        Some(s) => Some(Tipo::desde(s).ok_or_else(|| falla(StatusCode::BAD_REQUEST, "Tipo desconocido"))?),
    };
    let yo = quien.map(|d| d.0);
    let db = e.db.clone();
    let lista = bloqueante(move || {
        db.con(|c| -> Res<Lista> {
            let t = ahora();
            let id_yo = yo.unwrap_or(-1);
            let sql = format!(
                "SELECT {COLS},
                   (SELECT c.id FROM feria_conversaciones c WHERE c.publicacion_id = p.id AND c.interesado_id = :yo),
                   (SELECT COUNT(*) FROM feria_conversaciones c WHERE c.publicacion_id = p.id)
                 FROM feria_publicaciones p
                 WHERE p.lat BETWEEN :la0 AND :la1 AND p.lon BETWEEN :lo0 AND :lo1
                   AND p.cerrada IS NULL AND p.oculta = 0 AND p.vence > :t
                   AND (:tipo IS NULL OR p.tipo = :tipo) AND {VISIBLE}
                 ORDER BY p.creado DESC LIMIT 400"
            );
            let mut st = c.prepare_cached(&sql)?;
            let filas = st.query_map(
                rusqlite::named_params! {
                    ":yo": id_yo, ":la0": la0, ":la1": la1, ":lo0": lo0, ":lo1": lo1, ":t": t,
                    ":tipo": tipo.map(Tipo::clave), ":desde_rep": t - RETENCION,
                },
                |r| Ok((leer_pub(r)?, r.get::<_, Option<i64>>(14)?, r.get::<_, u32>(15)?)),
            )?;
            let mut publicaciones = Vec::new();
            for f in filas {
                let (fila, conv, n) = f?;
                if centro.distancia_m(&fila.punto) > radio {
                    continue;
                }
                let mut p = publicacion(&fila, t, id_yo, Some(&centro));
                p.conversacion = conv;
                if p.mia {
                    p.conversaciones = Some(n);
                }
                publicaciones.push(p);
            }
            let gracias = gracias_cerca(c, id_yo, &centro, radio, t)?;
            let mis_activas = match yo {
                Some(d) => Some(activas(c, d, t)?),
                None => None,
            };
            Ok(Lista {
                ahora: t,
                radio,
                publicaciones,
                gracias_mes: gracias.len() as u32,
                gracias: gracias.into_iter().take(20).collect(),
                mis_activas,
                maximo: MAX_ACTIVAS,
            })
        })
    })
    .await??;
    Ok(Json(lista))
}

#[derive(Serialize)]
struct Resumen {
    publicaciones: u32,
    gracias_mes: u32,
    entregados_mes: u32,
    nuevos: u32,
}

fn mensajes_nuevos(c: &Connection, d: i64, t: i64) -> rusqlite::Result<u32> {
    c.query_row(
        "SELECT COUNT(*) FROM feria_mensajes m
           JOIN feria_conversaciones c ON c.id = m.conversacion_id
           JOIN feria_publicaciones p ON p.id = c.publicacion_id
         WHERE m.autor_id != ?1 AND m.oculto = 0 AND p.cerrada IS NULL AND p.oculta = 0 AND p.vence > ?2
           AND ((p.dispositivo_id = ?1 AND m.id > c.leido_dueno) OR (c.interesado_id = ?1 AND m.id > c.leido_interesado))",
        params![d, t],
        |r| r.get(0),
    )
}

/// Para la tarjeta de Comunidad: cuánto hay, sin traer la lista.
async fn resumen(State(e): State<Estado>, quien: Option<Dispositivo>, Query(z): Query<Zona>) -> Res<Json<Resumen>> {
    let (centro, radio, (la0, la1, lo0, lo1)) = zona(&z)?;
    let yo = quien.map(|d| d.0);
    let db = e.db.clone();
    let r = bloqueante(move || {
        db.con(|c| -> Res<Resumen> {
            let t = ahora();
            let id_yo = yo.unwrap_or(-1);
            let sql = format!(
                "SELECT p.lat, p.lon, p.cerrada FROM feria_publicaciones p
                 WHERE p.lat BETWEEN :la0 AND :la1 AND p.lon BETWEEN :lo0 AND :lo1 AND p.oculta = 0
                   AND ((p.cerrada IS NULL AND p.vence > :t) OR (p.resultado = 'entregado' AND p.cerrada > :mes))
                   AND {VISIBLE}"
            );
            let mut st = c.prepare_cached(&sql)?;
            let filas = st.query_map(
                rusqlite::named_params! {
                    ":yo": id_yo, ":la0": la0, ":la1": la1, ":lo0": lo0, ":lo1": lo1, ":t": t,
                    ":mes": t - RETENCION, ":desde_rep": t - RETENCION,
                },
                |r| Ok((Punto { lat: r.get(0)?, lon: r.get(1)? }, r.get::<_, Option<i64>>(2)?)),
            )?;
            let (mut publicaciones, mut entregados) = (0, 0);
            for f in filas {
                let (p, cerrada) = f?;
                if centro.distancia_m(&p) <= radio {
                    if cerrada.is_some() {
                        entregados += 1;
                    } else {
                        publicaciones += 1;
                    }
                }
            }
            Ok(Resumen {
                publicaciones,
                gracias_mes: gracias_cerca(c, id_yo, &centro, radio, t)?.len() as u32,
                entregados_mes: entregados,
                nuevos: if yo.is_some() { mensajes_nuevos(c, id_yo, t)? } else { 0 },
            })
        })
    })
    .await??;
    Ok(Json(r))
}

// ---------- rutas: publicar ----------

#[derive(Deserialize)]
struct PorRevisar {
    tipo: String,
    titulo: String,
    #[serde(default)]
    texto: String,
    pregunta: Option<String>,
}

fn tipo(clave: &str) -> Res<Tipo> {
    Tipo::desde(clave).ok_or_else(|| falla(StatusCode::BAD_REQUEST, "Tipo de publicación desconocido"))
}

async fn revisar(Json(b): Json<PorRevisar>) -> Res<Json<Revision>> {
    Ok(Json(revisar_publicacion(tipo(&b.tipo)?, &b.titulo, &b.texto, b.pregunta.as_deref())))
}

#[derive(Deserialize)]
struct Nueva {
    tipo: String,
    titulo: String,
    #[serde(default)]
    texto: String,
    precio: Option<i64>,
    pregunta: Option<String>,
    lat: f64,
    lon: f64,
}

async fn publicar(State(e): State<Estado>, Dispositivo(d): Dispositivo, Json(b): Json<Nueva>) -> Res<(StatusCode, Json<Publicacion>)> {
    let tipo = tipo(&b.tipo)?;
    let lugar = punto(b.lat, b.lon)?.difuminar(CELDA_M);
    let precio = match (tipo, b.precio) {
        (Tipo::Vendo, Some(p)) if !(1..=PRECIO_MAXIMO).contains(&p) => {
            return Err(falla(StatusCode::BAD_REQUEST, "El precio va en pesos, entre $1 y $50.000.000."));
        }
        (Tipo::Vendo, p) => p,
        _ => None,
    };
    let rev = revisar_publicacion(tipo, &b.titulo, &b.texto, b.pregunta.as_deref());
    if !rev.permitido {
        return Err(Fallo::Revision(Box::new(rev)));
    }
    let p = en_db(&e, move |c, t| {
        transaccion(c, |c| -> Res<Publicacion> {
            exigir_sin_pausa(c, d, t)?;
            tope(c, "SELECT COUNT(*) FROM feria_publicaciones WHERE dispositivo_id = ?1 AND creado > ?2", d, t - DIA, PUBLICACIONES_POR_DIA)?;
            if activas(c, d, t)? >= MAX_ACTIVAS {
                return Err(falla(StatusCode::CONFLICT,
                    "Ya tienes 3 publicaciones activas. Cierra una o espera que venza para publicar otra."));
            }
            c.execute(
                "INSERT INTO feria_publicaciones(dispositivo_id, tipo, titulo, texto, precio, pregunta, lat, lon, creado, vence)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![d, tipo.clave(), rev.titulo, rev.texto, precio, rev.pregunta, lugar.lat, lugar.lon, t, t + DURACION],
            )?;
            let fila = cargar_pub(c, c.last_insert_rowid())?.ok_or_else(no_existe)?;
            Ok(publicacion(&fila, t, d, None))
        })
    })
    .await?;
    Ok((StatusCode::CREATED, Json(p)))
}

#[derive(Serialize)]
struct Mias {
    ahora: i64,
    activas: i64,
    maximo: i64,
    publicaciones: Vec<Publicacion>,
}

async fn mias(State(e): State<Estado>, Dispositivo(d): Dispositivo) -> Res<Json<Mias>> {
    let m = en_db(&e, move |c, t| {
        let mut st = c.prepare_cached(&format!(
            "SELECT {COLS},
               (SELECT COUNT(*) FROM feria_conversaciones c WHERE c.publicacion_id = p.id),
               (SELECT COUNT(*) FROM feria_mensajes m JOIN feria_conversaciones c ON c.id = m.conversacion_id
                 WHERE c.publicacion_id = p.id AND m.autor_id != ?1 AND m.oculto = 0 AND m.id > c.leido_dueno)
             FROM feria_publicaciones p
             WHERE p.dispositivo_id = ?1 AND COALESCE(p.cerrada, p.vence) > ?2
             ORDER BY (p.cerrada IS NULL AND p.oculta = 0 AND p.vence > ?3) DESC, p.creado DESC"
        ))?;
        let publicaciones = st
            .query_map(params![d, t - VISIBLE_CERRADA, t], |r| Ok((leer_pub(r)?, r.get::<_, u32>(14)?, r.get::<_, u32>(15)?)))?
            .map(|f| {
                f.map(|(fila, n, nuevos)| {
                    let mut p = publicacion(&fila, t, d, None);
                    p.conversaciones = Some(n);
                    p.nuevos = Some(nuevos);
                    p
                })
            })
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Mias { ahora: t, activas: activas(c, d, t)?, maximo: MAX_ACTIVAS, publicaciones })
    })
    .await?;
    Ok(Json(m))
}

fn propia(c: &Connection, id: i64, d: i64) -> Res<FilaPub> {
    let fila = cargar_pub(c, id)?.ok_or_else(no_existe)?;
    if fila.dueno != d {
        return Err(no_existe());
    }
    Ok(fila)
}

async fn renovar(State(e): State<Estado>, Dispositivo(d): Dispositivo, Path(id): Path<i64>) -> Res<Json<Publicacion>> {
    let p = en_db(&e, move |c, t| {
        transaccion(c, |c| -> Res<Publicacion> {
            let fila = propia(c, id, d)?;
            if fila.oculta {
                return Err(falla(StatusCode::CONFLICT, "Esta publicación quedó oculta por reportes de vecinos y no se puede renovar."));
            }
            if fila.cerrada.is_some() {
                return Err(falla(StatusCode::CONFLICT, "Esta publicación ya está cerrada. Publica una nueva si la necesitas."));
            }
            if fila.vence <= t && activas(c, d, t)? >= MAX_ACTIVAS {
                return Err(falla(StatusCode::CONFLICT, "Ya tienes 3 publicaciones activas. Cierra una para renovar esta."));
            }
            c.execute("UPDATE feria_publicaciones SET vence = ?2 WHERE id = ?1", params![id, t + DURACION])?;
            let fila = cargar_pub(c, id)?.ok_or_else(no_existe)?;
            Ok(publicacion(&fila, t, d, None))
        })
    })
    .await?;
    Ok(Json(p))
}

#[derive(Deserialize, Default)]
struct Cierre {
    resultado: Option<String>,
}

async fn cerrar(State(e): State<Estado>, Dispositivo(d): Dispositivo, Path(id): Path<i64>, cuerpo: Option<Json<Cierre>>) -> Res<Json<Publicacion>> {
    let resultado = match cuerpo.and_then(|Json(b)| b.resultado).as_deref() {
        None | Some("retirado") => "retirado",
        Some("entregado") => "entregado",
        Some(_) => return Err(falla(StatusCode::BAD_REQUEST, "Resultado desconocido")),
    };
    let p = en_db(&e, move |c, t| {
        transaccion(c, |c| -> Res<Publicacion> {
            let fila = propia(c, id, d)?;
            if fila.cerrada.is_none() {
                c.execute("UPDATE feria_publicaciones SET cerrada = ?2, resultado = ?3 WHERE id = ?1", params![id, t, resultado])?;
                // Las conversaciones se borran junto con el cierre.
                c.execute("DELETE FROM feria_conversaciones WHERE publicacion_id = ?1", [id])?;
            }
            let fila = cargar_pub(c, id)?.ok_or_else(no_existe)?;
            Ok(publicacion(&fila, t, d, None))
        })
    })
    .await?;
    Ok(Json(p))
}

// ---------- rutas: conversaciones ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Rol {
    Dueno,
    Interesado,
}

struct Conv {
    id: i64,
    publicacion: FilaPub,
    interesado: i64,
    verificacion: String,
}

impl Conv {
    fn rol(&self, d: i64) -> Option<Rol> {
        if self.publicacion.dueno == d {
            Some(Rol::Dueno)
        } else if self.interesado == d {
            Some(Rol::Interesado)
        } else {
            None
        }
    }

    fn otra_parte(&self, d: i64) -> i64 {
        if self.publicacion.dueno == d { self.interesado } else { self.publicacion.dueno }
    }
}

fn cargar_conv(c: &Connection, id: i64) -> rusqlite::Result<Option<Conv>> {
    c.query_row(
        &format!(
            "SELECT {COLS}, c.id, c.interesado_id, c.verificacion
             FROM feria_conversaciones c JOIN feria_publicaciones p ON p.id = c.publicacion_id WHERE c.id = ?1"
        ),
        [id],
        |r| Ok(Conv { publicacion: leer_pub(r)?, id: r.get(14)?, interesado: r.get(15)?, verificacion: r.get(16)? }),
    )
    .optional()
}

fn sin_conversacion() -> Fallo {
    falla(StatusCode::NOT_FOUND, "Esta conversación ya no existe")
}

fn conv_de(c: &Connection, id: i64, d: i64, t: i64) -> Res<(Conv, Rol)> {
    let conv = cargar_conv(c, id)?.ok_or_else(sin_conversacion)?;
    let rol = conv.rol(d).ok_or_else(sin_conversacion)?;
    if !conv.publicacion.activa(t) || bloqueados(c, conv.publicacion.dueno, conv.interesado)? {
        return Err(sin_conversacion());
    }
    Ok((conv, rol))
}

#[derive(Serialize)]
struct Mensaje {
    id: i64,
    mio: bool,
    tipo: String,
    texto: String,
    creado: i64,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    oculto: bool,
}

#[derive(Serialize)]
struct Conversacion {
    id: i64,
    rol: Rol,
    publicacion: Publicacion,
    verificacion: String,
    puede_escribir: bool,
    mensajes: Vec<Mensaje>,
}

fn puede_escribir(conv: &Conv) -> bool {
    !matches!(conv.verificacion.as_str(), "pendiente" | "no_coincide")
}

/// Arma la conversación y la marca como leída para quien la abre.
fn detalle(c: &Connection, conv: Conv, rol: Rol, d: i64, t: i64) -> Res<Conversacion> {
    let mensajes = c
        .prepare_cached("SELECT id, autor_id, tipo, texto, creado, oculto FROM feria_mensajes WHERE conversacion_id = ?1 ORDER BY id LIMIT 500")?
        .query_map([conv.id], |r| {
            let oculto = r.get::<_, i64>(5)? != 0;
            Ok(Mensaje {
                id: r.get(0)?,
                mio: r.get::<_, i64>(1)? == d,
                tipo: r.get(2)?,
                texto: if oculto { String::new() } else { r.get(3)? },
                creado: r.get(4)?,
                oculto,
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let ultimo = mensajes.last().map_or(0, |m| m.id);
    let columna = if rol == Rol::Dueno { "leido_dueno" } else { "leido_interesado" };
    c.execute(&format!("UPDATE feria_conversaciones SET {columna} = MAX({columna}, ?2) WHERE id = ?1"), params![conv.id, ultimo])?;
    let mut p = publicacion(&conv.publicacion, t, d, None);
    if rol == Rol::Interesado {
        p.conversacion = Some(conv.id);
    }
    Ok(Conversacion { id: conv.id, rol, puede_escribir: puede_escribir(&conv), verificacion: conv.verificacion, publicacion: p, mensajes })
}

#[derive(Deserialize, Default)]
struct Interes {
    mensaje: Option<String>,
    respuesta: Option<String>,
}

async fn interes(State(e): State<Estado>, Dispositivo(d): Dispositivo, Path(id): Path<i64>, cuerpo: Option<Json<Interes>>) -> Res<(StatusCode, Json<Conversacion>)> {
    let b = cuerpo.map(|Json(b)| b).unwrap_or_default();
    let mensaje = match b.mensaje.as_deref().map(str::trim) {
        Some(m) if !m.is_empty() => Some(revisar_mensaje(m, 300)?),
        _ => None,
    };
    let respuesta = match b.respuesta.as_deref().map(str::trim) {
        Some(r) if !r.is_empty() => Some(revisar_mensaje(r, 200)?),
        _ => None,
    };
    let (creada, conv) = en_db(&e, move |c, t| {
        transaccion(c, |c| -> Res<(bool, Conversacion)> {
            let p = cargar_pub(c, id)?.ok_or_else(no_existe)?;
            if p.dueno == d {
                return Err(falla(StatusCode::CONFLICT, "Es tu publicación: las conversaciones te llegan a ti."));
            }
            if !p.activa(t) || bloqueados(c, d, p.dueno)? {
                return Err(no_existe());
            }
            let existente: Option<i64> = c
                .query_row("SELECT id FROM feria_conversaciones WHERE publicacion_id = ?1 AND interesado_id = ?2", params![id, d], |r| r.get(0))
                .optional()?;
            if let Some(cid) = existente {
                let (conv, rol) = conv_de(c, cid, d, t)?;
                return Ok((false, detalle(c, conv, rol, d, t)?));
            }
            exigir_sin_pausa(c, d, t)?;
            tope(c, "SELECT COUNT(*) FROM feria_conversaciones WHERE interesado_id = ?1 AND creado > ?2", d, t - 3600, INTERESES_POR_HORA)?;
            let encontrado = p.tipo == Tipo::Encontrado;
            if encontrado && respuesta.is_none() {
                return Err(falla(StatusCode::BAD_REQUEST, "Para reclamarlo, responde la pregunta de quien lo encontró."));
            }
            c.execute(
                "INSERT INTO feria_conversaciones(publicacion_id, interesado_id, creado, actualizado, verificacion) VALUES (?1, ?2, ?3, ?3, ?4)",
                params![id, d, t, if encontrado { "pendiente" } else { "no_aplica" }],
            )?;
            let cid = c.last_insert_rowid();
            let (tipo_msj, texto) = match (encontrado, respuesta, mensaje) {
                (true, Some(r), _) => ("respuesta", r),
                (_, _, Some(m)) => ("texto", m),
                _ => ("interes", String::new()),
            };
            c.execute(
                "INSERT INTO feria_mensajes(conversacion_id, autor_id, tipo, texto, creado) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![cid, d, tipo_msj, texto, t],
            )?;
            let (conv, rol) = conv_de(c, cid, d, t)?;
            Ok((true, detalle(c, conv, rol, d, t)?))
        })
    })
    .await?;
    Ok((if creada { StatusCode::CREATED } else { StatusCode::OK }, Json(conv)))
}

#[derive(Serialize)]
struct Resumida {
    id: i64,
    rol: Rol,
    publicacion: Publicacion,
    verificacion: String,
    ultimo: Option<String>,
    ultimo_mio: bool,
    ultimo_tipo: Option<String>,
    actualizado: i64,
    nuevos: u32,
}

#[derive(Serialize)]
struct Conversaciones {
    ahora: i64,
    nuevos: u32,
    conversaciones: Vec<Resumida>,
}

async fn conversaciones(State(e): State<Estado>, Dispositivo(d): Dispositivo) -> Res<Json<Conversaciones>> {
    let r = en_db(&e, move |c, t| {
        let mut st = c.prepare_cached(&format!(
            "SELECT {COLS}, c.id, c.verificacion, c.actualizado,
               m.texto, m.autor_id, m.tipo, m.oculto,
               (SELECT COUNT(*) FROM feria_mensajes n WHERE n.conversacion_id = c.id AND n.autor_id != ?1 AND n.oculto = 0
                  AND n.id > CASE WHEN p.dispositivo_id = ?1 THEN c.leido_dueno ELSE c.leido_interesado END)
             FROM feria_conversaciones c
             JOIN feria_publicaciones p ON p.id = c.publicacion_id
             LEFT JOIN feria_mensajes m ON m.id = (SELECT MAX(id) FROM feria_mensajes WHERE conversacion_id = c.id)
             WHERE (p.dispositivo_id = ?1 OR c.interesado_id = ?1)
               AND p.cerrada IS NULL AND p.oculta = 0 AND p.vence > ?2
               AND NOT EXISTS (SELECT 1 FROM feria_bloqueos b WHERE (b.bloqueador = p.dispositivo_id AND b.bloqueado = c.interesado_id)
                                                            OR (b.bloqueador = c.interesado_id AND b.bloqueado = p.dispositivo_id))
             ORDER BY c.actualizado DESC LIMIT 100"
        ))?;
        let lista = st
            .query_map(params![d, t], |r| {
                let fila = leer_pub(r)?;
                let oculto = r.get::<_, Option<i64>>(20)?.unwrap_or(0) != 0;
                let rol = if fila.dueno == d { Rol::Dueno } else { Rol::Interesado };
                let mut p = publicacion(&fila, t, d, None);
                let id: i64 = r.get(14)?;
                if rol == Rol::Interesado {
                    p.conversacion = Some(id);
                }
                Ok(Resumida {
                    id,
                    rol,
                    publicacion: p,
                    verificacion: r.get(15)?,
                    actualizado: r.get(16)?,
                    ultimo: if oculto { None } else { r.get(17)? },
                    ultimo_mio: r.get::<_, Option<i64>>(18)? == Some(d),
                    ultimo_tipo: if oculto { Some("oculto".into()) } else { r.get(19)? },
                    nuevos: r.get(21)?,
                })
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Conversaciones { ahora: t, nuevos: lista.iter().map(|c| c.nuevos).sum(), conversaciones: lista })
    })
    .await?;
    Ok(Json(r))
}

async fn ver_conversacion(State(e): State<Estado>, Dispositivo(d): Dispositivo, Path(id): Path<i64>) -> Res<Json<Conversacion>> {
    let conv = en_db(&e, move |c, t| {
        let (conv, rol) = conv_de(c, id, d, t)?;
        detalle(c, conv, rol, d, t)
    })
    .await?;
    Ok(Json(conv))
}

#[derive(Deserialize)]
struct Texto {
    texto: String,
}

async fn escribir(State(e): State<Estado>, Dispositivo(d): Dispositivo, Path(id): Path<i64>, Json(b): Json<Texto>) -> Res<(StatusCode, Json<Conversacion>)> {
    let texto = revisar_mensaje(&b.texto, 300)?;
    let conv = en_db(&e, move |c, t| {
        transaccion(c, |c| -> Res<Conversacion> {
            let (conv, rol) = conv_de(c, id, d, t)?;
            exigir_sin_pausa(c, d, t)?;
            match conv.verificacion.as_str() {
                "pendiente" if rol == Rol::Dueno => {
                    return Err(falla(StatusCode::CONFLICT, "Primero revisa si la respuesta coincide con el objeto."));
                }
                "pendiente" => return Err(falla(StatusCode::CONFLICT, "Quien lo encontró está revisando tu respuesta. Te avisamos aquí.")),
                "no_coincide" => return Err(falla(StatusCode::CONFLICT, "La respuesta no coincidió, así que esta conversación quedó cerrada.")),
                _ => {}
            }
            tope(c, "SELECT COUNT(*) FROM feria_mensajes WHERE autor_id = ?1 AND creado > ?2", d, t - 600, MENSAJES_POR_10_MIN)?;
            c.execute(
                "INSERT INTO feria_mensajes(conversacion_id, autor_id, tipo, texto, creado) VALUES (?1, ?2, 'texto', ?3, ?4)",
                params![conv.id, d, texto, t],
            )?;
            c.execute("UPDATE feria_conversaciones SET actualizado = ?2 WHERE id = ?1", params![conv.id, t])?;
            detalle(c, conv, rol, d, t)
        })
    })
    .await?;
    Ok((StatusCode::CREATED, Json(conv)))
}

#[derive(Deserialize)]
struct Verificar {
    coincide: bool,
}

async fn verificar(State(e): State<Estado>, Dispositivo(d): Dispositivo, Path(id): Path<i64>, Json(b): Json<Verificar>) -> Res<Json<Conversacion>> {
    let conv = en_db(&e, move |c, t| {
        transaccion(c, |c| -> Res<Conversacion> {
            let (mut conv, rol) = conv_de(c, id, d, t)?;
            if rol != Rol::Dueno {
                return Err(falla(StatusCode::FORBIDDEN, "Solo quien encontró el objeto revisa la respuesta."));
            }
            if conv.verificacion != "pendiente" {
                return Err(falla(StatusCode::CONFLICT, "Esta respuesta ya se revisó."));
            }
            let nuevo = if b.coincide { "coincide" } else { "no_coincide" };
            c.execute("UPDATE feria_conversaciones SET verificacion = ?2, actualizado = ?3 WHERE id = ?1", params![conv.id, nuevo, t])?;
            conv.verificacion = nuevo.into();
            detalle(c, conv, rol, d, t)
        })
    })
    .await?;
    Ok(Json(conv))
}

fn bloquear(c: &Connection, quien: i64, a_quien: i64, t: i64) -> rusqlite::Result<()> {
    c.execute("INSERT OR IGNORE INTO feria_bloqueos(bloqueador, bloqueado, creado) VALUES (?1, ?2, ?3)", params![quien, a_quien, t])?;
    // Las conversaciones entre ambos terminan, en las publicaciones de cualquiera.
    c.execute(
        "DELETE FROM feria_conversaciones WHERE id IN (
           SELECT c.id FROM feria_conversaciones c JOIN feria_publicaciones p ON p.id = c.publicacion_id
           WHERE (p.dispositivo_id = ?1 AND c.interesado_id = ?2) OR (p.dispositivo_id = ?2 AND c.interesado_id = ?1))",
        params![quien, a_quien],
    )?;
    Ok(())
}

async fn bloquear_conversacion(State(e): State<Estado>, Dispositivo(d): Dispositivo, Path(id): Path<i64>) -> Res<StatusCode> {
    en_db(&e, move |c, t| {
        transaccion(c, |c| -> Res<()> {
            let conv = cargar_conv(c, id)?.ok_or_else(sin_conversacion)?;
            conv.rol(d).ok_or_else(sin_conversacion)?;
            Ok(bloquear(c, d, conv.otra_parte(d), t)?)
        })
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn bloquear_publicacion(State(e): State<Estado>, Dispositivo(d): Dispositivo, Path(id): Path<i64>) -> Res<StatusCode> {
    en_db(&e, move |c, t| {
        transaccion(c, |c| -> Res<()> {
            let p = cargar_pub(c, id)?.ok_or_else(no_existe)?;
            if p.dueno == d {
                return Err(falla(StatusCode::CONFLICT, "No puedes bloquearte a ti."));
            }
            Ok(bloquear(c, d, p.dueno, t)?)
        })
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------- rutas: reportes ----------

const MOTIVOS: [&str; 5] = ["prohibido", "estafa", "ofensivo", "datos_personales", "otro"];

#[derive(Deserialize)]
struct Reporte {
    motivo: String,
}

#[derive(Serialize)]
struct Reportado {
    oculta: bool,
}

/// Guarda el reporte (uno por vecino y objeto) y devuelve cuántos vecinos
/// distintos reportaron ese objeto.
fn registrar_reporte(c: &Connection, objeto: (&str, i64), autor: i64, d: i64, motivo: &str, t: i64) -> Res<i64> {
    let (tipo, id) = objeto;
    if autor == d {
        return Err(falla(StatusCode::CONFLICT, "No puedes reportar lo tuyo."));
    }
    if !MOTIVOS.contains(&motivo) {
        return Err(falla(StatusCode::BAD_REQUEST, "Motivo desconocido"));
    }
    tope(c, "SELECT COUNT(*) FROM feria_reportes WHERE reportante_id = ?1 AND creado > ?2", d, t - 3600, REPORTES_POR_HORA)?;
    let vale = !crate::defensa::recien_llegado(c, d, t)?;
    c.execute(
        "INSERT OR IGNORE INTO feria_reportes(tipo, objeto_id, autor_id, reportante_id, motivo, creado, vale) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![tipo, id, autor, d, motivo, t, vale],
    )?;
    Ok(c.query_row(
        &format!("SELECT {VECINOS} FROM feria_reportes WHERE tipo = ?1 AND objeto_id = ?2"),
        params![tipo, id],
        |r| r.get(0),
    )?)
}

async fn reportar_publicacion(State(e): State<Estado>, Dispositivo(d): Dispositivo, Path(id): Path<i64>, Json(b): Json<Reporte>) -> Res<Json<Reportado>> {
    let r = en_db(&e, move |c, t| {
        transaccion(c, |c| -> Res<Reportado> {
            let p = cargar_pub(c, id)?.ok_or_else(no_existe)?;
            let n = registrar_reporte(c, ("publicacion", id), p.dueno, d, &b.motivo, t)?;
            let oculta = n >= UMBRAL_REPORTES;
            if oculta && !p.oculta {
                c.execute("UPDATE feria_publicaciones SET oculta = 1 WHERE id = ?1", [id])?;
                c.execute("DELETE FROM feria_conversaciones WHERE publicacion_id = ?1", [id])?;
            }
            Ok(Reportado { oculta: oculta || p.oculta })
        })
    })
    .await?;
    Ok(Json(r))
}

async fn reportar_mensaje(State(e): State<Estado>, Dispositivo(d): Dispositivo, Path(id): Path<i64>, Json(b): Json<Reporte>) -> Res<Json<Reportado>> {
    let r = en_db(&e, move |c, t| {
        transaccion(c, |c| -> Res<Reportado> {
            let no_hay = || falla(StatusCode::NOT_FOUND, "Este mensaje ya no existe");
            let (conv_id, autor): (i64, i64) = c
                .query_row("SELECT conversacion_id, autor_id FROM feria_mensajes WHERE id = ?1", [id], |r| Ok((r.get(0)?, r.get(1)?)))
                .optional()?
                .ok_or_else(no_hay)?;
            let conv = cargar_conv(c, conv_id)?.ok_or_else(no_hay)?;
            conv.rol(d).ok_or_else(no_hay)?;
            registrar_reporte(c, ("mensaje", id), autor, d, &b.motivo, t)?;
            // Solo lo ven dos personas: con un reporte se oculta para ambas.
            c.execute("UPDATE feria_mensajes SET oculto = 1 WHERE id = ?1", [id])?;
            Ok(Reportado { oculta: true })
        })
    })
    .await?;
    Ok(Json(r))
}

async fn reportar_gracias(State(e): State<Estado>, Dispositivo(d): Dispositivo, Path(id): Path<i64>, Json(b): Json<Reporte>) -> Res<Json<Reportado>> {
    let r = en_db(&e, move |c, t| {
        transaccion(c, |c| -> Res<Reportado> {
            let autor: i64 = c
                .query_row("SELECT dispositivo_id FROM feria_gracias WHERE id = ?1", [id], |r| r.get(0))
                .optional()?
                .ok_or_else(|| falla(StatusCode::NOT_FOUND, "Este agradecimiento ya no existe"))?;
            let oculta = registrar_reporte(c, ("gracias", id), autor, d, &b.motivo, t)? >= UMBRAL_REPORTES;
            if oculta {
                c.execute("UPDATE feria_gracias SET oculta = 1 WHERE id = ?1", [id])?;
            }
            Ok(Reportado { oculta })
        })
    })
    .await?;
    Ok(Json(r))
}

// ---------- rutas: buena onda ----------

#[derive(Deserialize)]
struct NuevaGracia {
    texto: String,
    lat: f64,
    lon: f64,
}

async fn agradecer(State(e): State<Estado>, Dispositivo(d): Dispositivo, Json(b): Json<NuevaGracia>) -> Res<(StatusCode, Json<Gracia>)> {
    let lugar = punto(b.lat, b.lon)?.difuminar(CELDA_M);
    let rev = revisar_gracias(&b.texto);
    if !rev.permitido {
        return Err(Fallo::Revision(Box::new(rev)));
    }
    let g = en_db(&e, move |c, t| {
        transaccion(c, |c| -> Res<Gracia> {
            exigir_sin_pausa(c, d, t)?;
            tope(c, "SELECT COUNT(*) FROM feria_gracias WHERE dispositivo_id = ?1 AND creado > ?2", d, t - DIA, GRACIAS_POR_DIA)?;
            c.execute(
                "INSERT INTO feria_gracias(dispositivo_id, texto, lat, lon, creado) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![d, rev.texto, lugar.lat, lugar.lon, t],
            )?;
            Ok(Gracia { id: c.last_insert_rowid(), texto: rev.texto, creado: t, distancia_m: 50, mia: true })
        })
    })
    .await?;
    Ok((StatusCode::CREATED, Json(g)))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn motivos(r: &Revision) -> Vec<&str> {
        r.hallazgos.iter().map(|h| h.motivo.as_str()).collect()
    }

    #[test]
    fn publicacion_comun_pasa() {
        let r = revisar_publicacion(Tipo::Regalo, "Silla de madera", "Firme, solo le falta barniz. Retiro en el pasaje.", None);
        assert!(r.permitido, "{:?}", r.hallazgos);
        assert!(r.hallazgos.is_empty(), "{:?}", r.hallazgos);
    }

    #[test]
    fn lo_prohibido_se_frena_con_explicacion() {
        for (tipo, titulo, motivo) in [
            (Tipo::Vendo, "Pistola a fogueo", "prohibido_armas"),
            (Tipo::Vendo, "Cogollos de marihuana", "prohibido_drogas"),
            (Tipo::Regalo, "Me sobraron remedios", "prohibido_medicamentos"),
            (Tipo::Vendo, "Cachorros de 2 meses", "prohibido_animales"),
            (Tipo::Trueque, "Cambio gatito por bici", "prohibido_animales"),
            (Tipo::Vendo, "Celular sin papeles", "prohibido_procedencia"),
            (Tipo::Vendo, "Petardos para año nuevo", "prohibido_pirotecnia"),
        ] {
            let r = revisar_publicacion(tipo, titulo, "", None);
            assert!(!r.permitido, "{titulo}");
            let h = r.hallazgos.iter().find(|h| h.motivo == motivo).unwrap_or_else(|| panic!("{titulo}: {:?}", r.hallazgos));
            assert!(!h.consejo.is_empty() && h.titulo.is_some());
        }
    }

    #[test]
    fn usos_legitimos_no_se_confunden() {
        for (tipo, titulo) in [
            (Tipo::Vendo, "Pistola de silicona"),
            (Tipo::Vendo, "Pastillas de freno para auto"),
            (Tipo::Vendo, "Cama para perro grande"),
            (Tipo::Vendo, "Gato hidráulico de 2 toneladas"),
            (Tipo::Necesito, "Alguien que pasee a mi perro"),
            (Tipo::Vendo, "Mueble que se arma fácil"),
        ] {
            let r = revisar_publicacion(tipo, titulo, "", None);
            assert!(r.permitido, "{titulo}: {:?}", r.hallazgos);
        }
        let adopcion = revisar_publicacion(Tipo::Regalo, "Doy en adopción gatita", "Tiene 3 meses.", None);
        assert!(adopcion.permitido);
        assert!(motivos(&adopcion).contains(&"adopcion"));
    }

    #[test]
    fn numeros_de_documentos_se_ocultan() {
        let r = revisar_publicacion(
            Tipo::Encontrado,
            "Carnet en la plaza",
            "Número de documento A012345678, serie 100.123.456. Rut 12.345.678-9",
            Some("¿Qué nombre tiene?"),
        );
        assert!(!r.texto.contains("012345678"), "{}", r.texto);
        assert!(!r.texto.contains("100.123.456"), "{}", r.texto);
        assert!(!r.texto.contains("12.345.678"), "{}", r.texto);
        assert!(motivos(&r).contains(&"documentos"));
        let precio = ocultar_numeros("Bici en $1.500.000 o la cambio", &mut Vec::new());
        assert!(precio.contains("1.500.000"));
    }

    #[test]
    fn encontrado_exige_pregunta() {
        let r = revisar_publicacion(Tipo::Encontrado, "Llavero", "Lo encontré en el paradero.", None);
        assert!(!r.permitido);
        assert!(motivos(&r).contains(&"pregunta"));
    }

    #[test]
    fn gracias_sin_nombres() {
        assert!(revisar_gracias("Gracias al vecino que me ayudó con la rueda").permitido);
        assert!(revisar_gracias("Gracias a los que barrieron la plaza Brasil").permitido);
        assert!(!revisar_gracias("Gracias a Pedro por ayudarme con la rueda").permitido);
        assert!(!revisar_gracias("Gracias a don Raúl por la escalera").permitido);
        assert!(!revisar_gracias("Hola").permitido);
    }
}
