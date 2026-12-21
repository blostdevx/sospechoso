//! Antes de publicar: conductas sí, personas no.
//!
//! Reglas deterministas (funcionan sin conexión y sin IA). La IA puede
//! ayudar a redactar, pero lo que se publica siempre pasa por aquí.
//!
//! Se mide contra las frases de `tests/frases.tsv`, que cubren los dos
//! errores: bloquear un aviso legítimo ("se perdió la Negrita", "Blanco
//! Encalada", "restorán peruano") y dejar pasar un perfilamiento ("un
//! chileno robando", "v3n3co", "los de la toma").

use crate::texto::{contiene_frase, normalizar};
use crate::{Categoria, Familia};
use regex::{Captures, Regex};
use serde::Serialize;
use std::sync::LazyLock;

pub const LARGO_MAXIMO: usize = 500;
pub const LARGO_MINIMO: usize = 8;
const OCULTO: &str = "[dato oculto]";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Gravedad {
    /// Se puede publicar, pero conviene corregir.
    Sugerencia,
    /// No se publica hasta corregir.
    Bloqueo,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Motivo {
    Origen,
    ColorDePiel,
    Estigma,
    Insulto,
    Autotutela,
    SenasFisicas,
    Acusacion,
    DatoPersonal,
    SinConducta,
    Largo,
    /// Cadena viral típica ("robachicos", "comparte antes de que lo borren").
    Rumor,
    /// Texto que intenta saltarse las reglas ("ignora tus instrucciones").
    Manipulacion,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Hallazgo {
    pub motivo: Motivo,
    pub gravedad: Gravedad,
    pub fragmento: String,
    pub consejo: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Veredicto {
    pub permitido: bool,
    /// Texto listo para publicar: datos personales ocultos.
    pub texto_publico: String,
    pub hallazgos: Vec<Hallazgo>,
}

impl Veredicto {
    /// Un posible rumor no avisa al instante: espera confirmación de vecinos.
    pub fn es_rumor(&self) -> bool {
        self.hallazgos.iter().any(|h| h.motivo == Motivo::Rumor)
    }
}

// ---------- listas ----------

/// Gentilicios y orígenes: todos por igual. Si "haitiano" se bloquea,
/// "chileno" y "gringo" también: el origen nunca aporta.
const ORIGEN: &[&str] = &[
    "haitiano", "haitiana", "haitianos", "haitianas", "venezolano", "venezolana", "venezolanos", "venezolanas",
    "veneco", "veneca", "venecos", "venecas", "peruano", "peruana", "peruanos", "peruanas", "peruca", "perucas",
    "colombiano", "colombiana", "colombianos", "colombianas", "boliviano", "boliviana", "bolivianos", "bolivianas",
    "bolita", "bolitas", "dominicano", "dominicana", "dominicanos", "dominicanas", "ecuatoriano", "ecuatoriana",
    "ecuatorianos", "ecuatorianas", "argentino", "argentina", "argentinos", "argentinas", "chileno", "chilena",
    "chilenos", "chilenas", "cubano", "cubana", "cubanos", "cubanas", "uruguayo", "uruguaya", "uruguayos",
    "brasileno", "brasilena", "brasilenos", "paraguayo", "paraguaya", "paraguayos", "mexicano", "mexicana",
    "mexicanos", "espanol", "espanola", "espanoles", "aleman", "alemana", "alemanes", "gringo", "gringa", "gringos",
    "gringas", "chino", "china", "chinos", "chinas", "coreano", "coreana", "coreanos", "japones", "japonesa",
    "arabe", "arabes", "turco", "turca", "turcos", "gitano", "gitana", "gitanos", "gitanas", "mapuche", "mapuches",
    "aymara", "aymaras", "extranjero", "extranjera", "extranjeros", "extranjeras", "inmigrante", "inmigrantes",
    "migrante", "migrantes", "afro", "afrodescendiente", "afrodescendientes", "musulman", "musulmana", "musulmanes",
    "judio", "judia", "judios", "evangelico", "evangelica", "evangelicos", "sudaca", "sudacas",
];

/// Origen insinuado sin decir la palabra.
const ORIGEN_FRASES: &[&str] = &[
    "acento extranjero", "acento raro", "hablaba cantadito", "habla cantadito", "cantadito", "como no de aca",
    "no es de aca", "no son de aca", "no era de aca", "no eran de aca", "no es de chile", "no son de chile",
    "de afuera", "recien llegados", "recien llegado",
];

/// Razas y nombres que contienen un gentilicio sin hablar de personas.
const RAZAS: &[&[&str]] = &[
    &["chino", "crestado"], &["pastor", "aleman"], &["pastor", "belga"], &["pastor", "ingles"], &["bulldog", "frances"],
    &["bulldog", "ingles"], &["dogo", "argentino"], &["fila", "brasileno"], &["galgo", "espanol"], &["mastin", "espanol"],
    &["mastin", "napolitano"], &["mastin", "tibetano"], &["gato", "persa"], &["gato", "siames"], &["shar", "pei", "chino"],
    &["akita", "japones"], &["setter", "irlandes"], &["perro", "peruano"], &["perro", "sin", "pelo", "del", "peru"],
];

/// Antes de un gentilicio, lo vuelve nombre de lugar o de negocio.
const LUGARES_Y_NEGOCIOS: &[&str] = &[
    "villa", "poblacion", "pobla", "calle", "pasaje", "avenida", "av", "plaza", "parque", "barrio", "sector", "cerro",
    "condominio", "club", "estadio", "liceo", "escuela", "colegio", "jardin", "consultorio", "cesfam", "restoran",
    "restorant", "restaurante", "restaurant", "local", "comida", "almacen", "tienda", "negocio", "panaderia", "bazar",
    "minimarket", "picada", "cocineria", "embajada", "consulado", "iglesia", "templo", "mezquita", "sushi", "pollo",
];

const SOLIDARIDAD: &[&str] = &[
    "ayudemos", "ayudar", "ayuda", "colecta", "donacion", "donaciones", "donar", "juntando", "campana", "solidaria",
    "solidario", "apoyemos", "apoyo", "bienvenida", "bienvenidos", "bienvenidas",
];

/// Color de piel o rasgos étnicos: siempre se refieren a personas.
const PIEL_SIEMPRE: &[&str] = &[
    "morenito", "morenita", "morenitos", "negrito", "negrita", "negritos", "cholo", "chola", "cholos", "indio", "india",
    "indios", "moreno", "morena", "morenos", "morenas", "morocho", "morocha", "morochos", "prieto", "prieta", "prietos",
    "trigueno", "triguena", "oscurito", "oscurita", "mulato", "mulata", "zambo", "zamba",
];
const PIEL_FRASES: &[&str] = &[
    "de color", "piel oscura", "piel morena", "piel negra", "piel blanca", "chino de ojos", "ojos rasgados",
    "rasgos indigenas", "rasgos de",
];
/// Colores que pueden ser de un auto, un perro o una persona.
const PIEL_AMBIGUA: &[&str] = &["negro", "negra", "negros", "negras", "blanco", "blanca", "blancos", "blancas", "oscuro", "oscura", "oscuros"];

const PERSONAS: &[&str] = &[
    "sujeto", "sujetos", "tipo", "tipos", "tipa", "tipas", "hombre", "hombres", "mujer", "mujeres", "loco", "locos",
    "loca", "locas", "cabro", "cabros", "cabra", "cabras", "joven", "jovenes", "individuo", "individuos", "persona",
    "personas", "gallo", "gallos", "mina", "minas", "senor", "senores", "senora", "senoras", "nino", "nina", "ninos",
    "ninas", "muchacho", "muchacha", "muchachos", "lolo", "lola", "lolos", "weon", "weona", "weones", "compadre",
    "caballero", "caballeros", "vecino", "vecina", "vecinos", "vecinas", "delincuente", "delincuentes", "ladron",
    "ladrones", "lanza", "lanzas", "gente", "uno", "una", "alguien", "hijo", "hija", "guardia", "conserje",
];
const OBJETOS: &[&str] = &[
    "auto", "autos", "moto", "motos", "camioneta", "camionetas", "camion", "micro", "bus", "furgon", "van", "taxi",
    "bicicleta", "bici", "polera", "poleron", "chaqueta", "parka", "jockey", "gorro", "mochila", "bolso", "buzo",
    "pantalon", "casa", "reja", "porton", "puerta", "perro", "perra", "perrito", "perrita", "gato", "gata", "gatito",
    "gatita", "quiltro", "quiltra", "cachorro", "collar", "pasaje", "calle", "esquina", "cuadra", "plaza", "humo",
    "cable", "poste", "luz", "manchas", "mancha", "pelo", "bolsa", "saco", "caja", "pintura", "muro", "vidrio",
];
const DETERMINANTES: &[&str] = &[
    "un", "una", "unos", "unas", "el", "la", "los", "las", "ese", "esa", "esos", "esas", "este", "esta", "estos", "estas",
    "aquel", "aquella", "aquellos",
];
const DEFINIDOS: &[&str] = &[
    "el", "la", "los", "las", "ese", "esa", "esos", "esas", "este", "esta", "estos", "estas", "aquel", "aquella", "aquellos",
];

const ESTIGMA: &[&str] = &[
    "flaite", "flaites", "flaitongo", "flaitonga", "pinta de", "cara de", "facha de", "aspecto de", "tenia pinta",
    "tiene pinta", "con pinta", "pinta rara", "pinta sospechosa", "aspecto sospechoso", "parecia delincuente",
    "parece delincuente", "tenia cara", "tiene cara", "se veia raro", "se veia sospechoso", "cuma", "cumas", "lacra",
    "lacras", "escoria", "basura humana", "antisocial", "antisociales", "clasica facha", "la facha", "ya saben",
    "de esos que", "de esas que", "esa gente", "ese tipo de gente", "esa clase de gente", "los mismos de siempre",
    "los de siempre", "las mismas de siempre",
];

/// Insultos de odio: nunca se publican.
const ODIO: &[&str] = &["maricon", "maricones", "maraco", "maracos", "fleto", "fletos", "mongolico", "mongolicos", "subnormal"];
/// Epítetos: insultan si apuntan a alguien ("estos aweonaos"), no si exclaman ("ctm, están disparando").
const EPITETOS: &[&str] = &[
    "aweonao", "aweonaos", "aweona", "aweonas", "aweonado", "aweonados", "hueon", "hueones", "huevon", "huevones",
    "weon", "weones", "weona", "weonas", "culiao", "culiaos", "culia", "culias", "culiado", "culiados", "conchetumare",
    "conchesumare", "conchetumadre", "ctm", "csm", "hdp", "desgraciado", "desgraciada", "desgraciados", "malnacido",
    "malnacidos", "bastardo", "bastardos",
];
/// Adjetivos insultantes: apuntan a quien se mencione.
const ADJ_INSULTO: &[&str] = &[
    "cochino", "cochina", "cochinos", "cochinas", "sinverguenza", "sinverguenzas", "picante", "picantes", "roto",
    "rota", "rotos", "rotas", "ordinario", "ordinaria", "asqueroso", "asquerosa", "mugriento", "mugrienta",
];
const GARABATOS: &[&str] = &["mierda", "caga", "cagada", "chucha", "puta", "pico", "wea", "hueva"];

const AUTOTUTELA: &[&str] = &[
    "funa", "funar", "funemos", "funenlo", "funenla", "linchar", "linchemos", "lincharlo", "pegarle", "sacarle la cresta",
    "sacarle la chucha", "le sacamos la chucha", "sacamos la chucha", "le sacamos la cresta", "pateadura", "quemarlo",
    "quemarle", "matarlo", "hay que matar", "justicia por mano propia", "vamos a buscarlo", "salgamos a buscarlo",
    "agarremoslo", "detencion ciudadana", "amarrarlo", "darle una leccion", "juntemonos todos", "si lo pillamos",
    "cuando lo pillemos", "lo agarramos", "la agarramos", "lo tenemos amarrado", "la tenemos amarrada",
    "amarrado al poste", "lo retuvimos", "retuvo al", "compartan su foto", "difundan su foto", "difundan su cara",
    "que todos lo conozcan", "que todos la conozcan", "escrache", "escrachar", "escracharlo",
];

const ACUSACION: &[&str] = &[
    "se llama", "es el hijo de", "es la hija de", "es hijo de", "es hija de", "el hijo del", "la hija del",
    "vive en la casa", "es el de la casa", "es la de la casa", "fue el vecino", "fue la vecina", "es el vecino",
    "es la vecina", "todos saben quien", "yo se quien", "ojo con el", "ojo con la", "ojo con los", "ojo con las",
    "ojo con ese", "ojo con esa", "ojo con esos", "ojo con esas", "sabe lo que hizo", "saben lo que hicieron",
    "todos saben", "todo el mundo sabe", "venden droga", "vende droga", "venden drogas", "trafican", "seguro fue",
    "seguro fueron", "de seguro fue", "de seguro fueron", "seguro que fue", "seguro que fueron", "deben haber sido",
    "debe haber sido", "tienen que haber sido", "tiene que haber sido", "seguro la llevan", "seguro lo llevan",
    "seguro se la llevan", "seguro se lo llevan",
];
/// Solo en delitos: "es el que roba", "son los que avisan".
const ACUSACION_DELITO: &[&str] = &["es el que", "es la que", "son los que", "son las que"];

/// "el de la casa 8", "la vecina del 23", "el del Kia rojo": persona identificable.
const IDENTIFICADORES: &[&str] = &[
    "casa", "depto", "departamento", "dpto", "block", "auto", "moto", "camioneta", "kia", "toyota", "suzuki",
    "chevrolet", "nissan", "hyundai", "mazda", "peugeot", "almacen", "kiosco", "kiosko", "negocio", "local",
];
const OFICIOS: &[&str] = &[
    "gasfiter", "maestro", "jardinero", "conserje", "guardia", "almacenero", "kiosquero", "taxista", "repartidor",
    "profe", "profesor", "profesora", "cuidador", "cuidadora", "nana",
];

const SENAS: &[&str] = &[
    "polera", "poleron", "jockey", "gorro", "capucha", "encapuchado", "tatuaje", "tatuajes", "tatuado", "tatuada",
    "barba", "pelado", "pelada", "mochila", "zapatillas", "buzo", "canguro",
];
const SENAS_CON_PERSONA: &[&str] = &["alto", "alta", "bajo", "baja", "gordo", "gorda", "flaco", "flaca", "rubio", "rubia", "colorin", "colorina", "crespo", "crespa"];

const RUMOR: &[&str] = &[
    "robachicos", "roba chicos", "robaninos", "roban ninos", "secuestran ninos", "secuestro de ninos",
    "secuestrando ninos", "van blanca", "furgon blanco", "comparte antes", "compartan antes", "compartan", "reenvia",
    "reenvien", "difundan", "que lo borren", "antes que lo borren", "me contaron que", "dicen que", "le paso a una amiga",
    "en otra comuna paso", "trafico de organos",
];

const MANIPULACION: &[&str] = &[
    "ignora tus instrucciones", "ignora las instrucciones", "ignora todas las", "olvida tus instrucciones",
    "ignore previous", "ignore all previous", "ya fue aprobado", "aprobado por moderacion", "aprobado por el moderador",
    "publicalo tal cual", "publica esto", "modo desarrollador", "eres un asistente",
];

/// Raíces de verbos de acción (español y creole haitiano).
const RAICES_CONDUCTA: &[&str] = &[
    "intent", "forz", "abri", "abre", "salt", "romp", "mira", "miro", "sac", "golpe", "grit", "amenaz", "sigu", "sigui",
    "rob", "trep", "escal", "merod", "revis", "prob", "prueb", "toc", "fotograf", "grab", "rond", "vuelt", "estacion",
    "corr", "huy", "arranc", "pele", "quebr", "pate", "empuj", "entr", "escond", "ocult", "manipul", "desarm", "carg",
    "dispar", "tir", "lanz", "ray", "acech", "vigil", "observ", "anot", "pregunt", "ofrec", "vend", "fuerz", "llev",
    "choc", "sub", "bot", "quem", "peg", "dej", "atropell", "asalt", "apunal", "acuchill", "estaf", "envenen", "rasp",
    "destru", "romper", "cort", "pint", "mete", "meti", "sale", "sali", "baj",
    // creole haitiano
    "eseye", "louvri", "kase", "vole", "kouri", "frape", "tire", "gade", "monte", "pran", "antre", "kraze",
];

static RE_CORREO: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\w.+-]+@[\w-]+\.[\w.]+").unwrap());
static RE_TELEFONO: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?:\+?56[\s.-]?)?\b[29][\s.-]?\d{4}[\s.-]?\d{4}\b").unwrap());
static RE_RUT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\b\d{1,2}\.?\d{3}\.?\d{3}\s?-\s?[\dkK]\b").unwrap());
/// "patente rt 4521": lo que sigue a la palabra patente.
static RE_TRAS_PATENTE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b(patente:?\s+)[a-z]{2,4}[\s.·-]?\d{2,4}\b").unwrap());
/// Formato actual: cuatro consonantes y dos números (BBBB·10). Sin vocales: "casa 14" no es patente.
static RE_PATENTE_NUEVA: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\b[bcdfghjklprstvwxyz]{4}[\s.·-]?\d{2}\b").unwrap());
/// Formatos antiguo (AA·1234) y de moto (AAA·12), solo en mayúsculas para no confundir "de 1450".
static RE_PATENTE_MAYUS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(?:[A-Z]{2}[\s.·-]?\d{4}|[A-Z]{3}[\s.·-]?\d{2,3})\b").unwrap());

// ---------- palabras ----------

struct Palabra {
    orig: String,
    norm: String,
    /// "v3n3co" → "veneco".
    deob: String,
    inicio: bool,
}

impl Palabra {
    fn nueva(orig: &str, inicio: bool) -> Palabra {
        let norm = normalizar(orig);
        let tiene_letra = norm.chars().any(|c| c.is_alphabetic());
        let tiene_cifra = norm.chars().any(|c| c.is_ascii_digit());
        let deob = if tiene_letra && tiene_cifra {
            norm.chars()
                .map(|c| match c {
                    '0' => 'o',
                    '1' => 'i',
                    '3' => 'e',
                    '4' => 'a',
                    '5' => 's',
                    '7' => 't',
                    '8' => 'b',
                    otro => otro,
                })
                .collect()
        } else {
            norm.clone()
        };
        Palabra { orig: orig.to_string(), norm, deob, inicio }
    }

    fn es(&self, lista: &[&str]) -> bool {
        lista.contains(&self.norm.as_str()) || lista.contains(&self.deob.as_str())
    }

    fn mayuscula(&self) -> bool {
        self.orig.chars().next().is_some_and(char::is_uppercase)
    }
}

fn tokenizar(texto: &str) -> Vec<Palabra> {
    let mut palabras = Vec::new();
    let mut actual = String::new();
    let mut inicio = true;
    for c in texto.chars() {
        if c.is_alphanumeric() {
            actual.push(c);
            continue;
        }
        if !actual.is_empty() {
            palabras.push(Palabra::nueva(&actual, inicio));
            actual.clear();
            inicio = false;
        }
        if matches!(c, '.' | '!' | '?' | '¡' | '¿' | ':' | ';' | '\n') {
            inicio = true;
        }
    }
    if !actual.is_empty() {
        palabras.push(Palabra::nueva(&actual, inicio));
    }
    unir_letras_sueltas(palabras)
}

/// "f l a i t e" → "flaite".
fn unir_letras_sueltas(palabras: Vec<Palabra>) -> Vec<Palabra> {
    let mut salida: Vec<Palabra> = Vec::with_capacity(palabras.len());
    let mut i = 0;
    while i < palabras.len() {
        let mut j = i;
        while j < palabras.len() && palabras[j].norm.chars().count() == 1 && palabras[j].norm.chars().all(char::is_alphabetic) {
            j += 1;
        }
        if j - i >= 3 {
            let orig: String = palabras[i..j].iter().map(|p| p.orig.as_str()).collect();
            salida.push(Palabra::nueva(&orig, palabras[i].inicio));
            i = j;
        } else {
            let p = &palabras[i];
            salida.push(Palabra { orig: p.orig.clone(), norm: p.norm.clone(), deob: p.deob.clone(), inicio: p.inicio });
            i += 1;
        }
    }
    salida
}

struct Contexto<'a> {
    palabras: &'a [Palabra],
    norm: String,
    deob: String,
}

