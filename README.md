# SOSpechoso

Software mantenido por la comunidad. Hecho en Chile por [Vigoris Tech](https://vigoris.tech).

App de seguridad vecinal, abierta y gratuita, hecha en Chile.

**Sospechamos de situaciones, no de personas.**

> **Estado:** en desarrollo. Funciona en el navegador; la APK para Android está en camino.

## Qué hace

- **La línea de tu cuadra.** Los avisos cercanos, ordenados por distancia desde ti. Cada estación muestra su estado con la forma de la línea: punteada si nadie lo ha confirmado, segmentada si es probable, llena si está confirmado.
- **Avisar en tres toques.** Eliges qué pasa, lo cuentas en una frase y revisas antes de publicar. Si es urgente, la app te ofrece llamar primero al 133, 131 o 132.
- **Revisión antes de publicar.** Un moderador de reglas que funciona sin conexión detiene nacionalidad, color de piel, prejuicios, insultos a personas, funas y acusaciones, y oculta teléfonos, RUT, correos y patentes (salvo la del auto robado). Se mide contra 83 frases de prueba y 47 contrafactuales, la misma frase cambiando solo el origen o el color: la regla es pareja para todos.
- **Los vecinos confirman.** «Lo vi», «Falsa alarma» y «Ya pasó». Varios avisos del mismo hecho se juntan en uno. Equivocarse de buena fe no quita puntos.
- **Botón SOS.** Llamadas directas a Carabineros, SAMU y Bomberos, tus coordenadas para dictarlas al 133 y un SMS a tus contactos de confianza.
- **Tu semana.** Cuántos avisos hubo por línea, en una escala fija y comparados con lo normal de tu zona, incluidas las buenas noticias.
- **Alertas en vivo** sin saturar: lo urgente llega al tiro; lo demás, máximo tres al día, y siempre se avisa cuando ya pasó.
- **Funciona sin señal.** Si no hay conexión, el aviso queda en cola y se envía después.

## Privacidad

- Sin nombre, correo, teléfono ni RUT: cada teléfono tiene un token anónimo, que el servidor guarda solo como hash.
- La cuenta es opcional (sirve para recuperar el acceso y para quienes moderan). Usa passkeys o contraseña con segundo factor, y tampoco pide datos personales.
- La app redondea tu ubicación a unos 100 m antes de enviarla, y el servidor la vuelve a difuminar. La ubicación exacta solo sale por SMS a tus contactos cuando aprietas SOS.
- Los vínculos entre avisos, votos y dispositivos se borran 30 días después de cerrado cada incidente.
- «Borrar mis datos» elimina todo lo tuyo del servidor.
- El mapa muestra dónde se avisa, no dónde es más peligroso. Por eso no hay mapa de calor.
- «Mis lugares» (hasta 5) se guardan solo en tu teléfono, redondeados a unos 100 m. Para avisarte en vivo, la app manda al servidor las zonas sin nombre, y el servidor no las guarda.
- Las calles del mapa vienen de un servidor de teselas (por defecto OpenFreeMap). Ese servidor ve qué zona del mapa estás mirando, pero no tu token ni tus avisos. Si no quieres eso, autohospeda las teselas (ver más abajo) o apaga el mapa.

## Contra bots y abusos

- Un teléfono nuevo puede avisar al tiro, pero su voto pesa poco durante un día. Todos los nuevos juntos valen por un vecino.
- Desde una misma conexión cuentan hasta dos teléfonos por aviso. Votar desde lejos pesa como nuevo.
- Las ráfagas se publican, pero no hacen sonar los teléfonos hasta que un vecino con historia las confirme.
- Crear teléfonos en masa exige una prueba de cálculo. No usamos CAPTCHA ni servicios de terceros.
- Hay topes por conexión para pedidos, alertas en vivo e IA, y un modo «Defensa» en el panel de moderación.
- Un teléfono no puede ocultar solo el aviso de otro, y quien modera con cuenta no decide sobre lo suyo.

El detalle, con lo que **no** resuelve, está en [docs/seguridad.md](docs/seguridad.md). Para avisar de una falla, lee [SECURITY.md](SECURITY.md).

## Cómo está hecho

| Parte | Qué es |
|---|---|
| `crates/core` | Lógica pura en Rust: categorías, moderación, agrupación de incidentes, reputación, resumen semanal |
| `crates/ai` | Ayuda opcional para ordenar el texto (reglas locales, Claude o Groq) |
| `crates/server` | Servidor Axum + SQLite, con alertas en vivo por SSE; sirve la web |
| `web/` | Interfaz en HTML, CSS y JavaScript sin frameworks, compartida por la web y la APK |
| `app/` | App Android con Tauri 2 (en construcción) |

### Levantarlo

Necesitas Rust 1.94 o más nuevo.

```sh
cargo run -p sospechoso-server
# abre http://127.0.0.1:8080
```

| Variable | Para qué | Por defecto |
|---|---|---|
| `SOSPECHOSO_DIRECCION` | Dirección y puerto | `127.0.0.1:8080` |
| `SOSPECHOSO_DB` | Archivo SQLite | `sospechoso.db` |
| `SOSPECHOSO_IA` | `groq` activa la ayuda de la IA (`claude` también, si se compila con `--features claude`) | apagada (solo reglas) |
| `SOSPECHOSO_MODELO` | Modelo de la IA elegida | `claude-opus-5-5` (Claude) u `openai/gpt-oss-120b` (Groq) |
| `GROQ_API_KEY` | Clave de Groq, solo con `SOSPECHOSO_IA=groq` | sin definir |
| `SOSPECHOSO_TESELAS` | TileJSON o plantilla `{z}/{x}/{y}` de las teselas vectoriales; `no` apaga el mapa | `https://tiles.openfreemap.org/planet` |
| `SOSPECHOSO_GLIFOS` | Fuentes de las etiquetas (`{fontstack}/{range}.pbf`) | las de OpenFreeMap, o `/fonts/...` en tu servidor de teselas |
| `SOSPECHOSO_TESELAS_ATRIBUCION` | Créditos que muestra el mapa | OpenFreeMap, OpenMapTiles y OpenStreetMap |
| `SOSPECHOSO_IA_DIA` | Consultas a la IA por día en todo el servidor | `500` |
| `SOSPECHOSO_CLAVE_MAESTRA` | Enciende las cuentas y los respaldos. Se crea con `sospechoso-server admin generar-clave` | sin definir |
| `SOSPECHOSO_CLAVE_MAESTRA_ARCHIVO` | Lo mismo, leído desde un archivo con permisos 0600 | sin definir |
| `SOSPECHOSO_PEPPER` | Secreto extra para las contraseñas | sin definir |
| `SOSPECHOSO_ORIGEN` | Dirección pública, con `https://` | `http://localhost:<puerto>` |
| `SOSPECHOSO_PROXY_CONFIABLE` | `1` si **todo** el tráfico pasa por tu proxy | apagado |
| `SOSPECHOSO_PROXY_CABECERA` | Cabecera donde el proxy pone la IP | `x-forwarded-for` |
| `SOSPECHOSO_FOTOS` | Carpeta de las fotos | junto a la base |
| `SOSPECHOSO_RESPALDOS` | Carpeta para un respaldo cifrado al día | apagado |
| `SOSPECHOSO_RESPALDOS_CANTIDAD` | Cuántos respaldos se guardan | `7` |
| `SOSPECHOSO_MAX_VIVAS` / `SOSPECHOSO_MAX_VIVAS_IP` | Tope de conexiones en vivo, total y por IP | `5000` / `300` |
| `SOSPECHOSO_OPERADOR_TOKEN` | Acceso al panel de moderación mientras no haya administradores con cuenta (32 caracteres o más) | panel apagado |

Para publicarlo en internet, sigue [docs/despliegue.md](docs/despliegue.md).

La IA es opcional y corre solo en el servidor. Para usar Claude, compila con `--features claude` e inicia sesión con `ant auth login` o define `ANTHROPIC_API_KEY` en el servidor. Para usar Groq, define `GROQ_API_KEY`. Si la IA falla, demora o llega a su límite de uso, siguen las reglas. Lo que propone la IA pasa igual por el moderador de reglas antes de publicarse. Nunca pongas una clave dentro de la APK.

### El mapa

El mapa usa MapLibre GL JS (BSD-3, incluido en `web/vendor/maplibre`) con un estilo propio y teselas con el esquema de OpenMapTiles. La app lee la configuración en `GET /api/v1/mapa/config`. Sin WebGL o sin teselas, la app lo dice y la lista sigue mostrando todos los avisos.

Para autohospedar las teselas, sirve un TileJSON o una plantilla `{z}/{x}/{y}.pbf` en el mismo dominio (por ejemplo `SOSPECHOSO_TESELAS=/teselas/planet`) detrás del mismo proxy que la app. Así no hay que tocar nada más. Si las sirves desde otro dominio, agrégalo a `img-src` y `connect-src` de la CSP en `crates/server/src/lib.rs` y en `app/src-tauri/tauri.conf.json`, porque la CSP es fija.

### Pruebas

```sh
cargo test --workspace
cargo clippy --workspace --all-targets
```

## Principios

- **Gratis de verdad.** Todas las funciones, sin suscripciones.
- **Conductas, no personas.** Se reporta lo que alguien hace, nunca cómo se ve, de dónde es ni su color de piel.
- **Privada por diseño.** Solo la información necesaria.
- **En una emergencia, primero el 133, 131 o 132.** La app ayuda al barrio; no reemplaza a Carabineros, SAMU ni Bomberos. Nunca salgas a enfrentar a nadie.

## Licencia

[AGPL-3.0](LICENSE). Si alguien modifica SOSpechoso y lo ofrece como servicio, tiene que publicar su código.

La tipografía Atkinson Hyperlegible Next se distribuye bajo la [SIL Open Font License 1.1](web/fuentes/OFL.txt).
