//! TOTP de RFC 6238 (HMAC-SHA1, 6 dígitos, pasos de 30 s): lo que entienden
//! todas las apps de autenticación. Ventana mínima (un paso antes o después) y
//! sin reuso: cada código se acepta una sola vez (se guarda el último paso).

use hmac::{KeyInit, Mac};

pub const PASO: i64 = 30;
pub const DIGITOS: u32 = 6;
pub const VENTANA: i64 = 1;
pub const LARGO_SECRETO: usize = 20;

/// HOTP de RFC 4226 con truncado dinámico.
pub fn hotp(secreto: &[u8], contador: u64, digitos: u32) -> u32 {
    let mut m = <hmac::Hmac<sha1::Sha1> as KeyInit>::new_from_slice(secreto).expect("HMAC acepta cualquier largo");
    m.update(&contador.to_be_bytes());
    let h = m.finalize().into_bytes();
    let o = (h[19] & 0x0f) as usize;
    let n = u32::from_be_bytes([h[o] & 0x7f, h[o + 1], h[o + 2], h[o + 3]]);
    n % 10u32.pow(digitos)
}

pub fn codigo(secreto: &[u8], ahora: i64) -> String {
    format!("{:06}", hotp(secreto, (ahora / PASO) as u64, DIGITOS))
}

/// Devuelve el paso aceptado (mayor que `ultimo_paso`) o None. Revisa toda la
/// ventana siempre, sin salir antes, y compara en tiempo constante.
pub fn verificar(secreto: &[u8], entrada: &str, ahora: i64, ultimo_paso: i64) -> Option<i64> {
    let limpio: String = entrada.chars().filter(|c| !c.is_whitespace() && *c != '-').collect();
    let valido = limpio.len() == DIGITOS as usize && limpio.bytes().all(|b| b.is_ascii_digit());
    let base = ahora.div_euclid(PASO);
    let mut aceptado = None;
    for d in -VENTANA..=VENTANA {
        let paso = base + d;
        let esperado = format!("{:06}", hotp(secreto, paso.max(0) as u64, DIGITOS));
        let calza = super::iguales(esperado.as_bytes(), if valido { limpio.as_bytes() } else { b"xxxxxx" });
        if calza && paso > ultimo_paso && aceptado.is_none() {
            aceptado = Some(paso);
        }
    }
    aceptado
}

/// Base32 de RFC 4648 sin relleno (lo que piden las apps).
pub fn base32(datos: &[u8]) -> String {
    const A: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";
    let mut s = String::new();
    let (mut buf, mut bits) = (0u32, 0u32);
    for &b in datos {
        buf = (buf << 8) | b as u32;
        bits += 8;
        while bits >= 5 {
            s.push(A[((buf >> (bits - 5)) & 31) as usize] as char);
            bits -= 5;
        }
    }
    if bits > 0 {
        s.push(A[((buf << (5 - bits)) & 31) as usize] as char);
    }
    s
}

fn por_ciento(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

pub fn uri(secreto: &[u8], usuario: &str) -> String {
    format!(
        "otpauth://totp/SOSpechoso:{}?secret={}&issuer=SOSpechoso&algorithm=SHA1&digits=6&period=30",
        por_ciento(usuario),
        base32(secreto)
    )
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn vectores_rfc_6238() {
        let s = b"12345678901234567890";
        for (t, esperado) in [(59, 94287082), (1111111109, 7081804), (1111111111, 14050471), (1234567890, 89005924), (2000000000, 69279037)] {
            assert_eq!(hotp(s, (t / 30) as u64, 8), esperado, "t={t}");
        }
        assert_eq!(codigo(s, 59), "287082");
    }

    #[test]
    fn ventana_minima_y_sin_reuso() {
        let s = b"12345678901234567890";
        let t = 1_700_000_000;
        let c = codigo(s, t);
        let paso = verificar(s, &c, t, 0).expect("código del paso actual");
        // El mismo código no sirve dos veces.
        assert_eq!(verificar(s, &c, t, paso), None);
        // Un paso de tolerancia, no dos.
        assert!(verificar(s, &codigo(s, t - 30), t, 0).is_some());
        assert!(verificar(s, &codigo(s, t - 60), t, 0).is_none());
        assert!(verificar(s, &codigo(s, t + 30), t, 0).is_some());
        assert!(verificar(s, &codigo(s, t + 90), t, 0).is_none());
        // Un código viejo tampoco, si ya se usó uno posterior.
        assert_eq!(verificar(s, &codigo(s, t - 30), t, paso), None);
        assert_eq!(verificar(s, "12345", t, 0), None);
        assert_eq!(verificar(s, "abcdef", t, 0), None);
        assert!(verificar(s, &format!("{} {}", &c[..3], &c[3..]), t, 0).is_some());
    }

    #[test]
    fn base32_y_uri() {
        assert_eq!(base32(b"foobar"), "MZXW6YTBOI");
        assert_eq!(base32(b"12345678901234567890"), "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
        assert!(uri(b"12345678901234567890", "tía marta").starts_with("otpauth://totp/SOSpechoso:t%C3%ADa%20marta?secret=GEZD"));
    }
}