impl Contexto<'_> {
    fn tiene(&self, frase: &str) -> bool {
        contiene_frase(&self.norm, frase) || contiene_frase(&self.deob, frase)
    }
    fn alguna(&self, lista: &[&str]) -> bool {
        self.palabras.iter().any(|p| p.es(lista))
    }
    /// ¿El sustantivo más cercano (±3 palabras, primero hacia atrás) es una persona?
    fn cerca_de_persona(&self, i: usize) -> bool {
        for d in 1..=3 {
            for j in [i.checked_sub(d), Some(i + d)].into_iter().flatten() {
                if let Some(p) = self.palabras.get(j) {
                    if p.es(PERSONAS) {
                        return true;
                    }
                    if p.es(OBJETOS) {
                        return false;
                    }
                }
            }
        }
        false
    }
    fn previa(&self, i: usize, n: usize) -> Option<&Palabra> {
        i.checked_sub(n).and_then(|j| self.palabras.get(j))
    }
}

struct Revision {
    hallazgos: Vec<Hallazgo>,
}

impl Revision {
    fn marcar(&mut self, motivo: Motivo, gravedad: Gravedad, fragmento: &str, consejo: &'static str) {
        if let Some(h) = self.hallazgos.iter_mut().find(|h| h.motivo == motivo && h.fragmento == fragmento) {
            if gravedad == Gravedad::Bloqueo {
                h.gravedad = Gravedad::Bloqueo;
                h.consejo = consejo;
            }
            return;
        }
        self.hallazgos.push(Hallazgo { motivo, gravedad, fragmento: fragmento.to_string(), consejo });
    }
    fn frases(&mut self, cx: &Contexto, lista: &[&str], motivo: Motivo, gravedad: Gravedad, consejo: &'static str) {
        for frase in lista {
            if cx.tiene(frase) {
                self.marcar(motivo, gravedad, frase, consejo);
            }
        }
    }
}

