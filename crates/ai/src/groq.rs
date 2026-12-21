//! Motor opcional con la API de Groq (compatible con OpenAI).
//!
//! Solo recibe el texto del aviso ya filtrado, nunca la ubicación ni la identidad.
//! La clave se lee de `GROQ_API_KEY` en el servidor y no se escribe en los registros.

use crate::indicaciones::{SISTEMA, Salida, pedido};
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE, HeaderMap, HeaderValue, RETRY_AFTER};
use serde_json::{Value, json};
use sospechoso_core::Categoria;
use std::sync::Mutex;
use std::time::{Duration, Instant};

const URL: &str = "https://api.groq.com/openai/v1/chat/completions";
const MODELO: &str = "openai/gpt-oss-120b";
/// Un aviso no puede quedar esperando a la IA: pasado esto, siguen las reglas.
const ESPERA: Duration = Duration::from_secs(8);

pub struct Groq {
    http: reqwest::Client,
    url: String,
    modelo: String,
    /// Tras un 429 no se insiste hasta esta hora.
    pausa: Mutex<Option<Instant>>,
}

impl Groq {
    pub fn desde_entorno() -> Result<Groq, String> {
        let clave = std::env::var("GROQ_API_KEY").unwrap_or_default();
        let modelo = std::env::var("SOSPECHOSO_MODELO").ok().filter(|m| !m.trim().is_empty()).unwrap_or_else(|| MODELO.to_string());
        Groq::con(clave.trim(), modelo, URL.to_string())
    }

    fn con(clave: &str, modelo: String, url: String) -> Result<Groq, String> {
        if clave.is_empty() {
            return Err("falta GROQ_API_KEY".into());
        }
        let mut auth = HeaderValue::from_str(&format!("Bearer {clave}")).map_err(|_| "GROQ_API_KEY tiene caracteres inválidos".to_string())?;
        auth.set_sensitive(true);
        let mut cabeceras = HeaderMap::new();
        cabeceras.insert(AUTHORIZATION, auth);
        cabeceras.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        let http = reqwest::Client::builder()
            .default_headers(cabeceras)
            .timeout(ESPERA)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|e| e.to_string())?;
        Ok(Groq { http, url, modelo, pausa: Mutex::new(None) })
    }

    pub async fn ordenar(&self, texto: &str, sugerida: Option<Categoria>) -> Result<(Categoria, String, bool), String> {
        if self.pausa.lock().unwrap_or_else(|e| e.into_inner()).is_some_and(|hasta| Instant::now() < hasta) {
            return Err("en pausa por límite de uso".into());
        }
        let r = self.http.post(&self.url).body(self.cuerpo(texto, sugerida).to_string()).send().await.map_err(|e| e.without_url().to_string())?;
        let estado = r.status();
        if estado.as_u16() == 429 {
            let seg = r.headers().get(RETRY_AFTER).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<f64>().ok()).unwrap_or(60.0);
            let seg = if seg.is_finite() { seg.clamp(1.0, 3600.0) } else { 60.0 };
            *self.pausa.lock().unwrap_or_else(|e| e.into_inner()) = Some(Instant::now() + Duration::from_secs_f64(seg));
            return Err(format!("límite de uso; en pausa {seg:.0} s"));
        }
        // El cuerpo del error no se registra: puede repetir el texto del aviso.
        if !estado.is_success() {
            return Err(format!("HTTP {}", estado.as_u16()));
        }
        let bytes = r.bytes().await.map_err(|e| e.without_url().to_string())?;
        let v: Value = serde_json::from_slice(&bytes).map_err(|_| "respuesta ilegible".to_string())?;
        let contenido = v["choices"][0]["message"]["content"].as_str().ok_or("respuesta sin contenido")?;
        serde_json::from_str::<Salida>(contenido).map_err(|_| "respuesta fuera de formato".to_string())?.resolver(sugerida)
    }

    fn cuerpo(&self, texto: &str, sugerida: Option<Categoria>) -> Value {
        json!({
            "model": self.modelo,
            "messages": [
                { "role": "system", "content": SISTEMA },
                { "role": "user", "content": pedido(texto, sugerida) }
            ],
            "reasoning_effort": "low",
            "include_reasoning": false,
            "max_completion_tokens": 1024,
            "response_format": { "type": "json_schema", "json_schema": {
                "name": "aviso_ordenado",
                "strict": true,
                "schema": {
                    "type": "object",
                    "properties": {
                        "categoria": { "type": "string" },
                        "descripcion": { "type": "string" },
                        "urgente": { "type": "boolean" }
                    },
                    "required": ["categoria", "descripcion", "urgente"],
                    "additionalProperties": false
                }
            } }
        })
    }
}

