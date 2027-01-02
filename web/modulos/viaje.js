// Módulo viaje: «Llegué bien» (viaje compartido por un rato), Encerrona y
// «Avisar a la cuadra» desde la hoja SOS. AGPL-3.0-or-later.
//
// La app nunca manda nada sola: el enlace y los SMS los envía la persona.
// Un solo viaje activo, máximo 4 horas, y se apaga solo.
(window.SOSP_MODULOS = window.SOSP_MODULOS || []).push(function (s) {
  'use strict';
  const { $, $$, esc, ic, api, guardado, estado } = s;

  // ---------- íconos propios (se suman al sprite) ----------
  const ICONOS = [
    '<symbol id="i-encerrona" viewBox="0 0 24 24"><path d="M2.5 5v15M21.5 5v15"/><path d="M7 12l1.3-3.3a1.6 1.6 0 0 1 1.5-1h4.4a1.6 1.6 0 0 1 1.5 1L17 12"/><rect x="5.5" y="12" width="13" height="4.5" rx="1.5"/><path d="M8 16.5v2.2M16 16.5v2.2"/></symbol>',
    '<symbol id="i-megafono" viewBox="0 0 24 24"><path d="M3 10.5v3A1.5 1.5 0 0 0 4.5 15H7l8 4.5v-15L7 9H4.5A1.5 1.5 0 0 0 3 10.5z"/><path d="m7 15 1.2 5h2.6l-.9-4"/><path d="M18.5 9a4 4 0 0 1 0 6"/></symbol>',
    '<symbol id="i-ruta" viewBox="0 0 24 24"><circle cx="5.5" cy="18.5" r="2.5"/><path d="M8 18.5h7.5a3.2 3.2 0 0 0 0-6.4h-7a3.2 3.2 0 0 1 0-6.4H12" stroke-dasharray="2.2 2.6"/><path d="m15 8.2 3.5-3 3.5 3V12h-7z"/></symbol>',
    '<symbol id="i-reloj" viewBox="0 0 24 24"><circle cx="12" cy="12" r="9"/><path d="M12 7v5l3.2 2"/></symbol>',
  ].join('');
  function ponerIconos() {
    if (document.getElementById('i-encerrona')) return;
    document.body.insertAdjacentHTML('beforeend', '<svg xmlns="http://www.w3.org/2000/svg" class="oculto" aria-hidden="true"><defs>' + ICONOS + '</defs></svg>');
  }

  // ---------- categoría encerrona (respaldo sin red; el servidor manda) ----------
  if (s.CAT && s.CATS && !s.CAT.encerrona) {
    const enc = { clave: 'encerrona', nombre: 'Encerrona', familia: 'delito', icono: 'i-encerrona', urgente: true, instante: true, numeros: ['133', '131'] };
    const i = s.CATS.findIndex((c) => c.clave === 'robo_vehiculo');
    s.CATS.splice(i >= 0 ? i + 1 : s.CATS.length, 0, enc);
    s.CAT.encerrona = enc;
  }

  // ---------- utilidades ----------
  const ahoraLocal = () => Math.floor(Date.now() / 1000);
  const hora = (t) => new Date(t * 1000).toLocaleTimeString('es-CL', { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' });
  const minutos = (seg) => Math.max(0, Math.ceil(seg / 60));
  function duracion(seg) {
    const m = minutos(seg);
    if (m < 60) return m + ' min';
    const h = Math.floor(m / 60);
    const r = m % 60;
    return r ? h + ' h ' + r + ' min' : h + (h === 1 ? ' hora' : ' horas');
  }
  function hace(seg) {
    if (seg < 60) return 'recién';
    if (seg < 3600) return 'hace ' + Math.floor(seg / 60) + ' min';
    return 'hace ' + Math.floor(seg / 3600) + ' h';
  }
  const fonoLimpio = (f) => String(f || '').replace(/[^\d+]/g, '');
  const smsA = (fonos, texto) => 'sms:' + fonos.map(fonoLimpio).join(',') + '?body=' + encodeURIComponent(texto);
  const osm = (p) => 'https://www.openstreetmap.org/?mlat=' + p.lat.toFixed(5) + '&mlon=' + p.lon.toFixed(5) + '#map=18/' + p.lat.toFixed(5) + '/' + p.lon.toFixed(5);
  const hojaAbierta = () => !$('#velo')?.classList.contains('oculto');
  const titulo = (t) => '<h2 id="hoja-titulo" tabindex="-1" data-primero>' + t + '</h2>';
  const cerrar = '<button class="btn icono" type="button" data-cerrar aria-label="Cerrar">' + ic('i-x') + '</button>';
  // Cambia de pantalla dentro de la hoja (o la abre) y lleva el foco al título.
  function hoja(html) {
    if (hojaAbierta()) {
      const h = $('#hoja');
      h.innerHTML = html;
      h.scrollTop = 0;
      $('#hoja [data-primero]')?.focus();
    } else {
      s.abrirHoja(html);
    }
  }
  function cargando(boton, si) {
    if (!boton) return;
    boton.classList.toggle('cargando', si);
    boton.disabled = si;
  }
  function decir(id, texto) {
    const el = $('#' + id);
    if (el) el.textContent = texto;
  }
  // Ubicación fresca del GPS (nunca la de ejemplo ni una de hace rato).
  async function ubicacionActual(alMejorar) {
    const p = await s.ubicar({ forzar: true, emergencia: true, alMejorar }).catch(() => null);
    return p && p.fuente === 'gps' && Date.now() - (p.t || 0) < 10 * 60e3 ? p : null;
  }
  function registrarMio(inc) {
    if (!estado.misAvisos.includes(inc.id)) estado.misAvisos = [inc.id, ...estado.misAvisos].slice(0, 50);
    guardado.escribir('misAvisos', estado.misAvisos);
    const i = estado.avisos.findIndex((a) => a.id === inc.id);
    const mio = { ...inc, distancia_m: 0, mio: true };
    if (i >= 0) estado.avisos[i] = mio; else estado.avisos.unshift(mio);
  }

  // Publica una alerta urgente en la ubicación redondeada (~100 m), sin escribir.
  async function publicarUrgente(categoria, texto, boton, idEstado) {
    cargando(boton, true);
    decir(idEstado, 'Buscando tu ubicación…');
    const p = await ubicacionActual((x) => decir(idEstado, 'Afinando tu ubicación… ' + s.margenTxt(x)));
    if (!p) {
      cargando(boton, false);
      decir(idEstado, 'No pudimos leer tu ubicación. Activa la ubicación del teléfono y toca otra vez. Llamar funciona igual.');
      return undefined;
    }
    const q = s.redondo(p);
    const cuerpo = { categoria, texto, lat: q.lat, lon: q.lon };
    try {
      const r = await api('/reportes', { metodo: 'POST', cuerpo, auth: true });
      registrarMio(r.incidente);
      return r;
    } catch (e) {
      if (e.sinRed) {
        estado.pendientes.push({ cuerpo, t: Date.now() });
        guardado.escribir('pendientes', estado.pendientes);
        return null;
      }
      cargando(boton, false);
      if (e.datos?.detalle?.codigo === 'cuenta_requerida') {
        // Se guarda y sale sola apenas entre a su cuenta; mientras, lo urgente es llamar.
        estado.pendientes.push({ cuerpo, t: Date.now(), cuenta: true });
        guardado.escribir('pendientes', estado.pendientes);
        const num = (s.CAT[categoria]?.numeros || ['133'])[0];
        hoja('<header>' + titulo('Llama ahora al ' + num) + cerrar + '</header><div class="llamadas">' + s.llamadaHtml(num, 'principal') + '</div>' +
          '<p>' + s.esc(e.datos.detalle.motivo === 'red' ? e.message : 'Ya usaste tu aviso sin cuenta.') + ' Este queda guardado 30 minutos: si entras antes, se publica solo.</p>' + (s.cajaCuenta?.({ sinTitulo: true }) || ''));
        return undefined;
      }
      const h = e.datos?.detalle?.hallazgos?.find((x) => x.gravedad === 'bloqueo');
      decir(idEstado, e.estado === 422 && h ? 'Revisa los datos del auto: ' + h.consejo : e.estado === 429 ? 'Ya publicaste varias alertas seguidas. Si hay peligro, llama al 133.' : e.message);
      return undefined;
    }
  }

  // ---------- hoja SOS: dos opciones nuevas y Llegué bien ----------
  function opcionViajeHtml() {
    const e = estadoViaje();
    const sub = e === 'en_camino' ? 'Vas en camino: avisa cuando llegues' : e === 'vencido' ? 'No has avisado que llegaste' : 'Tus contactos ven si llegaste bien';
    return '<button class="sos-op viaje-op" type="button" data-accion="viaje-abrir">' + ic('i-ruta') +
      '<span><b>' + (e === 'en_camino' || e === 'vencido' ? 'Llegué bien' : 'Avisar que llegué') + '</b><small>' + sub + '</small></span>' + ic('i-sigue') + '</button>';
  }
  s.oir('sos', (h) => {
    if (!h || h.querySelector('.sos-mas')) return;
    const mas = '<div class="sos-mas" role="group" aria-label="Más formas de pedir ayuda">' +
      '<button class="sos-op fam-delito" type="button" data-accion="encerrona"><span class="disco">' + ic('i-encerrona') + '</span><span><b>Encerrona</b><small>Te cerraron el paso para robarte el auto</small></span></button>' +
      '<button class="sos-op" type="button" data-accion="cuadra-ayuda"><span class="disco tinta">' + ic('i-megafono') + '</span><span><b>Avisar a la cuadra</b><small>Alerta urgente con un toque</small></span></button>' +
      '</div>';
    const llamadas = h.querySelector('.llamadas');
    if (llamadas) llamadas.insertAdjacentHTML('afterend', mas); else h.insertAdjacentHTML('beforeend', mas);
    h.insertAdjacentHTML('beforeend', opcionViajeHtml());
  });

  // ---------- encerrona ----------
  const COLORES = [['Blanco', 'blanco'], ['Gris', 'gris'], ['Plateado', 'plateado'], ['Negro', 'negro'], ['Rojo', 'rojo'], ['Azul', 'azul']];
  const MARCAS = ['Chevrolet', 'Toyota', 'Hyundai', 'Kia', 'Suzuki', 'Nissan', 'Peugeot', 'Mazda', 'Chery', 'MG', 'Mitsubishi', 'Ford', 'Volkswagen', 'Renault', 'Subaru'];
  let enc = { color: '' };
  function encerrona1() {
    enc = { color: '' };
    hoja('<header>' + titulo('¿Estás a salvo?') + cerrar + '</header>' +
      '<p class="lead">Si te siguen o te amenazan, llama primero. No persigas el auto.</p>' +
      '<a class="llamada principal enorme" href="tel:133"><span class="numero">133</span><span><span class="quien">Llamar a Carabineros</span><span class="cuando">Funciona sin internet</span></span>' + ic('i-fono') + '</a>' +
      '<button class="btn primario grande enorme" type="button" data-accion="encerrona-avisar">Estoy a salvo: avisar a la cuadra' + ic('i-sigue') + '</button>' +
      '<p class="suave">Si alguien está herido, llama al <a href="tel:131">131</a>.</p>');
    ubicacionActual(); // calienta el GPS mientras decide
  }
  function encerrona2() {
    hoja('<header>' + titulo('Alerta de encerrona') + cerrar + '</header>' +
      '<p class="lead">Publicamos una alerta urgente donde estás, a unos 100 m. No tienes que escribir nada.</p>' +
      '<details class="enc-auto"><summary>Agregar datos del auto (opcional)</summary>' +
        '<div class="campo"><label for="enc-marca">Marca</label><input id="enc-marca" list="enc-marcas" autocomplete="off" maxlength="24" enterkeyhint="next"></div>' +
        '<datalist id="enc-marcas">' + MARCAS.map((m) => '<option value="' + m + '">').join('') + '</datalist>' +
        '<div class="campo"><span class="etiqueta" id="enc-l-color">Color</span><div class="enc-colores" role="group" aria-labelledby="enc-l-color">' +
          COLORES.map(([n, c]) => '<button type="button" data-accion="encerrona-color" data-color="' + n + '" aria-pressed="false"><i class="sw sw-' + c + '" aria-hidden="true"></i>' + n + '</button>').join('') +
        '</div></div>' +
        '<div class="campo"><label for="enc-patente">Patente</label><input id="enc-patente" class="patente" autocomplete="off" autocapitalize="characters" spellcheck="false" maxlength="9" placeholder="Ej: GHTX45" enterkeyhint="done" aria-describedby="enc-ayuda-patente">' +
          '<p id="enc-ayuda-patente" class="suave chico">La del auto robado: se publica para que los vecinos lo reconozcan.</p></div>' +
      '</details>' +
      '<button class="btn primario grande enorme" type="button" data-accion="encerrona-publicar">' + ic('i-megafono') + 'Publicar alerta</button>' +
      '<p class="suave" id="enc-estado" role="status"></p>');
  }
  function textoEncerrona() {
    const marca = ($('#enc-marca')?.value || '').trim().replace(/\s+/g, ' ').slice(0, 24);
    const patente = ($('#enc-patente')?.value || '').toUpperCase().replace(/[^A-Z0-9]/g, '').slice(0, 8);
    const auto = [marca, enc.color.toLowerCase()].filter(Boolean).join(' ');
    let t = 'Encerrona recién en este sector.';
    if (auto || patente) t += ' Se llevaron un auto' + (auto ? ' ' + auto : '') + (patente ? ', patente ' + patente : '') + '.';
    return t + ' Si lo ves, no lo sigas: llama al 133.';
  }
  async function encerronaPublicar(boton) {
    const r = await publicarUrgente('encerrona', textoEncerrona(), boton, 'enc-estado');
    if (r === undefined) return;
    hoja('<header>' + titulo(r ? 'Alerta publicada' : 'Quedó guardada') + cerrar + '</header>' +
      '<p class="lead">' + (r ? 'Los vecinos cerca ya la ven en su línea, marcada como urgente.' : 'No hay señal. La enviamos sola apenas vuelva la conexión.') + '</p>' +
      '<p>Si te siguen o hay heridos, llama. Las llamadas funcionan sin internet.</p>' +
      '<a class="llamada principal" href="tel:133"><span class="numero">133</span><span><span class="quien">Carabineros</span><span class="cuando">Diles la patente y hacia dónde se fue</span></span>' + ic('i-fono') + '</a>' +
      '<div class="acciones">' + (r ? '<button class="btn" type="button" data-compartir="' + r.incidente.id + '">' + ic('i-compartir') + 'Compartir</button>' : '') +
      '<button class="btn" type="button" data-cerrar>Listo</button></div>');
  }

  // ---------- avisar a la cuadra ----------
  const SITUACIONES = {
    robo_en_curso: ['Están robando', 'Robo o asalto ahora', 'i-sirena', 'delito', 'Un vecino pide ayuda: están robando aquí ahora.'],
    violencia: ['Violencia o amenaza', 'Alguien agrede o amenaza', 'i-alto', 'delito', 'Un vecino pide ayuda: hay violencia o amenazas aquí ahora.'],
    accidente: ['Herido o enfermo', 'Necesita ayuda médica', 'i-choque', 'emergencia', 'Un vecino pide ayuda: hay una persona herida o enferma aquí.'],
    incendio: ['Fuego', 'Humo o llamas', 'i-fuego', 'emergencia', 'Un vecino pide ayuda: hay fuego aquí ahora.'],
  };
  function cuadra1() {
    hoja('<header>' + titulo('¿Qué está pasando?') + cerrar + '</header>' +
      '<p class="lead">Un toque y tu cuadra recibe una alerta urgente donde estás, a unos 100 m. No llama a Carabineros: para eso está el 133.</p>' +
      '<div class="ayuda-opciones">' + Object.entries(SITUACIONES).map(([cat, [t, sub, icono, fam]]) =>
        '<button class="ayuda-op fam-' + fam + '" type="button" data-accion="cuadra-publicar" data-situacion="' + cat + '"><span class="disco">' + ic(icono) + '</span><b>' + t + '</b><small>' + sub + '</small></button>').join('') +
      '</div><p class="suave" id="cuadra-estado" role="status"></p>' +
      '<button class="enlace" type="button" data-cerrar>Cancelar</button>');
    ubicacionActual();
  }
  async function cuadraPublicar(boton) {
    const cat = boton.dataset.situacion;
    const sit = SITUACIONES[cat];
    if (!sit) return;
    $$('#hoja .ayuda-op').forEach((b) => { if (b !== boton) b.disabled = true; });
    const r = await publicarUrgente(cat, sit[4], boton, 'cuadra-estado');
    if (r === undefined) { $$('#hoja .ayuda-op').forEach((b) => { b.disabled = false; }); return; }
    const num = (s.CAT[cat]?.numeros || ['133'])[0];
    const n = estado.contactos.length;
    hoja('<header>' + titulo(r ? 'Tu cuadra ya sabe' : 'Quedó guardada') + cerrar + '</header>' +
      '<p class="lead">' + (r ? 'Los vecinos cerca ven tu pedido de ayuda, marcado como urgente.' : 'No hay señal. La enviamos sola apenas vuelva la conexión.') + '</p>' +
      '<div class="llamadas">' + s.llamadaHtml(num, 'principal') + '</div>' +
      (n ? '<a class="btn grande" href="' + s.smsHref(estado.posicion) + '">' + ic('i-mensaje') + 'Avisar a ' + s.plural(n, 'contacto de confianza', 'contactos de confianza') + '</a>' : '') +
      '<button class="enlace" type="button" data-cerrar>Listo</button>');
  }

  // ---------- Llegué bien: estado del viaje ----------
  let viaje = guardado.leer('viaje', null);
  const guardar = () => guardado.escribir('viaje', viaje);
  const ahoraSrv = () => ahoraLocal() + (viaje?.desfase || 0);
  function estadoViaje() {
    if (!viaje) return null;
    if (viaje.llego) return 'llego';
    return ahoraSrv() < viaje.vence ? 'en_camino' : 'vencido';
  }
  function aplicar(v) {
    viaje = Object.assign({}, viaje, { id: v.id, creado: v.creado, vence: v.vence, llego: v.llego || null, se_borra: v.se_borra, ubicacion: v.ubicacion || null, desfase: v.ahora - ahoraLocal() });
    guardar();
    refrescar();
  }
  function limpiar() {
    viaje = null;
    guardado.escribir('viaje', null);
    cancelarNotis();
    refrescar();
  }
  // El enlace apunta al mismo servidor que usa la app.
  function baseWeb() {
    const propio = guardado.leer('servidor', '');
    if (propio) return propio.replace(/\/+$/, '');
    if (!s.enTauri && /^https?:$/.test(location.protocol)) return location.origin + location.pathname.replace(/\/[^/]*$/, '');
    return 'https://sospechoso.vigoris.tech';
  }
  const enlace = () => baseWeb() + '/viaje.html#' + viaje.id + '.' + viaje.clave;
  const otroOrigen = () => s.enTauri || !!guardado.leer('servidor', '');
  const textoEnlace = () => 'Voy en camino. Aquí puedes ver si llegué bien: ' + enlace() + ' (se apaga solo a las ' + hora(viaje.vence) + ').';

  function trayectoHtml() {
    const e = estadoViaje();
    const u = viaje.ubicacion;
    const medio = e === 'llego' ? ['En camino', duracion(viaje.llego - viaje.creado)] : ['Última ubicación', u ? hace(ahoraSrv() - u.t) : 'sin enviar'];
    const meta = e === 'llego' ? ['Llegó', 'a las ' + hora(viaje.llego)] : e === 'vencido' ? ['Venció', 'a las ' + hora(viaje.vence)] : ['Llegada', 'antes de ' + hora(viaje.vence)];
    return '<ol class="trayecto e-' + e + '" aria-label="Tu viaje">' +
      '<li class="salida"><i aria-hidden="true"></i><b>Salida</b><span class="num">' + hora(viaje.creado) + '</span></li>' +
      '<li class="actual"><i aria-hidden="true"></i><b>' + medio[0] + '</b><span class="num">' + medio[1] + '</span></li>' +
      '<li class="meta"><i aria-hidden="true"></i><b>' + meta[0] + '</b><span class="num">' + meta[1] + '</span></li></ol>';
  }

  // Banda en la barra superior, visible en todas las pestañas mientras dura.
  function pintarBanda() {
    const barra = $('.barra');
    if (!barra) return;
    let banda = $('#viaje-banda');
    const e = estadoViaje();
    if (e !== 'en_camino' && e !== 'vencido') { banda?.remove(); return; }
    if (!banda) {
      barra.insertAdjacentHTML('beforeend', '<button class="viaje-banda" id="viaje-banda" type="button" data-accion="viaje-abrir"></button>');
      banda = $('#viaje-banda');
    }
    banda.className = 'viaje-banda b-' + e;
    banda.innerHTML = e === 'en_camino'
      ? '<i class="glifo" aria-hidden="true"></i><span><b>Vas en camino</b> · quedan ' + duracion(viaje.vence - ahoraSrv()) + '</span><span class="ir">Llegué bien' + ic('i-sigue') + '</span>'
      : ic('i-alto') + '<span><b>No has avisado que llegaste</b></span><span class="ir">Avisar' + ic('i-sigue') + '</span>';
  }
  function seccionYoHtml() {
    const e = estadoViaje();
    const activo = e === 'en_camino' || e === 'vencido';
    return '<section class="seccion viaje-yo" id="viaje-yo" aria-labelledby="t-viaje-yo"><h2 id="t-viaje-yo">Avisar que llegué</h2>' +
      (activo ? trayectoHtml() : '<p class="suave">Cuando vuelves de noche o vas a un lugar nuevo, tus contactos ven si vas en camino y si llegaste bien. No tienen que instalar nada y se apaga solo.</p>') +
      '<button class="btn ' + (activo ? '' : 'primario ') + 'grande" type="button" data-accion="viaje-abrir">' + ic('i-ruta') + (e === 'en_camino' ? 'Ver mi viaje' : e === 'vencido' ? 'Avisar que llegué' : 'Compartir mi viaje') + '</button></section>';
  }
  function refrescar() {
    pintarBanda();
    const y = $('#viaje-yo');
    if (y) y.outerHTML = seccionYoHtml();
  }
  // Tarjetas en Comunidad, Yo y Ayuda (puente nuevo). Sin él, una sección propia en Yo.
  if (Array.isArray(s.entradas)) {
    s.entradas.push(
      { donde: 'comunidad', id: 'llegue-bien', titulo: 'Llegué bien', texto: 'Comparte tu viaje un rato: tus contactos ven si llegaste bien. Se apaga solo.', icono: 'i-ruta', accion: 'viaje-abrir', familia: 'barrio', orden: 30 },
      { donde: 'yo', id: 'llegue-bien', titulo: 'Avisar que llegué', texto: 'Tus contactos ven si vas en camino y si llegaste bien.', icono: 'i-ruta', accion: 'viaje-abrir', familia: 'barrio', orden: 10 },
      { donde: 'ayuda', id: 'encerrona', titulo: 'Encerrona', texto: 'Ponte a salvo y llama al 133. Después avisa a la cuadra con un toque.', icono: 'i-encerrona', accion: 'encerrona', familia: 'delito', orden: 5 },
      { donde: 'ayuda', id: 'avisar-cuadra', titulo: 'Avisar a la cuadra', texto: 'Una alerta urgente donde estás, sin escribir nada.', icono: 'i-megafono', accion: 'cuadra-ayuda', familia: 'delito', orden: 6 },
    );
  } else if (s.vistas && s.vistas.yo) {
    const yoOriginal = s.vistas.yo;
    s.vistas.yo = function (v) {
      const r = yoOriginal.apply(this, arguments);
      if (!v.querySelector('#viaje-yo')) {
        const c = v.querySelector('#contactos');
        if (c) c.insertAdjacentHTML('afterend', seccionYoHtml()); else v.insertAdjacentHTML('beforeend', seccionYoHtml());
      }
      return r;
    };
  }

  // ---------- Llegué bien: pantallas ----------
  const OPCIONES = [[15, '15 min'], [30, '30 min'], [60, '1 hora'], [240, '4 horas']];
  function abrirViaje() {
    const e = estadoViaje();
    if (e === 'en_camino') return enCurso();
    if (e === 'vencido') return vencido();
    return preparar();
  }
  function preparar() {
    const lista = estado.contactos;
    const previo = guardado.leer('viajeMinutos', 30);
    hoja('<header>' + titulo('Avisa que llegaste bien') + cerrar + '</header>' +
      '<p class="lead">Tus contactos ven si vas en camino y si llegaste. Se apaga solo.</p>' +
      '<fieldset class="viaje-grupo"><legend>¿Cuánto te vas a demorar?</legend><div class="viaje-minutos">' +
        OPCIONES.map(([m, t]) => '<button type="button" data-accion="viaje-minutos" data-minutos="' + m + '" aria-pressed="' + (m === previo) + '">' + t + '</button>').join('') +
      '</div></fieldset>' +
      (lista.length
        ? '<fieldset class="viaje-grupo"><legend>¿A quién le avisas?</legend><div class="viaje-contactos">' +
            lista.map((c, i) => '<label><input type="checkbox" name="viaje-contacto" value="' + i + '" checked><span><b>' + esc(c.nombre) + '</b><span class="suave num">' + esc(c.fono) + '</span></span></label>').join('') +
          '</div></fieldset>'
        : '<p class="nota">' + ic('i-info') + '<span>No tienes contactos de confianza. Puedes mandar el enlace por WhatsApp u otra app, o agregarlos en <a href="#yo" data-cerrar>Yo</a>.</span></p>') +
      '<button class="btn primario grande enorme" type="button" data-accion="viaje-empezar">' + ic('i-ruta') + 'Empezar a compartir</button>' +
      '<p class="suave chico" id="viaje-estado" role="status">Mientras dura, se comparte tu ubicación aproximada (unos 100 m) cada minuto. Todo se borra una hora después.</p>');
  }
  async function empezar(boton) {
    const m = Number($('#hoja [data-minutos][aria-pressed="true"]')?.dataset.minutos || 30);
    const elegidos = $$('#hoja input[name="viaje-contacto"]:checked').map((x) => estado.contactos[Number(x.value)]).filter(Boolean);
    guardado.escribir('viajeMinutos', m);
    cargando(boton, true);
    pedirPermisoNotis();
    const p = await ubicacionActual();
    const cuerpo = Object.assign({ minutos: m }, p ? s.redondo(p) : {});
    try {
      const r = await api('/viajes', { metodo: 'POST', cuerpo, auth: true });
      viaje = { id: r.id, clave: r.clave, fonos: elegidos.map((c) => c.fono), preguntado: false, avisadoFin: false, subido: p ? Date.now() : 0 };
      aplicar(r);
      arrancarRelojes();
      programarNotis();
      mandarEnlace(!p);
    } catch (e) {
      cargando(boton, false);
      decir('viaje-estado', e.sinRed ? 'Sin conexión: tus contactos no podrían ver el viaje. Inténtalo cuando vuelva la señal.' : e.message);
    }
  }
  function mandarEnlace(sinGps) {
    const n = viaje.fonos?.length || 0;
    hoja('<header>' + titulo('Manda el enlace') + cerrar + '</header>' +
      '<p class="lead">La app no manda nada sola: tú eliges por dónde. Quien lo abra ve si llegaste bien, sin instalar nada.</p>' +
      (sinGps ? '<p class="nota">' + ic('i-info') + '<span>No pudimos leer tu ubicación. Tus contactos verán si llegaste, pero no por dónde vas.</span></p>' : '') +
      (n ? '<a class="btn primario grande enorme" href="' + smsA(viaje.fonos, textoEnlace()) + '">' + ic('i-mensaje') + 'Enviar por SMS a ' + s.plural(n, 'contacto', 'contactos') + '</a>' : '') +
      '<button class="btn grande' + (n ? '' : ' primario enorme') + '" type="button" data-accion="viaje-compartir">' + ic('i-compartir') + (navigator.share ? 'Compartir por WhatsApp u otra app' : 'Copiar el enlace') + '</button>' +
      '<button class="enlace" type="button" data-accion="viaje-abrir">Listo, ya lo mandé</button>');
  }
  async function compartirEnlace() {
    const texto = textoEnlace();
    if (navigator.share) {
      try { await navigator.share({ text: texto }); return; } catch (e) { if (e.name === 'AbortError') return; }
    }
    try {
      await navigator.clipboard.writeText(texto);
      s.tostada('Enlace copiado. Pégalo en WhatsApp o donde quieras.');
    } catch {
      s.tostada('No se pudo copiar el enlace desde aquí.');
    }
  }
  function enCurso() {
    const resta = viaje.vence - ahoraSrv();
    const tope = viaje.vence - viaje.creado >= 4 * 3600;
    hoja('<header>' + titulo('Vas en camino') + cerrar + '</header>' + trayectoHtml() +
      '<p class="lead num">Quedan ' + duracion(resta) + '. Tus contactos ven tu última ubicación, a unos 100 m.</p>' +
      '<button class="btn primario grande enorme" type="button" data-accion="viaje-llegue">' + ic('i-check') + 'Llegué bien</button>' +
      '<button class="btn grande" type="button" data-accion="viaje-mas"' + (tope ? ' disabled' : '') + '>' + ic('i-reloj') + (tope ? 'Ya llegaste al máximo de 4 horas' : 'Necesito 15 min más') + '</button>' +
      '<p class="suave" id="viaje-estado" role="status"></p>' +
      '<details class="viaje-opciones"><summary>Más opciones</summary><div class="acciones apiladas">' +
        '<button class="btn" type="button" data-accion="viaje-reenviar">' + ic('i-compartir') + 'Mandar el enlace otra vez</button>' +
        '<button class="btn" type="button" data-accion="viaje-dejar">' + ic('i-x') + 'Dejar de compartir ahora</button>' +
      '</div></details>');
  }
  function pregunta() {
    hoja('<header>' + titulo('¿Llegaste bien?') + cerrar + '</header>' +
      '<p class="lead num">Tu viaje termina a las ' + hora(viaje.vence) + '. Si no avisas, tus contactos verán que no has confirmado.</p>' +
      '<button class="btn primario grande enorme" type="button" data-accion="viaje-llegue">' + ic('i-check') + 'Sí, llegué bien</button>' +
      '<button class="btn grande" type="button" data-accion="viaje-mas">' + ic('i-reloj') + 'Todavía no: 15 min más</button>' +
      '<p class="suave" id="viaje-estado" role="status"></p>');
  }
  function vencido() {
    const fonos = viaje.fonos || [];
    hoja('<header>' + titulo('¿Llegaste bien?') + cerrar + '</header>' + trayectoHtml() +
      '<p class="lead">Se acabó el tiempo y tus contactos ven: «No ha confirmado que llegó».</p>' +
      '<button class="btn primario grande enorme" type="button" data-accion="viaje-llegue">' + ic('i-check') + 'Sí, llegué bien</button>' +
      (fonos.length ? '<a class="btn grande" id="viaje-sms-vencido" href="' + smsA(fonos, 'Mi viaje compartido terminó y todavía no llego. Te aviso apenas llegue. (SOSpechoso)') + '">' + ic('i-mensaje') + 'Avisar que sigo en camino</a>' : '') +
      '<p class="suave" id="viaje-estado" role="status"></p>' +
      '<p class="peligro">' + ic('i-alto') + '<span>¿Estás en peligro? <a href="tel:133">Llama al 133</a>.</span></p>');
    // El SMS lleva tu ubicación exacta: sale de tu teléfono, no del servidor.
    ubicacionActual().then((p) => {
      const a = $('#viaje-sms-vencido');
      if (a && p) a.href = smsA(fonos, 'Mi viaje compartido terminó y todavía no llego. Estoy aquí: ' + osm(p) + ' Te aviso apenas llegue. (SOSpechoso)');
    });
  }
  function llegada() {
    const fonos = viaje.fonos || [];
    hoja('<header>' + titulo('Qué bueno que llegaste') + cerrar + '</header>' +
      '<div class="viaje-feliz">' + s.quiltro('feliz') + trayectoHtml() + '</div>' +
      '<p class="lead">Tus contactos ya ven «Llegó bien». El enlace se borra solo a las ' + hora(viaje.se_borra) + '.</p>' +
      (fonos.length ? '<a class="btn grande" href="' + smsA(fonos, 'Llegué bien. (SOSpechoso)') + '">' + ic('i-mensaje') + 'Avisar también por SMS</a>' : '') +
      '<button class="btn primario grande" type="button" data-cerrar>Listo</button>');
  }
  async function llegue(boton) {
    cargando(boton, true);
    try {
      aplicar(await api('/viajes/' + viaje.id + '/llegue', { metodo: 'POST', auth: true }));
      cancelarNotis();
      llegada();
    } catch (e) {
      cargando(boton, false);
      if (e.estado === 404) { limpiar(); s.cerrarHoja(); s.tostada('Ese viaje ya no existe: se borró solo.'); return; }
      decir('viaje-estado', e.sinRed ? 'Sin conexión: no pudimos avisar. Toca otra vez cuando haya señal o avísales por SMS.' : e.message);
    }
  }
  async function masTiempo(boton) {
    cargando(boton, true);
    try {
      aplicar(await api('/viajes/' + viaje.id + '/extender', { metodo: 'POST', cuerpo: { minutos: 15 }, auth: true }));
      viaje.preguntado = false;
      viaje.avisadoFin = false;
      guardar();
      programarNotis();
      enCurso();
      s.tostada('Listo: ahora termina a las ' + hora(viaje.vence) + '.');
    } catch (e) {
      cargando(boton, false);
      if (e.estado === 409) { await sincronizar(); abrirViaje(); return; }
      decir('viaje-estado', e.sinRed ? 'Sin conexión: no pudimos sumar tiempo.' : e.message);
    }
  }
  let confirmaDejar = false;
  async function dejar(boton) {
    if (!confirmaDejar) {
      confirmaDejar = true;
      boton.lastChild.textContent = '¿Seguro? Toca otra vez';
      setTimeout(() => { confirmaDejar = false; if (boton.isConnected) boton.lastChild.textContent = 'Dejar de compartir ahora'; }, 5000);
      return;
    }
    confirmaDejar = false;
    cargando(boton, true);
    try {
      await api('/viajes/' + viaje.id, { metodo: 'DELETE', auth: true });
    } catch (e) {
      if (e.estado !== 404) { cargando(boton, false); s.tostada(e.sinRed ? 'Sin conexión: inténtalo cuando vuelva la señal.' : e.message); return; }
    }
    limpiar();
    s.cerrarHoja();
    s.tostada('Dejaste de compartir. El enlace ya no muestra nada.');
  }

  // ---------- Llegué bien: relojes, ubicación y avisos ----------
  let relojSubida = 0;
  let relojBanda = 0;
  function arrancarRelojes() {
    clearInterval(relojSubida);
    clearInterval(relojBanda);
    if (!viaje) return;
    relojSubida = setInterval(() => { if (estadoViaje() === 'en_camino') subir(); }, 60000);
    relojBanda = setInterval(revisar, 15000);
  }
  let subiendo = false;
  async function subir() {
    if (subiendo || estadoViaje() !== 'en_camino') return;
    subiendo = true;
    try {
      const p = await ubicacionActual();
      if (!p || !viaje) return;
      const r = await api('/viajes/' + viaje.id, { metodo: otroOrigen() ? 'POST' : 'PUT', cuerpo: s.redondo(p), auth: true });
      viaje.subido = Date.now();
      aplicar(r);
    } catch (e) {
      if (e.estado === 404) limpiar();
      else if (e.estado === 409) await sincronizar();
    } finally {
      subiendo = false;
    }
  }
  async function sincronizar() {
    if (!viaje) return;
    try {
      aplicar(await api('/viajes/' + viaje.id, { auth: true }));
    } catch (e) {
      if (e.estado === 404) limpiar();
    }
  }
  function revisar() {
    const e = estadoViaje();
    if (!e) return;
    pintarBanda();
    const visible = document.visibilityState === 'visible';
    if (e === 'en_camino' && !viaje.preguntado && ahoraSrv() >= viaje.vence - 300) {
      viaje.preguntado = true;
      guardar();
      s.notificar('¿Llegaste bien?', 'Tu viaje compartido termina en 5 minutos. Avisa en SOSpechoso si llegaste.');
      if (visible && !hojaAbierta()) pregunta();
    } else if (e === 'vencido' && !viaje.avisadoFin) {
      viaje.avisadoFin = true;
      guardar();
      s.notificar('No has avisado que llegaste', 'Tus contactos ven que no has confirmado. Abre SOSpechoso para avisarles.');
      if (visible && !hojaAbierta()) vencido();
    } else if (e === 'llego' && viaje.se_borra && ahoraSrv() > viaje.se_borra) {
      limpiar();
    }
  }
  document.addEventListener('visibilitychange', async () => {
    if (document.visibilityState !== 'visible' || !viaje) return;
    await sincronizar();
    if (estadoViaje() === 'en_camino' && Date.now() - (viaje?.subido || 0) > 50000) subir();
    revisar();
  });

  // Notificaciones programadas en la APK: llegan aunque la app esté cerrada.
  const NOTI_PREGUNTA = 7301;
  const NOTI_FIN = 7302;
  async function pedirPermisoNotis() {
    try {
      if (s.enTauri) { await s.invocar('plugin:notification|request_permission'); return; }
      if ('Notification' in window && Notification.permission === 'default') await Notification.requestPermission();
    } catch { /* sin soporte */ }
  }
  async function cancelarNotis() {
    if (!s.enTauri) return;
    try { await s.invocar('plugin:notification|cancel', { notifications: [NOTI_PREGUNTA, NOTI_FIN] }); } catch { /* falta permiso */ }
  }
  async function programarNotis() {
    if (!s.enTauri || !viaje) return;
    await cancelarNotis();
    const local = (t) => new Date((t - (viaje.desfase || 0)) * 1000);
    const en = (id, t, title, body) => s.invocar('plugin:notification|notify', {
      options: { id, title, body, schedule: { at: { date: local(t), repeating: false, allowWhileIdle: true } } },
    }).catch(() => {});
    if (viaje.vence - 300 > ahoraSrv()) await en(NOTI_PREGUNTA, viaje.vence - 300, '¿Llegaste bien?', 'Tu viaje compartido termina en 5 minutos. Avisa si llegaste.');
    await en(NOTI_FIN, viaje.vence, 'No has avisado que llegaste', 'Tus contactos ven que no has confirmado. Abre SOSpechoso para avisarles.');
  }

  // ---------- acciones ----------
  Object.assign(s.acciones, {
    'encerrona': encerrona1,
    'encerrona-avisar': encerrona2,
    'encerrona-color': (t) => {
      enc.color = t.getAttribute('aria-pressed') === 'true' ? '' : t.dataset.color;
      $$('#hoja [data-accion="encerrona-color"]').forEach((b) => b.setAttribute('aria-pressed', String(b.dataset.color === enc.color)));
    },
    'encerrona-publicar': encerronaPublicar,
    'cuadra-ayuda': cuadra1,
    'cuadra-publicar': cuadraPublicar,
    'viaje-abrir': abrirViaje,
    'viaje-minutos': (t) => $$('#hoja [data-accion="viaje-minutos"]').forEach((b) => b.setAttribute('aria-pressed', String(b === t))),
    'viaje-empezar': empezar,
    'viaje-compartir': compartirEnlace,
    'viaje-reenviar': () => mandarEnlace(false),
    'viaje-llegue': llegue,
    'viaje-mas': masTiempo,
    'viaje-dejar': dejar,
  });

  // ---------- arranque ----------
  ponerIconos();
  if (viaje && !(viaje.id && viaje.clave)) limpiar();
  if (viaje) {
    pintarBanda();
    arrancarRelojes();
    setTimeout(async () => { await sincronizar(); revisar(); }, 0);
  }
});
