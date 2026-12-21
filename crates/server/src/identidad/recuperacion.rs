//! Códigos de recuperación: 10, de un solo uso, de 80 bits cada uno.
//!
//! Se guardan con Argon2id (sal propia y la subclave «recuperacion» como
//! secreto), como pide NIST para secretos de menos de 112 bits. Para no
//! calcular 10 Argon2 por intento, cada fila guarda una pista de 16 bits
//! (HMAC con otra subclave): se verifica solo la fila que calza.

use super::config::Llaves;
use super::contrasena::derivar;

pub const CANTIDAD: usize = 10;
pub const LARGO: usize = 16;
/// Base32 de Crockford: sin I, L, O ni U.
const ALFABETO: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";
/// OWASP: m = 19 MiB, t = 2, p = 1 (los códigos ya tienen 80 bits al azar).
pub const PARAMS: (u32, u32, u32) = (19_456, 2, 1);

pub struct Guardado {
    pub pista: i64,
    pub sal: Vec<u8>,
    pub hash: Vec<u8>,
    pub clave_id: String,
}

pub fn generar() -> Vec<String> {
    (0..CANTIDAD)
        .map(|_| {
            let b = super::aleatorio::<LARGO>();
            b.iter().map(|x| ALFABETO[(x & 31) as usize] as char).collect()
        })
        .collect()
}

/// Para mostrar: XXXX-XXXX-XXXX-XXXX.
pub fn mostrar(c: &str) -> String {
    c.as_bytes().chunks(4).map(|x| String::from_utf8_lossy(x).into_owned()).collect::<Vec<_>>().join("-")
}

/// Acepta minúsculas, espacios y guiones; O se lee como 0 e I o L como 1.
pub fn normalizar(entrada: &str) -> Option<String> {
    let s: String = entrada
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        })
        .collect();
    (s.len() == LARGO && s.bytes().all(|b| ALFABETO.contains(&b))).then_some(s)
}

pub fn pista(llaves: &Llaves, clave_id: &str, codigo: &str) -> Option<i64> {
    let k = llaves.derivar(clave_id, "recuperacion-pista")?;
    let h = super::hmac256(&k[..], &[codigo.as_bytes()]);
    Some(u16::from_be_bytes([h[0], h[1]]) as i64)
}

pub fn guardar(llaves: &Llaves, codigo: &str) -> Guardado {
    let id = llaves.activa().to_string();
    let sal = super::aleatorio::<16>().to_vec();
    let k = llaves.derivar_activa("recuperacion");
    let hash = derivar(codigo.as_bytes(), &sal, PARAMS, Some(&k[..])).expect("parámetros válidos").to_vec();
    Guardado { pista: pista(llaves, &id, codigo).expect("clave activa"), sal, hash, clave_id: id }
}

pub fn calza(llaves: &Llaves, codigo: &str, g: &Guardado) -> bool {
    let Some(k) = llaves.derivar(&g.clave_id, "recuperacion") else { return false };
    derivar(codigo.as_bytes(), &g.sal, PARAMS, Some(&k[..])).is_some_and(|h| super::iguales(&h, &g.hash))
}

/// Mismo costo que `calza` cuando ninguna pista coincide.
pub fn calza_falso() {
    let _ = derivar(b"0000000000000000", &[0u8; 16], PARAMS, Some(&[0u8; 32]));
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn genera_normaliza_y_verifica() {
        let llaves = Llaves::leer(&crate::identidad::config::generar("k1")).unwrap();
        let codigos = generar();
        assert_eq!(codigos.len(), 10);
        assert!(codigos.iter().all(|c| c.len() == 16));
        let c = &codigos[0];
        let g = guardar(&llaves, c);
        let escrito = mostrar(c).to_lowercase();
        let leido = normalizar(&escrito).unwrap();
        assert!(calza(&llaves, &leido, &g));
        assert!(!calza(&llaves, &codigos[1], &g));
        assert_eq!(normalizar("abc"), None);
        assert_eq!(normalizar("OOOO-IIII-LLLL-2222").as_deref(), Some("0000111111112222"));
    }
}