#[cfg(test)]
mod pruebas {
    use super::*;
    use crate::Asistente;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// Groq de mentira: siempre contesta lo mismo y guarda lo que le pidieron.
    async fn falso(estado: &'static str, cuerpo: String) -> (Asistente, Arc<AtomicUsize>, Arc<Mutex<String>>) {
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/", l.local_addr().unwrap());
        let (n, visto) = (Arc::new(AtomicUsize::new(0)), Arc::new(Mutex::new(String::new())));
        let (n2, visto2) = (n.clone(), visto.clone());
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                let mut datos = Vec::new();
                let mut buf = [0u8; 4096];
                loop {
                    let k = s.read(&mut buf).await.unwrap_or(0);
                    datos.extend_from_slice(&buf[..k]);
                    let t = String::from_utf8_lossy(&datos).to_string();
                    let largo = t.lines().find_map(|x| x.to_ascii_lowercase().strip_prefix("content-length: ").and_then(|x| x.trim().parse::<usize>().ok())).unwrap_or(0);
                    let fin = datos.windows(4).position(|w| w == b"\r\n\r\n");
                    if k == 0 || fin.is_some_and(|f| datos.len() >= f + 4 + largo) {
                        break;
                    }
                }
                n2.fetch_add(1, Ordering::SeqCst);
                *visto2.lock().unwrap() = String::from_utf8_lossy(&datos).to_string();
                let r = format!("HTTP/1.1 {estado}\r\nretry-after: 30\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{cuerpo}", cuerpo.len());
                let _ = s.write_all(r.as_bytes()).await;
            }
        });
        (Asistente::Groq(Groq::con("clave-de-prueba", MODELO.into(), url).unwrap()), n, visto)
    }
    fn respuesta(categoria: &str, descripcion: &str) -> String {
        let c = json!({ "categoria": categoria, "descripcion": descripcion, "urgente": false }).to_string();
        json!({ "choices": [{ "message": { "content": c } }] }).to_string()
    }

    #[tokio::test]
    async fn usa_la_propuesta_y_no_manda_datos_personales() {
        let (a, _, visto) = falso("200 OK", respuesta("ruidos", "Hay música fuerte desde hace dos horas.")).await;
        let o = a.ordenar("musica fuerte hace rato, llamen al +56 9 8765 4321", None).await;
        assert_eq!((o.motor, o.categoria), ("groq", Categoria::Ruidos));
        assert_eq!(o.texto, "Hay música fuerte desde hace dos horas.");
        let v = visto.lock().unwrap().clone();
        assert!(v.to_lowercase().contains("authorization: bearer clave-de-prueba"));
        assert!(!v.contains("8765"), "el teléfono salió del servidor");
    }

    #[tokio::test]
    async fn propuesta_que_no_pasa_la_moderacion_se_descarta() {
        let (a, _, _) = falso("200 OK", respuesta("conducta_rara", "Un venezolano mira las casas.")).await;
        assert_eq!(a.ordenar("alguien intenta abrir autos", None).await.motor, "reglas");
    }

    #[tokio::test]
    async fn fallas_y_basura_caen_a_reglas() {
        for (estado, cuerpo) in [("500 Error", String::new()), ("401 No", "{}".into()), ("200 OK", "no es json".into()), ("200 OK", respuesta("inventada", "Algo pasa."))] {
            let (a, _, _) = falso(estado, cuerpo).await;
            let o = a.ordenar("hay humo saliendo de una casa", None).await;
            assert_eq!((o.motor, o.categoria), ("reglas", Categoria::Incendio));
        }
    }

    #[tokio::test]
    async fn al_topar_el_limite_deja_de_insistir() {
        let (a, n, _) = falso("429 Too Many Requests", "{}".into()).await;
        for _ in 0..3 {
            assert_eq!(a.ordenar("hay humo saliendo de una casa", None).await.motor, "reglas");
        }
        assert_eq!(n.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn sin_clave_no_parte() {
        assert!(Groq::con("", MODELO.into(), URL.into()).is_err());
    }
}