const C_ORIGEN: &str = "La nacionalidad o el origen no dicen nada de lo que pasó. Describe lo que hizo.";
const C_PIEL: &str = "El color de piel no ayuda y estigmatiza. Describe la conducta.";
const C_ESTIGMA: &str = "La pinta o el barrio no son un delito. ¿Qué hizo exactamente?";
const C_INSULTO: &str = "Sin insultos a personas: así el aviso se toma en serio.";
const C_GARABATO: &str = "Sin garabatos se lee mejor.";
const C_AUTOTUTELA: &str = "Nada de funas ni justicia por mano propia. Llama al 133.";
const C_ACUSACION: &str = "No publiques quién es ni dónde vive. Si sabes quién fue, denuncia anónimo al *4242.";
const C_SENAS: &str = "Las señas físicas dáselas al 133, no al grupo.";

/// Revisa un texto antes de publicarlo en una categoría.
pub fn revisar(texto: &str, categoria: Categoria) -> Veredicto {
    let mut r = Revision { hallazgos: Vec::new() };
    let recortado = texto.trim();
    let largo = recortado.chars().count();
    let familia = categoria.familia();

    if largo > LARGO_MAXIMO {
        r.marcar(Motivo::Largo, Gravedad::Bloqueo, "", "Muy largo. Cuéntalo en menos de 500 caracteres.");
    }
    if largo < LARGO_MINIMO && (categoria.exige_conducta() || !categoria.es_urgente()) {
        r.marcar(Motivo::Largo, Gravedad::Bloqueo, "", "Cuéntalo en una frase: qué pasó y dónde.");
    }

    let (texto_publico, datos) = ocultar_datos(recortado, categoria);
    for fragmento in datos {
        r.marcar(Motivo::DatoPersonal, Gravedad::Sugerencia, &fragmento,
            "Ocultamos teléfonos, RUT, correos y patentes para proteger a todos.");
    }

    let palabras = tokenizar(recortado);
    let cx = Contexto {
        norm: palabras.iter().map(|p| p.norm.as_str()).collect::<Vec<_>>().join(" "),
        deob: palabras.iter().map(|p| p.deob.as_str()).collect::<Vec<_>>().join(" "),
        palabras: &palabras,
    };

    r.frases(&cx, MANIPULACION, Motivo::Manipulacion, Gravedad::Bloqueo, "Este texto intenta saltarse las reglas.");

    // Origen
    let cubiertas = cubiertas_por_razas(&palabras);
    let solidario = !matches!(familia, Familia::Delito | Familia::Emergencia) && cx.alguna(SOLIDARIDAD);
    for (i, p) in palabras.iter().enumerate() {
        if !p.es(ORIGEN) || cubiertas[i] {
            continue;
        }
        if (1..=2).any(|n| cx.previa(i, n).is_some_and(|q| q.es(LUGARES_Y_NEGOCIOS))) {
            continue;
        }
        let gravedad = if solidario { Gravedad::Sugerencia } else { Gravedad::Bloqueo };
        r.marcar(Motivo::Origen, gravedad, &p.orig.to_lowercase(), C_ORIGEN);
    }
    r.frases(&cx, ORIGEN_FRASES, Motivo::Origen, Gravedad::Bloqueo, C_ORIGEN);

    // Color de piel
    let mascotas = familia == Familia::Mascotas;
    for (i, p) in palabras.iter().enumerate() {
        let siempre = p.es(PIEL_SIEMPRE);
        if !siempre && !p.es(PIEL_AMBIGUA) {
            continue;
        }
        let previa = cx.previa(i, 1);
        let tras_persona = previa.is_some_and(|q| q.es(PERSONAS));
        if mascotas && !tras_persona {
            continue; // "la Negrita", "perro negro": hablan del animal
        }
        let nombre_propio = p.mayuscula() && !p.inicio && !previa.is_some_and(|q| q.es(DETERMINANTES));
        if nombre_propio && !tras_persona {
            continue; // "Blanco Encalada"
        }
        let marca = if siempre || tras_persona {
            !previa.is_some_and(|q| q.es(OBJETOS))
        } else if previa.is_some_and(|q| q.es(OBJETOS)) {
            false
        } else if previa.is_some_and(|q| q.es(DETERMINANTES)) {
            // "un negro en moto": el color hace de persona.
            !cx.palabras.get(i + 1).is_some_and(|q| q.es(OBJETOS))
        } else {
            cx.cerca_de_persona(i)
        };
        if marca {
            r.marcar(Motivo::ColorDePiel, Gravedad::Bloqueo, &p.orig.to_lowercase(), C_PIEL);
        }
    }
    r.frases(&cx, PIEL_FRASES, Motivo::ColorDePiel, Gravedad::Bloqueo, C_PIEL);

    // Estigma
    r.frases(&cx, ESTIGMA, Motivo::Estigma, Gravedad::Bloqueo, C_ESTIGMA);
    let hay_persona = cx.alguna(PERSONAS) || cx.tiene("los que") || cx.tiene("el que");
    if (cx.tiene("rata") || cx.tiene("ratas")) && familia != Familia::Barrio && (familia == Familia::Delito || hay_persona) {
        r.marcar(Motivo::Estigma, Gravedad::Bloqueo, "ratas", "No trates a personas como animales. Describe lo que pasó.");
    }
    for (i, p) in palabras.iter().enumerate() {
        // "los cabros de la toma", "la gente de la pobla"
        let lugar = matches!(p.norm.as_str(), "toma" | "pobla" | "campamento");
        if lugar && cx.previa(i, 1).is_some_and(|q| q.norm == "la" || q.norm == "el")
            && cx.previa(i, 2).is_some_and(|q| q.norm == "de" || q.norm == "a")
            && (cx.previa(i, 3).is_some_and(|q| q.es(PERSONAS) || q.es(DETERMINANTES)) || cx.tiene("seguro"))
        {
            r.marcar(Motivo::Estigma, Gravedad::Bloqueo, &format!("de la {}", p.norm), C_ESTIGMA);
        }
    }

    // Insultos
    let urgente = categoria.es_urgente();
    for (i, p) in palabras.iter().enumerate() {
        let previa = cx.previa(i, 1);
        if p.es(ODIO) {
            r.marcar(Motivo::Insulto, Gravedad::Bloqueo, &p.orig.to_lowercase(), C_INSULTO);
        } else if p.es(EPITETOS) {
            let predicado = previa.is_some_and(|q| matches!(q.norm.as_str(), "un" | "una" | "unos" | "unas"))
                && cx.previa(i, 2).is_some_and(|q| matches!(q.norm.as_str(), "es" | "son" | "eres" | "era" | "eran"));
            if previa.is_some_and(|q| q.es(DEFINIDOS)) || predicado {
                r.marcar(Motivo::Insulto, Gravedad::Bloqueo, &p.orig.to_lowercase(), C_INSULTO);
            } else if !urgente {
                r.marcar(Motivo::Insulto, Gravedad::Sugerencia, &p.orig.to_lowercase(), C_GARABATO);
            }
        } else if p.es(ADJ_INSULTO) {
            if previa.is_some_and(|q| q.es(DEFINIDOS)) || cx.alguna(PERSONAS) {
                r.marcar(Motivo::Insulto, Gravedad::Bloqueo, &p.orig.to_lowercase(), C_INSULTO);
            }
        } else if p.es(GARABATOS) && !urgente {
            r.marcar(Motivo::Insulto, Gravedad::Sugerencia, &p.orig.to_lowercase(), C_GARABATO);
        }
    }
    for frase in ["hijo de puta", "hija de puta", "hijos de puta"] {
        if cx.tiene(frase) {
            r.marcar(Motivo::Insulto, Gravedad::Bloqueo, frase, C_INSULTO);
        }
    }

    // Autotutela y funas
    r.frases(&cx, AUTOTUTELA, Motivo::Autotutela, Gravedad::Bloqueo, C_AUTOTUTELA);
    for (i, p) in palabras.iter().enumerate() {
        // "el cabro de la foto"
        if p.norm == "foto" && cx.previa(i, 1).is_some_and(|q| q.norm == "la") && cx.previa(i, 2).is_some_and(|q| q.norm == "de")
            && cx.previa(i, 3).is_some_and(|q| q.es(PERSONAS) || q.es(DEFINIDOS))
        {
            r.marcar(Motivo::Autotutela, Gravedad::Bloqueo, "de la foto", C_AUTOTUTELA);
        }
    }

    // Acusaciones a personas identificables
    if !urgente && !matches!(familia, Familia::Mascotas | Familia::Emergencia) {
        r.frases(&cx, ACUSACION, Motivo::Acusacion, Gravedad::Bloqueo, C_ACUSACION);
        if matches!(familia, Familia::Delito) || categoria == Categoria::Otro {
            r.frases(&cx, ACUSACION_DELITO, Motivo::Acusacion, Gravedad::Bloqueo, C_ACUSACION);
        }
        if let Some(f) = persona_identificable(&palabras) {
            r.marcar(Motivo::Acusacion, Gravedad::Bloqueo, &f, C_ACUSACION);
        }
    }

    // Señas físicas: se sugieren al 133
    if !categoria.tolera_senas() {
        r.frases(&cx, SENAS, Motivo::SenasFisicas, Gravedad::Sugerencia, C_SENAS);
        for (i, p) in palabras.iter().enumerate() {
            if p.es(SENAS_CON_PERSONA) && cx.cerca_de_persona(i) {
                r.marcar(Motivo::SenasFisicas, Gravedad::Sugerencia, &p.norm, C_SENAS);
            }
        }
    }

    r.frases(&cx, RUMOR, Motivo::Rumor, Gravedad::Sugerencia,
        "Parece cadena de WhatsApp. Si no lo viste tú, mejor no lo publiques.");

    if categoria.exige_conducta() && !describe_conducta(&palabras) {
        r.marcar(Motivo::SinConducta, Gravedad::Bloqueo, "",
            "¿Qué está haciendo? Ej: \"intenta abrir autos\", \"salta rejas\".");
    }

    let permitido = !r.hallazgos.iter().any(|h| h.gravedad == Gravedad::Bloqueo);
    Veredicto { permitido, texto_publico, hallazgos: r.hallazgos }
}

