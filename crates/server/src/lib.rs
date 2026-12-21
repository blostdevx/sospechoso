//! Servidor de SOSpechoso: API, eventos en vivo y la web de la app.

pub mod api;
pub mod db;
pub mod defensa;
pub mod denuncias;
pub mod estado;
pub mod identidad;
pub mod modulos;
pub mod respaldo;
pub mod vivas;
pub mod web;

use axum::Router;
use axum::http::{HeaderName, HeaderValue, Method, header};
use std::time::Duration;
use tower_http::compression::CompressionLayer;
use tower_http::cors::{Any, CorsLayer};
use tower_http::limit::RequestBodyLimitLayer;
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::timeout::TimeoutLayer;

pub use estado::Estado;

pub fn crear_app(estado: Estado) -> Router {
    // HSTS solo cuando el servidor se publica por https (en localhost estorba).
    let hsts = identidad::config::config().origen.starts_with("https://").then(|| HeaderValue::from_static("max-age=31536000"));
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods([Method::GET, Method::POST, Method::PUT, Method::DELETE])
        .allow_headers([header::AUTHORIZATION, header::CONTENT_TYPE, HeaderName::from_static(identidad::sesion::CABECERA), HeaderName::from_static(identidad::sesion::CABECERA_CLIENTE)])
        .max_age(Duration::from_secs(3600));

    let defensa = estado.defensa.clone();

    Router::new()
        // 16 KB para toda la API, salvo la subida de fotos, que trae su propio límite de 2 MB.
        .nest(
            "/api/v1",
            api::rutas()
                .merge(modulos::rutas())
                .layer(RequestBodyLimitLayer::new(16 * 1024))
                .merge(modulos::fotos::rutas_subida())
                .layer(axum::middleware::from_fn_with_state(defensa, defensa::frenar)),
        )
        .fallback(web::servir)
        .with_state(estado)
        .layer(TimeoutLayer::with_status_code(axum::http::StatusCode::REQUEST_TIMEOUT, Duration::from_secs(20)))
        .layer(CompressionLayer::new())
        .layer(cors)
        .layer(SetResponseHeaderLayer::overriding(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(
                "default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data: https://tiles.openfreemap.org; connect-src 'self' https://tiles.openfreemap.org; worker-src 'self' blob:; frame-ancestors 'none'; base-uri 'none'; form-action 'self'",
            ),
        ))
        .layer(SetResponseHeaderLayer::overriding(header::STRICT_TRANSPORT_SECURITY, hsts))
        .layer(SetResponseHeaderLayer::overriding(HeaderName::from_static("cross-origin-opener-policy"), HeaderValue::from_static("same-origin")))
        .layer(SetResponseHeaderLayer::overriding(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")))
        .layer(SetResponseHeaderLayer::overriding(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer")))
        .layer(SetResponseHeaderLayer::overriding(
            HeaderName::from_static("permissions-policy"),
            HeaderValue::from_static("geolocation=(self), microphone=(), camera=()"),
        ))
}
