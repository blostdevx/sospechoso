//! Contraseñas: Argon2id (RFC 9106) con los parámetros de OWASP, NFKC,
//! largo mínimo 12 sin reglas de composición y una lista local de filtradas.
//! Nada se consulta a servicios externos.

use super::config::config;
use argon2::{Algorithm, Argon2, Params, Version};
use std::collections::HashSet;
use std::sync::OnceLock;
use unicode_normalization::UnicodeNormalization;

pub const MINIMO: usize = 12;
pub const MAXIMO: usize = 128;
/// OWASP Password Storage Cheat Sheet: m = 46 MiB, t = 1, p = 1 (Argon2id).
pub const PARAMS: (u32, u32, u32) = (47_104, 1, 1);

#[derive(Debug, PartialEq, Eq)]
pub enum Rechazo {
    Corta,
    Larga,
    Comun,
    ConUsuario,
}

impl Rechazo {
    pub fn mensaje(&self) -> &'static str {
        match self {
            Rechazo::Corta => "La contraseña debe tener al menos 12 caracteres. Una frase con espacios sirve y es más fácil de recordar.",
            Rechazo::Larga => "La contraseña puede tener hasta 128 caracteres.",
            Rechazo::Comun => "Esa contraseña aparece en filtraciones o es muy fácil de adivinar. Prueba con una frase tuya.",
            Rechazo::ConUsuario => "La contraseña no puede contener tu nombre de usuario.",
        }
    }
}

pub fn normalizar(s: &str) -> String {
    s.nfkc().collect()
}

fn lista() -> &'static HashSet<String> {
    static L: OnceLock<HashSet<String>> = OnceLock::new();
    L.get_or_init(|| {
        let mut l: HashSet<String> = include_str!("filtradas.txt")
            .lines()
            .map(str::trim)
            .filter(|x| !x.is_empty() && !x.starts_with('#'))
            .map(|x| normalizar(x).to_lowercase())
            .collect();
        // El operador puede sumar una lista más grande, local (por ejemplo, derivada de HIBP).
        if let Ok(ruta) = std::env::var("SOSPECHOSO_LISTA_CONTRASENAS")
            && let Ok(t) = std::fs::read_to_string(ruta.trim())
        {
            l.extend(t.lines().map(str::trim).filter(|x| !x.is_empty()).map(|x| normalizar(x).to_lowercase()));
        }
        l
    })
}

fn sin_leet(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '0' => 'o',
            '1' | '!' => 'i',
            '3' => 'e',
            '4' | '@' => 'a',
            '5' | '$' => 's',
            '7' => 't',
            c => c,
        })
        .collect()
}

const TECLADOS: [&str; 6] = [
    "1234567890123456789012345678901234567890",
    "0987654321098765432109876543210987654321",
    "qwertyuiopasdfghjklñzxcvbnmqwertyuiopasdfghjkl",
    "abcdefghijklmnopqrstuvwxyzabcdefghijklmnopqrstuvwxyz",
    "1qaz2wsx3edc4rfv5tgb6yhn7ujm8ik9ol0p",
    "qazwsxedcrfvtgbyhnujmikolp",
];

/// Regla de NIST SP 800-63B-4: largo, lista de comunes o filtradas, palabras del contexto.
pub fn evaluar(clave: &str, usuario: &str) -> Result<(), Rechazo> {
    let clave = normalizar(clave);
    let n = clave.chars().count();
    if n < MINIMO {
        return Err(Rechazo::Corta);
    }
    if n > MAXIMO {
        return Err(Rechazo::Larga);
    }
    let baja = clave.to_lowercase();
    let compacta: String = baja.chars().filter(|c| !c.is_whitespace()).collect();
    let l = lista();
    if l.contains(&baja) || l.contains(&compacta) {
        return Err(Rechazo::Comun);
    }
    // Núcleo: sin números ni signos al final o al comienzo (password2024!, 1990colocolo).
    let nucleo = compacta.trim_end_matches(|c: char| !c.is_alphabetic()).trim_start_matches(|c: char| c.is_ascii_digit());
    let nucleo_leet = sin_leet(nucleo);
    for x in [nucleo, nucleo_leet.as_str(), &sin_leet(&compacta)] {
        if x.chars().count() >= 4 && l.contains(x) {
            return Err(Rechazo::Comun);
        }
    }
    // Repeticiones y secuencias de teclado.
    let distintos: HashSet<char> = compacta.chars().collect();
    if distintos.len() <= 3 || TECLADOS.iter().any(|t| t.contains(compacta.as_str())) {
        return Err(Rechazo::Comun);
    }
    let mitad = compacta.len() / 2;
    if compacta.len().is_multiple_of(2) && compacta.is_char_boundary(mitad) && compacta[..mitad] == compacta[mitad..] && l.contains(&compacta[..mitad]) {
        return Err(Rechazo::Comun);
    }
    if ["sospechoso", "sosp3choso"].iter().any(|p| compacta.contains(p)) {
        return Err(Rechazo::Comun);
    }
    let u = normalizar(usuario).to_lowercase();
    if u.chars().count() >= 4 && compacta.contains(&u) {
        return Err(Rechazo::ConUsuario);
    }
    Ok(())
}

/// Hash guardado: sal de 128 bits, salida de 256, parámetros y pepper usados.
#[derive(Debug, Clone)]
pub struct Hash {
    pub sal: Vec<u8>,
    pub hash: Vec<u8>,
    pub params: String,
    pub pepper: String,
}

