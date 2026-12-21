# Seguridad

## Cómo avisar de una falla

**No abras un issue público.** Usa «Report a vulnerability» en la pestaña Security del repositorio de GitHub. Mientras no exista ese canal: contacto@vigoris.tech.

Cuéntanos qué parte falla, cómo repetirlo y qué podría lograr alguien. No incluyas datos de vecinos reales.

## Qué puedes esperar

Es un proyecto comunitario, sin recompensas en dinero. Nuestra meta es:

- responder en 3 días hábiles;
- decirte en 10 días si lo confirmamos y qué haremos;
- publicar el arreglo antes que el detalle, y darte crédito si quieres.

## Reglas para probar

- Prueba en **tu propia copia**: `cargo run -p sospechoso-server`.
- No ataques servidores de otras personas, no los satures ni publiques avisos falsos en ellos: podrías tapar una emergencia real.
- Si ves datos de alguien por accidente, detente, no los guardes y avísanos.

Si actúas de buena fe y sigues estas reglas, el proyecto no tomará acciones en tu contra. No podemos prometer lo mismo por quienes operan otros servidores.

## Versiones con arreglos

Solo la última versión de la rama principal, mientras no haya una versión 1.0.

Qué está protegido y qué no: [docs/seguridad.md](docs/seguridad.md).
