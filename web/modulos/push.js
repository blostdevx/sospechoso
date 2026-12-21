// SOSpechoso — módulo push: alertas con la app cerrada. AGPL-3.0-or-later.
//
// Web Push estándar (RFC 8030) con contenido cifrado (RFC 8291) y servidor
// identificado con VAPID (RFC 8292): funciona con el servicio de push que traiga
// el navegador, sin una cuenta de Google. El servidor solo guarda tus zonas
// redondeadas a ~100 m, y las borra al apagar esto o al borrar tus datos.
// El perfil, las líneas y el horario tranquilo son los mismos de «Alertas»
// (módulo mapa): aquí no se duplican, se leen.
(window.SOSP_MODULOS = window.SOSP_MODULOS || []).push(function (s) {
  'use strict';
  const { $, esc, ic, guardado } = s;

  const VISTA = 'app-cerrada';
  const LINEAS = ['delito', 'emergencia', 'convivencia', 'mascotas', 'barrio'];
  const PERFILES = { tranquilo: ['Tranquilo', 'solo urgencias'], normal: ['Normal', 'urgencias y hasta 3 avisos al día'], alerta: ['Alerta', 'todo lo nuevo'] };
  const REFRESCO = 7 * 864e5; // vuelve a confirmar la suscripción cada 7 días (el servidor olvida a los 90)

  // Ícono propio: teléfono con señal (llega aunque la app esté cerrada).
  const defs = document.querySelector('svg.oculto defs');
  if (defs && !document.getElementById('i-push')) {
    defs.insertAdjacentHTML('beforeend', '<symbol id="i-push" viewBox="0 0 24 24"><rect x="4" y="3" width="10.5" height="18" rx="2.2"/><path d="M8 17.5h2.5"/><path d="M17.5 9a3.6 3.6 0 0 1 0 6M20 6.5a7.4 7.4 0 0 1 0 11"/></symbol>');
  }

  // ---------- estado local ----------
  const p = Object.assign({ activo: false, firma: '', t: 0, borrarPendiente: false }, guardado.leer('push', {}));
  const guardar = () => guardado.escribir('push', p);
  let ocupado = false;
  let mensaje = '';
  let servidorDice = null; // null: no consultado; true: tiene tu suscripción; false: no

  function soporte() {
    if (s.enTauri) return 'apk';
    const ios = /iPhone|iPad|iPod/.test(navigator.userAgent) || (navigator.platform === 'MacIntel' && navigator.maxTouchPoints > 1);
    const instalada = matchMedia('(display-mode: standalone)').matches || navigator.standalone === true;
    if (!window.isSecureContext || !('serviceWorker' in navigator)) return 'no';
    if (!('PushManager' in window) || !('Notification' in window)) return ios && !instalada ? 'ios' : 'no';
    return 'si';
  }
  const permiso = () => ('Notification' in window ? Notification.permission : 'denied');

  // Lo que ya eligió en «Alertas» (módulo mapa), con los mismos valores por defecto.
  function alertas() {
    return Object.assign(
      { perfil: s.estado.ajustes.soloUrgentes ? 'tranquilo' : 'normal', silencio: true, desde: '23:00', hasta: '07:00', lineas: LINEAS.slice() },
      guardado.leer('alertas', {}),
    );
  }

  // Tú (si hay GPS) y Mis lugares: hasta 6 zonas, redondeadas aquí y en el servidor.
  function zonas() {
    const lista = [];
    const pos = s.estado.posicion;
    if (pos && pos.fuente === 'gps') lista.push({ nombre: null, lat: pos.lat, lon: pos.lon, radio: s.estado.ajustes.radio || 1500 });
    for (const l of guardado.leer('lugares', []) || []) {
      if (l && Number.isFinite(l.lat) && Number.isFinite(l.lon)) lista.push({ nombre: String(l.nombre || 'Lugar'), lat: l.lat, lon: l.lon, radio: Number(l.radio) || 1500 });
    }
    return lista.slice(0, 6).map((z) => ({ ...z, lat: Number(z.lat.toFixed(3)), lon: Number(z.lon.toFixed(3)), radio: Math.round(Math.min(5000, Math.max(100, z.radio))) }));
  }

  function zonaHoraria() {
    try { return Intl.DateTimeFormat().resolvedOptions().timeZone || 'America/Santiago'; } catch { return 'America/Santiago'; }
  }

  function preferencias() {
    const a = alertas();
    return {
      zonas: zonas().map(({ lat, lon, radio }) => ({ lat, lon, radio })),
      perfil: PERFILES[a.perfil] ? a.perfil : 'normal',
      silencio: a.silencio && a.desde !== a.hasta ? { desde: a.desde, hasta: a.hasta } : null,
      lineas: (a.lineas || LINEAS).filter((l) => LINEAS.includes(l)),
      zona_horaria: zonaHoraria(),
    };
  }

  // ---------- nombres de las zonas para el service worker (solo en este teléfono) ----------
  function idb(modo, fn) {
    return new Promise((ok, mal) => {
      const r = indexedDB.open('sosp-push', 1);
      r.onupgradeneeded = () => r.result.createObjectStore('kv');
      r.onerror = () => mal(r.error);
      r.onsuccess = () => {
        const db = r.result;
        const tx = db.transaction('kv', modo);
        const req = fn(tx.objectStore('kv'));
        tx.oncomplete = () => { db.close(); ok(req && req.result); };
        tx.onerror = tx.onabort = () => { db.close(); mal(tx.error); };
      };
    });
  }
  const guardarNombres = (nombres) => idb('readwrite', (st) => st.put(nombres, 'zonas')).catch(() => {});
  const borrarNombres = () => idb('readwrite', (st) => st.delete('zonas')).catch(() => {});

  // ---------- suscripción ----------
  function bytes(b64) {
    const t = b64.replace(/-/g, '+').replace(/_/g, '/');
    const bin = atob(t + '='.repeat((4 - (t.length % 4)) % 4));
    return Uint8Array.from(bin, (c) => c.charCodeAt(0));
  }
  const iguales = (a, b) => a && b && a.byteLength === b.byteLength && new Uint8Array(a).every((x, i) => x === b[i]);

  async function registro() {
    const espera = new Promise((_, mal) => setTimeout(() => mal(new Error('sin service worker')), 8000));
    return Promise.race([navigator.serviceWorker.ready, espera]);
  }

  async function suscripcionNavegador({ crear }) {
    const reg = await registro();
    const { clave } = await s.api('/push/clave');
    const k = bytes(clave);
    let sub = await reg.pushManager.getSubscription();
    if (sub && !iguales(sub.options?.applicationServerKey, k)) { await sub.unsubscribe().catch(() => {}); sub = null; }
    if (!sub && crear) sub = await reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: k });
    return sub;
  }

  async function enviar(sub, { forzar = false } = {}) {
    const pref = preferencias();
    if (!pref.zonas.length) throw Object.assign(new Error('sin zonas'), { sinZonas: true });
    const firma = JSON.stringify([sub.endpoint, pref]);
    if (!forzar && firma === p.firma && Date.now() - p.t < REFRESCO) return false;
    await s.api('/push/suscripciones', { metodo: 'POST', cuerpo: { ...sub.toJSON(), ...pref }, auth: true });
    p.firma = firma;
    p.t = Date.now();
    guardar();
    servidorDice = true;
    await guardarNombres(zonas().map((z) => z.nombre));
    return true;
  }

  async function activar() {
    const sop = soporte();
    if (sop !== 'si') return;
    if (!zonas().length) { mensaje = 'Primero activa tu ubicación o agrega un lugar: así sabemos dónde avisarte.'; return; }
    let per = permiso();
    if (per === 'default') per = await Notification.requestPermission();
    if (per !== 'granted') { mensaje = per === 'denied' ? '' : 'Sin permiso para notificar, no podemos avisarte con la app cerrada.'; return; }
    let sub;
    try {
      sub = await suscripcionNavegador({ crear: true });
    } catch (e) {
      mensaje = e?.sinRed || e?.estado ? textoError(e) : 'Este navegador no logró conectarse a su servicio de notificaciones. Prueba más tarde o con otro navegador.';
      return;
    }
    try {
      await enviar(sub, { forzar: true });
      p.activo = true;
      p.borrarPendiente = false;
      guardar();
      mensaje = '';
      s.tostada('Listo: te avisaremos aunque tengas la app cerrada.');
    } catch (e) {
      await sub.unsubscribe().catch(() => {});
      mensaje = textoError(e);
    }
  }

  async function desactivar() {
    p.activo = false;
    p.firma = '';
    p.borrarPendiente = true;
    guardar();
    await borrarNombres();
    try {
      const reg = await registro();
      await (await reg.pushManager.getSubscription())?.unsubscribe();
    } catch { /* ya no está */ }
    await borrarEnServidor();
    mensaje = p.borrarPendiente ? 'Apagadas en este teléfono. Sin señal no pudimos avisarle al servidor: lo haremos apenas vuelva la conexión.' : '';
    if (!p.borrarPendiente) s.tostada('Alertas con la app cerrada apagadas. Tus zonas se borraron del servidor.');
  }

  async function borrarEnServidor() {
    if (!p.borrarPendiente) return;
    try {
      if (guardado.leer('token', null)) await s.api('/push/suscripciones', { metodo: 'DELETE', auth: true });
      p.borrarPendiente = false;
      servidorDice = false;
      guardar();
    } catch (e) {
      if (e?.estado === 401 || e?.estado === 404) { p.borrarPendiente = false; guardar(); }
    }
  }

  function textoError(e) {
    if (e?.sinZonas) return 'Primero activa tu ubicación o agrega un lugar: así sabemos dónde avisarte.';
    if (e?.sinRed) return 'Sin conexión. Inténtalo cuando vuelva la señal.';
    return e?.message || 'No pudimos activar las alertas. Inténtalo de nuevo.';
  }

  // Al abrir la app y al volver a ella: mantiene al servidor al día con tus zonas.
  let reloj = 0;
  function sincronizarLuego(ms = 1500) {
    clearTimeout(reloj);
    reloj = setTimeout(sincronizar, ms);
  }
  async function sincronizar() {
    await borrarEnServidor();
    if (soporte() !== 'si') return;
    if (!p.activo) {
      // Tras «Borrar mis datos» quedan una suscripción huérfana y los nombres de tus zonas: se sueltan.
      await borrarNombres();
      try { const reg = await registro(); await (await reg.pushManager.getSubscription())?.unsubscribe(); } catch { /* nada */ }
      return;
    }
    if (permiso() !== 'granted') return;
    try {
      // Sin cambios y confirmada hace poco: no se toca la red.
      const actual = await (await registro()).pushManager.getSubscription();
      if (actual && JSON.stringify([actual.endpoint, preferencias()]) === p.firma && Date.now() - p.t < REFRESCO) return;
      const sub = await suscripcionNavegador({ crear: true });
      if (sub) await enviar(sub);
    } catch { /* lo reintentamos en la próxima vuelta */ }
  }

  // ---------- abrir el aviso de una notificación ----------
  const aviso = Number(new URLSearchParams(location.search).get('aviso')) || null;
  if (aviso) history.replaceState(null, '', location.pathname + (location.hash || '#mapa'));
  let avisosListos = false;
  const esperas = [];
  s.oir('avisos', () => {
    avisosListos = true;
    esperas.splice(0).forEach((f) => f());
    sincronizarLuego();
  });
  const esperarAvisos = () => (avisosListos ? Promise.resolve() : new Promise((ok) => { esperas.push(ok); setTimeout(ok, 5000); }));

  function metrosEntre(a, b) {
    const r = Math.PI / 180;
    const x = (b.lon - a.lon) * r * Math.cos(((a.lat + b.lat) / 2) * r);
    const y = (b.lat - a.lat) * r;
    return Math.round(Math.hypot(x, y) * 6371000);
  }
  async function abrirAviso(id) {
    if (s.vistas.mapa && s.estado.vista !== 'mapa') s.ir('mapa');
    if (!id) return;
    await esperarAvisos();
    if (!s.estado.avisos.some((a) => a.id === id)) {
      // Puede ser de uno de tus lugares, lejos de donde estás ahora.
      try {
        const a = await s.api('/incidentes/' + id);
        const pos = s.estado.posicion;
        if (pos) a.distancia_m = metrosEntre(pos, a);
        s.estado.avisos.push(a);
        s.repintar?.();
      } catch {
        s.tostada('Ese aviso ya no está disponible.');
        return;
      }
    }
    s.abrirAviso(id);
  }
  if ('serviceWorker' in navigator) {
    navigator.serviceWorker.addEventListener('message', (e) => {
      if (e.data?.tipo === 'sosp-abrir') {
        if (e.data.vista && !e.data.id) s.ir(e.data.vista);
        else abrirAviso(Number(e.data.id) || null);
      }
    });
  }

  // ---------- vista ----------
  function estadoActual() {
    const sop = soporte();
    if (sop !== 'si') return sop;
    if (permiso() === 'denied') return 'bloqueado';
    if (p.activo && permiso() === 'granted') return servidorDice === false ? 'reconectando' : 'activo';
    return 'apagado';
  }
  const TEXTOS = {
    apk: ['Llega pronto', 'En la app de Android llegarán con UnifiedPush: sin Google y cifradas.'],
    no: ['No disponible', 'Este navegador no permite alertas con la app cerrada.'],
    ios: ['Falta un paso', 'En iPhone, primero agrega SOSpechoso a tu pantalla de inicio.'],
    bloqueado: ['Bloqueadas', 'El navegador bloqueó las notificaciones de SOSpechoso.'],
    activo: ['Activadas', 'Te llegan aunque cierres la app.'],
    reconectando: ['Activadas', 'Reconectando con el servidor…'],
    apagado: ['Apagadas', 'Solo te avisamos con la app abierta.'],
  };

  (s.entradas ||= []).push({
    donde: 'yo', id: VISTA, titulo: 'Avisos con la app cerrada', icono: 'i-push', href: '#' + VISTA, orden: 22,
    get texto() {
      const e = estadoActual();
      if (e === 'activo') {
        const n = zonas().length;
        return 'Activadas · ' + PERFILES[alertas().perfil]?.[0] + ', en ' + s.plural(n, 'zona', 'zonas');
      }
      return TEXTOS[e][1];
    },
  });

  const distanciaTxt = (m) => (m < 1000 ? m.toLocaleString('es-CL') + ' m' : (m / 1000).toLocaleString('es-CL', { maximumFractionDigits: 1 }) + ' km');

  function zonasHtml() {
    const z = zonas();
    const pos = s.estado.posicion;
    const sinGps = !(pos && pos.fuente === 'gps');
    if (!z.length) {
      return '<div class="franja-aviso">' + ic('i-pin') + '<div class="seccion"><b>Aún no sabemos dónde avisarte</b>' +
        '<p class="suave">Activa tu ubicación o agrega tu casa, el trabajo o el colegio en Mis lugares.</p>' +
        '<div class="push-botones"><button class="btn" type="button" data-accion="ubicarme">' + ic('i-mira') + 'Usar mi ubicación</button>' +
        '<a class="btn" href="#lugares">' + ic('i-pin') + 'Mis lugares</a></div></div></div>';
    }
    return '<ol class="push-zonas">' + z.map((x) =>
      '<li class="' + (x.nombre == null ? 'tu' : '') + '"><span class="push-estacion" aria-hidden="true"></span><span><b>' + esc(x.nombre ?? 'Tú') + '</b>' +
      '<span class="suave chico num">' + (x.nombre == null ? 'Donde estás, ' : '') + distanciaTxt(x.radio) + ' a la redonda</span></span></li>').join('') + '</ol>' +
      (sinGps ? '<p class="suave chico">Sin tu ubicación, solo usamos tus lugares.</p>' : '') +
      '<div class="push-botones"><a class="btn" href="#lugares">' + ic('i-pin') + 'Editar mis lugares</a></div>';
  }

  function cuantoHtml() {
    const a = alertas();
    const [nombre, que] = PERFILES[a.perfil] || PERFILES.normal;
    const lineas = (a.lineas || LINEAS).filter((l) => LINEAS.includes(l));
    return '<p><b>' + nombre + ':</b> ' + que + (a.perfil !== 'tranquilo' && lineas.length < LINEAS.length ? ', de ' + s.plural(lineas.length, 'línea', 'líneas') : '') + '.' +
      (a.silencio && a.desde !== a.hasta ? ' De ' + esc(a.desde) + ' a ' + esc(a.hasta) + ' solo te despiertan las urgencias.' : '') + '</p>' +
      '<div class="push-botones"><a class="btn" href="#alertas">' + ic('i-campana') + 'Cambiar en Alertas</a></div>';
  }

  function cajaHtml() {
    const e = estadoActual();
    const [rotulo, detalle] = TEXTOS[e];
    const marcado = e === 'activo' || e === 'reconectando';
    const posible = e === 'activo' || e === 'reconectando' || e === 'apagado';
    let ayuda = '';
    if (e === 'apk') ayuda = '<p class="franja-aviso">' + ic('i-info') + '<span>En la app de Android, las alertas con la app cerrada llegan pronto con UnifiedPush, una alternativa abierta a las notificaciones de Google: eliges una app distribuidora, como ntfy, y el aviso llega cifrado. Mientras tanto, te avisamos con la app abierta.</span></p>';
    if (e === 'no') ayuda = '<p class="franja-aviso">' + ic('i-info') + '<span>Prueba con Firefox, Chrome o Edge actualizados. Con la app abierta te avisamos igual.</span></p>';
    if (e === 'ios') ayuda = '<p class="franja-aviso">' + ic('i-info') + '<span>Toca Compartir y luego «Agregar a inicio». Abre SOSpechoso desde ese ícono y vuelve aquí para activarlas.</span></p>';
    if (e === 'bloqueado') ayuda = '<p class="franja-aviso">' + ic('i-info') + '<span>Para activarlas, permite las notificaciones de este sitio en los ajustes del navegador (el ícono junto a la dirección) y vuelve aquí.</span></p>';
    return '<div id="push-caja" class="push-caja"' + (ocupado ? ' aria-busy="true"' : '') + '>' +
      '<p class="push-estado e-' + e + '" role="status"><i aria-hidden="true"></i><b>' + rotulo + '</b><span class="suave">' + esc(ocupado ? (p.activo ? 'Apagando…' : 'Activando…') : detalle) + '</span></p>' +
      (posible ? '<label class="ajuste"><span><b>Avisarme con la app cerrada</b><span class="suave chico">Llegan como notificación del teléfono.</span></span>' +
        '<input type="checkbox" role="switch" class="interruptor" id="push-activar"' + (marcado ? ' checked' : '') + (ocupado ? ' disabled' : '') + '></label>' : '') +
      ayuda +
      (mensaje ? '<p class="error-campo" role="alert">' + esc(mensaje) + '</p>' : '') +
      '<p class="nota-privacidad">' + ic('i-escudo') + '<span>Para avisarte con la app cerrada, el servidor necesita saber tus zonas aproximadas (unos 100 m). Se borran al apagar esta opción o al borrar tus datos.</span></p>' +
      (marcado && e === 'activo' ? '<div class="push-botones"><button class="btn" type="button" data-accion="push-prueba">' + ic('i-push') + 'Enviar una alerta de prueba</button></div><p class="suave chico" id="push-prueba-estado" role="status"></p>' : '') +
      '</div>';
  }

  function pintar() {
    const caja = $('#push-caja');
    if (caja) caja.outerHTML = cajaHtml();
  }

  s.vistas[VISTA] = (v) => {
    v.innerHTML = '<div><a class="enlace volver" href="#yo">' + ic('i-vuelve') + 'Volver a Yo</a></div>' +
      '<section class="seccion" aria-labelledby="t-cerrada"><h2 id="t-cerrada">Alertas con la app cerrada</h2>' +
      '<p class="suave">Si pasa algo cerca de ti o de tus lugares, te llega una notificación aunque no tengas SOSpechoso abierta. El aviso viaja cifrado y nunca con la ubicación exacta.</p>' +
      cajaHtml() + '</section>' +
      '<section class="seccion" aria-labelledby="t-push-donde"><h3 id="t-push-donde">Dónde te avisamos</h3>' + zonasHtml() + '</section>' +
      '<section class="seccion" aria-labelledby="t-push-cuanto"><h3 id="t-push-cuanto">Cuánto te avisamos</h3>' + cuantoHtml() + '</section>';
    // El estado real: ¿el servidor todavía tiene tu suscripción?
    if (p.activo && soporte() === 'si' && guardado.leer('token', null)) {
      s.api('/push/suscripciones', { auth: true })
        .then(() => { servidorDice = true; })
        .catch((e) => { if (e?.estado === 404) { servidorDice = false; p.firma = ''; sincronizar().then(pintar); } })
        .finally(() => { if (s.estado.vista === VISTA) pintar(); });
    }
  };

  document.addEventListener('change', async (e) => {
    if (e.target.id !== 'push-activar' || ocupado) return;
    const quiere = e.target.checked;
    ocupado = true;
    mensaje = '';
    pintar();
    try { await (quiere ? activar() : desactivar()); } finally {
      ocupado = false;
      pintar();
      $('#push-activar')?.focus();
    }
  });

  s.acciones['push-prueba'] = async (t) => {
    const salida = $('#push-prueba-estado');
    t.disabled = true;
    t.classList.add('cargando');
    try {
      await s.api('/push/prueba', { metodo: 'POST', auth: true });
      if (salida) salida.textContent = 'Enviada. Debería llegarte en unos segundos; si no, revisa que el teléfono no esté en modo No molestar.';
    } catch (e) {
      if (salida) salida.textContent = e?.estado === 410 ? 'Tu navegador ya no acepta estas alertas. Apágalas y vuelve a activarlas.' : textoError(e);
    } finally {
      t.disabled = false;
      t.classList.remove('cargando');
    }
  };

  // Mantenerse al día: al cambiar de vista (tus lugares o tu perfil pudieron cambiar),
  // al volver a la app y al recuperar la señal.
  s.oir('vista', () => sincronizarLuego());
  document.addEventListener('visibilitychange', () => { if (document.visibilityState === 'visible') sincronizarLuego(); });
  window.addEventListener('online', () => sincronizarLuego(500));
  sincronizarLuego(2500);
  if (aviso) abrirAviso(aviso);
});
