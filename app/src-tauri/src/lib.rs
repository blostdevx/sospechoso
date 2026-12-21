//! App Android de SOSpechoso.
//!
//! Empaqueta la interfaz de `web/` (la misma que sirve el servidor) y expone
//! la lógica de `sospechoso-core` como comandos nativos, para que el aviso se
//! revise aunque no haya señal. La IA no corre aquí: la clave de la API vive
//! solo en el servidor y jamás va dentro de la APK.

pub mod comandos;
#[cfg(feature = "app")]
mod nativo;

#[cfg(feature = "app")]
mod app {
    use crate::comandos::{self, Destino};
    use crate::nativo;
    use sospechoso_core::moderacion::Veredicto;
    use tauri::plugin::TauriPlugin;
    use tauri::{Manager, Runtime};
    use tauri_plugin_opener::OpenerExt;

    /// `invocar('revisar', { texto, categoria })` en app.js. Responde igual que
    /// `POST /api/v1/revisar`; si falla, app.js le pregunta al servidor.
    #[tauri::command(async)]
    fn revisar(texto: String, categoria: String) -> Result<Veredicto, String> {
        comandos::revisar(&texto, &categoria).map_err(|e| e.to_string())
    }

    /// Las categorías con sus números de emergencia, igual que
    /// `GET /api/v1/categorias`, para tenerlas sin red.
    #[tauri::command(async)]
    fn categorias() -> Vec<comandos::CategoriaInfo> {
        comandos::categorias()
    }

    /// El WebView de Android no sabe abrir `tel:` ni `sms:`: sin esto, «Llamar
    /// al 133» mostraría una página de error. Se mandan al marcador o a Mensajes.
    /// Los enlaces a otros sitios (la guía de UnifiedPush, los créditos del
    /// mapa) se abren en el navegador: dentro de la app quedarían sin salida.
    fn enlaces<R: Runtime>() -> TauriPlugin<R> {
        tauri::plugin::Builder::new("enlaces")
            .on_navigation(|webview, url| {
                let config = webview.app_handle().config();
                let host_dev = config.build.dev_url.as_ref().and_then(|u| u.host_str());
                if comandos::destino(url.scheme(), url.host_str(), host_dev) == Destino::Interfaz {
                    return true;
                }
                let app = webview.app_handle().clone();
                let url = url.to_string();
                // open_url espera la respuesta de Android, que llega por el hilo de
                // la interfaz, el mismo que corre este callback: desde aquí se trabaría.
                std::thread::spawn(move || {
                    let _ = app.opener().open_url(url, None::<&str>);
                });
                false
            })
            .build()
    }

    pub fn run() {
        let builder = tauri::Builder::default()
            .plugin(tauri_plugin_notification::init())
            // Sin el script que intercepta clics: la web no puede pedir abrir nada.
            .plugin(
                tauri_plugin_opener::Builder::new()
                    .open_js_links_on_click(false)
                    .build(),
            )
            .plugin(enlaces())
            // Accesos rápidos, dictado y UnifiedPush (Kotlin en Android).
            .plugin(nativo::init());

        // En escritorio el plugin devuelve una posición falsa (0, 0); sin él,
        // app.js recurre a la geolocalización del navegador.
        #[cfg(mobile)]
        let builder = builder.plugin(tauri_plugin_geolocation::init());

        builder
            .invoke_handler(tauri::generate_handler![revisar, categorias])
            .run(tauri::generate_context!())
            .expect("no se pudo abrir SOSpechoso");
    }
}

#[cfg(feature = "app")]
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    app::run();
}