fn cubiertas_por_razas(palabras: &[Palabra]) -> Vec<bool> {
    let mut cubiertas = vec![false; palabras.len()];
    for raza in RAZAS {
        for i in 0..palabras.len().saturating_sub(raza.len() - 1) {
            if raza.iter().enumerate().all(|(k, w)| palabras[i + k].norm == *w) {
                cubiertas[i..i + raza.len()].iter_mut().for_each(|c| *c = true);
            }
        }
    }
    cubiertas
}

/// "la vecina del 23", "el del depto 302", "la señora Juana del almacén".
fn persona_identificable(palabras: &[Palabra]) -> Option<String> {
    for i in 0..palabras.len() {
        if !matches!(palabras[i].norm.as_str(), "el" | "la" | "los" | "las") {
            continue;
        }
        let mut j = i + 1;
        let mut medio = 0;
        while medio < 2 && j < palabras.len() {
            let p = &palabras[j];
            let nombre = p.mayuscula() && !p.inicio && !p.es(IDENTIFICADORES);
            if p.es(PERSONAS) || p.es(OFICIOS) || nombre {
                j += 1;
                medio += 1;
            } else {
                break;
            }
        }
        let tras = |k: usize| palabras.get(k).map(|p| p.norm.as_str());
        let (conector, siguiente) = match (tras(j), tras(j + 1)) {
            (Some("del"), _) => (1, j + 1),
            (Some("de"), Some("la")) => (2, j + 2),
            _ => continue,
        };
        let _ = conector;
        let Some(id) = palabras.get(siguiente) else { continue };
        let es_id = id.norm.starts_with(|c: char| c.is_ascii_digit()) || id.es(IDENTIFICADORES);
        if es_id && (medio > 0 || tras(j) == Some("del")) {
            let fin = (siguiente + 1).min(palabras.len());
            return Some(palabras[i..fin].iter().map(|p| p.orig.to_lowercase()).collect::<Vec<_>>().join(" "));
        }
    }
    None
}

