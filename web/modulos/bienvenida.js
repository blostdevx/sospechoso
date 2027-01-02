// Bienvenida al abrir (invita a crear la cuenta) e instalar la app en el teléfono.
(window.SOSP_MODULOS = window.SOSP_MODULOS || []).push((s) => {
  'use strict';
  const { $, $$, ic, esc } = s;

  // ---- Instalar ----
  let pedido = null;
  const instalada = () => s.enTauri || matchMedia('(display-mode: standalone)').matches || navigator.standalone === true;
  const esIOS = /iPhone|iPad|iPod/.test(navigator.userAgent) || (/Macintosh/.test(navigator.userAgent) && navigator.maxTouchPoints > 1);
  window.addEventListener('beforeinstallprompt', (e) => { e.preventDefault(); pedido = e; });
  window.addEventListener('appinstalled', () => { pedido = null; $('.franja-instalar')?.remove(); s.tostada('Listo: SOSpechoso quedó en tu pantalla de inicio.'); });
  // La APK vive en GitHub: cada descarga sale de ahí y no del servidor de los avisos.
  const APK = 'https://github.com/blostdevx/sospechoso/releases/latest/download/SOSpechoso.apk';
  function apk() {
    s.abrirHoja('<header><h2 id="hoja-titulo" tabindex="-1" data-primero>App para Android</h2><button class="btn icono" type="button" data-cerrar aria-label="Cerrar">' + ic('i-x') + '</button></header>' +
      '<p>Es la misma app, en un archivo APK. No está en Google Play, así que Android te va a preguntar antes de instalarla.</p><ol class="pasos-inst">' +
      '<li>Toca <b>Descargar</b> y espera a que termine.</li><li>Abre el archivo <b>SOSpechoso.apk</b> desde tus descargas.</li><li>Si Android lo pide, permite <b>instalar apps de esta fuente</b> y confirma.</li></ol>' +
      '<div class="acciones"><a class="btn primario" href="' + APK + '" rel="noopener noreferrer">Descargar</a></div>' +
      '<p class="suave chico">No se actualiza sola: las versiones nuevas se bajan aquí mismo.</p>');
  }
  async function instalar() {
    if (pedido) {
      const p = pedido;
      pedido = null;
      p.prompt();
      await p.userChoice.catch(() => {});
      return;
    }
    s.abrirHoja('<header><h2 id="hoja-titulo" tabindex="-1" data-primero>Instala SOSpechoso</h2><button class="btn icono" type="button" data-cerrar aria-label="Cerrar">' + ic('i-x') + '</button></header>' +
      '<p>Queda como una app más: abre a pantalla completa y también sin señal.</p><ol class="pasos-inst">' +
      (esIOS ? '<li>Abre esta página en <b>Safari</b>.</li><li>Toca <b>Compartir</b>, el cuadrado con la flecha hacia arriba.</li><li>Elige <b>Agregar a inicio</b> y confirma.</li>'
        : '<li>Abre el menú del navegador (<b>⋮</b> o <b>≡</b>).</li><li>Elige <b>Instalar app</b> o <b>Agregar a pantalla principal</b>.</li><li>Confirma y ábrela desde el ícono amarillo.</li>') + '</ol>');
  }
  if (!instalada()) s.entradas.push({ donde: 'yo', id: 'instalar', titulo: 'Instalar la app', texto: 'Ábrela con un toque desde tu pantalla de inicio.', icono: 'i-mas', accion: 'instalar', orden: 6 });
  if (!s.enTauri && !esIOS) s.entradas.push({ donde: 'yo', id: 'apk', titulo: 'App para Android', texto: 'Descarga el archivo APK e instálala en tu teléfono.', icono: 'i-baja', accion: 'apk', orden: 7 });
  s.oir('vista', (v) => {
    $('.franja-instalar')?.remove();
    if (!['barrio', 'comunidad'].includes(v) || instalada() || Date.now() - s.guardado.leer('instalarNo', 0) < 14 * 86400e3) return;
    $('#vista').insertAdjacentHTML('beforeend', '<aside class="franja-instalar" aria-label="Instalar la app">' + s.quiltro('atento') + '<p><b>Tenla a mano.</b> Instálala y ábrela con un toque.</p>' +
      '<div><button class="btn primario" type="button" data-accion="instalar">Instalar</button><button class="btn icono" type="button" data-accion="instalar-no" aria-label="No mostrar por ahora">' + ic('i-x') + '</button></div></aside>');
  });

  // ---- Caja para crear la cuenta (Yo, límite sin cuenta, tras publicar) ----
  const botonGoogle = () => (s.cuenta?.conGoogle() ? '<button class="btn grande btn-google" type="button" data-accion="cuenta-google">' + s.cuenta.logoGoogle() + 'Continuar con Google</button>' : '');
  const botonCorreo = () => (s.cuenta?.estado()?.correo ? ic('i-mensaje') + (s.cuenta.conGoogle() ? 'Crear con mi correo' : 'Crear mi cuenta') : ic('i-llave') + 'Crear mi cuenta');
  s.cajaCuenta = ({ titulo = 'Crea tu cuenta', texto = '', sinTitulo = false } = {}) => {
    if (s.cuenta?.estado() && !s.cuenta.estado().disponible) return '';
    const g = botonGoogle();
    return '<section class="caja-cuenta">' + (sinTitulo ? '' : '<h2>' + esc(titulo) + '</h2>') + (texto ? '<p>' + esc(texto) + '</p>' : '') + g +
      '<button class="btn primario grande" type="button" data-accion="cuenta-crear">' + botonCorreo() + '</button>' +
      '<button class="enlace" type="button" data-accion="cuenta-entrar">Ya tengo cuenta</button></section>';
  };

  // ---- Bienvenida ----
  let caja = null;
  const fondo = () => $$('.saltar, .app, .nav');
  function cerrar(foco = true) {
    if (!caja) return;
    caja.remove();
    caja = null;
    document.body.style.overflow = '';
    fondo().forEach((e) => { e.inert = false; });
    if (foco) $('#vista').focus({ preventScroll: true });
  }
  function abrir() {
    const g = botonGoogle();
    caja = document.createElement('div');
    caja.className = 'bienvenida';
    caja.setAttribute('role', 'dialog');
    caja.setAttribute('aria-modal', 'true');
    caja.setAttribute('aria-labelledby', 'bv-t');
    caja.innerHTML = '<div class="bv-caja"><header>' + s.quiltro('atento') + '<h1 id="bv-t" tabindex="-1">Cuida tu cuadra con tu propia cuenta</h1></header>' +
      '<ul class="bv-por"><li><b>Avisa cuando haga falta.</b> Sin cuenta se publica un solo aviso.</li><li><b>Tu palabra pesa.</b> Sube de nivel cada vez que aciertas.</li><li><b>Sin exponerte.</b> No guardamos tu nombre, tu correo ni tu número.</li></ul>' +
      '<div class="bv-botones">' + g + '<button class="btn primario grande" type="button" data-accion="cuenta-crear">' + botonCorreo() + '</button></div>' +
      '<div class="bv-otros"><button class="btn" type="button" data-accion="bv-tutorial">' + ic('i-info') + 'Ver cómo funciona</button>' +
      '<button class="btn" type="button" data-accion="acceso">' + ic('i-ojo') + 'Accesibilidad</button>' +
      (document.documentElement.dataset.mov === 'suave' ? '<button class="btn" type="button" data-accion="animar">' + ic('i-chispa') + 'Activar animaciones</button>' : '') +
      (instalada() ? '' : '<button class="btn" type="button" data-accion="instalar">' + ic('i-mas') + 'Instalar la app</button>') + '</div>' +
      '<div class="bv-pie"><button class="enlace" type="button" data-accion="cuenta-entrar">Ya tengo cuenta</button><button class="enlace" type="button" data-accion="bv-no">Ahora no</button></div>' +
      '<p class="bv-133">¿Emergencia? <a href="tel:133">Llama al 133</a></p></div>';
    document.body.append(caja);
    document.body.style.overflow = 'hidden';
    fondo().forEach((e) => { e.inert = true; });
    $('#bv-t').focus({ preventScroll: true });
  }
  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && caja && $('#velo').classList.contains('oculto')) cerrar();
  });
  window.addEventListener('hashchange', () => cerrar(false));
  // Sale cada vez que alguien entra sin cuenta. Solo se salta en enlaces directos (un aviso
  // compartido, un viaje, los números de emergencia) para no tapar lo que venían a ver.
  const PORTADAS = ['', '#mapa', '#barrio', '#comunidad', '#yo', '#semana'];
  const directo = !PORTADAS.includes(location.hash) || new URLSearchParams(location.search).size > 0;
  const invitarACuenta = () => { if (!caja && s.cuenta?.estado()?.disponible && !s.cuenta.yo()) abrir(); };
  s.oir('listo', () => { if (!directo) invitarACuenta(); });
  // En el teléfono la app queda abierta por días: volver después de media hora también es entrar.
  let salio = 0;
  document.addEventListener('visibilitychange', () => {
    if (document.hidden) { salio = Date.now(); return; }
    if (salio && Date.now() - salio > 30 * 60e3 && s.estado.vista === 'mapa' && $('#velo').classList.contains('oculto') && !$('#carga') && !$('.tuto')) invitarACuenta();
  });
  Object.assign(s.acciones, {
    instalar,
    apk,
    'instalar-no': () => { s.guardado.escribir('instalarNo', Date.now()); $('.franja-instalar')?.remove(); },
    'cuenta-crear': () => { s.guardarBorrador(); s.cerrarHoja(); cerrar(false); s.cuenta.abrir('crear'); },
    'cuenta-entrar': () => { s.guardarBorrador(); s.cerrarHoja(); cerrar(false); s.cuenta.abrir('entrar'); },
    'cuenta-google': (t) => s.cuenta.irAGoogle(t),
    // El teléfono o computador pide menos movimiento: solo se activa si la persona lo elige aquí.
    animar: (t) => {
      s.estado.ajustes.movimiento = 'pleno';
      s.guardarAjustes();
      t?.remove();
      s.tostada('Animaciones activadas. Se cambia en Yo.');
    },
    'bv-no': () => { s.guardado.escribir('tutorial', s.guardado.leer('tutorial', null) || Date.now()); cerrar(); },
    'bv-tutorial': () => { cerrar(false); s.tutorial.abrir(); },
  });
});
