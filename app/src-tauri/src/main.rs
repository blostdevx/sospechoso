// En Android no se usa: ahí la app parte desde `run` (mobile_entry_point).
// Sirve para `cargo tauri dev` en escritorio.

fn main() {
    #[cfg(feature = "app")]
    sospechoso_app_lib::run();

    #[cfg(not(feature = "app"))]
    eprintln!("Compilado sin la función «app»: no hay interfaz que abrir.");
}
