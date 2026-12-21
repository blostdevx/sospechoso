//! Normalización de texto en español de Chile.

/// Pasa a minúsculas, quita tildes y signos, y deja una sola separación
/// entre palabras. "¡Un Tipo MIRANDO autos!" → "un tipo mirando autos".
pub fn normalizar(entrada: &str) -> String {
    let mut salida = String::with_capacity(entrada.len());
    let mut pendiente_espacio = false;
    for c in entrada.chars().flat_map(char::to_lowercase) {
        let c = match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            otro => otro,
        };
        if c.is_alphanumeric() {
            if pendiente_espacio && !salida.is_empty() {
                salida.push(' ');
            }
            pendiente_espacio = false;
            salida.push(c);
        } else {
            pendiente_espacio = true;
        }
    }
    salida
}

/// Busca una frase completa (ya normalizada) respetando los límites de palabra.
pub fn contiene_frase(normalizado: &str, frase: &str) -> bool {
    if frase.is_empty() {
        return false;
    }
    let mut desde = 0;
    while let Some(pos) = normalizado[desde..].find(frase) {
        let ini = desde + pos;
        let fin = ini + frase.len();
        let antes_ok = ini == 0 || normalizado.as_bytes()[ini - 1] == b' ';
        let despues_ok = fin == normalizado.len() || normalizado.as_bytes()[fin] == b' ';
        if antes_ok && despues_ok {
            return true;
        }
        desde = ini + 1;
        while !normalizado.is_char_boundary(desde) {
            desde += 1;
        }
    }
    false
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn normaliza_tildes_y_signos() {
        assert_eq!(normalizar("¡Un Tipo MIRANDO autos!"), "un tipo mirando autos");
        assert_eq!(normalizar("  Peñalolén,   Ñuñoa "), "penalolen nunoa");
        assert_eq!(normalizar(""), "");
    }

    #[test]
    fn frase_respeta_limites() {
        let t = normalizar("tenía pinta de flaite");
        assert!(contiene_frase(&t, "pinta de"));
        assert!(!contiene_frase(&t, "inta de"));
        assert!(contiene_frase(&t, "flaite"));
    }
}
