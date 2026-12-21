use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use http_body_util::BodyExt;
use sospechoso_ai::Asistente;
use sospechoso_server::db::Db;
use sospechoso_server::{Estado, crear_app};
use tower::ServiceExt;

#[tokio::test]
async fn borrar_mis_datos_borra_el_dispositivo() {
    let app = crear_app(Estado::con(Db::en_memoria(), Asistente::Reglas));
    let res = app.clone().oneshot(Request::post("/api/v1/dispositivos").body(Body::empty()).unwrap()).await.unwrap();
    let cuerpo: serde_json::Value = serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    let token = cuerpo["token"].as_str().unwrap().to_string();
    let auth = format!("Bearer {token}");

    let reporte = serde_json::json!({"categoria": "luminaria", "texto": "Poste apagado en la esquina", "lat": -33.45, "lon": -70.61});
    let res = app.clone().oneshot(Request::post("/api/v1/reportes").header(header::AUTHORIZATION, &auth).header(header::CONTENT_TYPE, "application/json").body(Body::from(reporte.to_string())).unwrap()).await.unwrap();
    assert_eq!(res.status(), StatusCode::CREATED);

    let res = app.clone().oneshot(Request::delete("/api/v1/dispositivos/yo").header(header::AUTHORIZATION, &auth).body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(res.status(), StatusCode::NO_CONTENT);

    let res = app.clone().oneshot(Request::get("/api/v1/perfil").header(header::AUTHORIZATION, &auth).body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(res.status(), StatusCode::UNAUTHORIZED, "el token ya no existe");

    // El aviso queda como dato agregado y anónimo.
    let res = app.oneshot(Request::get("/api/v1/cerca?lat=-33.45&lon=-70.61").body(Body::empty()).unwrap()).await.unwrap();
    let cerca: serde_json::Value = serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(cerca["incidentes"].as_array().unwrap().len(), 1);
}
