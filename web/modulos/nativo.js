// Módulo nativo: lo que solo hace la app de Android (Tauri). AGPL-3.0-or-later.
//
// - Accesos rápidos: el widget, el mosaico de Ajustes rápidos y los atajos del
//   ícono abren la app con una acción (sos, avisar, llegue). Los enlaces #sos,
//   #avisar y #llegue hacen lo mismo, también en el navegador.
// - Dictado por voz en el paso 2 de Avisar (solo en la app).
// - Alertas con la app cerrada por UnifiedPush, sin servicios de Google.
// Los márgenes de las barras del sistema y del teclado los resuelve Android
// (MainActivity.kt), así que aquí no hace falta CSS para eso.
(window.SOSP_MODULOS = window.SOSP_MODULOS || []).push(function (s) {
  'use strict';
  const { $, esc, ic, api, guardado, invocar, enTauri, tostada, abrirHoja } = s;

  const mensajeDe = (e, si) => (e && typeof e.message === 'string' && e.message) || (typeof e === 'string' && e) || si;

  // ---------- accesos rápidos ----------
  const ACCIONES = { sos: abrirSos, avisar: abrirAvisar, llegue: abrirLlegue };
  function abrirSos() { const b = $('#boton-sos'); if (b) b.click(); }
  function abrirAvisar() { s.ir('avisar'); }
  function abrirLlegue() { if (s.acciones['viaje-abrir']) s.acciones['viaje-abrir'](); else s.ir('yo'); }
  // Después de que app.js atienda el cambio de dirección (cierra la hoja y pinta).
  const hacer = (accion) => { if (Object.prototype.hasOwnProperty.call(ACCIONES, accion)) setTimeout(ACCIONES[accion], 0); };

  // #avisar ya es una vista; #sos y #llegue abren su hoja sobre la vista actual.
  function enlace() {
    const accion = location.hash.slice(1);
    if (accion !== 'sos' && accion !== 'llegue') return null;
    history.replaceState(null, '', '#' + (s.estado.vista || 'mapa'));
    return accion;
  }
  const alInicio = enlace();
  window.addEventListener('hashchange', () => { const a = enlace(); if (a) hacer(a); });

  async function accionNativa() {
    try {
      const r = await invocar('plugin:nativo|accion_pendiente');
      if (r && r.accion) hacer(r.accion);
    } catch { /* en escritorio no hay plugin nativo */ }
  }

  let primera = true;
  s.oir('vista', () => {
    if (!primera) return;
    primera = false;
    if (alInicio) hacer(alInicio);
    if (enTauri) { accionNativa(); sincronizarPush(); }
  });

  if (!enTauri) return;
  document.documentElement.classList.add('nativo');

  window.addEventListener('sosp-nativo', (e) => {
    if (e.detail === 'accion') accionNativa();
    else if (e.detail === 'push') sincronizarPush().then(() => { if ($('#nativo-alertas')) abrirAlertas(); });
  });
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'visible') { accionNativa(); sincronizarPush(); }
  });

  // ---------- íconos propios (se suman al sprite) ----------
  const ICONOS =
    '<symbol id="i-micro" viewBox="0 0 24 24"><rect x="9" y="3" width="6" height="11" rx="3"/><path d="M5.5 11a6.5 6.5 0 0 0 13 0M12 17.5V21M8.5 21h7"/></symbol>' +
    '<symbol id="i-campana" viewBox="0 0 24 24"><path d="M6 16.5V11a6 6 0 0 1 12 0v5.5l1.5 2h-15z"/><path d="M10 21a2.2 2.2 0 0 0 4 0"/></symbol>';
  if (!document.getElementById('i-micro')) {
    document.body.insertAdjacentHTML('beforeend', '<svg xmlns="http://www.w3.org/2000/svg" class="oculto" aria-hidden="true"><defs>' + ICONOS + '</defs></svg>');
  }

  // ---------- dictado en el paso 2 de Avisar ----------
  function ponerMicrofono() {
    const texto = document.getElementById('texto');
    if (!texto || document.getElementById('nativo-dictar')) return;
    const boton = '<button class="btn" id="nativo-dictar" type="button" data-accion="nativo-dictar" aria-pressed="false">' +
      ic('i-micro') + '<span>Dictar</span></button>';
    const ordenar = texto.closest('form, section, .vista')?.querySelector('[data-accion="ordenar"]');
    if (ordenar) ordenar.insertAdjacentHTML('beforebegin', boton);
    else texto.insertAdjacentHTML('afterend', '<div class="acciones">' + boton + '</div>');
  }
  new MutationObserver(ponerMicrofono).observe($('#vista'), { childList: true, subtree: true });

  let escuchando = false;
  function marcar(activo) {
    const b = document.getElementById('nativo-dictar');
    if (!b) return;
    b.setAttribute('aria-pressed', String(activo));
    b.querySelector('span').textContent = activo ? 'Escuchando… toca para terminar' : 'Dictar';
  }
  function agregarTexto(dicho) {
    const t = document.getElementById('texto');
    if (!t || !dicho) return;
    const max = Number(t.getAttribute('maxlength')) || 500;
    const base = t.value.replace(/\s+$/, '');
    const frase = !base || /[.!?¡¿]$/.test(base) ? dicho.charAt(0).toUpperCase() + dicho.slice(1) : dicho;
    const junto = (base ? base + ' ' : '') + frase;
    t.value = junto.slice(0, max);
    // app.js escucha 'input' para guardar el borrador y mover el contador.
    t.dispatchEvent(new Event('input', { bubbles: true }));
    t.focus();
    if (junto.length > max) tostada('Llegaste al máximo de ' + max + ' caracteres.');
  }
  async function dictar() {
    if (escuchando) { invocar('plugin:nativo|parar_dictado').catch(() => {}); return; }
    escuchando = true;
    marcar(true);
    try {
      const r = await invocar('plugin:nativo|dictar', { idioma: 'es-CL' });
      agregarTexto(r && r.texto);
      if (r && !r.enDispositivo && !guardado.leer('dictadoAvisado', false)) {
        guardado.escribir('dictadoAvisado', true);
        tostada('Lo transcribió el servicio de voz de tu teléfono, que puede usar internet.');
      }
    } catch (e) {
      tostada(mensajeDe(e, 'No se pudo dictar. Escribe el aviso.'));
    } finally {
      escuchando = false;
      marcar(false);
    }
  }

  // ---------- alertas con la app cerrada (UnifiedPush) ----------
  // Contrato con el servidor (ver app/README.md). Si web/modulos/push.js
  // publica s.push = { clave(), guardar(sub), borrar(endpoint) }, se usa eso.
  const servidor = {
    clave: () => (s.push && s.push.clave ? s.push.clave() : api('/push/clave').then((r) => r && r.clave)),
    guardar: (sub) => (s.push && s.push.guardar ? s.push.guardar(sub) : api('/push/suscripciones', { metodo: 'POST', cuerpo: sub, auth: true })),
    borrar: (endpoint) => (s.push && s.push.borrar ? s.push.borrar(endpoint) : api('/push/suscripciones', { metodo: 'DELETE', cuerpo: { endpoint }, auth: true })),
  };
  let ultimo = null;
  let sinServidor = false;

  async function sincronizarPush() {
    let e;
    try { e = await invocar('plugin:nativo|push_estado'); } catch { return null; }
    ultimo = e;
    const enviado = guardado.leer('pushEnviado', null);
    try {
      if (e.activo && e.endpoint && e.p256dh && e.auth && e.endpoint !== enviado) {
        await servidor.guardar({ endpoint: e.endpoint, keys: { p256dh: e.p256dh, auth: e.auth }, origen: 'unifiedpush' });
        if (enviado) servidor.borrar(enviado).catch(() => {});
        guardado.escribir('pushEnviado', e.endpoint);
      } else if (!e.activo && enviado) {
        await servidor.borrar(enviado);
        guardado.escribir('pushEnviado', null);
      }
      sinServidor = false;
    } catch (err) {
      // Sin red se reintenta al volver a la app; un 404 es un servidor sin este módulo.
      sinServidor = err && err.estado === 404;
    }
    return e;
  }

  function estadoHtml(e) {
    const enviado = guardado.leer('pushEnviado', null);
    const nombre = esc(e.elegidaNombre || 'la distribuidora');
    if (e.activo && !e.endpoint && !(e.distribuidoras || []).length) {
      return '<p class="franja-aviso">' + ic('i-info') + '<span>La app distribuidora que usabas ya no está. Instala otra para volver a recibir alertas.</span></p>';
    }
    if (e.activo && !e.endpoint && e.fallo) {
      return '<p class="franja-aviso">' + ic('i-info') + '<span>' + nombre + ' no pudo registrar SOSpechoso. Revisa que tenga conexión y prueba de nuevo.</span></p>' +
        '<div class="acciones"><button class="btn primario" type="button" data-accion="nativo-push-activar"' + (e.elegida ? ' data-dato="' + esc(e.elegida) + '"' : '') + '>Probar de nuevo</button></div>';
    }
    if (e.activo && e.endpoint && e.endpoint === enviado) {
      return '<p class="nativo-estado">' + ic('i-check') + '<span><b>Activadas</b> con ' + nombre + '. Te llegan las urgencias aunque cierres SOSpechoso.</span></p>';
    }
    if (e.activo && e.endpoint) {
      return '<p class="franja-aviso">' + ic('i-sinred') + '<span>' + (sinServidor
        ? 'Este servidor todavía no envía alertas con la app cerrada.'
        : 'Falta avisarle al servidor. Lo intentamos de nuevo cuando vuelva la señal.') + '</span></p>';
    }
    if (e.activo) return '<p class="suave">Esperando a que ' + nombre + ' confirme…</p>';
    return '';
  }

  function sinDistribuidoraHtml() {
    return '<p>Para que te lleguen las urgencias con la app cerrada, sin depender de Google, hace falta una app distribuidora de UnifiedPush. La más usada es ntfy.</p>' +
      '<ol class="nativo-pasos"><li>Instala ntfy (está en F-Droid y en la tienda de apps).</li><li>Ábrela una vez.</li><li>Vuelve aquí y toca «Ya la instalé».</li></ol>' +
      '<div class="acciones apiladas"><button class="btn primario grande" type="button" data-accion="nativo-alertas">' + ic('i-check') + 'Ya la instalé</button>' +
      '<a class="enlace" href="https://unifiedpush.org/users/distributors/">Ver distribuidoras y cómo instalarlas</a></div>';
  }

  async function abrirAlertas() {
    const e = (await sincronizarPush()) || ultimo || { distribuidoras: [] };
    const hay = (e.distribuidoras || []).length > 0;
    let cuerpo = estadoHtml(e);
    if (e.activo) {
      cuerpo += '<div class="acciones"><button class="btn" type="button" data-accion="nativo-push-desactivar">Desactivar</button></div>';
    } else if (!hay) {
      cuerpo += sinDistribuidoraHtml();
    } else {
      cuerpo += '<p>Las alertas llegan cifradas: ni la distribuidora ni su servidor pueden leerlas.</p>';
      cuerpo += e.distribuidoras.length === 1
        ? '<button class="btn primario grande" type="button" data-accion="nativo-push-activar" data-dato="' + esc(e.distribuidoras[0].paquete) + '">' + ic('i-campana') + 'Activar con ' + esc(e.distribuidoras[0].nombre) + '</button>'
        : '<p class="suave">Elige con qué app recibirlas:</p><div class="acciones apiladas">' + e.distribuidoras.map((d) =>
          '<button class="btn grande" type="button" data-accion="nativo-push-activar" data-dato="' + esc(d.paquete) + '">' + ic('i-campana') + esc(d.nombre) + '</button>').join('') + '</div>';
    }
    abrirHoja('<header><h2 id="hoja-titulo" tabindex="-1" data-primero>Alertas con la app cerrada</h2>' +
      '<button class="btn icono" type="button" data-cerrar aria-label="Cerrar">' + ic('i-x') + '</button></header>' +
      '<section class="seccion" id="nativo-alertas">' + cuerpo + '</section>' +
      '<section class="seccion aparte"><h3>Cómo suenan</h3>' +
      '<p class="suave">Urgencias y Sirena del grupo suenan y vibran; Avisos del barrio es más suave. Android no deja que una app se salte el No molestar: si quieres que Urgencias suene igual, actívalo tú en sus ajustes.</p>' +
      '<div class="acciones"><button class="btn" type="button" data-accion="nativo-ajustes" data-dato="urgencias">Ajustes de Urgencias</button>' +
      '<button class="btn" type="button" data-accion="nativo-ajustes">Todas las notificaciones</button></div></section>');
  }

  async function activarPush(boton) {
    let vapid = null;
    try { vapid = await servidor.clave(); } catch { /* sin clave se registra igual */ }
    try {
      await invocar('plugin:nativo|push_activar', { vapid, distribuidora: (boton && boton.dataset.dato) || null });
      tostada('Listo. Cuando la distribuidora confirme, te llegarán las urgencias con la app cerrada.');
    } catch (e) {
      if (!e || e.code !== 'elegir') tostada(mensajeDe(e, 'No se pudo activar. Prueba de nuevo.'));
    }
    abrirAlertas();
  }

  async function desactivarPush() {
    try { await invocar('plugin:nativo|push_desactivar'); } catch { /* ya no estaba */ }
    await sincronizarPush();
    tostada('Listo. Ya no recibirás alertas con la app cerrada.');
    abrirAlertas();
  }

  function abrirAjustes(boton) {
    invocar('plugin:nativo|abrir_ajustes', { canal: (boton && boton.dataset.dato) || null })
      .catch((e) => tostada(mensajeDe(e, 'No se pudieron abrir los ajustes.')));
  }

  Object.assign(s.acciones, {
    'nativo-dictar': dictar,
    'nativo-alertas': abrirAlertas,
    'nativo-push-activar': activarPush,
    'nativo-push-desactivar': desactivarPush,
    'nativo-ajustes': abrirAjustes,
  });
  if (Array.isArray(s.entradas)) {
    s.entradas.push({ donde: 'yo', id: 'nativo-alertas', titulo: 'Alertas con la app cerrada', texto: 'Sin servicios de Google, con una app como ntfy.', icono: 'i-campana', accion: 'nativo-alertas', orden: 20 });
  }
});
