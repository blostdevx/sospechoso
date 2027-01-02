// Página pública de un viaje compartido («Llegué bien»). AGPL-3.0-or-later.
// El enlace trae #id.clave: el fragmento nunca viaja en la URL pedida al
// servidor; la clave va en una cabecera y el servidor solo guarda su hash.
(function () {
  'use strict';
  document.documentElement.dataset.mov = matchMedia('(prefers-reduced-motion: reduce)').matches ? 'suave' : 'pleno';

  const caja = document.getElementById('viaje');
  const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
  const ic = (id) => '<svg class="ic" aria-hidden="true"><use href="#' + id + '"/></svg>';
  const [id, clave] = location.hash.slice(1).split('.');
  const valido = /^[0-9a-f]{16}$/.test(id || '') && /^[0-9a-f]{32}$/.test(clave || '');
  const base = location.pathname.replace(/[^/]*$/, '');

  let datos = null;
  let desfase = 0;
  let sinRed = false;
  let reloj = 0;

  const ahora = () => Math.floor(Date.now() / 1000) + desfase;
  const hora = (t) => new Date(t * 1000).toLocaleTimeString('es-CL', { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' });
  function hace(seg) {
    if (seg < 60) return 'recién';
    if (seg < 3600) return 'hace ' + Math.floor(seg / 60) + ' min';
    const h = Math.floor(seg / 3600);
    return 'hace ' + h + (h === 1 ? ' hora' : ' horas');
  }
  function duracion(seg) {
    const m = Math.max(0, Math.ceil(seg / 60));
    if (m < 60) return m + ' min';
    const h = Math.floor(m / 60);
    return m % 60 ? h + ' h ' + (m % 60) + ' min' : h + (h === 1 ? ' hora' : ' horas');
  }
  // Tiempos relativos que se refrescan solos sin volver a pintar todo.
  const desde = (t) => '<span data-desde="' + t + '">' + hace(ahora() - t) + '</span>';
  const osm = (u) => 'https://www.openstreetmap.org/?mlat=' + u.lat + '&mlon=' + u.lon + '#map=17/' + u.lat + '/' + u.lon;

  function trayecto(d) {
    const u = d.ubicacion;
    const medio = d.estado === 'llego' ? ['En camino', duracion(d.llego - d.creado)] : ['Última ubicación', u ? desde(u.t) : 'sin datos'];
    const meta = d.estado === 'llego' ? ['Llegó', 'a las ' + hora(d.llego)] : d.estado === 'vencido' ? ['Venció', 'a las ' + hora(d.vence)] : ['Llegada', 'antes de ' + hora(d.vence)];
    return '<ol class="trayecto e-' + d.estado + '" aria-label="El viaje">' +
      '<li class="salida"><i aria-hidden="true"></i><b>Salida</b><span class="num">' + hora(d.creado) + '</span></li>' +
      '<li class="actual"><i aria-hidden="true"></i><b>' + medio[0] + '</b><span class="num">' + medio[1] + '</span></li>' +
      '<li class="meta"><i aria-hidden="true"></i><b>' + meta[0] + '</b><span class="num">' + meta[1] + '</span></li></ol>';
  }
  function mapa(d, texto) {
    const u = d.ubicacion;
    if (!u) return '<p class="suave">Todavía no llega ninguna ubicación.</p>';
    return '<a class="btn grande" href="' + esc(osm(u)) + '" target="_blank" rel="noopener noreferrer">' + ic('i-mapa') + esc(texto) + '</a>';
  }
  const pie = '<footer class="pie-viaje"><p>La ubicación es aproximada (unos 100 m) y solo se comparte mientras dura el viaje. Todo se borra una hora después de terminar.</p>' +
    '<p>Hecho con <a href="./">SOSpechoso</a>, la app vecinal abierta y gratuita.</p></footer>';
  const avisoRed = () => (sinRed ? '<p class="senal">' + ic('i-sinred') + '<span>Sin conexión: esto es lo último que vimos. Reintentamos solos.</span></p>' : '');

  let firma = null;
  // Solo se vuelve a pintar cuando cambia algo de verdad: así no se pierde el
  // foco ni el lector de pantalla repite todo cada 20 segundos.
  function refrescar() {
    const u = datos?.ubicacion;
    const nueva = [valido, sinRed, datos?.estado, datos?.vence, datos?.llego, u?.t, u && ahora() - u.t > 300].join('|');
    if (nueva !== firma) {
      const antes = firma;
      firma = nueva;
      pintar();
      const titulo = caja.querySelector('h1')?.textContent;
      if (antes !== null && titulo) document.getElementById('anuncio').textContent = titulo;
      return;
    }
    caja.querySelectorAll('[data-desde]').forEach((el) => { el.textContent = hace(ahora() - Number(el.dataset.desde)); });
  }

  function pintar() {
    if (!valido) {
      document.title = 'Enlace incompleto · SOSpechoso';
      caja.innerHTML = '<section class="estado-viaje"><div class="fila"><span class="disco">' + ic('i-pregunta') + '</span><h1>Este enlace está incompleto</h1></div>' +
        '<p class="texto-grande">Pídele a quien te lo mandó que lo copie entero, con todo lo que va después del signo #.</p></section>' + pie;
      return;
    }
    if (!datos) {
      document.title = sinRed ? 'Sin conexión · SOSpechoso' : 'Viaje no disponible · SOSpechoso';
      caja.innerHTML = sinRed
        ? '<section class="estado-viaje"><div class="fila"><span class="disco">' + ic('i-sinred') + '</span><h1>No pudimos cargar el viaje</h1></div>' +
          '<p class="texto-grande">Revisa tu conexión. Volvemos a intentar solos cada 30 segundos.</p>' +
          '<div><button class="btn" type="button" id="reintentar">Reintentar ahora</button></div></section>' + pie
        : '<section class="estado-viaje"><div class="fila"><span class="disco">' + ic('i-ruta') + '</span><h1>Este viaje ya no está disponible</h1></div>' +
          '<p class="texto-grande">Terminó hace más de una hora o la persona dejó de compartirlo. Los viajes se borran solos.</p></section>' + pie;
      return;
    }
    const d = datos;
    const u = d.ubicacion;
    if (d.estado === 'en_camino') {
      document.title = 'En camino · SOSpechoso';
      const vieja = u && ahora() - u.t > 5 * 60;
      caja.innerHTML = avisoRed() + '<section class="estado-viaje e-en_camino"><div class="fila"><span class="disco">' + ic('i-ruta') + '</span><h1>En camino</h1></div>' +
        trayecto(d) +
        '<p class="texto-grande num">Debería avisar que llegó antes de las ' + hora(d.vence) + '.</p>' +
        mapa(d, 'Ver en el mapa') + '</section>' +
        (vieja ? '<p class="senal">' + ic('i-info') + '<span>No llega su ubicación ' + desde(u.t) + '. Puede que no tenga señal o que tenga la app cerrada.</span></p>' : '') +
        '<p class="suave">Esta página se actualiza sola. No tienes que hacer nada: si llega bien, aquí lo vas a ver.</p>' + pie;
    } else if (d.estado === 'llego') {
      document.title = 'Llegó bien · SOSpechoso';
      caja.innerHTML = avisoRed() + '<section class="estado-viaje e-llego"><div class="fila"><span class="disco">' + ic('i-check') + '</span><h1>Llegó bien</h1></div>' +
        trayecto(d) +
        '<p class="texto-grande num">Avisó a las ' + hora(d.llego) + '. Este enlace se borra solo a las ' + hora(d.se_borra) + '.</p></section>' + pie;
    } else {
      document.title = 'No ha confirmado que llegó · SOSpechoso';
      caja.innerHTML = avisoRed() + '<section class="estado-viaje e-vencido"><div class="fila"><span class="disco">' + ic('i-alto') + '</span><h1>No ha confirmado que llegó</h1></div>' +
        trayecto(d) +
        '<p class="texto-grande num">Tenía que avisar antes de las ' + hora(d.vence) + '. Puede que solo se le haya olvidado.</p></section>' +
        '<section class="seccion"><h2>Qué hacer</h2><ol class="pasos-viaje">' +
          '<li><span><b>Llama a quien te mandó este enlace.</b> Lo más probable es que esté bien.</span></li>' +
          '<li><span><b>Si no contesta, llama al 133</b> y cuéntales dónde estuvo por última vez.</span></li></ol>' +
          '<div class="llamadas"><a class="llamada principal" href="tel:133"><span class="numero">133</span><span><span class="quien">Carabineros</span><span class="cuando">Si no contesta</span></span>' + ic('i-fono') + '</a></div>' +
          mapa(d, 'Su última ubicación en el mapa') + '</section>' + pie;
    }
  }

  async function cargar() {
    if (!valido) return refrescar();
    try {
      const r = await fetch(base + 'api/v1/viajes/' + id, { headers: { 'X-Clave': clave }, cache: 'no-store' });
      if (r.status === 404) {
        datos = null;
        sinRed = false;
      } else if (r.ok) {
        datos = await r.json();
        desfase = datos.ahora - Math.floor(Date.now() / 1000);
        sinRed = false;
      } else {
        throw new Error(String(r.status));
      }
    } catch {
      sinRed = true;
    }
    refrescar();
    programar();
  }
  // Mientras va en camino se mira cada 30 s; terminado, cada minuto.
  function programar() {
    clearTimeout(reloj);
    if (!valido || (!datos && !sinRed)) return;
    reloj = setTimeout(() => { if (document.visibilityState === 'visible') cargar(); else programar(); }, datos?.estado === 'en_camino' || sinRed ? 30000 : 60000);
  }
  document.addEventListener('visibilitychange', () => { if (document.visibilityState === 'visible') cargar(); });
  // Otro enlace pegado en la misma pestaña: se lee de nuevo desde cero.
  window.addEventListener('hashchange', () => location.reload());
  document.addEventListener('click', (e) => { if (e.target.closest('#reintentar')) cargar(); });
  setInterval(() => { if (datos && document.visibilityState === 'visible') refrescar(); }, 20000);
  cargar();
})();
