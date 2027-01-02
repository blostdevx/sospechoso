// Accesibilidad: letra, contraste, lectura fácil, botones grandes, lectura en voz alta,
// alertas que se ven y se sienten, y pedir ayuda sin hablar.
// Los ajustes viven en este teléfono; app.js los aplica antes de la primera pantalla.
(window.SOSP_MODULOS = window.SOSP_MODULOS || []).push((s) => {
  'use strict';
  const { $, $$, esc, ic, estado } = s;
  const aj = () => estado.ajustes;
  const cerrar = '<button class="btn icono" type="button" data-cerrar aria-label="Cerrar">' + ic('i-x') + '</button>';

  // ---- Voz ----
  // Solo voces instaladas en el equipo: las otras mandan el texto a internet.
  const habla = 'speechSynthesis' in window ? window.speechSynthesis : null;
  const vozLocal = () => {
    const v = (habla?.getVoices() || []).filter((x) => x.localService && /^es([-_]|$)/i.test(x.lang));
    return v.find((x) => /es[-_]CL/i.test(x.lang)) || v.find((x) => /es[-_](419|MX|US|AR|CO|PE)/i.test(x.lang)) || v[0] || null;
  };
  habla?.getVoices(); // algunos navegadores las cargan recién al preguntar
  // Una coordenada se dicta cifra por cifra: «-33.44» leído de corrido no se entiende.
  const deletreado = (t) => t.replace(/-?\d+\.\d{4,}/g, (n) => n.replace('-', 'menos ').replace(/\d/g, '$& ').replace('.', 'punto ').trim());
  function decir(texto) {
    if (!habla) { s.tostada('Este equipo no puede leer en voz alta.'); return false; }
    habla.cancel();
    const voz = vozLocal();
    if (!voz) { s.tostada('No hay una voz en español instalada. Agrégala en los ajustes del teléfono, en Texto a voz.'); return false; }
    // Por frases: varios teléfonos se cortan con textos largos.
    for (const t of texto.replace(/\s+/g, ' ').match(/.+?(?:[.!?]+(?=\s|$)|$)/g) || []) {
      if (!/[\p{L}\d]/u.test(t)) continue;
      const u = new SpeechSynthesisUtterance(deletreado(t.trim()));
      u.voice = voz;
      u.lang = voz.lang;
      u.rate = 0.95;
      habla.speak(u);
    }
    return true;
  }
  function leerPantalla() {
    if (habla?.speaking) { habla.cancel(); return; }
    const hoja = !$('#velo').classList.contains('oculto') && $('#hoja');
    const caja = hoja || $('.bienvenida') || $('.tuto-carta') || (estado.vista === 'mapa' ? $('#panel-cerca') : $('#vista'));
    decir((caja?.innerText || '').replace(/\n+/g, '. ').slice(0, 4000));
  }
  function botonVoz() {
    let b = $('.leer-todo');
    if (!aj().voz) { b?.remove(); habla?.cancel(); return; }
    if (b) return;
    b = document.createElement('button');
    b.className = 'btn icono leer-todo';
    b.type = 'button';
    b.dataset.accion = 'leer-pantalla';
    b.setAttribute('aria-label', 'Leer esta pantalla en voz alta, o parar');
    b.innerHTML = ic('i-ruido');
    document.body.append(b);
  }
  s.oir('listo', botonVoz);
  s.oir('vista', () => habla?.cancel());
  s.oir('detalle', ({ caja }) => {
    if (habla && caja) caja.insertAdjacentHTML('afterbegin', '<div><button class="btn" type="button" data-accion="leer-pantalla">' + ic('i-ruido') + 'Escuchar este aviso</button></div>');
  });

  // ---- Alertas que se ven, se sienten y se oyen ----
  const urgente = document.createElement('div');
  urgente.className = 'solo-lector';
  urgente.setAttribute('role', 'alert');
  document.body.append(urgente);
  function destello() {
    $('.destello')?.remove();
    const d = document.createElement('div');
    d.className = 'destello';
    d.setAttribute('aria-hidden', 'true');
    document.body.append(d);
    setTimeout(() => d.remove(), 4000);
    navigator.vibrate?.([500, 250, 500, 250, 500]);
  }
  s.oir('alerta', ({ titulo, cuerpo, urgente: u }) => {
    if (u) urgente.textContent = titulo + '. ' + cuerpo;
    if (u && aj().destello) destello();
    if (u && aj().voz) decir(titulo + '. ' + cuerpo);
  });

  // ---- Hoja de ajustes ----
  const LETRAS = [['normal', 'Normal'], ['grande', 'Grande'], ['enorme', 'Muy grande']];
  const OPCIONES = [
    ['contraste', 'Más contraste', 'Blanco y negro puros, bordes y enlaces marcados.'],
    ['facil', 'Lectura fácil', 'Una letra más clara, con más aire entre líneas y palabras.'],
    ['botones', 'Botones más grandes', 'Más fáciles de tocar si te tiembla la mano o usas un puntero.'],
    ['voz', 'Leer en voz alta', 'Un botón en cada pantalla para escucharla. Las alertas urgentes se leen solas.'],
    ['destello', 'Alertas con destello y vibración', 'El borde de la pantalla parpadea lento y el teléfono vibra más. Para quien no oye el sonido.'],
    ['sinVoz', 'No puedo hablar por teléfono', 'Al tocar SOS, lo primero que aparece es pedir ayuda por escrito.'],
  ];
  function abrirAcceso() {
    const a = aj();
    const letra = a.letra || (a.letraGrande ? 'grande' : 'normal');
    s.abrirHoja('<header><h2 id="hoja-titulo" tabindex="-1" data-primero>Accesibilidad</h2>' + cerrar + '</header>' +
      '<p class="suave">Se aplica al tiro y queda guardado solo en este teléfono.</p>' +
      '<div class="ajuste"><b id="l-letra">Tamaño de la letra</b></div>' +
      '<div class="segmentos" role="group" aria-labelledby="l-letra">' + LETRAS.map(([k, t]) => '<button type="button" data-accion="acceso-letra" data-valor="' + k + '" aria-pressed="' + (letra === k) + '">' + t + '</button>').join('') + '</div>' +
      '<div>' + OPCIONES.map(([k, t, d]) => '<label class="ajuste"><span><b>' + t + '</b><span class="suave chico">' + d + '</span></span>' +
        '<input type="checkbox" role="switch" class="interruptor" data-ajuste="' + k + '" ' + (a[k] ? 'checked' : '') + '></label>').join('') + '</div>' +
      '<div class="ajuste"><span><b id="l-mov2">Movimiento</b></span></div>' +
      '<div class="segmentos" role="group" aria-labelledby="l-mov2">' + [['sistema', 'Como el sistema'], ['pleno', 'Completo'], ['reducido', 'Reducido']].map(([k, t]) => '<button type="button" data-movimiento="' + k + '" aria-pressed="' + ((a.movimiento || 'sistema') === k) + '">' + t + '</button>').join('') + '</div>' +
      '<div class="acciones"><button class="btn" type="button" data-accion="acceso-probar">' + ic('i-ruido') + 'Probar una alerta</button><button class="btn" type="button" data-accion="sin-hablar">' + ic('i-mensaje') + 'Ensayar «No puedo hablar»</button></div>' +
      '<details><summary>Con lector de pantalla, teclado o dictado</summary><ul class="principios"><li>Todo lo que está en el mapa también está en la lista de la pestaña Barrio.</li><li>Con teclado: Tab para avanzar, Enter para elegir y Escape para cerrar.</li><li>Para escribir hablando, usa el micrófono del teclado de tu teléfono.</li></ul></details>' +
      '<p class="suave chico">¿Algo no te funciona? Cuéntanos en <a href="mailto:contacto@vigoris.tech?subject=Accesibilidad%20en%20SOSpechoso">contacto@vigoris.tech</a>.</p>');
  }
  s.entradas.push({ donde: 'yo', id: 'acceso', titulo: 'Accesibilidad', texto: 'Letra, contraste, voz, vibración y pedir ayuda sin hablar.', icono: 'i-ojo', accion: 'acceso', orden: 5 });

  // ---- Pedir ayuda sin hablar ----
  const CASOS = {
    robo: ['Me están robando', 'i-bolso', '133', 'Carabineros'],
    violencia: ['Me agreden o amenazan', 'i-alto', '133', 'Carabineros'],
    siguen: ['Me siguen', 'i-ojo', '133', 'Carabineros'],
    herido: ['Hay alguien herido o enfermo', 'i-choque', '131', 'una ambulancia'],
    fuego: ['Hay fuego o humo', 'i-fuego', '132', 'Bomberos'],
  };
  let caso = null;
  let calles = '';
  let punto = null;
  const lugar = () => {
    const p = punto?.fuente === 'gps' ? punto : null;
    return (calles ? 'Estoy en ' + calles + '. ' : '') + (p ? (s.edadLugar(p) ? 'Mi última ubicación conocida, de ' + s.edadLugar(p) + ', es ' : 'Mi ubicación es ') + p.lat.toFixed(5) + ', ' + p.lon.toFixed(5) + '. ' : '');
  };
  const mensaje = () => {
    const [que, , numero, quien] = CASOS[caso];
    return 'No puedo hablar. ' + que + '. ' + lugar() + 'Por favor, llame al ' + numero + ' y pida ' + quien + '.';
  };
  // En la llamada escucha una central: ahí se pide ayuda, no que llamen a otro.
  const paraCentral = () => 'Hola. Soy una persona que no puede hablar. Este es un mensaje leído por mi teléfono. ' + CASOS[caso][0] + '. ' + lugar() + 'Necesito ' + CASOS[caso][3] + '. Repito. ' + CASOS[caso][0] + '. ' + lugar();
  function sinHablar() {
    caso = null;
    calles = '';
    punto = null;
    s.abrirHoja('<header><h2 id="hoja-titulo" tabindex="-1" data-primero>Pide ayuda sin hablar</h2>' + cerrar + '</header>' +
      '<p>¿Qué pasa? Con un toque armamos el mensaje.</p>' +
      '<div class="sv-casos">' + Object.entries(CASOS).map(([k, [t, icono]]) => '<button class="btn grande" type="button" data-accion="sv-caso" data-caso="' + k + '">' + ic(icono) + t + '</button>').join('') + '</div>');
    s.ubicar({ forzar: true, emergencia: true }).then((p) => { punto = p; if ($('#sv-msj')) pintarMensaje(); });
  }
  function pintarMensaje() {
    const m = mensaje();
    $('#sv-msj').textContent = m;
    const sms = $('#sv-sms');
    const fonos = estado.contactos.map((c) => c.fono.replace(/[^\d+]/g, '')).join(',');
    const donde = punto?.fuente === 'gps' ? ' https://www.openstreetmap.org/?mlat=' + punto.lat.toFixed(5) + '&mlon=' + punto.lon.toFixed(5) + '#map=18/' + punto.lat.toFixed(5) + '/' + punto.lon.toFixed(5) : '';
    if (sms) sms.href = 'sms:' + fonos + '?body=' + encodeURIComponent(m + donde);
  }
  function svMensaje() {
    const [, , numero] = CASOS[caso];
    const n = estado.contactos.length;
    s.abrirHoja('<header><h2 id="hoja-titulo" tabindex="-1" data-primero>Muestra esta pantalla</h2>' + cerrar + '</header>' +
      '<p class="sv-cartel" id="sv-msj"></p>' +
      '<div class="campo"><label for="sv-calles">Calle y número, o dos calles (opcional)</label><input id="sv-calles" autocomplete="off" maxlength="90" value="' + esc(calles) + '"></div>' +
      '<a class="btn primario grande" id="sv-sms" href="sms:">' + ic('i-mensaje') + (n ? 'Mandar por SMS a ' + s.plural(n, 'contacto', 'contactos') : 'Mandar por SMS') + '</a>' +
      '<button class="btn grande" type="button" data-accion="sv-decir">' + ic('i-ruido') + 'Que mi teléfono lo diga en voz alta</button>' +
      '<button class="btn grande" type="button" data-accion="cuadra-ayuda">' + ic('i-megafono') + 'Avisar a la cuadra</button>' +
      '<details class="sv-llamar"><summary>Llamar al ' + numero + ' sin hablar</summary><ol><li>Toca «Llamar» y pon el altavoz.</li><li>Vuelve aquí y toca «Leer a la central».</li></ol>' +
      '<div class="acciones"><a class="btn" href="tel:' + numero + '">' + ic('i-fono') + 'Llamar al ' + numero + '</a><button class="btn" type="button" data-accion="sv-central">' + ic('i-ruido') + 'Leer a la central</button></div>' +
      '<p class="suave chico">Algunos teléfonos no dejan pasar la voz durante la llamada: ensáyalo antes con alguien de confianza. No encontramos un canal oficial del 133, 131 o 132 que reciba mensajes de texto; no mandes SMS a esos números.</p></details>');
    pintarMensaje();
    $('#sv-calles').addEventListener('input', (e) => { calles = e.target.value.trim(); pintarMensaje(); });
  }
  s.oir('sos', (h) => {
    if (!h) return;
    const primero = !!aj().sinVoz;
    const html = '<button class="sos-op ' + (primero ? 'sv-primero' : '') + '" type="button" data-accion="sin-hablar"><span class="disco tinta">' + ic('i-mensaje') + '</span><span><b>No puedo hablar</b><small>Muestra un cartel, manda un SMS o haz que el teléfono hable</small></span></button>';
    if (primero) { h.querySelector('header').insertAdjacentHTML('afterend', html); h.querySelector('.sv-primero').focus(); }
    else h.querySelector('.sos-mas')?.insertAdjacentHTML('beforeend', html);
  });

  Object.assign(s.acciones, {
    acceso: abrirAcceso,
    'acceso-letra': (t) => {
      aj().letra = t.dataset.valor;
      delete aj().letraGrande;
      s.guardarAjustes();
      $$('[data-accion="acceso-letra"]').forEach((x) => x.setAttribute('aria-pressed', String(x === t)));
    },
    'acceso-probar': () => {
      if (aj().destello) destello(); else navigator.vibrate?.([180, 90, 180]);
      s.tostada('Así se ve una alerta urgente. Es solo una prueba.');
      if (aj().voz) decir('Así suena una alerta urgente. Es solo una prueba.');
    },
    'leer-pantalla': leerPantalla,
    'sin-hablar': sinHablar,
    'sv-caso': (t) => { caso = t.dataset.caso; svMensaje(); },
    'sv-decir': () => decir(mensaje()),
    'sv-central': () => decir(paraCentral()),
  });
  s.oir('ajustes', botonVoz);
});