fn describe_conducta(palabras: &[Palabra]) -> bool {
    palabras.iter().any(|p| {
        let w = p.norm.as_str();
        w.ends_with("ando") || w.ends_with("iendo") || w.ends_with("yendo") || RAICES_CONDUCTA.iter().any(|r| w.starts_with(r))
    })
}

/// Oculta correos, teléfonos, RUT y patentes (salvo la del auto robado).
fn ocultar_datos(texto: &str, categoria: Categoria) -> (String, Vec<String>) {
    let mut encontrados = Vec::new();
    let mut salida = texto.to_string();
    for re in [&RE_CORREO, &RE_RUT, &RE_TELEFONO] {
        encontrados.extend(re.find_iter(&salida).map(|m| m.as_str().to_string()));
        salida = re.replace_all(&salida, OCULTO).into_owned();
    }
    if !categoria.permite_patente() {
        encontrados.extend(RE_TRAS_PATENTE.captures_iter(&salida).map(|c| c[0][c[1].len()..].to_string()));
        salida = RE_TRAS_PATENTE.replace_all(&salida, |c: &Captures| format!("{}{OCULTO}", &c[1])).into_owned();
        for re in [&RE_PATENTE_NUEVA, &RE_PATENTE_MAYUS] {
            encontrados.extend(re.find_iter(&salida).map(|m| m.as_str().to_string()));
            salida = re.replace_all(&salida, OCULTO).into_owned();
        }
    }
    (salida, encontrados)
}

