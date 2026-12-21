fn main() {
    // lib.rs usa cfg(mobile) y cfg(desktop), que define tauri-build. Los
    // declaramos igual para compilar sin Tauri (cargo test --no-default-features).
    println!("cargo::rustc-check-cfg=cfg(mobile)");
    println!("cargo::rustc-check-cfg=cfg(desktop)");

    // Con la lista de comandos, Tauri exige permiso explícito para cada uno
    // (allow-revisar, allow-categorias, nativo:allow-dictar... en
    // capabilities/default.json).
    #[cfg(feature = "app")]
    tauri_build::try_build(
        tauri_build::Attributes::new()
            .app_manifest(tauri_build::AppManifest::new().commands(&["revisar", "categorias"]))
            .plugin("nativo", tauri_build::InlinedPlugin::new().commands(NATIVO)),
    )
    .expect("tauri-build no pudo preparar la app");
}

/// Comandos del plugin «nativo» (src/nativo.rs), escritos como los llama la
/// web: `invocar('plugin:nativo|accion_pendiente')`. No tienen código en Rust:
/// Tauri se los pasa a NativoPlugin.kt en lowerCamelCase (`accionPendiente`).
/// La prueba `los_comandos_de_kotlin_calzan_con_build_rs` revisa que calcen.
#[cfg_attr(not(feature = "app"), allow(dead_code))]
const NATIVO: &[&str] = &[
    "accion_pendiente",
    "dictar",
    "parar_dictado",
    "push_estado",
    "push_activar",
    "push_desactivar",
    "abrir_ajustes",
];
