// Recorrido corto y opcional: señala cada parte de la app. Se puede saltar en
// cualquier paso y volver a ver desde Yo o Comunidad.
(window.SOSP_MODULOS = window.SOSP_MODULOS || []).push((s) => {
  'use strict';
  const { $, $$, ic } = s;
  const visible = (sel) => $$(sel).find((e) => e.getClientRects().length);
  const PASOS = [
    ['Este es tu barrio', 'Cada punto del mapa es un aviso de un vecino. Los colores dicen de qué se trata. Si prefieres una lista, está en Barrio.', '#mapa-lienzo'],
    ['Avisa lo que pasa', 'Toca Avisar, elige qué es y cuéntalo en una frase. Describe lo que pasa, no a la persona. Nadie ve tu nombre ni tu punto exacto.', '.nav a[data-ir="avisar"]'],
    ['Confirma o frena', 'Abre un aviso y toca «Lo vi» si es cierto, o «Falsa alarma» si no. Así el barrio sabe en qué confiar.', '#panel-cerca'],
    ['SOS siempre a mano', 'Llama al 133, 131 o 132, avisa a tus contactos o pide ayuda sin hablar. La app no llama por ti ni reemplaza a Carabineros.', '#boton-sos'],
    ['Sube de nivel', 'Ganas puntos cuando aciertas, y tu palabra pesa más. Para eso necesitas una cuenta: está en Yo.', '.nav a[data-ir="yo"]'],
    ['A tu manera', 'Letra más grande, más contraste, lectura en voz alta o alertas que vibran. Cámbialo ahora o después, en Yo.', '#boton-lugar', 'acceso'],
  ];
  let i = 0;
  let caja = null;
  let volverA = null;
  const fondo = () => $$('.saltar, .app, .nav');
  function ubicarFoco() {
    if (!caja) return;
    const el = PASOS[i][3] ? null : visible(PASOS[i][2]);
    const foco = $('.tuto-foco', caja);
    const carta = $('.tuto-carta', caja);
    foco.hidden = !el;
    caja.classList.toggle('sin-foco', !el);
    if (!el) { carta.style.top = ''; carta.style.bottom = ''; return; }
    const caj = [el, ...$$('.disco', el)].map((e) => e.getBoundingClientRect());
    const r = { left: Math.min(...caj.map((c) => c.left)), top: Math.min(...caj.map((c) => c.top)), right: Math.max(...caj.map((c) => c.right)), bottom: Math.max(...caj.map((c) => c.bottom)) };
    // Del mapa y de la lista se señala solo lo que se ve entre la barra, el panel y la navegación.
    const movil = innerWidth < 1024;
    const panel = visible('#panel-cerca')?.getBoundingClientRect();
    const nav = visible('.nav')?.getBoundingClientRect();
    if (movil && el.id === 'mapa-lienzo' && panel) r.bottom = Math.min(r.bottom, panel.top - 6);
    if (movil && el.id === 'panel-cerca' && nav) r.bottom = Math.min(r.bottom, nav.top - 6);
    const aire = 4;
    r.left = Math.max(2, r.left - aire); r.top = Math.max(2, r.top - aire);
    r.right = Math.min(innerWidth - 2, r.right + aire); r.bottom = Math.min(innerHeight - 2, r.bottom + aire);
    const alto = Math.min(r.bottom - r.top, innerHeight * 0.6);
    Object.assign(foco.style, { left: r.left + 'px', top: r.top + 'px', width: r.right - r.left + 'px', height: alto + 'px' });
    // La tarjeta va en la mitad que deja libre lo que señala.
    const abajo = r.top + alto / 2 < innerHeight / 2;
    carta.style.top = abajo ? '' : '16px';
    carta.style.bottom = abajo ? '16px' : '';
  }
  function pintar() {
    const [t, d, , extra] = PASOS[i];
    const ultimo = i === PASOS.length - 1;
    $('.tuto-carta', caja).innerHTML = '<div class="tuto-alto"><p class="tuto-n num">Paso ' + (i + 1) + ' de ' + PASOS.length + '</p>' +
      (ultimo ? '' : '<button class="enlace" type="button" data-accion="tuto-salir">Omitir</button>') + '</div>' +
      '<div class="tuto-via" aria-hidden="true">' + PASOS.map((_, k) => '<i class="' + (k < i ? 'hecho' : k === i ? 'actual' : '') + '"></i>').join('') + '</div>' +
      '<h2 id="tuto-t" tabindex="-1">' + t + '</h2><p id="tuto-d">' + d + '</p>' +
      (extra ? '<button class="btn" type="button" data-accion="tuto-acceso">' + ic('i-ojo') + 'Abrir accesibilidad</button>' : '') +
      '<div class="tuto-pie"><button class="btn primario" type="button" data-accion="tuto-sigue">' + (ultimo ? 'Listo, a la cuadra' : 'Siguiente') + '</button>' +
      (i ? '<button class="btn" type="button" data-accion="tuto-atras">Atrás</button>' : '') + '</div>';
    ubicarFoco();
    $('#tuto-t').focus({ preventScroll: true });
  }
  function salir() {
    if (!caja) return;
    caja.remove();
    caja = null;
    document.removeEventListener('keydown', tecla, true);
    window.removeEventListener('resize', ubicarFoco);
    fondo().forEach((e) => { e.inert = false; });
    (volverA?.isConnected ? volverA : $('#vista'))?.focus({ preventScroll: true });
  }
  function tecla(e) {
    if (e.key === 'Escape') { e.stopPropagation(); salir(); }
    if (e.key === 'ArrowRight' && i < PASOS.length - 1) { i += 1; pintar(); }
    if (e.key === 'ArrowLeft' && i) { i -= 1; pintar(); }
  }
  function abrir() {
    s.guardado.escribir('tutorial', Date.now());
    s.cerrarHoja();
    if (caja) return;
    volverA = document.activeElement;
    if (s.estado.vista !== 'mapa') { s.ir('mapa'); }
    i = 0;
    caja = document.createElement('div');
    caja.className = 'tuto';
    caja.setAttribute('role', 'dialog');
    caja.setAttribute('aria-modal', 'true');
    caja.setAttribute('aria-labelledby', 'tuto-t');
    caja.setAttribute('aria-describedby', 'tuto-d');
    caja.innerHTML = '<div class="tuto-foco" aria-hidden="true"></div><div class="tuto-carta"></div>';
    document.body.append(caja);
    fondo().forEach((e) => { e.inert = true; });
    document.addEventListener('keydown', tecla, true);
    window.addEventListener('resize', ubicarFoco);
    pintar();
    setTimeout(ubicarFoco, 450); // el mapa recién abierto todavía se acomoda
  }
  const visto = () => !!s.guardado.leer('tutorial', null);
  function ofrecer() {
    if (visto() || $('.bienvenida') || caja || s.estado.vista !== 'mapa' || !$('#velo').classList.contains('oculto')) return;
    s.guardado.escribir('tutorial', Date.now());
    s.abrirHoja('<header><h2 id="hoja-titulo" tabindex="-1" data-primero>¿Te mostramos cómo funciona?</h2></header><p>Son seis pasos cortos. Puedes saltarlo y verlo después en Yo.</p>' +
      '<button class="btn primario grande" type="button" data-accion="tutorial">Sí, muéstrame</button><button class="btn" type="button" data-cerrar>Omitir</button>');
  }
  s.oir('listo', () => setTimeout(ofrecer, 700));
  s.oir('vista', (v) => { if (v === 'mapa' && !$('#carga')) setTimeout(ofrecer, 700); });
  for (const donde of ['yo', 'comunidad']) s.entradas.push({ donde, id: 'tutorial', titulo: 'Cómo funciona', texto: 'El recorrido por la app, en seis pasos.', icono: 'i-info', accion: 'tutorial', orden: 60 });
  Object.assign(s.acciones, {
    tutorial: abrir,
    'tuto-sigue': () => { if (i < PASOS.length - 1) { i += 1; pintar(); } else salir(); },
    'tuto-atras': () => { i -= 1; pintar(); },
    'tuto-salir': salir,
    'tuto-acceso': () => { salir(); s.acciones.acceso(); },
  });
  s.tutorial = { abrir, visto };
});
