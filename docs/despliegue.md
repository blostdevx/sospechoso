# Publicar tu servidor

Pensado para Fly.io con el `Dockerfile` y el `fly.toml` del repo. Sirve igual para cualquier servidor con Docker detrás de un proxy con HTTPS.

## Antes de pagar

Fly pide tarjeta y **no ofrece un tope de gasto**. Según su página, leída el 20 de diciembre de 2026, el plan gratis cubre US$5 al mes, pero si lo superas cobra todo el mes desde el primer centavo. Revisa los precios vigentes y pon un aviso en tu banco.

## Pasos

1. Elige el dominio definitivo. Las passkeys quedan atadas a él.
2. Cambia `app` y `SOSPECHOSO_ORIGEN` en `fly.toml`.
3. Crea la clave en tu computador, **no en un chat ni en un archivo del repo**:
   `cargo run --release -p sospechoso-server -- admin generar-clave`
4. Guárdala en un gestor de contraseñas y en un segundo lugar. **Si la pierdes, pierdes los respaldos y las apps de códigos de las cuentas.**
5. `fly launch --no-deploy`, `fly volumes create datos --region iad --size 1` y `fly secrets set SOSPECHOSO_CLAVE_MAESTRA=... SOSPECHOSO_VAPID_CONTACTO=mailto:...`
   Escribe los secretos con un espacio al comienzo de la línea si tu consola lo usa para no guardar historial.
6. `fly deploy --ha=false` y `fly scale count 1`. **Nunca dos máquinas:** cada una tendría su propia base.
7. Crea el primer administrador: `fly ssh console` y dentro `setpriv --reuid=10001 --regid=10001 --clear-groups sospechoso-server admin invitar`. Hazlo con dos personas, porque los cargos necesitan que otra apruebe.
8. Completa los textos entre corchetes en `web/privacidad.html`, `web/terminos.html` y `SECURITY.md`, y haz que los revise un abogado.

## Revisa que quedó bien

- [ ] Abre solo con `https://`.
- [ ] Nadie llega al servidor sin pasar por el proxy. Con `SOSPECHOSO_PROXY_CONFIABLE=1` y acceso directo, cualquiera inventa su IP y se salta los topes.
- [ ] El proxy no guarda direcciones completas: llevan ubicación redondeada.
- [ ] Hay un archivo nuevo en `/datos/respaldos` cada día.
- [ ] Probaste restaurar uno.
- [ ] La cuenta de Fly y la de GitHub usan passkey o llave física.

## Respaldos

Se hace uno cifrado al día y se guardan 7. Están **en el mismo disco**: baja uno cada semana a otro lugar con `fly ssh sftp get`. No incluyen fotos.

Para restaurar:

```sh
sospechoso-server admin restaurar respaldo.sosp nueva.db
```

Deja una base nueva, no pisa la actual y cierra las sesiones. **Reaparece lo que la gente borró después de esa copia:** repite esos borrados si los conoces.

## Si te atacan

1. **Avisos falsos o muchos teléfonos nuevos:** Panel → Defensa → Encender por 2 horas. Lo ya publicado se retira desde «En revisión».
2. **El servidor no responde:** es un ataque de red. Actívalo en tu proveedor o pon un proxy con protección delante. Avisa por otro canal que en una emergencia se llama al 133, 131 o 132.
3. **Alguien entró o se filtró algo:**
   - Guarda una copia de la base y de los registros antes de tocar nada.
   - Cambia los secretos y cierra las sesiones.
   - Corre `admin verificar-auditoria`.
   - Anota qué datos, de cuánta gente y desde cuándo.
   - Avisa a las personas afectadas por la app. Desde el 15 de octubre de 2027, la Ley 21.719 obliga además a informar a la Agencia de Protección de Datos Personales. Confirma plazos con un abogado.
4. Después, publica qué pasó y qué cambió.
