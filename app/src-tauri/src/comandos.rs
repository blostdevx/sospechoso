//! Lógica de los comandos nativos, sin Tauri: funciones puras que se prueban
//! en cualquier equipo con `cargo test --no-default-features`.
//!
//! Los nombres y la forma de las respuestas calzan con lo que `web/app.js` ya
//! recibe del servidor, para que la interfaz no note de dónde viene.

use serde::Serialize;
use sospechoso_core::emergencia::{self, Numero};
use sospechoso_core::moderacion::{self, Veredicto};
use sospechoso_core::{Categoria, Familia};
use std::fmt;

/// El mismo tope que el servidor pone al cuerpo de una petición (16 KiB). El
/// formulario corta en 500 caracteres; esto solo evita revisar textos absurdos.
pub const TOPE_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorComando {
    CategoriaDesconocida,
    TextoMuyLargo,
}

impl fmt::Display for ErrorComando {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            // El mismo mensaje que devuelve el servidor.
            ErrorComando::CategoriaDesconocida => "Categoría desconocida",
            ErrorComando::TextoMuyLargo => "Texto muy largo",
        })
    }
}

impl std::error::Error for ErrorComando {}

/// Revisa un aviso antes de publicarlo, igual que `POST /api/v1/revisar`.
pub fn revisar(texto: &str, categoria: &str) -> Result<Veredicto, ErrorComando> {
    if texto.len() > TOPE_BYTES {
        return Err(ErrorComando::TextoMuyLargo);
    }
    let categoria = Categoria::desde_clave(categoria).ok_or(ErrorComando::CategoriaDesconocida)?;
    Ok(moderacion::revisar(texto, categoria))
}

/// Una categoría tal como la entrega `GET /api/v1/categorias`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CategoriaInfo {
    pub clave: &'static str,
    pub nombre: &'static str,
    pub familia: Familia,
    pub urgente: bool,
    pub avisa_al_instante: bool,
    pub numeros: Vec<Numero>,
}

/// Todas las categorías, en el orden del núcleo, con sus números de emergencia.
pub fn categorias() -> Vec<CategoriaInfo> {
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
        .collect()
}

/// Esquemas que el WebView no sabe abrir y que van a una app del sistema:
/// `tel:` al marcador y `sms:` a Mensajes. Nada más: ni `intent:` ni
/// `javascript:` ni archivos.
pub fn abre_en_el_sistema(esquema: &str) -> bool {
    esquema.eq_ignore_ascii_case("tel") || esquema.eq_ignore_ascii_case("sms")
}

/// Adónde va una navegación del WebView.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Destino {
    /// Se queda en la app.
    Interfaz,
    /// Sale a otra app: el marcador, Mensajes o el navegador.
    Sistema,
}

/// De dónde se sirve la propia interfaz: `http://tauri.localhost` en Android
/// (y Windows), `tauri://localhost` en el resto, y el equipo mismo con
/// `cargo tauri android dev` (adb reverse a 127.0.0.1).
const HOSTS_PROPIOS: [&str; 4] = ["tauri.localhost", "localhost", "127.0.0.1", "[::1]"];

