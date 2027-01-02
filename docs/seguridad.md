# Seguridad: qué protege, qué no y cómo se probó

Última revisión: 20 de diciembre de 2026. Es una revisión propia de Vigoris Tech. **No es una auditoría externa ni una certificación.** Antes de un lanzamiento masivo hace falta que la revise alguien independiente.

## Qué cuidamos

1. Que un aviso urgente real llegue.
2. Que nadie pueda asustar a un barrio con avisos falsos, ni apagar uno verdadero.
3. Que no se sepa quién avisó, dónde vive ni por dónde anda.
4. Que nadie sea apuntado por cómo se ve o de dónde viene.

## Abusos y qué los frena

| Ataque | Qué pasa |
|---|---|
| Crear miles de teléfonos | 10 rápidos por conexión. Después, prueba de cálculo. Si hay muchas altas en total, la prueba se pide a todos por 15 minutos |
| Ráfaga de avisos falsos | Se publican, pero dejan de sonar tras 2 por zona de 1 km, 3 por conexión o 40 en todo el servidor. Se recuperan de a poco |
| El mismo texto muchas veces | Desde la tercera vez en una hora no suena |
| Llenar el mapa sin cuenta | Un aviso por teléfono. Por conexión, 3 seguidos y después uno cada 40 minutos |
| Llenar el mapa con cuenta | 5 seguidos y después uno cada 20 minutos. Una casilla o un Google permite una sola cuenta, y borrarla no deja abrir otra por 30 días |
| Confirmar o desmentir en masa | Pesa por nivel (0,5 a 2,0) quien tiene cuenta hace un día, está a menos de 3 km y no se equivoca seguido. Todos los demás suman uno. Máximo 2 por conexión, y nadie decide solo |
| Ocultar un aviso con denuncias falsas | Mismas reglas de peso. Un aviso muy confirmado necesita más denuncias. Con 3 de cualquier tipo entra a la cola de revisión |
| Sumarse a un aviso y marcarlo «Ya pasó» | Solo lo puede cerrar por su cuenta quien lo publicó primero |
| Avisar desde dos ciudades a la vez | Un salto imposible (más de 50 km a más de 300 km/h) no suena |
| Ganar reputación con cuentas amigas | Solo cuenta el respaldo de vecinos con peso completo |
| Gastar la cuota de la IA | 30 por conexión y 500 al día. Después ordenan las reglas locales |
| Saturar la API | 600 pedidos de una vez y 20 por segundo por conexión |
| Agotar las alertas en vivo | 300 por conexión y 5.000 en total |
| Moderador que decide sobre lo suyo | Bloqueado si modera con cuenta y publicó desde un teléfono vinculado. Cada decisión queda en la auditoría |

Un aviso legítimo nunca se esconde por ser de un teléfono nuevo: lo que se frena es la notificación.

## Lo que NO resuelve

- **Un ataque de red masivo (DDoS)** no se detiene dentro de la app. Lo tiene que absorber el proveedor o un proxy delante. No expongas el servidor directo a internet.
- **Alguien paciente** puede conseguir varios correos, abrir cuentas y esperar un día. Los topes por conexión lo frenan, pero no lo impiden. Ahí hace falta moderación humana.
- **La ubicación se puede falsificar.** La app no puede comprobarla.
- **Las redes móviles comparten direcciones.** Vecinos de la misma compañía pueden chocar con un tope por conexión.
- **Un atacante puede gastar el cupo de una zona** y retrasar el sonido de avisos reales de teléfonos nuevos. Se siguen viendo, y los de vecinos antiguos tienen un cupo aparte.
- **El primer día todos son nuevos.** Los avisos se ven, pero suenan poco. Conviene partir con una cuenta oficial, como la junta de vecinos.
- **Los topes viven en memoria** y se reinician con el servidor.
- **Es un solo servidor con SQLite.** Si se cae, se cae todo. Nunca corras dos copias sobre la misma base.
- **El token de panel** es compartido: no dice qué persona actuó ni detecta conflictos. Cambia a cuentas en cuanto puedas.
- **Quien administra el servidor** puede leer la base y ver las direcciones IP del tráfico.
- **La ubicación redondeada viaja en la dirección** de algunas consultas. Apaga el registro de URL del proxy.
- **En la APK**, la sesión se guarda en el almacenamiento de la app, no en el llavero del teléfono. Las passkeys no se han probado ahí.
- **Las imágenes de Docker** no están fijadas por digest.

## Resultados medidos

Servidor compilado en modo release, en un computador de 8 hilos, con el atacante en la misma máquina. En un servidor chico los números serán menores.

| Prueba | Resultado |
|---|---|
| 20.000 lecturas, 100 a la vez | 2.302 por segundo, p95 58 ms, sin errores |
| 220 avisos simultáneos | todos guardados, p95 179 ms |
| 4.000 conexiones en vivo | todas abiertas, 106 MB de memoria |
| Un aviso urgente a esas 4.000 | llegó a todas en 55 ms |
| 239.653 pedidos desde una conexión | 238.637 rechazados; los 400 pedidos de vecinos respondieron bien, p95 38 ms |
| 300 teléfonos nuevos desde una conexión, sin resolver la prueba | 10 creados |
| Apagar con conexiones abiertas | 3,2 s, base íntegra |
| Respaldar andando y restaurar | mismas filas, íntegra; con otra clave no abre |

Además: 232 pruebas automáticas y, en Chrome, cuentas, passkeys, recuperación, prueba de cálculo, voto y panel.

**No probado:** la APK en un teléfono, la API real de Groq, un ataque desde muchas redes reales, ni el servidor publicado en internet.

## Cómo se guía

Usamos como referencia OWASP ASVS 5.0.0, OWASP MASVS v2.1.0 y NIST SP 800-63B-4. No declaramos cumplimiento de ninguna. Cuentas: [seguridad-identidad.md](seguridad-identidad.md).
