//! Configuración de identidad, leída una sola vez del entorno.
//!
//! - SOSPECHOSO_CLAVE_MAESTRA="k2:<64 hex>,k1:<64 hex>": la primera es la
//!   activa (cifra); las demás solo descifran, para rotar sin perder datos.
//! - SOSPECHOSO_CLAVE_MAESTRA_ARCHIVO=/ruta: lo mismo desde un archivo que solo
//!   puede leer su dueño (0600 o 0400) y que pertenece al usuario del servidor.
//! - SOSPECHOSO_PEPPER="p1:<64 hex>": secreto opcional que entra a Argon2id.
//! - SOSPECHOSO_ORIGEN="https://sospechoso.cl": origen de la web (WebAuthn,
//!   cookies y chequeo de Origin). Sin él: http://localhost:<puerto>.
//! - SOSPECHOSO_PROXY_CONFIABLE=1: tomar la IP de X-Forwarded-For (último salto).
//!   Solo si todo el tráfico pasa por ese proxy: si no, cualquiera inventa su IP.
//! - SOSPECHOSO_PROXY_CABECERA="x-real-ip": otra cabecera, según el proxy.
//! - SOSPECHOSO_GOOGLE_ID y _SECRETO: cliente OAuth. Vuelta autorizada:
//!   <origen>/api/v1/cuenta/google/vuelta.
//! - SOSPECHOSO_CORREO_CLAVE y _DE: clave de Resend y remitente, por ejemplo
//!   "SOSpechoso <hola@sospechoso.cl>". Con las dos se entra con un código al correo.
//!   SOSPECHOSO_CORREO_TOPE=90: cuántos se mandan al día como máximo.
//!   SOSPECHOSO_CORREO_RESPONDER: casilla que lee una persona, por si alguien responde.
//! - SOSPECHOSO_REGISTRO_CLAVE=1: permite crear cuentas con apodo y contraseña, sin
//!   Google ni correo. Apagado, porque abarata las cuentas falsas.
//!
//! Sin clave maestra el servidor funciona igual, pero se niega a crear o abrir
//! cuentas y lo explica (GET /cuenta/estado).

use std::sync::OnceLock;
use zeroize::Zeroizing;

pub struct Llaves {
    activa: String,
    llaves: Vec<(String, Zeroizing<[u8; 32]>)>,
}

impl Llaves {
    /// Formato: "id:hex64" separados por comas. El id: 1 a 8 letras minúsculas o dígitos.
    pub fn leer(texto: &str) -> Result<Llaves, String> {
        let mut llaves = Vec::new();
        for parte in texto.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let (id, hex_) = parte.split_once(':').ok_or("cada clave va como id:hex (por ejemplo k1:...)")?;
            if id.is_empty() || id.len() > 8 || !id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) {
                return Err(format!("identificador de clave inválido: {id}"));
            }
            let bytes = Zeroizing::new(hex::decode(hex_.trim()).map_err(|_| format!("la clave {id} no es hexadecimal"))?);
            if bytes.len() != 32 {
                return Err(format!("la clave {id} debe tener 32 bytes (64 caracteres hex)"));
            }
            let distintos = bytes.iter().collect::<std::collections::HashSet<_>>().len();
            if distintos < 8 {
                return Err(format!("la clave {id} no parece aleatoria"));
            }
            if llaves.iter().any(|(x, _): &(String, _)| x == id) {
                return Err(format!("la clave {id} está repetida"));
            }
            let mut k = Zeroizing::new([0u8; 32]);
            k.copy_from_slice(&bytes);
            llaves.push((id.to_string(), k));
        }
        let activa = llaves.first().map(|(id, _)| id.clone()).ok_or("no hay ninguna clave")?;
        Ok(Llaves { activa, llaves })
    }

    pub fn activa(&self) -> &str {
        &self.activa
    }

    pub fn ids(&self) -> Vec<&str> {
        self.llaves.iter().map(|(id, _)| id.as_str()).collect()
    }

    /// Subclave por propósito: HMAC-SHA256(maestra, "sospechoso/identidad/v1/" + propósito).
    pub fn derivar(&self, id: &str, proposito: &str) -> Option<Zeroizing<[u8; 32]>> {
        let (_, k) = self.llaves.iter().find(|(x, _)| x == id)?;
        Some(Zeroizing::new(super::hmac256(&k[..], &[b"sospechoso/identidad/v1/", proposito.as_bytes()])))
    }

    pub fn derivar_activa(&self, proposito: &str) -> Zeroizing<[u8; 32]> {
        self.derivar(&self.activa, proposito).expect("la clave activa existe")
    }

    /// XChaCha20-Poly1305 con nonce al azar de 192 bits. Devuelve (id de clave, nonce || cifrado).
    pub fn cifrar(&self, proposito: &str, aad: &[u8], texto: &[u8]) -> (String, Vec<u8>) {
        use chacha20poly1305::aead::{Aead, KeyInit, Payload};
        let k = self.derivar_activa(proposito);
        let c = chacha20poly1305::XChaCha20Poly1305::new((&*k).into());
        let nonce: [u8; 24] = super::aleatorio();
        let mut salida = nonce.to_vec();
        let cifrado = c
            .encrypt(&chacha20poly1305::XNonce::from(nonce), Payload { msg: texto, aad })
            .expect("cifrar en memoria no falla");
        salida.extend_from_slice(&cifrado);
        (self.activa.clone(), salida)
    }

    pub fn descifrar(&self, id: &str, proposito: &str, aad: &[u8], blob: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
        use chacha20poly1305::aead::{Aead, KeyInit, Payload};
        if blob.len() < 24 + 16 {
            return None;
        }
        let k = self.derivar(id, proposito)?;
        let c = chacha20poly1305::XChaCha20Poly1305::new((&*k).into());
        let mut nonce = [0u8; 24];
        nonce.copy_from_slice(&blob[..24]);
        c.decrypt(&chacha20poly1305::XNonce::from(nonce), Payload { msg: &blob[24..], aad }).ok().map(Zeroizing::new)
    }
}

