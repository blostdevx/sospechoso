use sospechoso_server::{Estado, crear_app};
use std::net::SocketAddr;
use tracing_subscriber::EnvFilter;

/// Hay plataformas que esperan solo 5 segundos antes de matar el proceso.
const PLAZO_APAGADO: std::time::Duration = std::time::Duration::from_secs(3);

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    // sospechoso-server admin …: subcomandos de consola (identidad/cli.rs).
    if let Some(codigo) = sospechoso_server::identidad::cli::ejecutar(&std::env::args().collect::<Vec<_>>()) {
        std::process::exit(codigo);
    }
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .init();

    let direccion: SocketAddr = std::env::var("SOSPECHOSO_DIRECCION")
        .unwrap_or_else(|_| "127.0.0.1:8080".to_string())
        .parse()?;
    let ruta_db = std::env::var("SOSPECHOSO_DB").unwrap_or_else(|_| "sospechoso.db".to_string());

    let estado = Estado::abrir(&ruta_db)?;
    estado.lanzar_mantencion();
    sospechoso_server::modulos::push::lanzar(&estado);
    sospechoso_server::respaldo::lanzar(&estado.db);
    let db = estado.db.clone();
    tracing::info!("IA: {}", estado.asistente.motor());

    let listener = tokio::net::TcpListener::bind(direccion).await?;
    tracing::info!("SOSpechoso escuchando en http://{direccion}");
    let (avisar, mut avisado) = tokio::sync::watch::channel(false);
    let servir = axum::serve(listener, crear_app(estado).into_make_service_with_connect_info::<SocketAddr>()).with_graceful_shutdown(async move {
        pedir_apagado().await;
        let _ = avisar.send(true);
    });
    tokio::select! {
        r = servir => r?,
        // Las conexiones en vivo no terminan solas: pasado el plazo se cortan y cada app se reconecta.
        _ = async {
            let _ = avisado.wait_for(|v| *v).await;
            tokio::time::sleep(PLAZO_APAGADO).await;
        } => {}
    }
    let _ = db.con(|c| c.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(())));
    tracing::info!("apagado en orden");
    Ok(())
}

/// Ctrl-C en la consola o SIGTERM, que es lo que mandan los contenedores y systemd.
async fn pedir_apagado() {
    use tokio::signal::unix::{SignalKind, signal};
    match signal(SignalKind::terminate()) {
        Ok(mut fin) => tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = fin.recv() => {}
        },
        Err(_) => {
            let _ = tokio::signal::ctrl_c().await;
        }
    }
}
