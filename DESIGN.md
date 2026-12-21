# DESIGN.md: SOSpechoso

## Mundo: «tablero de andén»

La app se ve como un papel impreso con un letrero de puntos encima: el letrero de una estación que dice cómo está tu cuadra.

- Todo es cuadrado.
- Las cosas que se tocan llevan borde de tinta y una sombra dura que se hunde al presionarlas.
- La pantalla tiene una sola voz de máquina (mono) y una voz humana (Atkinson) para lo que escriben los vecinos.

Este mundo reemplaza al anterior (tarjetas redondeadas, sombras suaves, vidrio y desenfoque), que se descartó porque "se veía hecho por IA".

## El encargo que me di (prompt de diseño)

> Diseña como alguien que imprime carteles para su barrio y arma letreros LED en un hackathon, no como un generador de plantillas. Antes de agregar algo, pregúntate si un vecino de 70 años lo necesita para entender o para actuar. Si no, sácalo.
>
> 1. **Cuadrado.** Radio 0 en todo. Solo el radio de selección conserva su círculo, porque es su forma estándar.
> 2. **Tinta, no humo.**
>    - Bordes de 2 px en tinta en todo lo que se toca.
>    - Sombra dura de 3 px sin desenfoque, que se hunde con translate(3px, 3px) al presionar.
>    - Nada de sombras suaves, degradados decorativos, vidrio, desenfoque, halos ni brillos.
> 3. **Dos voces.**
>    - JetBrains Mono para la app: títulos, botones, etiquetas, cifras, distancias y horas.
>    - Atkinson Hyperlegible Next para lo que escribe un vecino y para los textos largos.
>    - Las etiquetas van en MAYÚSCULAS chicas con tracking 0.08em.
> 4. **Un letrero, no diez.**
>    - El letrero de puntos (5 × 7) es la firma visual. Va solo en el estado del inicio, en el tablero del barrio y en la marca.
>    - Se enciende una vez, columna a columna. Si el texto no cambia, no se vuelve a encender.
> 5. **Color con trabajo.**
>    - Papel #f1eee6 y tinta #161514; de noche, carbón #161513 y hueso #ece7dc.
>    - El amarillo andén (#ffd21f) es solo la acción principal.
>    - El rojo es solo lo urgente y SOS.
>    - Los cinco colores de familia (delito, emergencia, convivencia, mascotas y barrio) solo marcan categoría.
>    - Nada de morado ni índigo de relleno.
> 6. **El estado se dibuja.** Borde continuo si está confirmado, punteado si no, y tenue si caducó, no solo con color.
> 7. **Quiltro en pixeles.** Es la mascota y el termómetro emocional: duerme, está atento o feliz. Va dibujado a mano en 16 × 14, sin emoji.
> 8. **Nada de relleno de IA.**
>    - Sin emoji como íconos.
>    - Sin texto chico sobre el título (eyebrow).
>    - Sin numerar secciones 01/02/03.
>    - Sin tarjetas iguales con ícono más título más texto como estructura de página.
>    - Sin texto con degradado.
>    - Sin franja de color en el borde izquierdo.
>    - Sin hero centrado.
> 9. **Movimiento mecánico.**
>    - Las cosas se presionan, se estampan y se encienden, con pasos (steps()) y salidas rápidas.
>    - Nada flota ni se desenfoca.
>    - SOS aparece firme.
>    - Con «Movimiento: Reducido» o la preferencia del sistema, todo queda quieto.
> 10. **Mide.**
>     - Contraste AA o más.
>     - Toques de 48 px o más.
>     - Probar en un celular de 390 px, de día y de noche, antes de dar algo por listo.

## Referencias

Se tomó de cada referencia un rasgo puntual; no se copia ninguna.

- **hackinfrafuturo.cl:** papel tibio, todo en mono y cifras en matriz de puntos con los puntos apagados a la vista.
- **indies.la:** mascota en pixel art, tono cercano y botones de bloque.
- **vigoris.tech:** un solo acento fuerte y etiquetas mono.

## Tokens

| Token | Día | Noche | Uso |
|---|---|---|---|
| --suelo | #f1eee6 | #161513 | fondo |
| --placa | #fbfaf5 | #1e1c19 | superficies que se tocan |
| --tinta | #161514 | #ece7dc | texto y bordes |
| --tinta-2 | #57534b | #aaa395 | texto secundario |
| --regla | #cdc7b9 | #3b3832 | divisiones finas |
| --franja | #ffd21f | #ffd21f | acción principal |
| --alarma | #d42a20 | #ff6a5c | urgente, SOS |
| --sombra | 3px 3px 0 tinta | 3px 3px 0 #6a6459 | objetos que se tocan |

- **Letras:** JetBrains Mono 100–800 y Atkinson Hyperlegible Next 200–800, autoalojadas con licencia OFL en web/fuentes/.
- **Medidas:** la base es 18 px (112,5 %) y existe un modo de letra grande. El punto del letrero mide 3 px (2,6 px en pantallas angostas).

## Archivos

- `web/mundo.css`: el mundo (tokens y piezas). Va después de los módulos y antes de `movimiento.css`.
- `web/movimiento.css`: el movimiento mecánico y las View Transitions.
- `app.js`:
  - `quiltro()`: el perro en pixeles.
  - `matrizHtml()` y `matrizar()`: el letrero. Cualquier elemento con `data-matriz` se convierte solo.
  - `encender()`: enciende el letrero con la Web Animations API, porque la CSP no permite estilos en línea.
