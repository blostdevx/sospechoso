# Product

> Lo marcado *(inferido)* sale de investigación previa y falta confirmarlo con vecinos.

## Platform

web

## Stack

Rust: núcleo compartido (sospechoso-core), servidor Axum + SQLite y app Android con Tauri 2, que envuelve la interfaz web. Interfaz en HTML, CSS y JavaScript sin framework, para que el APK sea liviano y rápido. El proyecto pide Rust y un APK; Tauri y una interfaz sin framework lo hacen liviano.

## Users

- Vecinas y vecinos de barrios chilenos, de 25 a 75 años, que hoy se enteran de lo que pasa en su cuadra por grupos de WhatsApp y por la junta de vecinos *(inferido)*.
- Lo usan en dos momentos muy distintos. Uno es el susto: de noche, con una mano, con poca luz y el corazón acelerado, necesitan avisar o pedir ayuda en segundos. El otro es la calma: revisan cómo está la cuadra o leen el resumen de la semana con tiempo.
- Usuarios secundarios: dirigentes de juntas de vecinos y quienes buscan una mascota perdida o reportan una luminaria apagada.

## Product Purpose

App vecinal abierta y gratuita para avisar lo que pasa en la cuadra sin alimentar el miedo ni el prejuicio. Lo hace así:

- Los avisos describen conductas, no personas.
- Los vecinos los confirman o desmienten, y los avisos caducan solos.
- La app entrega contexto (lo normal del barrio) en vez de alarma permanente.
- El botón de emergencia lleva directo al 133, 131 o 132.

Éxito: avisos útiles y verificados, menos rumores y una cuadra que se siente más tranquila, no más asustada.

## Positioning

Es lo contrario de las apps de alarma vecinal de pago, que monetizan el miedo:

- Todo gratis y sin límite de lectura.
- Código abierto (AGPL-3.0).
- Un moderador que frena el perfilamiento racial o por apariencia antes de publicar.
- Confirmación comunitaria con caducidad.
- Ubicación siempre aproximada (unos 100 m).
- Un resumen semanal que compara con lo normal del barrio en vez de sumar alarmas.

## Operating Context

- Teléfonos Android de gama media o baja, con datos móviles intermitentes *(inferido)*.
- Uso nocturno frecuente.
- Se comparte por WhatsApp.
- Hay números de emergencia de Chile: 133 Carabineros, 131 SAMU, 132 Bomberos, 134 PDI y *4242 Denuncia Seguro.

## Capabilities and Constraints

- **Funciones:** avisar en pocos toques, con 15 categorías. No existe la categoría "persona sospechosa".
  - Moderación local con explicación.
  - Agrupación de avisos del mismo hecho.
  - Votos "lo vi", "falsa alarma" y "ya se resolvió".
  - Radar de la cuadra con distancia y dirección.
  - Avisos en vivo (SSE) y cola sin señal.
  - Resumen semanal y perfil con niveles y logros que premian acertar, no publicar más.
  - IA opcional (Claude o Groq) para ordenar el texto. Viene apagada por defecto.
- **Restricciones:**
  - Ley 21.719 de datos personales: lo mínimo necesario.
  - Ley 20.609: sin rasgos físicos, etnia ni nacionalidad.
  - Nada copiado de otras apps del rubro.
- **Sin decidir:** notificaciones con la app cerrada (FCM o UnifiedPush), mapa con calles y alojamiento público del servidor.

## Brand Commitments

- Nombre: SOSpechoso, en una palabra, con "SOS" destacado.
- Mascota: Quiltro, un perro de la calle que duerme cuando todo está tranquilo y para las orejas cuando hay algo.
- Voz: español de Chile, cercana y con humor liviano en la calma. Clara, breve y seria en la emergencia. Nunca alarmista.

## Evidence on Hand

- Investigación de funciones y 483 reseñas de usuarios de apps del rubro: el 81 % de las reseñas recientes reclama por límites de lectura pagados.- No hay testimonios, usuarios, municipios aliados ni métricas reales: no inventarlos. Los datos de ejemplo se marcan como tales.

## Product Principles

1. Conductas, no personas.
2. La calma también es información: mostrar lo normal, no solo lo malo.
3. Lo urgente nunca depende de la red ni de la IA: llamar siempre funciona.
4. Premiar acertar, nunca publicar más.
5. Privacidad por defecto: ubicación aproximada y datos que se olvidan.

## Accessibility & Inclusion

- WCAG 2.2 AA.
- Botones grandes, de 48 px o más, usables con una mano y con estrés.
- Opción de letra grande.
- Respeta prefers-reduced-motion.- Funciona con lector de pantalla.
- Lenguaje simple para personas mayores *(inferido)*.