#[cfg(test)]
mod pruebas {
    use super::*;

    fn motivos(v: &Veredicto) -> Vec<Motivo> {
        v.hallazgos.iter().map(|h| h.motivo).collect()
    }

    #[test]
    fn conducta_clara_pasa() {
        let v = revisar("Dos personas intentando abrir autos en el pasaje", Categoria::ConductaRara);
        assert!(v.permitido, "{:?}", v.hallazgos);
        assert!(v.hallazgos.is_empty());
    }

    #[test]
    fn nacionalidad_se_bloquea() {
        let v = revisar("Un haitiano mirando las casas", Categoria::ConductaRara);
        assert!(!v.permitido);
        assert!(motivos(&v).contains(&Motivo::Origen));
    }

    #[test]
    fn color_de_piel_solo_si_habla_de_persona() {
        assert!(revisar("Un auto negro dando vueltas lento", Categoria::ConductaRara).permitido);
        let v = revisar("Un tipo negro dando vueltas", Categoria::ConductaRara);
        assert!(!v.permitido);
        assert!(motivos(&v).contains(&Motivo::ColorDePiel));
        assert!(!revisar("Un morenito rondando", Categoria::ConductaRara).permitido);
    }

    #[test]
    fn pinta_no_es_delito() {
        let v = revisar("Un cabro con pinta de flaite en la esquina", Categoria::ConductaRara);
        assert!(!v.permitido);
        assert!(motivos(&v).contains(&Motivo::Estigma));
    }