fn argon(params: (u32, u32, u32), secreto: Option<&[u8]>) -> Option<Argon2<'_>> {
    let p = Params::new(params.0, params.1, params.2, Some(32)).ok()?;
    match secreto {
        Some(s) => Argon2::new_with_secret(s, Algorithm::Argon2id, Version::V0x13, p).ok(),
        None => Some(Argon2::new(Algorithm::Argon2id, Version::V0x13, p)),
    }
}

fn leer_params(s: &str) -> Option<(u32, u32, u32)> {
    let mut it = s.split(',').map(|x| x.split_once('=').map(|(_, v)| v.parse::<u32>().ok()));
    Some((it.next()???, it.next()???, it.next()???))
}

/// Argon2id genérico (también para los códigos de recuperación).
pub fn derivar(texto: &[u8], sal: &[u8], params: (u32, u32, u32), secreto: Option<&[u8]>) -> Option<[u8; 32]> {
    let mut out = [0u8; 32];
    argon(params, secreto)?.hash_password_into(texto, sal, &mut out).ok()?;
    Some(out)
}

pub fn hashear(clave: &str) -> Hash {
    let sal = super::aleatorio::<16>().to_vec();
    let cfg = config();
    let (pid, secreto) = match &cfg.pepper {
        Some((id, p)) => (id.clone(), Some(&p[..])),
        None => (String::new(), None),
    };
    let hash = derivar(normalizar(clave).as_bytes(), &sal, PARAMS, secreto).expect("parámetros Argon2id válidos").to_vec();
    Hash { sal, hash, params: format!("m={},t={},p={}", PARAMS.0, PARAMS.1, PARAMS.2), pepper: pid }
}

/// Verifica en tiempo constante. Sin el pepper con que se guardó, falla.
pub fn verificar(clave: &str, h: &Hash) -> bool {
    let Some(params) = leer_params(&h.params) else { return false };
    let cfg = config();
    let secreto = if h.pepper.is_empty() {
        None
    } else {
        match &cfg.pepper {
            Some((id, p)) if *id == h.pepper => Some(&p[..]),
            _ => {
                tracing::error!("hay contraseñas guardadas con el pepper {} y no está configurado", h.pepper);
                verificar_falso();
                return false;
            }
        }
    };
    derivar(normalizar(clave).as_bytes(), &h.sal, params, secreto).is_some_and(|x| super::iguales(&x, &h.hash))
}

/// Mismo trabajo que una verificación real: para que no se note si la cuenta existe.
pub fn verificar_falso() {
    let _ = derivar(b"no-existe", &[0u8; 16], PARAMS, None);
}

/// Parámetros o pepper distintos a los actuales: se vuelve a hashear al entrar.
pub fn necesita_rehash(h: &Hash) -> bool {
    let pid = config().pepper.as_ref().map(|(id, _)| id.as_str()).unwrap_or("");
    leer_params(&h.params) != Some(PARAMS) || h.pepper != pid
}

/// Argon2id usa hasta 46 MiB: como mucho dos a la vez (contra agotar memoria).
pub fn turno() -> &'static tokio::sync::Semaphore {
    static S: OnceLock<tokio::sync::Semaphore> = OnceLock::new();
    S.get_or_init(|| tokio::sync::Semaphore::new(2))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn largo_sin_reglas_de_composicion() {
        assert_eq!(evaluar("corta", "ana"), Err(Rechazo::Corta));
        assert_eq!(evaluar(&"x".repeat(129), "ana"), Err(Rechazo::Larga));
        // Sin mayúsculas, números ni signos obligatorios: una frase basta.
        assert!(evaluar("el perro de la vecina ladra", "ana").is_ok());
        assert!(evaluar("micasaesazulmarino", "ana").is_ok());
        // Cuenta caracteres, no bytes: 12 letras con tilde pasan.
        assert!(evaluar("ñandúcóndorpúma", "ana").is_ok());
    }

    #[test]
    fn rechaza_comunes_filtradas_y_patrones() {
        for p in [
            "password1234", "P@ssw0rd2024!", "contraseña123", "123456789012", "qwertyuiop12", "1qaz2wsx3edc", "aaaaaaaaaaaa",
            "colocolo1234", "abababababab", "sospechoso2025", "Gonzalez1990", "iloveyou1234", "teamomucho2024",
        ] {
            assert_eq!(evaluar(p, "ana"), Err(Rechazo::Comun), "{p}");
        }
        assert_eq!(evaluar("rodrigo-cuenta-larga", "rodrigo"), Err(Rechazo::ConUsuario));
    }

    #[test]
    fn hash_y_verificacion() {
        let h = hashear("una frase bien larga");
        assert_eq!(h.sal.len(), 16);
        assert_eq!(h.hash.len(), 32);
        assert!(verificar("una frase bien larga", &h));
        assert!(!verificar("una frase bien largA", &h));
        // NFKC: la ligadura «ﬁ» equivale a «fi».
        let h2 = hashear("ﬁlo de la navaja oxidada");
        assert!(verificar("filo de la navaja oxidada", &h2));
        assert!(!necesita_rehash(&h));
        let viejo = Hash { params: "m=19456,t=2,p=1".into(), ..h };
        assert!(necesita_rehash(&viejo));
    }
}
