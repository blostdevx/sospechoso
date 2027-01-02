// Aplica en las páginas de texto la letra y el contraste elegidos en la app.
(() => {
  'use strict';
  let a = {};
  try { a = JSON.parse(localStorage.getItem('sosp.ajustes')) || {}; } catch { /* sin ajustes guardados */ }
  const r = document.documentElement;
  r.dataset.letra = a.letra || (a.letraGrande ? 'grande' : 'normal');
  r.dataset.contraste = (a.contraste ?? matchMedia('(prefers-contrast: more)').matches) ? 'alto' : 'normal';
  r.toggleAttribute('data-facil', !!a.facil);
  r.toggleAttribute('data-botones', !!a.botones);
  const d = document.querySelector('.doc-indice details');
  if (d && matchMedia('(max-width: 899px)').matches) d.open = false;
})();
