// Panel de moderación: avisos en revisión, apelaciones, cuentas oficiales y
// registro de decisiones. La clave vive solo en esta pestaña (sessionStorage).
(() => {
  'use strict';
  const $ = (s, r = document) => r.querySelector(s);
  const $$ = (s, r = document) => [...r.querySelectorAll(s)];
  const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
  const fmt = new Intl.DateTimeFormat('es-CL', { dateStyle: 'medium', timeStyle: 'short' });
  const fecha = (t) => (t ? fmt.format(new Date(t * 1000)) : 'sin dato');
  const agrupar = (c) => String(c).replace(/[^0-9a-z]/gi, '').replace(/(.{4})(?=.)/g, '$1-');
  const CLAVE = 'sosp-operador';
  const SIT = { en_revision: 'En revisión', retirado: 'Retirado', restaurado: 'Restaurado', denunciado: 'Denunciado, sigue visible' };
  const FAM = { delito: 'Delitos', emergencia: 'Emergencias', convivencia: 'Convivencia', mascotas: 'Mascotas', barrio: 'Barrio' };
  const ACCION = {
    retirar: 'Retiró un aviso', mantener: 'Mantuvo un retiro', restaurar: 'Restauró un aviso',
    oficial_codigo: 'Generó un código oficial', oficial_vinculada: 'Se vinculó una cuenta oficial',
    defensa_encendida: 'Encendió el modo ataque', defensa_apagada: 'Apagó el modo ataque',
    oficial_dejada: 'Una cuenta oficial se desvinculó', oficial_revocada: 'Revocó una cuenta oficial',
  };
  const FORMAS = {
    retirar: { lista: 'retiro', pregunta: '¿Por qué lo retiras?', boton: 'Confirmar retiro', hecho: 'Aviso retirado. Quien lo publicó verá el motivo y podrá apelar.' },
    restaurar: { lista: 'restauracion', pregunta: '¿Por qué lo restauras?', boton: 'Restaurar y volver a mostrar', hecho: 'Aviso restaurado: vuelve a verse en el mapa.' },
    acogida: { lista: 'restauracion', pregunta: '¿Por qué acoges la apelación?', boton: 'Acoger y volver a mostrar', hecho: 'Apelación acogida: el aviso vuelve a verse.' },
    rechazada: { lista: 'retiro', pregunta: '¿Por qué la rechazas?', boton: 'Rechazar y mantener retirado', hecho: 'Apelación rechazada. Quien lo publicó verá el motivo.' },
  };
  let clave = sessionStorage.getItem(CLAVE);
  let motivos = { retiro: [], restauracion: [] };
  let pestana = 'cola';

  async function api(ruta, { metodo = 'GET', cuerpo } = {}) {
    const h = { Authorization: 'Bearer ' + clave };
    if (cuerpo) h['Content-Type'] = 'application/json';
    let r;
    try {
      r = await fetch('/api/v1' + ruta, { method: metodo, headers: h, body: cuerpo ? JSON.stringify(cuerpo) : undefined, cache: 'no-store' });
    } catch {
      throw Object.assign(new Error('Sin conexión con el servidor.'), { estado: 0 });
    }
    const datos = r.status === 204 ? null : await r.json().catch(() => null);
    if (r.ok) return datos;
    const msj = { 401: 'La clave no es correcta.', 429: 'Demasiados intentos. Espera unos minutos antes de volver a probar.' }[r.status] || datos?.error || 'Error ' + r.status;
    throw Object.assign(new Error(msj), { estado: r.status });
  }

  const anunciar = (texto) => {
    const a = $('#op-anuncio');
    a.textContent = '';
    requestAnimationFrame(() => { a.textContent = texto; });
    clearTimeout(anunciar.reloj);
    anunciar.reloj = setTimeout(() => { a.textContent = ''; }, 7000);
  };
  const vacio = (t) => '<p class="op-vacio">' + esc(t) + '</p>';
  const nombreOficial = (o) => (typeof o === 'string' ? o : o?.nombre || '');

  function mostrarAcceso(msj) {
    clave = null;
    sessionStorage.removeItem(CLAVE);
    $('#op-panel').hidden = true;
    $('#op-acceso').hidden = false;
    $('#op-salir').hidden = true;
    const e = $('#op-acceso-error');
    e.textContent = msj || '';
    e.hidden = !msj;
    $('#op-clave').value = '';
    $('#op-clave').focus();
  }

  function contar(est) {
    for (const k of ['cola', 'apelaciones']) {
      const n = $('#op-n-' + k);
      n.textContent = est[k];
      n.hidden = !est[k];
    }
  }
  const recontar = () => api('/operador/estado').then(contar).catch(() => {});

  async function entrar() {
    const est = await api('/operador/estado');
    motivos = est.motivos;
    sessionStorage.setItem(CLAVE, clave);
    $('#op-acceso').hidden = true;
    $('#op-panel').hidden = false;
    $('#op-salir').hidden = false;
    contar(est);
    await abrir(pestana);
  }

  function casoHtml(a, ctx) {
    const den = a.denuncias || [];
    const d = a.decision;
    const id = 'op-c-' + ctx.tipo + '-' + ctx.id;
    const pendiente = ctx.tipo === 'decision' && (a.apelaciones || []).some((x) => !x.resultado);
    const botones = ctx.tipo === 'decision'
      ? '<button class="btn" type="button" data-abrir="retirar" data-id="' + ctx.id + '">Retirar…</button><button class="btn" type="button" data-abrir="restaurar" data-id="' + ctx.id + '">Restaurar…</button>'
      : '<button class="btn" type="button" data-abrir="acogida" data-id="' + ctx.id + '">Acoger…</button><button class="btn" type="button" data-abrir="rechazada" data-id="' + ctx.id + '">Rechazar…</button>';
    return `<article class="op-caso fam-${esc(a.familia)}" aria-labelledby="${id}">
      <header class="op-caso-cab"><h3 id="${id}">${esc(a.nombre)} <span class="op-id">aviso ${a.id}</span></h3>
        <span class="op-chip s-${esc(a.situacion)}">${SIT[a.situacion] || esc(a.situacion)}</span></header>
      <p class="op-linea suave">${esc(FAM[a.familia] || '')} · publicado ${fecha(a.creado)}${a.oficial ? ' · <b>Fuente oficial: ' + esc(nombreOficial(a.oficial)) + '</b>' : ''}</p>
      <blockquote class="op-texto">${esc(a.texto)}</blockquote>
      <dl class="op-datos">
        <div><dt>Denuncias</dt><dd>${a.total_denuncias}</dd></div>
        <div><dt>Última denuncia</dt><dd>${fecha(a.ultima_denuncia)}</dd></div>
        <div><dt>Vecinos que avisaron</dt><dd>${a.reporteros}</dd></div>
        <div><dt>Confirmaciones</dt><dd>${a.confirmaciones}</dd></div>
        <div><dt>Desmentidos</dt><dd>${a.desmentidos}</dd></div>
      </dl>
      ${den.length ? '<div><h4 class="op-sub">Por qué lo denunciaron</h4><ul class="op-denuncias">' + den.map((x) => '<li>' + esc(x.nombre) + ' <b>' + x.n + '</b></li>').join('') + '</ul></div>' : ''}
      ${d ? '<p class="op-previa"><b>Decisión anterior:</b> ' + esc(d.nombre) + ', ' + fecha(d.fecha) + (d.nota ? ' · Nota: «' + esc(d.nota) + '»' : '') + '</p>' : ''}
      ${pendiente ? '<p class="op-previa">Quien lo publicó apeló: respóndele en la pestaña Apelaciones.</p>' : ''}
      ${ctx.apelacion ? '<div class="op-cita"><h4 class="op-sub">Lo que dice quien lo publicó</h4><p>' + esc(ctx.apelacion.texto) + '</p><p class="suave chico">Apeló el ' + fecha(ctx.apelacion.creado) + '</p></div>' : ''}
      <div class="op-acciones">${botones}</div>
      <div class="op-form-caja"></div>
    </article>`;
  }

  function formHtml(tipo, id) {
    const f = FORMAS[tipo];
    const pre = 'op-f-' + tipo + '-' + id;
    return `<form class="op-form op-placa" data-forma="${tipo}" data-id="${id}">
      <fieldset><legend>${f.pregunta}</legend>
        ${motivos[f.lista].map((m) => '<label class="opcion"><input type="radio" name="motivo" value="' + esc(m.clave) + '" required><span class="op-opcion-txt"><b>' + esc(m.nombre) + '</b><span class="suave chico">' + esc(m.explicacion) + '</span></span></label>').join('')}
      </fieldset>
      <div class="campo"><label for="${pre}-nota">Nota para quien lo publicó (opcional)</label>
        <textarea id="${pre}-nota" name="nota" rows="2" maxlength="300" aria-describedby="${pre}-ay"></textarea>
        <p class="suave chico" id="${pre}-ay">La leerá esa persona. Sin datos de nadie, hasta 300 caracteres.</p></div>
      <p class="op-error" role="alert" hidden></p>
      <div class="op-acciones"><button class="btn primario" type="submit">${f.boton}</button><button class="btn" type="button" data-cancelar>Cancelar</button></div>
    </form>`;
  }

  const VISTAS = {
    async cola() {
      const { avisos } = await api('/operador/cola');
      return '<div class="op-intro"><h2>Avisos en revisión</h2><p class="suave">Están ocultos para los vecinos hasta que decidas. Los que dicen «Denunciado, sigue visible» juntaron denuncias de teléfonos recién creados: pueden ser un ataque o vecinos nuevos con razón. Ves cuántas denuncias hay por motivo, nunca quién las hizo. La nota que escribas la lee quien publicó.</p></div>' +
        (avisos.length ? '<ol class="op-lista">' + avisos.map((a) => '<li>' + casoHtml(a, { tipo: 'decision', id: a.id }) + '</li>').join('') + '</ol>' : vacio('No hay avisos esperando revisión.'));
    },
    async defensa() {
      const { defensa: d } = await api('/operador/estado');
      const manual = d.manual_hasta > 0;
      return '<div class="op-intro"><h2>Defensa contra ataques</h2><p class="suave">Úsala si llegan muchos avisos falsos o teléfonos nuevos a la vez. Mientras dura, crear un teléfono toma unos segundos más, y los avisos de teléfonos con menos de un día se publican, pero no suenan hasta que otro vecino los confirme. Las cuentas oficiales siguen sonando.</p></div>' +
        '<div class="op-placa"><p><b>' + (manual ? 'Encendida hasta ' + esc(fecha(d.manual_hasta)) : 'Apagada') + '</b></p>' +
        (d.automatica_hasta ? '<p>El servidor detectó demasiados teléfonos nuevos y pide la prueba extra por su cuenta hasta ' + esc(fecha(d.automatica_hasta)) + '.</p>' : '') +
        '<div>' + (manual ? '<button class="btn" type="button" data-defensa="0">Apagar</button>' : '<button class="btn primario" type="button" data-defensa="2">Encender por 2 horas</button> <button class="btn" type="button" data-defensa="24">Encender por 24 horas</button>') + '</div></div>';
    },
    async apelaciones() {
      const { apelaciones } = await api('/operador/apelaciones');
      return '<div class="op-intro"><h2>Apelaciones</h2><p class="suave">Quien publicó un aviso en revisión o retirado puede explicar, una sola vez, por qué cumple las reglas. Si la acoges, el aviso vuelve a verse; si la rechazas, sigue retirado. La persona siempre ve la respuesta.</p></div>' +
        (apelaciones.length ? '<ol class="op-lista">' + apelaciones.map((x) => '<li>' + casoHtml(x.aviso, { tipo: 'apelacion', id: x.id, apelacion: x }) + '</li>').join('') + '</ol>' : vacio('No hay apelaciones pendientes.'));
    },
    async oficiales() {
      const { cuentas, codigos } = await api('/operador/oficiales');
      const fila = (c) => `<li><span class="op-fila-txt"><b>${esc(c.nombre)}</b><span class="suave chico">Desde ${fecha(c.desde)} · ${c.avisos} avisos · ${c.programados} programados</span></span>
        <button class="btn" type="button" data-revocar="${c.id}" data-nombre="${esc(c.nombre)}">Revocar…</button></li>`;
      return `<div class="op-intro"><h2>Cuentas oficiales</h2><p class="suave">Municipios y servicios. Lo que publican lleva la marca Fuente oficial y pueden programar cortes. Verifica a la institución por un canal propio antes de generar un código.</p></div>
        <form id="op-nuevo-codigo" class="op-form op-placa">
          <div class="campo"><label for="op-nombre-of">Nombre que verán los vecinos</label>
            <input id="op-nombre-of" name="nombre" required minlength="3" maxlength="60" autocomplete="off" aria-describedby="op-nombre-of-ay">
            <p class="suave chico" id="op-nombre-of-ay">El nombre de la municipalidad o del servicio, entre 3 y 60 caracteres.</p></div>
          <p class="op-error" role="alert" hidden></p>
          <div><button class="btn primario" type="submit">Generar código de vinculación</button></div>
        </form>
        <div id="op-codigo-nuevo"></div>
        <section class="op-bloque" aria-labelledby="op-t-cuentas"><h3 id="op-t-cuentas">Cuentas vinculadas</h3>${cuentas.length ? '<ul class="op-filas">' + cuentas.map(fila).join('') + '</ul>' : '<p class="suave">Ninguna todavía.</p>'}</section>
        <section class="op-bloque" aria-labelledby="op-t-codigos"><h3 id="op-t-codigos">Códigos sin usar</h3>${codigos.length ? '<ul class="op-filas">' + codigos.map((c) => '<li><span class="op-fila-txt"><b>' + esc(c.nombre) + '</b><span class="suave chico">Creado ' + fecha(c.creado) + ' · vence ' + fecha(c.vence) + '</span></span></li>').join('') + '</ul>' : '<p class="suave">No hay códigos pendientes.</p>'}</section>`;
    },
    async registro() {
      const { decisiones } = await api('/operador/registro');
      const item = (d) => {
        const oficial = d.accion.startsWith('oficial');
        const detalle = oficial ? esc(d.nota) : esc(d.nombre_motivo) + (d.nota ? ' · «' + esc(d.nota) + '»' : '');
        return '<li><span class="op-reg-cab"><b>' + esc(ACCION[d.accion] || d.accion) + '</b>' + (d.aviso ? ' <span class="op-id">aviso ' + d.aviso + '</span>' : '') + '</span>' +
          '<span>' + detalle + '</span><time class="suave chico" datetime="' + new Date(d.creado * 1000).toISOString() + '">' + fecha(d.creado) + '</time></li>';
      };
      return '<div class="op-intro"><h2>Registro de decisiones</h2><p class="suave">Cada decisión queda anotada un año para poder revisarla. Las cifras, sin textos, van al <a href="transparencia.html">informe público</a>.</p></div>' +
        (decisiones.length ? '<ol class="op-registro">' + decisiones.map(item).join('') + '</ol>' : vacio('Aún no hay decisiones.'));
    },
  };

  async function abrir(p) {
    pestana = p;
    $$('[role="tab"]').forEach((t) => {
      const sel = t.dataset.pestana === p;
      t.setAttribute('aria-selected', String(sel));
      t.tabIndex = sel ? 0 : -1;
      if (sel) t.scrollIntoView({ block: 'nearest', inline: 'nearest' });
    });
    const caja = $('#op-vista');
    caja.setAttribute('aria-labelledby', 'tab-' + p);
    caja.setAttribute('aria-busy', 'true');
    try {
      caja.innerHTML = await VISTAS[p]();
    } catch (e) {
      if (e.estado === 401) return mostrarAcceso('La clave dejó de servir. Vuelve a entrar.');
      caja.innerHTML = '<p class="op-error" role="alert">' + esc(e.message) + '</p>';
    }
    caja.removeAttribute('aria-busy');
  }

  document.addEventListener('submit', async (ev) => {
    const f = ev.target;
    if (!(f instanceof HTMLFormElement)) return;
    ev.preventDefault();
    const err = $('.op-error', f);
    const boton = $('button[type="submit"]', f);
    if (err) err.hidden = true;
    boton.disabled = true;
    try {
      if (f.id === 'op-acceso-form') {
        clave = f.clave.value.trim();
        await entrar().catch((e) => {
          clave = null;
          if (e.estado === 404) e.message = 'El panel está apagado en este servidor: falta definir SOSPECHOSO_OPERADOR_TOKEN.';
          throw e;
        });
        $('#op-t-panel').focus?.();
        anunciar('Entraste al panel.');
      } else if (f.dataset.forma) {
        const tipo = f.dataset.forma;
        const id = f.dataset.id;
        const cuerpo = { motivo: f.motivo.value, nota: f.nota.value.trim() };
        if (tipo === 'retirar' || tipo === 'restaurar') await api('/operador/avisos/' + id + '/decision', { metodo: 'POST', cuerpo: { decision: tipo, ...cuerpo } });
        else await api('/operador/apelaciones/' + id, { metodo: 'POST', cuerpo: { resultado: tipo, ...cuerpo } });
        anunciar(FORMAS[tipo].hecho);
        await abrir(pestana);
        recontar();
        $('#op-vista').focus();
      } else if (f.id === 'op-nuevo-codigo') {
        const r = await api('/operador/oficiales/codigos', { metodo: 'POST', cuerpo: { nombre: f.nombre.value.trim() } });
        await abrir('oficiales');
        const caja = $('#op-codigo-nuevo');
        caja.innerHTML = `<div class="op-placa op-nuevo" tabindex="-1"><h3>Código para ${esc(r.nombre)}</h3>
          <p class="op-codigo">${esc(agrupar(r.codigo))}</p>
          <p>Entrégalo por un canal que ya verificaste, por ejemplo llamando al teléfono publicado de la institución. Sirve una sola vez y vence el ${fecha(r.vence)}. <b>No se vuelve a mostrar.</b></p>
          <div class="op-acciones"><button class="btn" type="button" data-copiar="${esc(r.codigo)}">Copiar código</button></div></div>`;
        $('.op-nuevo', caja).focus();
      }
    } catch (e) {
      if (e.estado === 401 && f.id !== 'op-acceso-form') return mostrarAcceso('La clave dejó de servir. Vuelve a entrar.');
      if (err) {
        err.textContent = e.message;
        err.hidden = false;
      }
    } finally {
      if (document.contains(boton)) boton.disabled = false;
    }
  });

  document.addEventListener('click', async (ev) => {
    const b = ev.target.closest('button');
    if (!b) return;
    if (b.id === 'op-salir') return mostrarAcceso('Saliste del panel.');
    if (b.matches('[role="tab"]')) return abrir(b.dataset.pestana);
    if (b.dataset.defensa) {
      b.disabled = true;
      try {
        await api('/operador/defensa', { metodo: 'POST', cuerpo: { horas: Number(b.dataset.defensa) } });
        await abrir('defensa');
        anunciar(b.dataset.defensa === '0' ? 'Defensa apagada.' : 'Defensa encendida.');
      } catch (e) {
        b.disabled = false;
        anunciar(e.message);
      }
      return;
    }
    if (b.dataset.abrir) {
      const caja = $('.op-form-caja', b.closest('.op-caso'));
      caja.innerHTML = formHtml(b.dataset.abrir, b.dataset.id);
      caja.dataset.origen = b.dataset.abrir;
      $('input', caja).focus();
      return;
    }
    if (b.hasAttribute('data-cancelar')) {
      const caja = b.closest('.op-form-caja');
      const origen = caja.dataset.origen;
      const articulo = caja.closest('.op-caso');
      caja.innerHTML = '';
      $('[data-abrir="' + origen + '"]', articulo)?.focus();
      return;
    }
    if (b.dataset.copiar) {
      try {
        await navigator.clipboard.writeText(b.dataset.copiar);
        anunciar('Código copiado.');
      } catch {
        anunciar('No se pudo copiar: selecciona el código y cópialo a mano.');
      }
      return;
    }
    if (b.dataset.revocar) {
      const li = b.closest('li');
      b.hidden = true;
      li.insertAdjacentHTML('beforeend', '<div class="op-confirma" role="group" aria-label="Confirmar revocación"><p>¿Revocar a ' + esc(b.dataset.nombre) + '? Pierde la marca oficial y se borran sus avisos programados.</p>' +
        '<div class="op-acciones"><button class="btn op-peligro" type="button" data-revocar-si="' + b.dataset.revocar + '">Sí, revocar</button><button class="btn" type="button" data-revocar-no>Cancelar</button></div></div>');
      $('[data-revocar-si]', li).focus();
      return;
    }
    if (b.hasAttribute('data-revocar-no')) {
      const li = b.closest('li');
      $('.op-confirma', li).remove();
      const r = $('[data-revocar]', li);
      r.hidden = false;
      r.focus();
      return;
    }
    if (b.dataset.revocarSi) {
      try {
        await api('/operador/oficiales/' + b.dataset.revocarSi + '/revocar', { metodo: 'POST' });
        await abrir('oficiales');
        anunciar('Cuenta oficial revocada.');
        $('#op-vista').focus();
      } catch (e) {
        if (e.estado === 401) return mostrarAcceso('La clave dejó de servir. Vuelve a entrar.');
        anunciar(e.message);
      }
    }
  });

  $('.op-pestanas').addEventListener('keydown', (ev) => {
    const tabs = $$('[role="tab"]');
    const i = tabs.indexOf(document.activeElement);
    if (i < 0) return;
    const j = { ArrowRight: i + 1, ArrowLeft: i - 1, Home: 0, End: tabs.length - 1 }[ev.key];
    if (j === undefined) return;
    ev.preventDefault();
    const t = tabs[(j + tabs.length) % tabs.length];
    t.focus();
    abrir(t.dataset.pestana);
  });

  if (clave) entrar().catch((e) => mostrarAcceso(e.estado === 401 ? 'La clave dejó de servir. Vuelve a entrar.' : e.message));
})();
