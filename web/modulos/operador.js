// Moderación, cuentas oficiales, números locales y derechos sobre tus datos.
// Vistas: #revision, #misdatos y #oficial (entradas en Yo). Además agrega los
// números locales a la hoja SOS y a Ayuda, la marca «Fuente oficial» en el
// detalle de un aviso y registra en el servidor qué términos aceptaste.
(window.SOSP_MODULOS ||= []).push(function (s) {
  'use strict';
  const { $, esc, ic, api, guardado } = s;
  const fmt = new Intl.DateTimeFormat('es-CL', { dateStyle: 'medium', timeStyle: 'short' });
  const fmtDia = new Intl.DateTimeFormat('es-CL', { dateStyle: 'long' });
  const fecha = (t) => (t ? fmt.format(new Date(t * 1000)) : '');
  const dia = (t) => (t ? fmtDia.format(new Date(t * 1000)) : '');
  const agrupar = (c) => String(c).replace(/[^0-9a-z]/gi, '').replace(/(.{4})(?=.)/g, '$1-');
  const conToken = () => !!guardado.leer('token', null);
  const aviso = (t) => s.tostada(t);
  const error = (e) => (e?.sinRed ? 'Sin conexión. Inténtalo de nuevo cuando tengas señal.' : e?.message || 'Algo falló. Inténtalo de nuevo.');
  const volver = () => '<a class="opm-volver" href="#yo">' + ic('i-vuelve') + 'Yo</a>';
  const cargando = (id) => '<div id="' + id + '" aria-busy="true"><p class="suave">Cargando…</p></div>';
  const SIT = { en_revision: 'En revisión', retirado: 'Retirado', restaurado: 'Visible otra vez' };
  const TIPOS = [['corte_agua', 'Corte de agua'], ['corte_luz', 'Corte de luz'], ['corte_gas', 'Corte de gas'], ['trabajos_via', 'Trabajos en la calle']];
  const RADIOS = [[300, '300 m'], [500, '500 m'], [1000, '1 km'], [2000, '2 km'], [5000, '5 km']];
  let oficial = null;

  s.entradas.push(
    { donde: 'yo', id: 'op-revision', titulo: 'Tus avisos en revisión', texto: 'Si los vecinos denuncian un aviso tuyo, aquí ves el motivo y puedes apelar', icono: 'i-escudo', href: '#revision', orden: 30 },
    { donde: 'yo', id: 'op-datos', titulo: 'Tus datos', texto: 'Descarga lo que guarda el servidor o deja listo un código para borrarlo todo', icono: 'i-documento', href: '#misdatos', orden: 60 },
    { donde: 'yo', id: 'op-oficial', titulo: 'Cuenta oficial', texto: 'Para municipios y servicios que recibieron un código de vinculación', icono: 'i-bandera', href: '#oficial', orden: 85 },
  );

  // ---------- avisos en revisión y apelaciones ----------
  const decisionHtml = (titulo, d, t = d.fecha) => '<div class="opm-decision"><b>' + esc(titulo) + ': ' + esc(d.nombre) + '</b>' +
    (d.explicacion ? '<p>' + esc(d.explicacion) + '</p>' : '') + (d.nota ? '<p class="opm-nota">«' + esc(d.nota) + '»</p>' : '') +
    (t ? '<p class="suave chico">' + fecha(t) + '</p>' : '') + '</div>';
  const apelarHtml = (id) => `<form class="opm-form" data-apelar="${id}">
      <div class="campo"><label for="opm-ap-${id}">¿Por qué tu aviso cumple las reglas?</label>
        <textarea id="opm-ap-${id}" name="texto" rows="3" minlength="10" maxlength="500" required aria-describedby="opm-ap-ay-${id}"></textarea>
        <p class="suave chico" id="opm-ap-ay-${id}">Puedes apelar una vez. Lo lee una persona del equipo de moderación. Entre 10 y 500 caracteres, sin datos de nadie.</p></div>
      <p class="opm-error" role="alert" hidden></p>
      <div><button class="btn primario" type="submit">Enviar apelación</button></div></form>`;
  function casoHtml(a) {
    const ap = a.apelacion;
    const apHtml = ap ? '<div class="opm-apelacion"><b>Tu apelación</b><p class="opm-texto">' + esc(ap.texto) + '</p><p class="suave chico">Enviada el ' + fecha(ap.creado) + '</p>' +
      (ap.respuesta ? decisionHtml(ap.resultado === 'acogida' ? 'Acogieron tu apelación' : 'Rechazaron tu apelación', ap.respuesta, ap.respondido) : '<p>Una persona la está revisando. La respuesta aparecerá aquí.</p>') + '</div>' : '';
    return `<li class="opm-caso fam-${esc(a.familia)}">
      <div class="opm-cab"><b>${esc(a.nombre)}</b><span class="opm-chip s-${esc(a.situacion)}">${SIT[a.situacion] || esc(a.situacion)}</span></div>
      <p class="opm-texto">${esc(a.texto)}</p>
      <p>${esc(a.explicacion)}</p>
      ${a.motivos_denuncia?.length ? '<p class="suave chico">Motivos de las denuncias: ' + a.motivos_denuncia.map((m) => esc(m.nombre)).join(', ') + '.</p>' : ''}
      ${a.decision ? decisionHtml('Lo que se decidió', a.decision) : ''}
      ${apHtml}
      ${a.puede_apelar ? apelarHtml(a.id) : ''}
    </li>`;
  }
  s.vistas.revision = async (v) => {
    v.innerHTML = volver() + '<section class="seccion" aria-labelledby="opm-t-rev"><h2 id="opm-t-rev">Tus avisos en revisión</h2>' +
      '<p class="suave">Cuando varios vecinos denuncian un aviso, se oculta hasta que una persona lo revisa. Aquí ves por qué y qué se decidió. Nunca sabrás quién lo denunció, para cuidar a esa persona.</p>' +
      cargando('opm-rev') + '</section>';
    const caja = $('#opm-rev', v);
    try {
      const avisos = conToken() ? (await api('/moderacion/mios', { auth: true })).avisos : [];
      caja.innerHTML = avisos.length ? '<ul class="opm-casos">' + avisos.map(casoHtml).join('') + '</ul>'
        : '<p class="opm-vacio">No tienes avisos en revisión. Si los vecinos denuncian uno, aparecerá aquí con el motivo.</p>';
    } catch (e) {
      caja.innerHTML = '<p class="opm-error" role="alert">' + esc(error(e)) + '</p>';
    }
    caja.removeAttribute('aria-busy');
  };

  // ---------- tus datos ----------
  function resumenHtml(r) {
    const c = r.consentimiento;
    return `<dl class="opm-datos">
      <div><dt>Código de esta app desde</dt><dd>${dia(r.creado)}</dd></div>
      <div><dt>Último uso registrado</dt><dd>${dia(r.ultimo_uso)}</dd></div>
      <div><dt>Si no la usas, se borra todo el</dt><dd>${dia(r.vence)}</dd></div>
      <div><dt>Términos aceptados</dt><dd>${c ? 'Versión ' + esc(c.version) + ', el ' + dia(c.aceptado) : 'Aún sin registro en el servidor'}</dd></div>
      ${r.oficial ? '<div><dt>Cuenta oficial</dt><dd>' + esc(r.oficial.nombre) + '</dd></div>' : ''}
    </dl><p class="suave chico">Del último uso guardamos solo el día, no la hora. Tras 13 meses sin abrir la app, se borra todo lo asociado a este código.</p>`;
  }
  function codigoHtml(r, nuevo) {
    if (nuevo) {
      return '<p><b>Tu código de borrado</b></p><p class="opm-codigo">' + esc(agrupar(nuevo)) + '</p>' +
        '<p>Anótalo en papel o en tu gestor de contraseñas. <b>No lo volvemos a mostrar:</b> el servidor guarda solo una huella que no permite recuperarlo.</p>' +
        '<div class="opm-acciones"><button class="btn" type="button" data-opm="copiar-codigo" data-codigo="' + esc(nuevo) + '">' + ic('i-copiar') + 'Copiar código</button></div>';
    }
    return r?.codigo_borrado
      ? '<p>Creaste un código el ' + dia(r.codigo_borrado.creado) + '. Si lo perdiste, crea otro: el anterior deja de servir.</p>' +
        '<div class="opm-acciones"><button class="btn" type="button" data-opm="crear-codigo">Crear un código nuevo</button><button class="btn" type="button" data-opm="quitar-codigo">Quitar el código</button></div>'
      : '<p>Aún no tienes uno.</p><div class="opm-acciones"><button class="btn primario" type="button" data-opm="crear-codigo">Crear código de borrado</button></div>';
  }
  s.vistas.misdatos = async (v) => {
    v.innerHTML = volver() + '<section class="seccion" aria-labelledby="opm-t-datos"><h2 id="opm-t-datos">Tus datos</h2>' +
      '<p class="suave">SOSpechoso no te pide nombre, correo ni teléfono. El servidor solo conoce un código al azar de esta app y lo que haces con él.</p>' + cargando('opm-resumen') + '</section>';
    const caja = $('#opm-resumen', v);
    if (!conToken()) {
      caja.removeAttribute('aria-busy');
      caja.innerHTML = '<p>Este teléfono todavía no tiene código en el servidor, así que no hay nada guardado de ti. Cuando publiques, votes o te sumes a un grupo, aquí verás qué se guarda.</p>';
      return;
    }
    v.insertAdjacentHTML('beforeend', `<section class="seccion" aria-labelledby="opm-t-bajar"><h2 id="opm-t-bajar">Descarga una copia</h2>
        <p>Todo lo que el servidor guarda asociado a esta app, en un archivo JSON que puedes revisar o llevarte.</p>
        <div class="opm-acciones"><button class="btn primario" type="button" data-opm="descargar">${ic('i-documento')}Descargar mis datos</button><button class="btn" type="button" data-opm="copiar">${ic('i-copiar')}Copiar</button></div></section>
      <section class="seccion" aria-labelledby="opm-t-codigo"><h2 id="opm-t-codigo">Código de borrado</h2>
        <p>Si pierdes el teléfono o desinstalas la app, con este código borras todo desde <a href="borrar.html">la página de borrado</a>, sin la app.</p>
        <div id="opm-codigo" aria-live="polite"></div></section>
      <p class="suave chico">Lee en la <a href="privacidad.html">política de privacidad</a> qué guarda cada función y por cuánto tiempo.</p>`);
    try {
      const r = await api('/dispositivos/yo/resumen', { auth: true });
      caja.innerHTML = resumenHtml(r);
      $('#opm-codigo', v).innerHTML = codigoHtml(r);
    } catch (e) {
      caja.innerHTML = '<p class="opm-error" role="alert">' + esc(error(e)) + '</p>';
    }
    caja.removeAttribute('aria-busy');
  };
  const misDatos = async () => JSON.stringify(await api('/dispositivos/yo/datos', { auth: true }), null, 2);

  // ---------- cuenta oficial ----------
  const local = (d) => new Date(d.getTime() - d.getTimezoneOffset() * 60000).toISOString().slice(0, 16);
  function centro() {
    const c = s.mapa?.getCenter?.();
    if (c) return { lat: c.lat, lon: c.lng };
    const p = s.estado.posicion;
    return p ? { lat: p.lat, lon: p.lon } : null;
  }
  const vincularHtml = () => `<p>Para municipios y servicios de agua, luz o gas. Lo que publique este teléfono llevará la marca <b>Fuente oficial</b>.</p>
    <p>El equipo de SOSpechoso entrega un código de un solo uso después de verificar a la institución. Si no tienes uno, esta sección no es para ti.</p>
    <form class="opm-form" data-vincular>
      <div class="campo"><label for="opm-cod-of">Código de vinculación</label>
        <input id="opm-cod-of" name="codigo" required minlength="12" maxlength="20" autocomplete="off" autocapitalize="characters" spellcheck="false" aria-describedby="opm-cod-of-ay">
        <p class="suave chico" id="opm-cod-of-ay">12 letras y números. Vence 72 horas después de entregado.</p></div>
      <label class="opm-check"><input type="checkbox" name="confirma" required><span>Represento a esta institución y voy a publicar en su nombre. Sé que un aviso con la marca oficial pesa más para los vecinos.</span></label>
      <p class="opm-error" role="alert" hidden></p>
      <div><button class="btn primario" type="submit">Vincular este teléfono</button></div></form>`;
  function panelOficialHtml() {
    const ini = new Date(Math.ceil(Date.now() / 3600000) * 3600000);
    const fin = new Date(ini.getTime() + 4 * 3600000);
    const c = centro();
    return `<p class="opm-sello">${ic('i-check')}<span>Este teléfono publica como <b>${esc(oficial.nombre)}</b> desde el ${dia(oficial.desde)}.</span></p>
      <p class="suave">Tus avisos llevan la marca Fuente oficial. En los problemas del barrio puedes marcar «El municipio ya lo tiene» o «Resuelto por el municipio» desde el detalle del aviso.</p>
      <h3>Programar un corte o trabajo</h3>
      <form class="opm-form" data-programar>
        <div class="campo"><label for="opm-tipo">Qué va a pasar</label><select id="opm-tipo" name="tipo">${TIPOS.map(([k, n]) => '<option value="' + k + '">' + n + '</option>').join('')}</select></div>
        <div class="opm-dos">
          <div class="campo"><label for="opm-ini">Empieza</label><input id="opm-ini" name="inicio" type="datetime-local" required value="${local(ini)}"></div>
          <div class="campo"><label for="opm-fin">Termina</label><input id="opm-fin" name="fin" type="datetime-local" required value="${local(fin)}"></div>
        </div>
        <div class="campo"><label for="opm-radio">Hasta dónde llega</label><select id="opm-radio" name="radio" aria-describedby="opm-centro">${RADIOS.map(([m, n]) => '<option value="' + m + '"' + (m === 1000 ? ' selected' : '') + '>' + n + ' a la redonda</option>').join('')}</select>
          <p class="suave chico" id="opm-centro">${c ? 'El centro es el punto al medio del mapa del inicio (' + c.lat.toFixed(4) + ', ' + c.lon.toFixed(4) + '). Para otro lugar, mueve el mapa y vuelve.' : 'Abre el mapa del inicio y centra el lugar afectado antes de publicar.'}</p></div>
        <div class="campo"><label for="opm-det">Detalle (opcional)</label><textarea id="opm-det" name="texto" rows="3" maxlength="300" aria-describedby="opm-det-ay"></textarea>
          <p class="suave chico" id="opm-det-ay">Por ejemplo, las calles afectadas o dónde habrá agua de emergencia. Hasta 300 caracteres.</p></div>
        <p class="opm-error" role="alert" hidden></p>
        <div><button class="btn primario" type="submit">Publicar aviso programado</button></div></form>
      <h3>Tus avisos programados</h3>${cargando('opm-prog')}
      <h3>Dejar la cuenta oficial</h3><p>Este teléfono vuelve a ser uno más y se borran sus avisos programados.</p>
      <div><button class="btn opm-peligro" type="button" data-opm="dejar-oficial">Dejar de ser cuenta oficial</button></div>`;
  }
  async function cargarProgramados() {
    const caja = $('#opm-prog');
    if (!caja) return;
    try {
      const { programados } = await api('/oficiales/programados', { auth: true });
      const radio = (m) => (m < 1000 ? m + ' m' : m / 1000 + ' km');
      caja.innerHTML = programados.length ? '<ul class="opm-prog">' + programados.map((p) => '<li><span class="opm-prog-txt"><b>' + esc(p.nombre) + '</b>' +
        (p.en_curso ? ' <span class="opm-chip s-en_curso">En curso</span>' : '') + '<span>' + fecha(p.inicio) + ' a ' + fecha(p.fin) + ' · ' + radio(p.radio) + ' a la redonda</span>' +
        (p.texto ? '<span class="suave chico">' + esc(p.texto) + '</span>' : '') + '</span><button class="btn" type="button" data-opm="quitar-prog" data-id="' + p.id + '">Quitar</button></li>').join('') + '</ul>'
        : '<p class="suave">Aún no programas ninguno.</p>';
    } catch (e) {
      caja.innerHTML = '<p class="opm-error" role="alert">' + esc(error(e)) + '</p>';
    }
    caja.removeAttribute('aria-busy');
  }
  s.vistas.oficial = async (v) => {
    v.innerHTML = volver() + '<section class="seccion" aria-labelledby="opm-t-of"><h2 id="opm-t-of">Cuenta oficial</h2>' + cargando('opm-of') + '</section>';
    const caja = $('#opm-of', v);
    try {
      oficial = conToken() ? (await api('/oficiales/yo', { auth: true })).oficial : null;
      guardado.escribir('opmOficial', !!oficial);
      caja.innerHTML = oficial ? panelOficialHtml() : vincularHtml();
      if (oficial) cargarProgramados();
    } catch (e) {
      caja.innerHTML = '<p class="opm-error" role="alert">' + esc(error(e)) + '</p>';
    }
    caja.removeAttribute('aria-busy');
  };

  // ---------- formularios ----------
  document.addEventListener('submit', async (ev) => {
    const f = ev.target;
    if (!(f instanceof HTMLFormElement) || !f.matches('.opm-form')) return;
    ev.preventDefault();
    const err = $('.opm-error', f);
    const boton = $('button[type="submit"]', f);
    err.hidden = true;
    boton.disabled = true;
    try {
      if (f.dataset.apelar) {
        await api('/incidentes/' + f.dataset.apelar + '/apelacion', { metodo: 'POST', cuerpo: { texto: f.texto.value.trim() }, auth: true });
        aviso('Apelación enviada. Una persona la va a revisar.');
        s.render('revision');
      } else if (f.hasAttribute('data-vincular')) {
        const r = await api('/oficiales/vincular', { metodo: 'POST', cuerpo: { codigo: f.codigo.value }, auth: true });
        oficial = r.oficial;
        guardado.escribir('opmOficial', true);
        aviso('Listo: este teléfono publica como ' + oficial.nombre + '.');
        s.render('oficial');
      } else if (f.hasAttribute('data-programar')) {
        const c = centro();
        if (!c) throw new Error('Primero centra el mapa del inicio en el lugar afectado.');
        const seg = (x) => Math.floor(new Date(x).getTime() / 1000);
        await api('/oficiales/programados', { metodo: 'POST', auth: true, cuerpo: { tipo: f.tipo.value, texto: f.texto.value.trim(), lat: c.lat, lon: c.lon, radio: Number(f.radio.value), inicio: seg(f.inicio.value), fin: seg(f.fin.value) } });
        aviso('Aviso programado publicado.');
        s.render('oficial');
      }
    } catch (e) {
      err.textContent = error(e);
      err.hidden = false;
      boton.disabled = false;
    }
  });

  // Acciones que piden un segundo toque para confirmar.
  const confirmar = (b, texto) => {
    if (b.dataset.seguro) return true;
    b.dataset.seguro = '1';
    b.dataset.antes = b.innerHTML;
    b.textContent = texto;
    aviso(texto);
    setTimeout(() => { if (b.isConnected && b.dataset.seguro) { delete b.dataset.seguro; b.innerHTML = b.dataset.antes; } }, 6000);
    return false;
  };

  document.addEventListener('click', async (ev) => {
    const b = ev.target.closest?.('[data-opm]');
    if (!b) return;
    const que = b.dataset.opm;
    try {
      if (que === 'descargar') {
        const url = URL.createObjectURL(new Blob([await misDatos()], { type: 'application/json' }));
        const a = document.createElement('a');
        a.href = url;
        a.download = 'sospechoso-mis-datos.json';
        document.body.append(a);
        a.click();
        a.remove();
        setTimeout(() => URL.revokeObjectURL(url), 10000);
        aviso('Listo: el archivo quedó en tus descargas.');
      } else if (que === 'copiar') {
        await navigator.clipboard.writeText(await misDatos());
        aviso('Copiamos tus datos. Pégalos donde quieras guardarlos.');
      } else if (que === 'crear-codigo') {
        const r = await api('/dispositivos/yo/codigo-borrado', { metodo: 'POST', auth: true });
        $('#opm-codigo').innerHTML = codigoHtml(null, r.codigo);
        $('#opm-codigo [data-opm]')?.focus();
      } else if (que === 'copiar-codigo') {
        await navigator.clipboard.writeText(agrupar(b.dataset.codigo));
        aviso('Código copiado.');
      } else if (que === 'quitar-codigo') {
        if (!confirmar(b, 'Toca otra vez para quitarlo')) return;
        await api('/dispositivos/yo/codigo-borrado', { metodo: 'DELETE', auth: true });
        $('#opm-codigo').innerHTML = codigoHtml({});
        aviso('Código quitado: ya no sirve para borrar.');
      } else if (que === 'quitar-prog') {
        if (!confirmar(b, '¿Quitar? Toca otra vez')) return;
        await api('/oficiales/programados/' + b.dataset.id, { metodo: 'DELETE', auth: true });
        aviso('Aviso programado quitado.');
        cargarProgramados();
      } else if (que === 'dejar-oficial') {
        if (!confirmar(b, 'Toca otra vez para dejar la cuenta oficial')) return;
        await api('/oficiales/yo', { metodo: 'DELETE', auth: true });
        oficial = null;
        guardado.escribir('opmOficial', false);
        aviso('Este teléfono ya no es cuenta oficial.');
        s.render('oficial');
      } else if (que === 'marca') {
        const r = await api('/oficiales/marcas', { metodo: 'POST', auth: true, cuerpo: { incidente: Number(b.dataset.id), marca: b.dataset.marca } });
        const a = s.estado.avisos.find((x) => x.id === Number(b.dataset.id));
        if (a) a.gestion = r.incidente?.gestion || null;
        const det = b.closest('.opm-det');
        if (det && a) det.outerHTML = detHtml(a);
        aviso('Marcado. Los vecinos lo ven en el aviso.');
      }
    } catch (e) {
      aviso(error(e));
    }
  });

  // ---------- detalle de un aviso: fuente oficial y gestión ----------
  const familia = (a) => s.CAT?.[a.categoria]?.familia;
  function detHtml(a) {
    let h = '';
    if (a.oficial) h += '<p class="opm-fuente">' + ic('i-check') + '<span>Fuente oficial: <b>' + esc(a.oficial) + '</b></span></p>';
    if (a.gestion) {
      h += '<p class="opm-gestion s-' + esc(a.gestion.marca) + '">' + ic(a.gestion.marca === 'resuelto' ? 'i-resuelto' : 'i-info') +
        '<span><b>' + esc(a.gestion.texto) + '</b><span class="suave chico">' + esc(a.gestion.nombre) + ', ' + fecha(a.gestion.desde) + '</span></span></p>';
    }
    if (oficial && familia(a) === 'barrio') {
      h += '<div class="opm-acciones" role="group" aria-label="Como cuenta oficial">' +
        '<button class="btn" type="button" data-opm="marca" data-marca="en_gestion" data-id="' + a.id + '">El municipio ya lo tiene</button>' +
        '<button class="btn" type="button" data-opm="marca" data-marca="resuelto" data-id="' + a.id + '">Resuelto por el municipio</button></div>';
    }
    return h ? '<div class="opm-det">' + h + '</div>' : '';
  }
  s.oir('detalle', ({ aviso: a, caja } = {}) => {
    if (a && caja) caja.insertAdjacentHTML('beforeend', detHtml(a));
  });

  // ---------- números locales: hoja SOS y Ayuda ----------
  let locales = guardado.leer('numerosLocales', null);
  api('/numeros-locales').then((r) => { locales = r; guardado.escribir('numerosLocales', r); }).catch(() => {});
  const llamadaLocal = (x) => '<a class="llamada opm-local" href="tel:' + esc(x.marcar) + '"><span class="numero">' + esc(x.numero) + '</span><span><span class="quien">' + esc(x.nombre) + '</span>' +
    (x.detalle ? '<span class="cuando">' + esc(x.detalle) + '</span>' : '') + '</span>' + ic('i-fono') + '</a>';
  s.oir('sos', (hoja) => {
    const ll = hoja && $('.llamadas', hoja);
    if (ll && locales?.numeros?.length) ll.insertAdjacentHTML('beforeend', locales.numeros.map(llamadaLocal).join(''));
  });
  s.oir('vista', (nombre) => {
    if (nombre !== 'ayuda' || !locales?.numeros?.length) return;
    const v = $('#vista');
    if (!v || $('#opm-locales', v)) return;
    const html = '<section class="seccion" id="opm-locales" aria-labelledby="opm-t-loc"><h2 id="opm-t-loc">Números de ' + (locales.zona ? esc(locales.zona) : 'tu zona') + '</h2>' +
      '<p class="suave chico">Los publica quien administra este servidor. En una emergencia, primero el 133, 131 o 132.</p><div class="llamadas">' + locales.numeros.map(llamadaLocal).join('') + '</div></section>';
    const primera = $('.seccion', v);
    if (primera) primera.insertAdjacentHTML('afterend', html);
    else v.insertAdjacentHTML('beforeend', html);
  });

  // ---------- consentimiento: qué versión de los términos aceptaste ----------
  async function consentir() {
    const version = guardado.leer('terminos', null);
    if (!version || guardado.leer('consentimientoServidor', null) === version) return;
    try {
      await api('/dispositivos/yo/consentimiento', { metodo: 'POST', cuerpo: { version }, auth: true });
      guardado.escribir('consentimientoServidor', version);
    } catch {
      // Se reintenta en el próximo arranque.
    }
  }
  document.addEventListener('click', (ev) => {
    if (ev.target.closest?.('[data-accion="aceptar-terminos"]')) setTimeout(consentir, 0);
  });
  setTimeout(consentir, 2000);

  // Si este teléfono es cuenta oficial, lo sabemos antes de abrir un aviso.
  if (guardado.leer('opmOficial', false) && conToken()) {
    api('/oficiales/yo', { auth: true }).then((r) => { oficial = r.oficial; guardado.escribir('opmOficial', !!oficial); }).catch(() => {});
  }
});
