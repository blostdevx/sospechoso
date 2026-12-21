// Borrado sin el teléfono: manda el código de borrado a /api/v1/borrar.
(() => {
  'use strict';
  const $ = (s) => document.querySelector(s);
  const form = $('#br-form');
  form.addEventListener('submit', async (ev) => {
    ev.preventDefault();
    const err = $('#br-error');
    const boton = form.querySelector('button[type="submit"]');
    const codigo = form.codigo.value.replace(/[^0-9a-z]/gi, '').toUpperCase();
    err.hidden = true;
    if (codigo.length !== 16) {
      err.textContent = 'El código tiene 16 letras y números. Revisa que esté completo.';
      err.hidden = false;
      form.codigo.focus();
      return;
    }
    boton.disabled = true;
    try {
      const r = await fetch('/api/v1/borrar', { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ codigo }), cache: 'no-store' });
      const datos = await r.json().catch(() => null);
      if (!r.ok) {
        throw new Error(r.status === 404 ? 'Ese código no existe o ya se usó. Revisa que lo hayas escrito bien.'
          : r.status === 429 ? 'Demasiados intentos. Espera 15 minutos antes de volver a probar.'
          : datos?.error || 'No se pudo borrar. Inténtalo de nuevo.');
      }
      form.hidden = true;
      const listo = $('#br-listo');
      listo.hidden = false;
      listo.focus();
    } catch (e) {
      err.textContent = e instanceof TypeError ? 'Sin conexión con el servidor. Inténtalo de nuevo.' : e.message;
      err.hidden = false;
      boton.disabled = false;
    }
  });
})();
