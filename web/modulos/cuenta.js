// Cuenta, segundo factor y administración (vistas #cuenta y #admin).
// Con cuenta se avisa sin tope y la palabra pesa por nivel. Se crea y se entra igual:
// con Google o con un código que llega al correo. No se guarda ninguno de los dos.
// Web: cookie HttpOnly + cabecera CSRF. APK: token en cabecera x-sosp-sesion.
(window.SOSP_MODULOS = window.SOSP_MODULOS || []).push(function (s) {
  const { $, esc, ic } = s;
  const ses = { csrf: null, token: s.enTauri ? s.guardado.leer('sesion', null) : null, yo: null, estado: null };
  const fecha = (t) => (t ? new Date(t * 1000).toLocaleString('es-CL', { dateStyle: 'short', timeStyle: 'short' }) : '—');
  const passkeysPosibles = () => !!window.PublicKeyCredential && !!navigator.credentials;

  async function pedir(ruta, { metodo = 'GET', cuerpo } = {}) {
    const h = {};
    // El código de este teléfono: sin él, la cuenta no queda unida a sus avisos ni a su nivel.
    const mio = metodo === 'GET' ? s.guardado.leer('token', null) : await s.token().catch(() => null);
    if (mio) h.Authorization = 'Bearer ' + mio;
    if (cuerpo !== undefined) h['Content-Type'] = 'application/json';
    if (s.enTauri) { h['x-sosp-cliente'] = 'app'; if (ses.token) h['x-sosp-sesion'] = ses.token; }
    else if (ses.csrf && metodo !== 'GET') h['x-sosp-csrf'] = ses.csrf;
    let r;
    try {
      r = await fetch(s.servidor() + '/api/v1' + ruta, { method: metodo, headers: h, credentials: s.enTauri ? 'omit' : 'same-origin', body: cuerpo === undefined ? undefined : JSON.stringify(cuerpo) });
    } catch { throw Object.assign(new Error('Sin conexión. Revisa tus datos o el wifi.'), { sinRed: true }); }
    let d = null;
    try { d = await r.json(); } catch { /* sin cuerpo */ }
    if (d && d.csrf) ses.csrf = d.csrf;
    if (d && d.token) { ses.token = d.token; s.guardado.escribir('sesion', d.token); }
    if (!r.ok) {
      throw Object.assign(new Error(d?.error || 'No se pudo completar.'), { estado: r.status, codigo: d?.codigo });
    }
    return d;
  }
  async function cargarYo() {
    const antes = completa();
    try { ses.yo = await pedir('/cuenta'); } catch { ses.yo = null; }
    pintarEntradaAdmin();
    if (completa()) {
      s.guardado.escribir('tuvoCuenta', true);
      if (!antes) s.enviarPendientes();
    }
    return ses.yo;
  }
  const cargarEstado = async () => (ses.estado ??= await pedir('/cuenta/estado'));
  const conGoogle = () => !!ses.estado?.google && !s.enTauri;
  const completa = () => ses.yo?.sesion?.tipo === 'completa';
  const tiene = (p) => !!ses.yo?.permisos?.includes(p);

  // ---- WebAuthn: el servidor habla base64url ----
  const aBuf = (t) => { const b = atob(t.replace(/-/g, '+').replace(/_/g, '/') + '==='.slice((t.length + 3) % 4)); return Uint8Array.from(b, (c) => c.charCodeAt(0)).buffer; };
  const aTxt = (buf) => btoa(String.fromCharCode(...new Uint8Array(buf))).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
  function paraCrear(o) {
    const pk = JSON.parse(JSON.stringify(o.publicKey || o));
    pk.challenge = aBuf(pk.challenge);
    pk.user.id = aBuf(pk.user.id);
    (pk.excludeCredentials || []).forEach((c) => { c.id = aBuf(c.id); });
    return { publicKey: pk };
  }
  function paraPedir(o) {
    const pk = JSON.parse(JSON.stringify(o.publicKey || o));
    pk.challenge = aBuf(pk.challenge);
    (pk.allowCredentials || []).forEach((c) => { c.id = aBuf(c.id); });
    return { publicKey: pk };
  }
  function credencial(c) {
    const r = c.response;
    const out = { id: c.id, rawId: aTxt(c.rawId), type: c.type, extensions: {}, response: { clientDataJSON: aTxt(r.clientDataJSON) } };
    if (r.attestationObject) {
      out.response.attestationObject = aTxt(r.attestationObject);
      out.response.transports = r.getTransports ? r.getTransports() : [];
    } else {
      out.response.authenticatorData = aTxt(r.authenticatorData);
      out.response.signature = aTxt(r.signature);
      out.response.userHandle = r.userHandle ? aTxt(r.userHandle) : null;
    }
    return out;
  }
  async function crearPasskey() {
    const ini = await pedir('/cuenta/passkeys/inicio', { metodo: 'POST', cuerpo: {} });
    const c = await navigator.credentials.create(paraCrear(ini.opciones));
    return pedir('/cuenta/passkeys/fin', { metodo: 'POST', cuerpo: { ceremonia: ini.ceremonia, nombre: nombreEquipo(), credencial: credencial(c) } });
  }
  function nombreEquipo() {
    const ua = navigator.userAgent;
    return /Android/.test(ua) ? 'Android' : /iPhone|iPad/.test(ua) ? 'iPhone o iPad' : /Mac/.test(ua) ? 'Mac' : /Windows/.test(ua) ? 'Windows' : /Linux/.test(ua) ? 'Linux' : 'Este equipo';
  }
  const errPasskey = (e) => (e?.name === 'NotAllowedError' ? 'Se canceló o se acabó el tiempo. Vuelve a intentar.' : e?.message || 'No se pudo usar la passkey.');

  // ---- Confirmar que eres tú (step-up) ----
  function reforzar(soloPasskey, motivo) {
    return new Promise((listo, falla) => {
      const conPk = (ses.yo?.passkeys?.length || 0) > 0 && passkeysPosibles();
      const conCodigo = !soloPasskey && ses.yo?.totp;
      const conCorreo = !conPk && !conCodigo && !soloPasskey && ses.yo?.correo && ses.estado?.correo;
      s.abrirHoja('<header><h2 id="hoja-titulo">Confirma que eres tú</h2><button class="btn icono" type="button" data-cerrar aria-label="Cerrar">' + ic('i-x') + '</button></header>' +
        '<p class="suave">' + esc(motivo || 'Por seguridad, confírmalo antes de seguir.') + '</p>' +
        (conPk ? '<button class="btn primario grande" type="button" id="rf-pk">' + ic('i-llave') + 'Usar mi passkey</button>' : '') +
        (conCodigo ? '<form id="rf-form" class="cta-form"><div class="campo"><label for="rf-cod">Código de tu app</label><input id="rf-cod" inputmode="numeric" autocomplete="one-time-code" maxlength="8" required></div><button class="btn" type="submit">Confirmar</button></form>' : '') +
        (conCorreo ? '<p>Escribe el correo de tu cuenta y te mandamos un código.</p><div id="rf-correo"></div>' : !conPk && !conCodigo ? (!soloPasskey && ses.yo?.google && conGoogle() ? '<p>Vuelve a entrar con Google y después repite lo que ibas a hacer.</p><button class="btn grande btn-google" type="button" data-cta="google">' + logoGoogle() + 'Continuar con Google</button>' : '<p>Esta acción pide una passkey y tu cuenta no tiene una en este equipo. Agrégala primero.</p>') : '') +
        '<p class="cta-error" id="rf-error" role="alert"></p>');
      const hoja = $('#hoja');
      const mal = (m) => { $('#rf-error').textContent = m; };
      if (conCorreo) {
        const quien = ses.yo.usuario;
        formCorreo($('#rf-correo', hoja), async (r) => {
          if (r.nueva) { carta.olvidar(); throw new Error('Ese no es el correo de esta cuenta.'); }
          await cargarYo();
          const misma = ses.yo?.usuario === quien;
          if (misma) listo(); else falla(new Error('cancelado'));
          s.cerrarHoja();
          if (!misma) { s.tostada('Ese correo es de otra cuenta. Entraste a ella y no cambiamos nada.'); s.render('cuenta'); }
        }, false);
      }
      $('#rf-pk', hoja)?.addEventListener('click', async () => {
        try {
          const ini = await pedir('/cuenta/reforzar/inicio', { metodo: 'POST', cuerpo: {} });
          const c = await navigator.credentials.get(paraPedir(ini.opciones));
          await pedir('/cuenta/reforzar', { metodo: 'POST', cuerpo: { ceremonia: ini.ceremonia, credencial: credencial(c) } });
          s.cerrarHoja(); listo();
        } catch (e) { mal(errPasskey(e)); }
      });
      $('#rf-form', hoja)?.addEventListener('submit', async (ev) => {
        ev.preventDefault();
        try { await pedir('/cuenta/reforzar', { metodo: 'POST', cuerpo: { codigo: $('#rf-cod').value.trim() } }); s.cerrarHoja(); listo(); } catch (e) { mal(e.message); }
      });
      const obs = new MutationObserver(() => { if ($('#velo').classList.contains('oculto')) { obs.disconnect(); falla(new Error('cancelado')); } });
      obs.observe($('#velo'), { attributes: true, attributeFilter: ['class'] });
    });
  }
  async function conRefuerzo(fn) {
    try { return await fn(); } catch (e) {
      if (e.codigo !== 'reforzar' && e.codigo !== 'reforzar_passkey') throw e;
      await reforzar(e.codigo === 'reforzar_passkey', e.message);
      await cargarYo();
      return fn();
    }
  }

  // Enlace de un solo uso que imprime `invitar` en la consola del servidor.
  // El token se saca al tiro de la barra y del historial.
  let invitacion = null;
  function leerInvitacion() {
    const m = /^#cuenta\/enrolar\/([0-9a-f]{64})$/.exec(location.hash);
    if (!m) return;
    invitacion = m[1];
    history.replaceState(null, '', '#cuenta');
  }
  leerInvitacion();
  window.addEventListener('hashchange', leerInvitacion, true);

  // ---- Google: vamos y volvemos en la misma pestaña ----
  // Google solo nos dice «es la misma persona de antes»: no pedimos correo ni nombre.
  const logoGoogle = () => '<svg class="cta-g" viewBox="0 0 18 18" aria-hidden="true"><path fill="#4285F4" d="M17.64 9.2c0-.64-.06-1.25-.16-1.84H9v3.48h4.84a4.14 4.14 0 0 1-1.8 2.72v2.26h2.92c1.7-1.57 2.68-3.88 2.68-6.62z"/><path fill="#34A853" d="M9 18c2.43 0 4.47-.8 5.96-2.18l-2.92-2.26c-.8.54-1.84.86-3.04.86-2.34 0-4.32-1.58-5.03-3.7H.96v2.33A9 9 0 0 0 9 18z"/><path fill="#FBBC05" d="M3.97 10.71a5.41 5.41 0 0 1 0-3.42V4.96H.96a9 9 0 0 0 0 8.08l3.01-2.33z"/><path fill="#EA4335" d="M9 3.58c1.32 0 2.5.45 3.44 1.35l2.58-2.59C13.46.89 11.43 0 9 0A9 9 0 0 0 .96 4.96l3.01 2.33C4.68 5.16 6.66 3.58 9 3.58z"/></svg>';
  async function irAGoogle(t) {
    t?.classList.add('cargando');
    try {
      s.guardarBorrador();
      const r = await pedir('/cuenta/google/inicio', { metodo: 'POST', cuerpo: {} });
      if (!/^https:\/\/accounts\.google\.com\//.test(r.url)) throw new Error('El servidor respondió algo raro. Intenta más tarde.');
      location.assign(r.url);
    } catch (e) { t?.classList.remove('cargando'); s.tostada(e.message); }
  }
  let vueltaGoogle = null;
  if (location.hash === '#google' || location.hash === '#google-error') {
    vueltaGoogle = location.hash === '#google' ? 'fin' : 'error';
    history.replaceState(null, '', '#cuenta');
  }
  const googleFin = (usuario) => pedir('/cuenta/google/fin', { metodo: 'POST', cuerpo: usuario ? { usuario } : {} });
  // Lo que sigue a Google o al correo: elegir apodo, segundo paso, o adentro.
  async function seguir(v, r, fin) {
    if (r.nueva) return pintarApodo(v, fin);
    if (r.desafio) {
      v.innerHTML = cabecera() + '<section class="seccion cta-caja"></section>';
      return segundoPaso($('.cta-caja', v), r);
    }
    await cargarYo();
    if (!r.cuenta) return entro();
    const sigue = !!s.estado.borrador.texto;
    s.tostada(sigue ? 'Cuenta lista. Tu aviso te estaba esperando.' : 'Cuenta lista. Bienvenida, bienvenido a la cuadra.');
    s.ir(sigue ? 'avisar' : 'yo');
  }
  const APODOS = [['farol', 'quiltro', 'copihue', 'chincol', 'zorzal', 'boldo', 'peumo', 'volantin'], ['atento', 'pulento', 'del.cerro', 'de.la.esquina', 'madrugador', 'tranquilo']];
  const alAzar = (l) => l[crypto.getRandomValues(new Uint32Array(1))[0] % l.length];
  const apodo = () => alAzar(APODOS[0]) + '.' + alAzar(APODOS[1]) + '.' + (10 + crypto.getRandomValues(new Uint32Array(1))[0] % 90);
  function pintarApodo(v, fin) {
    v.innerHTML = cabecera() + '<section class="seccion cta-caja">' + pasos(3) + '<h2>Elige tu apodo</h2><p class="suave">Último paso. No te pedimos tu nombre, y en tus avisos no aparece ni siquiera el apodo.</p>' +
      '<form id="ap-form" class="cta-form"><div class="campo"><label for="ap-u">Apodo</label><input id="ap-u" autocomplete="username" autocapitalize="none" spellcheck="false" required maxlength="32" value="' + esc(apodo()) + '"></div>' +
      '<button class="btn primario grande" type="submit">Crear mi cuenta</button></form><p class="cta-error" role="alert"></p></section>';
    $('#ap-form', v).addEventListener('submit', async (ev) => {
      ev.preventDefault();
      const b = $('.btn', ev.target);
      b.classList.add('cargando');
      try { await seguir(v, await fin($('#ap-u').value.trim()), fin); } catch (e) {
        if (e.codigo === 'google_vencido' || e.codigo === 'correo_vencido' || e.codigo === 'reposo') { carta.olvidar(); pintarAcceso(v); }
        $('.cta-error', v).textContent = e.message;
      } finally { b.classList.remove('cargando'); }
    });
    $('#ap-u', v).select();
  }
  function entro() {
    s.tostada('Entraste a tu cuenta.');
    if (s.estado.borrador.texto) s.ir('avisar'); else s.render('cuenta');
  }

  const pasos = (n) => '<ol class="cta-avance" aria-label="Paso ' + n + ' de 3">' + [1, 2, 3].map((i) => '<li class="' + (i < n ? 'hecho' : i === n ? 'actual' : '') + '"></li>').join('') + '</ol>';

  // ---- Correo: llega un código de 6 números ----
  // Solo el pedido sobrevive si el teléfono recarga la página al volver del correo; la dirección no.
  const carta = {
    leer() { try { const c = JSON.parse(sessionStorage.getItem('sosp.carta')); return c?.vence > Date.now() / 1000 ? c : null; } catch { return null; } },
    guardar(c) { try { sessionStorage.setItem('sosp.carta', JSON.stringify(c)); } catch { /* modo privado */ } },
    olvidar() { try { sessionStorage.removeItem('sosp.carta'); } catch { /* modo privado */ } },
  };
  function formCorreo(caja, alCalzar, principal = true) {
    caja.innerHTML = '<form class="cta-form" id="co-form" novalidate><div class="campo"><label for="co-c">Tu correo</label><input id="co-c" type="email" inputmode="email" autocomplete="email" autocapitalize="none" spellcheck="false" maxlength="254" required placeholder="nombre@correo.cl"></div>' +
      '<button class="btn ' + (principal ? 'primario ' : '') + 'grande" type="submit">' + ic('i-mensaje') + 'Mandarme un código</button></form><p class="cta-error" role="alert"></p>';
    $('#co-form', caja).addEventListener('submit', async (ev) => {
      ev.preventDefault();
      const b = $('.btn', ev.target), correo = $('#co-c', caja).value.trim();
      const mal = (m) => { $('.cta-error', caja).textContent = m; $('#co-c', caja).focus(); };
      if (!/^[^\s@]+@[^\s@]+\.[^\s@]+$/.test(correo)) { mal('Revisa el correo: parece que le falta algo.'); return; }
      b.classList.add('cargando');
      try {
        s.guardarBorrador();
        const r = await pedir('/cuenta/correo/inicio', { metodo: 'POST', cuerpo: { correo } });
        carta.guardar(r);
        if (caja.isConnected) formCodigo(caja, r, alCalzar, correo, principal);
      } catch (e) { mal(e.message); } finally { b.classList.remove('cargando'); }
    });
  }
  function formCodigo(caja, c, alCalzar, correo, principal = true) {
    caja.innerHTML = (principal ? pasos(2) : '') + '<h2>Revisa tu correo</h2><p>Mandamos un código de 6 números' + (correo ? ' a <b class="cta-correo">' + esc(correo) + '</b>' : '') + '. Dura 10 minutos.</p>' +
      '<form class="cta-form" id="cc-form"><div class="campo"><label for="cc-c">Código</label><input id="cc-c" class="cta-codigo num" inputmode="numeric" autocomplete="one-time-code" pattern="[0-9 ]*" maxlength="7" required></div>' +
      '<button class="btn primario grande" type="submit">Seguir</button></form><p class="cta-error" role="alert"></p>' +
      '<p class="suave chico">¿No llega? Mira en spam o en promociones.</p><button class="btn" type="button" id="cc-otro">Usar otro correo o pedir otro código</button>';
    const form = $('#cc-form', caja), campo = $('#cc-c', caja);
    let yendo = false;
    form.addEventListener('submit', async (ev) => {
      ev.preventDefault();
      if (yendo) return;
      const codigo = campo.value.replace(/\s/g, ''), b = $('.btn', form);
      const fin = (usuario) => pedir('/cuenta/correo/fin', { metodo: 'POST', cuerpo: { pedido: c.pedido, codigo, usuario: usuario || null } });
      yendo = true;
      b.classList.add('cargando');
      try {
        const r = await fin();
        if (!r.nueva) carta.olvidar();
        await alCalzar(r, async (u) => { const x = await fin(u); carta.olvidar(); return x; });
      } catch (e) {
        if (e.codigo === 'correo_vencido') { carta.olvidar(); formCorreo(caja, alCalzar, principal); }
        $('.cta-error', caja).textContent = e.message;
        campo.select();
      } finally { yendo = false; b.classList.remove('cargando'); }
    });
    // Al sexto número sigue solo: también cuando el teléfono lo pega por ti.
    campo.addEventListener('input', () => { if (campo.value.replace(/\D/g, '').length === 6) form.requestSubmit(); });
    $('#cc-otro', caja).addEventListener('click', () => { carta.olvidar(); formCorreo(caja, alCalzar, principal); $('#co-c', caja).focus(); });
    campo.focus();
  }

  // ---- Vista #cuenta ----
  let pestana = s.guardado.leer('tuvoCuenta', false) ? 'entrar' : 'crear';
  async function vistaCuenta(v) {
    v.innerHTML = '<section class="seccion" aria-busy="true"><h1>Tu cuenta</h1><p class="suave">Cargando…</p></section>';
    try { await cargarEstado(); } catch (e) { v.innerHTML = s.errorHtml(e); return; }
    await cargarYo();
    if (!ses.estado.disponible) {
      v.innerHTML = cabecera() + '<section class="seccion"><p>' + esc(ses.estado.motivo || 'Las cuentas no están disponibles en este servidor.') + '</p></section>';
      return;
    }
    const vuelta = vueltaGoogle;
    vueltaGoogle = null;
    if (vuelta === 'fin' && ses.estado.google) {
      try { return await seguir(v, await googleFin(), googleFin); } catch (e) { pintarAcceso(v); $('.cta-error', v).textContent = e.message; return; }
    }
    if (ses.yo && !completa()) return pintarProteger(v);
    if (ses.yo) return pintarPanel(v);
    pintarAcceso(v);
    if (vuelta === 'error') $('.cta-error', v).textContent = 'No se pudo entrar con Google. Intenta de nuevo o usa tu correo.';
  }
  const cabecera = () => '<header class="cta-cab"><span class="cta-escudo" aria-hidden="true">' + ic('i-llave') + '</span><div><h1>Tu cuenta</h1>' +
    '<p class="suave">Avisa las veces que haga falta, sube de nivel y haz que tu palabra pese. Leer el mapa y llamar al 133 nunca pide cuenta.</p></div></header>';

  function pintarAcceso(v) {
    const pk = ses.estado.passkeys && passkeysPosibles();
    const google = conGoogle(), correo = ses.estado.correo;
    const nueva = pestana === 'crear';
    v.innerHTML = cabecera() +
      '<section class="seccion cta-caja" id="cta-paso"><h2>' + (nueva ? 'Crea tu cuenta' : 'Entra a tu cuenta') + '</h2>' +
      (google || correo ? '<p class="suave">' + (nueva ? 'Toma un minuto. Si ya tienes una, es el mismo paso y entras al tiro.' : 'Usa lo mismo con que la creaste. Si no tienes una, aquí mismo la creas.') + '</p>'
        : '<p class="franja-aviso">' + ic('i-info') + '<span>Este servidor todavía no tiene activada la entrada con Google ni con correo.</span></p>') +
      (google ? '<button class="btn grande btn-google" type="button" data-cta="google">' + logoGoogle() + 'Continuar con Google</button>' : '') +
      (google && correo ? '<p class="cta-o"><span>o con tu correo</span></p>' : '') +
      '<div class="cta-correo-caja"></div><p class="cta-error" id="cta-mal" role="alert"></p>' +
      (google || correo ? '<p class="nota-privacidad">' + ic('i-escudo') + '<span>No guardamos tu correo ni tu nombre. Queda una huella que no se puede leer, solo para reconocerte cuando vuelvas.</span></p>' +
        '<p class="suave chico">Al crear tu cuenta aceptas los <a href="terminos.html">términos</a> y la <a href="privacidad.html">política de privacidad</a>. Es para mayores de 18 años.</p>' : '') + '</section>' +
      (pk ? '<section class="seccion cta-otras"><h2>¿Ya tienes una passkey?</h2><button class="btn grande" type="button" id="cta-pk">' + ic('i-llave') + 'Entrar con passkey</button><p class="cta-error" id="cta-pk-mal" role="alert"></p>' +
        '<details class="cta-rec"><summary>Perdí mi acceso</summary><p class="suave chico">Usa uno de tus códigos de recuperación. Te dejará crear una passkey nueva en este equipo.</p>' +
        '<form id="cta-recuperar" class="cta-form"><div class="campo"><label for="cta-ru">Apodo</label><input id="cta-ru" autocomplete="username" autocapitalize="none" spellcheck="false" required maxlength="40"></div>' +
        '<div class="campo"><label for="cta-rc">Código de recuperación</label><input id="cta-rc" autocomplete="off" autocapitalize="characters" spellcheck="false" required></div><button class="btn" type="submit">Recuperar mi cuenta</button><p class="cta-error" id="cta-rec-error" role="alert"></p></form></details></section>' : '');
    if (!nueva) {
      $('#cta-paso', v).insertAdjacentHTML('beforeend', '<details class="cta-rec"><summary>Entrar con contraseña</summary><p class="suave chico">Solo para cuentas que ya tienen una, como las de quienes administran.</p>' +
        '<form id="cta-entrar" class="cta-form"><div class="campo"><label for="cta-u">Apodo</label><input id="cta-u" autocomplete="username" autocapitalize="none" spellcheck="false" required maxlength="40"></div>' +
        '<div class="campo"><label for="cta-c">Contraseña</label><input id="cta-c" type="password" autocomplete="current-password" required></div><button class="btn" type="submit">Seguir</button><p class="cta-error" id="cta-c-mal" role="alert"></p></form></details>');
      $('#cta-entrar', v).addEventListener('submit', async (ev) => {
        ev.preventDefault();
        try {
          segundoPaso($('#cta-paso', v), await pedir('/sesion/contrasena', { metodo: 'POST', cuerpo: { usuario: $('#cta-u').value.trim(), contrasena: $('#cta-c').value } }));
        } catch (e) { $('#cta-c-mal').textContent = e.message; }
      });
    }
    if (correo) {
      const sitio = $('.cta-correo-caja', v), viva = carta.leer();
      const calzo = (r, fin) => seguir(v, r, fin);
      if (viva) formCodigo(sitio, viva, calzo); else formCorreo(sitio, calzo);
    }
    const mal = (m) => { $('#cta-pk-mal', v).textContent = m; };
    $('#cta-pk', v)?.addEventListener('click', async () => {
      try {
        const ini = await pedir('/sesion/passkey/inicio', { metodo: 'POST', cuerpo: {} });
        const c = await navigator.credentials.get(paraPedir(ini.opciones));
        await pedir('/sesion/passkey/fin', { metodo: 'POST', cuerpo: { ceremonia: ini.ceremonia, credencial: credencial(c) } });
        await cargarYo(); entro();
      } catch (e) { mal(errPasskey(e)); }
    });
    $('#cta-recuperar', v)?.addEventListener('submit', async (ev) => {
      ev.preventDefault();
      try {
        await pedir('/sesion/recuperacion', { metodo: 'POST', cuerpo: { usuario: $('#cta-ru').value.trim(), codigo: $('#cta-rc').value.trim() } });
        await cargarYo();
        pintarProteger(v);
      } catch (e) { $('#cta-rec-error').textContent = e.message; }
    });
  }

  function segundoPaso(caja, r) {
    const m = r.metodos || [];
    caja.innerHTML = '<h2>Segundo paso</h2><p class="suave">Confirma que eres tú.</p>' +
      (m.includes('passkey') && passkeysPosibles() ? '<button class="btn primario grande" type="button" id="sf-pk">' + ic('i-llave') + 'Usar mi passkey</button>' : '') +
      (m.includes('totp') ? '<form id="sf-totp" class="cta-form"><div class="campo"><label for="sf-c">Código de 6 dígitos de tu app</label><input id="sf-c" inputmode="numeric" autocomplete="one-time-code" maxlength="8" required></div><button class="btn grande" type="submit">Entrar</button></form>' : '') +
      '<details class="cta-rec"><summary>Perdí mi teléfono: usar un código de recuperación</summary><form id="sf-rec" class="cta-form"><div class="campo"><label for="sf-r">Código de recuperación</label><input id="sf-r" autocomplete="off" autocapitalize="characters" spellcheck="false" required></div><button class="btn" type="submit">Entrar</button></form></details>' +
      '<p class="cta-error" role="alert"></p>';
    const mal = (x) => { $('.cta-error', caja).textContent = x; };
    const entrar = async (cuerpo) => { await pedir('/sesion/segundo-factor', { metodo: 'POST', cuerpo: { desafio: r.desafio, ...cuerpo } }); await cargarYo(); entro(); };
    $('#sf-pk', caja)?.addEventListener('click', async () => {
      try {
        const ini = await pedir('/sesion/passkey/inicio', { metodo: 'POST', cuerpo: { desafio: r.desafio } });
        const c = await navigator.credentials.get(paraPedir(ini.opciones));
        await pedir('/sesion/passkey/fin', { metodo: 'POST', cuerpo: { ceremonia: ini.ceremonia, credencial: credencial(c) } });
        await cargarYo(); entro();
      } catch (e) { mal(errPasskey(e)); }
    });
    $('#sf-totp', caja)?.addEventListener('submit', async (ev) => { ev.preventDefault(); try { await entrar({ codigo: $('#sf-c').value.trim() }); } catch (e) { mal(e.message); } });
    $('#sf-rec', caja)?.addEventListener('submit', async (ev) => { ev.preventDefault(); try { await entrar({ recuperacion: $('#sf-r').value.trim() }); } catch (e) { mal(e.message); } });
    ($('#sf-pk', caja) || $('#sf-c', caja))?.focus();
  }

  // Cuenta recién creada: falta el segundo factor.
  function pintarProteger(v) {
    const pk = ses.estado?.passkeys && passkeysPosibles();
    const recupera = ses.yo?.estado === 'activa';
    // El TOTP es un segundo factor: sin contraseña no hay primero.
    const conTotp = !recupera && ses.yo?.con_contrasena;
    v.innerHTML = cabecera() + '<section class="seccion cta-caja">' + (recupera
      ? '<h2>Crea una passkey nueva</h2><p class="suave">Tu código funcionó. Tienes 30 minutos para terminar. Después quita la passkey del equipo perdido en «Cómo entras».</p>'
      : '<h2>Protege tu cuenta</h2><p class="suave">Elige cómo confirmarás que eres tú cada vez que entres.</p>') +
      (!pk && !conTotp ? '<p class="franja-aviso">' + ic('i-info') + '<span>Este equipo no admite passkeys. Ábrelo en un navegador que sí las admita.</span></p>' : '') + '<div class="cta-opciones">' +
      (pk ? '<button class="cta-opcion" type="button" id="pr-pk"><span class="cta-escudo">' + ic('i-llave') + '</span><span><b>Passkey</b><span class="suave chico">Con tu huella, cara o PIN del teléfono. No se puede robar con un link falso. Recomendada.</span></span></button>' : '') +
      (conTotp ? '<button class="cta-opcion" type="button" id="pr-totp"><span class="cta-escudo">' + ic('i-reloj') + '</span><span><b>App de códigos</b><span class="suave chico">Google Authenticator, Aegis, 2FAS u otra. Un código nuevo cada 30 segundos.</span></span></button>' : '') +
      '</div><p class="cta-error" role="alert"></p></section>';
    const caja = $('.cta-caja', v);
    const mal = (x) => { $('.cta-error', caja).textContent = x; };
    $('#pr-pk', v)?.addEventListener('click', async () => { try { const r = await crearPasskey(); await cargarYo(); mostrarCodigos(v, r.codigos, !recupera); } catch (e) { mal(errPasskey(e)); } });
    $('#pr-totp', v)?.addEventListener('click', () => configurarTotp(caja, async (r) => { await cargarYo(); mostrarCodigos(v, r.codigos, true); }).catch((e) => mal(e.message)));
  }
  async function configurarTotp(caja, alTerminar) {
    const ini = await conRefuerzo(() => pedir('/cuenta/totp/inicio', { metodo: 'POST', cuerpo: {} }));
    const qr = window.SOSP_QR?.QR?.svg ? window.SOSP_QR.QR.svg(ini.uri, { clase: 'cta-qr', etiqueta: 'Código QR para tu app de códigos' }) : '';
    caja.innerHTML = '<h2>Conecta tu app de códigos</h2><ol class="cta-pasos"><li>Abre tu app y toca agregar.</li><li>Escanea el código o escribe la clave.</li><li>Escribe el código de 6 dígitos que te muestre.</li></ol>' +
      '<div class="cta-totp">' + qr + '<div><p class="chico suave">Clave para escribir a mano</p><p class="cta-secreto num">' + esc(ini.secreto) + '</p>' +
      '<a class="btn" href="' + esc(ini.uri) + '">' + ic('i-llave') + 'Abrir en la app de este teléfono</a></div></div>' +
      '<form id="tt-form" class="cta-form"><div class="campo"><label for="tt-c">Código de 6 dígitos</label><input id="tt-c" inputmode="numeric" autocomplete="one-time-code" maxlength="8" required></div><button class="btn primario grande" type="submit">Activar</button></form><p class="cta-error" role="alert"></p>';
    $('#tt-form', caja).addEventListener('submit', async (ev) => {
      ev.preventDefault();
      try { const r = await pedir('/cuenta/totp/fin', { metodo: 'POST', cuerpo: { codigo: $('#tt-c').value.trim() } }); await alTerminar(r); } catch (e) { $('.cta-error', caja).textContent = e.message; }
    });
    $('#tt-c', caja).focus();
  }
  function mostrarCodigos(v, codigos, registro = false) {
    if (!codigos?.length) { s.render('cuenta'); return; }
    const txt = 'Códigos de recuperación de SOSpechoso (' + (ses.yo?.usuario || '') + ')\nCada uno sirve una sola vez.\n\n' + codigos.join('\n');
    v.innerHTML = cabecera() + '<section class="seccion cta-caja">' + '<h2>Guarda tus códigos de recuperación</h2>' +
      '<p class="suave">Si pierdes el teléfono, ' + (ses.yo?.con_contrasena ? 'cada código te deja entrar una vez, junto con tu contraseña' : 'cada código te deja entrar una vez') + '. Guárdalos fuera del teléfono: en papel o en tu gestor de contraseñas. No los volveremos a mostrar.</p>' +
      '<ol class="cta-codigos num">' + codigos.map((c) => '<li>' + esc(c) + '</li>').join('') + '</ol>' +
      '<div class="cta-fila"><button class="btn" type="button" id="cd-copiar">' + ic('i-compartir') + 'Copiar</button><button class="btn" type="button" id="cd-bajar">Descargar .txt</button></div>' +
      '<label class="ajuste"><span><b>Los guardé en un lugar seguro</b></span><input type="checkbox" role="switch" class="interruptor" id="cd-ok"></label>' +
      '<button class="btn primario grande" type="button" id="cd-listo" disabled>Listo</button></section>';
    $('#cd-copiar', v).addEventListener('click', async () => { try { await navigator.clipboard.writeText(txt); s.tostada('Códigos copiados.'); } catch { s.tostada('No se pudo copiar desde aquí.'); } });
    $('#cd-bajar', v).addEventListener('click', () => { const a = document.createElement('a'); a.href = URL.createObjectURL(new Blob([txt], { type: 'text/plain' })); a.download = 'sospechoso-codigos.txt'; a.click(); setTimeout(() => URL.revokeObjectURL(a.href), 2000); });
    $('#cd-ok', v).addEventListener('change', (e) => { $('#cd-listo', v).disabled = !e.target.checked; });
    $('#cd-listo', v).addEventListener('click', () => {
      if (!registro) { s.render('cuenta'); return; }
      const sigue = !!s.estado.borrador.texto;
      s.tostada(sigue ? 'Cuenta lista. Tu aviso te estaba esperando.' : 'Cuenta lista. Bienvenida, bienvenido a la cuadra.');
      s.ir(sigue ? 'avisar' : 'yo');
    });
  }

  // Sesión completa: métodos, sesiones y peligro.
  async function pintarPanel(v) {
    const y = ses.yo;
    const roles = (y.roles || []).map((r) => '<span class="estado">' + esc(r.nombre || r.rol || r) + (r.alcance && r.alcance !== 'instancia' ? ' · ' + esc(r.alcance) : '') + '</span>').join('');
    v.innerHTML = cabecera() +
      '<section class="seccion cta-yo"><div class="cta-fila"><span class="cta-escudo">' + ic('i-yo') + '</span><div><h2>' + esc(y.usuario) + '</h2><p class="suave chico">Entraste con ' + (y.sesion?.con_passkey ? 'passkey' : y.sesion?.metodo === 'google' ? 'Google' : y.sesion?.metodo === 'correo' ? 'un código al correo' : 'contraseña y código') + ' · cuenta creada el ' + fecha(y.creada) + '</p></div></div>' +
      (roles ? '<div class="estados">' + roles + '</div>' : '') + '<div class="cta-fila"><a class="btn primario" href="#yo">Ver mi nivel</a><button class="btn" type="button" data-accion="ver-niveles">Cómo subir de nivel</button></div>' +
      (tiene('ver_personas') || tiene('ver_auditoria') ? '<a class="btn" href="#admin">' + ic('i-escudo') + 'Administración</a>' : '') + '</section>' +
      (invitacion ? '<section class="seccion"><h2>Te invitaron a un cargo</h2><p class="suave">Necesitas una passkey en esta cuenta. El enlace sirve una sola vez.</p><button class="btn primario" type="button" data-cta="enrolar">Recibir el cargo</button></section>' : '') +
      '<section class="seccion"><h2>Cómo entras</h2>' +
      '<div class="cta-lista">' + (y.google ? '<div class="cta-item"><span class="cta-escudo claro">' + logoGoogle() + '</span><span><b>Google</b><span class="suave chico">Conectado. No sabemos tu correo.</span></span></div>' : '') +
      (y.correo ? '<div class="cta-item"><span class="cta-escudo">' + ic('i-mensaje') + '</span><span><b>Correo</b><span class="suave chico">Entras con un código. No guardamos tu dirección.</span></span></div>' : '') + (y.passkeys || []).map((p) => '<div class="cta-item"><span class="cta-escudo">' + ic('i-llave') + '</span><span><b>Passkey · ' + esc(p.nombre) + '</b><span class="suave chico">Creada ' + fecha(p.creada) + (p.ultimo_uso ? ' · usada ' + fecha(p.ultimo_uso) : '') + (p.sincronizada ? ' · sincronizada' : '') + '</span></span><button class="btn icono" type="button" data-cta-borrar-pk="' + p.id + '" aria-label="Quitar passkey ' + esc(p.nombre) + '">' + ic('i-x') + '</button></div>').join('') +
      '<div class="cta-item"><span class="cta-escudo">' + ic('i-reloj') + '</span><span><b>Verificación en dos pasos (2FA)</b><span class="suave chico">' + (y.totp ? 'Activa, con tu app de códigos' : 'Al entrar, pide además un código de Google Authenticator, Aegis u otra app') + '</span></span>' + (y.totp ? '<button class="btn" type="button" data-cta="quitar-totp">Quitar</button>' : '<button class="btn" type="button" data-cta="totp">Activar</button>') + '</div>' +
      '<div class="cta-item"><span class="cta-escudo">' + ic('i-info') + '</span><span><b>Códigos de recuperación</b><span class="suave chico">Te quedan ' + (y.codigos_restantes ?? 0) + '</span></span><button class="btn" type="button" data-cta="codigos">Generar nuevos</button></div></div>' +
      (passkeysPosibles() && ses.estado?.passkeys ? '<button class="btn primario" type="button" data-cta="passkey">' + ic('i-llave') + 'Agregar passkey en este equipo</button>' : '') +
      (y.con_contrasena ? '<details class="cta-rec"><summary>Cambiar contraseña</summary><form id="cta-cambio" class="cta-form"><div class="campo"><label for="cta-nueva">Contraseña nueva</label><input id="cta-nueva" type="password" autocomplete="new-password" minlength="12" required></div><button class="btn" type="submit">Cambiar</button></form></details>' : '') +
      '</section><section class="seccion" id="cta-sesiones" aria-busy="true"><h2>Dónde está abierta</h2><p class="suave">Cargando…</p></section>' +
      '<section class="seccion"><h2>Salir</h2><div class="cta-fila"><button class="btn" type="button" data-cta="salir">Cerrar sesión aquí</button><button class="btn peligro" type="button" data-cta="borrar">Borrar mi cuenta</button></div></section>';
    pintarSesiones();
    $('#cta-cambio', v)?.addEventListener('submit', async (ev) => {
      ev.preventDefault();
      try { await conRefuerzo(() => pedir('/cuenta/contrasena', { metodo: 'PUT', cuerpo: { nueva: $('#cta-nueva').value } })); s.tostada('Contraseña cambiada. Se cerraron tus otras sesiones.'); s.render('cuenta'); } catch (e) { if (e.message !== 'cancelado') s.tostada(e.message); }
    });
  }
  async function pintarSesiones() {
    const caja = $('#cta-sesiones');
    if (!caja) return;
    try {
      const d = await pedir('/cuenta/sesiones');
      const lista = d.sesiones || d || [];
      caja.removeAttribute('aria-busy');
      caja.innerHTML = '<h2>Dónde está abierta</h2><div class="cta-lista">' + lista.map((x) => '<div class="cta-item"><span class="cta-escudo">' + ic(x.canal === 'app' ? 'i-fono' : 'i-mapa') + '</span><span><b>' + esc(x.agente || (x.canal === 'app' ? 'App' : 'Navegador')) + (x.actual ? ' · este equipo' : '') + '</b><span class="suave chico">' + esc(x.metodo) + ' · última vez ' + fecha(x.ultimo_uso) + (x.origen ? ' · ' + esc(x.origen) : '') + '</span></span>' + (x.actual ? '' : '<button class="btn" type="button" data-cta-cerrar="' + x.id + '">Cerrar</button>') + '</div>').join('') + '</div>' +
        (lista.length > 1 ? '<button class="btn" type="button" data-cta="cerrar-otras">Cerrar todas las demás</button>' : '');
    } catch (e) { caja.innerHTML = '<h2>Dónde está abierta</h2><p class="suave">' + esc(e.message) + '</p>'; }
  }

  async function accion(t) {
    const a = t.dataset.cta;
    try {
      if (a === 'google') { await irAGoogle(t); return; }
      if (a === 'passkey') { await crearPasskey(); s.tostada('Passkey agregada.'); }
      else if (a === 'totp') { const sec = t.closest('.seccion'); await configurarTotp(sec, async (r) => { await cargarYo(); if (r.codigos) mostrarCodigos($('#vista'), r.codigos); else s.render('cuenta'); }); return; }
      else if (a === 'quitar-totp') { await conRefuerzo(() => pedir('/cuenta/totp', { metodo: 'DELETE' })); s.tostada('App de códigos quitada.'); }
      else if (a === 'codigos') { const r = await conRefuerzo(() => pedir('/cuenta/recuperacion', { metodo: 'POST', cuerpo: {} })); await cargarYo(); mostrarCodigos($('#vista'), r.codigos); return; }
      else if (a === 'cerrar-otras') { await pedir('/cuenta/sesiones', { metodo: 'DELETE' }); s.tostada('Cerraste las demás sesiones.'); }
      else if (a === 'salir') { pestana = 'entrar'; await pedir('/sesion', { metodo: 'DELETE' }); ses.yo = null; ses.csrf = null; ses.token = null; s.guardado.escribir('sesion', null); s.tostada('Saliste de tu cuenta.'); }
      else if (a === 'enrolar') { const r = await conRefuerzo(() => pedir('/admin/enrolar', { metodo: 'POST', cuerpo: { token: invitacion } })); invitacion = null; s.tostada('Ahora tienes el cargo: ' + r.nombre + '.'); }
      else if (a === 'borrar') { confirmarBorrado(); return; }
      s.render('cuenta');
    } catch (e) { if (e.message !== 'cancelado') s.tostada(a === 'passkey' ? errPasskey(e) : e.message); }
  }
  function confirmarBorrado() {
    const usuario = ses.yo?.usuario || '';
    const igual = (t) => t.trim().toLowerCase() === usuario.toLowerCase();
    s.abrirHoja('<header><h2 id="hoja-titulo">¿Borrar tu cuenta?</h2><button class="btn icono" type="button" data-cerrar aria-label="Cerrar">' + ic('i-x') + '</button></header>' +
      '<p>Tu cuenta deja de funcionar ahora y se cierra en todos tus aparatos. <b>En 7 días se borra para siempre.</b> Si te arrepientes, entra antes y se cancela solo.</p>' +
      '<p class="suave">Se borran tu usuario, tus métodos de acceso y tus cargos. Tus avisos siguen siendo anónimos y no se tocan.' + (ses.yo?.google || ses.yo?.correo ? ' Con el mismo ' + (ses.yo.google ? 'Google' : 'correo') + ' no podrás crear otra por 30 días.' : '') + '</p>' +
      '<form id="cta-borrar" class="cta-form"><div class="campo"><label for="cta-borrar-u">Escribe tu nombre de usuario: <b class="cta-calce">' + esc(usuario) + '</b></label><input id="cta-borrar-u" type="text" autocomplete="off" autocapitalize="none" autocorrect="off" spellcheck="false" maxlength="40" required></div>' +
      '<p class="cta-error" role="alert"></p>' +
      '<div class="cta-fila"><button class="btn" type="button" data-cerrar>Cancelar</button><button class="btn peligro" type="submit" id="cta-borrar-si" disabled>Borrar mi cuenta</button></div></form>');
    const campo = $('#cta-borrar-u');
    const boton = $('#cta-borrar-si');
    const error = $('#cta-borrar .cta-error');
    campo.addEventListener('input', () => { boton.disabled = !igual(campo.value); });
    $('#cta-borrar').addEventListener('submit', async (ev) => {
      ev.preventDefault();
      if (!igual(campo.value)) return;
      boton.disabled = true;
      try {
        await conRefuerzo(() => pedir('/cuenta/borrar', { metodo: 'POST', cuerpo: { usuario: campo.value.trim() } }));
        s.cerrarHoja();
        ses.yo = null;
        s.tostada('Listo. Tu cuenta se borra en 7 días. Si entras antes, se cancela.');
        s.render('cuenta');
      } catch (e) {
        if (error.isConnected) { error.textContent = e.message === 'cancelado' ? '' : e.message; boton.disabled = false; } else if (e.message !== 'cancelado') s.tostada(e.message);
      }
    });
  }

  // ---- Vista #admin ----
  let matriz = null;
  async function vistaAdmin(v) {
    v.innerHTML = '<section class="seccion" aria-busy="true"><h1>Administración</h1><p class="suave">Cargando…</p></section>';
    await cargarYo();
    if (!completa() || !(tiene('ver_personas') || tiene('ver_auditoria'))) {
      v.innerHTML = '<section class="seccion"><h1>Administración</h1><p>Esta sección es para quien administra, modera o audita. <a href="#cuenta">Entra a tu cuenta</a>.</p></section>';
      return;
    }
    try { matriz = matriz || (await pedir('/identidad/matriz')); } catch { matriz = { roles: [] }; }
    v.innerHTML = '<header class="cta-cab"><span class="cta-escudo" aria-hidden="true">' + ic('i-escudo') + '</span><div><h1>Administración</h1><p class="suave">Ningún rol se da con una sola persona: quien lo pide no puede aprobarlo. Todo queda en el registro.</p></div></header>' +
      (tiene('aprobar_roles') ? '<section class="seccion" id="ad-sol"><h2>Por aprobar</h2><p class="suave">Cargando…</p></section>' : '') +
      (tiene('asignar_roles') ? '<section class="seccion"><h2>Pedir un rol para alguien</h2><form id="ad-pedir" class="cta-form"><div class="campo"><label for="ad-u">Usuario</label><input id="ad-u" required autocapitalize="none"></div>' +
        '<div class="campo"><label for="ad-r">Rol</label><select id="ad-r">' + (matriz.roles || []).map((r) => '<option value="' + esc(r.clave) + '">' + esc(r.nombre) + '</option>').join('') + '</select></div>' +
        '<div class="campo"><label for="ad-a">Comuna</label><input id="ad-a" placeholder="Por ejemplo, Ñuñoa"><span class="suave chico">Obligatoria para operación municipal, opcional para cuentas oficiales. En los demás roles, déjala vacía.</span></div>' +
        '<div class="campo"><label for="ad-e">Nombre de la institución</label><input id="ad-e" maxlength="60"><span class="suave chico">Solo para cuentas oficiales.</span></div>' +
        '<div class="campo"><label for="ad-v">Vence en días (opcional)</label><input id="ad-v" type="number" min="1" max="730" inputmode="numeric"></div>' +
        '<button class="btn primario" type="submit">Pedir</button></form></section>' : '') +
      (tiene('ver_personas') ? '<section class="seccion"><h2>Personas</h2><form id="ad-buscar" class="cta-fila"><input id="ad-q" placeholder="Buscar usuario" aria-label="Buscar usuario"><button class="btn" type="submit">Buscar</button></form><div id="ad-personas" class="cta-lista"></div></section>' : '') +
      (tiene('ver_auditoria') ? '<section class="seccion" id="ad-aud"><h2>Registro de auditoría</h2><p class="suave">Cargando…</p></section>' : '');
    pintarSolicitudes(); pintarAuditoria(); buscarPersonas('');
    $('#ad-pedir', v)?.addEventListener('submit', async (ev) => {
      ev.preventDefault();
      const dias = Number($('#ad-v').value) || null;
      try {
        const r = await conRefuerzo(() => pedir('/admin/roles', { metodo: 'POST', cuerpo: { usuario: $('#ad-u').value.trim(), rol: $('#ad-r').value, alcance: $('#ad-a').value.trim() ? 'comuna:' + $('#ad-a').value.trim() : null, etiqueta: $('#ad-e').value.trim() || null, vence_dias: dias } }));
        s.tostada(r.mensaje || 'Pedido. Otra persona tiene que aprobarlo.'); pintarSolicitudes(); ev.target.reset();
      } catch (e) { if (e.message !== 'cancelado') s.tostada(e.message); }
    });
    $('#ad-buscar', v)?.addEventListener('submit', (ev) => { ev.preventDefault(); buscarPersonas($('#ad-q').value.trim()); });
  }
  async function pintarSolicitudes() {
    const caja = $('#ad-sol');
    if (!caja) return;
    try {
      const d = await pedir('/admin/solicitudes');
      const l = d.solicitudes || [];
      caja.innerHTML = '<h2>Por aprobar</h2>' + (l.length ? '<div class="cta-lista">' + l.map((x) => '<div class="cta-item"><span class="cta-escudo">' + ic('i-escudo') + '</span><span><b>' + esc(x.usuario) + ' · ' + esc(nombreRol(x.rol)) + '</b><span class="suave chico">' + (x.alcance && x.alcance !== 'instancia' ? esc(x.alcance) + ' · ' : '') + 'pidió ' + esc(x.pedido_por || '—') + ' · ' + fecha(x.creado) + '</span></span>' +
        (x.puedes_aprobar ? '<span class="cta-fila"><button class="btn" type="button" data-ad-rechazar="' + x.id + '">Rechazar</button><button class="btn primario" type="button" data-ad-aprobar="' + x.id + '">Aprobar</button></span>' : '<span class="suave chico">Necesita a otra persona</span>') + '</div>').join('') + '</div>' : '<p class="suave">Nada pendiente.</p>');
    } catch (e) { caja.innerHTML = '<h2>Por aprobar</h2><p class="suave">' + esc(e.message) + '</p>'; }
  }
  const nombreRol = (k) => (matriz?.roles || []).find((r) => r.clave === k)?.nombre || k;
  async function buscarPersonas(q) {
    const caja = $('#ad-personas');
    if (!caja) return;
    try {
      const d = await pedir('/admin/personas' + (q ? '?q=' + encodeURIComponent(q) : ''));
      caja.innerHTML = (d.personas || []).map((p) => '<div class="cta-item"><span class="cta-escudo">' + ic('i-yo') + '</span><span><b>' + esc(p.usuario) + '</b><span class="suave chico">' + esc(p.estado) + (p.con_passkey ? ' · con passkey' : '') + ' · desde ' + fecha(p.creada) + '</span>' +
        '<span class="estados">' + (p.roles || []).map((r) => '<span class="estado">' + esc(nombreRol(r.rol || r)) + (tiene('revocar_roles') && r.id ? ' <button class="cta-x" type="button" data-ad-revocar="' + r.id + '" aria-label="Quitar ' + esc(nombreRol(r.rol)) + ' a ' + esc(p.usuario) + '">×</button>' : '') + '</span>').join('') + '</span></span></div>').join('') || '<p class="suave">Sin resultados.</p>';
    } catch (e) { caja.innerHTML = '<p class="suave">' + esc(e.message) + '</p>'; }
  }
  async function pintarAuditoria() {
    const caja = $('#ad-aud');
    if (!caja) return;
    try {
      const d = await pedir('/admin/auditoria?limite=30');
      const filas = d.filas || [];
      caja.removeAttribute('aria-busy');
      caja.innerHTML = '<h2>Registro de auditoría</h2><p class="suave chico">Cada fila está encadenada a la anterior: si alguien la cambia, la verificación falla.</p>' +
        (tiene('verificar_auditoria') ? '<button class="btn" type="button" data-ad-verificar>' + ic('i-escudo') + 'Verificar la cadena</button>' : '') +
        '<ol class="cta-aud">' + filas.map((f) => '<li><span class="num chico">' + fecha(f.creado || f.cuando || f.t) + '</span> <b>' + esc(f.accion || f.evento || '') + '</b> <span class="suave chico">' + esc(f.actor || f.usuario || '') + '</span></li>').join('') + '</ol>';
    } catch (e) { caja.innerHTML = '<h2>Registro de auditoría</h2><p class="suave">' + esc(e.message) + '</p>'; }
  }
  async function accionAdmin(t) {
    try {
      if (t.dataset.adAprobar) { await conRefuerzo(() => pedir('/admin/solicitudes/' + t.dataset.adAprobar + '/aprobar', { metodo: 'POST', cuerpo: {} })); s.tostada('Rol aprobado.'); }
      else if (t.dataset.adRechazar) { await pedir('/admin/solicitudes/' + t.dataset.adRechazar + '/rechazar', { metodo: 'POST', cuerpo: {} }); s.tostada('Solicitud rechazada.'); }
      else if (t.dataset.adRevocar) { await conRefuerzo(() => pedir('/admin/roles/' + t.dataset.adRevocar, { metodo: 'DELETE' })); s.tostada('Rol quitado.'); buscarPersonas($('#ad-q')?.value.trim() || ''); }
      else if (t.dataset.adVerificar !== undefined) { const r = await pedir('/admin/auditoria/verificar'); s.tostada(r.ok === false || r.valida === false ? 'La cadena NO calza: revisa el registro.' : 'La cadena está íntegra.'); return; }
      pintarSolicitudes(); pintarAuditoria();
    } catch (e) { if (e.message !== 'cancelado') s.tostada(e.message); }
  }

  document.addEventListener('click', (e) => {
    const t = e.target.closest?.('[data-cta],[data-cta-borrar-pk],[data-cta-cerrar],[data-ad-aprobar],[data-ad-rechazar],[data-ad-revocar],[data-ad-verificar]');
    if (!t) return;
    if (t.dataset.cta) { accion(t); return; }
    if (t.dataset.ctaBorrarPk) { conRefuerzo(() => pedir('/cuenta/passkeys/' + t.dataset.ctaBorrarPk, { metodo: 'DELETE' })).then(() => { s.tostada('Passkey quitada.'); s.render('cuenta'); }, (er) => { if (er.message !== 'cancelado') s.tostada(er.message); }); return; }
    if (t.dataset.ctaCerrar) { pedir('/cuenta/sesiones/' + t.dataset.ctaCerrar, { metodo: 'DELETE' }).then(pintarSesiones, (er) => s.tostada(er.message)); return; }
    accionAdmin(t);
  });

  let entradaAdmin = false;
  function pintarEntradaAdmin() {
    if (entradaAdmin || !(tiene('ver_personas') || tiene('ver_auditoria'))) return;
    entradaAdmin = true;
    s.entradas.push({ donde: 'yo', id: 'admin', titulo: 'Administración', texto: 'Roles con doble aprobación y registro de auditoría.', icono: 'i-escudo', href: '#admin', orden: 4 });
  }
  s.entradas.push({ donde: 'yo', id: 'cuenta', titulo: 'Mi cuenta', texto: 'Crear, entrar, cerrar sesión y cómo proteges tu acceso.', icono: 'i-llave', href: '#cuenta', orden: 3 });
  s.vistas.cuenta = vistaCuenta;
  s.vistas.admin = vistaAdmin;
  s.cuenta = {
    pedir, conRefuerzo, irAGoogle, logoGoogle, conGoogle,
    yo: () => (completa() ? ses.yo : null),
    estado: () => ses.estado,
    abrir(p) { pestana = p; s.ir('cuenta'); },
  };
  // Se sabe antes de abrir la puerta si hay que invitar a crear cuenta.
  s.cuenta.preparada = Promise.allSettled([cargarEstado(), !s.enTauri || ses.token ? cargarYo() : null]);
  s.esperas.push(s.cuenta.preparada);
});
