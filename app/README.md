# SOSpechoso para Android

La app Android empaqueta la misma interfaz de `web/` que sirve el servidor, usando [Tauri 2](https://v2.tauri.app/). Además expone parte de `sospechoso-core` como comandos nativos, para revisar un aviso aunque no haya señal.

> **La clave de la IA (Claude o Groq) jamás va en la APK.** La IA corre solo en el servidor (`crates/ai`): la app le pide `/api/v1/ordenar` y nunca habla con la IA directo. Cualquier cosa que viaje dentro de la APK (`web/`, `tauri.conf.json`, Gradle, variables de entorno al compilar) se puede sacar en minutos con un descompilador. No pongas claves ahí, ni para probar.

## Qué hay aquí

| Ruta | Qué es |
| --- | --- |
| `src-tauri/Cargo.toml` | Workspace propio (la raíz lo excluye) y perfil de release chico. |
| `src-tauri/src/comandos.rs` | Lógica de los comandos, sin Tauri, con sus pruebas. |
| `src-tauri/src/lib.rs` | Los `#[tauri::command]` (envoltorios delgados) y el arranque. |
| `src-tauri/tauri.conf.json` | Nombre, identificador, CSP y ventana única. |
| `src-tauri/capabilities/default.json` | Lo único que la interfaz puede pedirle al lado nativo. |
| `src-tauri/gen/android/` | Proyecto Android (Gradle) que generó `cargo tauri android init`, con cambios propios. |
| `src-tauri/icons/` | Íconos generados desde `web/icono-maskable.svg`. |

### Lo que la interfaz puede pedir

`web/app.js` detecta Tauri con `window.__TAURI_INTERNALS__` y usa:

| Llamada | Permiso en `capabilities/default.json` |
| --- | --- |
| `revisar` (`{ texto, categoria }`) | `allow-revisar` |
| `categorias` (respaldo sin red, aún no lo usa app.js) | `allow-categorias` |
| `plugin:geolocation\|check_permissions`, `request_permissions`, `get_current_position` | `geolocation:allow-…` de cada uno |
| `plugin:notification\|notify`, `request_permission` | `notification:allow-…` de cada uno |
| `plugin:notification\|is_permission_granted` (lo llama el propio plugin al cargar) | `notification:allow-is-permission-granted` |

Nada más: ni archivos, ni portapapeles nativo, ni abrir URL desde la web. Una prueba (`la_capacidad_permite_justo_lo_que_usa_la_interfaz`) revisa `app.js` y `web/modulos/`: falla si la interfaz empieza a llamar algo que la capacidad no permite, o si la capacidad permite algo que nadie usa.

Los enlaces `tel:` (Llamar al 133) y `sms:` (avisar a contactos de confianza) los intercepta Rust y los abre en el marcador o en Mensajes. Sin eso, el WebView de Android muestra una página de error.

### Permisos de Android

En `gen/android/app/src/main/AndroidManifest.xml`:

- `INTERNET`.
- `ACCESS_COARSE_LOCATION` y `ACCESS_FINE_LOCATION`, **solo en primer plano**. Se piden las dos para que Android 12 o más nuevo deje elegir «Aproximada».
- `POST_NOTIFICATIONS`.
- Se quitan a la fuerza (`tools:node="remove"`): `ACCESS_BACKGROUND_LOCATION`, y `RECEIVE_BOOT_COMPLETED`, `WAKE_LOCK` y el receptor de arranque que trae el plugin de notificaciones para avisos programados, que no usamos.
- `allowBackup="false"`: los contactos de confianza y el código del dispositivo quedan solo en el teléfono, no en el respaldo en la nube.

Tráfico de red (`res/xml/network_security_config.xml`): todo por HTTPS. La APK de release no tiene excepciones. Solo la de debug (`src/debug/res/xml/`) permite tráfico en claro hacia `10.0.2.2` (el computador visto desde el emulador) y `127.0.0.1` (el propio teléfono, útil con `adb reverse`). La CSP de `tauri.conf.json` menciona esas dos direcciones también en release, pero ahí Android bloquea la conexión. Además deja pasar lo que pide el mapa (MapLibre): imágenes de `tiles.openfreemap.org` y su worker (`worker-src 'self' blob:`), igual que la CSP del servidor.

## Requisitos

- Rust 1.94.1 o más nuevo, con los targets de Android:
  `rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android i686-linux-android`
- tauri-cli 2: `cargo install tauri-cli --version ^2 --locked`
- Java 17 o más nuevo (probado con 21).
- Android SDK en `$HOME/Android/Sdk` con `cmdline-tools/latest`, y lo que instala el paso siguiente.

### Pendiente: licencias del SDK y NDK

Aceptar las licencias del SDK de Android es una decisión personal: nadie lo hace por ti. Léelas y, si estás de acuerdo:

```sh
export ANDROID_HOME="$HOME/Android/Sdk"
export PATH="$ANDROID_HOME/cmdline-tools/latest/bin:$ANDROID_HOME/platform-tools:$ANDROID_HOME/emulator:$PATH"

sdkmanager --licenses
sdkmanager --install "platform-tools" "platforms;android-37.0" "build-tools;37.0.0" "ndk;29.0.14206865"

# Para probar en el emulador
sdkmanager --install "emulator" "system-images;android-37.0;google_apis;x86_64"
avdmanager create avd -n sospechoso -k "system-images;android-37.0;google_apis;x86_64"
```

Después, en cada terminal donde compiles (o en tu `~/.bashrc`/`~/.zshrc`):

```sh
export ANDROID_HOME="$HOME/Android/Sdk"
export NDK_HOME="$ANDROID_HOME/ndk/29.0.14206865"
export PATH="$HOME/.cargo/bin:$ANDROID_HOME/platform-tools:$ANDROID_HOME/emulator:$PATH"
```

Si Gradle pide otra versión de plataforma o de build-tools, el error dice el nombre exacto: instálalo con `sdkmanager --install "<nombre>"`.

## APK de prueba (debug)

Todo se corre desde `app/src-tauri`:

```sh
cd app/src-tauri
cargo tauri android build --debug --apk --target x86_64    # emulador
cargo tauri android build --debug --apk --target aarch64   # teléfono
```

El comando muestra al final la ruta de la APK (queda en `gen/android/app/build/outputs/apk/`). Para instalarla: `adb install -r <ruta de la apk>`.

## Probar en el emulador contra el servidor local

1. En la raíz del repo, levanta el servidor (escucha en `127.0.0.1:8080`):
   `cargo run -p sospechoso-server`
2. Abre el emulador: `emulator -avd sospechoso`
3. Instala la APK de debug para `x86_64` (paso anterior) y ábrela.

Sin nada configurado, la app se conecta a `https://sospechoso.vigoris.tech` (`servidor()` en `web/app.js` y en los módulos `viaje`, `fotos`, `mapa` y `grupos`). Si levantas tu propia instancia, cambia esa dirección. Para apuntar a otro servidor desde la app: **Yo → Tu privacidad → Servidor**. En el emulador usa `http://10.0.2.2:8080`, que es el `127.0.0.1:8080` del computador; solo funciona en la APK de debug. Fuera de las dos direcciones de desarrollo, tiene que ser `https://`.

En un teléfono por USB: `adb reverse tcp:8080 tcp:8080` y en **Servidor** pon `http://127.0.0.1:8080`.

También sirve `cargo tauri android dev` (recarga al guardar): Tauri sirve `web/` en `127.0.0.1:1430` y lo conecta con `adb reverse`, que la configuración de red permite.

Qué revisar a mano en el emulador: que «Llamar al 133» abra el marcador, que el permiso de ubicación ofrezca «Aproximada», que llegue una notificación al activar las notificaciones en **Yo**, y que la barra de arriba no quede tapada por la barra de estado del teléfono.

## APK de release y tamaño

Meta: **menos de 15 MB por APK**. El perfil de release ya compila con `lto`, `opt-level = "s"`, `codegen-units = 1`, `panic = "abort"` y `strip`. Para no meter las cuatro arquitecturas en una sola APK, sepáralas:

```sh
cargo tauri android build --apk --split-per-abi --target aarch64 armv7
ls -lh gen/android/app/build/outputs/apk/*/release/*.apk
```

Para Google Play conviene `--aab` (Play entrega a cada teléfono solo su arquitectura). Firmar la APK necesita un keystore propio: sigue https://v2.tauri.app/distribute/sign/android/ y **nunca** subas el keystore ni `keystore.properties` al repo (ya están en `gen/android/.gitignore`).

## Íconos

Se generan desde `web/icono-maskable.svg`, la versión cuadrada a sangre pensada para la máscara del launcher (no desde `web/icono.svg`, que trae las esquinas redondeadas para la web). Si cambia el SVG:

```sh
cd app/src-tauri
cargo tauri icon ../../web/icono-maskable.svg
```

Eso reescribe `icons/` y los `mipmap-*` de `gen/android/app/src/main/res/`.

## Decisión pendiente: el identificador

`tauri.conf.json` usa `"identifier": "cl.sospechoso.app"`, que supone el dominio `sospechoso.cl`, **todavía no registrado**. Ese identificador es el nombre del paquete en Android: una vez publicada la app en una tienda ya no se puede cambiar. Antes de publicar, confirma el dominio o elige otro identificador. Si cambia:

1. Edita `identifier` en `tauri.conf.json`.
2. Regenera el proyecto Android: borra `gen/android` y corre `cargo tauri android init` (necesita el NDK).
3. Vuelve a aplicar los cambios propios (sección siguiente) y regenera los íconos.

## Si regeneras `gen/android`

`cargo tauri android init` reescribe el proyecto y borra estos cambios propios; vuelve a ponerlos (`git diff` ayuda):

- `app/src/main/AndroidManifest.xml`: permisos, `tools:node="remove"`, `networkSecurityConfig` y `allowBackup="false"`.
- `app/src/main/res/xml/network_security_config.xml`: la versión que se publica, sin tráfico HTTP.
- `app/src/debug/res/xml/network_security_config.xml`: solo para desarrollo, permite HTTP con tu computador. Si falta, la app de debug no llega a tu servidor local.

## Pruebas

```sh
cd app/src-tauri
cargo test --no-default-features                   # lógica de comandos.rs, sin compilar Tauri
cargo check --target aarch64-linux-android          # el código de Tauri para Android (no necesita el NDK)
cargo clippy --target aarch64-linux-android
```

`--no-default-features` apaga la función `app` (Tauri y plugins): así las pruebas corren en cualquier equipo, aunque no tenga webkit2gtk. En la raíz, `cargo test --workspace` no toca esta carpeta.
