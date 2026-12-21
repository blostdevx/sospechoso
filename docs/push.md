# Alertas con la app cerrada

SOSpechoso puede avisarte de una urgencia cerca de ti o de tus lugares aunque no tengas la app abierta. Lo hace con **Web Push**, el estándar abierto de los navegadores, con el contenido **cifrado de punta a punta** y sin depender de una cuenta de Google.

- Código del servidor: `crates/server/src/modulos/push.rs` (pruebas en el mismo archivo y en `crates/server/tests/push.rs`).
- Código de la app: `web/modulos/push.js`, `web/modulos/push.css` y los manejadores `push` y `notificationclick` al final de `web/sw.js`.

## Cómo funciona

1. **El servidor se identifica (VAPID, RFC 8292).** Al primer arranque crea un par de claves P-256 y lo guarda en la base (`push_claves`). También puede venir de `SOSPECHOSO_VAPID_PRIVADA` (clave privada de 32 bytes en base64url). `GET /api/v1/push/clave` entrega la clave pública, que el navegador usa como `applicationServerKey`.
2. **Tú das el permiso.** En Yo → *Alertas con la app cerrada* activas el interruptor. El navegador pide permiso para notificar y crea una suscripción con su propio servicio de push (Mozilla en Firefox, Apple en Safari, Google en Chrome). Esa suscripción es una dirección secreta más dos claves del navegador.
3. **La app le cuenta al servidor dónde avisarte.** `POST /api/v1/push/suscripciones` con la suscripción, hasta 6 zonas (Tú y Mis lugares), el perfil, las líneas y el horario tranquilo. Son los mismos que eliges en Yo → *Alertas*: no hay dos configuraciones.
4. **Pasa algo.** Cada aviso nuevo (o que se vuelve urgente, por ejemplo cuando deja de parecer rumor) pasa por la tarea de envío, que escucha los eventos en vivo del servidor. Busca las suscripciones cuyas zonas lo contienen, aplica perfil, líneas, horario y tope diario, y envía.
5. **El contenido viaja cifrado (RFC 8291, aes128gcm).** Solo el navegador de destino puede leerlo. El servicio de push ve bytes, el tamaño y la hora: no ve qué pasó ni dónde.
6. **El navegador muestra la notificación.** El service worker arma el texto («Encerrona cerca de Casa · A unos 300 m») con los nombres de tus zonas, que están solo en tu teléfono. Al tocarla se abre el mapa con el aviso.
7. **Si era falsa alarma, te lo decimos.** Cuando los vecinos lo marcan como falsa alarma o resuelto, llega un «Ya pasó» silencioso que reemplaza la notificación anterior.

### Qué decide si te llega

| Perfil | Urgencias* | Robo de vehículo y mascota perdida | Todo lo demás |
|---|---|---|---|
| Tranquilo | Siempre | No | No |
| Normal | Siempre | Hasta 3 al día | No |
| Alerta | Siempre | Sí | Sí |

\* Robo en curso, encerrona, disparos, pelea o violencia, incendio y accidente.

- El **horario tranquilo** (por defecto de 23:00 a 07:00, en tu zona horaria IANA, America/Santiago si no se indica) calla todo menos las urgencias.
- Las **líneas** que apagues en *Alertas* no te llegan, salvo urgencias.
- Los topes se cuentan **en el servidor**, por día de tu zona horaria. Hay techos contra abusos: 20 avisos al día con perfil Alerta y 12 urgencias al día.
- Nunca llega lo que publicaste tú, lo que parece rumor, lo que está oculto por denuncias ni lo de alguien que bloqueaste.
- Un mismo aviso llega una vez. Si se vuelve urgente, llega otra vez y reemplaza al anterior.

### API

| Método y ruta | Qué hace |
|---|---|
| `GET /api/v1/push/clave` | Clave pública VAPID: `{ "clave": "BPx…" }` |
| `POST /api/v1/push/suscripciones` | Crea o reemplaza tu suscripción (requiere el token del dispositivo) |
| `GET /api/v1/push/suscripciones` | Lo que el servidor guarda de ti, sin las claves del navegador; 404 si no hay |
| `DELETE /api/v1/push/suscripciones` | Te da de baja y borra tus zonas |
| `POST /api/v1/push/prueba` | Te manda una alerta de prueba (no cuenta para el tope) |

Cuerpo del `POST` (acepta tal cual la salida de `PushSubscription.toJSON()`):

```json
{
  "endpoint": "https://updates.push.services.mozilla.com/wpush/v2/…",
  "keys": { "p256dh": "BCVx…", "auth": "BTBZ…" },
  "zonas": [{ "lat": -33.4378, "lon": -70.6505, "radio": 1500 }],
  "perfil": "normal",
  "lineas": ["delito", "emergencia", "mascotas"],
  "silencio": { "desde": "23:00", "hasta": "07:00" },
  "zona_horaria": "America/Santiago"
}
```

Lo que viaja cifrado hasta el teléfono:

```json
{ "v": 1, "tipo": "aviso", "id": 123, "titulo": "Encerrona", "linea": "Sin confirmar. Si hay peligro, llama al 133.",
  "ruta": "/?aviso=123", "urgente": true, "zona": 0, "metros": 300 }
```

