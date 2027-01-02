//! La app web (la misma interfaz del APK) va dentro del binario.

use axum::http::{HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use rust_embed::{EmbeddedFile, RustEmbed};

#[derive(RustEmbed)]
#[folder = "../../web"]
struct Activos;

pub async fn servir(uri: Uri, cabeceras: HeaderMap) -> Response {
    let ruta = uri.path().trim_start_matches('/');
    let ruta = match ruta {
        "" => "index.html",
        // Los navegadores lo piden solos en las páginas que no declaran ícono.
        "favicon.ico" => "icono-192.png",
        r => r,
    };
    if let Some(activo) = Activos::get(ruta) {
        return responder(ruta, activo, &cabeceras);
    }
    (StatusCode::NOT_FOUND, "No encontrado").into_response()
}

/// El navegador siempre pregunta si cambió (ETag): así nunca mezcla archivos de
/// dos versiones, y si no cambió no lo vuelve a bajar.
fn responder(ruta: &str, activo: EmbeddedFile, cabeceras: &HeaderMap) -> Response {
    let mime = mime_guess::from_path(ruta).first_or_octet_stream();
    let cache = if ruta.starts_with("fuentes/") { "public, max-age=2592000" } else { "no-cache" };
    let huella = hex::encode(&activo.metadata.sha256_hash()[..12]);
    let etiqueta = format!("W/\"{huella}\"");
    let base = [(header::CACHE_CONTROL, cache.to_string()), (header::ETAG, etiqueta)];
    let igual = cabeceras.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()).is_some_and(|v| v.contains(huella.as_str()));
    if igual {
        return (StatusCode::NOT_MODIFIED, base).into_response();
    }
    (base, [(header::CONTENT_TYPE, mime.as_ref().to_string())], activo.data.into_owned()).into_response()
}
