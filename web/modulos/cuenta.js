// Cuenta, MFA y administración (vistas #cuenta y #admin).
// La app funciona sin cuenta; la cuenta es para cargos: directiva de junta,
// moderación, municipio, cuenta oficial. Web: cookie HttpOnly + cabecera CSRF.
// APK: token en cabecera x-sosp-sesion. Passkeys con WebAuthn; códigos TOTP.
(window.SOSP_MODULOS = window.SOSP_MODULOS || []).push(function (s) {
  const { $, esc, ic } = s;
  const ses = { csrf: null, token: s.enTauri ? s.guardado.leer('sesion', null) : null, yo: null, estado: null };
  const fecha = (t) => (t ? new Date(t * 1000).toLocaleString('es-CL', { dateStyle: 'short', timeStyle: 'short' }) : '—');
  const passkeysPosibles = () => !!window.PublicKeyCredential && !!navigator.credentials;

  async function pedir(ruta, { metodo = 'GET', cuerpo } = {}) {
    const h = {};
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
    try { ses.yo = await pedir('/cuenta'); } catch { ses.yo = null; }
    pintarEntradaAdmin();
    return ses.yo;
  }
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
      s.abrirHoja('<header><h2 id="hoja-titulo">Confirma que eres tú</h2><button class="btn icono" type="button" data-cerrar aria-label="Cerrar">' + ic('i-x') + '</button></header>' +
        '<p class="suave">' + esc(motivo || 'Por seguridad, confírmalo antes de seguir.') + '</p>' +
        (conPk ? '<button class="btn primario grande" type="button" id="rf-pk">' + ic('i-llave') + 'Usar mi passkey</button>' : '') +
        (conCodigo ? '<form id="rf-form" class="cta-form"><div class="campo"><label for="rf-cod">Código de tu app</label><input id="rf-cod" inputmode="numeric" autocomplete="one-time-code" maxlength="8" required></div><button class="btn" type="submit">Confirmar</button></form>' : '') +
        (!conPk && !conCodigo ? '<p>Esta acción pide una passkey y tu cuenta no tiene una en este equipo. Agrégala primero.</p>' : '') +
        '<p class="cta-error" id="rf-error" role="alert"></p>');
      const hoja = $('#hoja');
      const mal = (m) => { $('#rf-error').textContent = m; };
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

  // ---- Vista #cuenta ----
  let pestana = 'entrar';
  async function vistaCuenta(v) {
    v.innerHTML = '<section class="seccion" aria-busy="true"><h1>Tu cuenta</h1><p class="suave">Cargando…</p></section>';
    try { ses.estado = ses.estado || (await pedir('/cuenta/estado')); } catch (e) { v.innerHTML = s.errorHtml(e); return; }
    await cargarYo();
    if (!ses.estado.disponible) {
      v.innerHTML = cabecera() + '<section class="seccion"><p>' + esc(ses.estado.motivo || 'Las cuentas no están disponibles en este servidor.') + '</p></section>';
      return;
    }
    if (ses.yo && !completa()) return pintarProteger(v);
    if (ses.yo) return pintarPanel(v);
    pintarAcceso(v);
  }
  const cabecera = () => '<header class="cta-cab"><span class="cta-escudo" aria-hidden="true">' + ic('i-llave') + '</span><div><h1>Tu cuenta</h1>' +
    '<p class="suave">La app funciona sin cuenta. Créala solo si tienes un cargo: directiva de la junta, moderación, municipio o cuenta oficial.</p></div></header>';

  function pintarAcceso(v) {
    const pk = ses.estado.passkeys && passkeysPosibles();
    v.innerHTML = cabecera() +
      '<nav class="pestanas" aria-label="Cuenta"><a href="#cuenta" data-cta-tab="entrar" ' + (pestana === 'entrar' ? 'aria-current="page"' : '') + '>Entrar</a><a href="#cuenta" data-cta-tab="crear" ' + (pestana === 'crear' ? 'aria-current="page"' : '') + '>Crear cuenta</a></nav>' +
      (pestana === 'entrar'
        ? '<section class="seccion cta-caja" id="cta-paso">' +
          (pk ? '<button class="btn primario grande" type="button" id="cta-pk">' + ic('i-llave') + 'Entrar con passkey</button><p class="cta-o"><span>o con tu usuario</span></p>' : '') +
          '<form id="cta-entrar" class="cta-form"><div class="campo"><label for="cta-u">Usuario</label><input id="cta-u" autocomplete="username" autocapitalize="none" spellcheck="false" required maxlength="40"></div>' +
          '<div class="campo"><label for="cta-c">Contraseña</label><input id="cta-c" type="password" autocomplete="current-password" required></div>' +
          '<button class="btn ' + (pk ? '' : 'primario ') + 'grande" type="submit">Seguir</button></form><p class="cta-error" role="alert"></p>' +
          (pk ? '<details class="cta-rec"><summary>Perdí mi passkey</summary><p class="suave chico">Si tu cuenta no tiene contraseña, usa un código de recuperación. Te dejará crear una passkey nueva en este equipo. Si tiene contraseña, entra arriba con ella y usa el código en el paso siguiente.</p>' +
            '<form id="cta-recuperar" class="cta-form"><div class="campo"><label for="cta-ru">Usuario</label><input id="cta-ru" autocomplete="username" autocapitalize="none" spellcheck="false" required maxlength="40"></div>' +
            '<div class="campo"><label for="cta-rc">Código de recuperación</label><input id="cta-rc" autocomplete="off" autocapitalize="characters" spellcheck="false" required></div><button class="btn" type="submit">Recuperar mi cuenta</button><p class="cta-error" id="cta-rec-error" role="alert"></p></form></details>' : '') + '</section>'
        : '<section class="seccion cta-caja"><form id="cta-crear" class="cta-form"><div class="campo"><label for="cta-nu">Usuario</label><input id="cta-nu" autocomplete="username" autocapitalize="none" spellcheck="false" required maxlength="40"><span class="suave chico">Sin tu nombre real si no quieres. Lo ve solo quien administra.</span></div>' +
          '<div class="campo"><label for="cta-nc">Contraseña</label><input id="cta-nc" type="password" autocomplete="new-password" minlength="12"><span class="suave chico">Mínimo 12 caracteres. Puedes dejarla vacía si vas a entrar solo con passkey.</span></div>' +
          '<button class="btn primario grande" type="submit">Crear cuenta</button></form><p class="cta-error" role="alert"></p>' +
          '<p class="suave chico">Después te pediremos un segundo paso: una passkey o una app de códigos. Nunca usamos SMS.</p></section>');
    const caja = $('.cta-caja', v);
    const mal = (m) => { $('.cta-error', caja).textContent = m; };
    $('#cta-pk', v)?.addEventListener('click', async () => {
      try {
        const ini = await pedir('/sesion/passkey/inicio', { metodo: 'POST', cuerpo: {} });
        const c = await navigator.credentials.get(paraPedir(ini.opciones));
        await pedir('/sesion/passkey/fin', { metodo: 'POST', cuerpo: { ceremonia: ini.ceremonia, credencial: credencial(c) } });
        s.tostada('Entraste a tu cuenta.'); s.render('cuenta');
      } catch (e) { mal(errPasskey(e)); }
    });
    $('#cta-entrar', v)?.addEventListener('submit', async (ev) => {
      ev.preventDefault();
      try {
        const r = await pedir('/sesion/contrasena', { metodo: 'POST', cuerpo: { usuario: $('#cta-u').value.trim(), contrasena: $('#cta-c').value } });
        segundoPaso(caja, r);
      } catch (e) { mal(e.message); }
    });
    $('#cta-recuperar', v)?.addEventListener('submit', async (ev) => {
      ev.preventDefault();
      try {
        await pedir('/sesion/recuperacion', { metodo: 'POST', cuerpo: { usuario: $('#cta-ru').value.trim(), codigo: $('#cta-rc').value.trim() } });
        await cargarYo();
        pintarProteger(v);
      } catch (e) { $('#cta-rec-error').textContent = e.message; }
    });
    $('#cta-crear', v)?.addEventListener('submit', async (ev) => {
      ev.preventDefault();
      const c = $('#cta-nc').value;
      try {
        await pedir('/cuenta', { metodo: 'POST', cuerpo: { usuario: $('#cta-nu').value.trim(), contrasena: c || null } });
        await cargarYo();
        pintarProteger(v);
      } catch (e) { mal(e.message); }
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
    const entrar = async (cuerpo) => { await pedir('/sesion/segundo-factor', { metodo: 'POST', cuerpo: { desafio: r.desafio, ...cuerpo } }); s.tostada('Entraste a tu cuenta.'); s.render('cuenta'); };
    $('#sf-pk', caja)?.addEventListener('click', async () => {
      try {
        const ini = await pedir('/sesion/passkey/inicio', { metodo: 'POST', cuerpo: { desafio: r.desafio } });
        const c = await navigator.credentials.get(paraPedir(ini.opciones));
        await pedir('/sesion/passkey/fin', { metodo: 'POST', cuerpo: { ceremonia: ini.ceremonia, credencial: credencial(c) } });
        s.tostada('Entraste a tu cuenta.'); s.render('cuenta');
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
      : '<p class="chico det-linea">Paso 2 de 3</p><h2>Protege tu cuenta</h2><p class="suave">Elige cómo confirmarás que eres tú cada vez que entres.</p>') +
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
    const ini = await pedir('/cuenta/totp/inicio', { metodo: 'POST', cuerpo: {} });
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
    v.innerHTML = cabecera() + '<section class="seccion cta-caja">' + (registro ? '<p class="chico det-linea">Paso 3 de 3</p>' : '') + '<h2>Guarda tus códigos de recuperación</h2>' +
      '<p class="suave">Si pierdes el teléfono, ' + (ses.yo?.con_contrasena ? 'cada código te deja entrar una vez, junto con tu contraseña' : 'cada código te deja crear una passkey nueva una vez') + '. Guárdalos fuera del teléfono: en papel o en tu gestor de contraseñas. No los volveremos a mostrar.</p>' +
      '<ol class="cta-codigos num">' + codigos.map((c) => '<li>' + esc(c) + '</li>').join('') + '</ol>' +
      '<div class="cta-fila"><button class="btn" type="button" id="cd-copiar">' + ic('i-compartir') + 'Copiar</button><button class="btn" type="button" id="cd-bajar">Descargar .txt</button></div>' +
      '<label class="ajuste"><span><b>Los guardé en un lugar seguro</b></span><input type="checkbox" role="switch" class="interruptor" id="cd-ok"></label>' +
      '<button class="btn primario grande" type="button" id="cd-listo" disabled>Listo</button></section>';
    $('#cd-copiar', v).addEventListener('click', async () => { try { await navigator.clipboard.writeText(txt); s.tostada('Códigos copiados.'); } catch { s.tostada('No se pudo copiar desde aquí.'); } });
    $('#cd-bajar', v).addEventListener('click', () => { const a = document.createElement('a'); a.href = URL.createObjectURL(new Blob([txt], { type: 'text/plain' })); a.download = 'sospechoso-codigos.txt'; a.click(); setTimeout(() => URL.revokeObjectURL(a.href), 2000); });
    $('#cd-ok', v).addEventListener('change', (e) => { $('#cd-listo', v).disabled = !e.target.checked; });
    $('#cd-listo', v).addEventListener('click', () => s.render('cuenta'));
  }

  // Sesión completa: métodos, sesiones y peligro.
  async function pintarPanel(v) {
    const y = ses.yo;
    const roles = (y.roles || []).map((r) => '<span class="estado">' + esc(r.nombre || r.rol || r) + (r.alcance && r.alcance !== 'instancia' ? ' · ' + esc(r.alcance) : '') + '</span>').join('');
    v.innerHTML = cabecera() +
      '<section class="seccion cta-yo"><div class="cta-fila"><span class="cta-escudo">' + ic('i-yo') + '</span><div><h2>' + esc(y.usuario) + '</h2><p class="suave chico">Entraste con ' + (y.sesion?.con_passkey ? 'passkey' : 'contraseña y código') + ' · cuenta creada el ' + fecha(y.creada) + '</p></div></div>' +
      (roles ? '<div class="estados">' + roles + '</div>' : '<p class="suave chico">Sin cargos todavía. Quien administra te los asigna y otra persona lo aprueba.</p>') +
      (tiene('ver_personas') || tiene('ver_auditoria') ? '<a class="btn" href="#admin">' + ic('i-escudo') + 'Administración</a>' : '') + '</section>' +
      (invitacion ? '<section class="seccion"><h2>Te invitaron a un cargo</h2><p class="suave">Necesitas una passkey en esta cuenta. El enlace sirve una sola vez.</p><button class="btn primario" type="button" data-cta="enrolar">Recibir el cargo</button></section>' : '') +
      '<section class="seccion"><h2>Cómo entras</h2>' +
      '<div class="cta-lista">' + (y.passkeys || []).map((p) => '<div class="cta-item"><span class="cta-escudo">' + ic('i-llave') + '</span><span><b>Passkey · ' + esc(p.nombre) + '</b><span class="suave chico">Creada ' + fecha(p.creada) + (p.ultimo_uso ? ' · usada ' + fecha(p.ultimo_uso) : '') + (p.sincronizada ? ' · sincronizada' : '') + '</span></span><button class="btn icono" type="button" data-cta-borrar-pk="' + p.id + '" aria-label="Quitar passkey ' + esc(p.nombre) + '">' + ic('i-x') + '</button></div>').join('') +
      '<div class="cta-item"><span class="cta-escudo">' + ic('i-reloj') + '</span><span><b>App de códigos</b><span class="suave chico">' + (y.totp ? 'Activa' : 'No configurada') + '</span></span>' + (y.totp ? '<button class="btn" type="button" data-cta="quitar-totp">Quitar</button>' : '<button class="btn" type="button" data-cta="totp">Configurar</button>') + '</div>' +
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
    s.abrirHoja('<header><h2 id="hoja-titulo">¿Borrar tu cuenta?</h2><button class="btn icono" type="button" data-cerrar aria-label="Cerrar">' + ic('i-x') + '</button></header>' +
      '<p>Se borran tu usuario, tus métodos de acceso y tus cargos. Tus avisos siguen siendo anónimos y no se tocan. No se puede deshacer.</p>' +
      '<div class="cta-fila"><button class="btn" type="button" data-cerrar>Cancelar</button><button class="btn peligro" type="button" id="cta-borrar-si">Sí, borrar mi cuenta</button></div>');
    $('#cta-borrar-si').addEventListener('click', async () => {
      try { s.cerrarHoja(); await conRefuerzo(() => pedir('/cuenta', { metodo: 'DELETE' })); ses.yo = null; s.tostada('Tu cuenta se borró.'); s.render('cuenta'); } catch (e) { if (e.message !== 'cancelado') s.tostada(e.message); }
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
    const t = e.target.closest?.('[data-cta],[data-cta-tab],[data-cta-borrar-pk],[data-cta-cerrar],[data-ad-aprobar],[data-ad-rechazar],[data-ad-revocar],[data-ad-verificar]');
    if (!t) return;
    if (t.dataset.ctaTab) { e.preventDefault(); pestana = t.dataset.ctaTab; pintarAcceso($('#vista')); return; }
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
  s.entradas.push({ donde: 'yo', id: 'cuenta', titulo: 'Cuenta y seguridad', texto: 'Opcional. Para cargos de junta, moderación o cuenta oficial, con passkey o app de códigos.', icono: 'i-llave', href: '#cuenta', orden: 3 });
  s.vistas.cuenta = vistaCuenta;
  s.vistas.admin = vistaAdmin;
  s.cuenta = { pedir, conRefuerzo, yo: () => ses.yo };
  if (!s.enTauri || ses.token) cargarYo();
});
