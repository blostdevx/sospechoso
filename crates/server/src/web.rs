//! La app web (la misma interfaz del APK) va dentro del binario.

use axum::http::{StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "../../web"]
struct Activos;

pub async fn servir(uri: Uri) -> Response {
    let ruta = uri.path().trim_start_matches('/');
    let ruta = if ruta.is_empty() { "index.html" } else { ruta };
    if let Some(activo) = Activos::get(ruta) {
        return responder(ruta, activo.data.into_owned());
    }
    if !ruta.contains('.')
        && let Some(index) = Activos::get("index.html")
    {
        return responder("index.html", index.data.into_owned());
    }
    (StatusCode::NOT_FOUND, "No encontrado").into_response()
}

fn responder(ruta: &str, datos: Vec<u8>) -> Response {
    let mime = mime_guess::from_path(ruta).first_or_octet_stream();
    let cache = if ruta.ends_with(".html") || ruta == "sw.js" || ruta.ends_with(".webmanifest") {
        "no-cache"
    } else {
        "public, max-age=3600"
    };
    ([(header::CONTENT_TYPE, mime.as_ref().to_string()), (header::CACHE_CONTROL, cache.to_string())], datos).into_response()
}
