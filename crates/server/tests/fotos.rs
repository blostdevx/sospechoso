//! Fotos en los avisos: subir, rechazar, permisos, cupo, metadatos y borrado.

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use http_body_util::BodyExt;
use image::codecs::jpeg::JpegEncoder;
use image::{ImageFormat, RgbImage};
use serde_json::{Value, json};
use sospechoso_ai::Asistente;
use sospechoso_server::db::Db;
use sospechoso_server::estado::ahora;
use sospechoso_server::modulos::fotos;
use sospechoso_server::{Estado, crear_app};
use std::path::Path;
use tower::ServiceExt;

fn carpeta() -> &'static Path {
    fotos::usar_directorio(concat!(env!("CARGO_TARGET_TMPDIR"), "/fotos-pruebas"))
}

fn app() -> (Router, Db) {
    carpeta();
    let db = Db::en_memoria();
    (crear_app(Estado::con(db.clone(), Asistente::Reglas)), db)
}

async fn pedir(app: &Router, req: Request<Body>) -> (StatusCode, Vec<u8>, HeaderMap) {
    let res = app.clone().oneshot(req).await.unwrap();
    let estado = res.status();
    let h = res.headers().clone();
    (estado, res.into_body().collect().await.unwrap().to_bytes().to_vec(), h)
}

