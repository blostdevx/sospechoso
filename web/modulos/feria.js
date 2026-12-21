// Feria del barrio: regala, pide, vende o cambia con tus vecinos, y devuelve
// lo que encontraste. Va aparte de los avisos de seguridad. AGPL-3.0-or-later.
(window.SOSP_MODULOS = window.SOSP_MODULOS || []).push(function (s) {
  'use strict';
  const { $, $$, esc, ic, api, tostada } = s;

  // ---------- datos fijos ----------
  const TIPOS = [
    { clave: 'regalo', nombre: 'Se regala', filtro: 'Regalos', icono: 'f-regalo', ayuda: 'Lo que te sobra y a otro le sirve.', boton: 'Me interesa', ej: 'Ej: Silla de comedor', cerrar: 'Ya se entregó' },
    { clave: 'necesito', nombre: 'Se necesita', filtro: 'Pedidos', icono: 'f-busco', ayuda: 'Pide algo prestado o una mano.', boton: 'Puedo ayudar', ej: 'Ej: Escalera prestada por un día', cerrar: 'Ya lo conseguí' },
    { clave: 'vendo', nombre: 'Se vende', filtro: 'Ventas', icono: 'f-etiqueta', ayuda: 'Con precio en pesos, si quieres.', boton: 'Me interesa', ej: 'Ej: Bicicleta aro 26', cerrar: 'Ya se vendió' },
    { clave: 'trueque', nombre: 'Trueque', filtro: 'Trueques', icono: 'f-trueque', ayuda: 'Cambia algo por otra cosa.', boton: 'Me interesa', ej: 'Ej: Cambio libros por plantas', cerrar: 'Ya lo cambié' },
    { clave: 'perdido', nombre: 'Objeto perdido', filtro: 'Perdidos', icono: 'f-perdido', ayuda: 'Cuenta qué perdiste y por dónde.', boton: 'Lo vi o lo tengo', ej: 'Ej: Llaves con llavero rojo', cerrar: 'Lo recuperé' },
    { clave: 'encontrado', nombre: 'Objeto encontrado', filtro: 'Encontrados', icono: 'f-llave', ayuda: 'Devuélvelo con una pregunta que solo el dueño sabe.', boton: 'Es mío', ej: 'Ej: Billetera en el paradero', cerrar: 'Volvió a su dueño' },
  ];
  const TIPO = Object.fromEntries(TIPOS.map((t) => [t.clave, t]));
  const MOTIVOS = {
    origen: 'Nacionalidad u origen', color_de_piel: 'Color de piel', estigma: 'Prejuicio', insulto: 'Insulto',
    autotutela: 'Llamado a hacer justicia', senas_fisicas: 'Rasgos físicos', acusacion: 'Acusación a alguien',
    dato_personal: 'Dato personal', rumor: 'Suena a cadena o rumor', manipulacion: 'Intenta saltarse las reglas',
    largo: 'Largo del texto', largo_titulo: 'Largo del título', pregunta: 'Falta la pregunta', nombre: 'Sin nombres',
  };
  const REPORTES = [
    ['prohibido', 'Es algo prohibido', 'Armas, drogas, medicamentos, animales a la venta o cosas robadas.'],
    ['estafa', 'Parece estafa', 'Pide pagar por adelantado, datos bancarios o algo no cuadra.'],
    ['ofensivo', 'Ofende o acosa', 'Insultos, amenazas o mensajes que incomodan.'],
    ['datos_personales', 'Muestra datos personales', 'Nombres, direcciones, teléfonos o documentos.'],
    ['otro', 'Otro problema', 'Publicidad, spam o algo que no va en la feria.'],
  ];
  const PROHIBIDO = [
    ['Armas, réplicas y municiones', 'Solo se traspasan con permiso de la autoridad.'],
    ['Drogas', 'Venderlas, regalarlas o cambiarlas es delito.'],
    ['Medicamentos', 'Solo en farmacias: de mano en mano pueden hacer daño. Los que sobran van al contenedor de una farmacia.'],
    ['Animales a la venta', 'Aquí no se venden ni se cambian. Para darlos en adopción, usa Se regala.'],
    ['Cosas de dudosa procedencia', 'Comprar algo robado también es delito. Si no cuadra, no lo compres.'],
    ['Fuegos artificiales', 'Prohibidos para particulares: queman y causan incendios.'],
  ];
  const RAPIDAS = {
    interesado: ['¿Sigue disponible?', '¿Cuándo lo puedo ver?', '¿Juntémonos en la plaza, de día?'],
    dueno: ['Sí, sigue disponible', '¿Te sirve mañana en la mañana?', 'Juntémonos en un lugar público'],
  };

  // Íconos propios del módulo, en el mismo trazo que los de la app.
  document.body.insertAdjacentHTML('afterbegin', '<svg xmlns="http://www.w3.org/2000/svg" class="oculto" aria-hidden="true"><defs>' +
    '<symbol id="f-puesto" viewBox="0 0 24 24"><path d="M3.5 9 5 4h14l1.5 5"/><path d="M3.5 9a2.8 2.8 0 0 0 5.7 0 2.8 2.8 0 0 0 5.6 0 2.8 2.8 0 0 0 5.7 0"/><path d="M5 12v8.5h14V12"/><path d="M10 20.5V15h4v5.5"/></symbol>' +
    '<symbol id="f-regalo" viewBox="0 0 24 24"><rect x="3.5" y="8" width="17" height="4" rx="1"/><path d="M5 12v8.5h14V12M12 8v12.5"/><path d="M12 8c-1.2-2.8-4.6-4.2-5.4-2.4C5.9 7.2 9 8 12 8zm0 0c1.2-2.8 4.6-4.2 5.4-2.4.7 1.6-2.4 2.4-5.4 2.4z"/></symbol>' +
    '<symbol id="f-busco" viewBox="0 0 24 24"><circle cx="10.5" cy="10.5" r="6.5"/><path d="m15.5 15.5 5 5"/></symbol>' +
    '<symbol id="f-etiqueta" viewBox="0 0 24 24"><path d="M3 12.2V4h8.2l9.3 9.3a1.5 1.5 0 0 1 0 2.1l-6.1 6.1a1.5 1.5 0 0 1-2.1 0z"/><circle cx="7.5" cy="8.5" r="1.5"/></symbol>' +
    '<symbol id="f-trueque" viewBox="0 0 24 24"><path d="M4 8h14l-3.5-3.5"/><path d="M20 16H6l3.5 3.5"/></symbol>' +
    '<symbol id="f-perdido" viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/><path d="M9.6 9.4a2.5 2.5 0 1 1 3.4 2.4c-.6.3-1 .8-1 1.5v.7"/><path d="M12 17h.01"/></symbol>' +
    '<symbol id="f-llave" viewBox="0 0 24 24"><circle cx="8" cy="15.5" r="4"/><path d="m10.8 12.7 8.7-8.7M16.5 7l2.5 2.5M14 9.5l2 2"/></symbol>' +
    '<symbol id="f-corazon" viewBox="0 0 24 24"><path d="M12 20s-7.5-4.6-7.5-10.2A4.3 4.3 0 0 1 12 7.3a4.3 4.3 0 0 1 7.5 2.5C19.5 15.4 12 20 12 20z"/></symbol>' +
    '<symbol id="f-enviar" viewBox="0 0 24 24"><path d="M20.5 3.5 10 14"/><path d="m20.5 3.5-6.5 17-4-6.5-6.5-4z"/></symbol>' +
    '</defs></svg>');

  // ---------- estado del módulo ----------
  const f = {
    seccion: 'cerca', destino: null, tipo: null,
    lista: null, mias: null, convs: null, chat: null, chatId: null,
    borrador: { tipo: null, titulo: '', texto: '', precio: '', pregunta: '' },
    revision: null, ejemplo: false, gracias: '', resumen: null, nuevos: 0,
    reportados: s.guardado.leer('feriaReportados', []),
  };
  let vistaAnterior = null;
  let relojChat = 0;
  let relojRevision = 0;

  // ---------- formato ----------
  const pesos = (n) => '$' + Number(n).toLocaleString('es-CL');
  function hace(seg) {
    if (seg < 60) return 'recién';
    if (seg < 3600) return 'hace ' + Math.floor(seg / 60) + ' min';
    if (seg < 86400) return 'hace ' + Math.floor(seg / 3600) + ' h';
    const d = Math.floor(seg / 86400);
    return 'hace ' + d + (d === 1 ? ' día' : ' días');
  }
  function vence(p, ahora) {
    const d = Math.ceil((p.vence - ahora) / 86400);
    if (d <= 0) return 'Venció';
    return d === 1 ? 'Vence mañana' : 'Vence en ' + d + ' días';
  }
  const ahora = () => f.lista?.ahora || f.mias?.ahora || f.convs?.ahora || Math.floor(Date.now() / 1000);
  const errorTexto = (e) => (e.sinRed ? 'Sin conexión. Inténtalo cuando vuelva la señal.' : e.message);
  const plural = (n, uno, varios) => n + ' ' + (n === 1 ? uno : varios);

  // El cartel de cartulina: tipo y, si hay, el precio.
  function cartel(p, chico) {
    const t = TIPO[p.tipo] || TIPOS[0];
    return '<span class="cartel t-' + t.clave + (chico ? ' chico' : '') + '"><span class="cartel-tipo">' + esc(t.nombre) + '</span>' +
      (p.precio ? '<b class="cartel-precio num">' + pesos(p.precio) + '</b>' : '') + '</span>';
  }
  const cuidado = () => '<p class="feria-cuidado" role="note">' + ic('i-escudo') +
    '<span><b>Nunca pagues por adelantado.</b> Junta en un lugar público y de día.</span></p>';

  function pistasHtml(rev) {
    if (!rev) return '';
    const orden = (h) => (h.gravedad === 'bloqueo' ? 0 : 1);
    const items = rev.hallazgos.slice().sort((a, b) => orden(a) - orden(b)).map((h) =>
      '<li class="' + h.gravedad + '">' + ic(h.gravedad === 'bloqueo' ? 'i-alto' : 'i-info') + '<div><b>' +
      esc(h.titulo || MOTIVOS[h.motivo] || 'Revisa esto') + (h.fragmento ? ': «' + esc(h.fragmento) + '»' : '') + '</b>' + esc(h.consejo) + '</div></li>');
    if (rev.permitido && !rev.hallazgos.length) items.push('<li class="ok">' + ic('i-check') + '<div><b>Se lee bien</b>Sin datos personales ni nada prohibido.</div></li>');
    return items.join('');
  }

  // ---------- la vista ----------
  const SECCIONES = [['cerca', 'Cerca'], ['mias', 'Mías'], ['conversaciones', 'Conversaciones']];
  function vistaFeria(v) {
    if (f.destino) { f.seccion = f.destino; f.destino = null; }
    else if (vistaAnterior !== 'feria') f.seccion = 'cerca';
    v.innerHTML = '<div class="feria">' +
      '<header class="feria-cab"><div class="feria-titulo"><span class="feria-disco" aria-hidden="true">' + ic('f-puesto') + '</span>' +
      '<div><h2 id="feria-h" tabindex="-1">Feria del barrio</h2><p class="suave">Regala, pide, vende o cambia con tus vecinos. Va aparte de los avisos de seguridad.</p></div></div>' +
      '<div class="segmentos feria-pestanas" role="group" aria-label="Secciones de la feria" id="feria-pestanas"></div></header>' +
      cuidado() + '<div id="feria-cuerpo" class="feria-cuerpo"></div></div>';
    pintar({ foco: false });
  }

  function pintarPestanas() {
    const caja = $('#feria-pestanas');
    if (!caja) return;
    const actual = f.seccion === 'chat' ? 'conversaciones' : f.seccion === 'publicar' ? 'cerca' : f.seccion;
    caja.innerHTML = SECCIONES.map(([k, n]) => '<button type="button" data-accion="feria-seccion" data-seccion="' + k + '" aria-pressed="' + (k === actual) + '">' + n +
      (k === 'conversaciones' && f.nuevos ? ' <span class="feria-nuevos num" aria-label="' + plural(f.nuevos, 'mensaje nuevo', 'mensajes nuevos') + '">' + f.nuevos + '</span>' : '') + '</button>').join('');
  }

  function pintar({ foco = true } = {}) {
    clearInterval(relojChat);
    pintarPestanas();
    const cuerpo = $('#feria-cuerpo');
    if (!cuerpo) return;
    cuerpo.setAttribute('aria-busy', 'true');
    ({ cerca: pintarCerca, mias: pintarMias, conversaciones: pintarConversaciones, publicar: pintarPublicar, chat: pintarChat }[f.seccion] || pintarCerca)(cuerpo);
    if (foco) requestAnimationFrame(() => ($('#feria-cuerpo [data-foco]') || $('#feria-h'))?.focus({ preventScroll: false }));
  }
  function ir(seccion) {
    f.seccion = seccion;
    pintar();
    window.scrollTo(0, 0);
  }
  const cargando = (c) => { c.innerHTML = '<p class="suave feria-cargando">Cargando…</p>'; };
  const listo = (c) => c.removeAttribute('aria-busy');

  // ---------- Cerca ----------
  async function pintarCerca(c) {
    if (!f.lista) cargando(c); else dibujarCerca(c);
    try {
      const p = await s.ubicar();
      const q = s.redondo(p);
      const radio = s.estado.ajustes?.radio || 1500;
      f.lista = await api('/feria?lat=' + q.lat + '&lon=' + q.lon + '&radio=' + radio + (f.tipo ? '&tipo=' + f.tipo : ''), { conToken: true });
      f.lista.ejemplo = p.fuente !== 'gps';
      if (f.seccion === 'cerca' && $('#feria-cuerpo') === c) dibujarCerca(c);
    } catch (e) {
      if (f.seccion === 'cerca' && $('#feria-cuerpo') === c) { c.innerHTML = s.errorHtml(e); listo(c); }
    }
  }
  function dibujarCerca(c) {
    const l = f.lista;
    if (!l) return;
    const t = TIPO[f.tipo];
    const pubs = l.publicaciones;
    const n = pubs.length;
    const cupo = l.mis_activas != null ? l.maximo - l.mis_activas : l.maximo;
    const filtros = '<div class="feria-filtros" role="group" aria-label="Ver solo un tipo">' +
      [['', 'Todo']].concat(TIPOS.map((x) => [x.clave, x.filtro])).map(([k, nombre]) =>
        '<button type="button" class="chip-feria' + (k ? ' t-' + k : '') + '" data-accion="feria-tipo" data-tipo="' + k + '" aria-pressed="' + ((f.tipo || '') === k) + '">' +
        (k ? '<i aria-hidden="true"></i>' : '') + esc(nombre) + '</button>').join('') + '</div>';
    const barra = '<div class="feria-barra"><p class="suave num">' +
      (t ? esc(t.filtro) + ' cerca: ' + n : plural(n, 'publicación', 'publicaciones') + ' a ' + s.radioTxt(l.radio)) +
      (l.ejemplo ? '. Ubicación de ejemplo: centro de Santiago.' : '') + '</p>' +
      '<button class="btn primario" type="button" data-accion="feria-publicar"' + (cupo <= 0 ? ' aria-describedby="feria-cupo"' : '') + '>' + ic('i-mas') + 'Publicar</button></div>' +
      (cupo <= 0 ? '<p class="suave chico" id="feria-cupo">Ya tienes 3 publicaciones activas: cierra una en Mías para publicar otra.</p>' : '');
    const lista = n
      ? '<ol class="feria-puestos" aria-label="Publicaciones cerca">' + pubs.map(puestoHtml).join('') + '</ol>'
      : t ? '<div class="feria-vacio"><p><b>No hay ' + esc(t.filtro.toLowerCase()) + ' cerca por ahora.</b> ' + vacioDeTipo(t.clave) + '</p>' +
          '<div class="acciones"><button class="btn" type="button" data-accion="feria-tipo" data-tipo="">Ver todo</button></div></div>'
        : vacioCerca();
    c.innerHTML = barra + filtros + lista + graciasHtml();
    listo(c);
  }
  function vacioDeTipo(k) {
    return {
      regalo: 'Lo que a ti te sobra, a otro le sirve: publica lo que ya no usas.',
      necesito: 'Si te falta algo, pídelo: a veces el vecino de al lado lo tiene guardado.',
      vendo: 'Puedes vender cosas usadas con precio en pesos. Nunca cobres ni pagues por adelantado.',
      trueque: 'Cambia lo que no usas por algo que te sirva, sin plata de por medio.',
      perdido: 'Ojalá siga así. Si pierdes algo, cuéntalo aquí y alguien te puede avisar.',
      encontrado: 'Si encuentras algo, publícalo con una pregunta que solo el dueño sepa responder.',
    }[k];
  }
  function vacioCerca() {
    return '<div class="feria-vacio">' +
      '<div class="feria-ejemplos" aria-hidden="true">' +
      cartel({ tipo: 'regalo' }, true) + cartel({ tipo: 'necesito' }, true) + cartel({ tipo: 'vendo', precio: 5000 }, true) + '</div>' +
      '<h3>La feria de tu barrio está por armarse</h3>' +
      '<p>Publica lo que te sobra o lo que te falta: una silla, herramientas prestadas, una mano con la mudanza. Si encontraste algo, aquí vuelve a su dueño.</p>' +
      '<p class="suave chico">Sin tu nombre ni teléfono. Cada publicación dura 7 días.</p>' +
      '<div class="acciones"><button class="btn primario" type="button" data-accion="feria-publicar">' + ic('i-mas') + 'Publicar lo primero</button></div></div>';
  }
  function puestoHtml(p) {
    const t = TIPO[p.tipo] || TIPOS[0];
    const ah = ahora();
    const meta = [p.distancia_m != null ? s.distancia(p.distancia_m) : '', hace(ah - p.creado), vence(p, ah)].filter(Boolean).join(' · ');
    let acciones;
    if (p.mia) {
      acciones = '<span class="estado">Tuya' + (p.conversaciones ? ' · ' + plural(p.conversaciones, 'conversación', 'conversaciones') : '') + '</span>' +
        '<button class="btn" type="button" data-accion="feria-seccion" data-seccion="mias">Ver en Mías</button>';
    } else if (p.conversacion) {
      acciones = '<button class="btn" type="button" data-accion="feria-abrir" data-id="' + p.conversacion + '">' + ic('i-mensaje') + 'Ver conversación</button>';
    } else {
      acciones = '<button class="btn" type="button" data-accion="feria-interes" data-id="' + p.id + '">' + ic(p.tipo === 'encontrado' ? 'f-llave' : 'i-mensaje') + esc(t.boton) + '</button>';
    }
    return '<li class="puesto t-' + t.clave + '" id="puesto-' + p.id + '">' +
      '<div class="puesto-cab">' + cartel(p) +
      (p.mia ? '' : '<button class="btn icono puesto-op" type="button" data-accion="feria-opciones" data-id="' + p.id + '" aria-haspopup="dialog" aria-label="Más opciones: ' + esc(p.titulo) + '">' + ic('i-opciones') + '</button>') + '</div>' +
      '<h3>' + esc(p.titulo) + '</h3><p class="puesto-meta suave num">' + esc(meta) + '</p>' +
      (p.texto ? '<p class="puesto-texto">' + esc(p.texto) + '</p>' : '') +
      (p.pregunta ? '<p class="puesto-pregunta">' + ic('f-llave') + '<span>Para reclamarlo hay que responder: <b>' + esc(p.pregunta) + '</b></span></p>' : '') +
      '<div class="acciones">' + acciones + '</div></li>';
  }

  // ---------- Buena onda ----------
  function graciasHtml() {
    const l = f.lista;
    const lista = l.gracias.length
      ? '<ul class="gracias-lista">' + l.gracias.map((g) => '<li><p class="gracias-texto">' + esc(g.texto) + '</p>' +
          '<div class="gracias-pie"><span class="suave chico num">' + esc(hace(l.ahora - g.creado) + ' · ' + (g.mia ? 'tuyo' : s.distancia(g.distancia_m))) + '</span>' +
          (g.mia ? '' : '<button class="btn icono" type="button" data-accion="feria-gracias-op" data-id="' + g.id + '" aria-haspopup="dialog" aria-label="Reportar este agradecimiento">' + ic('i-bandera') + '</button>') +
          '</div></li>').join('') + '</ul>'
      : '<p class="suave">Todavía no hay agradecimientos este mes. ¿Alguien te prestó una mano? Cuéntalo, sin nombres.</p>';
    return '<section class="feria-gracias" aria-labelledby="t-gracias"><header><h2 id="t-gracias">' + ic('f-corazon') + 'Buena onda</h2>' +
      '<span class="suave chico num">' + plural(l.gracias_mes, 'gracias', 'gracias') + ' este mes</span></header>' +
      '<p class="suave chico">Agradecimientos cortos y sin nombres. Cada uno suma al ánimo del barrio.</p>' + lista +
      '<button class="btn" type="button" data-accion="feria-gracias-form" aria-expanded="false" aria-controls="feria-form-gracias">' + ic('f-corazon') + 'Dar las gracias</button>' +
      '<form id="feria-form-gracias" class="seccion" hidden novalidate><div class="campo"><label for="feria-gracias-texto">Tu agradecimiento</label>' +
      '<textarea id="feria-gracias-texto" maxlength="140" rows="2" placeholder="Ej: Gracias al vecino que me ayudó con la rueda" aria-describedby="feria-gracias-ayuda feria-gracias-cont">' + esc(f.gracias) + '</textarea>' +
      '<p class="suave chico" id="feria-gracias-ayuda">Sin nombres: así nadie queda expuesto.</p><span class="contador num" id="feria-gracias-cont">' + f.gracias.length + '/140</span></div>' +
      '<ul class="pistas" id="feria-gracias-pistas" aria-live="polite"></ul>' +
      '<div><button class="btn primario" type="submit">Publicar agradecimiento</button></div></form></section>';
  }
  async function enviarGracias(form) {
    const texto = f.gracias.trim();
    const caja = $('#feria-gracias-pistas');
    if (texto.length < 8) { caja.innerHTML = '<li class="bloqueo">' + ic('i-alto') + '<div><b>Muy corto</b>Cuéntalo en una frase, de 8 a 140 letras.</div></li>'; $('#feria-gracias-texto')?.focus(); return; }
    const boton = form.querySelector('[type="submit"]');
    boton.classList.add('cargando'); boton.disabled = true;
    try {
      const p = await ubicacion();
      if (!p) { caja.innerHTML = ubicacionHtml(); return; }
      await api('/feria/gracias', { metodo: 'POST', cuerpo: { texto, lat: p.lat, lon: p.lon }, auth: true });
      f.gracias = '';
      tostada('Gracias publicadas. Suman al ánimo del barrio.');
      pintar({ foco: false });
    } catch (e) {
      if (e.estado === 422) caja.innerHTML = pistasHtml(e.datos?.detalle);
      else caja.innerHTML = '<li class="bloqueo">' + ic('i-alto') + '<div><b>No se pudo publicar</b>' + esc(errorTexto(e)) + '</div></li>';
    } finally {
      boton.classList.remove('cargando'); boton.disabled = false;
    }
  }

  // Ubicación para publicar: la real redondeada, o la de ejemplo si el vecino lo pide.
  async function ubicacion() {
    const p = await s.ubicar({ forzar: true });
    if (p.fuente !== 'gps' && !f.ejemplo) return null;
    return s.redondo(p);
  }
  const ubicacionHtml = () => '<li class="bloqueo">' + ic('i-mira') + '<div><b>No pudimos leer tu ubicación</b>Actívala en el teléfono y vuelve a intentar. ' +
    '<button class="enlace" type="button" data-accion="feria-ejemplo">Probar con la ubicación de ejemplo</button></div></li>';

  // ---------- Mías ----------
  async function pintarMias(c) {
    if (!f.mias) cargando(c); else dibujarMias(c);
    try {
      f.mias = await api('/feria/mias', { auth: true });
      if (f.seccion === 'mias' && $('#feria-cuerpo') === c) dibujarMias(c);
    } catch (e) {
      if (f.seccion === 'mias' && $('#feria-cuerpo') === c) { c.innerHTML = s.errorHtml(e); listo(c); }
    }
  }
  function dibujarMias(c) {
    const m = f.mias;
    const ah = m.ahora;
    const cab = '<div class="feria-barra"><p class="num"><b>' + m.activas + ' de ' + m.maximo + '</b> publicaciones activas. <span class="suave">Duran 7 días y las renuevas con un toque.</span></p>' +
      (m.activas < m.maximo ? '<button class="btn primario" type="button" data-accion="feria-publicar">' + ic('i-mas') + 'Publicar</button>' : '') + '</div>';
    if (!m.publicaciones.length) {
      c.innerHTML = cab + '<div class="feria-vacio"><h3>Aún no publicas nada</h3><p>Puedes tener hasta 3 publicaciones activas a la vez. Cuando alguien toque Me interesa, la conversación te llega en Conversaciones, sin que nadie vea tu teléfono.</p></div>';
      listo(c);
      return;
    }
    c.innerHTML = cab + '<ol class="feria-puestos mias" aria-label="Tus publicaciones">' + m.publicaciones.map((p) => {
      const t = TIPO[p.tipo] || TIPOS[0];
      const quedan = p.vence - ah;
      const estado = {
        activa: vence(p, ah),
        vencida: 'Venció: renuévala para que se vea de nuevo',
        cerrada: p.resultado === 'entregado' ? 'Cerrada: ' + t.cerrar.toLowerCase() : 'Cerrada',
        oculta: 'Oculta por reportes de vecinos',
      }[p.estado];
      const abierta = p.estado === 'activa' || p.estado === 'vencida';
      const renovar = p.estado === 'vencida' || (p.estado === 'activa' && quedan < 2 * 86400);
      return '<li class="puesto t-' + t.clave + ' e-' + p.estado + '"><div class="puesto-cab">' + cartel(p) + '</div>' +
        '<h3>' + esc(p.titulo) + '</h3><p class="puesto-meta num"><span class="estado-pub e-' + p.estado + '">' + esc(estado) + '</span></p>' +
        (p.texto ? '<p class="puesto-texto">' + esc(p.texto) + '</p>' : '') +
        (p.estado === 'activa' ? '<p class="suave chico num">' + (p.conversaciones ? plural(p.conversaciones, 'conversación', 'conversaciones') + (p.nuevos ? ', ' + plural(p.nuevos, 'mensaje nuevo', 'mensajes nuevos') : '') : 'Sin conversaciones todavía') + '</p>' : '') +
        '<div class="acciones">' +
        (p.estado === 'activa' && p.conversaciones ? '<button class="btn" type="button" data-accion="feria-seccion" data-seccion="conversaciones">' + ic('i-mensaje') + 'Conversaciones</button>' : '') +
        (renovar ? '<button class="btn" type="button" data-accion="feria-renovar" data-id="' + p.id + '">' + ic('i-resuelto') + 'Renovar 7 días</button>' : '') +
        (abierta ? '<button class="btn" type="button" data-accion="feria-cerrar" data-id="' + p.id + '" aria-haspopup="dialog">' + ic('i-check') + 'Cerrar</button>' : '') +
        '</div></li>';
    }).join('') + '</ol>';
    listo(c);
  }
  async function renovar(boton) {
    boton.classList.add('cargando'); boton.disabled = true;
    try {
      await api('/feria/publicaciones/' + boton.dataset.id + '/renovar', { metodo: 'POST', auth: true });
      tostada('Renovada: se ve 7 días más.');
      pintar({ foco: false });
    } catch (e) {
      boton.classList.remove('cargando'); boton.disabled = false;
      tostada(errorTexto(e));
    }
  }
  function abrirCerrar(id) {
    const p = f.mias?.publicaciones.find((x) => x.id === id);
    if (!p) return;
    const t = TIPO[p.tipo] || TIPOS[0];
    s.abrirHoja('<header><h2 id="hoja-titulo">¿Cómo terminó?</h2><button class="btn icono" type="button" data-cerrar aria-label="Cerrar">' + ic('i-x') + '</button></header>' +
      '<div class="hoja-feria">' + cartel(p) + '<p><b>' + esc(p.titulo) + '</b></p></div>' +
      '<div class="acciones apiladas"><button class="btn primario grande" type="button" data-accion="feria-cerrar-ok" data-id="' + id + '" data-resultado="entregado" data-primero>' + ic('i-check') + esc(t.cerrar) + '</button>' +
      '<button class="btn grande" type="button" data-accion="feria-cerrar-ok" data-id="' + id + '" data-resultado="retirado">La saco sin más</button></div>' +
      '<p class="suave chico">Al cerrarla, sus conversaciones se borran para ambas partes.</p>');
  }
  async function cerrarPub(boton) {
    boton.classList.add('cargando'); boton.disabled = true;
    try {
      await api('/feria/publicaciones/' + boton.dataset.id + '/cerrar', { metodo: 'POST', cuerpo: { resultado: boton.dataset.resultado }, auth: true });
      s.cerrarHoja();
      tostada(boton.dataset.resultado === 'entregado' ? '¡Buena! Quedó cerrada y suma a lo que se movió en el barrio.' : 'Listo, quedó cerrada.');
      f.lista = null;
      if (f.seccion === 'chat') f.seccion = 'mias';
      pintar({ foco: false });
    } catch (e) {
      boton.classList.remove('cargando'); boton.disabled = false;
      tostada(errorTexto(e));
    }
  }

  // ---------- Conversaciones ----------
  async function pintarConversaciones(c) {
    if (!f.convs) cargando(c); else dibujarConversaciones(c);
    try {
      f.convs = await api('/feria/conversaciones', { auth: true });
      f.nuevos = f.convs.nuevos;
      pintarPestanas();
      if (f.seccion === 'conversaciones' && $('#feria-cuerpo') === c) dibujarConversaciones(c);
    } catch (e) {
      if (f.seccion === 'conversaciones' && $('#feria-cuerpo') === c) { c.innerHTML = s.errorHtml(e); listo(c); }
    }
  }
  function ultimoTexto(x) {
    if (x.ultimo_tipo === 'oculto') return 'Mensaje oculto por un reporte';
    if (x.verificacion === 'pendiente') return x.rol === 'dueno' ? 'Revisa la respuesta a tu pregunta' : 'Esperando que revisen tu respuesta';
    if (x.verificacion === 'no_coincide') return 'La respuesta no coincidió';
    if (x.ultimo_tipo === 'interes') return x.ultimo_mio ? 'Avisaste que te interesa' : 'A un vecino le interesa';
    return (x.ultimo_mio ? 'Tú: ' : '') + (x.ultimo || '');
  }
  function dibujarConversaciones(c) {
    const l = f.convs.conversaciones;
    if (!l.length) {
      c.innerHTML = '<div class="feria-vacio"><h3>Sin conversaciones</h3><p>Cuando toques Me interesa en una publicación, o alguien lo toque en la tuya, la conversación aparece aquí. Es privada, sin teléfonos, y se borra sola cuando la publicación vence o se cierra.</p>' +
        '<div class="acciones"><button class="btn" type="button" data-accion="feria-seccion" data-seccion="cerca">Ver lo que hay cerca</button></div></div>';
      listo(c);
      return;
    }
    c.innerHTML = '<ul class="feria-convs" aria-label="Tus conversaciones">' + l.map((x) =>
      '<li><button class="conv' + (x.nuevos ? ' con-nuevos' : '') + '" type="button" data-accion="feria-abrir" data-id="' + x.id + '">' +
      '<span class="conv-cuerpo">' + cartel(x.publicacion, true) + '<b>' + esc(x.publicacion.titulo) + '</b><span class="suave chico">' + (x.rol === 'dueno' ? 'Tu publicación' : 'Te interesó') + '</span>' +
      '<span class="conv-ultimo">' + esc(ultimoTexto(x)) + '</span></span>' +
      '<span class="conv-lado"><span class="suave chico num">' + esc(hace(f.convs.ahora - x.actualizado)) + '</span>' +
      (x.nuevos ? '<span class="feria-nuevos num" aria-label="' + plural(x.nuevos, 'mensaje nuevo', 'mensajes nuevos') + '">' + x.nuevos + '</span>' : '') + '</span>' +
      '</button></li>').join('') + '</ul>' +
      '<p class="suave chico">Las conversaciones se borran solas cuando la publicación vence o se cierra.</p>';
    listo(c);
  }

  // ---------- una conversación ----------
  async function abrirChat(id) {
    f.chatId = id;
    f.chat = null;
    f.seccion = 'chat';
    s.guardado.escribir('feriaActiva', true);
    if (s.estado.vista !== 'feria') { f.destino = 'chat'; s.ir('feria'); return; }
    pintar();
  }
  async function pintarChat(c) {
    cargando(c);
    try {
      f.chat = await api('/feria/conversaciones/' + f.chatId, { auth: true });
      if (f.seccion === 'chat' && $('#feria-cuerpo') === c) { dibujarChat(c); vigilarChat(); }
    } catch (e) {
      if (f.seccion !== 'chat' || $('#feria-cuerpo') !== c) return;
      c.innerHTML = e.estado === 404
        ? '<div class="feria-vacio"><h3>Esta conversación ya no existe</h3><p>Se borró porque la publicación venció o se cerró.</p><div class="acciones"><button class="btn" type="button" data-accion="feria-seccion" data-seccion="conversaciones">Ver mis conversaciones</button></div></div>'
        : s.errorHtml(e);
      listo(c);
    }
  }
  function vigilarChat() {
    clearInterval(relojChat);
    relojChat = setInterval(async () => {
      if (document.visibilityState !== 'visible' || f.seccion !== 'chat' || s.estado.vista !== 'feria') return;
      try {
        const nueva = await api('/feria/conversaciones/' + f.chatId, { auth: true });
        const antes = f.chat;
        f.chat = nueva;
        if (!antes || nueva.mensajes.length !== antes.mensajes.length || nueva.verificacion !== antes.verificacion || nueva.puede_escribir !== antes.puede_escribir) {
          pintarMensajes();
          if (nueva.puede_escribir !== antes?.puede_escribir) dibujarChat($('#feria-cuerpo'));
        }
      } catch (e) {
        if (e.estado === 404) { clearInterval(relojChat); pintar({ foco: false }); }
      }
    }, 8000);
  }
  function dibujarChat(c) {
    const x = f.chat;
    const p = x.publicacion;
    const dueno = x.rol === 'dueno';
    const pocos = x.mensajes.filter((m) => m.tipo === 'texto').length < 2;
    const rapidas = x.puede_escribir && pocos
      ? '<div class="chat-rapidas" role="group" aria-label="Respuestas rápidas">' + RAPIDAS[dueno ? 'dueno' : 'interesado'].map((r) =>
          '<button class="chip-feria" type="button" data-accion="feria-rapida" data-texto="' + esc(r) + '">' + esc(r) + '</button>').join('') + '</div>'
      : '';
    c.innerHTML = '<section class="feria-chat" aria-labelledby="chat-h">' +
      '<div class="chat-cab"><button class="enlace" type="button" data-accion="feria-seccion" data-seccion="conversaciones">' + ic('i-vuelve') + 'Conversaciones</button>' +
      '<button class="btn icono" type="button" data-accion="feria-chat-op" aria-haspopup="dialog" aria-label="Opciones de la conversación">' + ic('i-opciones') + '</button></div>' +
      '<div class="chat-pub">' + cartel(p) + '<h2 id="chat-h" tabindex="-1" data-foco>' + esc(p.titulo) + '</h2>' +
      '<p class="suave chico">' + (dueno ? 'Tu publicación. Hablas con un vecino que no ve tu teléfono ni tu nombre.' : 'Hablas con quien publicó. Ninguno ve el teléfono ni el nombre del otro.') + '</p></div>' +
      '<div id="chat-verifica"></div>' +
      '<ol class="chat-msjs" id="chat-msjs" aria-label="Mensajes" aria-live="polite"></ol>' +
      (x.puede_escribir
        ? '<form id="feria-form-msj" class="chat-escribir" novalidate>' + rapidas +
          '<div class="chat-caja"><label class="solo-lector" for="feria-msj">Tu mensaje</label>' +
          '<textarea id="feria-msj" maxlength="300" rows="2" placeholder="Escribe un mensaje" aria-describedby="feria-msj-ayuda"></textarea>' +
          '<button class="btn primario" type="submit">' + ic('f-enviar') + 'Enviar</button></div>' +
          '<p class="suave chico" id="feria-msj-ayuda">Los teléfonos y RUT se ocultan solos: coordinen aquí.</p>' +
          '<ul class="pistas" id="feria-msj-pistas" aria-live="polite"></ul></form>'
        : '') +
      '</section>';
    pintarMensajes();
    listo(c);
  }
  function pintarMensajes() {
    const x = f.chat;
    const caja = $('#chat-msjs');
    if (!x || !caja) return;
    const dueno = x.rol === 'dueno';
    const p = x.publicacion;
    caja.innerHTML = x.mensajes.map((m) => {
      const quien = m.mio ? 'Tú' : dueno ? 'Vecino interesado' : 'Quien publicó';
      const cuando = s.hora(m.creado);
      if (m.oculto) return '<li class="msj sistema"><p>' + ic('i-no-ver') + 'Mensaje oculto por un reporte.</p></li>';
      if (m.tipo === 'interes') return '<li class="msj sistema"><p>' + ic('i-mensaje') + (m.mio ? 'Le avisaste a quien publicó que te interesa.' : 'A un vecino le interesa tu publicación.') + ' <span class="num">' + cuando + '</span></p></li>';
      const texto = m.tipo === 'respuesta'
        ? '<span class="msj-pregunta">' + esc(p.pregunta || 'Pregunta') + '</span>' + esc(m.texto)
        : esc(m.texto);
      return '<li class="msj ' + (m.mio ? 'mio' : 'suyo') + (m.tipo === 'respuesta' ? ' respuesta' : '') + '">' +
        '<p class="msj-quien chico"><span>' + quien + '</span> <span class="num">' + cuando + '</span></p>' +
        '<p class="msj-texto">' + texto + '</p>' +
        (m.mio ? '' : '<button class="btn icono msj-op" type="button" data-accion="feria-msj-op" data-id="' + m.id + '" aria-haspopup="dialog" aria-label="Reportar el mensaje de las ' + cuando + '">' + ic('i-bandera') + '</button>') +
        '</li>';
    }).join('');
    const v = $('#chat-verifica');
    if (v) v.innerHTML = verificaHtml(x);
  }
  function verificaHtml(x) {
    if (x.publicacion.tipo !== 'encontrado' || x.verificacion === 'no_aplica') return '';
    const dueno = x.rol === 'dueno';
    if (x.verificacion === 'pendiente') {
      return dueno
        ? '<div class="feria-verifica" role="group" aria-labelledby="verifica-h"><h3 id="verifica-h">¿La respuesta coincide con el objeto?</h3>' +
          '<p class="suave">Compárala con lo que tú ves. Si no coincide, la conversación se cierra: hay un solo intento.</p>' +
          '<div class="acciones"><button class="btn primario" type="button" data-accion="feria-verificar" data-coincide="1">' + ic('i-check') + 'Sí, coincide</button>' +
          '<button class="btn" type="button" data-accion="feria-verificar" data-coincide="0">' + ic('i-x') + 'No coincide</button></div></div>'
        : '<p class="franja-aviso">' + ic('f-llave') + '<span>Quien lo encontró está revisando tu respuesta. Si coincide, aquí mismo coordinan la entrega.</span></p>';
    }
    if (x.verificacion === 'no_coincide') {
      return '<p class="franja-aviso">' + ic('i-falsa') + '<span>' + (dueno ? 'Marcaste que la respuesta no coincide. La conversación quedó cerrada.' : 'La respuesta no coincidió con el objeto, así que la conversación quedó cerrada.') + '</span></p>';
    }
    return '<p class="feria-ok">' + ic('i-check') + '<span>La respuesta coincidió. Coordinen la entrega en un lugar público y de día.</span></p>';
  }
  async function enviarMensaje(form) {
    const campo = $('#feria-msj');
    const texto = campo.value.trim();
    const pistas = $('#feria-msj-pistas');
    if (!texto) { campo.focus(); return; }
    const boton = form.querySelector('[type="submit"]');
    boton.classList.add('cargando'); boton.disabled = true;
    try {
      f.chat = await api('/feria/conversaciones/' + f.chatId + '/mensajes', { metodo: 'POST', cuerpo: { texto }, auth: true });
      campo.value = '';
      pistas.innerHTML = '';
      pintarMensajes();
      $('.chat-rapidas')?.remove();
      $('#chat-msjs li:last-child')?.scrollIntoView({ block: 'nearest' });
    } catch (e) {
      pistas.innerHTML = e.estado === 422 ? pistasHtml(e.datos?.detalle) : '<li class="bloqueo">' + ic('i-alto') + '<div><b>No se envió</b>' + esc(errorTexto(e)) + '</div></li>';
    } finally {
      boton.classList.remove('cargando'); boton.disabled = false;
      campo.focus();
    }
  }
  async function verificar(boton) {
    boton.classList.add('cargando'); boton.disabled = true;
    try {
      f.chat = await api('/feria/conversaciones/' + f.chatId + '/verificar', { metodo: 'POST', cuerpo: { coincide: boton.dataset.coincide === '1' }, auth: true });
      dibujarChat($('#feria-cuerpo'));
      tostada(f.chat.verificacion === 'coincide' ? 'Anotado. Ya pueden coordinar la entrega.' : 'Anotado. La conversación quedó cerrada.');
    } catch (e) {
      boton.classList.remove('cargando'); boton.disabled = false;
      tostada(errorTexto(e));
    }
  }

  // ---------- Me interesa ----------
  const pubDe = (id) => f.lista?.publicaciones.find((p) => p.id === id);
  async function interes(boton) {
    const id = Number(boton.dataset.id);
    const p = pubDe(id);
    if (p?.tipo === 'encontrado') { abrirReclamo(p); return; }
    boton.classList.add('cargando'); boton.disabled = true;
    try {
      const conv = await api('/feria/publicaciones/' + id + '/interes', { metodo: 'POST', auth: true });
      if (p) p.conversacion = conv.id;
      abrirChat(conv.id);
    } catch (e) {
      boton.classList.remove('cargando'); boton.disabled = false;
      tostada(errorTexto(e));
      if (e.estado === 404) { f.lista = null; pintar({ foco: false }); }
    }
  }
  function abrirReclamo(p) {
    s.abrirHoja('<header><h2 id="hoja-titulo">¿Es tuyo?</h2><button class="btn icono" type="button" data-cerrar aria-label="Cerrar">' + ic('i-x') + '</button></header>' +
      '<div class="hoja-feria">' + cartel(p) + '<p><b>' + esc(p.titulo) + '</b></p></div>' +
      '<form id="feria-form-reclamo" class="seccion" data-id="' + p.id + '" novalidate><div class="campo">' +
      '<label for="feria-respuesta">' + esc(p.pregunta) + '</label>' +
      '<textarea id="feria-respuesta" maxlength="200" rows="2" data-primero aria-describedby="feria-reclamo-ayuda"></textarea>' +
      '<p class="suave chico" id="feria-reclamo-ayuda">Quien lo encontró compara tu respuesta con el objeto. Tienes un solo intento, así que tómate tu tiempo.</p></div>' +
      '<ul class="pistas" id="feria-reclamo-pistas" aria-live="polite"></ul>' +
      '<button class="btn primario grande" type="submit">' + ic('f-llave') + 'Enviar respuesta</button></form>');
  }
  async function enviarReclamo(form) {
    const respuesta = $('#feria-respuesta').value.trim();
    const pistas = $('#feria-reclamo-pistas');
    if (respuesta.length < 1) { pistas.innerHTML = '<li class="bloqueo">' + ic('i-alto') + '<div><b>Falta la respuesta</b>Responde la pregunta para reclamarlo.</div></li>'; $('#feria-respuesta').focus(); return; }
    const boton = form.querySelector('[type="submit"]');
    boton.classList.add('cargando'); boton.disabled = true;
    try {
      const conv = await api('/feria/publicaciones/' + form.dataset.id + '/interes', { metodo: 'POST', cuerpo: { respuesta }, auth: true });
      s.cerrarHoja();
      tostada('Respuesta enviada. Te avisamos en Conversaciones.');
      abrirChat(conv.id);
    } catch (e) {
      boton.classList.remove('cargando'); boton.disabled = false;
      pistas.innerHTML = e.estado === 422 ? pistasHtml(e.datos?.detalle) : '<li class="bloqueo">' + ic('i-alto') + '<div><b>No se envió</b>' + esc(errorTexto(e)) + '</div></li>';
    }
  }

  // ---------- reportar y bloquear ----------
  function formReporte(tipo, id, ayuda) {
    if (f.reportados.includes(tipo + ':' + id)) return '<p class="franja-aviso">' + ic('i-check') + '<span>Ya lo reportaste. Gracias por cuidar la feria.</span></p>';
    return '<form id="feria-form-reporte" class="seccion" data-tipo="' + tipo + '" data-id="' + id + '" novalidate>' +
      '<fieldset class="motivos" aria-describedby="feria-rep-ayuda"><legend>Reportar</legend><p class="suave" id="feria-rep-ayuda">' + ayuda + '</p>' +
      REPORTES.map(([k, t, d]) => '<label class="opcion"><input type="radio" name="feria-motivo" value="' + k + '"><span><b>' + t + '</b><span class="suave">' + d + '</span></span></label>').join('') +
      '<p class="error-campo" id="feria-rep-error" role="alert"></p></fieldset>' +
      '<button class="btn primario grande" type="submit">' + ic('i-bandera') + 'Enviar reporte</button></form>';
  }
  const bloquearHtml = (accion, id, texto) => '<section class="seccion aparte"><p class="suave">' + texto + '</p>' +
    '<div><button class="btn" type="button" data-accion="' + accion + '" data-id="' + id + '">' + ic('i-no-ver') + 'Bloquear a esta persona</button></div>' +
    '<p class="error-campo" id="feria-bloq-error" role="alert"></p></section>';
  function abrirOpciones(id) {
    const p = pubDe(id);
    if (!p) return;
    s.abrirHoja('<header><h2 id="hoja-titulo">¿Algo anda mal con esta publicación?</h2><button class="btn icono" type="button" data-cerrar aria-label="Cerrar">' + ic('i-x') + '</button></header>' +
      '<div class="hoja-feria">' + cartel(p) + '<p><b>' + esc(p.titulo) + '</b></p></div>' +
      formReporte('publicacion', id, 'Nadie sabrá que fuiste tú. Con reportes de 3 vecinos distintos, la publicación se oculta.') +
      bloquearHtml('feria-bloquear-pub', id, 'Bloquear oculta sus publicaciones para ti y las tuyas para esa persona. No se entera.'));
  }
  function abrirOpcionesMensaje(id) {
    s.abrirHoja('<header><h2 id="hoja-titulo">¿Algo anda mal con este mensaje?</h2><button class="btn icono" type="button" data-cerrar aria-label="Cerrar">' + ic('i-x') + '</button></header>' +
      formReporte('mensaje', id, 'El mensaje se oculta al tiro. Si una persona junta reportes de 3 vecinos, queda en pausa en la feria.') +
      bloquearHtml('feria-bloquear-conv', f.chatId, 'Bloquear termina esta conversación y ya no se verán en la feria.'));
  }
  function abrirOpcionesChat() {
    const x = f.chat;
    if (!x) return;
    const dueno = x.rol === 'dueno';
    s.abrirHoja('<header><h2 id="hoja-titulo">Opciones de la conversación</h2><button class="btn icono" type="button" data-cerrar aria-label="Cerrar">' + ic('i-x') + '</button></header>' +
      '<div class="hoja-feria">' + cartel(x.publicacion) + '<p><b>' + esc(x.publicacion.titulo) + '</b></p></div>' +
      (dueno
        ? '<div class="acciones apiladas"><button class="btn grande" type="button" data-accion="feria-cerrar-ok" data-id="' + x.publicacion.id + '" data-resultado="entregado">' + ic('i-check') + esc((TIPO[x.publicacion.tipo] || TIPOS[0]).cerrar) + ': cerrar la publicación</button></div>'
        : formReporte('publicacion', x.publicacion.id, 'Nadie sabrá que fuiste tú. Con reportes de 3 vecinos distintos, la publicación se oculta.')) +
      bloquearHtml('feria-bloquear-conv', x.id, 'Bloquear termina esta conversación y ya no se verán en la feria. La otra persona no se entera.'));
  }
  function abrirOpcionesGracias(id) {
    const g = f.lista?.gracias.find((x) => x.id === id);
    if (!g) return;
    s.abrirHoja('<header><h2 id="hoja-titulo">¿Algo anda mal con este agradecimiento?</h2><button class="btn icono" type="button" data-cerrar aria-label="Cerrar">' + ic('i-x') + '</button></header>' +
      '<p class="hoja-feria gracias-texto">' + esc(g.texto) + '</p>' +
      formReporte('gracias', id, 'Nadie sabrá que fuiste tú. Con reportes de 3 vecinos distintos, se oculta.'));
  }
  async function enviarReporte(form) {
    const motivo = form.elements['feria-motivo'].value;
    const error = $('#feria-rep-error');
    if (!motivo) { error.textContent = 'Elige un motivo para enviar el reporte.'; form.querySelector('input')?.focus(); return; }
    const { tipo, id } = form.dataset;
    const ruta = { publicacion: '/feria/publicaciones/', mensaje: '/feria/mensajes/', gracias: '/feria/gracias/' }[tipo] + id + '/reportes';
    const boton = form.querySelector('[type="submit"]');
    boton.classList.add('cargando'); boton.disabled = true;
    try {
      const r = await api(ruta, { metodo: 'POST', cuerpo: { motivo }, auth: true });
      f.reportados = [tipo + ':' + id, ...f.reportados].slice(0, 200);
      s.guardado.escribir('feriaReportados', f.reportados);
      s.cerrarHoja();
      tostada(r.oculta && tipo !== 'mensaje' ? 'Gracias. Con tu reporte quedó oculto para todos.' : 'Gracias. Recibimos tu reporte y nadie sabrá que fuiste tú.');
      if (tipo === 'mensaje') pintarChat($('#feria-cuerpo'));
      else if (r.oculta) { f.lista = null; pintar({ foco: false }); }
    } catch (e) {
      boton.classList.remove('cargando'); boton.disabled = false;
      error.textContent = errorTexto(e);
    }
  }
  async function bloquear(boton, ruta) {
    boton.classList.add('cargando'); boton.disabled = true;
    try {
      await api(ruta, { metodo: 'POST', auth: true });
      s.cerrarHoja();
      tostada('Listo. Ya no se verán en la feria.');
      f.lista = null; f.convs = null;
      f.seccion = f.seccion === 'chat' ? 'conversaciones' : f.seccion;
      pintar({ foco: false });
    } catch (e) {
      boton.classList.remove('cargando'); boton.disabled = false;
      const err = $('#feria-bloq-error');
      if (err) err.textContent = errorTexto(e);
    }
  }

  // ---------- Publicar ----------
  function pintarPublicar(c) {
    const b = f.borrador;
    const activas = f.lista?.mis_activas ?? f.mias?.activas;
    c.innerHTML = '<form id="feria-form-pub" class="feria-form" novalidate>' +
      '<div><button class="enlace" type="button" data-accion="feria-seccion" data-seccion="cerca">' + ic('i-vuelve') + 'Volver a la feria</button></div>' +
      '<div class="seccion"><h2 tabindex="-1" data-foco>Publicar en la feria</h2><p class="suave">' +
      (activas != null ? 'Tienes ' + activas + ' de 3 publicaciones activas. ' : '') + 'Sin tu nombre ni teléfono; dura 7 días y la puedes renovar.</p></div>' +
      '<fieldset class="feria-tipos"><legend>¿Qué quieres publicar?</legend><div class="feria-tipos-grilla">' +
      TIPOS.map((t) => '<label class="tipo-op t-' + t.clave + '"><input type="radio" name="feria-tipo" value="' + t.clave + '"' + (b.tipo === t.clave ? ' checked' : '') + '>' +
        '<span class="tipo-disco" aria-hidden="true">' + ic(t.icono) + '</span><span><b>' + t.nombre + '</b><span class="suave">' + t.ayuda + '</span></span></label>').join('') +
      '</div></fieldset>' +
      '<div id="feria-campos" class="seccion"></div>' +
      '<details class="feria-prohibido"><summary>Qué no se puede publicar</summary><ul>' +
      PROHIBIDO.map(([t, d]) => '<li><b>' + t + '.</b> ' + d + '</li>').join('') + '</ul></details>' +
      '</form>';
    pintarCampos();
    listo(c);
  }
  function pintarCampos() {
    const caja = $('#feria-campos');
    if (!caja) return;
    const b = f.borrador;
    const t = TIPO[b.tipo];
    if (!t) { caja.innerHTML = '<p class="suave">Elige un tipo para seguir.</p>'; return; }
    caja.innerHTML =
      '<div class="campo"><label for="feria-titulo">Título</label><input id="feria-titulo" maxlength="60" autocomplete="off" placeholder="' + esc(t.ej) + '" value="' + esc(b.titulo) + '" aria-describedby="feria-titulo-cont">' +
      '<span class="contador num" id="feria-titulo-cont">' + b.titulo.length + '/60</span></div>' +
      '<div class="campo"><label for="feria-texto">Detalle <span class="suave">(opcional)</span></label>' +
      '<textarea id="feria-texto" maxlength="400" rows="3" placeholder="Estado, medidas, cuándo se puede retirar…" aria-describedby="feria-texto-cont">' + esc(b.texto) + '</textarea>' +
      '<span class="contador num" id="feria-texto-cont">' + b.texto.length + '/400</span></div>' +
      (b.tipo === 'vendo'
        ? '<div class="campo"><label for="feria-precio">Precio en pesos <span class="suave">(opcional)</span></label>' +
          '<div class="feria-precio"><span aria-hidden="true">$</span><input id="feria-precio" inputmode="numeric" autocomplete="off" maxlength="11" placeholder="15.000" value="' + esc(b.precio) + '" aria-describedby="feria-precio-ayuda"></div>' +
          '<p class="suave chico" id="feria-precio-ayuda">Solo números. Nunca cobres ni pagues por adelantado.</p></div>'
        : '') +
      (b.tipo === 'encontrado'
        ? '<div class="campo"><label for="feria-pregunta">Pregunta para el dueño</label>' +
          '<input id="feria-pregunta" maxlength="120" autocomplete="off" placeholder="Ej: ¿De qué color es el llavero?" value="' + esc(b.pregunta) + '" aria-describedby="feria-pregunta-ayuda">' +
          '<p class="suave chico" id="feria-pregunta-ayuda">Algo que solo el dueño sabe. No lo cuentes en el detalle. Si es un carnet, no publiques nombre ni números: también lo puedes entregar en Carabineros.</p></div>'
        : '') +
      '<ul class="pistas" id="feria-pistas" aria-live="polite">' + pistasHtml(f.revision) + '</ul>' +
      '<p class="nota-privacidad">' + ic('i-escudo') + '<span>Se publica sin tu nombre ni teléfono, a unos 100 m de donde estás. Tus vecinos solo ven la distancia.</span></p>' +
      '<p class="error-campo" id="feria-pub-error" role="alert"></p>' +
      '<button class="btn primario grande" type="submit">Publicar en la feria</button>';
  }
  function revisarLuego() {
    clearTimeout(relojRevision);
    relojRevision = setTimeout(async () => {
      const b = f.borrador;
      if (!b.tipo || b.titulo.trim().length < 3) { f.revision = null; const c = $('#feria-pistas'); if (c) c.innerHTML = ''; return; }
      const pedido = JSON.stringify(b);
      try {
        const r = await api('/feria/revisar', { metodo: 'POST', cuerpo: { tipo: b.tipo, titulo: b.titulo, texto: b.texto, pregunta: b.pregunta } });
        if (JSON.stringify(f.borrador) !== pedido) return;
        f.revision = r;
        const c = $('#feria-pistas');
        if (c) c.innerHTML = pistasHtml(r);
      } catch { /* sin red: se revisa al publicar */ }
    }, 400);
  }
  async function enviarPublicacion(form) {
    const b = f.borrador;
    const error = $('#feria-pub-error');
    error.textContent = '';
    if (!b.tipo) { form.querySelector('input[name="feria-tipo"]')?.focus(); tostada('Elige qué quieres publicar.'); return; }
    if (b.titulo.trim().length < 3) { error.textContent = 'Ponle un título de al menos 3 letras.'; $('#feria-titulo')?.focus(); return; }
    if (b.tipo === 'encontrado' && b.pregunta.trim().length < 5) { error.textContent = 'Escribe la pregunta para el dueño.'; $('#feria-pregunta')?.focus(); return; }
    const precio = b.tipo === 'vendo' && b.precio.replace(/\D/g, '') ? Number(b.precio.replace(/\D/g, '')) : undefined;
    const boton = form.querySelector('[type="submit"]');
    boton.classList.add('cargando'); boton.disabled = true;
    try {
      const p = await ubicacion();
      if (!p) { $('#feria-pistas').innerHTML = ubicacionHtml(); return; }
      await api('/feria/publicaciones', { metodo: 'POST', auth: true, cuerpo: {
        tipo: b.tipo, titulo: b.titulo.trim(), texto: b.texto.trim(), precio, pregunta: b.tipo === 'encontrado' ? b.pregunta.trim() : undefined, lat: p.lat, lon: p.lon,
      } });
      f.borrador = { tipo: null, titulo: '', texto: '', precio: '', pregunta: '' };
      f.revision = null;
      f.lista = null; f.mias = null; f.tipo = null;
      s.guardado.escribir('feriaActiva', true);
      tostada('Publicado. Tus vecinos ya lo ven en la feria.');
      ir('cerca');
    } catch (e) {
      if (e.estado === 422) {
        f.revision = e.datos?.detalle || null;
        $('#feria-pistas').innerHTML = pistasHtml(f.revision);
        error.textContent = 'Ajusta lo marcado en rojo para publicar.';
      } else error.textContent = errorTexto(e);
    } finally {
      boton.classList.remove('cargando'); boton.disabled = false;
    }
  }

  // ---------- eventos propios ----------
  document.addEventListener('input', (e) => {
    const id = e.target.id;
    const b = f.borrador;
    const campos = { 'feria-titulo': ['titulo', 60], 'feria-texto': ['texto', 400], 'feria-precio': ['precio'], 'feria-pregunta': ['pregunta'] };
    if (campos[id]) {
      const [k, max] = campos[id];
      b[k] = e.target.value;
      if (max) { const cont = $('#' + id + '-cont'); if (cont) cont.textContent = e.target.value.length + '/' + max; }
      revisarLuego();
    } else if (id === 'feria-gracias-texto') {
      f.gracias = e.target.value;
      $('#feria-gracias-cont').textContent = e.target.value.length + '/140';
    }
  });
  document.addEventListener('change', (e) => {
    if (e.target.name === 'feria-tipo') {
      f.borrador.tipo = e.target.value;
      f.revision = null;
      pintarCampos();
      revisarLuego();
    }
    if (e.target.name === 'feria-motivo') { const err = $('#feria-rep-error'); if (err) err.textContent = ''; }
  });
  document.addEventListener('submit', (e) => {
    const id = e.target.id;
    if (!id.startsWith('feria-')) return;
    e.preventDefault();
    ({ 'feria-form-pub': enviarPublicacion, 'feria-form-msj': enviarMensaje, 'feria-form-gracias': enviarGracias, 'feria-form-reclamo': enviarReclamo, 'feria-form-reporte': enviarReporte }[id])?.(e.target);
  });
  // Enter envía el mensaje; Mayús+Enter hace un salto de línea.
  document.addEventListener('keydown', (e) => {
    if (e.target.id === 'feria-msj' && e.key === 'Enter' && !e.shiftKey && !e.isComposing) {
      e.preventDefault();
      e.target.form?.requestSubmit();
    }
  });

  const A = s.acciones;
  A['feria-seccion'] = (t) => { f.seccion = t.dataset.seccion; pintar(); };
  A['feria-ir'] = (t) => { f.destino = t.dataset.dato || 'cerca'; s.ir('feria'); };
  A['feria-tipo'] = (t) => { f.tipo = t.dataset.tipo || null; f.lista = null; pintar({ foco: false }); $('.feria-filtros [aria-pressed="true"]')?.focus(); };
  A['feria-publicar'] = () => ir('publicar');
  A['feria-interes'] = interes;
  A['feria-abrir'] = (t) => abrirChat(Number(t.dataset.id));
  A['feria-opciones'] = (t) => abrirOpciones(Number(t.dataset.id));
  A['feria-msj-op'] = (t) => abrirOpcionesMensaje(Number(t.dataset.id));
  A['feria-chat-op'] = abrirOpcionesChat;
  A['feria-gracias-op'] = (t) => abrirOpcionesGracias(Number(t.dataset.id));
  A['feria-bloquear-pub'] = (t) => bloquear(t, '/feria/publicaciones/' + t.dataset.id + '/bloquear');
  A['feria-bloquear-conv'] = (t) => bloquear(t, '/feria/conversaciones/' + t.dataset.id + '/bloquear');
  A['feria-renovar'] = renovar;
  A['feria-cerrar'] = (t) => abrirCerrar(Number(t.dataset.id));
  A['feria-cerrar-ok'] = cerrarPub;
  A['feria-verificar'] = verificar;
  A['feria-rapida'] = (t) => { const c = $('#feria-msj'); if (c) { c.value = t.dataset.texto; c.focus(); } };
  A['feria-ejemplo'] = () => { f.ejemplo = true; ($('#feria-form-pub') || $('#feria-form-gracias'))?.requestSubmit(); };
  A['feria-gracias-form'] = (t) => {
    const form = $('#feria-form-gracias');
    const abrir = form.hidden;
    form.hidden = !abrir;
    t.setAttribute('aria-expanded', String(abrir));
    if (abrir) $('#feria-gracias-texto').focus();
  };

  s.vistas.feria = vistaFeria;

  // ---------- tarjetas en Comunidad y Yo ----------
  s.entradas = s.entradas || [];
  const tarjeta = { donde: 'comunidad', id: 'feria', titulo: 'Feria del barrio', texto: 'Regala, pide, vende o cambia con tus vecinos', icono: 'f-puesto', href: '#feria', orden: 2 };
  const tarjetaMias = { donde: 'yo', id: 'feria-mias', titulo: 'Mis publicaciones en la feria', texto: 'Hasta 3 activas; duran 7 días', icono: 'f-puesto', accion: 'feria-ir', dato: 'mias', orden: 20 };
  const tarjetaConvs = { donde: 'yo', id: 'feria-conversaciones', titulo: 'Mis conversaciones de la feria', texto: 'Privadas y sin teléfonos', icono: 'i-mensaje', accion: 'feria-ir', dato: 'conversaciones', orden: 21 };
  s.entradas.push(tarjeta, tarjetaMias, tarjetaConvs);

  // Lo que dicen las tarjetas: cuánto hay cerca y si te escribieron.
  async function actualizarResumen() {
    try {
      const p = await s.ubicar();
      const q = s.redondo(p);
      const r = await api('/feria/resumen?lat=' + q.lat + '&lon=' + q.lon + '&radio=' + (s.estado.ajustes?.radio || 1500), { conToken: true });
      const antes = f.resumen;
      f.resumen = r;
      f.nuevos = r.nuevos;
      const partes = [r.publicaciones ? plural(r.publicaciones, 'publicación cerca', 'publicaciones cerca') : 'Regala, pide, vende o cambia con tus vecinos'];
      if (r.gracias_mes) partes.push(plural(r.gracias_mes, 'gracias', 'gracias') + ' este mes');
      if (r.nuevos) partes.unshift(plural(r.nuevos, 'mensaje nuevo', 'mensajes nuevos'));
      tarjeta.texto = partes.join(' · ');
      tarjetaConvs.texto = r.nuevos ? plural(r.nuevos, 'mensaje nuevo', 'mensajes nuevos') : 'Privadas y sin teléfonos';
      for (const [x, sel] of [[tarjeta, 'a.entrada[href="#feria"]'], [tarjetaConvs, '.entrada[data-dato="conversaciones"]']]) {
        const el = $(sel + ' .e-cuerpo .chico');
        if (el) el.textContent = x.texto;
      }
      if (s.estado.vista === 'feria') pintarPestanas();
      if (antes && r.nuevos > antes.nuevos && !(s.estado.vista === 'feria' && f.seccion === 'chat')) {
        tostada('Tienes ' + plural(r.nuevos, 'mensaje nuevo', 'mensajes nuevos') + ' en la feria.');
        s.notificar?.('Feria del barrio', 'Tienes ' + plural(r.nuevos, 'mensaje nuevo', 'mensajes nuevos') + '.');
      }
    } catch { /* sin red: las tarjetas quedan con su texto fijo */ }
  }
  s.oir('vista', (nombre) => {
    if (nombre !== 'feria') clearInterval(relojChat);
    // La feria vive bajo la pestaña Comunidad.
    if (nombre === 'feria') $('.nav a[data-ir="comunidad"]')?.setAttribute('aria-current', 'page');
    if (nombre === 'comunidad' || nombre === 'yo' || nombre === 'feria') actualizarResumen();
    vistaAnterior = nombre;
  });
  // Sin notificaciones push para la feria: si ya la usas, revisamos cada 90 s con la app abierta.
  setInterval(() => {
    if (document.visibilityState === 'visible' && s.guardado.leer('feriaActiva', false) && s.guardado.leer('token', null)) actualizarResumen();
  }, 90000);
});
