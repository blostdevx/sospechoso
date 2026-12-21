//! Plugin «nativo»: lo que la web le pide a Android y que ningún plugin de
//! Tauri trae hecho. Accesos rápidos (widget, mosaico de Ajustes rápidos y
//! atajos del ícono), dictado por voz y alertas con la app cerrada por
//! UnifiedPush.
//!
//! El código vive en Kotlin (`gen/android/app/src/main/java/cl/sospechoso/app/NativoPlugin.kt`).
//! Este plugin no atiende comandos en Rust: Tauri le pasa directo a Kotlin
//! cada `plugin:nativo|...` que la capacidad permita. En escritorio no hay nada
//! que registrar y esas llamadas fallan con «not found»; `web/modulos/nativo.js`
//! lo toma como «esto no es la app de Android».

use tauri::Runtime;
use tauri::plugin::{Builder, TauriPlugin};

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("nativo")
        .setup(|_app, _api| {
            // El paquete de las clases Kotlin, no el identificador de la app:
            // NativoPlugin.kt se queda en cl.sospechoso.app aunque este cambie.
            #[cfg(target_os = "android")]
            _api.register_android_plugin("cl.sospechoso.app", "NativoPlugin")?;
            Ok(())
        })
        .build()
}