async fn json_de(app: &Router, metodo: &str, ruta: &str, token: Option<&str>, cuerpo: Option<Value>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(metodo).uri(ruta);
    if let Some(t) = token {
        req = req.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    let req = match cuerpo {
        Some(c) => req.header(header::CONTENT_TYPE, "application/json").body(Body::from(c.to_string())).unwrap(),
        None => req.body(Body::empty()).unwrap(),
    };
    let (s, b, _) = pedir(app, req).await;
    (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
}

async fn token(app: &Router) -> String {
    let (s, v) = json_de(app, "POST", "/api/v1/dispositivos", None, None).await;
    assert_eq!(s, StatusCode::CREATED);
    v["token"].as_str().unwrap().to_string()
}

async fn avisar(app: &Router, t: &str, cat: &str, texto: &str, lat: f64) -> i64 {
    let (s, v) = json_de(app, "POST", "/api/v1/reportes", Some(t), Some(json!({"categoria": cat, "texto": texto, "lat": lat, "lon": -70.61}))).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    v["incidente"]["id"].as_i64().unwrap()
}

async fn subir(app: &Router, t: Option<&str>, id: i64, bytes: Vec<u8>, alt: Option<&str>) -> (StatusCode, Value) {
    let mut ruta = format!("/api/v1/incidentes/{id}/fotos");
    if let Some(a) = alt {
        ruta.push_str("?alt=");
        ruta.push_str(&a.replace(' ', "%20"));
    }
    let mut req = Request::post(ruta).header(header::CONTENT_TYPE, "image/jpeg").header(header::CONTENT_LENGTH, bytes.len());
    if let Some(t) = t {
        req = req.header(header::AUTHORIZATION, format!("Bearer {t}"));
    }
    let (s, b, _) = pedir(app, req.body(Body::from(bytes)).unwrap()).await;
    (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
}

/// Una foto de prueba: degradado con un cuadro, para que no sea un color plano.
fn foto(ancho: u32, alto: u32) -> Vec<u8> {
    let img = RgbImage::from_fn(ancho, alto, |x, y| image::Rgb([(x % 256) as u8, (y % 256) as u8, if (x / 40 + y / 40) % 2 == 0 { 200 } else { 40 }]));
    let mut salida = Vec::new();
    img.write_with_encoder(JpegEncoder::new_with_quality(&mut salida, 90)).unwrap();
    salida
}

/// Mete un bloque EXIF (con GPS falso) y un comentario después del SOI.
fn con_metadatos(jpg: &[u8]) -> Vec<u8> {
    let mut exif = b"Exif\0\0MM\0*\0\0\0\x08\0\0\0\0\0\0".to_vec();
    exif.extend_from_slice(b"GPSLatitude -33.43781 GPSLongitude -70.65052 secreto");
    let mut salida = vec![0xFF, 0xD8, 0xFF, 0xE1];
    salida.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
    salida.extend_from_slice(&exif);
    let comentario = b"comentario secreto de la camara";
    salida.extend_from_slice(&[0xFF, 0xFE]);
    salida.extend_from_slice(&((comentario.len() + 2) as u16).to_be_bytes());
    salida.extend_from_slice(comentario);
    salida.extend_from_slice(&jpg[2..]);
    salida
}

fn contiene(pajar: &[u8], aguja: &[u8]) -> bool {
    pajar.windows(aguja.len()).any(|w| w == aguja)
}

fn existe(clave: &str) -> bool {
    fotos::archivo(carpeta(), clave).exists() || fotos::archivo_mini(carpeta(), clave).exists()
}

#[tokio::test]
async fn subir_ver_y_listar() {
    let (app, _) = app();
    let t = token(&app).await;
    let id = avisar(&app, &t, "luminaria", "Poste apagado frente a la plaza", -33.451).await;
    let (s, v) = subir(&app, Some(&t), id, foto(800, 600), Some("Poste apagado de noche")).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let clave = v["id"].as_str().unwrap().to_string();
    assert_eq!(clave.len(), 32);
    assert_eq!((v["ancho"].as_u64(), v["alto"].as_u64()), (Some(800), Some(600)));
    assert_eq!(v["alt"], "Poste apagado de noche");

    let (s, cuerpo, h) = pedir(&app, Request::get(format!("/api/v1/fotos/{clave}")).body(Body::empty()).unwrap()).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(h[header::CONTENT_TYPE], "image/jpeg");
    assert_eq!(h[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
    assert!(h[header::CACHE_CONTROL].to_str().unwrap().contains("max-age"));
    assert_eq!(image::guess_format(&cuerpo).unwrap(), ImageFormat::Jpeg);
    let (s, mini, _) = pedir(&app, Request::get(format!("/api/v1/fotos/{clave}?tam=mini")).body(Body::empty()).unwrap()).await;
    assert_eq!(s, StatusCode::OK);
    assert!(mini.len() < cuerpo.len());
    assert_eq!(image::load_from_memory(&mini).unwrap().width(), 360);

    // Lista pública, y «mia» solo para quien la subió.
    let (s, l) = json_de(&app, "GET", &format!("/api/v1/fotos?incidentes={id},999"), None, None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(l[id.to_string()][0]["id"], clave.as_str());
    assert!(l[id.to_string()][0].get("mia").is_none());
    assert!(l.get("999").is_none());
    let (_, l) = json_de(&app, "GET", &format!("/api/v1/fotos?incidentes={id}"), Some(&t), None).await;
    assert_eq!(l[id.to_string()][0]["mia"], true);

    let (s, _, _) = pedir(&app, Request::get("/api/v1/fotos/0123456789abcdef0123456789abcdef").body(Body::empty()).unwrap()).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _, _) = pedir(&app, Request::get("/api/v1/fotos/..%2F..%2Fsospechoso.db").body(Body::empty()).unwrap()).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn rechaza_lo_que_no_es_foto() {
    let (app, _) = app();
    let t = token(&app).await;
    let id = avisar(&app, &t, "basural", "Botaron escombros en la vereda", -33.452).await;
    let (s, v) = subir(&app, Some(&t), id, b"<html><script>alert(1)</script></html>".to_vec(), None).await;
    assert_eq!(s, StatusCode::UNSUPPORTED_MEDIA_TYPE, "{v}");
    // Empieza como JPEG pero está cortada.
    let (s, _) = subir(&app, Some(&t), id, foto(200, 200)[..300].to_vec(), None).await;
    assert_eq!(s, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    // Imagen real, pero en un formato que no aceptamos.
    const PNG_1X1: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01\x08\x06\0\0\0\x1f\x15\xc4\x89\0\0\0\rIDATx\x9cc\xf8\x0f\0\0\x01\x01\0\x05\x18\xd8N\0\0\0\0IEND\xaeB\x60\x82";
    assert_eq!(image::guess_format(PNG_1X1).unwrap(), ImageFormat::Png);
    let (s, _) = subir(&app, Some(&t), id, PNG_1X1.to_vec(), None).await;
    assert_eq!(s, StatusCode::UNSUPPORTED_MEDIA_TYPE);
    // Nada de eso quedó guardado.
    let (_, l) = json_de(&app, "GET", &format!("/api/v1/fotos?incidentes={id}"), None, None).await;
    assert_eq!(l, json!({}));
}

#[tokio::test]
async fn solo_quien_aviso_y_dentro_de_30_minutos() {
    let (app, db) = app();
    let autora = token(&app).await;
    let otro = token(&app).await;
    let id = avisar(&app, &autora, "robo", "Me robaron la bici del antejardín", -33.453).await;
    let (s, _) = subir(&app, Some(&otro), id, foto(300, 200), None).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = subir(&app, None, id, foto(300, 200), None).await;
    assert_eq!(s, StatusCode::UNAUTHORIZED);
    let (s, _) = subir(&app, Some(&autora), 9999, foto(300, 200), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    // La descripción pasa por el moderador.
    let (s, v) = subir(&app, Some(&autora), id, foto(300, 200), Some("un peruano moreno")).await;
    assert_eq!(s, StatusCode::UNPROCESSABLE_ENTITY, "{v}");
    // Pasada la media hora desde su reporte, ya no.
    db.con(|c| c.execute("UPDATE reportes SET creado = creado - 1801 WHERE incidente_id = ?1", [id])).unwrap();
    let (s, v) = subir(&app, Some(&autora), id, foto(300, 200), None).await;
    assert_eq!(s, StatusCode::CONFLICT, "{v}");
}

#[tokio::test]
async fn maximo_tres_por_aviso() {
    let (app, _) = app();
    let t = token(&app).await;
    let id = avisar(&app, &t, "mascota_perdida", "Se perdió Canela, perrita café chica", -33.454).await;
    for _ in 0..3 {
        let (s, v) = subir(&app, Some(&t), id, foto(320, 240), None).await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
    }
    let (s, v) = subir(&app, Some(&t), id, foto(320, 240), None).await;
    assert_eq!(s, StatusCode::CONFLICT);
    assert!(v["error"].as_str().unwrap().contains("3 fotos"));
}

#[tokio::test]
async fn borra_metadatos_y_achica() {
    let (app, _) = app();
    let t = token(&app).await;
    let id = avisar(&app, &t, "luminaria", "Poste apagado en la esquina del pasaje", -33.455).await;
    let original = con_metadatos(&foto(2400, 1200));
    assert!(contiene(&original, b"Exif") && contiene(&original, b"GPSLatitude") && contiene(&original, b"secreto"));
    image::load_from_memory(&original).expect("la foto con EXIF de prueba es válida");
    let (s, v) = subir(&app, Some(&t), id, original, None).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    assert_eq!((v["ancho"].as_u64(), v["alto"].as_u64()), (Some(1600), Some(800)));
    let clave = v["id"].as_str().unwrap();
    let en_disco = std::fs::read(fotos::archivo(carpeta(), clave)).unwrap();
    let (_, servida, _) = pedir(&app, Request::get(format!("/api/v1/fotos/{clave}")).body(Body::empty()).unwrap()).await;
    assert_eq!(en_disco, servida);
    for b in [&en_disco, &std::fs::read(fotos::archivo_mini(carpeta(), clave)).unwrap()] {
        assert!(!contiene(b, b"Exif"));
        assert!(!contiene(b, b"GPS"));
        assert!(!contiene(b, b"secreto"));
        assert!(!contiene(b, &[0xFF, 0xE1]), "sin segmento APP1");
        assert!(!contiene(b, &[0xFF, 0xFE]), "sin comentarios");
    }
}

#[tokio::test]
async fn limite_de_tamano_solo_en_la_subida() {
    let (app, _) = app();
    let t = token(&app).await;
    let id = avisar(&app, &t, "luminaria", "Poste apagado frente al almacén", -33.456).await;
    let (s, _) = subir(&app, Some(&t), id, vec![0xFF; fotos::MAX_BYTES + 1], None).await;
    assert_eq!(s, StatusCode::PAYLOAD_TOO_LARGE);
    // El resto de la API mantiene su límite de 16 KB.
    let grande = json!({"categoria": "luminaria", "texto": "x".repeat(20 * 1024), "lat": -33.45, "lon": -70.61});
    let (s, _) = json_de(&app, "POST", "/api/v1/reportes", Some(&t), Some(grande)).await;
    assert_eq!(s, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn limite_de_ritmo() {
    let (app, _) = app();
    let t = token(&app).await;
    let id = avisar(&app, &t, "basural", "Microbasural en la esquina de la plaza", -33.457).await;
    let mut codigos = Vec::new();
    for _ in 0..9 {
        codigos.push(subir(&app, Some(&t), id, b"no soy foto".to_vec(), None).await.0);
    }
    assert_eq!(codigos[..8], [StatusCode::UNSUPPORTED_MEDIA_TYPE; 8]);
    assert_eq!(codigos[8], StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn se_borran_con_el_aviso_el_dispositivo_y_el_tiempo() {
    let (app, db) = app();
    let t = token(&app).await;
    let a = avisar(&app, &t, "luminaria", "Poste apagado en el pasaje uno", -33.40).await;
    let b = avisar(&app, &t, "basural", "Microbasural en la esquina del pasaje", -33.30).await;
    let c = avisar(&app, &t, "robo", "Me robaron la bici del antejardín", -33.20).await;
    let d = avisar(&app, &t, "luminaria", "Poste apagado en el pasaje dos", -33.10).await;
    let mut claves = Vec::new();
    for id in [a, b, c, d] {
        let (s, v) = subir(&app, Some(&t), id, foto(300, 200), None).await;
        assert_eq!(s, StatusCode::CREATED, "{v}");
        claves.push(v["id"].as_str().unwrap().to_string());
    }
    assert!(claves.iter().all(|k| existe(k)));

    // Quien la subió la puede borrar; otro no.
    let otro = token(&app).await;
    let (s, _) = json_de(&app, "DELETE", &format!("/api/v1/fotos/{}", claves[3]), Some(&otro), None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = json_de(&app, "DELETE", &format!("/api/v1/fotos/{}", claves[3]), Some(&t), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert!(!existe(&claves[3]));

    // Se borra el aviso: la foto se va del disco en la mantención.
    db.con(|c| c.execute("DELETE FROM incidentes WHERE id = ?1", [a])).unwrap();
    // Un aviso que se cerró hace más de un día (robo dura 12 horas sin novedades).
    db.con(|x| x.execute("UPDATE incidentes SET actualizado = actualizado - 2 * 86400 WHERE id = ?1", [c])).unwrap();
    assert_eq!(fotos::limpiar_en(&db, carpeta(), ahora()).unwrap(), 2);
    assert!(!existe(&claves[0]));
    assert!(existe(&claves[1]));
    assert!(!existe(&claves[2]));
    let (s, _, _) = pedir(&app, Request::get(format!("/api/v1/fotos/{}", claves[0])).body(Body::empty()).unwrap()).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    // «Borrar mis datos» se lleva también las fotos que quedaban.
    let (s, _) = json_de(&app, "DELETE", "/api/v1/dispositivos/yo", Some(&t), None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(fotos::limpiar_en(&db, carpeta(), ahora()).unwrap(), 1);
    assert!(!existe(&claves[1]));
}

#[tokio::test]
async fn retencion_maxima_y_revision() {
    let (app, db) = app();
    let t = token(&app).await;
    let id = avisar(&app, &t, "mascota_perdida", "Se perdió Rucio, perro grande negro", -33.46).await;
    let (_, v1) = subir(&app, Some(&t), id, foto(300, 200), None).await;
    let (_, v2) = subir(&app, Some(&t), id, foto(300, 200), None).await;
    let (vieja, nueva) = (v1["id"].as_str().unwrap(), v2["id"].as_str().unwrap());
    // Un aviso en revisión por denuncias no muestra sus fotos.
    db.con(|c| c.execute("UPDATE incidentes SET revision = 1 WHERE id = ?1", [id])).unwrap();
    let (s, _, _) = pedir(&app, Request::get(format!("/api/v1/fotos/{nueva}")).body(Body::empty()).unwrap()).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (_, l) = json_de(&app, "GET", &format!("/api/v1/fotos?incidentes={id}"), None, None).await;
    assert_eq!(l, json!({}));
    // A los 30 días se borra aunque el aviso siga activo.
    db.con(|c| c.execute("UPDATE fotos SET creado = creado - 31 * 86400 WHERE clave = ?1", [vieja])).unwrap();
    assert_eq!(fotos::limpiar_en(&db, carpeta(), ahora()).unwrap(), 1);
    assert!(!existe(vieja));
    assert!(existe(nueva));
}