/// `tel:` y `sms:` salen al sistema, y también las páginas de otros sitios
/// (`http` o `https` con otro host): dentro del WebView quedarían sin barra ni
/// botón para volver. Lo demás sigue su curso en la interfaz. `host_dev` es
/// el host de `build.devUrl`, por si se prueba con `--host` desde la red local.
pub fn destino(esquema: &str, host: Option<&str>, host_dev: Option<&str>) -> Destino {
    if abre_en_el_sistema(esquema) {
        return Destino::Sistema;
    }
    let web = esquema.eq_ignore_ascii_case("http") || esquema.eq_ignore_ascii_case("https");
    let Some(host) = host.filter(|_| web) else {
        return Destino::Interfaz;
    };
    let propio = HOSTS_PROPIOS
        .iter()
        .chain(host_dev.as_slice())
        .any(|p| p.eq_ignore_ascii_case(host));
    if propio {
        Destino::Interfaz
    } else {
        Destino::Sistema
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use serde_json::Value;
    use std::collections::BTreeSet;
    use std::fs;
    use std::path::Path;

    const APP_JS: &str = include_str!("../../../web/app.js");
    const CAPACIDADES: &str = include_str!("../capabilities/default.json");
    const CONFIG: &str = include_str!("../tauri.conf.json");
    /// La de debug, que deja pasar el servidor de desarrollo.
    const RED_ANDROID: &str =
        include_str!("../gen/android/app/src/debug/res/xml/network_security_config.xml");
    const RED_ANDROID_RELEASE: &str =
        include_str!("../gen/android/app/src/main/res/xml/network_security_config.xml");

    #[test]
    fn revisar_responde_igual_que_el_nucleo() {
        let casos = [
            (
                "Un haitiano mirando las casas por encima de la reja",
                Categoria::ConductaRara,
            ),
            (
                "Se perdió mi perro, un pastor alemán de 3 años, responde al nombre de Toby",
                Categoria::MascotaPerdida,
            ),
            (
                "Corte de agua en toda la villa hasta las 18:00",
                Categoria::ServicioCortado,
            ),
            ("corto", Categoria::Otro),
            ("", Categoria::RoboEnCurso),
        ];
        for (texto, c) in casos {
            assert_eq!(
                revisar(texto, c.clave()),
                Ok(moderacion::revisar(texto, c)),
                "{texto:?}"
            );
        }
    }

    #[test]
    fn revisar_bloquea_el_origen_y_deja_pasar_la_conducta() {
        let malo = revisar(
            "Un haitiano mirando las casas por encima de la reja",
            "conducta_rara",
        )
        .unwrap();
        assert!(!malo.permitido);
        let bueno = revisar(
            "Se perdió mi perro, un pastor alemán de 3 años, responde al nombre de Toby",
            "mascota_perdida",
        )
        .unwrap();
        assert!(bueno.permitido, "{bueno:?}");
    }

    #[test]
    fn categoria_desconocida_es_error() {
        for clave in ["persona_sospechosa", "", "Robo", "robo "] {
            assert_eq!(
                revisar("Se cortó la luz en toda la cuadra", clave),
                Err(ErrorComando::CategoriaDesconocida),
                "{clave:?}"
            );
        }
        assert_eq!(
            ErrorComando::CategoriaDesconocida.to_string(),
            "Categoría desconocida"
        );
    }

    #[test]
    fn texto_sobre_el_tope_es_error() {
        let justo = "a".repeat(TOPE_BYTES);
        let veredicto = revisar(&justo, "otro").expect("en el tope todavía se revisa");
        assert!(!veredicto.permitido, "más de 500 caracteres no se publica");
        assert_eq!(
            revisar(&format!("{justo}a"), "otro"),
            Err(ErrorComando::TextoMuyLargo)
        );
    }

    /// app.js lee permitido, texto_publico y hallazgos[].{motivo, gravedad, fragmento, consejo}.
    #[test]
    fn el_json_de_revisar_calza_con_app_js() {
        let v = serde_json::to_value(
            revisar(
                "Un haitiano mirando las casas por encima de la reja",
                "conducta_rara",
            )
            .unwrap(),
        )
        .unwrap();
        assert_eq!(v["permitido"], Value::Bool(false));
        assert!(v["texto_publico"].is_string());
        let hallazgos = v["hallazgos"].as_array().unwrap();
        assert!(!hallazgos.is_empty());
        for h in hallazgos {
            for campo in ["motivo", "gravedad", "fragmento", "consejo"] {
                assert!(h[campo].is_string(), "falta {campo} en {h}");
            }
            let motivo = h["motivo"].as_str().unwrap();
            assert!(
                APP_JS.contains(&format!("{motivo}: '")),
                "app.js no tiene texto para el motivo {motivo}"
            );
        }
        assert!(
            hallazgos
                .iter()
                .any(|h| h["motivo"] == "origen" && h["gravedad"] == "bloqueo"),
            "{v}"
        );
    }

    #[test]
    fn categorias_cubre_todo_el_nucleo() {
        let lista = categorias();
        assert_eq!(lista.len(), Categoria::TODAS.len());
        for (info, c) in lista.iter().zip(Categoria::TODAS) {
            assert_eq!(Categoria::desde_clave(info.clave), Some(c));
            assert_eq!(info.numeros, emergencia::numeros_para(c));
            if info.urgente {
                assert!(
                    !info.numeros.is_empty(),
                    "{} es urgente y no tiene número",
                    info.clave
                );
            }
        }
    }

    /// cargarCategorias() en app.js lee clave, nombre, familia, urgente,
    /// avisa_al_instante y numeros[].{numero, nombre, cuando}; y cada clave
    /// tiene que existir también en su lista de respaldo.
    #[test]
    fn el_json_de_categorias_calza_con_app_js() {
        let v = serde_json::to_value(categorias()).unwrap();
        let js = js_de_la_interfaz();
        for c in v.as_array().unwrap() {
            for campo in ["clave", "nombre", "familia"] {
                assert!(c[campo].is_string(), "falta {campo} en {c}");
            }
            assert!(c["urgente"].is_boolean() && c["avisa_al_instante"].is_boolean());
            for n in c["numeros"].as_array().unwrap() {
                for campo in ["numero", "nombre", "cuando"] {
                    assert!(n[campo].is_string(), "falta {campo} en {n}");
                }
            }
            let clave = c["clave"].as_str().unwrap();
            assert!(
                js.contains(&format!("['{clave}', ")) || js.contains(&format!("clave: '{clave}'")),
                "la interfaz no conoce la categoría {clave}"
            );
        }
        assert_eq!(v[0]["familia"], "delito");
    }

    #[test]
    fn solo_tel_y_sms_salen_al_sistema() {
        for si in ["tel", "sms", "TEL", "Sms"] {
            assert!(abre_en_el_sistema(si), "{si}");
        }
        for no in [
            "http",
            "https",
            "tauri",
            "ipc",
            "javascript",
            "intent",
            "file",
            "data",
            "content",
            "smsto",
            "",
        ] {
            assert!(!abre_en_el_sistema(no), "{no}");
        }
    }

    #[test]
    fn los_otros_sitios_se_abren_en_el_navegador() {
        use Destino::{Interfaz, Sistema};
        let casos = [
            // La interfaz misma, en Android, escritorio y desarrollo.
            ("http", Some("tauri.localhost"), None, Interfaz),
            ("https", Some("TAURI.localhost"), None, Interfaz),
            ("tauri", Some("localhost"), None, Interfaz),
            ("http", Some("127.0.0.1"), None, Interfaz),
            ("http", Some("[::1]"), None, Interfaz),
            ("http", Some("192.168.1.5"), Some("192.168.1.5"), Interfaz),
            // Otros sitios: al navegador.
            ("https", Some("unifiedpush.org"), None, Sistema),
            ("HTTPS", Some("www.openstreetmap.org"), None, Sistema),
            ("http", Some("192.168.1.5"), None, Sistema),
            ("http", Some("10.0.2.2"), Some("192.168.1.5"), Sistema),
            // Marcador y Mensajes.
            ("tel", None, None, Sistema),
            ("sms", None, None, Sistema),
            // Lo demás no cambia: el WebView decide, como antes.
            ("https", None, None, Interfaz),
            ("about", None, None, Interfaz),
            ("data", None, None, Interfaz),
            ("blob", Some("tauri.localhost"), None, Interfaz),
            ("intent", Some("unifiedpush.org"), None, Interfaz),
        ];
        for (esquema, host, dev, esperado) in casos {
            assert_eq!(
                destino(esquema, host, dev),
                esperado,
                "{esquema}://{host:?} (dev {dev:?})"
            );
        }
    }

    /// Todo el JS de la interfaz (app.js y web/modulos/), sin las librerías de vendor/.
    fn js_de_la_interfaz() -> String {
        fn juntar(dir: &Path, js: &mut String) {
            let mut entradas: Vec<_> = fs::read_dir(dir)
                .unwrap()
                .map(|e| e.unwrap().path())
                .collect();
            entradas.sort();
            for ruta in entradas {
                if ruta.is_dir() {
                    if ruta.file_name().is_some_and(|n| n != "vendor") {
                        juntar(&ruta, js);
                    }
                } else if ruta.extension().is_some_and(|e| e == "js") {
                    js.push_str(&fs::read_to_string(&ruta).unwrap());
                }
            }
        }
        let mut js = String::new();
        juntar(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web"),
            &mut js,
        );
        assert!(js.contains("invocar('revisar'"), "no encontré web/app.js");
        js
    }

    /// Lo que la interfaz llama con invocar() tiene que estar permitido en la
    /// capacidad, y la capacidad no debe permitir nada más que eso, lo que
    /// usa el script del plugin de notificaciones y el comando de respaldo.
    #[test]
    fn la_capacidad_permite_justo_lo_que_usa_la_interfaz() {
        let js = js_de_la_interfaz();
        let usados: BTreeSet<String> = js
            .match_indices("invocar('")
            .map(|(i, m)| {
                let resto = &js[i + m.len()..];
                resto[..resto.find('\'').unwrap()].to_string()
            })
            .map(|cmd| match cmd.strip_prefix("plugin:") {
                Some(p) => {
                    let (plugin, comando) = p.split_once('|').unwrap();
                    format!("{plugin}:allow-{}", comando.replace('_', "-"))
                }
                None => format!("allow-{}", cmd.replace('_', "-")),
            })
            .collect();
        assert!(usados.contains("allow-revisar"), "{usados:?}");
        assert!(usados.contains("notification:allow-notify"), "{usados:?}");

        let cap: Value = serde_json::from_str(CAPACIDADES).unwrap();
        let permitidos: BTreeSet<String> = cap["permissions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|p| p.as_str().expect("permisos sin alcance").to_string())
            .collect();
        for u in &usados {
            assert!(
                permitidos.contains(u),
                "la interfaz usa {u} y la capacidad no lo permite"
            );
        }
        let extra: BTreeSet<&str> = [
            "notification:allow-is-permission-granted",
            "allow-categorias",
        ]
        .into();
        for p in &permitidos {
            assert!(
                usados.contains(p) || extra.contains(p.as_str()),
                "permiso de más: {p}"
            );
        }
        assert_eq!(cap["windows"], serde_json::json!(["main"]));
    }

    /// Sin servidor configurado, la APK usa el que app.js trae por defecto
    /// (`servidor()`): la CSP y la configuración de red de Android tienen que dejarlo pasar.
    #[test]
    fn la_csp_y_android_dejan_llegar_al_servidor_por_defecto() {
        let funcion = &APP_JS[APP_JS
            .find("function servidor()")
            .expect("app.js sin servidor()")..];
        let desde = funcion
            .find("return 'http")
            .expect("servidor() sin dirección por defecto")
            + "return '".len();
        let url = &funcion[desde..desde + funcion[desde..].find('\'').unwrap()];

        let conf: Value = serde_json::from_str(CONFIG).unwrap();
        let csp = conf["app"]["security"]["csp"].as_str().unwrap();
        let connect = csp
            .split(';')
            .map(str::trim)
            .find(|d| d.starts_with("connect-src"))
            .unwrap();
        assert!(
            connect
                .split_whitespace()
                .any(|f| f == url || (f == "https:" && url.starts_with("https://"))),
            "la CSP no deja conectar a {url}: {connect}"
        );

        if let Some(resto) = url.strip_prefix("http://") {
            let host = resto.split([':', '/']).next().unwrap();
            assert!(
                RED_ANDROID.contains(&format!(">{host}</domain>")),
                "Android bloquea el tráfico en claro hacia {host}"
            );
        }
        for red in [RED_ANDROID, RED_ANDROID_RELEASE] {
            assert!(red.contains("<base-config cleartextTrafficPermitted=\"false\">"));
        }
        assert!(!RED_ANDROID_RELEASE.contains("cleartextTrafficPermitted=\"true\""), "la APK publicada solo habla por HTTPS");
    }
}
