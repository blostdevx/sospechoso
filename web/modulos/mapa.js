// SOSpechoso — módulo mapa: agrupación de pines, mis lugares, perfiles de alerta,
// alertas en vivo por zonas y «Ajustar el lugar» al avisar. AGPL-3.0-or-later.
//
// El mapa principal lo crea app.js (s.mapa, evento 'mapa'); aquí solo se engancha.
// Los mapas chicos de las hojas (elegir un lugar, ajustar el punto de un aviso) son
// propios y cargan MapLibre solo si hace falta.
(window.SOSP_MODULOS = window.SOSP_MODULOS || []).push(function (s) {
  'use strict';
  const { $, $$, esc, ic, guardado } = s;

  // ---------- constantes ----------
  const EJEMPLO = { lat: -33.4378, lon: -70.6505 };
  const RADIOS = [500, 1500, 3000];
  const MAX_LUGARES = 5;
  const SUGERIDOS = ['Casa', 'Trabajo', 'Colegio', 'Papás'];
  const AJUSTE_MAX_M = 300;
  const ACTIVOS = new Set(['sin_confirmar', 'probable', 'confirmado']);
  const FAMS = s.FAMILIAS.map(([f]) => f);
  const PERFILES = [
    ['tranquilo', 'Tranquilo', 'Solo urgencias: robos en curso, disparos, peleas, incendios y accidentes.'],
    ['normal', 'Normal', 'Urgencias y hasta 3 avisos al día de lo que está pasando hoy.'],
    ['alerta', 'Alerta', 'Todo lo nuevo de tus líneas, sin límite diario.'],
  ];
  const CONFIG_DEFECTO = {
    activo: true, propio: false,
    teselas: 'https://tiles.openfreemap.org/planet',
    glifos: 'https://tiles.openfreemap.org/fonts/{fontstack}/{range}.pbf',
    atribucion: '<a href="https://openfreemap.org">OpenFreeMap</a> · <a href="https://www.openmaptiles.org/">© OpenMapTiles</a> · Datos de <a href="https://www.openstreetmap.org/copyright">© colaboradores de OpenStreetMap</a>',
  };
  const LOCALE = {
    'AttributionControl.ToggleAttribution': 'Mostrar u ocultar los créditos del mapa',
    'AttributionControl.MapFeedback': 'Corregir el mapa',
    'Map.Title': 'Mapa',
    'Marker.Title': 'Marcador',
    'NavigationControl.ZoomIn': 'Acercar',
    'NavigationControl.ZoomOut': 'Alejar',
    'NavigationControl.ResetBearing': 'Apuntar al norte',
    'Popup.Close': 'Cerrar',
    'CooperativeGesturesHandler.WindowsHelpText': 'Usa Ctrl + rueda para acercar el mapa',
    'CooperativeGesturesHandler.MacHelpText': 'Usa ⌘ + rueda para acercar el mapa',
    'CooperativeGesturesHandler.MobileHelpText': 'Usa dos dedos para mover el mapa',
  };

  // Íconos que faltan en el sprite de index.html (mismo trazo).
  const SIMBOLOS = {
    'i-campana': '<path d="M6 16V11a6 6 0 0 1 12 0v5l1.5 2h-15z"/><path d="M10 20.5a2 2 0 0 0 4 0"/>',
    'i-lugar': '<circle cx="12" cy="12" r="8.5"/><circle cx="12" cy="12" r="3.5"/>',
    'i-luna': '<path d="M19 14.5A7.5 7.5 0 0 1 9.5 5a7.5 7.5 0 1 0 9.5 9.5z"/>',
  };
  const defs = document.querySelector('svg.oculto defs');
  if (defs) {
    for (const [id, d] of Object.entries(SIMBOLOS)) {
      if (document.getElementById(id)) continue;
      defs.insertAdjacentHTML('beforeend', '<symbol id="' + id + '" viewBox="0 0 24 24">' + d + '</symbol>');
    }
  }

  // ---------- utilidades ----------
  const sinMovimiento = () => document.documentElement.dataset.mov !== 'pleno';
  const temaOscuro = matchMedia('(prefers-color-scheme: dark)');
  const nf = (n, d = 0) => Number(n).toLocaleString('es-CL', { maximumFractionDigits: d });
  const radioTxt = (r) => s.radioTxt(r);
  const familia = (a) => (s.CAT[a.categoria] || s.CAT.otro).familia;
  const redondear = (p) => ({ lat: Number(p.lat.toFixed(3)), lon: Number(p.lon.toFixed(3)) });
  const colorVar = (v) => getComputedStyle(document.documentElement).getPropertyValue(v).trim();
  const lngLat = (p) => [p.lon, p.lat];
  const desdeLngLat = (ll) => ({ lat: ll.lat, lon: ll.lng });
  const enHoja = () => !$('#velo')?.classList.contains('oculto');
  const RT = 6371000;
  const rad = (g) => (g * Math.PI) / 180;
  const grad = (r) => (r * 180) / Math.PI;
  function metros(a, b) {
    const h = Math.sin(rad(b.lat - a.lat) / 2) ** 2 + Math.cos(rad(a.lat)) * Math.cos(rad(b.lat)) * Math.sin(rad(b.lon - a.lon) / 2) ** 2;
    return 2 * RT * Math.asin(Math.min(1, Math.sqrt(h)));
  }
  function rumboDe(a, b) {
    const y = Math.sin(rad(b.lon - a.lon)) * Math.cos(rad(b.lat));
    const x = Math.cos(rad(a.lat)) * Math.sin(rad(b.lat)) - Math.sin(rad(a.lat)) * Math.cos(rad(b.lat)) * Math.cos(rad(b.lon - a.lon));
    return (grad(Math.atan2(y, x)) + 360) % 360;
  }
  function mover(p, m, g) {
    const d = m / RT, t = rad(g), la = rad(p.lat), lo = rad(p.lon);
    const la2 = Math.asin(Math.sin(la) * Math.cos(d) + Math.cos(la) * Math.sin(d) * Math.cos(t));
    const lo2 = lo + Math.atan2(Math.sin(t) * Math.sin(d) * Math.cos(la), Math.cos(d) - Math.sin(la) * Math.sin(la2));
    return { lat: grad(la2), lon: grad(lo2) };
  }
  const VACIO = { type: 'FeatureCollection', features: [] };
  function circulo(c, r) {
    const pts = [];
    for (let i = 0; i <= 72; i++) { const q = mover(c, r, (i / 72) * 360); pts.push([q.lon, q.lat]); }
    return { type: 'FeatureCollection', features: [{ type: 'Feature', properties: {}, geometry: { type: 'Polygon', coordinates: [pts] } }] };
  }
  function caja(c, r) {
    const n = mover(c, r, 0), e = mover(c, r, 90), su = mover(c, r, 180), o = mover(c, r, 270);
    return [[o.lon, su.lat], [e.lon, n.lat]];
  }
  function servidor() {
    if (s.servidor) return s.servidor();
    const propio = guardado.leer('servidor', '');
    if (propio) return propio.replace(/\/+$/, '');
    if (!s.enTauri && /^https?:$/.test(location.protocol)) return '';
    return 'https://sospechoso.vigoris.tech';
  }
  const listaAvisos = () => (Array.isArray(ultimosAvisos) ? ultimosAvisos : s.estado.avisos || []);
  let ultimosAvisos = null;

  // ---------- estado del módulo ----------
  const m = {
    lugares: (guardado.leer('lugares', []) || []).filter((l) => l && Number.isFinite(l.lat) && Number.isFinite(l.lon)).slice(0, MAX_LUGARES),
    alertas: Object.assign(
      { perfil: s.estado.ajustes.soloUrgentes ? 'tranquilo' : 'normal', silencio: true, desde: '23:00', hasta: '07:00', lineas: FAMS.slice() },
      guardado.leer('alertas', {}),
    ),
  };
  const guardarLugares = () => guardado.escribir('lugares', m.lugares);
  function guardarAlertas() {
    guardado.escribir('alertas', m.alertas);
    // «Solo avisos urgentes» equivale al perfil Tranquilo: se mantienen iguales.
    s.estado.ajustes.soloUrgentes = m.alertas.perfil === 'tranquilo';
    guardado.escribir('ajustes', s.estado.ajustes);
    conectarLugares();
  }

  // ---------- MapLibre para los mapas chicos de las hojas ----------
  let cargaLib = null;
  function inyectar(tag, attrs) {
    return new Promise((ok, mal) => {
      const el = document.createElement(tag);
      Object.assign(el, attrs);
      el.onload = () => ok(el);
      el.onerror = () => { el.remove(); mal(new Error('No cargó ' + (attrs.src || attrs.href))); };
      if (tag === 'link') {
        const nuestro = document.querySelector('link[href="modulos/mapa.css"]');
        nuestro ? nuestro.before(el) : document.head.append(el);
      } else document.head.append(el);
    });
  }
  function cargarLib() {
    cargaLib ||= Promise.all([
      document.querySelector('link[href*="maplibre-gl.css"]') ? null : inyectar('link', { rel: 'stylesheet', href: 'vendor/maplibre/maplibre-gl.css' }),
      window.maplibregl ? null : inyectar('script', { src: 'vendor/maplibre/maplibre-gl-csp.js' }),
      window.SOSP_ESTILO_MAPA ? null : inyectar('script', { src: 'modulos/mapa-estilo.js' }),
    ]).then(() => {
      try { if (!window.maplibregl.getWorkerUrl?.()) window.maplibregl.setWorkerUrl('vendor/maplibre/maplibre-gl-csp-worker.js'); } catch { /* ya estaba */ }
      return window.maplibregl;
    }).catch((e) => { cargaLib = null; throw e; });
    return cargaLib;
  }
  let webgl = null;
  function hayWebgl() {
    if (webgl == null) {
      try { const c = document.createElement('canvas'); webgl = !!(c.getContext('webgl2') || c.getContext('webgl')); } catch { webgl = false; }
    }
    return webgl;
  }
  let cfgPromesa = null;
  function config() {
    const absoluto = (u) => (u && u.startsWith('/') ? (servidor() || location.origin) + u : u);
    cfgPromesa ||= s.api('/mapa/config')
      .then((c) => { guardado.escribir('mapaConfig', c); return c; })
      .catch(() => { cfgPromesa = null; return guardado.leer('mapaConfig', null) || CONFIG_DEFECTO; })
      .then((c) => ({ ...c, teselas: absoluto(c.teselas), glifos: absoluto(c.glifos) }));
    return cfgPromesa;
  }
  const mapasPropios = new Set();
  async function crearMapa(contenedor, opciones) {
    const gl = await cargarLib();
    const cfg = await config();
    if (!cfg.activo) { const e = new Error('Mapa apagado'); e.apagado = true; throw e; }
    const mp = new gl.Map({
      container: contenedor,
      style: window.SOSP_ESTILO_MAPA(cfg, temaOscuro.matches),
      minZoom: 9, maxZoom: 18, maxPitch: 0,
      dragRotate: false, pitchWithRotate: false, touchPitch: false, renderWorldCopies: false,
      attributionControl: { compact: true }, locale: LOCALE,
      fadeDuration: sinMovimiento() ? 0 : 250,
      ...opciones,
    });
    mp.touchZoomRotate.disableRotation();
    mp.keyboard.disableRotation();
    mp.sospListo = new Promise((ok) => mp.once('style.load', ok));
    mapasPropios.add(mp);
    vigilarCalles(mp, 'No cargaron las calles. Igual puedes mover el punto: la distancia a ti se calcula bien.');
    return mp;
  }
  // Sin teselas (sin internet, servidor de mapas caído o bloqueado) el mapa queda en blanco:
  // se dice con palabras, y el aviso se va solo apenas llega alguna calle.
  function vigilarCalles(mp, texto) {
    let fallas = 0;
    let vistas = false;
    let pausa = 0;
    let aviso = null;
    const mostrar = (si) => {
      if (si && !aviso) {
        aviso = document.createElement('p');
        aviso.className = 'mapa-sin-calles';
        aviso.setAttribute('role', 'status');
        aviso.innerHTML = ic('i-info') + '<span></span>';
        aviso.lastChild.textContent = texto;
        mp.getContainer().append(aviso);
      }
      if (aviso) aviso.hidden = !si;
    };
    mp.on('error', (e) => {
      if (e.sourceId && e.sourceId !== 'calles') return;
      fallas++;
      clearTimeout(pausa);
      pausa = setTimeout(() => { if (!vistas && fallas) mostrar(true); }, 1500);
    });
    mp.on('sourcedata', (e) => {
      if (e.sourceId !== 'calles' || !e.tile) return;
      vistas = true;
      fallas = 0;
      mostrar(false);
    });
    // El mapa principal puede haber fallado antes de que este módulo se enganchara.
    setTimeout(() => {
      if (vistas) return;
      let hay = false;
      try { hay = ['transportation', 'water', 'landcover', 'place'].some((c) => mp.querySourceFeatures('calles', { sourceLayer: c }).length); } catch { /* sin fuente */ }
      if (!hay) mostrar(true);
    }, 6000);
  }
  // Andén o túnel: si el teléfono cambia de tema, los mapas chicos cambian con él.
  temaOscuro.addEventListener('change', async () => {
    if (!mapasPropios.size) return;
    const cfg = await config();
    for (const mp of mapasPropios) {
      mp.setStyle(window.SOSP_ESTILO_MAPA(cfg, temaOscuro.matches), {
        transformStyle: (antes, nuevo) => ({
          ...nuevo,
          sources: { ...nuevo.sources, ...Object.fromEntries(Object.entries(antes?.sources || {}).filter(([k]) => k !== 'calles')) },
          layers: [...nuevo.layers, ...(antes?.layers || []).filter((l) => l.source && l.source !== 'calles')],
        }),
      });
      mp.once('styledata', () => colorearCapas(mp));
    }
  });
  function capaZona(mp, id) {
    if (mp.getSource(id)) return;
    mp.addSource(id, { type: 'geojson', data: VACIO });
    mp.addLayer({ id: id + '-relleno', type: 'fill', source: id, paint: { 'fill-color': colorVar('--tinta'), 'fill-opacity': 0.05 } });
    mp.addLayer({ id: id + '-borde', type: 'line', source: id, paint: { 'line-color': colorVar('--tinta-2'), 'line-width': 2, 'line-dasharray': [2, 2] } });
  }
  function colorearCapas(mp) {
    for (const l of mp.getStyle()?.layers || []) {
      if (l.id.endsWith('-relleno') && l.type === 'fill') mp.setPaintProperty(l.id, 'fill-color', colorVar('--tinta'));
      if (l.id.endsWith('-borde') && l.type === 'line') mp.setPaintProperty(l.id, 'line-color', colorVar('--tinta-2'));
    }
  }

  // ---------- piezas dibujadas (HTML: accesibles y con el dibujo de la Línea) ----------
  function terminalSvg() {
    return '<svg viewBox="0 0 34 34" aria-hidden="true"><circle class="t-ext" cx="17" cy="17" r="15"/><circle class="t-int" cx="17" cy="17" r="9"/><circle class="t-nucleo" cx="17" cy="17" r="5"/></svg>';
  }
  function elTu() {
    const el = document.createElement('div');
    el.className = 'mapa-tu';
    el.setAttribute('role', 'img');
    el.setAttribute('aria-label', s.estado.posicion?.fuente === 'gps' ? 'Tú' : 'Ubicación de ejemplo');
    el.innerHTML = terminalSvg();
    return el;
  }
  function estacionSvg() {
    return '<svg class="anillo" viewBox="0 0 40 40" aria-hidden="true"><circle cx="20" cy="20" r="16"/></svg>';
  }

  // ---------- mapa principal: agrupación, lugares y zona ----------
  let mapa = null;
  const grupos = new Map();
  let lugaresMarcas = [];
  let pedido = 0;
  let firmaFuente = '';

  // Los pines los pinta app.js (.pin con data-ver = id del aviso). Aquí se calcula qué
  // pines quedan juntos a este zoom; los agrupados se esconden y se dibuja la
  // estación de combinación con el número.
  function pinesDelMapa() {
    if (!mapa) return [];
    return $$('.pin', mapa.getCanvasContainer()).map((el) => {
      const marca = el.closest('.maplibregl-marker') || el;
      const id = Number(el.dataset.ver ?? el.dataset.id ?? el.dataset.aviso ?? marca.dataset.ver);
      return { el, marca, id };
    }).filter((p) => Number.isFinite(p.id));
  }
  const pinVisible = (p) => !p.el.hidden && !p.marca.hidden && !p.el.classList.contains('oculto') && !p.marca.classList.contains('oculto') && getComputedStyle(p.marca).display !== 'none';
  function datosGrupos() {
    if (!mapa?.getSource('sosp-grupos')) return;
    const porId = new Map(listaAvisos().map((a) => [a.id, a]));
    const pines = pinesDelMapa().filter(pinVisible);
    const feats = [];
    for (const p of pines) {
      const a = porId.get(p.id);
      if (!a || !Number.isFinite(a.lat) || !Number.isFinite(a.lon)) continue;
      feats.push({ type: 'Feature', properties: { id: a.id, fam: familia(a), urgente: a.urgente && ACTIVOS.has(a.estado) ? 1 : 0 }, geometry: { type: 'Point', coordinates: [a.lon, a.lat] } });
    }
    const firma = feats.map((f) => f.properties.id + ':' + f.geometry.coordinates.join(',')).sort().join('|');
    if (firma === firmaFuente) { pedirGrupos(); return; }
    firmaFuente = firma;
    mapa.getSource('sosp-grupos').setData({ type: 'FeatureCollection', features: feats });
  }
  const pedirGrupos = () => { cancelAnimationFrame(pedido); pedido = requestAnimationFrame(actualizarGrupos); };
  function actualizarGrupos() {
    if (!mapa?.getSource('sosp-grupos') || !window.maplibregl) return;
    let feats;
    try { feats = mapa.querySourceFeatures('sosp-grupos'); } catch { return; }
    if (!feats.length && firmaFuente) { if (!mapa.isSourceLoaded('sosp-grupos')) return; }
    const sueltos = new Set();
    const vistos = new Set();
    for (const f of feats) {
      const p = f.properties;
      if (!p.cluster) { sueltos.add(p.id); continue; }
      const clave = 'g' + p.cluster_id;
      if (vistos.has(clave)) continue;
      vistos.add(clave);
      const firma = p.point_count + '|' + FAMS.map((x) => p[x] || 0).join(',') + '|' + p.urgentes;
      let reg = grupos.get(clave);
      if (reg && reg.firma !== firma) { reg.marca.remove(); reg = null; }
      if (!reg) {
        reg = { firma, marca: new window.maplibregl.Marker({ element: elGrupo(p), anchor: 'center' }) };
        reg.marca.setLngLat(f.geometry.coordinates).addTo(mapa);
        grupos.set(clave, reg);
      } else reg.marca.setLngLat(f.geometry.coordinates);
      const el = reg.marca.getElement();
      el.dataset.grupo = String(p.cluster_id);
      el.dataset.lon = String(f.geometry.coordinates[0]);
      el.dataset.lat = String(f.geometry.coordinates[1]);
    }
    for (const [k, reg] of grupos) if (!vistos.has(k)) { reg.marca.remove(); grupos.delete(k); }
    // Solo se esconden los pines que el cálculo ya conoce; los nuevos se ven hasta el próximo cálculo.
    const conocidos = new Set(firmaFuente ? firmaFuente.split('|').map((x) => Number(x.split(':')[0])) : []);
    const cargado = mapa.isSourceLoaded('sosp-grupos');
    for (const p of pinesDelMapa()) p.marca.classList.toggle('sosp-agrupado', cargado && conocidos.has(p.id) && !sueltos.has(p.id) && vistos.size > 0);
  }
  function elGrupo(p) {
    const n = p.point_count;
    const b = document.createElement('button');
    b.type = 'button';
    b.className = 'mapa-grupo' + (p.urgentes ? ' urgente' : '') + (n >= 10 ? ' grande' : '');
    b.dataset.accion = 'mapa-grupo';
    const presentes = FAMS.filter((f) => p[f]);
    b.setAttribute('aria-label', n + ' avisos juntos: ' + presentes.map((f) => p[f] + ' de ' + s.NOMBRE_FAM[f]).join(', ') + (p.urgentes ? ', con urgentes' : '') + '. Acercar');
    // Estación de combinación: el anillo se reparte entre las líneas que pasan por aquí.
    let acum = 0;
    const hueco = presentes.length > 1 ? 3 : 0;
    const segs = presentes.map((f) => {
      const largo = (p[f] / n) * 100;
      const trazo = Math.max(largo - hueco, 1);
      const seg = '<circle class="seg fam-' + f + '" cx="24" cy="24" r="19" pathLength="100" stroke-dasharray="' + trazo.toFixed(2) + ' ' + (100 - trazo).toFixed(2) + '" stroke-dashoffset="' + (-acum).toFixed(2) + '"/>';
      acum += largo;
      return seg;
    }).join('');
    b.innerHTML = (p.urgentes ? '<span class="pulso" aria-hidden="true"></span>' : '') +
      '<svg viewBox="0 0 48 48" aria-hidden="true"><circle class="fondo" cx="24" cy="24" r="19"/><g transform="rotate(-90 24 24)">' + segs + '</g></svg><span class="n num">' + n + '</span>';
    return b;
  }
  async function abrirGrupo(t) {
    if (!mapa) return;
    const src = mapa.getSource('sosp-grupos');
    const id = Number(t.dataset.grupo);
    const centro = [Number(t.dataset.lon), Number(t.dataset.lat)];
    let z = 99;
    let hojas = [];
    try { [z, hojas] = await Promise.all([src.getClusterExpansionZoom(id), src.getClusterLeaves(id, 50, 0)]); } catch { /* sin datos */ }
    // Si caen en el mismo punto (la ubicación se redondea a ~100 m), acercar no los separa: se listan.
    const puntos = hojas.map((f) => ({ lon: f.geometry.coordinates[0], lat: f.geometry.coordinates[1] }));
    const juntos = puntos.length > 1 && puntos.every((p) => metros(p, puntos[0]) < 30);
    if (!juntos && z <= mapa.getMaxZoom() && z > mapa.getZoom() + 0.2) {
      mapa.easeTo({ center: centro, zoom: z + 0.3, duration: sinMovimiento() ? 0 : 450 });
      return;
    }
    const lista = hojas.map((f) => listaAvisos().find((a) => a.id === f.properties.id)).filter(Boolean);
    if (!lista.length) return;
    hoja = 'grupo';
    s.abrirHoja('<header><h2 id="hoja-titulo">' + s.plural(lista.length, 'aviso', 'avisos') + ' en el mismo punto</h2><button class="btn icono" type="button" data-cerrar aria-label="Cerrar">' + ic('i-x') + '</button></header>' +
      '<p class="suave">La ubicación se redondea a unos 100 m, así que varios avisos pueden caer en el mismo punto.</p>' +
      '<ul class="grupo-lista">' + lista.map((a) => {
        const c = s.CAT[a.categoria] || s.CAT.otro;
        return '<li><button type="button" class="grupo-item fam-' + c.familia + '" data-ver="' + a.id + '" aria-haspopup="dialog"><span class="disco-cat" aria-hidden="true">' + ic(c.icono) + '</span>' +
          '<span><b>' + esc(a.nombre) + '</b><span class="suave chico">' + esc(a.etiqueta || '') + (a.urgente && ACTIVOS.has(a.estado) ? ' · urgente' : '') + ' · ' + esc(s.distancia(a.distancia_m)) + '</span></span>' + ic('i-sigue') + '</button></li>';
      }).join('') + '</ul>');
  }

  // Hoja de un aviso: la de app.js si existe; si no, una propia con la misma estación.
  let hoja = null;
  let hojaAviso = null;
  function hojaAvisoHtml(a) {
    const c = s.CAT[a.categoria] || s.CAT.otro;
    const est = s.estacionHtml(a).replace(' id="aviso-' + a.id + '"', '');
    return '<header class="hoja-cab fam-' + c.familia + '"><span class="disco-cat" aria-hidden="true">' + ic(c.icono) + '</span><h2 id="hoja-titulo">' + esc(a.nombre) + '</h2>' +
      '<button class="btn icono" type="button" data-cerrar aria-label="Cerrar">' + ic('i-x') + '</button></header>' +
      '<ol class="estaciones en-hoja" data-hoja-aviso="' + a.id + '">' + est + '</ol>' +
      (ACTIVOS.has(a.estado) ? '<div class="acciones"><button class="btn" type="button" data-compartir="' + a.id + '">' + ic('i-compartir') + 'Compartir</button></div>' : '');
  }
  function abrirAviso(id) {
    if (s.abrirAviso) { s.abrirAviso(id); return; }
    const a = listaAvisos().find((x) => x.id === id);
    if (!a) return;
    hoja = 'aviso';
    hojaAviso = id;
    s.abrirHoja(hojaAvisoHtml(a));
  }
  function refrescarHojaAviso() {
    if (hoja !== 'aviso' || !enHoja() || !$('#hoja [data-hoja-aviso]')) return;
    const a = listaAvisos().find((x) => x.id === hojaAviso);
    if (!a) return;
    const voto = document.activeElement?.closest?.('#hoja') ? document.activeElement.dataset.voto : null;
    $('#hoja').innerHTML = hojaAvisoHtml(a);
    $(voto ? '#hoja [data-voto="' + voto + '"]' : '#hoja [data-cerrar]')?.focus();
  }

  // Mis lugares en el mapa principal: placa con el nombre; al tocarla, el mapa va ahí.
  function elLugar(l, i) {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = 'mapa-lugar';
    b.dataset.accion = 'lugar-ver';
    b.dataset.i = String(i);
    b.setAttribute('aria-label', 'Tu lugar ' + l.nombre + ': ver avisos a ' + radioTxt(l.radio));
    b.innerHTML = '<span class="punto" aria-hidden="true">' + terminalSvg() + '</span><span class="placa">' + esc(l.nombre) + '</span>';
    return b;
  }
  function dibujarLugares() {
    if (!mapa || !window.maplibregl) return;
    lugaresMarcas.forEach((mk) => mk.remove());
    lugaresMarcas = m.lugares.map((l, i) => new window.maplibregl.Marker({ element: elLugar(l, i), anchor: 'left', offset: [-22, 0] }).setLngLat(lngLat(l)).addTo(mapa));
  }
  function verLugar(i) {
    const l = m.lugares[i];
    if (!l) return;
    const ir = () => {
      if (!mapa) return;
      mapa.getSource('sosp-zona')?.setData(circulo(l, l.radio));
      mapa.fitBounds(caja(l, l.radio), { padding: 32, animate: !sinMovimiento(), duration: 500 });
      s.emitir('lugar', { ...l, i });
      s.tostada('Mirando ' + l.nombre + ': avisos a ' + radioTxt(l.radio) + '.');
    };
    if (s.estado.vista !== 'mapa' && s.vistas.mapa) { s.ir('mapa'); setTimeout(ir, 350); } else ir();
  }
  function asegurarCapas() {
    if (!mapa || !mapa.isStyleLoaded?.() && !mapa.getStyle?.()) return;
    try {
      if (!mapa.getSource('sosp-zona')) capaZona(mapa, 'sosp-zona');
      if (!mapa.getSource('sosp-grupos')) {
        mapa.addSource('sosp-grupos', {
          type: 'geojson', data: VACIO, cluster: true, clusterRadius: 42, clusterMaxZoom: Math.min(17, Math.round(mapa.getMaxZoom()) - 1),
          clusterProperties: {
            ...Object.fromEntries(FAMS.map((f) => [f, ['+', ['case', ['==', ['get', 'fam'], f], 1, 0]]])),
            urgentes: ['+', ['get', 'urgente']],
          },
        });
        // Capa invisible: hace que el mapa calcule los grupos; se dibujan en HTML.
        mapa.addLayer({ id: 'sosp-grupos-calculo', type: 'circle', source: 'sosp-grupos', paint: { 'circle-radius': 1, 'circle-opacity': 0, 'circle-stroke-width': 0 } });
        firmaFuente = '';
        datosGrupos();
      }
    } catch { /* el estilo aún no está listo: se reintenta con el próximo styledata */ }
  }
  function engancharMapa(mp) {
    if (!mp || mp === mapa) return;
    mapa = mp;
    grupos.clear();
    firmaFuente = '';
    const listo = () => { asegurarCapas(); dibujarLugares(); datosGrupos(); };
    if (mp.loaded?.() || mp.isStyleLoaded?.()) listo();
    mp.on('load', listo);
    mp.on('styledata', asegurarCapas);
    mp.on('render', pedirGrupos);
    mp.on('sourcedata', (e) => { if (e.sourceId === 'sosp-grupos') pedirGrupos(); });
    vigilarCalles(mp, 'No cargaron las calles del mapa. Los avisos se ven igual y la lista los tiene todos.');
    // Si app.js agrega, quita o filtra pines, se recalculan los grupos.
    let pausa = 0;
    new MutationObserver(() => { clearTimeout(pausa); pausa = setTimeout(datosGrupos, 60); })
      .observe(mp.getCanvasContainer(), { childList: true, subtree: true, attributes: true, attributeFilter: ['class', 'hidden'] });
  }
  s.oir('mapa', engancharMapa);
  if (s.mapa) engancharMapa(s.mapa);
  s.oir('avisos', (lista) => {
    if (Array.isArray(lista)) ultimosAvisos = lista;
    datosGrupos();
    refrescarHojaAviso();
    conectarLugares();
  });
  s.oir('cerca', (lista) => { if (Array.isArray(lista)) ultimosAvisos = lista; datosGrupos(); refrescarHojaAviso(); });

  // ---------- mapa chico dentro de la hoja (mis lugares y ajustar el lugar) ----------
  let mapaHoja = null;
  let hojaEl = null;
  let limpiezas = [];
  function limpiarHoja() {
    limpiezas.forEach((f) => { try { f(); } catch { /* nada */ } });
    limpiezas = [];
  }
  async function mapaEnHoja(ranura, centro, zoom) {
    if (!hayWebgl()) throw new Error('webgl');
    if (!mapaHoja) {
      hojaEl = document.createElement('div');
      hojaEl.className = 'mapa-chico-lienzo';
      ranura.append(hojaEl);
      mapaHoja = await crearMapa(hojaEl, { center: lngLat(centro), zoom });
      mapaHoja.getCanvas().setAttribute('aria-label', 'Mapa para elegir un punto. Toca el mapa o mueve el punto con las flechas.');
      await mapaHoja.sospListo;
      capaZona(mapaHoja, 'zona');
    } else {
      ranura.append(hojaEl);
      mapaHoja.resize();
      mapaHoja.jumpTo({ center: lngLat(centro), zoom });
      await mapaHoja.sospListo;
    }
    mapaHoja.getSource('zona')?.setData(VACIO);
    return mapaHoja;
  }
  function sinMapaEnHoja(ranura, texto) {
    ranura.classList.add('sin-mapa');
    ranura.innerHTML = '<div class="franja-aviso">' + ic('i-info') + '<p class="suave">' + texto + '</p></div>';
  }
  // Al cerrar la hoja se sueltan los oyentes del mapa chico.
  const velo = document.getElementById('velo');
  if (velo) {
    new MutationObserver(() => {
      if (enHoja()) return;
      limpiarHoja();
      hoja = null;
      hojaAviso = null;
    }).observe(velo, { attributes: true, attributeFilter: ['class'] });
  }
  function pinTeclado(el, paso, alSoltar) {
    el.tabIndex = 0;
    el.addEventListener('keydown', (e) => {
      const n = e.shiftKey ? 3 : 1;
      const d = { ArrowUp: [n, 0], ArrowDown: [-n, 0], ArrowLeft: [0, -n], ArrowRight: [0, n] }[e.key];
      if (!d) return;
      e.preventDefault();
      e.stopPropagation();
      paso(d);
      alSoltar();
    });
  }

  // ---------- Mis lugares ----------
  let editor = null;
  let pinLugar = null;
  function editorHtml() {
    const l = editor;
    return '<header><h2 id="hoja-titulo">' + (l.i != null ? 'Editar ' + esc(m.lugares[l.i].nombre) : 'Nuevo lugar') + '</h2><button class="btn icono" type="button" data-cerrar aria-label="Cerrar">' + ic('i-x') + '</button></header>' +
      '<div class="campo"><label for="lugar-nombre">Nombre</label><input id="lugar-nombre" maxlength="24" autocomplete="off" placeholder="Ej: Casa de mi abuela" value="' + esc(l.nombre) + '">' +
        '<div class="sugerencias" role="group" aria-label="Nombres rápidos">' + SUGERIDOS.map((n) => '<button type="button" class="lugar-chip" data-accion="lugar-sugerido" data-nombre="' + n + '" aria-pressed="' + (l.nombre === n) + '">' + n + '</button>').join('') + '</div></div>' +
      '<div class="campo"><span class="etiqueta">Dónde queda</span><p class="suave chico">Toca el mapa o arrastra el punto. Con teclado, muévelo con las flechas.</p>' +
        '<div class="mapa-marco en-hoja" id="lugar-mapa"></div>' +
        '<div class="acciones"><button class="btn" type="button" data-accion="lugar-aqui">' + ic('i-mira') + 'Usar mi ubicación</button></div>' +
        '<p class="chico" id="lugar-estado" aria-live="polite"></p></div>' +
      '<div class="campo"><span class="etiqueta" id="l-lugar-radio">Avisarme de lo que pase a</span>' +
        '<div class="segmentos" role="group" aria-labelledby="l-lugar-radio">' + RADIOS.map((r) => '<button type="button" data-accion="lugar-radio" data-valor="' + r + '" aria-pressed="' + (r === l.radio) + '">' + radioTxt(r) + '</button>').join('') + '</div></div>' +
      '<div class="acciones"><button class="btn primario grande" type="button" data-accion="lugar-guardar">Guardar lugar</button></div>' +
      '<p class="nota-privacidad">' + ic('i-escudo') + '<span>Se guarda solo en este teléfono, redondeado a unos 100 m. Para avisarte en vivo, el servidor recibe la zona sin su nombre y no la guarda.</span></p>';
  }
  function estadoLugar() {
    const caja = $('#lugar-estado');
    if (!caja || !editor) return;
    const p = editor.punto;
    const yo = s.estado.posicion;
    caja.textContent = !p ? 'Todavía no eliges dónde queda.'
      : yo?.fuente === 'gps' ? 'Listo: ' + s.distancia(metros(yo, p)) + ' de donde estás ahora. Se guarda redondeado a unos 100 m.'
        : 'Listo: punto elegido. Se guarda redondeado a unos 100 m.';
  }
  function ponerPinLugar(p, { centrar = false } = {}) {
    if (!editor) return;
    editor.punto = redondear(p);
    if (mapaHoja && window.maplibregl && hojaEl?.isConnected) {
      if (!pinLugar) {
        const el = document.createElement('div');
        el.className = 'mapa-pin-lugar';
        el.setAttribute('role', 'img');
        el.setAttribute('aria-label', 'Punto del lugar. Muévelo con las flechas.');
        el.setAttribute('aria-describedby', 'lugar-estado');
        el.innerHTML = terminalSvg();
        pinLugar = new window.maplibregl.Marker({ element: el, draggable: true, anchor: 'center' });
        pinLugar.on('dragend', () => ponerPinLugar(desdeLngLat(pinLugar.getLngLat())));
        pinTeclado(el, ([dn, de]) => { editor.punto = { lat: editor.punto.lat + dn * 0.001, lon: editor.punto.lon + de * 0.001 }; }, () => ponerPinLugar(editor.punto, { centrar: true }));
      }
      pinLugar.setLngLat(lngLat(editor.punto)).addTo(mapaHoja);
      mapaHoja.getSource('zona')?.setData(circulo(editor.punto, editor.radio));
      if (centrar) mapaHoja.easeTo({ center: lngLat(editor.punto), duration: sinMovimiento() ? 0 : 300 });
    }
    estadoLugar();
  }
  async function abrirEditorLugar(i = null) {
    if (i == null && m.lugares.length >= MAX_LUGARES) { s.tostada('Puedes guardar hasta 5 lugares. Quita uno para agregar otro.'); return; }
    const l = i != null ? m.lugares[i] : null;
    editor = { i, nombre: l?.nombre || '', punto: l ? { lat: l.lat, lon: l.lon } : null, radio: l?.radio || 1500 };
    hoja = 'lugar';
    s.abrirHoja(editorHtml());
    estadoLugar();
    const ranura = $('#lugar-mapa');
    const base = editor.punto || s.estado.posicion || EJEMPLO;
    try {
      const mp = await mapaEnHoja(ranura, base, editor.punto ? 15 : 14.5);
      if (hoja !== 'lugar' || !ranura.isConnected) return;
      const tocar = (e) => ponerPinLugar(desdeLngLat(e.lngLat));
      mp.on('click', tocar);
      limpiezas.push(() => mp.off('click', tocar), () => { pinLugar?.remove(); });
      if (editor.punto) ponerPinLugar(editor.punto);
    } catch {
      if (ranura.isConnected) sinMapaEnHoja(ranura, 'No se puede mostrar el mapa en este teléfono. Puedes guardar el lugar con «Usar mi ubicación».');
    }
  }
  function guardarLugar() {
    if (!editor) return;
    const nombre = ($('#lugar-nombre')?.value || '').trim().replace(/\s+/g, ' ').slice(0, 24);
    if (!nombre) { s.tostada('Ponle un nombre, por ejemplo Casa.'); $('#lugar-nombre')?.focus(); return; }
    if (!editor.punto) { s.tostada('Marca dónde queda: toca el mapa o usa tu ubicación.'); return; }
    if (m.lugares.some((l, k) => k !== editor.i && l.nombre.toLowerCase() === nombre.toLowerCase())) { s.tostada('Ya tienes un lugar llamado ' + nombre + '.'); return; }
    const l = { nombre, ...redondear(editor.punto), radio: editor.radio };
    if (editor.i != null) m.lugares[editor.i] = l;
    else m.lugares.push(l);
    guardarLugares();
    editor = null;
    s.cerrarHoja();
    s.tostada(nombre + ' quedó guardado. Te avisaremos de lo que pase a ' + radioTxt(l.radio) + '.');
    lugaresCambiaron();
  }
  function quitarLugar(i) {
    const l = m.lugares[i];
    if (!l) return;
    m.lugares.splice(i, 1);
    guardarLugares();
    s.tostada('Quitaste ' + l.nombre + '.');
    lugaresCambiaron();
  }
  function lugaresCambiaron() {
    const caja = $('#lugares-lista');
    if (caja) caja.outerHTML = lugaresListaHtml();
    dibujarLugares();
    conectarLugares(true);
  }
  function lugaresListaHtml() {
    const n = m.lugares.length;
    return '<div id="lugares-lista" class="seccion">' +
      (n ? '<ul class="lugares">' + m.lugares.map((l, i) => '<li><span class="punto-lugar" aria-hidden="true"></span><span class="lugar-texto"><b>' + esc(l.nombre) + '</b><span class="suave chico">Avisos a ' + radioTxt(l.radio) + '</span></span>' +
        '<span class="lugar-botones">' + (s.vistas.mapa ? '<button class="btn icono" type="button" data-accion="lugar-ver" data-i="' + i + '" aria-label="Ver ' + esc(l.nombre) + ' en el mapa">' + ic('i-pin') + '</button>' : '') +
        '<button class="btn" type="button" data-accion="lugar-editar" data-i="' + i + '" aria-label="Editar ' + esc(l.nombre) + '">Editar</button>' +
        '<button class="btn icono" type="button" data-accion="lugar-quitar" data-i="' + i + '" aria-label="Quitar ' + esc(l.nombre) + '">' + ic('i-x') + '</button></span></li>').join('') + '</ul>'
        : '<div class="vacio-lugares"><span class="punto-lugar" aria-hidden="true"></span><p class="suave">Aún no guardas lugares. Agrega tu casa, el trabajo o el colegio de tus hijos para saber qué pasa ahí aunque no estés.</p></div>') +
      (n < MAX_LUGARES ? '<div><button class="btn primario" type="button" data-accion="lugar-nuevo">' + ic('i-mas') + (n ? 'Agregar otro lugar' : 'Agregar un lugar') + '</button></div>'
        : '<p class="suave chico">Llegaste al máximo de 5 lugares.</p>') +
      '<p class="suave chico num">' + n + ' de ' + MAX_LUGARES + ' lugares</p></div>';
  }
  function volverHtml() {
    return '<div><a class="enlace volver" href="#yo">' + ic('i-vuelve') + 'Volver a Yo</a></div>';
  }
  s.vistas.lugares = (v) => {
    v.innerHTML = volverHtml() + '<section class="seccion" aria-labelledby="t-lugares"><h2 id="t-lugares">Mis lugares</h2>' +
      '<p class="suave">Te avisamos de lo que pase cerca de cada uno y los ves en el mapa. Se guardan solo en este teléfono, redondeados a unos 100 m.</p>' +
      lugaresListaHtml() + '</section>';
  };

  // ---------- perfiles de alerta ----------
  function aMinutos(h) { const [a, b] = String(h || '0:0').split(':').map(Number); return (a || 0) * 60 + (b || 0); }
  function enHorarioTranquilo(a = m.alertas, ahora = new Date()) {
    if (!a.silencio) return false;
    const t = ahora.getHours() * 60 + ahora.getMinutes();
    const d = aMinutos(a.desde), h = aMinutos(a.hasta);
    return d === h ? false : d < h ? t >= d && t < h : t >= d || t < h;
  }
  function cupo() {
    const hoy = new Date().toISOString().slice(0, 10);
    if (s.estado.conteoDia?.dia !== hoy) s.estado.conteoDia = { dia: hoy, n: 0 };
    if (s.estado.conteoDia.n >= 3) return false;
    s.estado.conteoDia.n += 1;
    guardado.escribir('conteoDia', s.estado.conteoDia);
    return true;
  }
  // app.js la llama antes de notificar un aviso en vivo cerca de ti. Devuelve
  // true (notificar), false (callar) o undefined (reglas de app.js).
  function politica(inc, ev = { tipo: 'nuevo', aviso: true }) {
    if (!inc) return undefined;
    const a = m.alertas;
    if (inc.urgente) return !!ev.aviso;
    if (ev.tipo !== 'nuevo' || inc.rumor) return false;
    if (a.perfil === 'tranquilo' || enHorarioTranquilo(a)) return false;
    if (!a.lineas.includes(familia(inc))) return false;
    if (a.perfil === 'alerta') return true;
    return !!ev.aviso && cupo();
  }
  s.politicaAlerta = (inc) => politica(inc);

  function alertasHtml() {
    const a = m.alertas;
    return '<fieldset class="perfiles"><legend>¿Cuánto quieres que te avisemos?</legend>' +
        PERFILES.map(([v, t, d]) => '<label class="perfil"><input type="radio" name="perfil-alerta" value="' + v + '"' + (a.perfil === v ? ' checked' : '') + '><span><b>' + t + '</b><span class="suave chico">' + d + '</span></span></label>').join('') +
      '</fieldset>' +
      '<div class="campo"><span class="etiqueta" id="l-lineas">Tus líneas</span><p class="suave chico">De qué te avisamos en Normal y Alerta. Las urgencias llegan siempre.</p>' +
        '<div class="filtros-lineas" role="group" aria-labelledby="l-lineas">' + s.FAMILIAS.map(([f, n]) => '<button type="button" class="linea-chip fam-' + f + '" data-accion="alerta-linea" data-fam="' + f + '" aria-pressed="' + a.lineas.includes(f) + '"><i aria-hidden="true"></i>' + n + '</button>').join('') + '</div></div>' +
      '<label class="ajuste"><span><b>Horario tranquilo</b><span class="suave chico">De noche solo te despiertan las urgencias.</span></span>' +
        '<input type="checkbox" role="switch" class="interruptor" id="alerta-silencio"' + (a.silencio ? ' checked' : '') + '></label>' +
      '<div class="horas"' + (a.silencio ? '' : ' hidden') + '><div class="campo"><label for="alerta-desde">Desde</label><input id="alerta-desde" type="time" value="' + esc(a.desde) + '"></div>' +
        '<div class="campo"><label for="alerta-hasta">Hasta</label><input id="alerta-hasta" type="time" value="' + esc(a.hasta) + '"></div></div>' +
      '<p class="nota-privacidad">' + ic('i-sirena') + '<span>Las urgencias (robos en curso, disparos, peleas, incendios y accidentes) pasan siempre, a cualquier hora.</span></p>';
  }
  s.vistas.alertas = (v) => {
    v.innerHTML = volverHtml() + '<section class="seccion" aria-labelledby="t-alertas"><h2 id="t-alertas">Alertas</h2>' +
      '<p class="suave">Las alertas llegan por lo que pasa cerca de ti y de tus lugares.</p>' + alertasHtml() + '</section>';
  };
  const resumenAlertas = () => PERFILES.find(([v]) => v === m.alertas.perfil)[1] + (m.alertas.silencio ? ' · tranquilo de ' + m.alertas.desde + ' a ' + m.alertas.hasta : '');
  (s.entradas ||= []).push(
    { donde: 'yo', id: 'lugares', titulo: 'Mis lugares', texto: 'Casa, trabajo o colegio: hasta 5, guardados solo en tu teléfono.', icono: 'i-lugar', href: '#lugares', orden: 20 },
    { donde: 'yo', id: 'alertas', titulo: 'Qué avisos te llegan', texto: 'Tranquilo, Normal o Alerta, y horario tranquilo de noche.', icono: 'i-campana', href: '#alertas', orden: 21 },
  );
  document.addEventListener('change', (e) => {
    const t = e.target;
    if (t.name === 'perfil-alerta') { m.alertas.perfil = t.value; guardarAlertas(); s.tostada('Perfil ' + resumenAlertas() + '.'); return; }
    if (t.id === 'alerta-silencio') {
      m.alertas.silencio = t.checked;
      guardarAlertas();
      const horas = $('.horas');
      if (horas) horas.hidden = !t.checked;
      return;
    }
    if ((t.id === 'alerta-desde' || t.id === 'alerta-hasta') && /^\d{2}:\d{2}/.test(t.value)) {
      m.alertas[t.id === 'alerta-desde' ? 'desde' : 'hasta'] = t.value.slice(0, 5);
      guardarAlertas();
    }
  });
  document.addEventListener('input', (e) => {
    if (e.target.id !== 'lugar-nombre' || !editor) return;
    editor.nombre = e.target.value;
    $$('#hoja [data-accion="lugar-sugerido"]').forEach((b) => b.setAttribute('aria-pressed', String(b.dataset.nombre === e.target.value.trim())));
  });

  // ---------- alertas en vivo de tus lugares ----------
  // app.js escucha lo que pasa cerca de ti. Esta conexión cubre tus lugares y, con
  // el perfil Alerta, también lo que app.js no notifica (avisos que no son al instante).
  let fuente = null;
  let claveFuente = '';
  let nombresZonas = [];
  let intentoLugares = 0;
  let relojLugares = 0;
  function conectarLugares(forzar = false) {
    const zonas = [];
    const nombres = [];
    const p = s.estado.posicion;
    if (p && m.alertas.perfil === 'alerta') { zonas.push([p.lat, p.lon, s.estado.ajustes.radio]); nombres.push(null); }
    m.lugares.forEach((l) => { zonas.push([l.lat, l.lon, l.radio]); nombres.push(l.nombre); });
    const txt = zonas.map(([la, lo, r]) => la.toFixed(3) + ',' + lo.toFixed(3) + ',' + Math.round(r)).join(';');
    if (!forzar && txt === claveFuente && fuente && fuente.readyState !== 2) return;
    clearTimeout(relojLugares);
    fuente?.close();
    fuente = null;
    claveFuente = txt;
    nombresZonas = nombres;
    if (!zonas.length || !window.EventSource) return;
    fuente = new EventSource(servidor() + '/api/v1/mapa/eventos?zonas=' + encodeURIComponent(txt));
    fuente.addEventListener('nuevo', alLlegar);
    const mia = fuente;
    mia.onopen = () => { intentoLugares = 0; };
    // Si el servidor respondió con error, el navegador no reintenta solo (igual que en app.js).
    mia.onerror = () => {
      if (mia !== fuente || mia.readyState !== 2) return;
      intentoLugares += 1;
      relojLugares = setTimeout(() => conectarLugares(true), Math.min(120000, 2000 * 2 ** Math.min(intentoLugares, 6)) * (0.5 + Math.random() / 2));
    };
  }
  async function alLlegar(ev) {
    let d;
    try { d = JSON.parse(ev.data); } catch { return; }
    const inc = d.incidente;
    if (!inc || s.estado.misAvisos?.includes(inc.id) || s.estado.notificados?.[inc.id]) return;
    const yo = s.estado.posicion;
    const cercaDeTi = yo && metros(yo, inc) <= s.estado.ajustes.radio;
    if (cercaDeTi && d.aviso) return; // de eso avisa app.js, con la misma política
    const lugar = d.zona != null ? nombresZonas[d.zona] : null;
    if (!politica(inc, d)) return;
    // El SSE no lleva token: se confirma con /cerca que no sea de alguien que bloqueaste.
    try {
      const r = await s.api('/cerca?lat=' + inc.lat.toFixed(3) + '&lon=' + inc.lon.toFixed(3) + '&radio=150', { conToken: true });
      if (!r.incidentes.some((a) => a.id === inc.id)) return;
    } catch (e) { if (!e.sinRed) return; }
    const titulo = inc.nombre + ' ' + s.distancia(inc.distancia_m) + (lugar ? ' de ' + lugar : '');
    const cuerpo = inc.urgente ? 'No salgas a enfrentar a nadie. Si hay peligro, llama al 133.' : inc.texto;
    s.tostada(titulo + ': ' + (inc.etiqueta || 'Sin confirmar'));
    if (!sinMovimiento()) navigator.vibrate?.(inc.urgente ? [180, 90, 180] : 60);
    s.notificar(titulo, cuerpo);
    s.emitir('alerta', { titulo, cuerpo, urgente: !!inc.urgente });
    s.estado.notificados[inc.id] = { t: Date.now(), nombre: inc.nombre };
    guardado.escribir('notificados', s.estado.notificados);
  }
  window.addEventListener('online', () => conectarLugares(true));
  setTimeout(() => conectarLugares(), 1500);

  // ---------- Avisar, paso 3: ajustar el lugar ----------
  let ajuste = null;
  let pinAjuste = null;
  function textoAjuste(b = s.estado.borrador) {
    if (!b.lugar) return 'Donde estás ahora.';
    const yo = s.estado.posicion;
    if (!yo || yo.fuente !== 'gps') return 'En el punto que elegiste.';
    const d = metros(yo, b.lugar);
    return 'A ' + nf(Math.max(10, Math.round(d / 10) * 10)) + ' m de ti, ' + s.rumbo(rumboDe(yo, b.lugar)) + '.';
  }
  s.oir('avisar', (b) => {
    if (b?.paso !== 3) return;
    const ref = $('#ubic-estado')?.closest('section');
    if (!ref || $('#donde-aviso')) return;
    ref.insertAdjacentHTML('afterbegin', '<div class="donde-aviso" id="donde-aviso"><p><b>Dónde</b> <span id="donde-texto">' + esc(textoAjuste(b)) + '</span></p>' +
      '<button class="btn" type="button" data-accion="mapa-ajustar">' + ic('i-pin') + 'Ajustar el lugar</button></div>');
  });
  function limitarAjuste(p) {
    if (!ajuste.tope) return p;
    const d = metros(ajuste.base, p);
    ajuste.topado = d > ajuste.tope + 0.5;
    return ajuste.topado ? mover(ajuste.base, ajuste.tope, rumboDe(ajuste.base, p)) : p;
  }
  function estadoAjuste() {
    const caja = $('#ajuste-estado');
    if (!caja || !ajuste) return;
    const d = metros(ajuste.base, ajuste.punto);
    if (ajuste.ejemplo) {
      caja.textContent = d < 15 ? 'No pudimos leer tu ubicación. Acerca el mapa y toca el lugar.' : 'Punto marcado. Muévelo si no quedó bien.';
      return;
    }
    if (ajuste.yo) {
      caja.textContent = d < 15 ? 'Aquí te ve el teléfono. Mueve el punto si estás en otra parte.' : 'A ' + nf(Math.round(d / 10) * 10) + ' m de lo que dijo el teléfono.';
      return;
    }
    caja.textContent = (d < 15 ? 'Justo donde estás.' : 'A ' + nf(Math.round(d / 10) * 10) + ' m de ti, ' + s.rumbo(rumboDe(ajuste.base, ajuste.punto)) + '.') +
      (ajuste.topado ? ' No puede quedar a más de ' + nf(ajuste.tope) + ' m.' : '');
  }
  function moverPinAjuste(p) {
    ajuste.punto = limitarAjuste(p);
    pinAjuste?.setLngLat(lngLat(ajuste.punto));
    estadoAjuste();
  }
  // yo: marca dónde estás tú, no dónde pasa el aviso.
  // En un computador, mover el punto a mano pide cuenta. Al volver con ella, se retoma solo.
  const MARCAR = 'sosp.marcarAlVolver';
  function pedirCuentaParaMarcar({ aviso = false } = {}) {
    if (aviso) s.guardarBorrador(); else try { sessionStorage.setItem(MARCAR, '1'); } catch { /* sin sesión */ }
    hoja = null;
    s.abrirHoja('<header><h2 id="hoja-titulo" tabindex="-1" data-primero>Marca tu punto con tu cuenta</h2><button class="btn icono" type="button" data-cerrar aria-label="Cerrar">' + ic('i-x') + '</button></header>' +
      '<p>' + (s.enMano() ? 'Sin GPS no podemos saber si estás cerca.' : 'Un computador no tiene GPS, así que no puede probar dónde estás.') + ' Pedimos cuenta para que nadie se haga pasar por vecino de otra cuadra.</p>' +
      '<p class="suave">' + (s.enMano() ? 'O activa la ubicación del teléfono y vuelve a intentar: así no hace falta.' : 'En el teléfono no hace falta: ahí te ubica el GPS.') + '</p>' + (s.cajaCuenta?.({ sinTitulo: true }) || ''));
  }
  function retomarMarca() {
    let toca = false;
    try { toca = !!sessionStorage.getItem(MARCAR); } catch { /* sin sesión */ }
    if (!toca || !s.cuenta?.yo() || s.estado.vista !== 'mapa') return;
    try { sessionStorage.removeItem(MARCAR); } catch { /* sin sesión */ }
    abrirAjuste({ yo: true });
  }
  s.oir('vista', () => setTimeout(retomarMarca, 400));
  s.oir('listo', retomarMarca);
  async function abrirAjuste({ yo = false } = {}) {
    if (yo && s.marcaConCuenta()) { pedirCuentaParaMarcar(); return; }
    const b = s.estado.borrador;
    const c = s.CAT[b.categoria] || s.CAT.otro;
    hoja = 'ajuste';
    ajuste = null; // el de la vez anterior no puede decidir este
    let elegida = null;
    s.abrirHoja('<header><h2 id="hoja-titulo">' + (yo ? '¿Dónde estás?' : '¿Dónde está pasando?') + '</h2><button class="btn icono" type="button" data-cerrar aria-label="Cerrar">' + ic('i-x') + '</button></header>' +
      '<form class="dir-form" id="dir-form"' + (yo ? '' : ' hidden') + '><label for="dir-texto">Escribe tu dirección</label><div class="dir-fila"><input id="dir-texto" type="text" maxlength="120" autocomplete="street-address" enterkeyhint="search" placeholder="Calle, número y comuna" aria-describedby="dir-nota"><button class="btn" type="submit">Buscar</button></div>' +
      '<p class="chico" id="dir-nota" role="status"></p><ul class="dir-lista" id="dir-lista"></ul></form>' +
      '<p class="suave">' + (yo ? 'O arrastra' : 'Arrastra') + ' el punto o toca el mapa. Con teclado, muévelo con las flechas.</p>' +
      '<div class="mapa-marco en-hoja" id="ajuste-mapa"></div>' +
      '<p class="chico" id="ajuste-estado" aria-live="polite">Buscando tu ubicación…</p>' +
      '<div class="acciones"><button class="btn primario" type="button" data-accion="ajuste-usar">' + (yo ? 'Estoy aquí' : 'Usar este lugar') + '</button>' +
      '<button class="btn" type="button" data-accion="ajuste-volver">' + ic('i-mira') + 'Donde estoy</button></div>' +
      '<p class="nota-privacidad">' + ic('i-escudo') + '<span>' + (yo ? 'El punto queda guardado solo en este aparato y lo cambias cuando quieras. Al servidor llega redondeado a unos 100 m.' : 'Igual se publica redondeado a unos 100 m: nadie ve el punto exacto.') + '</span></p>');
    const elegir = (d) => {
      elegida = d;
      if (!ajuste) return;
      ajuste.escrita = true;
      moverPinAjuste(d);
      mapaHoja?.easeTo({ center: lngLat(ajuste.punto), zoom: d.exacta ? 17 : 15, duration: sinMovimiento() ? 0 : 400 });
      $('#ajuste-estado').textContent = d.exacta ? 'Punto en ' + d.nombre + '. Muévelo si no quedó bien.' : 'Encontramos la calle, pero no el número. Mueve el punto hasta tu casa.';
    };
    buscadorDireccion(elegir);
    const gps = await s.ubicar({ forzar: true });
    if (hoja !== 'ajuste' || !enHoja()) return;
    const ejemplo = gps.fuente !== 'gps';
    if (ejemplo && !!s.cuenta?.estado()?.disponible && !s.cuenta.yo()) { pedirCuentaParaMarcar({ aviso: !yo }); return; }
    // Con una lectura gruesa hay que poder corregir más lejos; sin lectura, no hay tope.
    const tope = yo || ejemplo ? 0 : Math.max(AJUSTE_MAX_M, Math.min(5000, Math.round((gps.precision || 0) * 1.5)));
    ajuste = { base: { lat: gps.lat, lon: gps.lon }, punto: null, ejemplo, topado: false, tope, yo, gruesa: (gps.precision ?? Infinity) > 150 };
    ajuste.punto = limitarAjuste((!yo && b.lugar) || ajuste.base);
    estadoAjuste();
    if (!tope && $('#dir-form')) $('#dir-form').hidden = false;
    if (elegida) elegir(elegida);
    const ranura = $('#ajuste-mapa');
    try {
      const mp = await mapaEnHoja(ranura, ajuste.base, ejemplo || (yo && !gps.precision) ? 11 : 15);
      if (hoja !== 'ajuste' || !ranura.isConnected) return;
      // Que se vea entero el círculo: el punto nunca puede salir de él.
      const radio = tope || (ejemplo || (yo && !gps.precision) ? 0 : Math.max(150, Math.min(yo ? 40000 : 5000, gps.precision || 0)));
      if (elegida) mp.jumpTo({ center: lngLat(ajuste.punto), zoom: elegida.exacta ? 17 : 15 });
      else if (radio) {
        mp.fitBounds(caja(ajuste.base, radio), { padding: 34, duration: 0 });
        mp.getSource('zona')?.setData(circulo(ajuste.base, radio));
      }
      const tu = new window.maplibregl.Marker({ element: elTu(), anchor: 'center' }).setLngLat(lngLat(ajuste.base)).addTo(mp);
      const el = document.createElement('div');
      el.className = 'mapa-est mapa-pin fam-' + c.familia + ' e-sin_confirmar';
      el.setAttribute('role', 'img');
      el.setAttribute('aria-label', '' + (yo ? 'Dónde estás.' : 'Punto del aviso.') + ' Muévelo con las flechas.');
      el.setAttribute('aria-describedby', 'ajuste-estado');
      el.innerHTML = estacionSvg() + ic(c.icono);
      pinAjuste = new window.maplibregl.Marker({ element: el, draggable: true, anchor: 'center' }).setLngLat(lngLat(ajuste.punto)).addTo(mp);
      pinAjuste.on('drag', () => moverPinAjuste(desdeLngLat(pinAjuste.getLngLat())));
      pinTeclado(el, ([dn, de]) => { ajuste.punto = mover(mover(ajuste.punto, dn * 20, 0), de * 20, 90); }, () => moverPinAjuste(ajuste.punto));
      const tocar = (e) => moverPinAjuste(desdeLngLat(e.lngLat));
      mp.on('click', tocar);
      limpiezas.push(() => mp.off('click', tocar), () => tu.remove(), () => { pinAjuste?.remove(); pinAjuste = null; });
    } catch {
      if (ranura.isConnected) sinMapaEnHoja(ranura, tope ? 'No se puede mostrar el mapa en este teléfono. El aviso usará tu ubicación, redondeada.' : 'No se puede mostrar el mapa aquí, pero puedes escribir tu dirección.');
    }
  }
  // Se busca al apretar el botón, nunca mientras se escribe: lo pide OpenStreetMap.
  function buscadorDireccion(alElegir) {
    const form = $('#dir-form');
    const nota = $('#dir-nota');
    const lista = $('#dir-lista');
    let vuelta = 0;
    form.addEventListener('submit', async (ev) => {
      ev.preventDefault();
      ev.stopPropagation();
      const texto = $('#dir-texto').value.trim();
      if (texto.length < 4) { nota.textContent = 'Escribe la calle, el número y la comuna.'; $('#dir-texto').focus(); return; }
      const n = ++vuelta;
      const boton = $('button', form);
      boton.disabled = true;
      lista.innerHTML = '';
      nota.textContent = 'Buscando…';
      try {
        const r = await s.api('/direcciones', { metodo: 'POST', cuerpo: { texto }, auth: true });
        if (n !== vuelta || !form.isConnected) return;
        const res = r.resultados;
        nota.textContent = !res.length ? 'No la encontramos. Prueba con la calle y la comuna, o marca el punto en el mapa.' : res.length === 1 ? 'La encontramos.' : 'Elige la tuya:';
        lista.innerHTML = res.map((d, i) => '<li><button type="button" class="dir-op" data-i="' + i + '">' + ic('i-pin') + '<span><b>' + esc(d.nombre) + '</b><span class="chico">' + esc(d.detalle) + '</span></span></button></li>').join('') +
          (res.length ? '<li class="chico dir-fuente">Direcciones de © OpenStreetMap</li>' : '');
        const marcar = (i) => {
          // Queda solo la elegida, para que el mapa se vea.
          $$('.dir-op', lista).forEach((b, k) => { b.setAttribute('aria-pressed', String(k === i)); b.parentElement.hidden = k !== i; });
          if (res.length > 1) nota.textContent = 'Elegiste esta. Para ver las otras, busca de nuevo.';
          alElegir(res[i]);
          $('#ajuste-mapa').scrollIntoView({ block: 'nearest', behavior: sinMovimiento() ? 'auto' : 'smooth' });
        };
        $$('.dir-op', lista).forEach((b, i) => b.addEventListener('click', () => marcar(i)));
        if (res.length === 1) marcar(0);
      } catch (e) {
        if (n !== vuelta || !form.isConnected) return;
        if (e.datos?.detalle?.codigo === 'cuenta_requerida') pedirCuentaParaMarcar(); else nota.textContent = e.message;
      } finally {
        boton.disabled = false;
      }
    });
  }
  function usarAjuste() {
    const b = s.estado.borrador;
    if (!ajuste?.punto) { s.tostada('Espera un momento: seguimos buscando tu ubicación.'); return; }
    const quieto = metros(ajuste.base, ajuste.punto) < 15;
    if (ajuste.ejemplo && quieto && !ajuste.escrita) { s.tostada('Toca el mapa para marcar el lugar.'); return; }
    if (ajuste.yo) {
      s.marcarPosicion(ajuste.punto);
      s.cerrarHoja();
      s.tostada('Listo: usamos el punto que marcaste.');
      return;
    }
    b.lugar = quieto && !ajuste.gruesa ? null : { lat: ajuste.punto.lat, lon: ajuste.punto.lon, sinGps: ajuste.ejemplo };
    if (b.lugar && $('#ubic-estado')) $('#ubic-estado').innerHTML = '';
    s.cerrarHoja();
    const t = $('#donde-texto');
    if (t) t.textContent = textoAjuste(b);
    s.tostada(b.lugar ? 'Listo: el aviso queda en el punto que elegiste.' : 'Listo: el aviso queda donde estás.');
  }

  // ---------- acciones (data-accion) ----------
  Object.assign(s.acciones, {
    'mapa-grupo': (t) => abrirGrupo(t),
    'mapa-aviso': (t) => abrirAviso(Number(t.dataset.aviso)),
    'mapa-ajustar': () => abrirAjuste(),
    'marcar-aqui': () => abrirAjuste({ yo: true }),
    'ajuste-usar': () => usarAjuste(),
    'ajuste-volver': () => { if (ajuste) { moverPinAjuste(ajuste.base); mapaHoja?.easeTo({ center: lngLat(ajuste.base), duration: sinMovimiento() ? 0 : 300 }); } },
    'lugar-ver': (t) => verLugar(Number(t.dataset.i)),
    'lugar-nuevo': () => abrirEditorLugar(null),
    'lugar-editar': (t) => abrirEditorLugar(Number(t.dataset.i)),
    'lugar-quitar': (t) => quitarLugar(Number(t.dataset.i)),
    'lugar-sugerido': (t) => {
      const input = $('#lugar-nombre');
      if (input) input.value = t.dataset.nombre;
      if (editor) editor.nombre = t.dataset.nombre;
      $$('#hoja [data-accion="lugar-sugerido"]').forEach((b) => b.setAttribute('aria-pressed', String(b === t)));
    },
    'lugar-aqui': async (t) => {
      t.classList.add('cargando');
      const p = await s.ubicar({ forzar: true });
      t.classList.remove('cargando');
      if (p.fuente !== 'gps') { s.tostada('No pudimos leer tu ubicación. Toca el mapa para marcar el lugar.'); return; }
      ponerPinLugar(p, { centrar: true });
    },
    'lugar-radio': (t) => {
      if (!editor) return;
      editor.radio = Number(t.dataset.valor);
      $$('#hoja [data-accion="lugar-radio"]').forEach((b) => b.setAttribute('aria-pressed', String(b === t)));
      if (!editor.punto || !mapaHoja) return;
      mapaHoja.getSource('zona')?.setData(circulo(editor.punto, editor.radio));
      // Al cambiar la distancia, mostrar el círculo entero para que se entienda cuánto abarca.
      mapaHoja.fitBounds(caja(editor.punto, editor.radio), { padding: 24, duration: sinMovimiento() ? 0 : 400 });
    },
    'lugar-guardar': () => guardarLugar(),
    'alerta-linea': (t) => {
      const f = t.dataset.fam;
      const lineas = new Set(m.alertas.lineas);
      lineas.has(f) ? lineas.delete(f) : lineas.add(f);
      m.alertas.lineas = FAMS.filter((x) => lineas.has(x));
      guardarAlertas();
      t.setAttribute('aria-pressed', String(lineas.has(f)));
    },
  });

  // Para pruebas y para app.js: lo que el módulo sabe hacer.
  s.mapaModulo = { get mapaHoja() { return mapaHoja; }, lugares: () => m.lugares.slice(), alertas: () => ({ ...m.alertas }), politica, enHorarioTranquilo, verLugar, abrirEditorLugar, abrirAjuste };
});