pub struct Google {
    pub id: String,
    pub secreto: Zeroizing<String>,
    pub canje: String,
}

pub struct Correo {
    pub clave: Zeroizing<String>,
    pub de: String,
    pub responder: Option<String>,
    pub api: String,
    pub tope_diario: u32,
}

pub struct Config {
    pub google: Option<Google>,
    pub correo: Option<Correo>,
    pub registro_clave: bool,
    pub llaves: Option<Llaves>,
    pub motivo_sin_llaves: String,
    pub pepper: Option<(String, Zeroizing<Vec<u8>>)>,
    pub origen: String,
    pub rp_id: String,
    pub proxy_confiable: bool,
    pub proxy_cabecera: String,
}

impl Config {
    pub fn desde_entorno() -> Config {
        let env = |k: &str| std::env::var(k).ok().map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        let (llaves, motivo) = match (env("SOSPECHOSO_CLAVE_MAESTRA"), env("SOSPECHOSO_CLAVE_MAESTRA_ARCHIVO")) {
            (Some(t), _) => match Llaves::leer(&t) {
                Ok(l) => (Some(l), String::new()),
                Err(e) => (None, format!("SOSPECHOSO_CLAVE_MAESTRA: {e}")),
            },
            (None, Some(ruta)) => match leer_archivo(&ruta).and_then(|t| Llaves::leer(&t)) {
                Ok(l) => (Some(l), String::new()),
                Err(e) => (None, format!("SOSPECHOSO_CLAVE_MAESTRA_ARCHIVO: {e}")),
            },
            (None, None) => (None, "no hay SOSPECHOSO_CLAVE_MAESTRA ni SOSPECHOSO_CLAVE_MAESTRA_ARCHIVO".into()),
        };
        if llaves.is_none() {
            tracing::warn!("cuentas desactivadas: {motivo}. Genera una con «sospechoso-server admin generar-clave».");
        }
        let pepper = env("SOSPECHOSO_PEPPER").and_then(|p| {
            let (id, h) = p.split_once(':')?;
            let b = hex::decode(h).ok().filter(|b| b.len() >= 16)?;
            Some((id.to_string(), Zeroizing::new(b)))
        });
        let puerto = env("SOSPECHOSO_DIRECCION").and_then(|d| d.rsplit(':').next().map(str::to_string)).unwrap_or_else(|| "8080".into());
        let origen = env("SOSPECHOSO_ORIGEN").unwrap_or_else(|| format!("http://localhost:{puerto}")).trim_end_matches('/').to_string();
        let rp_id = origen.split("://").nth(1).unwrap_or("localhost").split(['/', ':']).next().unwrap_or("localhost").to_string();
        // Solo las pruebas cambian con quién se habla.
        let de_prueba = |k: &str| if cfg!(debug_assertions) { env(k) } else { None };
        let correo = match (env("SOSPECHOSO_CORREO_CLAVE"), env("SOSPECHOSO_CORREO_DE")) {
            (Some(clave), Some(de)) => Some(Correo {
                clave: clave.into(),
                de,
                responder: env("SOSPECHOSO_CORREO_RESPONDER"),
                api: de_prueba("SOSPECHOSO_CORREO_API_PRUEBA").unwrap_or_else(|| "https://api.resend.com/emails".into()),
                tope_diario: env("SOSPECHOSO_CORREO_TOPE").and_then(|v| v.parse().ok()).unwrap_or(90),
            }),
            (None, None) => None,
            _ => {
                tracing::error!("correo a medias: hacen falta SOSPECHOSO_CORREO_CLAVE y SOSPECHOSO_CORREO_DE.");
                None
            }
        };
        let google = env("SOSPECHOSO_GOOGLE_ID").zip(env("SOSPECHOSO_GOOGLE_SECRETO")).map(|(id, s)| {
            Google { id, secreto: s.into(), canje: de_prueba("SOSPECHOSO_GOOGLE_CANJE_PRUEBA").unwrap_or_else(|| "https://oauth2.googleapis.com/token".into()) }
        });
        let registro_clave = env("SOSPECHOSO_REGISTRO_CLAVE").is_some_and(|v| v != "0");
        if llaves.is_some() && google.is_none() && correo.is_none() && !registro_clave {
            tracing::warn!("nadie puede crear cuenta: configura Google, el correo o SOSPECHOSO_REGISTRO_CLAVE=1.");
        }
        Config { google, correo, registro_clave, llaves, motivo_sin_llaves: motivo, pepper, origen, rp_id, proxy_confiable: env("SOSPECHOSO_PROXY_CONFIABLE").is_some_and(|v| v != "0"), proxy_cabecera: env("SOSPECHOSO_PROXY_CABECERA").unwrap_or_else(|| "x-forwarded-for".into()).to_lowercase() }
    }
}