`tipo` puede ser `aviso`, `cierre` («Ya pasó») o `prueba`. Cabeceras del envío: `TTL` de 30 minutos para urgencias (una urgencia vieja ya no sirve) y 6 horas para el resto, `Urgency: high` en urgencias y `Topic` por aviso, para que un aviso pendiente se reemplace por su versión nueva.

### Entregas

- Reintentos acotados: 3 intentos con espera creciente ante falta de red, 429 o 5xx (respeta `Retry-After` hasta 30 s).
- 404 o 410: la suscripción ya no existe y se borra al tiro. 403: la suscripción no es de esta clave y también se borra; la app la rehace sola la próxima vez que se abre.
- 10 fallos seguidos: se borra.

## Privacidad

- **Lo que guarda el servidor:** la dirección de la suscripción, las dos claves públicas del navegador, tus zonas redondeadas a unos 100 m, el perfil, las líneas, el horario tranquilo, tu zona horaria y cuántas alertas te mandó hoy. Nada de nombres, correo ni teléfono.
- **Lo que no guarda:** tu ubicación exacta, los nombres de tus lugares (quedan en el teléfono) ni el contenido de las alertas.
- **Cuándo se borra:** al apagar el interruptor, al tocar *Borrar mis datos* (la tabla cuelga del dispositivo con `ON DELETE CASCADE`), si el servicio de push dice que la suscripción ya no existe, o tras 90 días sin abrir la app. Qué aviso le llegó a quién se olvida a los 3 días.
- **Lo que ve el servicio de push:** que este servidor le mandó un mensaje cifrado a esa suscripción, a qué hora y de qué tamaño. Nada más.
- **Protección del servidor:** solo acepta direcciones `https` hacia nombres de dominio públicos, no sigue redirecciones y descarta direcciones de red privada al resolver, para que nadie use las suscripciones para atacar la red interna.
- La app lo explica en una línea junto al interruptor: *para avisarte con la app cerrada, el servidor necesita saber tus zonas aproximadas; se borran al apagar la opción o al borrar tus datos*.

## Configuración del servidor

| Variable | Para qué |
|---|---|
| `SOSPECHOSO_VAPID_PRIVADA` | Fija la clave VAPID (base64url). Si cambia, las suscripciones viejas dejan de servir y se rehacen solas al abrir la app. |
| `SOSPECHOSO_VAPID_CONTACTO` | `mailto:` o `https:` para que los servicios de push sepan a quién escribir. **Ponla en producción**: Apple puede rechazar envíos sin un contacto válido. |
| `SOSPECHOSO_PUSH_PERMITIR_LOCAL=1` | Solo para pruebas: acepta `http` y direcciones locales (un receptor de prueba). Nunca en producción. |

## Android: el plan con UnifiedPush

El WebView de Android (la APK con Tauri) no tiene Push API, y la vía habitual en Android, Firebase Cloud Messaging, obliga a pasar por Google. El plan es **UnifiedPush**, un estándar abierto en el que el usuario elige quién le entrega las notificaciones:

1. **Distribuidora.** El usuario instala una app distribuidora, por ejemplo **ntfy** (de F-Droid o de la tienda). Puede usar el servidor público de ntfy o uno propio de la junta de vecinos o del municipio. Quien ya tiene una (por ejemplo, porque usa otra app con UnifiedPush) no instala nada más.
2. **Biblioteca connector.** La APK integra el connector de UnifiedPush para Android (`org.unifiedpush.android:connector`) a través de un plugin de Tauri en Kotlin. El connector pide a la distribuidora una dirección para SOSpechoso.
3. **El mismo endpoint Web Push.** UnifiedPush habla Web Push (RFC 8030 con cifrado RFC 8291 y VAPID). La app genera su par de claves P-256 y su secreto de 16 bytes, y manda al mismo `POST /api/v1/push/suscripciones` la dirección que le dio la distribuidora y esas claves, con la clave VAPID de `GET /api/v1/push/clave`. **El servidor no cambia:** cifra y firma igual, y la distribuidora entrega el mensaje sin poder leerlo.
4. **Mostrar el aviso.** El connector despierta la app con los bytes cifrados; el plugin los descifra con su clave privada (aes128gcm) y muestra una notificación nativa con el mismo texto y el mismo «Ya pasó». Las urgencias usan un canal de notificación con prioridad alta.
5. **Sin distribuidora.** Si el usuario no tiene ninguna, la app lo dice en una línea y ofrece instalar ntfy; mientras tanto avisa con la app abierta, como hoy.

Lo que falta para hacerlo: el plugin de Tauri (Kotlin, connector y descifrado), un canal de notificaciones para urgencias y probarlo con ntfy en un teléfono real. Hoy la APK muestra en Yo que esto llega pronto con UnifiedPush.

## Cómo probarlo

```sh
cargo test -p sospechoso-server push   # pruebas del módulo (incluye el vector del RFC 8291)
cargo test -p sospechoso-server --test push   # rutas, borrado y envío de punta a punta con un receptor local que descifra
```

Para probar a mano, abre la app en `http://localhost` o con https, ve a Yo → *Alertas con la app cerrada*, actívalas y toca *Enviar una alerta de prueba*.