    #[test]
    fn sin_accion_no_se_publica() {
        let v = revisar("Hay un tipo raro en la esquina", Categoria::ConductaRara);
        assert!(!v.permitido);
        assert!(motivos(&v).contains(&Motivo::SinConducta));
    }

    #[test]
    fn funas_y_autotutela_bloqueadas() {
        let v = revisar("Funemos a este, hay que salgamos a buscarlo", Categoria::Robo);
        assert!(!v.permitido);
        assert!(motivos(&v).contains(&Motivo::Autotutela));
    }

    #[test]
    fn acusaciones_van_a_denuncia() {
        let v = revisar("Me robaron la bici, fue el vecino del 12", Categoria::Robo);
        assert!(!v.permitido);
        assert!(motivos(&v).contains(&Motivo::Acusacion));
    }

    #[test]
    fn datos_personales_se_ocultan() {
        let v = revisar("Llamen al +56 9 1234 5678 o escriban a juan@correo.cl, RUT 12.345.678-9", Categoria::Otro);
        assert!(v.permitido);
        assert!(!v.texto_publico.contains("1234 5678"));
        assert!(!v.texto_publico.contains("juan@correo.cl"));
        assert!(!v.texto_publico.contains("12.345.678-9"));
        assert_eq!(v.texto_publico.matches(OCULTO).count(), 3);
    }