/// El archivo debe ser del usuario que corre el servidor y sin permisos para grupo ni otros.
fn leer_archivo(ruta: &str) -> Result<String, String> {
    use std::os::unix::fs::MetadataExt;
    let m = std::fs::metadata(ruta).map_err(|e| format!("no se pudo leer {ruta}: {e}"))?;
    if m.mode() & 0o077 != 0 {
        return Err(format!("{ruta} tiene permisos {:o}: deben ser 600 o 400", m.mode() & 0o777));
    }
    if let Ok(yo) = std::fs::metadata("/proc/self")
        && yo.uid() != m.uid()
    {
        return Err(format!("{ruta} no pertenece al usuario del servidor"));
    }
    std::fs::read_to_string(ruta).map_err(|e| format!("no se pudo leer {ruta}: {e}"))
}

static CONFIG: OnceLock<Config> = OnceLock::new();

pub fn config() -> &'static Config {
    CONFIG.get_or_init(Config::desde_entorno)
}

/// Clave nueva para SOSPECHOSO_CLAVE_MAESTRA (subcomando generar-clave).
pub fn generar(id: &str) -> String {
    format!("{id}:{}", hex::encode(super::aleatorio::<32>()))
}

#[cfg(test)]
mod pruebas {
    use super::*;

    #[test]
    fn llaves_cifran_y_rotan() {
        let nueva = generar("k2");
        let vieja = generar("k1");
        let solo_vieja = Llaves::leer(&vieja).unwrap();
        let (id, blob) = solo_vieja.cifrar("totp", b"cuenta:1", b"secreto");
        assert_eq!(id, "k1");
        let ambas = Llaves::leer(&format!("{nueva},{vieja}")).unwrap();
        assert_eq!(ambas.activa(), "k2");
        assert_eq!(&ambas.descifrar("k1", "totp", b"cuenta:1", &blob).unwrap()[..], b"secreto");
        // Otro dato asociado (otra cuenta) o blob alterado: no descifra.
        assert!(ambas.descifrar("k1", "totp", b"cuenta:2", &blob).is_none());
        let mut malo = blob.clone();
        *malo.last_mut().unwrap() ^= 1;
        assert!(ambas.descifrar("k1", "totp", b"cuenta:1", &malo).is_none());
        assert!(ambas.descifrar("k9", "totp", b"cuenta:1", &blob).is_none());
    }

    #[test]
    fn rechaza_claves_debiles_o_mal_escritas() {
        assert!(Llaves::leer("k1:00").is_err());
        assert!(Llaves::leer(&format!("k1:{}", "0".repeat(64))).is_err());
        assert!(Llaves::leer("sinseparador").is_err());
        assert!(Llaves::leer(&format!("K!:{}", hex::encode(crate::identidad::aleatorio::<32>()))).is_err());
        let k = generar("k1");
        assert!(Llaves::leer(&format!("{k},{k}")).is_err());
    }
}
