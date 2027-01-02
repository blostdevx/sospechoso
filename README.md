# SOSpechoso

Software mantenido por la comunidad. Hecho en Chile por [Vigoris Tech](https://vigoris.tech).

App de seguridad vecinal, abierta y gratuita, hecha en Chile.

**Sospechamos de situaciones, no de personas.**

> **Estado:** en desarrollo. Funciona en el navegador, en [sospechoso.vigoris.tech](https://sospechoso.vigoris.tech), y como app para Android: [descarga la APK](https://github.com/blostdevx/sospechoso/releases/latest).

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

- No guardamos nombre, correo, número ni RUT: cada teléfono tiene un token anónimo, que el servidor guarda solo como hash.
- Sin cuenta se publica un solo aviso. Con cuenta sigues avisando y tu voto pesa según tu nivel. Se crea con Google o con un código al correo, y de los dos queda solo una huella. Se le puede sumar una passkey o una app de códigos.
- La app redondea tu ubicación a unos 100 m antes de enviarla, y el servidor la vuelve a difuminar. La ubicación exacta solo sale por SMS a tus contactos cuando aprietas SOS.
- Los vínculos entre avisos, votos y dispositivos se borran 30 días después de cerrado cada incidente.
- «Borrar mis datos» elimina todo lo tuyo del servidor.
- El mapa muestra dónde se avisa, no dónde es más peligroso. Por eso no hay mapa de calor.
- «Mis lugares» (hasta 5) se guardan solo en tu teléfono, redondeados a unos 100 m. Para avisarte en vivo, la app manda al servidor las zonas sin nombre, y el servidor no las guarda.
- Las calles del mapa vienen de un servidor de teselas (por defecto OpenFreeMap). Ese servidor ve qué zona del mapa estás mirando, pero no tu token ni tus avisos. Si no quieres eso, autohospeda las teselas (ver más abajo) o apaga el mapa.

## Contra bots y abusos

- Un teléfono sin cuenta puede avisar una vez. Todos los votos sin cuenta juntos, aunque sean miles, valen por un vecino. Con cuenta el voto pesa por nivel, y nadie confirma ni descarta por su cuenta.
- Desde una misma conexión cuentan hasta dos teléfonos por aviso. Votar desde lejos pesa como sin cuenta.
- Las ráfagas se publican, pero no hacen sonar los teléfonos hasta que un vecino con historia las confirme.
- Crear teléfonos en masa exige una prueba de cálculo. No usamos CAPTCHA ni servicios de terceros.
- Hay topes por conexión para pedidos, alertas en vivo e IA, y un modo «Defensa» en el panel de moderación.
- Un teléfono no puede ocultar solo el aviso de otro, y quien modera con cuenta no decide sobre lo suyo.

El detalle, con lo que **no** resuelve, está en [docs/seguridad.md](docs/seguridad.md). Para avisar de una falla, lee [SECURITY.md](SECURITY.md).

## Cómo está hecho

| Parte | Qué es |
|---|---|
| `crates/core` | Lógica pura en Rust: categorías, moderación, agrupación de incidentes, reputación, resumen semanal |
| `crates/ai` | Ayuda opcional para ordenar el texto (reglas locales o un modelo de lenguaje) |
| `crates/server` | Servidor Axum + SQLite, con alertas en vivo por SSE; sirve la web |
| `web/` | Interfaz en HTML, CSS y JavaScript sin frameworks, compartida por la web y la APK |
| `app/` | App Android con Tauri 2 (en construcción) |

### Levantarlo

Necesitas Rust 1.94 o más nuevo.

```sh
cargo run -p sospechoso-server
# abre http://127.0.0.1:8080
```

La IA es opcional y corre solo en el servidor. Si la IA falla, demora o llega a su límite de uso, siguen las reglas. Lo que propone la IA pasa igual por el moderador de reglas antes de publicarse. Nunca pongas una clave dentro de la APK.

### El mapa

Las fotos pasan por un detector de caras que corre en el teléfono: pico.js (MIT, incluido en `web/vendor/pico`). Se le escapan caras de perfil o muy chicas, así que la persona siempre revisa.

El mapa usa MapLibre GL JS (BSD-3, incluido en `web/vendor/maplibre`) con un estilo propio y teselas con el esquema de OpenMapTiles. La app lee la configuración en `GET /api/v1/mapa/config`. Sin WebGL o sin teselas, la app lo dice y la lista sigue mostrando todos los avisos.

Para autohospedar las teselas, sirve un TileJSON o una plantilla `{z}/{x}/{y}.pbf` en el mismo dominio detrás del mismo proxy que la app. Así no hay que tocar nada más. Si las sirves desde otro dominio, agrégalo a `img-src` y `connect-src` de la CSP en `crates/server/src/lib.rs` y en `app/src-tauri/tauri.conf.json`, porque la CSP es fija.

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

## Apoya el proyecto

SOSpechoso es gratis y no tiene publicidad. Si quieres ayudar a pagar el servidor y las mejoras, puedes [aportar lo que quieras por Mercado Pago](https://link.mercadopago.cl/vigoristech). Aportar no da puntos, nivel ni trato especial.

## Licencia

[AGPL-3.0](LICENSE). Si alguien modifica SOSpechoso y lo ofrece como servicio, tiene que publicar su código.

La tipografía Atkinson Hyperlegible Next se distribuye bajo la [SIL Open Font License 1.1](web/fuentes/OFL.txt).
