// Módulo grupos: grupos de vecinos con sirena y diario mural. AGPL-3.0-or-later.
// Se registra antes de que arranque app.js y recibe el puente «s».
(window.SOSP_MODULOS = window.SOSP_MODULOS || []).push(function (s) {
  'use strict';

  const { $, $$, esc, ic, api, guardado, tostada } = s;
  const MANTENER_MS = 2000;
  const TOQUE_MS = 450;
  const ALERTA_SEG = 30 * 60;
  const RUTA = /^(grupos|unirse)(?:\/([A-Za-z0-9-]{1,24}))?$/;
  const sinMovimiento = () => matchMedia('(prefers-reduced-motion: reduce)').matches;

  const g = {
    lista: guardado.leer('grupos', []),   // [{ id, nombre }]: para saber si conectarse sin preguntar al servidor
    alertas: {},                          // grupo_id -> alerta vigente de otro vecino
    actual: null,                         // detalle del grupo abierto
    actualId: null,
    sirena: 'listo',                      // listo | confirmar | enviando | enviada | error
    prueba: false,
    envio: null,
    error: '',
    abierto: null,                        // formulario abierto en la lista: crear | unirse
    administrar: false,
  };

  // ---------- formato ----------
  const nf = (n, d = 0) => Number(n).toLocaleString('es-CL', { minimumFractionDigits: d, maximumFractionDigits: d });
  const plural = (n, uno, varios) => `${nf(n)} ${n === 1 ? uno : varios}`;
  function hace(seg) {
    if (seg < 60) return 'recién';
    if (seg < 3600) return `hace ${Math.floor(seg / 60)} min`;
    if (seg < 86400) return `hace ${Math.floor(seg / 3600)} h`;
    const d = Math.floor(seg / 86400);
    return `hace ${d} ${d === 1 ? 'día' : 'días'}`;
  }
  const ahora = () => Math.floor(Date.now() / 1000);
  const fechaLarga = (t) => new Date(t * 1000).toLocaleDateString('es-CL', { weekday: 'long', day: 'numeric', month: 'long' });
  const hora = (t) => new Date(t * 1000).toLocaleTimeString('es-CL', { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' });
  const mayuscula = (x) => x.charAt(0).toUpperCase() + x.slice(1);
  // Lo que el servidor dice que puedes hacer en este grupo (sale de `puede` en grupos.rs).
  const puede = (x, accion) => (Array.isArray(x?.yo?.puede) ? x.yo.puede.includes(accion) : !!x?.yo?.admin);
  const fechaHoja = (t) => `${mayuscula(new Date(t * 1000).toLocaleDateString('es-CL', { weekday: 'long', day: 'numeric', month: 'long' }))} · ${hora(t)}`;
  const enDias = (seg) => { const d = Math.max(1, Math.ceil(seg / 86400)); return d === 1 ? 'mañana' : `en ${d} días`; };
  const codigoTxt = (c) => `${c.slice(0, 4)}-${c.slice(4)}`;
  const deletreo = (c) => c.split('').join(' ');

  // Igual que servidor() en app.js: el flujo en vivo necesita la dirección completa.
  function servidor() {
    const propio = guardado.leer('servidor', '');
    if (propio) return propio.replace(/\/+$/, '');
    if (!s.enTauri && /^https?:$/.test(location.protocol)) return '';
    return 'http://10.0.2.2:8080';
  }
  function enlace(codigo) {
    const propio = guardado.leer('servidor', '');
    const base = propio ? propio.replace(/\/+$/, '') + '/' : !s.enTauri && /^https?:$/.test(location.protocol) ? location.origin + location.pathname : '';
    return base ? `${base}#unirse/${codigo}` : '';
  }
  const conToken = () => !!guardado.leer('token', null);
  const origen = () => (s.vistas.comunidad ? ['#comunidad', 'Comunidad', 'comunidad'] : ['#yo', 'Yo', 'yo']);

  // ---------- caché local ----------
  function guardarLista(grupos) {
    g.lista = grupos.map((x) => ({ id: x.id, nombre: x.nombre }));
    guardado.escribir('grupos', g.lista);
  }
  function agregar(x) { guardarLista([...g.lista.filter((y) => y.id !== x.id), x]); }
  function quitar(id) { guardarLista(g.lista.filter((y) => y.id !== id)); delete g.alertas[id]; if (!g.lista.length) cerrarVivo(); }
  const vistas = new Set(guardado.leer('grupos.sirenas', []));
  function marcarVista(id) {
    vistas.add(id);
    guardado.escribir('grupos.sirenas', [...vistas].slice(-40));
  }

  // ---------- rutas: #grupos, #grupos/12, #unirse/CODIGO ----------
  function asegurar(hash) {
    const n = String(hash || '').replace(/^#/, '');
    if (RUTA.test(n)) s.vistas[n] = vista;
  }
  s.vistas.grupos = vista;
  s.vistas.unirse = vista;
  asegurar(location.hash);
  // Se registra antes que el de app.js: la vista ya existe cuando app.js la pinta.
  window.addEventListener('hashchange', () => asegurar(location.hash));

  // Entradas en Comunidad (primera tarjeta) y en Yo.
  if (Array.isArray(s.entradas)) {
    s.entradas.push(
      { donde: 'comunidad', id: 'grupos', titulo: 'Grupos de vecinos', texto: 'Tu pasaje con sirena para pedir ayuda y el diario mural de la junta.', icono: 'i-sirena', href: '#grupos', familia: 'barrio', orden: 1 },
      { donde: 'yo', id: 'grupos', titulo: 'Tus grupos', texto: 'Los grupos donde estás, tu alias en cada uno y la sirena.', icono: 'i-sirena', href: '#grupos', familia: 'barrio', orden: 2 },
    );
  }

  function marcarNav() {
    const [, , ir] = origen();
    $$('.nav a').forEach((a) => (a.dataset.ir === ir ? a.setAttribute('aria-current', 'true') : null));
  }
  function volverHtml(href, texto) {
    return `<a class="g-volver" href="${href}">${ic('i-vuelve')}<span>${texto}</span></a>`;
  }

  function vista(v) {
    const m = String(s.estado.vista || '').match(RUTA) || [];
    marcarNav();
    if (m[1] === 'unirse') return vistaInvitacion(v, m[2] || '');
    if (m[2] && /^\d+$/.test(m[2])) return vistaGrupo(v, Number(m[2]));
    return vistaLista(v);
  }

  // ---------- Tus grupos ----------
  async function vistaLista(v) {
    const [href, texto] = origen();
    v.innerHTML = `${volverHtml(href, texto)}<section class="seccion" aria-labelledby="g-t-lista"><h2 id="g-t-lista">Grupos de vecinos</h2>
      <div id="g-lista" class="seccion" aria-busy="true"><p class="suave">Cargando…</p></div></section>`;
    if (!conToken()) return pintarLista({ grupos: [], max_grupos: 10, ahora: ahora() });
    try {
      pintarLista(await api('/grupos', { auth: true }));
    } catch (e) {
      const caja = $('#g-lista');
      if (caja) { caja.removeAttribute('aria-busy'); caja.innerHTML = s.errorHtml(e); }
    }
  }

  function pintarLista(r) {
    guardarLista(r.grupos);
    for (const x of r.grupos) recordarAlerta(x.id, x.nombre, x.alerta);
    const caja = $('#g-lista');
    if (!caja) return;
    caja.removeAttribute('aria-busy');
    const lleno = r.grupos.length >= r.max_grupos;
    caja.innerHTML = (r.grupos.length ? listaHtml(r) : vacioHtml()) + (lleno
      ? `<p class="suave chico">Estás en ${r.max_grupos} grupos, el máximo. Sal de alguno para crear o unirte a otro.</p>`
      : eleccionHtml(!r.grupos.length));
    if (g.abierto) abrirForm(g.abierto, false);
  }

  function vacioHtml() {
    return `<div class="g-vacio">
        <div class="fila-quiltro">${s.quiltro('atento')}<p class="g-vacio-lema">Junta a tu pasaje, block o villa en un grupo.</p></div>
        <ol class="g-recorrido">
          <li><b>Sirena del grupo</b><span>Si necesitas ayuda, mantienes presionado un botón y todos los vecinos del grupo se enteran al tiro.</span></li>
          <li><b>Diario mural</b><span>Los anuncios de la junta: reuniones, cortes de agua, la feria, la poda.</span></li>
          <li><b>Con alias, sin datos</b><span>En cada grupo usas un alias. No pedimos tu nombre ni tu teléfono.</span></li>
        </ol>
        <p class="suave chico">Es gratis y sin límite de lectura. Un grupo admite hasta 200 vecinos.</p>
      </div>`;
  }

  function listaHtml(r) {
    return `<ul class="g-lineas">${r.grupos.map((x) => {
      const a = x.alerta;
      const activa = a && !a.calma && !a.prueba && !a.mia && r.ahora - a.creado < ALERTA_SEG;
      const meta = [plural(x.miembros, 'vecino', 'vecinos'), x.admin ? 'administras' : '', `tú: ${esc(x.alias)}`].filter(Boolean).join(' · ');
      return `<li><a class="g-linea${activa ? ' alerta' : ''}" href="#grupos/${x.id}">
          <span class="g-trazo" aria-hidden="true"></span>
          <span class="g-linea-txt"><b>${esc(x.nombre)}</b><span class="suave chico num">${meta}</span>
            ${activa ? `<span class="estado urgente">Alerta: ${esc(a.alias)} pidió ayuda ${hace(r.ahora - a.creado)}</span>` : ''}</span>
          ${ic('i-sigue')}</a></li>`;
    }).join('')}</ul>`;
  }

  function eleccionHtml(vacio) {
    return `<div class="g-elegir">
        <button class="btn ${vacio ? 'primario' : ''} grande" type="button" data-accion="grupo-abrir" data-cual="crear" aria-expanded="false" aria-controls="g-form-crear">${ic('i-mas')}${vacio ? 'Crear un grupo' : 'Crear otro grupo'}</button>
        <button class="btn grande" type="button" data-accion="grupo-abrir" data-cual="unirse" aria-expanded="false" aria-controls="g-form-unirse">${ic('i-sigue')}Tengo un código</button>
      </div>
      <form class="g-form" id="g-form-crear" data-grupos="crear" novalidate hidden>
        <h3>Crear un grupo</h3>
        <div class="campo"><label for="g-nombre">Nombre del grupo</label>
          <input id="g-nombre" name="nombre" maxlength="60" autocomplete="off" placeholder="Ej: Pasaje Los Aromos" required></div>
        ${aliasHtml('c')}
        <p class="g-error" role="alert"></p>
        <div class="acciones"><button class="btn primario" type="submit">Crear el grupo</button></div>
        <p class="suave chico">Quien crea el grupo lo administra: invita con un código, publica en el diario mural y puede pasarle la administración a otro vecino.</p>
      </form>
      <form class="g-form" id="g-form-unirse" data-grupos="unirse" novalidate hidden>
        <h3>Unirme con un código</h3>
        ${codigoCampoHtml()}
        ${aliasHtml('u')}
        <p class="g-error" role="alert"></p>
        <div class="acciones"><button class="btn primario" type="submit">Unirme al grupo</button></div>
      </form>`;
  }
  function codigoCampoHtml(valor = '') {
    return `<div class="campo"><label for="g-codigo">Código de invitación</label>
        <input id="g-codigo" name="codigo" class="g-codigo-campo num" value="${esc(valor)}" maxlength="9" autocomplete="off" autocapitalize="characters" spellcheck="false" placeholder="K7MP-3QXA" aria-describedby="g-codigo-ayuda" required>
        <p id="g-codigo-ayuda" class="suave chico">8 letras y números. Te lo pasa quien administra el grupo y vence a los 7 días.</p></div>`;
  }
  function aliasHtml(k) {
    return `<div class="campo"><label for="g-alias-${k}">Tu alias en este grupo</label>
        <input id="g-alias-${k}" name="alias" maxlength="24" autocomplete="off" placeholder="Ej: Tía Marta o Casa azul" aria-describedby="g-alias-ayuda-${k}" required>
        <p id="g-alias-ayuda-${k}" class="suave chico">Solo lo ven los vecinos de este grupo. No hace falta tu nombre real, y nunca pongas tu teléfono.</p></div>`;
  }

  function abrirForm(cual, foco = true) {
    g.abierto = cual;
    for (const k of ['crear', 'unirse']) {
      const f = $(`#g-form-${k}`);
      const b = $(`[data-accion="grupo-abrir"][data-cual="${k}"]`);
      if (f) f.hidden = k !== cual;
      if (b) b.setAttribute('aria-expanded', String(k === cual));
    }
    if (foco) $(`#g-form-${cual} input:not([type=hidden])`)?.focus();
  }

  // ---------- invitación ----------
  async function vistaInvitacion(v, codigo) {
    v.innerHTML = `${volverHtml('#grupos', 'Grupos de vecinos')}<div id="g-inv-caja" class="seccion" aria-busy="true"><p class="suave">Revisando la invitación…</p></div>`;
    const caja = $('#g-inv-caja');
    const limpio = codigo.toUpperCase().replace(/[^A-Z0-9]/g, '');
    if (limpio.length !== 8) return pintarInvitacion(null, '', null);
    try {
      pintarInvitacion(await api(`/grupos/invitacion/${limpio}`, { auth: true }), limpio, null);
    } catch (e) {
      if (e.sinRed) { caja.removeAttribute('aria-busy'); caja.innerHTML = s.errorHtml(e); return; }
      pintarInvitacion(null, '', e.message);
    }
  }

  function pintarInvitacion(r, codigo, error) {
    const caja = $('#g-inv-caja');
    if (!caja) return;
    caja.removeAttribute('aria-busy');
    if (!r) {
      caja.innerHTML = `<h2>Unirme a un grupo</h2>
        ${error ? `<div class="franja-aviso">${ic('i-info')}<p>${esc(error)}</p></div>` : ''}
        <form class="g-form" data-grupos="unirse" novalidate>${codigoCampoHtml()}${aliasHtml('i')}
          <p class="g-error" role="alert"></p><div class="acciones"><button class="btn primario grande" type="submit">Unirme al grupo</button></div></form>
        ${vacioHtml()}`;
      return;
    }
    const pie = '<p class="suave chico">SOSpechoso es una app vecinal abierta y gratuita. Sospechamos de situaciones, no de personas.</p>';
    if (r.ya_eres_parte) {
      caja.innerHTML = `<h2>Ya eres parte de <span class="g-nombre">${esc(r.nombre)}</span></h2>
        <div><a class="btn primario grande" href="#grupos/${r.id}">Ver el grupo${ic('i-sigue')}</a></div>`;
      return;
    }
    caja.innerHTML = `<h2 class="g-titulo-inv">Te invitaron a <span class="g-nombre">${esc(r.nombre)}</span></h2>
      <p class="suave num">${plural(r.miembros, 'vecino', 'vecinos')} en el grupo · el código vence el ${fechaLarga(r.vence)}</p>
      ${r.lleno ? `<div class="franja-aviso">${ic('i-info')}<p>Este grupo ya tiene 200 vecinos, el máximo. Pídele a quien lo administra que haga espacio.</p></div>`
        : `<form class="g-form" data-grupos="unirse" novalidate>
            <input type="hidden" name="codigo" value="${esc(codigo)}">
            ${aliasHtml('i')}
            <p class="g-error" role="alert"></p>
            <div class="acciones"><button class="btn primario grande" type="submit">Unirme a ${esc(r.nombre)}</button></div>
          </form>`}
      <section class="seccion" aria-labelledby="g-t-que"><h3 id="g-t-que">¿Qué es un grupo?</h3>${vacioHtml()}</section>${pie}`;
  }

  // ---------- un grupo ----------
  function resetear() {
    g.sirena = 'listo';
    g.prueba = false;
    g.envio = null;
    g.error = '';
    g.administrar = false;
  }

  async function vistaGrupo(v, id) {
    if (g.actualId !== id) { resetear(); g.actual = null; g.actualId = id; }
    v.innerHTML = `${volverHtml('#grupos', 'Grupos de vecinos')}<div id="g-grupo" class="g-grupo" aria-busy="true"><p class="suave">Cargando…</p></div>`;
    try {
      g.actual = await api(`/grupos/${id}`, { auth: true });
      recordarAlerta(id, g.actual.nombre, g.actual.alerta);
      pintarGrupo();
    } catch (e) {
      const caja = $('#g-grupo');
      if (!caja) return;
      caja.removeAttribute('aria-busy');
      if (e.estado === 404) {
        quitar(id);
        caja.innerHTML = `<div class="franja-aviso">${ic('i-info')}<div class="seccion"><b>Ya no eres parte de este grupo</b>
          <p class="suave">Puede que te hayan sacado o que el grupo se haya borrado. Para volver, pide un código nuevo.</p>
          <div><a class="btn" href="#grupos">Ver tus grupos</a></div></div></div>`;
      } else {
        caja.innerHTML = s.errorHtml(e);
      }
    }
  }

  function pintarGrupo() {
    const x = g.actual;
    const caja = $('#g-grupo');
    if (!x || !caja) return;
    caja.removeAttribute('aria-busy');
    const solo = x.miembros.length === 1;
    const invitar = `<section class="seccion g-invitacion" id="g-inv" aria-labelledby="g-t-inv"></section>`;
    caja.dataset.solo = solo ? '1' : '0';
    caja.innerHTML = `<header class="g-cabeza" id="g-cabeza"></header>
      <div id="g-alerta"></div>
      ${puede(x, 'invitar') && solo ? invitar : ''}
      <section class="g-sirena" id="g-sirena" aria-labelledby="g-t-sirena">
        <header><h3 id="g-t-sirena">Sirena del grupo</h3><span class="g-sello" id="g-sello" hidden>Prueba</span></header>
        <div id="g-sirena-cuerpo" class="g-sirena-cuerpo"></div>
        <label class="ajuste g-prueba-ajuste"><span><b>Modo prueba</b><span class="suave chico" id="g-prueba-ayuda"></span></span>
          <input type="checkbox" role="switch" class="interruptor" data-grupo-prueba ${g.prueba ? 'checked' : ''}></label>
      </section>
      <section class="seccion g-mural" aria-labelledby="g-t-mural">
        <header><h3 id="g-t-mural">Diario mural</h3><span class="suave chico">Anuncios de la junta</span></header>
        ${puede(x, 'publicar') ? formAnuncioHtml() : ''}
        <div class="g-tablero" id="g-tablero"></div>
        <p class="suave chico">${puede(x, 'publicar') ? 'Solo quien administra publica aquí: los vecinos leen.' : 'Aquí publica quien administra el grupo.'} Los anuncios se borran solos a los 90 días.</p>
      </section>
      <section class="seccion g-miembros" aria-labelledby="g-t-miembros">
        <header><h3 id="g-t-miembros">Vecinos del grupo</h3><span class="suave chico num" id="g-cuenta"></span></header>
        <div id="g-admin-toggle"></div>
        <ol class="g-linea-miembros" id="g-lista-miembros"></ol>
      </section>
      ${puede(x, 'invitar') && !solo ? invitar : '<p class="suave" id="g-inv-miembro"></p>'}
      <section class="seccion g-salir" id="g-salir"></section>`;
    pintarPartes();
  }

  function pintarPartes({ sirena = true } = {}) {
    const x = g.actual;
    if (!x || !$('#g-grupo')) return;
    const yo = x.yo;
    const n = x.miembros.length;
    const otros = n - 1;
    const admin = x.miembros.find((m) => m.admin);
    $('#g-cabeza').innerHTML = `<h2>${esc(x.nombre)}</h2>
      <p class="suave num">${plural(n, 'vecino', 'vecinos')} · tu alias: <b>${esc(yo.alias)}</b>${yo.admin ? ' · administras' : ''}</p>`;
    $('#g-alerta').innerHTML = alertaActivaHtml(x);
    if (sirena) pintarSirena();
    pintarMural();
    $('#g-cuenta').textContent = `${nf(n)} de ${nf(x.max_miembros)}`;
    $('#g-admin-toggle').innerHTML = (puede(x, 'sacar') || puede(x, 'traspasar')) && otros
      ? `<button class="btn" type="button" data-accion="grupo-administrar" aria-pressed="${g.administrar}">${g.administrar ? 'Listo' : 'Administrar vecinos'}</button>`
      : '';
    $('#g-lista-miembros').innerHTML = x.miembros.map((m) => miembroHtml(m, x)).join('');
    if ($('#g-inv')) $('#g-inv').innerHTML = invitacionHtml(x);
    if ($('#g-inv-miembro')) $('#g-inv-miembro').innerHTML = otros || !puede(x, 'invitar') ? `Para invitar a alguien, pídele el código a <b>${esc(admin?.alias || 'quien administra')}</b>, que administra el grupo.` : '';
    const sucesor = x.miembros.filter((m) => !m.yo).sort((a, b) => a.unido - b.unido || a.id - b.id)[0];
    $('#g-salir').innerHTML = `<div class="ajuste"><span><b>Salir del grupo</b><span class="suave chico">${
      !otros ? 'Eres la única persona del grupo: al salir, se borra.'
        : yo.admin ? `La administración pasará a ${esc(sucesor.alias)}, quien lleva más tiempo.`
          : 'Para volver necesitarás un código nuevo.'}</span></span>
      <button class="btn" type="button" data-accion="grupo-salir">Salir</button></div>`;
  }

  function alertaActivaHtml(x) {
    const a = x.alerta;
    if (!a || a.mia || x.ahora - a.creado >= ALERTA_SEG) return '';
    const cuando = hace(x.ahora - a.creado);
    if (a.calma) {
      return `<div class="g-aviso-calma" role="status">${ic('i-resuelto')}<p><b>${esc(a.alias)} avisó que ya está bien.</b> <span class="suave">Pidió ayuda ${cuando}.</span></p></div>`;
    }
    if (a.prueba) {
      return `<div class="g-aviso-prueba" role="status"><span class="g-sello">Prueba</span><p>${esc(a.alias)} probó la sirena ${cuando}. No hay que hacer nada.</p></div>`;
    }
    return `<div class="g-alerta-activa" role="alert">
        <div class="g-alerta-quien"><span class="g-disco-alarma">${ic('i-sirena')}</span>
          <p><b>${esc(a.alias)} pidió ayuda</b><span class="suave num">${cuando} · ${hora(a.creado)}</span></p></div>
        <p><b>No salgas a enfrentar a nadie.</b> Si hay peligro, llama al 133 y di la dirección.</p>
        <div class="llamadas">${s.llamadaHtml('133', 'destacada')}</div>
        ${puede(x, 'calmar_ajena') ? `<div><button class="btn" type="button" data-accion="grupo-calma" data-sirena="${a.id}">${ic('i-check')}Avisar que ya pasó</button></div>` : ''}
      </div>`;
  }

  // ---------- sirena ----------
  function pintarSirena() {
    const x = g.actual;
    const cuerpo = $('#g-sirena-cuerpo');
    if (!x || !cuerpo) return;
    const caja = $('#g-sirena');
    const otros = x.miembros.length - 1;
    const p = x.prueba;
    const conGrupo = p.con_el_grupo && p.disponible_desde <= x.ahora;
    caja.classList.toggle('prueba', g.prueba);
    $('#g-sello').hidden = !g.prueba;
    $('#g-prueba-ayuda').textContent = !p.con_el_grupo
      ? 'La sirena te llega solo a ti, rotulada como prueba. Sirve para revisar que funciona en tu teléfono.'
      : conGrupo
        ? `Les llega a todos rotulada como prueba. Puedes probar con el grupo una vez al mes; conviene avisar antes en el diario mural.`
        : `Este mes ya probaron con el grupo; la próxima prueba con todos se puede el ${fechaLarga(p.disponible_desde)}. Mientras, la prueba te llega solo a ti.`;
    const nombre = esc(x.nombre);
    const alcance = !g.prueba
      ? (otros ? `Avisa al tiro a ${plural(otros, 'vecino', 'vecinos')} de ${nombre}.` : 'Todavía no hay más vecinos en el grupo: invítalos para que la sirena sirva.')
      : conGrupo ? `La prueba les llega a ${plural(otros, 'vecino', 'vecinos')}, rotulada como prueba.` : 'La prueba te llega solo a ti.';

    if (g.sirena === 'confirmar') {
      cuerpo.innerHTML = `<div class="g-confirmar" role="group" aria-labelledby="g-conf-t">
          <p class="g-grande" id="g-conf-t" tabindex="-1">${g.prueba ? '¿Probar la sirena?' : '¿Activar la sirena?'}</p>
          <p>${alcance}</p>
          <div class="g-dos">
            <button class="btn grande g-btn-alarma" type="button" data-accion="grupo-sirena-si">${ic('i-sirena')}${g.prueba ? 'Sí, probar' : 'Sí, activar la sirena'}</button>
            <button class="btn grande" type="button" data-accion="grupo-sirena-no">Cancelar</button>
          </div>
        </div>`;
      return;
    }
    if (g.sirena === 'enviada' && g.envio) {
      const r = g.envio;
      if (r.prueba) {
        cuerpo.innerHTML = `<div class="g-enviada" role="status" tabindex="-1" id="g-enviada">
            <p class="g-grande"><span class="g-sello">Prueba</span> Prueba enviada</p>
            <p>${r.solo_tu ? 'Te debería llegar en unos segundos, rotulada como prueba. Si no llega, revisa que las notificaciones estén activadas.'
              : `Les llegó a ${plural(r.avisados, 'vecino', 'vecinos')} rotulada como prueba (${nf(r.en_linea)} con la app abierta ahora).`}</p>
            <div><button class="btn" type="button" data-accion="grupo-sirena-listo">Listo</button></div>
          </div>`;
        return;
      }
      cuerpo.innerHTML = `<div class="g-enviada real" role="status" tabindex="-1" id="g-enviada">
          <p class="g-grande">${r.avisados ? `Avisamos a ${plural(r.avisados, 'vecino', 'vecinos')}` : 'Sirena activada'}</p>
          <p>${r.avisados ? `${nf(r.en_linea)} con la app abierta ahora; los demás la verán apenas la abran.` : 'Todavía no hay más vecinos en el grupo.'}</p>
          <p><b>Si hay peligro, llama al 133.</b> No salgas a enfrentar a nadie.</p>
          <div class="llamadas">${s.llamadaHtml('133', 'destacada')}</div>
          <div class="acciones"><button class="btn" type="button" data-accion="grupo-calma" data-sirena="${r.id}">${ic('i-check')}Ya estoy bien: avisar al grupo</button></div>
        </div>`;
      return;
    }
    if (g.sirena === 'error') {
      cuerpo.innerHTML = `<div class="g-enviada real" role="alert">
          <p class="g-grande">La sirena no salió</p>
          <p>${esc(g.error)}</p>
          <div class="llamadas">${s.llamadaHtml('133', 'destacada')}</div>
          <div><button class="btn" type="button" data-accion="grupo-sirena-otra">Intentar de nuevo</button></div>
        </div>`;
      return;
    }
    const enviando = g.sirena === 'enviando';
    cuerpo.innerHTML = `<button class="g-sirena-boton" type="button" data-accion="grupo-sirena" aria-describedby="g-sirena-ayuda" ${enviando ? 'disabled' : ''}>
        <span class="g-disco-alarma" aria-hidden="true">${ic('i-sirena')}</span>
        <span class="g-sirena-txt"><b>${g.prueba ? 'Probar la sirena' : 'Pedir ayuda al grupo'}</b>
          <span id="g-sirena-estado">${enviando ? 'Avisando…' : 'Mantén presionado 2 segundos'}</span></span>
        <span class="g-via" aria-hidden="true"><i></i></span>
      </button>
      <p id="g-sirena-ayuda" class="suave chico">${alcance}${g.prueba ? '' : ' Si hay peligro, llama primero al 133.'} ¿No puedes mantener presionado? Tócalo una vez y confirma.</p>`;
  }

  // Mantener presionado: la línea se dibuja hasta la estación final en 2 s.
  let presion = null;
  function empezarPresion(b, e) {
    if (presion || b.disabled) return;
    g.saltarClic = false;
    try { b.setPointerCapture(e.pointerId); } catch { /* sin captura */ }
    const t0 = performance.now();
    presion = { b, id: e.pointerId, t0, raf: 0, hecho: false };
    b.dataset.presionando = '1';
    navigator.vibrate?.(25);
    const estado = $('#g-sirena-estado');
    const paso = () => {
      if (!presion || presion.b !== b) return;
      const p = Math.min(1, (performance.now() - t0) / MANTENER_MS);
      b.style.setProperty('--avance', (sinMovimiento() ? Math.floor(p * 4) / 4 : p).toFixed(3));
      if (estado) estado.textContent = p < 1 ? `Suelta para cancelar · ${nf((MANTENER_MS * (1 - p)) / 1000, 1)} s` : 'Avisando…';
      if (p >= 1) {
        presion.hecho = true;
        saltarClic();
        enviarSirena();
        return;
      }
      presion.raf = requestAnimationFrame(paso);
    };
    presion.raf = requestAnimationFrame(paso);
  }
  // El clic que sigue a un gesto largo no debe abrir la confirmación.
  function saltarClic() {
    g.saltarClic = true;
    setTimeout(() => { g.saltarClic = false; }, 700);
  }
  function soltar(e) {
    if (!presion || e.pointerId !== presion.id) return;
    const { b, t0, hecho, raf } = presion;
    cancelAnimationFrame(raf);
    presion = null;
    if (hecho) return;
    delete b.dataset.presionando;
    b.style.setProperty('--avance', '0');
    const duro = performance.now() - t0;
    if (duro >= TOQUE_MS && e.type !== 'pointercancel') {
      // Lo soltó a propósito antes de tiempo: cancelado, sin abrir la confirmación.
      saltarClic();
      const estado = $('#g-sirena-estado');
      if (estado) estado.textContent = 'Cancelado. Mantén 2 segundos, o toca una vez y confirma.';
    } else if (e.type === 'pointercancel') {
      const estado = $('#g-sirena-estado');
      if (estado) estado.textContent = 'Mantén presionado 2 segundos';
    }
  }
  document.addEventListener('pointerdown', (e) => {
    const b = e.target.closest?.('.g-sirena-boton');
    if (b && e.button === 0) empezarPresion(b, e);
  });
  document.addEventListener('pointerup', soltar);
  document.addEventListener('pointercancel', soltar);
  document.addEventListener('contextmenu', (e) => { if (e.target.closest?.('.g-sirena-boton')) e.preventDefault(); });

  async function enviarSirena() {
    const x = g.actual;
    if (!x || g.sirena === 'enviando') return;
    g.sirena = 'enviando';
    pintarSirena();
    try {
      const r = await api(`/grupos/${x.id}/sirena`, { metodo: 'POST', cuerpo: { prueba: g.prueba }, auth: true });
      g.envio = r;
      g.sirena = 'enviada';
      if (r.prueba && r.proxima_prueba_con_el_grupo) x.prueba.disponible_desde = r.proxima_prueba_con_el_grupo;
      if (!r.prueba) { marcarVista(r.id); navigator.vibrate?.([90, 60, 90]); }
    } catch (e) {
      g.sirena = 'error';
      g.error = e.sinRed ? 'No hay conexión, así que el grupo no se enteró. Llamar al 133 funciona igual.' : `${e.message} Si hay peligro, llama al 133.`;
    }
    if (g.actual !== x) return;
    pintarSirena();
    ($('#g-enviada') || $('#g-sirena-cuerpo [role=alert] .btn'))?.focus();
  }

  // ---------- diario mural ----------
  function formAnuncioHtml() {
    return `<form class="g-form g-form-anuncio" data-grupos="anuncio" novalidate>
        <div class="campo"><label for="g-anuncio">Nuevo anuncio</label>
          <textarea id="g-anuncio" name="texto" maxlength="500" placeholder="Ej: Reunión de la junta el sábado a las 11 en la sede." aria-describedby="g-anuncio-ayuda"></textarea>
          <p id="g-anuncio-ayuda" class="suave chico">Pasa por el mismo filtro que los avisos: nada de rasgos físicos, nacionalidad ni datos personales.</p></div>
        <ul class="pistas" id="g-anuncio-pistas" aria-live="polite"></ul>
        <p class="g-error" role="alert"></p>
        <div class="acciones"><button class="btn primario" type="submit">Publicar en el diario mural</button></div>
      </form>`;
  }
  function pintarMural() {
    const x = g.actual;
    const t = $('#g-tablero');
    if (!x || !t) return;
    if (!x.anuncios.length) {
      t.innerHTML = `<p class="g-mural-vacio">${puede(x, 'publicar')
        ? 'El diario mural está vacío. Publica el primer anuncio: una reunión, un corte de agua, la feria.'
        : 'Todavía no hay anuncios. Aquí vas a leer lo que publique la junta: reuniones, cortes de agua, la feria.'}</p>`;
      return;
    }
    t.innerHTML = `<ol class="g-hojas">${x.anuncios.map((a) => `<li class="g-hoja"><article aria-label="Anuncio del ${fechaHoja(a.creado)}">
        <p class="g-hoja-fecha num"><time datetime="${new Date(a.creado * 1000).toISOString()}">${fechaHoja(a.creado)}</time></p>
        <p class="g-hoja-texto">${esc(a.texto)}</p>
        <p class="g-hoja-firma">${esc(a.autor)}, administración</p>
        ${puede(x, 'quitar_anuncio') ? `<button class="enlace chico" type="button" data-accion="grupo-quitar-anuncio" data-id="${a.id}">Quitar del mural</button>` : ''}
      </article></li>`).join('')}</ol>`;
  }

  // ---------- vecinos ----------
  function miembroHtml(m, x) {
    const botones = g.administrar && !m.yo ? [
      puede(x, 'traspasar') ? `<button class="btn" type="button" data-accion="grupo-traspasar" data-id="${m.id}" data-alias="${esc(m.alias)}">Pasarle la administración</button>` : '',
      puede(x, 'sacar') ? `<button class="btn" type="button" data-accion="grupo-sacar" data-id="${m.id}" data-alias="${esc(m.alias)}">Sacar</button>` : '',
    ].join('') : '';
    const acciones = botones ? `<div class="acciones g-m-acciones">${botones}</div>` : '';
    return `<li class="${m.admin ? 'admin' : ''} ${m.yo ? 'yo' : ''}">
        <span class="g-m-alias">${esc(m.alias)}${m.yo ? ' <span class="suave">(tú)</span>' : ''}</span>
        <span class="suave chico">${m.admin ? 'Administra · ' : ''}se unió ${hace(x.ahora - m.unido)}</span>${acciones}</li>`;
  }
  function invitacionHtml(x) {
    const inv = x.invitacion;
    if (!inv) return '';
    const vencido = inv.vence <= x.ahora;
    const solo = x.miembros.length === 1;
    return `<h3 id="g-t-inv">${solo ? 'Invita a tus vecinos' : 'Invitar vecinos'}</h3>
      ${solo ? '<p>La sirena sirve cuando el pasaje está en el grupo. Comparte el código por WhatsApp o díctalo en la reunión.</p>' : ''}
      ${vencido && puede(x, 'cambiar_codigo')
        ? `<div class="franja-aviso">${ic('i-info')}<div class="seccion"><b>El código venció</b><p class="suave">Genera uno nuevo para invitar.</p>
            <div><button class="btn primario" type="button" data-accion="grupo-rotar" data-directo="1">Generar código nuevo</button></div></div></div>`
        : `<div class="g-codigo"><span class="g-codigo-txt num" role="img" aria-label="Código: ${deletreo(inv.codigo)}">${codigoTxt(inv.codigo)}</span></div>
          <p class="suave chico num">Vence el ${fechaLarga(inv.vence)} (${enDias(inv.vence - x.ahora)}).</p>
          <div class="acciones">
            <button class="btn primario" type="button" data-accion="grupo-compartir">${ic('i-compartir')}Compartir invitación</button>
            <button class="btn" type="button" data-accion="grupo-copiar">${ic('i-copiar')}Copiar código</button>
          </div>
          ${puede(x, 'cambiar_codigo') ? `<div class="ajuste"><span><b>Cambiar el código</b><span class="suave chico">El anterior deja de servir. Úsalo si sacaste a alguien o si el código circuló donde no debía.</span></span>
            <button class="btn" type="button" data-accion="grupo-rotar">Cambiar</button></div>` : ''}`}`;
  }

  // ---------- acciones ----------
  function confirmarDos(b, texto, hacer) {
    if (b.dataset.seguro) { delete b.dataset.seguro; hacer(); return; }
    const antes = b.innerHTML;
    b.dataset.seguro = '1';
    b.textContent = texto;
    setTimeout(() => { if (b.isConnected && b.dataset.seguro) { delete b.dataset.seguro; b.innerHTML = antes; } }, 5000);
  }
  function cargando(b, si) {
    if (!b) return;
    b.classList.toggle('cargando', si);
    b.disabled = si;
  }
  const errorDe = (e) => (e.sinRed ? 'Sin conexión. Inténtalo cuando vuelva la señal.' : e.message);

  Object.assign(s.acciones, {
    'grupo-abrir': (b) => abrirForm(b.dataset.cual),
    'grupo-sirena': (b, e) => {
      if (g.saltarClic) { g.saltarClic = false; return; }
      // Un toque (o Enter, o el lector de pantalla) pide confirmar: doble confirmación.
      if (b.disabled || e.defaultPrevented) return;
      g.sirena = 'confirmar';
      pintarSirena();
      $('[data-accion="grupo-sirena-si"]')?.focus();
    },
    'grupo-sirena-si': () => enviarSirena(),
    'grupo-sirena-no': () => { g.sirena = 'listo'; pintarSirena(); $('.g-sirena-boton')?.focus(); },
    'grupo-sirena-otra': () => { g.sirena = 'listo'; pintarSirena(); $('.g-sirena-boton')?.focus(); },
    'grupo-sirena-listo': () => {
      g.sirena = 'listo';
      g.prueba = false;
      const sw = $('[data-grupo-prueba]');
      if (sw) sw.checked = false;
      pintarSirena();
      $('.g-sirena-boton')?.focus();
    },
    'grupo-calma': async (b) => {
      const x = g.actual;
      if (!x) return;
      cargando(b, true);
      try {
        await api(`/grupos/${x.id}/sirena/${b.dataset.sirena}/calma`, { metodo: 'POST', auth: true });
        tostada('Listo: el grupo sabe que ya pasó.');
        g.sirena = 'listo';
        refrescar(x.id);
      } catch (e) { cargando(b, false); tostada(errorDe(e)); }
    },
    'grupo-administrar': () => {
      g.administrar = !g.administrar;
      pintarPartes({ sirena: false });
      $('[data-accion="grupo-administrar"]')?.focus();
    },
    'grupo-sacar': (b) => confirmarDos(b, `¿Sacar a ${b.dataset.alias}? Toca otra vez`, async () => {
      const x = g.actual;
      cargando(b, true);
      try {
        await api(`/grupos/${x.id}/miembros/${b.dataset.id}`, { metodo: 'DELETE', auth: true });
        x.miembros = x.miembros.filter((m) => String(m.id) !== b.dataset.id);
        pintarPartes({ sirena: false });
        tostada(`Sacaste a ${b.dataset.alias}. Si tenía el código, cámbialo para que no vuelva a entrar.`);
      } catch (e) { cargando(b, false); tostada(errorDe(e)); }
    }),
    'grupo-traspasar': (b) => confirmarDos(b, `¿Pasársela a ${b.dataset.alias}? Toca otra vez`, async () => {
      const x = g.actual;
      cargando(b, true);
      try {
        await api(`/grupos/${x.id}/admin`, { metodo: 'POST', cuerpo: { miembro: Number(b.dataset.id) }, auth: true });
        tostada(`Ahora administra ${b.dataset.alias}.`);
        g.administrar = false;
        refrescar(x.id, { completo: true });
      } catch (e) { cargando(b, false); tostada(errorDe(e)); }
    }),
    'grupo-rotar': (b) => {
      const hacer = async () => {
        const x = g.actual;
        cargando(b, true);
        try {
          const r = await api(`/grupos/${x.id}/codigo`, { metodo: 'POST', auth: true });
          x.invitacion = r;
          x.ahora = ahora();
          $('#g-inv').innerHTML = invitacionHtml(x);
          tostada(`Código nuevo: ${codigoTxt(r.codigo)}. El anterior ya no sirve.`);
          $('[data-accion="grupo-compartir"]')?.focus();
        } catch (e) { cargando(b, false); tostada(errorDe(e)); }
      };
      if (b.dataset.directo) hacer(); else confirmarDos(b, '¿Seguro? Toca otra vez', hacer);
    },
    'grupo-copiar': async () => {
      const inv = g.actual?.invitacion;
      if (!inv) return;
      try { await navigator.clipboard.writeText(codigoTxt(inv.codigo)); tostada('Código copiado.'); }
      catch { tostada(`El código es ${codigoTxt(inv.codigo)}.`); }
    },
    'grupo-compartir': async () => {
      const x = g.actual;
      const inv = x?.invitacion;
      if (!inv) return;
      const url = enlace(inv.codigo);
      const texto = `Únete a «${x.nombre}» en SOSpechoso: una sirena para pedir ayuda entre vecinos y el diario mural de la junta.\nCódigo: ${codigoTxt(inv.codigo)} (vence el ${fechaLarga(inv.vence)}).${url ? `\n${url}` : ''}`;
      if (navigator.share) {
        try { await navigator.share({ text: texto }); return; } catch (e) { if (e.name === 'AbortError') return; }
      }
      try { await navigator.clipboard.writeText(texto); tostada('Invitación copiada. Pégala en el WhatsApp del pasaje.'); }
      catch { tostada(`Comparte este código: ${codigoTxt(inv.codigo)}`); }
    },
    'grupo-quitar-anuncio': (b) => confirmarDos(b, '¿Quitarlo? Toca otra vez', async () => {
      const x = g.actual;
      try {
        await api(`/grupos/${x.id}/anuncios/${b.dataset.id}`, { metodo: 'DELETE', auth: true });
        x.anuncios = x.anuncios.filter((a) => String(a.id) !== b.dataset.id);
        pintarMural();
        tostada('Anuncio quitado del mural.');
      } catch (e) { tostada(errorDe(e)); }
    }),
    'grupo-salir': (b) => confirmarDos(b, '¿Salir? Toca otra vez', async () => {
      const x = g.actual;
      cargando(b, true);
      try {
        const r = await api(`/grupos/${x.id}/yo`, { metodo: 'DELETE', auth: true });
        quitar(x.id);
        tostada(r.grupo_borrado ? 'Saliste y el grupo se borró: no quedaba nadie.'
          : r.nuevo_admin ? `Saliste. Ahora administra ${r.nuevo_admin}.` : `Saliste de ${x.nombre}.`);
        g.actual = null;
        g.actualId = null;
        location.hash = 'grupos';
      } catch (e) { cargando(b, false); tostada(errorDe(e)); }
    }),
  });

  // Formularios: crear, unirse y anunciar.
  function errorForm(form, msg, campo) {
    const p = form.querySelector('.g-error');
    if (p) p.textContent = msg;
    $$('[aria-invalid]', form).forEach((c) => c.removeAttribute('aria-invalid'));
    if (campo) { campo.setAttribute('aria-invalid', 'true'); campo.focus(); }
  }
  document.addEventListener('submit', async (e) => {
    const form = e.target.closest?.('form[data-grupos]');
    if (!form) return;
    e.preventDefault();
    const tipo = form.dataset.grupos;
    const boton = form.querySelector('[type=submit]');
    errorForm(form, '');
    if (tipo === 'crear') {
      const nombre = form.nombre.value.trim();
      const alias = form.alias.value.trim();
      if (nombre.length < 3) return errorForm(form, 'Ponle un nombre al grupo, por ejemplo el de tu pasaje.', form.nombre);
      if (alias.length < 2) return errorForm(form, 'Elige un alias de al menos 2 letras.', form.alias);
      cargando(boton, true);
      try {
        const r = await api('/grupos', { metodo: 'POST', cuerpo: { nombre, alias }, auth: true });
        agregar({ id: r.id, nombre: r.nombre });
        g.abierto = null;
        conectarVivo();
        tostada(`Creaste ${r.nombre}. Ahora invita a tus vecinos.`);
        location.hash = `grupos/${r.id}`;
      } catch (err) { cargando(boton, false); errorForm(form, errorDe(err)); }
    } else if (tipo === 'unirse') {
      const codigo = form.codigo.value.toUpperCase().replace(/[^A-Z0-9]/g, '');
      const alias = form.alias.value.trim();
      if (codigo.length !== 8) return errorForm(form, 'El código tiene 8 letras y números, por ejemplo K7MP-3QXA.', form.querySelector('#g-codigo') || form.alias);
      if (alias.length < 2) return errorForm(form, 'Elige un alias de al menos 2 letras.', form.alias);
      cargando(boton, true);
      try {
        const r = await api('/grupos/unirse', { metodo: 'POST', cuerpo: { codigo, alias }, auth: true });
        agregar({ id: r.id, nombre: r.nombre });
        g.abierto = null;
        conectarVivo();
        tostada(r.nuevo ? `Te uniste a ${r.nombre}.` : `Ya eras parte de ${r.nombre}.`);
        location.replace(`#grupos/${r.id}`);
      } catch (err) { cargando(boton, false); errorForm(form, errorDe(err)); }
    } else if (tipo === 'anuncio') {
      const x = g.actual;
      const texto = form.texto.value.trim();
      const pistas = $('#g-anuncio-pistas');
      pistas.innerHTML = '';
      if (texto.length < 8) return errorForm(form, 'Escribe el anuncio en al menos una frase.', form.texto);
      cargando(boton, true);
      try {
        const r = await api(`/grupos/${x.id}/anuncios`, { metodo: 'POST', cuerpo: { texto }, auth: true });
        form.reset();
        x.anuncios.unshift(r.anuncio);
        pintarMural();
        const oculto = r.veredicto?.hallazgos?.some((h) => h.motivo === 'dato_personal');
        tostada(oculto ? 'Publicado. Ocultamos los datos personales del texto.' : 'Publicado en el diario mural.');
      } catch (err) {
        if (err.estado === 422 && err.datos?.detalle) {
          pistas.innerHTML = err.datos.detalle.hallazgos.filter((h) => h.gravedad === 'bloqueo').map((h) => `<li class="bloqueo">${ic('i-alto')}<div>
            ${h.fragmento ? `<b>«${esc(h.fragmento)}»</b>` : ''}${esc(h.consejo)}</div></li>`).join('');
          errorForm(form, 'Hay que ajustar el texto antes de publicar.', form.texto);
        } else {
          errorForm(form, errorDe(err));
        }
      } finally { cargando(boton, false); }
    }
  });

  document.addEventListener('input', (e) => {
    if (e.target.id !== 'g-codigo') return;
    const v = e.target.value.toUpperCase().replace(/[^A-Z0-9]/g, '').slice(0, 8);
    e.target.value = v.length > 4 ? `${v.slice(0, 4)}-${v.slice(4)}` : v;
  });
  document.addEventListener('change', (e) => {
    if (!e.target.matches?.('[data-grupo-prueba]')) return;
    g.prueba = e.target.checked;
    if (g.sirena !== 'enviando') g.sirena = 'listo';
    pintarSirena();
  });

  // ---------- en vivo ----------
  // EventSource no manda cabeceras: se pide un ticket de un solo uso con POST
  // (con el token en la cabecera) y solo el ticket va en la URL.
  let fuente = null;
  let intento = 0;
  let relojVivo = 0;
  function cerrarVivo() {
    clearTimeout(relojVivo);
    fuente?.close();
    fuente = null;
  }
  async function conectarVivo() {
    clearTimeout(relojVivo);
    if (!window.EventSource || !conToken() || !g.lista.length) { cerrarVivo(); return; }
    if (fuente) return;
    let r;
    try {
      r = await api('/grupos/vivo/ticket', { metodo: 'POST', auth: true });
    } catch {
      reintentar();
      return;
    }
    if (fuente) return;
    const f = new EventSource(`${servidor()}/api/v1/grupos/vivo?ticket=${encodeURIComponent(r.ticket)}`);
    fuente = f;
    const leer = (ev) => { try { return JSON.parse(ev.data); } catch { return null; } };
    f.addEventListener('listo', () => { intento = 0; ponerseAlDia(); });
    f.addEventListener('sirena', (ev) => { const d = leer(ev); if (d) recibirSirena(d); });
    f.addEventListener('calma', (ev) => { const d = leer(ev); if (d) recibirCalma(d); });
    f.addEventListener('anuncio', (ev) => { const d = leer(ev); if (d) recibirAnuncio(d); });
    f.addEventListener('cambio', (ev) => { const d = leer(ev); if (d) refrescar(d.grupo_id); });
    f.addEventListener('expulsado', (ev) => {
      const d = leer(ev);
      if (!d) return;
      quitar(d.grupo_id);
      tostada(`Ya no eres parte de ${d.grupo}.`);
      if (g.actualId === d.grupo_id && String(s.estado.vista).startsWith('grupos/')) location.hash = 'grupos';
    });
    f.onerror = () => {
      if (fuente !== f) return;
      f.close();
      fuente = null;
      reintentar();
    };
  }
  function reintentar() {
    intento += 1;
    clearTimeout(relojVivo);
    relojVivo = setTimeout(conectarVivo, Math.min(60000, 1500 * 2 ** Math.min(intento, 6)) * (0.5 + Math.random() / 2));
  }

  // Al conectar (o reconectar) se revisa si hubo una alerta mientras no estábamos.
  async function ponerseAlDia() {
    if (!conToken()) return;
    let r;
    try { r = await api('/grupos', { auth: true }); } catch { return; }
    guardarLista(r.grupos);
    for (const x of r.grupos) {
      recordarAlerta(x.id, x.nombre, x.alerta);
      const a = x.alerta;
      if (a && !a.mia && !a.calma && !a.prueba && r.ahora - a.creado < ALERTA_SEG && !vistas.has(a.id)) {
        recibirSirena({ id: a.id, grupo_id: x.id, grupo: x.nombre, alias: a.alias, prueba: false, solo_tu: false, creado: a.creado }, { tarde: r.ahora - a.creado });
      }
    }
    if (g.lista.length) conectarVivo(); else cerrarVivo();
    pintarFranja();
  }

  function recordarAlerta(id, nombre, a) {
    if (a && !a.mia && !a.calma && !a.prueba && ahora() - a.creado < ALERTA_SEG) g.alertas[id] = { ...a, grupo_id: id, grupo: nombre };
    else delete g.alertas[id];
  }

  function recibirSirena(d, { tarde = 0 } = {}) {
    if (vistas.has(d.id)) return;
    marcarVista(d.id);
    if (!d.prueba) recordarAlerta(d.grupo_id, d.grupo, { id: d.id, alias: d.alias, prueba: false, creado: d.creado, calma: null, mia: false });
    const titulo = d.prueba ? `PRUEBA · Sirena de ${d.grupo}` : `Alerta en ${d.grupo}`;
    const cuerpo = d.prueba ? `Es solo una prueba de ${d.alias}. No hay que hacer nada.` : `Pide ayuda ${d.alias}. Llama al 133 primero. No salgas a enfrentar a nadie.`;
    s.notificar(titulo, cuerpo);
    navigator.vibrate?.(d.prueba ? 120 : [500, 200, 500, 200, 500]);
    const velo = $('#velo');
    const hojaAjena = velo && !velo.classList.contains('oculto') && !$('#hoja .g-alerta');
    if (hojaAjena) tostada(`${titulo}: ${cuerpo}`);
    else mostrarAlerta(d, tarde);
    pintarFranja();
    if (g.actualId === d.grupo_id) refrescar(d.grupo_id);
  }

  function mostrarAlerta(d, tarde) {
    const cuando = tarde ? hace(tarde) : 'recién';
    const llamar = s.llamadaHtml('133', 'destacada').replace('<a ', '<a data-primero ');
    s.abrirHoja(`<div class="g-alerta${d.prueba ? ' es-prueba' : ''}" data-sirena="${d.id}">
        <header><h2 id="hoja-titulo">${d.prueba ? `Prueba de sirena en ${esc(d.grupo)}` : `Alerta en ${esc(d.grupo)}`}</h2>
          <button class="btn icono" type="button" data-cerrar aria-label="Cerrar">${ic('i-x')}</button></header>
        ${d.prueba ? '<p class="g-sello grande">Prueba</p>' : ''}
        <div class="g-alerta-quien"><span class="g-disco-alarma">${ic('i-sirena')}</span>
          <p><b class="g-pide">${d.prueba ? `Prueba de ${esc(d.alias)}` : `Pide ayuda ${esc(d.alias)}`}</b><span class="suave num">${hora(d.creado)} · ${cuando}</span></p></div>
        ${d.prueba
          ? `<p>${esc(d.alias)} la activó para probar que funciona. <b>No hay que hacer nada.</b></p>
             <p class="suave">Si fuera real, aquí verías primero el botón para llamar al 133.</p>
             <div class="acciones"><button class="btn primario grande" type="button" data-cerrar data-primero>Entendido, me llegó</button></div>`
          : `<div class="llamadas">${llamar}</div>
             <p class="g-no-salgas">${ic('i-alto')}<span><b>No salgas a enfrentar a nadie.</b> Mira desde un lugar seguro. Si hay peligro, llama al 133 y di la dirección del pasaje.</span></p>
             <div class="acciones"><a class="btn" href="#grupos/${d.grupo_id}" data-cerrar>Ver el grupo</a><button class="btn" type="button" data-cerrar>Entendido</button></div>`}
      </div>`);
  }

  function recibirCalma(d) {
    delete g.alertas[d.grupo_id];
    pintarFranja();
    tostada(`${d.alias} avisó que ya está bien (${d.grupo}).`);
    s.notificar(`Ya pasó · ${d.grupo}`, `${d.alias} avisó que ya está bien.`);
    const hoja = $(`#hoja .g-alerta[data-sirena="${d.sirena}"]`);
    if (hoja) {
      hoja.innerHTML = `<header><h2 id="hoja-titulo">Ya pasó en ${esc(d.grupo)}</h2>
          <button class="btn icono" type="button" data-cerrar aria-label="Cerrar">${ic('i-x')}</button></header>
        <p class="g-aviso-calma">${ic('i-resuelto')}<span><b>${esc(d.alias)} avisó que ya está bien.</b></span></p>
        <div><button class="btn primario" type="button" data-cerrar>Cerrar</button></div>`;
      hoja.querySelector('[data-cerrar]')?.focus();
    }
    if (g.actualId === d.grupo_id) refrescar(d.grupo_id);
  }

  function recibirAnuncio(d) {
    tostada(`Nuevo anuncio en el diario mural de ${d.grupo}.`);
    if (!s.estado.ajustes?.soloUrgentes) s.notificar(`Diario mural · ${d.grupo}`, String(d.anuncio?.texto || '').slice(0, 140));
    if (g.actualId === d.grupo_id) refrescar(d.grupo_id);
  }

  // Vuelve a pedir el grupo abierto sin pisar lo que se está escribiendo ni la sirena.
  let relojRefresco = 0;
  function refrescar(id, { completo = false } = {}) {
    if (g.actualId !== id || !String(s.estado.vista).startsWith('grupos/')) return;
    clearTimeout(relojRefresco);
    relojRefresco = setTimeout(async () => {
      let r;
      try { r = await api(`/grupos/${id}`, { auth: true }); } catch (e) { if (e.estado === 404) vistaGrupo($('#vista'), id); return; }
      if (g.actualId !== id || !$('#g-grupo')) return;
      const antes = g.actual;
      g.actual = r;
      recordarAlerta(id, r.nombre, r.alerta);
      const caja = $('#g-grupo');
      const cambioForma = completo || !antes || String(antes.yo.puede) !== String(r.yo.puede) || (caja.dataset.solo === '1') !== (r.miembros.length === 1);
      if (cambioForma) pintarGrupo();
      else pintarPartes({ sirena: g.sirena === 'listo' && !presion });
    }, 250);
  }

  // Franja arriba del mapa o del barrio mientras haya una alerta de un grupo.
  function pintarFranja() {
    $('#g-franja')?.remove();
    const vistaActual = String(s.estado.vista || '');
    if (!['mapa', 'barrio', 'cuadra', 'comunidad'].includes(vistaActual)) return;
    const vivas = Object.values(g.alertas).filter((a) => ahora() - a.creado < ALERTA_SEG);
    if (!vivas.length) return;
    const a = vivas.sort((x, y) => y.creado - x.creado)[0];
    const enMapa = vistaActual === 'mapa' && $('#casa');
    (enMapa || $('#vista'))?.insertAdjacentHTML('afterbegin', `<a class="g-franja${enMapa ? ' en-mapa' : ''}" id="g-franja" href="#grupos/${a.grupo_id}" role="alert">
        <span class="g-disco-alarma">${ic('i-sirena')}</span>
        <span><b>Alerta en ${esc(a.grupo)}</b><span>Pide ayuda ${esc(a.alias)} · ${hace(ahora() - a.creado)}. No salgas a enfrentar a nadie.</span></span>
        ${ic('i-sigue')}</a>`);
  }
  if (typeof s.oir === 'function') s.oir('vista', () => setTimeout(pintarFranja, 0));

  // ---------- arranque ----------
  setTimeout(() => {
    if (!conToken()) return;
    if (g.lista.length) conectarVivo();
    ponerseAlDia();
  }, 0);
  window.addEventListener('online', () => { if (!fuente) { intento = 0; conectarVivo(); } });
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'visible' && !fuente && g.lista.length) { intento = 0; conectarVivo(); }
  });
});
