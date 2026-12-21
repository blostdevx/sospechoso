# Cuentas: cómo se protegen

La cuenta es opcional. Leer, avisar y usar SOS nunca la piden. Sin una clave maestra en el servidor, las cuentas están apagadas.

No pide nombre, correo, teléfono, RUT ni documento. **No verificamos identidad con carné (KYC):** obligaría a guardar justo los datos cuya filtración haría más daño, y no evita que alguien mienta en un aviso.

| Tema | Cómo |
|---|---|
| Passkeys | WebAuthn. Es la forma recomendada y resiste sitios falsos |
| Contraseña | 12 caracteres o más, revisada contra una lista local de claves filtradas. Argon2id (47.104 KiB, 1 vuelta, 1 hilo) con pepper opcional. Siempre con segundo factor |
| App de códigos | TOTP. El secreto va cifrado con XChaCha20-Poly1305 |
| Recuperación | 10 códigos de un uso, de 80 bits, guardados como huella. No hay correo ni SMS |
| Sesiones | 256 bits al azar, guardados como SHA-256. Cookie `__Host-` y protección CSRF |
| Duración | 1 h sin uso y 24 h en total. Con cargo: 15 min y 12 h |
| Acciones delicadas | Piden confirmar de nuevo; vale 5 minutos |
| Intentos fallidos | 5 libres, luego espera creciente hasta 15 min. A los 100 seguidos, 24 h de bloqueo |
| Cargos | Administrar y moderar no van en la misma cuenta. Los roles de la instancia piden passkey y que otra persona apruebe dentro de 72 h |
| Primer administrador | Enlace de un uso, 15 minutos, creado desde la consola. No hay clave por defecto |
| Auditoría | Solo agrega filas, encadenadas por hash y selladas con la clave maestra. Revísala con `admin verificar-auditoria` |
| Datos | Del origen queda solo el comienzo de la IP: accesos 90 días, intentos 7 |

## Lo que conviene saber

- **Quien pierde sus llaves y sus códigos pierde la cuenta.** No tenemos cómo comprobar quién es.
- Recuperar una cuenta que solo usa passkey con un único código es más débil que entrar con ella. Según NIST SP 800-63B-4 ese paso no llegaría al nivel AAL2. Con un cargo, un código no basta.
- Una cuenta une los teléfonos de una persona. Sin cuenta se guarda menos.
- Quien tiene la base **y** la clave maestra puede descifrar los secretos TOTP. Guárdalas separadas.
- Cambiar el dominio deja inservibles las passkeys: decide el dominio antes de abrir cuentas.