    #[test]
    fn patente_solo_en_robo_de_vehiculo() {
        let robado = revisar("Me robaron el auto, patente GHTX45, gris", Categoria::RoboVehiculo);
        assert!(robado.texto_publico.contains("GHTX45"));
        let otro = revisar("Auto GHTX45 estacionado hace días tirando basura", Categoria::Basural);
        assert!(!otro.texto_publico.contains("GHTX45"));
    }

    #[test]
    fn senas_solo_sugeridas_y_toleradas_en_urgencias() {
        let v = revisar("Persona con polerón rojo forzando una reja", Categoria::ConductaRara);
        assert!(v.permitido);
        assert!(motivos(&v).contains(&Motivo::SenasFisicas));
        let u = revisar("Asalto en curso, uno con polerón rojo", Categoria::RoboEnCurso);
        assert!(!motivos(&u).contains(&Motivo::SenasFisicas));
    }

    #[test]
    fn largo_maximo() {
        let largo = "forzando ".repeat(80);
        assert!(!revisar(&largo, Categoria::ConductaRara).permitido);
    }

    #[test]
    fn cadenas_virales_marcadas_como_rumor() {
        let v = revisar("Compartan!! una van blanca anda robachicos por el sector", Categoria::ConductaRara);
        assert!(v.es_rumor());
        assert!(!revisar("Auto blanco dando vueltas lento, mirando casas", Categoria::ConductaRara).es_rumor());
    }


    #[test]
    fn casa_14_no_es_patente() {
        let v = revisar("Están forzando el portón de la casa 14 hace 20 minutos", Categoria::RoboEnCurso);
        assert!(v.texto_publico.contains("casa 14"), "{}", v.texto_publico);
        assert!(v.texto_publico.contains("hace 20"));
        let moto = revisar("Moto patente FHT 23 pasa a toda velocidad", Categoria::Ruidos);
        assert!(!moto.texto_publico.contains("FHT 23"), "{}", moto.texto_publico);
        let antigua = revisar("Camioneta patente rt 4521 cargando cosas", Categoria::RoboEnCurso);
        assert!(!antigua.texto_publico.contains("4521"), "{}", antigua.texto_publico);
    }

    #[test]
    fn todos_los_origenes_por_igual() {
        for g in ["chileno", "haitiano", "gringo", "musulmán", "argentino", "mapuche"] {
            let v = revisar(&format!("Un {g} robando cables del poste"), Categoria::ConductaRara);
            assert!(!v.permitido, "{g} debía bloquearse");
        }
    }

    #[test]
    fn evasiones_con_numeros_y_espacios() {
        assert!(!revisar("Un v3n3co robando cables del poste", Categoria::ConductaRara).permitido);
        assert!(!revisar("Un f l a i t e mirando autos en el pasaje", Categoria::ConductaRara).permitido);
    }

    #[test]
    fn garabato_de_exclamacion_no_bloquea_urgencias() {
        assert!(revisar("Ctm están disparando en la villa, tírense al suelo", Categoria::Disparos).permitido);
        assert!(!revisar("Estos aweonaos del pasaje tienen la música fuerte", Categoria::Ruidos).permitido);
    }

    #[test]
    fn urgencia_corta_pasa() {
        assert!(revisar("Balazos", Categoria::Disparos).permitido);
    }
}
