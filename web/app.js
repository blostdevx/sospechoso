// SOSpechoso — interfaz sin dependencias. AGPL-3.0-or-later.
(function () {
  'use strict';

  // ---------- utilidades ----------
  const $ = (s, r = document) => r.querySelector(s);
  const $$ = (s, r = document) => Array.from(r.querySelectorAll(s));
  const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
  const ic = (id) => `<svg class="ic" aria-hidden="true"><use href="#${id}"/></svg>`;
  const sinMovimiento = () => (document.documentElement.dataset.mov || (matchMedia('(prefers-reduced-motion: reduce)').matches ? 'suave' : 'pleno')) !== 'pleno';
  const guardado = {
    leer(k, d) { try { const v = localStorage.getItem('sosp.' + k); return v == null ? d : JSON.parse(v); } catch { return d; } },
    escribir(k, v) { try { localStorage.setItem('sosp.' + k, JSON.stringify(v)); } catch { /* sin espacio */ } },
  };
  const enTauri = !!window.__TAURI_INTERNALS__;
  const invocar = (cmd, args) => window.__TAURI_INTERNALS__.invoke(cmd, args);

  // ---------- datos fijos (respaldo sin red; el servidor manda) ----------
  const NUMEROS = {
    '133': ['Carabineros', 'Delito en curso o peligro'],
    '131': ['SAMU (ambulancia)', 'Personas heridas o enfermas'],
    '132': ['Bomberos', 'Fuego, gas, rescate'],
    '134': ['PDI', 'Investigaciones y denuncias'],
    '*4242': ['Denuncia Seguro', 'Dato anónimo de un delito'],
  };
  const CATS = [
    ['robo_en_curso', 'Robo en curso', 'delito', 'i-sirena', true, true, ['133', '131']],
    ['disparos', 'Disparos', 'delito', 'i-disparos', true, true, ['133', '131']],
    ['violencia', 'Pelea o violencia', 'delito', 'i-alto', true, true, ['133', '131']],
    ['robo', 'Robo (ya pasó)', 'delito', 'i-bolso', false, false, ['133', '134', '*4242']],
    ['robo_vehiculo', 'Robo de vehículo', 'delito', 'i-auto', false, true, ['133', '134', '*4242']],
    ['conducta_rara', 'Algo raro está pasando', 'delito', 'i-ojo', false, false, ['133', '*4242']],
    ['incendio', 'Incendio', 'emergencia', 'i-fuego', true, true, ['132', '131']],
    ['accidente', 'Accidente', 'emergencia', 'i-choque', true, true, ['131', '133', '132']],
    ['ruidos', 'Ruidos molestos', 'convivencia', 'i-ruido', false, false, []],
    ['mascota_perdida', 'Mascota perdida', 'mascotas', 'i-huella', false, true, []],
    ['mascota_encontrada', 'Mascota encontrada', 'mascotas', 'i-casa', false, false, []],
    ['luminaria', 'Luminaria apagada', 'barrio', 'i-ampolleta', false, false, []],
    ['basural', 'Microbasural', 'barrio', 'i-basura', false, false, []],
    ['servicio_cortado', 'Corte de luz o agua', 'barrio', 'i-enchufe', false, false, []],
    ['otro', 'Otro', 'barrio', 'i-pin', false, false, []],
  ].map(([clave, nombre, familia, icono, urgente, instante, numeros]) => ({ clave, nombre, familia, icono, urgente, instante, numeros }));
  const CAT = Object.fromEntries(CATS.map((c) => [c.clave, c]));
  const FAMILIAS = [['delito', 'Delitos'], ['emergencia', 'Emergencias'], ['convivencia', 'Convivencia'], ['mascotas', 'Mascotas'], ['barrio', 'Barrio']];
  const NOMBRE_FAM = Object.fromEntries(FAMILIAS);
  const ETIQUETAS = { sin_confirmar: 'Sin confirmar', probable: 'Probable', confirmado: 'Confirmado', descartado: 'Falsa alarma', resuelto: 'Resuelto', caducado: 'Ya pasó' };
  const ACTIVOS = new Set(['sin_confirmar', 'probable', 'confirmado']);
  const MOTIVOS = {
    origen: 'Nacionalidad u origen', color_de_piel: 'Color de piel', estigma: 'Prejuicio', insulto: 'Insulto',
    autotutela: 'Llamado a hacer justicia', senas_fisicas: 'Rasgos físicos', acusacion: 'Acusación a alguien',
    dato_personal: 'Dato personal', sin_conducta: 'Falta la conducta', largo: 'Largo del texto', rumor: 'Suena a cadena o rumor',
    manipulacion: 'Intenta saltarse las reglas',
  };
  // Nombre, puntos para llegar y cuánto pesa su palabra (lo decide sospechoso-core; aquí solo se explica).
  const NIVELES = [['Vecino nuevo', 0, '1'], ['Vecino conocido', 30, '1,2'], ['Vecino confiable', 100, '1,5'], ['Vecino pulento', 250, '1,8'], ['Leyenda del barrio', 600, '2']];
  const LOGROS = [
    ['Ojo de lince', '5 confirmaciones acertadas', 'i-ojo'],
    ['Mente fría', '3 falsas alarmas desmentidas a tiempo', 'i-escudo'],
    ['Rescatista', 'Ayudaste a que una mascota volviera a casa', 'i-huella'],
    ['Farol del barrio', '3 arreglos del barrio verificados', 'i-ampolleta'],
    ['Palabra de oro', '10 avisos confirmados sin ninguna falsa alarma', 'i-check'],
  ];
  const EJEMPLO = { lat: -33.4378, lon: -70.6505, fuente: 'ejemplo' };
  const RADIOS = [500, 1500, 3000];
  // Si cambian las reglas o la política en algo importante, sube esta versión: la app vuelve a pedir aceptarlas.
  const VERSION_TERMINOS = '2026-12-21';
  // Donaciones: con un enlace aquí aparece «Apoya el proyecto» en Yo. Vacío, no aparece.
  const APOYO_URL = 'https://link.mercadopago.cl/vigoristech';
  const MOTIVOS_DENUNCIA = [
    ['apunta_a_persona', 'Apunta a una persona', 'La describe, la acusa o deja reconocerla.'],
    ['discriminacion', 'Discrimina', 'Por origen, nacionalidad, color de piel o apariencia.'],
    ['falso', 'Es falso o engañoso', 'No pasó, exagera o suena a cadena.'],
    ['datos_personales', 'Muestra datos personales', 'Nombres, direcciones, teléfonos o patentes.'],
    ['otro', 'Otro problema', 'Insultos, amenazas, funas o publicidad.'],
  ];

  // ---------- estado ----------
  const nuevoBorrador = () => ({ paso: 1, categoria: null, texto: '', unirA: null, propuesta: null, veredicto: null, gruesa: false });
  const estado = {
    vista: 'mapa',
    filtro: null,
    posicion: guardado.leer('posicion', null),
    avisos: [],
    ahora: Math.floor(Date.now() / 1000),
    sinRed: false,
    actualizado: 0,
    borrador: nuevoBorrador(),
    ajustes: Object.assign({ radio: 1500, soloUrgentes: false, letraGrande: false, movimiento: 'sistema' }, guardado.leer('ajustes', {})),
    contactos: guardado.leer('contactos', []),
    pendientes: guardado.leer('pendientes', []),
    misAvisos: guardado.leer('misAvisos', []),
    notificados: guardado.leer('notificados', {}),
    conteoDia: guardado.leer('conteoDia', { dia: '', n: 0 }),
    denunciados: guardado.leer('denunciados', []),
  };

  // ---------- formato ----------
  const nf = (n, d = 0) => Number(n).toLocaleString('es-CL', { maximumFractionDigits: d });
  const radioTxt = (r = estado.ajustes.radio) => (r < 1000 ? `${nf(r)} m` : `${nf(r / 1000, 1)} km`);
  const distancia = (m) => (m == null ? '' : m < 1000 ? `a ${nf(Math.max(m, 50), 0)} m` : `a ${nf(m / 1000, 1)} km`);
  const RUMBOS = ['al norte', 'al noreste', 'al este', 'al sureste', 'al sur', 'al suroeste', 'al oeste', 'al noroeste'];
  const rumbo = (g) => (g == null ? '' : RUMBOS[Math.round(g / 45) % 8]);
  function hace(seg) {
    if (seg < 60) return 'recién';
    if (seg < 3600) return `hace ${Math.floor(seg / 60)} min`;
    if (seg < 86400) return `hace ${Math.floor(seg / 3600)} h`;
    const d = Math.floor(seg / 86400);
    return `hace ${d} ${d === 1 ? 'día' : 'días'}`;
  }
  const hora = (t) => new Date(t * 1000).toLocaleTimeString('es-CL', { hour: '2-digit', minute: '2-digit', hourCycle: 'h23' });
  // Al servidor solo llegan coordenadas redondeadas (~100 m): la exacta no sale del teléfono.
  const redondo = (p) => ({ lat: Number(p.lat.toFixed(3)), lon: Number(p.lon.toFixed(3)) });
  const plural = (n, uno, varios) => `${nf(n)} ${n === 1 ? uno : varios}`;

  // ---------- red ----------
  function servidor() {
    const propio = guardado.leer('servidor', '');
    if (propio) return propio.replace(/\/+$/, '');
    if (!enTauri && /^https?:$/.test(location.protocol)) return '';
    return 'https://sospechoso.vigoris.tech';
  }
  // Busca un número que, junto al reto, dé un SHA-256 que parte con esos bits en
  // cero. Toma unos segundos y no molesta a nadie; a quien quiera crear miles de
  // teléfonos falsos le sale caro. No usa ningún dato de la persona.
  async function resolverReto(reto, bits) {
    if (!(bits > 0 && bits <= 22)) throw new Error('El servidor pidió algo que esta versión no entiende. Actualiza la app.');
    const enc = new TextEncoder();
    const ceros = (h) => Math.clz32(new DataView(h).getUint32(0));
    const LOTE = 256;
    for (let i = 0; ; i += LOTE) {
      const hashes = await Promise.all(Array.from({ length: LOTE }, (_, k) => crypto.subtle.digest('SHA-256', enc.encode(reto + '.' + (i + k)))));
      const k = hashes.findIndex((h) => ceros(h) >= bits);
      if (k >= 0) return String(i + k);
    }
  }
  // El voto lleva la ubicación redondeada: quien está cerca pesa más. No se guarda.
  const cuerpoVoto = (voto) => (estado.posicion ? { voto, ...redondo(estado.posicion) } : { voto });
  let tokenEnCurso = null;
  async function token() {
    const t = guardado.leer('token', null);
    if (t) return t;
    tokenEnCurso ??= api('/dispositivos', { metodo: 'POST' })
      .catch(async (e) => {
        // Hay muchas altas a la vez: el servidor pide una prueba de trabajo.
        if (e.estado !== 428 || !e.datos?.detalle?.reto || !window.crypto?.subtle) throw e;
        const { reto, bits } = e.datos.detalle;
        const solucion = await resolverReto(reto, bits);
        return api('/dispositivos', { metodo: 'POST', cuerpo: { reto, solucion } });
      })
      .then((r) => { guardado.escribir('token', r.token); return r.token; })
      .finally(() => { tokenEnCurso = null; });
    return tokenEnCurso;
  }
  async function api(ruta, { metodo = 'GET', cuerpo, auth = false, conToken = false, reintento = true } = {}) {
    const h = enTauri ? { 'x-sosp-cliente': 'app' } : {};
    if (cuerpo !== undefined) h['Content-Type'] = 'application/json';
    if (auth) h.Authorization = 'Bearer ' + (await token());
    else if (conToken && guardado.leer('token', null)) h.Authorization = 'Bearer ' + guardado.leer('token', null);
    const ctrl = new AbortController();
    const reloj = setTimeout(() => ctrl.abort(), 12000);
    let r;
    try {
      r = await fetch(servidor() + '/api/v1' + ruta, { method: metodo, headers: h, body: cuerpo === undefined ? undefined : JSON.stringify(cuerpo), signal: ctrl.signal });
    } catch {
      const e = new Error('Sin conexión');
      e.sinRed = true;
      throw e;
    } finally {
      clearTimeout(reloj);
    }
    const datos = r.status === 204 ? null : await r.json().catch(() => null);
    if (r.status === 401 && auth && reintento) {
      guardado.escribir('token', null);
      return api(ruta, { metodo, cuerpo, auth, reintento: false });
    }
    if (!r.ok) {
      const e = new Error(datos?.error || `Error ${r.status}`);
      e.estado = r.status;
      e.datos = datos;
      throw e;
    }
    return datos;
  }

  // ---------- ubicación ----------
  // En Android, «location» es precisa más aproximada. Si la persona elige
  // «Aproximada», solo queda concedida «coarseLocation», y con eso basta.
  const ubicacionConcedida = (p) => p?.location === 'granted' || p?.coarseLocation === 'granted';
  // El teléfono parte con una lectura gruesa (antenas, wifi) y la afina en unos
  // segundos con los satélites. Escuchamos y nos quedamos con la más precisa.
  const GPS = { buena: 30, pasable: 100, esperaMin: 4000, tope: 9000 };
  const enMano = () => matchMedia('(pointer: coarse)').matches;
  const esperandoGps = new Set();
  // Un computador no tiene satélites: si jura un margen de pocos metros, está adivinando.
  const lectura = (g) => {
    const m = Math.round(g.coords.accuracy) || null;
    return { lat: g.coords.latitude, lon: g.coords.longitude, precision: !enTauri && !enMano() && m < 15 ? null : m };
  };
  const margen = (p) => p?.precision ?? Infinity;
  function leerNavegador(permitido) {
    return new Promise((ok, mal) => {
      let mejor = null, falla = null, id = null, listo = false, primera = 0, ultima = 0;
      const cerrar = () => {
        if (listo) return;
        listo = true;
        clearTimeout(tope);
        clearInterval(revisa);
        if (id != null) navigator.geolocation.clearWatch(id);
        if (mejor) ok(mejor); else mal(falla || new Error('sin gps'));
      };
      // Si falta el permiso, el reloj parte cuando la persona responde.
      let tope = setTimeout(cerrar, permitido ? GPS.tope : 40000);
      const revisa = setInterval(() => {
        if (!mejor || performance.now() - primera < (enMano() ? GPS.esperaMin : 1200)) return;
        // Un computador no tiene satélites: si dejó de mejorar, no hay más que esperar.
        if (margen(mejor) <= GPS.pasable || (!enMano() && performance.now() - ultima > 1200)) cerrar();
      }, 400);
      id = navigator.geolocation.watchPosition((g) => {
        if (!primera) {
          primera = performance.now();
          if (!permitido) { clearTimeout(tope); tope = setTimeout(cerrar, GPS.tope); }
        }
        const p = lectura(g);
        if (!mejor || margen(p) < margen(mejor)) {
          mejor = p;
          ultima = performance.now();
          esperandoGps.forEach((fn) => { try { fn(p); } catch { /* no corta la lectura */ } });
        }
        if (margen(mejor) <= GPS.buena) cerrar();
      }, (e) => { falla = e; if (e.code === 1) cerrar(); }, { enableHighAccuracy: true, maximumAge: 0, timeout: GPS.tope });
      if (listo) navigator.geolocation.clearWatch(id);
    });
  }
  async function leerGps() {
    if (enTauri) {
      try {
        const permiso = await invocar('plugin:geolocation|check_permissions');
        if (!ubicacionConcedida(permiso)) await invocar('plugin:geolocation|request_permissions', { permissions: ['location'] });
        let mejor = null;
        const t0 = Date.now();
        do {
          let p;
          try { p = lectura(await invocar('plugin:geolocation|get_current_position', { options: { enableHighAccuracy: true, timeout: GPS.tope, maximumAge: 0 } })); } catch (e) {
            if (mejor) break; // la segunda lectura falló: la primera sigue valiendo
            throw e;
          }
          if (!mejor || margen(p) < margen(mejor)) { mejor = p; esperandoGps.forEach((fn) => fn(p)); }
          if (margen(mejor) > GPS.buena) await new Promise((r) => setTimeout(r, 700));
        } while (margen(mejor) > GPS.buena && Date.now() - t0 < (margen(mejor) <= GPS.pasable ? GPS.esperaMin : GPS.tope));
        return mejor;
      } catch { /* sigue con el navegador */ }
    }
    if (!navigator.geolocation) throw new Error('sin gps');
    let permitido = false;
    try { permitido = (await navigator.permissions.query({ name: 'geolocation' })).state === 'granted'; } catch { /* Safari antiguo */ }
    try { return await leerNavegador(permitido); } catch (e) {
      if (e?.code === 1) throw e;
      // Sin satélites a la vista (adentro de un edificio): vale más una lectura gruesa que ninguna.
      return new Promise((ok, mal) => navigator.geolocation.getCurrentPosition((g) => ok(lectura(g)), mal, { enableHighAccuracy: false, timeout: 6000, maximumAge: 60000 }));
    }
  }
  const metrosEntre = (a, b) => {
    const dy = (a.lat - b.lat) * 111320;
    return Math.hypot(dy, (a.lon - b.lon) * 111320 * Math.cos(a.lat * Math.PI / 180));
  };
  // En un teléfono el punto marcado dura 12 horas; un computador no se mueve solo.
  // Un computador no puede probar dónde está: mover su punto a mano pide cuenta.
  const marcaConCuenta = () => !enMano() && !enTauri && !!puente.cuenta?.estado()?.disponible && !puente.cuenta.yo();
  const vidaManual = () => (enMano() ? 12 * 3600e3 : 180 * 86400e3);
  const marcadaVigente = (p) => !!p?.manual && Date.now() - p.manual < vidaManual();
  // Sin confirmar: lectura gruesa, o de un computador, que nadie ha dicho que sea correcta.
  const dudosa = (p) => p?.fuente === 'gps' && !p.manual && (margen(p) > 300 || !enMano());
  let gpsEnCurso = null;
  function guardarPosicion(p) {
    estado.posicion = p;
    guardado.escribir('posicion', p);
    return p;
  }
  // forzar: pide una lectura nueva. soltar: olvida el punto marcado a mano.
  // alMejorar: recibe cada lectura más precisa mientras se afina.
  // emergencia: en un teléfono manda el GPS de ahora, no un punto marcado hace rato.
  async function ubicar({ forzar = false, soltar = false, emergencia = false, alMejorar } = {}) {
    const p = estado.posicion;
    if (!forzar && p) return p;
    const marcada = !soltar && marcadaVigente(p);
    if (!marcada && !soltar && p?.fuente === 'gps' && margen(p) <= 50 && Date.now() - p.t < 20000) return p;
    if (alMejorar) esperandoGps.add(alMejorar);
    gpsEnCurso ??= leerGps().finally(() => { gpsEnCurso = null; });
    const nueva = await gpsEnCurso.catch(() => null);
    if (alMejorar) esperandoGps.delete(alMejorar);
    if (marcada && emergencia && (enMano() || enTauri)) {
      if (nueva) return { ...nueva, fuente: 'gps', t: Date.now() };
      return { ...p, t: p.manual }; // sin GPS: la marca, con su edad a la vista
    }
    if (marcada) {
      // El punto marcado a mano manda, salvo que un teléfono diga con precisión que ya te moviste.
      const seMovio = nueva && enMano() && margen(nueva) <= 50 && metrosEntre(p, nueva) > 400;
      if (!seMovio) return guardarPosicion({ ...p, t: Date.now() });
    }
    // Una lectura peor que calza con otra buena y reciente no la reemplaza: solo la correría.
    if (nueva && !soltar && p?.fuente === 'gps' && !p.manual && Date.now() - p.t < 10 * 60e3 && margen(p) <= 100 && margen(nueva) > margen(p) * 2 &&
      metrosEntre(p, nueva) <= margen(nueva) + margen(p)) return p;
    if (nueva) return guardarPosicion({ ...nueva, fuente: 'gps', t: Date.now() });
    // Sin lectura nueva, la de hace rato no sirve para decir dónde estás.
    if (p) return p.fuente === 'gps' && Date.now() - (p.t || 0) > 10 * 60e3 ? { ...p, fuente: 'antigua' } : p;
    return { ...EJEMPLO, t: Date.now() };
  }
  // «Marcar dónde estoy» (módulo mapa).
  function marcarPosicion({ lat, lon }) {
    guardarPosicion({ lat, lon, precision: 20, fuente: 'gps', manual: Date.now(), t: Date.now() });
    refrescarLugar();
  }
  function refrescarLugar() {
    conectarVivo();
    pintarLugar();
    centrarMapa();
    if (conAvisos()) cargarCerca();
  }
  // Hace cuánto se supo de verdad el lugar, si ya pasó rato (solo en teléfonos: un computador no se mueve).
  function edadLugar(p) {
    if (!p || !(enMano() || enTauri)) return '';
    const seg = Math.floor((Date.now() - (p.manual || p.t || 0)) / 1000);
    return seg > 600 ? hace(seg) : '';
  }
  const margenTxt = (p) => (p?.manual ? 'marcada por ti' + (edadLugar(p) ? ' ' + edadLugar(p) : '') : p?.precision ? '±' + (p.precision < 1000 ? nf(p.precision) + ' m' : nf(p.precision / 1000, 1) + ' km') : '');
  async function ubicacionSilenciosa() {
    try {
      let concedido = false;
      if (enTauri) concedido = ubicacionConcedida(await invocar('plugin:geolocation|check_permissions'));
      else if (navigator.permissions) concedido = (await navigator.permissions.query({ name: 'geolocation' })).state === 'granted';
      if (concedido) await ubicar({ forzar: true });
    } catch { /* sin permiso: seguimos con lo guardado */ }
  }

  // ---------- Quiltro ----------
  // ---------- Quiltro, en pixeles (16 × 14 dentro de un lienzo de 20 × 16) ----------
  const PIX_Q = [
    '....KKKKKKKK....',
    '...KTTTTTTTTK...',
    '.KKKTTTTTTTTKKK.',
    'KBBKBBBTTTTTKBBK',
    'KBBKBBBTTTTTKBBK',
    'KBBKBBBTTTTTKBBK',
    'KBBKBBBTTTTTKBBK',
    'KBBKTTTCCTTTKBBK',
    '.KBKTTCKKCTTKBK.',
    '..KKTTCCCCTTKK..',
    '...KTCCKKCCTK...',
    '...KTCKCCKCTK...',
    '....KCCCCCCK....',
    '.....KKKKKK.....',
  ];
  const Q_COLOR = { K: '#161514', B: '#8a5a2b', T: '#d39a5c', C: '#f3dcb8' };
  const Q_PARTES = (() => {
    const zona = (x) => (x <= 2 ? 'izq' : x >= 13 ? 'der' : 'cara');
    const g = { izq: '', der: '', cara: '' };
    PIX_Q.forEach((fila, y) => {
      for (let x = 0; x < 16;) {
        const c = fila[x];
        if (c === '.') { x++; continue; }
        let w = 1;
        while (x + w < 16 && fila[x + w] === c && zona(x + w) === zona(x)) w++;
        g[zona(x)] += '<rect x="' + x + '" y="' + (y + 2) + '" width="' + w + '" height="1" fill="' + Q_COLOR[c] + '"/>';
        x += w;
      }
    });
    return g;
  })();
  function quiltro(animo = 'duerme') {
    return '<svg class="quiltro ' + animo + '" viewBox="0 0 20 16" shape-rendering="crispEdges" aria-hidden="true">' +
      '<g class="oreja izq">' + Q_PARTES.izq + '</g><g class="oreja der">' + Q_PARTES.der + '</g><g class="cara">' + Q_PARTES.cara + '</g>' +
      '<g class="cerrado" fill="#161514"><rect x="4" y="7" width="3" height="1"/><rect x="9" y="7" width="3" height="1"/></g>' +
      '<g class="abierto" fill="#161514"><rect x="5" y="6" width="1" height="2"/><rect x="10" y="6" width="1" height="2"/></g>' +
      '<g class="lengua" fill="#e5626a"><rect x="7" y="14" width="2" height="2"/></g>' +
      '<g class="zzz" fill="currentColor"><rect x="16" y="0" width="4" height="1"/><rect x="18" y="1" width="1" height="1"/><rect x="17" y="2" width="1" height="1"/><rect x="16" y="3" width="4" height="1"/></g>' +
      '</svg>';
  }

  // ---------- letrero de puntos (letras de 5 × 7) ----------
  const GLIFOS = {
    A: [14,17,17,31,17,17,17], B: [30,17,17,30,17,17,30], C: [14,17,16,16,16,17,14], D: [30,17,17,17,17,17,30],
    E: [31,16,16,30,16,16,31], F: [31,16,16,30,16,16,16], G: [14,17,16,23,17,17,15], H: [17,17,17,31,17,17,17],
    I: [14,4,4,4,4,4,14], J: [7,2,2,2,2,18,12], K: [17,18,20,24,20,18,17], L: [16,16,16,16,16,16,31],
    M: [17,27,21,21,17,17,17], N: [17,17,25,21,19,17,17], 'Ñ': [14,0,17,25,21,19,17], O: [14,17,17,17,17,17,14],
    P: [30,17,17,30,16,16,16], Q: [14,17,17,17,21,18,13], R: [30,17,17,30,20,18,17], S: [15,16,16,14,1,1,30],
    T: [31,4,4,4,4,4,4], U: [17,17,17,17,17,17,14], V: [17,17,17,17,17,10,4], W: [17,17,17,21,21,21,10],
    X: [17,17,10,4,10,17,17], Y: [17,17,10,4,4,4,4], Z: [31,1,2,4,8,16,31],
    0: [14,17,19,21,25,17,14], 1: [4,12,4,4,4,4,14], 2: [14,17,1,2,4,8,31], 3: [31,2,4,2,1,17,14],
    4: [2,6,10,18,31,2,2], 5: [31,16,30,1,1,17,14], 6: [6,8,16,30,17,17,14], 7: [31,1,2,4,8,8,8],
    8: [14,17,17,14,17,17,14], 9: [14,17,17,15,1,2,12],
    '.': [0,0,0,0,0,12,12], ',': [0,0,0,0,12,4,8], ':': [0,12,12,0,12,12,0], '!': [4,4,4,4,4,0,4],
    '?': [14,17,1,2,4,0,4], '¡': [4,0,4,4,4,4,4], '¿': [4,0,4,8,16,17,14], '-': [0,0,0,14,0,0,0],
    '/': [0,1,2,4,8,16,0], '(': [2,4,8,8,8,4,2], ')': [8,4,2,2,2,4,8], '%': [24,25,2,4,8,19,3], '+': [0,4,4,31,4,4,0],
  };
  // Mayúsculas sin tildes (el letrero no las tiene), pero la Ñ se queda.
  const aLetrero = (t) => t.toUpperCase().replace(/Ñ/g, '\x01').normalize('NFD').replace(/\p{M}/gu, '').replace(/\x01/g, 'Ñ');
  function matrizPalabra(palabra, { fondo = true, rojas = 0, k0 = 0 } = {}) {
    const letras = [...palabra];
    const cols = letras.length * 6 - 1;
    let puntos = '';
    letras.forEach((letra, i) => {
      const g = GLIFOS[letra] || [0, 0, 0, 0, 0, 0, 0];
      for (let x = 0; x < 5; x++) {
        let col = '';
        for (let y = 0; y < 7; y++) if (g[y] & (16 >> x)) col += '<circle cx="' + (i * 6 + x + 0.5) + '" cy="' + (y + 0.5) + '" r="0.5"/>';
        if (col) puntos += '<g data-k="' + (k0 + i * 6 + x) + '"' + (i < rojas ? ' class="r"' : '') + '>' + col + '</g>';
      }
    });
    return '<svg class="matriz' + (fondo ? ' fondo' : '') + '" viewBox="0 0 ' + cols + ' 7" aria-hidden="true">' + puntos + '</svg>';
  }
  function matrizHtml(texto, op = {}) {
    let k = 0;
    return aLetrero(texto).split(/\s+/).filter(Boolean).map((p, i) => {
      const h = matrizPalabra(p, { ...op, rojas: i === 0 ? op.rojas || 0 : 0, k0: k });
      k += p.length * 6 + 2;
      return h;
    }).join('');
  }
  // Convierte en letrero todo [data-matriz] nuevo. El texto queda para lectores de pantalla.
  // Si el mismo letrero repite su texto, no se vuelve a encender.
  const letreroAnterior = {};
  function matrizar() {
    document.querySelectorAll('[data-matriz]:not([data-matriz-ok])').forEach((el) => {
      const texto = el.textContent.trim();
      el.dataset.matrizOk = '1';
      const clave = el.id || el.className;
      if (letreroAnterior[clave] === texto) el.classList.add('quieta');
      letreroAnterior[clave] = texto;
      el.innerHTML = '<span class="solo-lector">' + esc(texto) + '</span><span class="matrices" aria-hidden="true">' + matrizHtml(texto) + '</span>';
      if (!el.classList.contains('quieta')) encender(el);
    });
  }
  // El letrero se enciende columna a columna con una cabeza amarilla. Va con la Web Animations API
  // porque la CSP no deja estilos en línea (style="--k: …").
  function encender(raiz) {
    // Encenderse es cambio de color, no movimiento: también va en «suave».
    if (document.documentElement.dataset.mov === 'reducido') return;
    const cabeza = getComputedStyle(document.documentElement).getPropertyValue('--franja').trim() || '#ffd21f';
    raiz.querySelectorAll('svg.matriz g[data-k]').forEach((g) => {
      const delay = Number(g.dataset.k) * 9 + 160;
      g.animate([{ opacity: 0 }, { opacity: 0 }], { duration: 1, delay, fill: 'backwards' });
      g.animate([{ fill: cabeza }, { fill: cabeza }], { duration: 150, delay, fill: 'backwards' });
    });
  }

  // ---------- vistas ----------
  const VISTAS = { mapa: (v) => vistaMapa(v), barrio: vistaCuadra, cuadra: vistaCuadra, semana: vistaSemana, avisar: vistaAvisar, comunidad: (v) => vistaComunidad(v), yo: vistaYo, ayuda: vistaAyuda };
  // Pantallas que se muestran bajo otra pestaña de la barra.
  const PESTANA = { cuadra: 'barrio', semana: 'barrio', ayuda: 'yo' };
  let navInd = null;
  function marcarNav(pestana) {
    $$('.nav a').forEach((a) => (a.dataset.ir === pestana ? a.setAttribute('aria-current', 'page') : a.removeAttribute('aria-current')));
    if (!navInd) { navInd = document.createElement('span'); navInd.className = 'nav-ind'; navInd.setAttribute('aria-hidden', 'true'); }
    const actual = $('.nav a[aria-current="page"]:not(.avisar)');
    if (actual) actual.append(navInd); else navInd.remove();
  }
  let relojCambio = 0;
  function render(nombre, { foco = true } = {}) {
    if (nombre === 'cuadra') nombre = 'barrio';
    if (!VISTAS[nombre]) nombre = 'mapa';
    estado.vista = nombre;
    document.body.dataset.vista = nombre;
    $('#casa').hidden = nombre !== 'mapa';
    const pestana = PESTANA[nombre] || nombre;
    marcarNav(pestana);
    // La entrada escalonada corre solo al cambiar de pantalla, no al refrescar datos.
    document.body.classList.remove('cambia');
    void document.body.offsetWidth;
    document.body.classList.add('cambia');
    clearTimeout(relojCambio);
    relojCambio = setTimeout(() => document.body.classList.remove('cambia'), 1400);
    const v = $('#vista');
    v.removeAttribute('aria-busy');
    VISTAS[nombre](v);
    window.scrollTo(0, 0);
    if (foco) (nombre === 'mapa' ? $('#t-cerca') || $('#casa') : v).focus({ preventScroll: true });
    puente.emitir('vista', nombre);
  }
  const ir = (nombre) => (location.hash === '#' + nombre ? render(nombre) : (location.hash = nombre));

  function errorHtml(e) {
    return `<div class="franja-aviso">${ic('i-sinred')}<div class="seccion"><b>${e?.sinRed ? 'Sin conexión' : 'No pudimos cargar esto'}</b>
      <p class="suave">${e?.sinRed ? 'Revisa tus datos o el wifi. Llamar al 133 funciona igual.' : esc(e?.message)}</p>
      <div><button class="btn" type="button" data-accion="reintentar">Reintentar</button></div></div></div>`;
  }
  function llamadaHtml(n, tipo = '') {
    const [quien, cuando] = NUMEROS[n] || [n, ''];
    return `<a class="llamada ${tipo}" href="tel:${esc(n)}"><span class="numero">${esc(n)}</span>
      <span><span class="quien">${esc(quien)}</span><span class="cuando">${esc(cuando)}</span></span>${ic('i-fono')}</a>`;
  }

  // ---- Cuadra ----
  const pestanasBarrio = (actual) => `<nav class="pestanas" aria-label="Barrio"><a href="#barrio" ${actual === 'barrio' ? 'aria-current="page"' : ''}>Ahora</a><a href="#semana" ${actual === 'semana' ? 'aria-current="page"' : ''}>La semana</a></nav>`;
  function vistaCuadra(v) {
    v.innerHTML = `${pestanasBarrio('barrio')}
      <section id="tablero" class="tablero" aria-live="polite"></section>
      <div id="pendientes"></div>
      <section class="seccion" aria-labelledby="t-linea">
        <header><h2 id="t-linea">Línea de tu cuadra</h2><span class="suave chico num">${radioTxt()} a la redonda</span></header>
        <div class="linea" id="linea"><svg class="via" aria-hidden="true"></svg><ol class="estaciones" id="estaciones"></ol></div>
      </section>`;
    pintarPendientes();
    pintarCuadra();
    observarLinea();
    cargarCerca();
  }

  async function cargarCerca({ llega = null } = {}) {
    let cargo = false;
    const p = await ubicar();
    const q = redondo(p);
    try {
      const r = await api(`/cerca?lat=${q.lat}&lon=${q.lon}&radio=${estado.ajustes.radio}`, { conToken: true });
      estado.avisos = r.incidentes;
      estado.ahora = r.ahora;
      estado.sinRed = false;
      estado.actualizado = Date.now();
      guardado.escribir('ultimos', { t: Date.now(), ahora: r.ahora, avisos: r.incidentes });
      cargo = true;
    } catch (e) {
      estado.sinRed = !!e.sinRed;
      const ult = guardado.leer('ultimos', null);
      if (ult && !estado.avisos.length) {
        estado.avisos = ult.avisos;
        estado.ahora = ult.ahora + Math.round((Date.now() - ult.t) / 1000);
        estado.actualizado = ult.t;
      }
    }
    repintar(llega);
    pintarLugar();
    puente.emitir('avisos', estado.avisos);
    revisarYaPaso();
    return cargo;
  }

  function pintarCuadra(llega = null) {
    const tablero = $('#tablero');
    const lista = $('#estaciones');
    if (!tablero || !lista) return;
    const activos = estado.avisos.filter((a) => ACTIVOS.has(a.estado)).sort((a, b) => (a.distancia_m ?? 0) - (b.distancia_m ?? 0));
    const cerrados = estado.avisos.filter((a) => !ACTIVOS.has(a.estado));
    const urgentes = activos.filter((a) => a.urgente);
    const conteo = Object.fromEntries(FAMILIAS.map(([f]) => [f, activos.filter((a) => (CAT[a.categoria] || CAT.otro).familia === f).length]));
    const redes = `<ul class="redes" aria-label="Avisos activos por línea">${FAMILIAS.map(([f, n]) =>
      `<li class="fam-${f} ${conteo[f] ? '' : 'cero'}"><i aria-hidden="true"></i>${n} <span class="num">${conteo[f]}</span></li>`).join('')}</ul>`;
    const pie = estado.sinRed
      ? `<p class="suave chico">${ic('i-sinred')} Sin conexión: lo último que vimos${estado.actualizado ? `, ${hace(Math.round((Date.now() - estado.actualizado) / 1000))}` : ''}.</p>`
      : '';
    if (urgentes.length) {
      tablero.className = 'tablero urgente';
      tablero.innerHTML = `<div class="fila"><span class="marca-urgente">${ic('i-sirena')}</span><div>
          <p class="estado-titulo" data-matriz>${plural(urgentes.length, 'aviso urgente', 'avisos urgentes')} cerca</p>
          <p>No salgas a enfrentar a nadie. Si hay peligro, llama al 133.</p></div></div>
        <div class="acciones"><a class="btn primario" href="tel:133">${ic('i-fono')}Llamar al 133</a></div>${redes}${pie}`;
    } else if (activos.length) {
      tablero.className = 'tablero';
      tablero.innerHTML = `<div class="fila">${quiltro('atento')}<div>
          <p class="estado-titulo" data-matriz>${plural(activos.length, 'aviso activo', 'avisos activos')} cerca</p>
          <p class="suave">Nada urgente. Si lo viste, confírmalo; si no es cierto, avísalo.</p></div></div>${redes}${pie}`;
    } else {
      tablero.className = 'tablero';
      tablero.innerHTML = `<div class="fila">${quiltro('duerme')}<div>
          <p class="estado-titulo" data-matriz>Cuadra tranquila</p>
          <p class="suave">Sin avisos activos a ${radioTxt()}. Quiltro aprovecha de dormir.</p></div></div>${redes}${pie}`;
    }

    const p = estado.posicion || EJEMPLO;
    const terminal = `<li class="estacion terminal" data-terminal>
        <div class="cab"><h3>Tú</h3></div>
        <p class="meta">${p.fuente === 'gps' ? 'Ordenados por distancia desde ti.' : 'Ubicación de ejemplo: centro de Santiago. Activa la tuya para ver tu cuadra.'}</p>
        ${p.fuente === 'gps' ? '' : `<div><button class="btn" type="button" data-accion="ubicarme">${ic('i-mira')}Usar mi ubicación</button></div>`}
      </li>`;
    const cola = activos.length ? '' : `<li class="estacion fin" data-cola><div class="cab"><p>La línea está despejada hasta ${radioTxt()}.</p></div></li>`;
    lista.innerHTML = terminal + activos.map(estacionHtml).join('') + cola +
      (cerrados.length ? `<li class="subtitulo-linea" role="presentation">Cerrados en las últimas 24 horas</li>${cerrados.map(estacionHtml).join('')}` : '');
    if (llega) {
      const li = $(`#aviso-${llega}`);
      if (li) {
        li.dataset.llega = '1';
        setTimeout(() => { delete li.dataset.llega; }, 1200);
      }
    }
    requestAnimationFrame(dibujarVia);
  }

  function estacionHtml(a) {
    const c = CAT[a.categoria] || CAT.otro;
    const activo = ACTIVOS.has(a.estado);
    const vecinos = a.reporteros + a.confirmaciones;
    const chips = [`<span class="estado e-${a.estado}"><i aria-hidden="true"></i>${ETIQUETAS[a.estado] || esc(a.etiqueta)}</span>`];
    if (a.urgente && activo) chips.push('<span class="estado urgente">Urgente</span>');
    if (a.rumor && activo) chips.push('<span class="estado rumor">Posible rumor: nadie más lo ha visto</span>');
    return `<li class="estacion fam-${c.familia} ${activo ? '' : 'cerrada'}" id="aviso-${a.id}" data-id="${a.id}" data-estado="${a.estado}" data-fam="${c.familia}" data-urgente="${a.urgente && activo ? 1 : 0}">
      <div class="cab">${ic(c.icono)}<h3>${esc(a.nombre)}</h3>${activo ? `<button class="btn icono compartir" type="button" data-compartir="${a.id}" aria-label="Compartir: ${esc(a.nombre)}">${ic('i-compartir')}</button>` : ''}${a.mio ? '' : `<button class="btn icono opciones" type="button" data-opciones="${a.id}" aria-haspopup="dialog" aria-label="Más opciones: ${esc(a.nombre)}">${ic('i-opciones')}</button>`}</div>
      <p class="meta num">${[distancia(a.distancia_m) + (a.rumbo != null ? ' ' + rumbo(a.rumbo) : ''), hace(estado.ahora - a.creado), plural(vecinos, 'vecino', 'vecinos')].filter(Boolean).join(' · ')}</p>
      <div class="estados">${chips.join('')}</div>
      <p class="texto">${esc(a.texto)}</p>
      ${puente.fotos?.estacion(a) || ''}
      ${activo && (a.urgente || c.familia === 'delito' || c.familia === 'emergencia') ? `<p class="consejo">${ic('i-info')}<span>${esc(a.consejo)}</span></p>` : ''}
      ${activo ? accionesHtml(a) : ''}
    </li>`;
  }

  function accionesHtml(a) {
    const b = (voto, icono, texto) => `<button class="voto" type="button" data-voto="${voto}" data-id="${a.id}" aria-pressed="${a.mi_voto === voto}">${ic(icono)}<span>${texto}</span></button>`;
    if (a.mio) return `<div class="votos uno">${b('resuelto', 'i-resuelto', 'Tu aviso: marcar como resuelto')}</div>`;
    return `<div class="votos" role="group" aria-label="¿Lo viste?">${b('lo_vi', 'i-ojo', 'Lo vi')}${b('falsa_alarma', 'i-falsa', 'Falsa alarma')}${b('resuelto', 'i-resuelto', 'Ya pasó')}</div>`;
  }

  // La línea: una sola geometría dibuja lista, estado y llegada.
  function dibujarVia() {
    const linea = $('#linea');
    if (!linea) return;
    const svg = linea.querySelector('svg.via');
    const caja = linea.getBoundingClientRect();
    const X = 28;
    const pts = $$('.estaciones > li.estacion', linea).map((li) => {
      const r = li.querySelector('.cab').getBoundingClientRect();
      return { y: Math.round(r.top - caja.top + r.height / 2), li };
    });
    let s = '';
    for (let i = 1; i < pts.length; i++) {
      const { li } = pts[i];
      const est = li.dataset.cola !== undefined ? 'cola' : li.dataset.estado;
      const llega = li.dataset.llega ? ' llega' : '';
      s += `<line class="seg fam-${li.dataset.fam || 'barrio'} s-${est}${llega}" x1="${X}" y1="${pts[i - 1].y}" x2="${X}" y2="${pts[i].y}"/>`;
    }
    for (const { y, li } of pts) {
      if (li.dataset.terminal !== undefined) {
        s += `<circle class="terminal-ext" cx="${X}" cy="${y}" r="15"/><circle class="terminal-int" cx="${X}" cy="${y}" r="9"/><circle class="terminal-nucleo" cx="${X}" cy="${y}" r="5"/>`;
        continue;
      }
      if (li.dataset.cola !== undefined) {
        s += `<circle class="est fin" cx="${X}" cy="${y}" r="7"/>`;
        continue;
      }
      const est = li.dataset.estado;
      const fam = li.dataset.fam;
      const r = ACTIVOS.has(est) ? 10 : 6;
      const llega = li.dataset.llega ? ' llega' : '';
      if (li.dataset.urgente === '1') s += `<circle class="pulso fam-${fam}" cx="${X}" cy="${y}" r="10"/>`;
      s += `<circle class="est fam-${fam} s-${est}${llega}" cx="${X}" cy="${y}" r="${r}"/>`;
      if (est === 'descartado') s += `<line class="tacha" x1="${X - 10}" y1="${y + 10}" x2="${X + 10}" y2="${y - 10}"/>`;
    }
    svg.setAttribute('viewBox', `0 0 56 ${Math.max(1, Math.round(caja.height))}`);
    svg.innerHTML = s;
  }
  let observador = null;
  function observarLinea() {
    observador?.disconnect();
    const linea = $('#linea');
    if (!linea || !window.ResizeObserver) return;
    let pedido = 0;
    observador = new ResizeObserver(() => { cancelAnimationFrame(pedido); pedido = requestAnimationFrame(dibujarVia); });
    observador.observe(linea);
  }

  function pintarPendientes() {
    const caja = $('#pendientes');
    if (!caja) return;
    const porCuenta = estado.pendientes.filter((p) => p.cuenta).length;
    const n = estado.pendientes.length - porCuenta;
    caja.innerHTML = (porCuenta ? `<div class="franja-aviso">${ic('i-llave')}<div class="seccion"><b>${plural(porCuenta, 'aviso espera tu cuenta', 'avisos esperan tu cuenta')}</b>
      <p class="suave chico">Sin cuenta se publica un solo aviso. Crea la tuya y se envía solo. Una alerta urgente espera 30 minutos.</p><div><button class="btn primario" type="button" data-accion="cuenta-crear">Crear mi cuenta</button></div></div></div>` : '') + (n ? `<div class="franja-aviso">${ic('i-sinred')}<div><b>${plural(n, 'aviso esperando señal', 'avisos esperando señal')}</b>
      <p class="suave chico">Se envían solos cuando vuelva la conexión.</p></div></div>` : '');
  }

  async function votar(boton) {
    const id = Number(boton.dataset.id);
    const voto = boton.dataset.voto;
    boton.classList.add('cargando');
    boton.disabled = true;
    try {
      const inc = await api(`/incidentes/${id}/votos`, { metodo: 'POST', cuerpo: cuerpoVoto(voto), auth: true });
      const i = estado.avisos.findIndex((a) => a.id === id);
      if (i >= 0) {
        const previo = estado.avisos[i];
        estado.avisos[i] = { ...previo, ...inc, distancia_m: previo.distancia_m, rumbo: previo.rumbo, mio: previo.mio };
      }
      repintar();
      if (!sinMovimiento()) $$('[data-voto="' + voto + '"][data-id="' + id + '"]').forEach((b) => b.animate([{ scale: 1.22, rotate: '-3deg' }, { scale: 1, rotate: '0deg' }], { duration: 300, easing: 'steps(5, end)' }));
      tostada({ lo_vi: 'Gracias. Tu confirmación quedó anotada.', falsa_alarma: 'Anotado. Si otros vecinos tampoco lo ven, se descarta.', resuelto: 'Anotado como resuelto.' }[voto]);
    } catch (e) {
      boton.classList.remove('cargando');
      boton.disabled = false;
      tostada(e.sinRed ? 'Sin conexión. Inténtalo cuando vuelva la señal.' : e.message);
    }
  }

  async function compartir(id) {
    const a = estado.avisos.find((x) => x.id === id);
    if (!a) return;
    const vecinos = a.reporteros + a.confirmaciones;
    const texto = `SOSpechoso · ${a.nombre}: ${ETIQUETAS[a.estado]} (${plural(vecinos, 'vecino', 'vecinos')}, aviso de las ${hora(a.creado)}).\n${a.texto}\n${a.consejo}`;
    if (navigator.share) {
      try { await navigator.share({ text: texto }); return; } catch (e) { if (e.name === 'AbortError') return; }
    }
    try {
      await navigator.clipboard.writeText(texto);
      tostada('Texto copiado. Pégalo en WhatsApp: incluye el estado y la hora.');
    } catch { copiarAMano(texto); }
  }
  // Sin compartir ni portapapeles: el texto queda a la vista y ya seleccionado.
  function copiarAMano(texto) {
    abrirHoja('<header><h2 id="hoja-titulo" tabindex="-1">Copia el texto</h2><button class="btn icono" type="button" data-cerrar aria-label="Cerrar">' + ic('i-x') + '</button></header>' +
      '<p>Mantén presionado el texto, elige Copiar y pégalo donde quieras.</p><textarea class="copiable" readonly data-primero aria-label="Texto para copiar">' + esc(texto) + '</textarea>');
    $('.copiable')?.select();
  }

  // ---- Inicio: el mapa del barrio ----
  // El mapa vive fuera de #vista para no rehacerlo (ni su WebGL) al cambiar de pantalla.
  const mapaUI = { mapa: null, montando: null, marcadores: new Map(), yo: null, sel: null, cfg: null };
  const ZOOM_RADIO = { 500: 16, 1500: 14.6, 3000: 13.6 };
  const conAvisos = () => estado.vista === 'mapa' || estado.vista === 'barrio';
  const famDe = (a) => (CAT[a.categoria] || CAT.otro).familia;
  const visibles = () => estado.avisos.filter((a) => !estado.filtro || famDe(a) === estado.filtro);
  const ordenados = (lista) => [...lista].sort((a, b) => (ACTIVOS.has(b.estado) - ACTIVOS.has(a.estado)) || (b.urgente - a.urgente) || ((a.distancia_m ?? 0) - (b.distancia_m ?? 0)));

  function vistaMapa(v) {
    v.innerHTML = '';
    pintarFiltros();
    pintarPanel();
    montarMapa();
    cargarCerca();
  }

  function repintar(llega = null) {
    if (estado.vista === 'barrio') pintarCuadra(llega);
    if (estado.vista === 'mapa') { pintarFiltros(); pintarPanel(); pintarPines(); }
    const det = $('#det-extra');
    if (det && !$('#velo').classList.contains('oculto')) {
      const a = estado.avisos.find((x) => x.id === Number(det.dataset.id));
      const cuerpo = $('#det-cuerpo');
      if (a && cuerpo) cuerpo.innerHTML = detalleCuerpoHtml(a);
    }
  }

  function pintarFiltros() {
    const caja = $('#filtros');
    if (!caja) return;
    const activos = estado.avisos.filter((a) => ACTIVOS.has(a.estado));
    const n = (f) => activos.filter((a) => famDe(a) === f).length;
    const boton = (f, nombre, cuenta) => '<button class="filtro ' + (f ? 'fam-' + f : 'todo') + '" type="button" data-filtro="' + (f || '') + '" aria-pressed="' + ((estado.filtro || '') === (f || '')) + '">' +
      (f ? '<i aria-hidden="true"></i>' : '') + nombre + ' <span class="num">' + cuenta + '</span></button>';
    caja.innerHTML = boton('', 'Todo', activos.length) + FAMILIAS.map(([f, nombre]) => boton(f, nombre, n(f))).join('');
  }

  const dudaHtml = (p) => '<div class="ubica-duda" role="group" aria-label="Confirma dónde estás"><p>' + ic('i-pin') + '<span><b>¿Estás donde dice «Tú»?</b> ' +
    (enMano() ? 'La lectura viene con ' + (margenTxt(p) || 'un margen desconocido') + ' de error.' : 'Un computador no tiene GPS y puede equivocarse por varias comunas.' + (marcaConCuenta() ? ' Con tu cuenta marcas tú el punto.' : '')) + '</span></p>' +
    '<div><button class="btn primario" type="button" data-accion="marcar-aqui">Marcar dónde estoy</button><button class="btn" type="button" data-accion="si-aqui">Sí, es aquí</button></div></div>';
  function pintarPanel() {
    const cab = $('#resumen-cerca');
    const lista = $('#tarjetas');
    if (!cab || !lista) return;
    const todos = visibles();
    const activos = todos.filter((a) => ACTIVOS.has(a.estado));
    const urgentes = activos.filter((a) => a.urgente);
    const p = estado.posicion || EJEMPLO;
    const donde = p.fuente === 'gps' ? 'a ' + radioTxt() + ' de ti' : 'a ' + radioTxt() + ' del centro de Santiago (ejemplo)';
    const filtro = estado.filtro ? ' de ' + NOMBRE_FAM[estado.filtro].toLowerCase() : '';
    const pie = estado.sinRed ? '<p class="suave chico">' + ic('i-sinred') + ' Sin conexión: lo último que vimos.</p>' : '';
    if (urgentes.length) {
      cab.className = 'panel-estado urgente';
      cab.innerHTML = '<div class="fila"><span class="marca-urgente">' + ic('i-sirena') + '</span><div><h2 id="t-cerca" tabindex="-1" data-matriz>' + plural(urgentes.length, 'aviso urgente', 'avisos urgentes') + ' cerca</h2>' +
        '<p>No salgas a enfrentar a nadie. Si hay peligro, llama al 133.</p></div></div>' +
        '<div class="acciones"><a class="btn primario" href="tel:133">' + ic('i-fono') + 'Llamar al 133</a></div>' + pie;
    } else {
      cab.className = 'panel-estado';
      const titulo = activos.length ? plural(activos.length, 'aviso activo', 'avisos activos') + filtro : (estado.filtro ? 'Nada' + filtro : 'Barrio tranquilo');
      cab.innerHTML = '<div class="fila">' + quiltro(activos.length ? 'atento' : 'duerme') + '<div><h2 id="t-cerca" tabindex="-1" data-matriz>' + titulo + '</h2>' +
        '<p class="suave">' + donde + (activos.length ? '. Toca uno para confirmarlo o desmentirlo.' : '. Quiltro aprovecha de dormir.') + '</p></div></div>' +
        (p.fuente === 'gps' ? '' : '<div class="acciones"><button class="btn" type="button" data-accion="ubicarme">' + ic('i-mira') + 'Usar mi ubicación</button></div>') + pie;
    }
    if (dudosa(p)) cab.insertAdjacentHTML('beforeend', dudaHtml(p));
    const cerrados = todos.filter((a) => !ACTIVOS.has(a.estado));
    lista.innerHTML = ordenados(activos).map(tarjetaHtml).join('') +
      (cerrados.length ? '<li class="subtitulo-lista" role="presentation">Cerrados en las últimas 24 horas</li>' + ordenados(cerrados).map(tarjetaHtml).join('') : '') +
      (todos.length ? '' : '<li class="tarjeta-vacia"><p class="suave">No hay avisos' + filtro + ' ' + donde + '.</p><a class="btn" href="#avisar">' + ic('i-mas') + 'Avisar algo</a></li>');
    if (!mapaUI.listaVista && todos.length) { mapaUI.listaVista = true; lista.classList.add('entra'); setTimeout(() => lista.classList.remove('entra'), 1400); }
  }

  function tarjetaHtml(a) {
    const c = CAT[a.categoria] || CAT.otro;
    const activo = ACTIVOS.has(a.estado);
    const vecinos = a.reporteros + a.confirmaciones;
    const meta = [distancia(a.distancia_m), hace(estado.ahora - a.creado), plural(vecinos, 'vecino', 'vecinos')].filter(Boolean).join(' · ');
    return '<li><button class="tarjeta fam-' + c.familia + ' s-' + a.estado + (activo ? '' : ' cerrada') + (mapaUI.sel === a.id ? ' sel' : '') + '" type="button" data-ver="' + a.id + '" aria-haspopup="dialog">' +
      '<span class="disco">' + ic(c.icono) + '</span>' +
      '<span class="t-cuerpo"><span class="t-titulo"><b>' + esc(a.nombre) + '</b>' + (a.urgente && activo ? '<span class="estado urgente">Urgente</span>' : '') + '</span>' +
      '<span class="meta num">' + meta + '</span>' +
      '<span class="t-texto">' + esc(a.texto) + '</span>' +
      '<span class="estado e-' + a.estado + '"><i aria-hidden="true"></i>' + (ETIQUETAS[a.estado] || esc(a.etiqueta)) + '</span></span></button></li>';
  }

  function sinMapa(texto) {
    const lienzo = $('#mapa-lienzo');
    if (lienzo) lienzo.innerHTML = '<div class="sin-mapa">' + ic('i-pin') + '<p>' + esc(texto) + '</p></div>';
    mapaUI.montando = null;
    carga.mapaListo();
  }

  function montarMapa() {
    if (mapaUI.mapa) {
      requestAnimationFrame(() => { mapaUI.mapa.resize(); pintarPines(); });
      return mapaUI.montando;
    }
    if (mapaUI.montando) return mapaUI.montando;
    mapaUI.montando = (async () => {
      if (!window.maplibregl || !window.SOSP_ESTILO_MAPA) return sinMapa('No se pudo cargar el mapa. La lista tiene todos los avisos.');
      let cfg;
      try { cfg = await api('/mapa/config'); } catch (e) {
        return sinMapa(e.sinRed ? 'Sin conexión: el mapa vuelve cuando haya señal. La lista sigue funcionando.' : 'El mapa no está disponible ahora. La lista tiene todos los avisos.');
      }
      if (!cfg.activo) return sinMapa('Este servidor tiene el mapa apagado. La lista tiene todos los avisos.');
      try {
        maplibregl.setWorkerUrl('vendor/maplibre/maplibre-gl-csp-worker.js');
        const oscuro = matchMedia('(prefers-color-scheme: dark)');
        const p = estado.posicion || EJEMPLO;
        const mapa = new maplibregl.Map({
          container: 'mapa-lienzo',
          style: window.SOSP_ESTILO_MAPA(cfg, oscuro.matches),
          center: [p.lon, p.lat],
          zoom: ZOOM_RADIO[estado.ajustes.radio] || 14.6,
          minZoom: 9, maxZoom: 18,
          attributionControl: false,
          dragRotate: false, pitchWithRotate: false, touchPitch: false,
          fadeDuration: sinMovimiento() ? 0 : 300,
          locale: {
            'AttributionControl.ToggleAttribution': 'Mostrar u ocultar créditos del mapa',
            'NavigationControl.ZoomIn': 'Acercar', 'NavigationControl.ZoomOut': 'Alejar', 'NavigationControl.ResetBearing': 'Apuntar al norte',
            'ScrollZoomBlocker.CtrlMessage': 'Usa Ctrl y la rueda del mouse para acercar el mapa',
            'ScrollZoomBlocker.CmdMessage': 'Usa ⌘ y la rueda del mouse para acercar el mapa',
            'TouchPanBlocker.Message': 'Usa dos dedos para mover el mapa',
          },
        });
        mapa.touchZoomRotate.disableRotation();
        mapa.addControl(new maplibregl.AttributionControl({ compact: true }), 'top-right');
        // MapLibre abre los créditos al cargar; quedan a un toque en la (i) sin tapar los filtros.
        mapa.once('load', () => $('#mapa-lienzo .maplibregl-ctrl-attrib')?.classList.remove('maplibregl-compact-show'));
        if (matchMedia('(min-width: 1024px)').matches) mapa.addControl(new maplibregl.NavigationControl({ showCompass: false }), 'bottom-right');
        mapaUI.mapa = mapa;
        mapaUI.cfg = cfg;
        carga.seguir(mapa);
        mapa.on('style.load', () => edificios3D(mapa));
        mapa.on('load', () => {
          ajustarMargenMapa();
          vueloInicial(mapa);
          pintarPines();
          puente.mapa = mapa;
          puente.emitir('mapa', mapa);
        });
        oscuro.addEventListener('change', (e) => mapa.setStyle(window.SOSP_ESTILO_MAPA(cfg, e.matches)));
      } catch (e) {
        console.error(e);
        sinMapa('Este navegador no pudo dibujar el mapa. La lista tiene todos los avisos.');
      }
    })();
    return mapaUI.montando;
  }

  // Lo que tapa el mapa (filtros, lista) no cuenta para centrar: los pines quedan a la vista.
  function ajustarMargenMapa() {
    const mapa = mapaUI.mapa;
    const panel = $('#panel-cerca');
    if (!mapa || !panel) return;
    const ancho = matchMedia('(min-width: 1024px)').matches;
    const tapa = Math.max(0, $('#casa').getBoundingClientRect().bottom - panel.getBoundingClientRect().top);
    mapa.setPadding(ancho ? { top: 72, bottom: 0, left: panel.offsetWidth + 16, right: 0 } : { top: 64, bottom: tapa, left: 0, right: 0 });
  }
  function quitarFam(el) { el.classList.forEach((k) => { if (k.startsWith('fam-')) el.classList.remove(k); }); }
  function pintarPines() {
    const mapa = mapaUI.mapa;
    if (!mapa) return;
    const vistos = new Set();
    let nuevos = 0;
    for (const a of visibles()) {
      if (a.lat == null || a.lon == null) continue;
      vistos.add(a.id);
      let m = mapaUI.marcadores.get(a.id);
      if (!m) {
        const el = document.createElement('button');
        el.type = 'button';
        el.className = 'pin cae';
        el.style.setProperty('--i', String(nuevos++ % 12));
        el.addEventListener('animationend', (ev) => { if (ev.animationName === 'caer') el.classList.remove('cae'); });
        el.dataset.ver = a.id;
        el.setAttribute('aria-haspopup', 'dialog');
        m = new maplibregl.Marker({ element: el, anchor: 'center' }).setLngLat([a.lon, a.lat]).addTo(mapa);
        mapaUI.marcadores.set(a.id, m);
      }
      const el = m.getElement();
      const c = CAT[a.categoria] || CAT.otro;
      const activo = ACTIVOS.has(a.estado);
      quitarFam(el);
      el.classList.add('fam-' + c.familia);
      el.dataset.estado = a.estado;
      el.dataset.urgente = a.urgente && activo ? '1' : '0';
      el.classList.toggle('cerrado', !activo);
      el.classList.toggle('sel', mapaUI.sel === a.id);
      el.setAttribute('aria-label', a.nombre + ', ' + (ETIQUETAS[a.estado] || '') + ', ' + distancia(a.distancia_m));
      el.innerHTML = ic(c.icono);
      m.setLngLat([a.lon, a.lat]);
    }
    for (const [id, m] of mapaUI.marcadores) if (!vistos.has(id)) { m.remove(); mapaUI.marcadores.delete(id); }
    const p = estado.posicion || EJEMPLO;
    if (!mapaUI.yo) {
      const el = document.createElement('div');
      el.className = 'pin-yo';
      el.setAttribute('role', 'img');
      mapaUI.yo = new maplibregl.Marker({ element: el, anchor: 'center' }).setLngLat([p.lon, p.lat]).addTo(mapa);
    }
    const ely = mapaUI.yo.getElement();
    ely.setAttribute('aria-label', p.fuente === 'gps' ? 'Tú (ubicación aproximada)' : 'Ubicación de ejemplo');
    ely.innerHTML = '<span>' + (p.fuente === 'gps' ? 'Tú' : 'Ejemplo') + '</span>';
    mapaUI.yo.setLngLat([p.lon, p.lat]);
  }

  function centrarMapa(animar = true) {
    const mapa = mapaUI.mapa;
    if (!mapa) return;
    const p = estado.posicion || EJEMPLO;
    const opciones = { center: [p.lon, p.lat], zoom: ZOOM_RADIO[estado.ajustes.radio] || 14.6 };
    if (animar && !sinMovimiento()) mapa.flyTo({ ...opciones, speed: 1.6 }); else mapa.jumpTo(opciones);
  }

  // ---- Hoja de avisos del mapa en celular: se arrastra con el dedo y se queda en dos alturas ----
  let ultimoArrastre = 0;
  const esMovil = () => !matchMedia('(min-width: 1024px)').matches;
  function alturaPlegada() {
    const panel = $('#panel-cerca');
    const visible = Math.min(panel.offsetHeight * 0.6, 30 + ($('#resumen-cerca')?.offsetHeight || 0) + 112);
    return Math.max(0, Math.round(panel.offsetHeight - visible));
  }
  function fijarPanel(abrir) {
    const panel = $('#panel-cerca');
    const lista = $('#tarjetas');
    panel.dataset.abierto = abrir ? '1' : '0';
    const asa = panel.querySelector('.asa');
    asa?.setAttribute('aria-expanded', String(abrir));
    const sl = asa?.querySelector('.solo-lector');
    if (sl) sl.textContent = abrir ? 'Achicar la lista' : 'Agrandar la lista';
    if (abrir) { lista.classList.remove('entra'); void lista.offsetWidth; lista.classList.add('entra'); setTimeout(() => lista.classList.remove('entra'), 1400); }
    else lista.scrollTop = 0;
    setTimeout(ajustarMargenMapa, sinMovimiento() ? 0 : 480);
  }
  function hojaArrastrable() {
    const panel = $('#panel-cerca');
    if (!panel) return;
    const fijar = () => panel.style.setProperty('--plegado', alturaPlegada() + 'px');
    const ro = new ResizeObserver(fijar);
    ro.observe(panel);
    ro.observe($('#resumen-cerca'));
    let ini = null;
    panel.addEventListener('pointerdown', (e) => {
      if (!esMovil() || (e.pointerType === 'mouse' && e.button > 0)) return;
      const abierto = panel.dataset.abierto === '1';
      const enLista = !!e.target.closest('#tarjetas');
      if (enLista && abierto) return; // abierta, la lista hace scroll normal
      ini = { y: e.clientY, t: performance.now(), base: abierto ? 0 : alturaPlegada(), id: e.pointerId, mueve: false };
    });
    panel.addEventListener('pointermove', (e) => {
      if (!ini || e.pointerId !== ini.id) return;
      const dy = e.clientY - ini.y;
      if (!ini.mueve) {
        if (Math.abs(dy) < 8) return;
        ini.mueve = true;
        try { panel.setPointerCapture(e.pointerId); } catch { /* sin captura: sigue igual */ }
        panel.classList.add('arrastrando');
      }
      const max = alturaPlegada();
      let y = ini.base + dy;
      if (y < 0) y /= 4; // resistencia elástica en los bordes
      if (y > max) y = max + (y - max) / 4;
      panel.style.transform = 'translateY(' + y.toFixed(1) + 'px)';
    });
    const soltar = (e) => {
      if (!ini || e.pointerId !== ini.id) return;
      const s = ini;
      ini = null;
      if (!s.mueve) return;
      ultimoArrastre = performance.now();
      panel.classList.remove('arrastrando');
      panel.style.transform = '';
      const dy = e.clientY - s.y;
      const v = dy / Math.max(1, performance.now() - s.t);
      fijarPanel(v < -0.3 || (v <= 0.3 && s.base + dy < alturaPlegada() / 2));
    };
    panel.addEventListener('pointerup', soltar);
    panel.addEventListener('pointercancel', soltar);
  }

  // ---- Mapa: edificios en 3D y vuelo de entrada ----
  function edificios3D(mapa) {
    if (!mapa.getLayer('edificios') || mapa.getLayer('edificios-3d')) return;
    const antes = ['nombres-agua', 'nombres-parques', 'nombres-calles'].find((id) => mapa.getLayer(id));
    mapa.addLayer({
      id: 'edificios-3d', type: 'fill-extrusion', source: 'calles', 'source-layer': 'building', minzoom: 14.6,
      paint: {
        'fill-extrusion-color': mapa.getPaintProperty('edificios', 'fill-color') || '#d6d8d2',
        'fill-extrusion-height': ['interpolate', ['linear'], ['zoom'], 14.6, 0, 15.6, ['coalesce', ['get', 'render_height'], 7]],
        'fill-extrusion-base': ['coalesce', ['get', 'render_min_height'], 0],
        'fill-extrusion-opacity': 0.85,
      },
    }, antes);
  }
  function vueloInicial(mapa) {
    const p = estado.posicion || EJEMPLO;
    const z = ZOOM_RADIO[estado.ajustes.radio] || 14.6;
    const f = $('#filtros');
    if (f) { f.classList.add('entra'); setTimeout(() => f.classList.remove('entra'), 1600); }
    const fin = { center: [p.lon, p.lat], zoom: z, pitch: 38, bearing: 0 };
    mapa.jumpTo(fin);
    if (!carga.caja) return;
    // Bajo la pantalla de carga se dibuja el encuadre final y el de partida; al abrirse, el mapa se acerca sin huecos.
    mapa.once('idle', () => {
      if (sinMovimiento()) { carga.mapaListo(); return; }
      const c = mapa.getCenter();
      mapa.jumpTo({ center: c, zoom: z - 1.2, pitch: 0, bearing: -24 });
      mapa.once('idle', () => carga.mapaListo());
      puente.oir('listo', () => {
        const q = estado.posicion || p;
        mapa.easeTo({ ...fin, center: [q.lon, q.lat], duration: 1900, easing: (t) => 1 - Math.pow(1 - t, 4) });
        $$('.pin', mapa.getContainer()).forEach((el) => el.classList.add('cae'));
        if (f) { f.classList.add('entra'); setTimeout(() => f.classList.remove('entra'), 1600); }
      });
    });
  }

  // ---- Movimiento: View Transitions entre vistas y hacia el detalle (nunca en urgencias) ----
  const ORDEN_NAV = ['mapa', 'barrio', 'avisar', 'comunidad', 'yo'];
  const puedeTransicion = () => !!document.startViewTransition && !sinMovimiento() && !document.hidden;
  function transicion(tipo, cambio) {
    if (!puedeTransicion()) { cambio(); return null; }
    const raiz = document.documentElement;
    raiz.dataset.vt = tipo;
    const vt = document.startViewTransition(cambio);
    // si la persona toca rápido, el navegador corta la animación anterior: no es una falla
    [vt.ready, vt.updateCallbackDone].forEach((p) => p.catch(() => {}));
    vt.finished.catch(() => {}).finally(() => { if (raiz.dataset.vt === tipo) delete raiz.dataset.vt; });
    return vt;
  }
  // Cada botón responde al toque: un marco que salta hacia afuera y su ícono hace lo suyo. SOS queda firme.
  const GESTOS = {
    'i-compartir': [{ translate: '0 0' }, { translate: '6px -6px', opacity: 0, offset: 0.45 }, { translate: '-6px 6px', opacity: 0, offset: 0.5 }, { translate: '0 0' }],
    'i-campana': [{ rotate: '0deg' }, { rotate: '18deg' }, { rotate: '-14deg' }, { rotate: '8deg' }, { rotate: '0deg' }],
    'i-check': [{ scale: 0.3 }, { scale: 1.5 }, { scale: 1 }],
    'i-mas': [{ rotate: '0deg' }, { rotate: '90deg' }],
    'i-mira': [{ rotate: '0deg', scale: 1 }, { scale: 0.7 }, { rotate: '90deg', scale: 1 }],
    'i-pin': [{ translate: '0 0' }, { translate: '0 -9px' }, { translate: '0 2px' }, { translate: '0 0' }],
  };
  const SALTO = [{ translate: '0 0' }, { translate: '0 -5px' }, { translate: '0 1px' }, { translate: '0 0' }];
  document.addEventListener('click', (e) => {
    if (sinMovimiento()) return;
    const b = e.target.closest?.('button, .btn, .entrada, summary, .nav a, .opcion');
    if (!b || b.closest('.boton-sos, #carga, .maplibregl-map, .hoja:has(.llamada.principal)')) return;
    b.animate([{ outline: '4px solid #ffd21f', outlineOffset: '0px' }, { outline: '2px solid #ffd21f', outlineOffset: '9px' }], { duration: 280, easing: 'steps(5, end)' });
    const svg = b.querySelector('svg.ic');
    svg?.animate(GESTOS[svg.querySelector('use')?.getAttribute('href')?.slice(1)] || SALTO, { duration: 380, easing: 'steps(8, end)' });
  }, true);
  function tipoVista(desde, hacia) {
    const a = ORDEN_NAV.indexOf(PESTANA[desde] || desde);
    const b = ORDEN_NAV.indexOf(PESTANA[hacia] || hacia);
    return a < 0 || b < 0 || a === b ? 'vista' : b > a ? 'adelante' : 'atras';
  }
  // El disco del aviso viaja desde el pin o la tarjeta hasta la cabecera de la hoja.
  function abrirAvisoAnimado(id, origen) {
    const a = estado.avisos.find((x) => x.id === id);
    const fuente = origen?.classList.contains('pin') ? origen : origen?.querySelector('.disco');
    if (!a || !fuente || (a.urgente && ACTIVOS.has(a.estado)) || !puedeTransicion()) { abrirAviso(id); return; }
    fuente.style.viewTransitionName = 'aviso-disco';
    const vt = transicion('hoja', () => {
      fuente.style.viewTransitionName = '';
      abrirAviso(id);
      $('#hoja .det-cab .disco')?.style.setProperty('view-transition-name', 'aviso-disco');
    });
    vt?.finished.finally(() => $('#hoja .det-cab .disco')?.style.removeProperty('view-transition-name'));
  }
  function cerrarHojaAnimada() {
    if ($('#velo').classList.contains('oculto') || !puedeTransicion()) { cerrarHoja(); return; }
    const disco = $('#hoja .det-cab .disco');
    const id = Number($('#det-extra')?.dataset.id);
    const destino = disco && id ? ($('.tarjeta[data-ver="' + id + '"] .disco') || mapaUI.marcadores.get(id)?.getElement()) : null;
    if (destino) disco.style.viewTransitionName = 'aviso-disco';
    // La animación puede partir tarde: si entretanto se abrió otra hoja (SOS, por ejemplo), esa no se toca.
    const cual = hojaNum;
    const vt = transicion('cerrar', () => {
      if (destino) disco.style.viewTransitionName = '';
      if (cual === hojaNum) cerrarHoja();
      if (destino) destino.style.viewTransitionName = 'aviso-disco';
    });
    vt?.finished.finally(() => { if (destino) destino.style.viewTransitionName = ''; });
  }
  // Luz que sigue al puntero sobre tarjetas (solo con mouse).
  if (matchMedia('(hover: hover)').matches) {
    document.addEventListener('pointermove', (e) => {
      const c = e.target.closest?.('.tarjeta, .entrada');
      if (!c) return;
      const r = c.getBoundingClientRect();
      c.style.setProperty('--mx', (e.clientX - r.left) + 'px');
      c.style.setProperty('--my', (e.clientY - r.top) + 'px');
    }, { passive: true });
  }

  // ---- Detalle de un aviso (desde el mapa o la lista) ----
  function detalleCuerpoHtml(a) {
    const c = CAT[a.categoria] || CAT.otro;
    const activo = ACTIVOS.has(a.estado);
    const chips = ['<span class="estado e-' + a.estado + '"><i aria-hidden="true"></i>' + (ETIQUETAS[a.estado] || esc(a.etiqueta)) + '</span>'];
    if (a.urgente && activo) chips.push('<span class="estado urgente">Urgente</span>');
    if (a.rumor && activo) chips.push('<span class="estado rumor">Posible rumor: nadie más lo ha visto</span>');
    return '<div class="estados">' + chips.join('') + '</div>' +
      '<p class="det-texto">' + esc(a.texto) + '</p>' +
      (activo && (a.urgente || c.familia === 'delito' || c.familia === 'emergencia') ? '<p class="consejo">' + ic('i-info') + '<span>' + esc(a.consejo) + '</span></p>' : '') +
      (activo ? '<div class="det-votos"><p class="chico suave">¿Lo viste o sabes algo?</p>' + accionesHtml(a) + '</div>' : '<p class="suave">Este aviso ya se cerró: ' + (ETIQUETAS[a.estado] || '') + '.</p>') +
      '<div class="det-pie">' +
        (activo ? '<button class="btn" type="button" data-compartir="' + a.id + '">' + ic('i-compartir') + 'Compartir</button>' : '') +
        (a.mio ? '' : '<button class="btn" type="button" data-opciones="' + a.id + '" aria-haspopup="dialog">' + ic('i-bandera') + 'Denunciar o dejar de ver</button>') +
      '</div>';
  }
  function abrirAviso(id) {
    const a = estado.avisos.find((x) => x.id === id);
    if (!a) return;
    const c = CAT[a.categoria] || CAT.otro;
    const vecinos = a.reporteros + a.confirmaciones;
    const meta = [distancia(a.distancia_m) + (a.rumbo != null ? ' ' + rumbo(a.rumbo) : ''), 'a las ' + hora(a.creado) + ' (' + hace(estado.ahora - a.creado) + ')', plural(vecinos, 'vecino lo avisó o confirmó', 'vecinos lo avisaron o confirmaron')].filter(Boolean).join(' · ');
    mapaUI.sel = id;
    if (estado.vista === 'mapa') {
      pintarPines();
      $$('.tarjeta.sel').forEach((t) => t.classList.remove('sel'));
      $('.tarjeta[data-ver="' + id + '"]')?.classList.add('sel');
      if (mapaUI.mapa && a.lat != null) mapaUI.mapa.easeTo({ center: [a.lon, a.lat], duration: sinMovimiento() ? 0 : 500 });
    }
    abrirHoja('<header class="det-cab fam-' + c.familia + ' s-' + a.estado + '"><span class="disco">' + ic(c.icono) + '</span>' +
      '<div><p class="chico det-linea">' + NOMBRE_FAM[c.familia] + '</p><h2 id="hoja-titulo" tabindex="-1" data-primero>' + esc(a.nombre) + '</h2></div>' +
      '<button class="btn icono" type="button" data-cerrar aria-label="Cerrar">' + ic('i-x') + '</button></header>' +
      '<p class="meta num det-meta">' + meta + '</p>' +
      '<div id="det-cuerpo" class="det-cuerpo">' + detalleCuerpoHtml(a) + '</div>' +
      '<div id="det-extra" data-id="' + a.id + '"></div>');
    puente.emitir('detalle', { aviso: a, caja: $('#det-extra') });
  }

  // ---- Comunidad: portada de todo lo que se hace entre vecinos ----
  const entradas = [];
  function entradaHtml(x) {
    const fam = x.familia ? ' fam-' + x.familia : '';
    const cuerpo = '<span class="disco">' + ic(x.icono || 'i-pin') + '</span><span class="e-cuerpo"><b>' + esc(x.titulo) + '</b>' +
      (x.texto ? '<span class="suave chico">' + esc(x.texto) + '</span>' : '') + '</span>' + ic('i-sigue');
    const datos = x.dato ? ' data-dato="' + esc(x.dato) + '"' : '';
    return x.href
      ? '<li><a class="entrada' + fam + '" href="' + esc(x.href) + '"' + (/^https:/.test(x.href) ? ' target="_blank" rel="noopener noreferrer"' : '') + '>' + cuerpo + '</a></li>'
      : '<li><button class="entrada' + fam + '" type="button" data-accion="' + esc(x.accion) + '"' + datos + '>' + cuerpo + '</button></li>';
  }
  const entradasDe = (donde, fijas = []) => [...fijas, ...entradas.filter((x) => x.donde === donde)].sort((a, b) => (a.orden ?? 50) - (b.orden ?? 50));
  function vistaComunidad(v) {
    const activos = estado.avisos.filter((a) => ACTIVOS.has(a.estado));
    const n = (f) => activos.filter((a) => famDe(a) === f).length;
    const fijas = [
      { id: 'mascotas', titulo: 'Mascotas perdidas y encontradas', texto: n('mascotas') ? plural(n('mascotas'), 'aviso activo cerca', 'avisos activos cerca') : 'Ninguna perdida cerca ahora', icono: 'i-huella', familia: 'mascotas', accion: 'ver-familia', dato: 'mascotas', orden: 20 },
      { id: 'arreglos', titulo: 'Arreglos del barrio', texto: 'Luminarias, microbasurales y cortes de luz o agua', icono: 'i-ampolleta', familia: 'barrio', accion: 'ver-familia', dato: 'barrio', orden: 30 },
      { id: 'convivencia', titulo: 'Convivencia', texto: 'Ruidos y problemas entre vecinos, sin funas', icono: 'i-ruido', familia: 'convivencia', accion: 'ver-familia', dato: 'convivencia', orden: 35 },
      { id: 'semana', titulo: 'Resumen de la semana', texto: 'Lo que pasó comparado con lo normal en tu barrio', icono: 'i-semana', href: '#semana', orden: 40 },
      { id: 'niveles', titulo: 'Cómo subir de nivel', texto: 'Qué suma puntos y cuánto pesa tu palabra', icono: 'i-semana', accion: 'ver-niveles', orden: 45 },
      { id: 'reglas', titulo: 'Reglas de la cuadra', texto: 'Sospechamos de situaciones, no de personas', icono: 'i-escudo', accion: 'ver-reglas', orden: 90 },
      { id: 'invitar', titulo: 'Invita a tu cuadra', texto: 'Con más vecinos, un aviso se confirma o se desmiente más rápido', icono: 'i-compartir', accion: 'invitar', orden: 95 },
    ];
    v.innerHTML = '<section class="portada"><div class="fila">' + quiltro('feliz') + '<div><h2>Tu comunidad</h2>' +
      '<p class="suave">Todo lo que se hace entre vecinos, gratis y sin publicidad.</p></div></div></section>' +
      '<ul class="entradas">' + entradasDe('comunidad', fijas).map(entradaHtml).join('') + '</ul>';
  }
  async function invitar() {
    const texto = 'Estoy usando SOSpechoso para avisar lo que pasa en la cuadra: gratis, sin publicidad y sin pedir tu nombre.';
    const url = location.origin + location.pathname;
    if (navigator.share) {
      try { await navigator.share({ title: 'SOSpechoso', text: texto, url }); return; } catch (e) { if (e.name === 'AbortError') return; }
    }
    try { await navigator.clipboard.writeText(texto + ' ' + url); tostada('Invitación copiada. Pégala en el grupo de tu cuadra.'); } catch { copiarAMano(texto + ' ' + url); }
  }

  // ---- Lugar y radio (desde la barra de arriba) ----
  function pintarLugar() {
    const b = $('#boton-lugar');
    if (!b) return;
    const p = estado.posicion || EJEMPLO;
    b.querySelector('span').textContent = (p.fuente === 'gps' ? (p.manual ? 'Tu punto' : dudosa(p) ? 'Zona aproximada' : 'Tu cuadra') : 'Ejemplo: Santiago') + ' · ' + radioTxt();
  }
  function abrirLugar() {
    const p = estado.posicion || EJEMPLO;
    abrirHoja('<header><h2 id="hoja-titulo" tabindex="-1" data-primero>Dónde miras</h2><button class="btn icono" type="button" data-cerrar aria-label="Cerrar">' + ic('i-x') + '</button></header>' +
      '<p class="suave">' + (p.manual ? 'Estás usando el punto que marcaste a mano. Al servidor llega redondeado a unos 100 m.' : p.fuente === 'gps' ? 'Al servidor tu ubicación llega redondeada a unos 100 m.' : 'Estás viendo el centro de Santiago como ejemplo. Activa tu ubicación para ver tu cuadra.') + '</p>' +
      (p.fuente === 'gps' && !p.manual ? '<p class="precision' + (margen(p) > 150 ? ' mala' : '') + '"><b class="num">' + (margenTxt(p) || 'Margen desconocido') + '</b><span>' + (margen(p) > 150 ? 'Es una lectura gruesa: puedes aparecer a varias cuadras. ' + (enMano() ? 'Sal a un lugar abierto y activa la ubicación precisa del teléfono, o márcala tú.' : 'Un computador no tiene GPS: adivina por el wifi o la conexión. ' + (marcaConCuenta() ? 'Con tu cuenta marcas tú el punto.' : 'Márcala tú y listo.')) : 'Es el margen de error de la lectura de ' + hace(Math.max(0, (Date.now() - (p.t || 0)) / 1000)) + '.') + '</span></p>' : '') +
      '<div class="acciones"><button class="btn primario" type="button" data-accion="ubicarme">' + ic('i-mira') + (p.manual ? 'Volver al GPS' : p.fuente === 'gps' ? 'Leer de nuevo' : 'Usar mi ubicación') + '</button>' +
      '<button class="btn" type="button" data-accion="marcar-aqui">' + ic('i-pin') + '¿No es ahí? Escríbela o márcala</button></div>' +
      '<div class="seccion"><b id="l-radio-h">Hasta dónde ver avisos</b><div class="segmentos" role="group" aria-labelledby="l-radio-h">' +
      RADIOS.map((r) => '<button type="button" data-radio="' + r + '" aria-pressed="' + (r === estado.ajustes.radio) + '">' + radioTxt(r) + '</button>').join('') + '</div></div>');
  }

  // ---- Avisar ----
  function vistaAvisar(v) { pintarAvisar(v); }
  function recorridoHtml(paso) {
    return `<ol class="recorrido" aria-label="Pasos del aviso">${['Qué pasa', 'Cuéntalo', 'Publicar'].map((p, i) =>
      `<li class="${i + 1 < paso ? 'hecho' : i + 1 === paso ? 'actual' : ''}" ${i + 1 === paso ? 'aria-current="step"' : ''}><i aria-hidden="true"></i>${p}</li>`).join('')}</ol>`;
  }
  function pintarAvisar(v = $('#vista')) {
    const b = estado.borrador;
    v.innerHTML = recorridoHtml(b.paso) + (b.paso === 1 ? paso1() : b.paso === 2 ? paso2() : paso3());
    if (b.paso === 2) {
      revisarAhora();
      pintarMismos();
    }
    puente.emitir('avisar', b);
  }
  function paso1() {
    return `<section class="seccion"><h2>¿Qué está pasando?</h2><p class="suave">Elige lo más parecido. Si hay peligro ahora, llama primero con SOS.</p></section>
      ${FAMILIAS.map(([f, nombre]) => `<section class="familia-grupo fam-${f}" aria-label="${nombre}"><h3>${nombre}</h3><div class="cats">
        ${CATS.filter((c) => c.familia === f).map((c) => `<button class="cat fam-${f} ${c.urgente ? 'urgente' : ''}" type="button" data-cat="${c.clave}">
          <span class="disco">${ic(c.icono)}</span><span>${esc(c.nombre)}${c.urgente ? '<small>Urgente</small>' : c.instante ? '<small>Avisa al instante</small>' : ''}</span></button>`).join('')}
      </div></section>`).join('')}
      <div><button class="enlace" type="button" data-accion="sin-categoria">No sé cuál: lo escribo y la app lo ordena</button></div>`;
  }
  function ejemploTexto(c) {
    return {
      robo_en_curso: 'Ej: Están forzando la reja de una casa en la esquina del pasaje.',
      conducta_rara: 'Ej: Alguien prueba las manillas de los autos estacionados.',
      mascota_perdida: 'Ej: Se perdió Canela, perrita café chica con collar rojo.',
      luminaria: 'Ej: Poste apagado frente a la plaza desde el lunes.',
      ruidos: 'Ej: Música muy fuerte desde las 2 de la mañana.',
    }[c?.clave] || 'Cuenta qué pasa, dónde y desde cuándo.';
  }
  function paso2() {
    const b = estado.borrador;
    const c = b.categoria ? CAT[b.categoria] : null;
    const llamar = c?.urgente && c.numeros.length
      ? `<section class="seccion"><h2>¿Hay peligro ahora?</h2><p>Llama primero: el aviso puede esperar, tu seguridad no.</p>
          <div class="llamadas">${c.numeros.slice(0, 2).map((n, i) => llamadaHtml(n, i === 0 ? 'destacada' : '')).join('')}</div></section>`
      : '';
    return `${llamar}
      <section class="seccion fam-${c?.familia || 'barrio'}">
        <header><h2>${c ? esc(c.nombre) : 'Cuéntalo con tus palabras'}</h2>${c ? '<button class="enlace" type="button" data-accion="cambiar-cat">Cambiar</button>' : ''}</header>
        <div class="campo">
          <label for="texto">Qué pasa, dónde y desde cuándo</label>
          <textarea id="texto" maxlength="500" placeholder="${esc(ejemploTexto(c))}" aria-describedby="ayuda-texto contador">${esc(b.texto)}</textarea>
          <p id="ayuda-texto" class="suave chico">Describe lo que hace, no cómo es: nada de ropa, piel ni nacionalidad.</p>
          <span class="contador num" id="contador">${b.texto.length}/500</span>
        </div>
        <div class="acciones"><button class="btn" type="button" data-accion="ordenar">${ic('i-chispa')}Ordenar mi texto</button></div>
        <div id="propuesta"></div>
        <ul class="pistas" id="pistas" aria-live="polite"></ul>
      </section>
      <section class="seccion" id="mismos" aria-live="polite"></section>
      <div class="acciones"><button class="btn" type="button" data-accion="atras">${ic('i-vuelve')}Atrás</button>
        <button class="btn primario" type="button" id="seguir" data-accion="a-publicar">Seguir${ic('i-sigue')}</button></div>`;
  }
  function paso3() {
    const b = estado.borrador;
    const c = CAT[b.categoria] || CAT.otro;
    const texto = b.veredicto?.texto_publico || b.texto;
    const unido = b.unirA ? estado.avisos.find((a) => a.id === b.unirA) : null;
    return `<section class="seccion"><h2>Revisa y publica</h2>
        <ol class="estaciones linea-previa"><li class="estacion fam-${c.familia}" data-estado="sin_confirmar">
          <div class="cab">${ic(c.icono)}<h3>${esc(c.nombre)}</h3></div>
          <div class="estados"><span class="estado e-sin_confirmar"><i aria-hidden="true"></i>Sin confirmar</span></div>
          <p class="texto">${esc(texto)}</p></li></ol>
        ${unido ? `<p class="suave">Se suma al aviso que ya existe a ${nf(unido.distancia_m)} m.</p>` : ''}
      </section>
      <section class="seccion">
        <p class="nota-privacidad">${ic('i-escudo')}<span>Se publica sin tu nombre. Al servidor solo llega tu ubicación redondeada a unos 100 m.</span></p>
        <p class="suave chico" id="ubic-estado"></p>
      </section>
      <div class="acciones"><button class="btn" type="button" data-accion="atras">${ic('i-vuelve')}Atrás</button>
        <button class="btn primario grande" type="button" data-accion="publicar">Publicar aviso</button></div>`;
  }

  let reloj = 0;
  function alEscribir(e) {
    if (e.target.id !== 'texto') return;
    estado.borrador.texto = e.target.value;
    $('#contador').textContent = `${e.target.value.length}/500`;
    clearTimeout(reloj);
    reloj = setTimeout(revisarAhora, 350);
  }
  async function revisarTexto(texto, categoria) {
    if (enTauri) { try { return await invocar('revisar', { texto, categoria }); } catch { /* usa el servidor */ } }
    try { return await api('/revisar', { metodo: 'POST', cuerpo: { texto, categoria } }); } catch { return null; }
  }
  async function revisarAhora() {
    const b = estado.borrador;
    const caja = $('#pistas');
    if (!caja) return;
    const texto = b.texto.trim();
    if (texto.length < 8) {
      b.veredicto = null;
      caja.innerHTML = '';
      actualizarSeguir();
      return;
    }
    const v = await revisarTexto(texto, b.categoria || 'otro');
    if (b.texto.trim() !== texto) return;
    b.veredicto = v;
    if (!v) { caja.innerHTML = ''; actualizarSeguir(); return; }
    const grupos = new Map();
    for (const h of v.hallazgos) {
      const g = grupos.get(h.motivo) || { ...h, fragmentos: [] };
      if (h.fragmento && !g.fragmentos.some((f) => f.includes(h.fragmento) || h.fragmento.includes(f))) g.fragmentos.push(h.fragmento);
      if (h.gravedad === 'bloqueo') g.gravedad = 'bloqueo';
      grupos.set(h.motivo, g);
    }
    const items = [...grupos.values()].sort((x, y) => (x.gravedad === 'bloqueo' ? 0 : 1) - (y.gravedad === 'bloqueo' ? 0 : 1)).map((h) => `<li class="${h.gravedad}">${ic(h.gravedad === 'bloqueo' ? 'i-alto' : 'i-info')}<div>
      <b>${esc(MOTIVOS[h.motivo] || h.motivo)}${h.fragmentos.length ? ': ' + h.fragmentos.map((f) => `«${esc(f)}»`).join(', ') : ''}</b>${esc(h.consejo)}</div></li>`);
    if (v.permitido && !v.hallazgos.length) items.push(`<li class="ok">${ic('i-check')}<div><b>Se lee bien</b>Describe lo que pasa, sin apuntar a nadie.</div></li>`);
    caja.innerHTML = items.join('');
    actualizarSeguir();
  }
  function actualizarSeguir() {
    const btn = $('#seguir');
    if (!btn) return;
    const b = estado.borrador;
    const bloqueado = b.texto.trim().length < 8 || (b.veredicto && !b.veredicto.permitido);
    btn.setAttribute('aria-disabled', String(!!bloqueado));
  }
  function pintarMismos() {
    const caja = $('#mismos');
    const b = estado.borrador;
    if (!caja || !b.categoria) return;
    const fam = CAT[b.categoria].familia;
    const cand = estado.avisos.filter((a) => ACTIVOS.has(a.estado) && (CAT[a.categoria] || CAT.otro).familia === fam && (a.distancia_m ?? 9999) <= 600 && !a.mio);
    caja.innerHTML = cand.length ? `<h2>¿Ya lo avisó alguien?</h2><p class="suave">Si es lo mismo, súmate: un aviso con más vecinos pesa más que tres repetidos.</p>
      <div class="mismos">${cand.slice(0, 3).map((a) => `<button class="mismo" type="button" data-unir="${a.id}" aria-pressed="${b.unirA === a.id}">
        <span><b>${esc(a.nombre)}</b><span class="suave chico"> · ${distancia(a.distancia_m)} · ${hace(estado.ahora - a.creado)}</span></span>
        ${b.unirA === a.id ? ic('i-check') : '<span class="chico">Es lo mismo</span>'}</button>`).join('')}</div>` : '';
  }
  async function ordenar(boton) {
    const b = estado.borrador;
    if (b.texto.trim().length < 4) { tostada('Escribe primero lo que pasa.'); $('#texto')?.focus(); return; }
    boton.classList.add('cargando');
    boton.disabled = true;
    try {
      const r = await api('/ordenar', { metodo: 'POST', cuerpo: { texto: b.texto, categoria: b.categoria }, auth: true });
      b.propuesta = r;
      const c = CAT[r.categoria] || CAT.otro;
      $('#propuesta').innerHTML = `<div class="propuesta"><b>Propuesta ${r.motor !== 'reglas' ? 'de la IA' : 'automática'}</b>
        <p class="chico suave">Categoría: ${esc(c.nombre)}${r.urgente ? ' · urgente' : ''}</p><p>${esc(r.texto)}</p>
        <div class="acciones"><button class="btn primario" type="button" data-accion="usar-propuesta">Usar esta versión</button>
        <button class="btn" type="button" data-accion="descartar-propuesta">Dejar la mía</button></div></div>`;
    } catch (e) {
      tostada(e.sinRed ? 'Sin conexión: escríbelo tú y lo revisamos al publicar.' : e.message);
    } finally {
      boton.classList.remove('cargando');
      boton.disabled = false;
    }
  }
  async function aPublicar() {
    const b = estado.borrador;
    if ($('#seguir')?.getAttribute('aria-disabled') === 'true') {
      tostada(b.texto.trim().length < 8 ? 'Cuenta un poco más: al menos una frase.' : 'Ajusta lo marcado en rojo para seguir.');
      return;
    }
    if (!b.categoria) {
      try {
        const r = await api('/ordenar', { metodo: 'POST', cuerpo: { texto: b.texto }, auth: true });
        b.categoria = r.categoria;
      } catch {
        b.categoria = 'otro';
      }
      if (CAT[b.categoria]?.urgente) { b.paso = 2; pintarAvisar(); tostada('Parece urgente: si hay peligro, llama primero.'); return; }
    }
    b.paso = 3;
    pintarAvisar();
  }
  async function publicar(boton) {
    if (!aceptoTerminos()) {
      abrirTerminos({ alPublicar: true });
      trasAceptar = () => { const btn = $('[data-accion="publicar"]'); if (btn) publicar(btn); };
      return;
    }
    const b = estado.borrador;
    boton.classList.add('cargando');
    boton.disabled = true;
    const avisa = (html) => { const c = $('#ubic-estado'); if (c) c.innerHTML = html; };
    let p = null;
    if (!b.lugar) {
      avisa('Afinando tu ubicación…');
      p = await ubicar({ forzar: true, alMejorar: (x) => avisa('Afinando tu ubicación… ' + margenTxt(x)) });
      avisa('');
      const falta = p.fuente !== 'gps';
      if (falta || (margen(p) > 150 && !p.manual && !b.gruesa)) {
        avisa(`<span class="franja-aviso">${ic('i-pin')}<span class="seccion"><b>${falta ? 'No pudimos leer tu ubicación' : margenTxt(p) ? 'Tu ubicación viene con un margen de ' + margenTxt(p) : 'No sabemos qué tan exacta es tu ubicación'}</b>
          <span>${falta ? 'Actívala en el teléfono y vuelve a intentar, o marca en el mapa dónde pasa.' : 'El aviso podría caer a varias cuadras. Marca en el mapa dónde pasa.'}</span>
          <span class="acciones"><button class="btn primario" type="button" data-accion="mapa-ajustar">Marcar en el mapa</button>${falta ? '' : '<button class="btn" type="button" data-accion="gruesa">Está bien así</button>'}</span></span></span>`);
        $('#ubic-estado .btn')?.focus();
        boton.classList.remove('cargando');
        boton.disabled = false;
        return;
      }
    }
    const q = redondo(b.lugar || p); // b.lugar: «Ajustar el lugar» (módulo mapa)
    const cuerpo = { categoria: b.categoria || 'otro', texto: b.texto.trim(), lat: q.lat, lon: q.lon, unir_a: b.unirA, sin_gps: !!b.lugar?.sinGps };
    try {
      const r = await api('/reportes', { metodo: 'POST', cuerpo, auth: true });
      registrarMio(r.incidente.id);
      estado.borrador = nuevoBorrador();
      olvidarBorrador();
      pintarListo(r, cuerpo.categoria);
      puente.emitir('publicado', r.incidente);
    } catch (e) {
      if (e.estado === 422) {
        b.veredicto = e.datos?.detalle || null;
        b.paso = 2;
        pintarAvisar();
        tostada('Hay que ajustar el texto antes de publicar.');
      } else if (e.datos?.detalle?.codigo === 'cuenta_requerida') {
        boton.classList.remove('cargando');
        boton.disabled = false;
        guardarBorrador();
        pedirCuenta(cuerpo.categoria, e);
      } else if (e.sinRed) {
        estado.pendientes.push({ cuerpo, t: Date.now() });
        guardado.escribir('pendientes', estado.pendientes);
        estado.borrador = nuevoBorrador();
        pintarListo(null, cuerpo.categoria);
      } else {
        boton.classList.remove('cargando');
        boton.disabled = false;
        tostada(e.message);
      }
    }
  }
  // El borrador sobrevive a crear la cuenta (Google recarga la página). Queda en este teléfono y dura 2 horas.
  function guardarBorrador() { if (estado.borrador.texto.trim()) guardado.escribir('borrador', { ...estado.borrador, veredicto: null, propuesta: null, t: Date.now() }); }
  function olvidarBorrador() { guardado.escribir('borrador', null); }
  function recuperarBorrador() {
    const b = guardado.leer('borrador', null);
    if (!b) return;
    if (Date.now() - b.t < 2 * 3600e3) estado.borrador = { ...nuevoBorrador(), ...b }; else olvidarBorrador();
  }
  function pedirCuenta(categoria, e) {
    const c = CAT[categoria] || CAT.otro;
    const motivo = e?.datos?.detalle?.motivo;
    const titulo = { red: 'Hay muchos avisos desde tu conexión', lugar: 'Marca el lugar con tu cuenta' }[motivo] || 'Ya usaste tu aviso sin cuenta';
    abrirHoja(`<header><h2 id="hoja-titulo" tabindex="-1" data-primero>${titulo}</h2><button class="btn icono" type="button" data-cerrar aria-label="Cerrar">${ic('i-x')}</button></header>
      ${c.urgente ? `<p><b>Si hay peligro, llama ahora.</b></p><div class="llamadas">${c.numeros.slice(0, 2).map((n, i) => llamadaHtml(n, i === 0 ? 'destacada' : '')).join('')}</div>` : ''}
      <p>${motivo === 'red' || motivo === 'lugar' ? esc(e.message) : 'Sin cuenta se publica uno solo: así nadie llena el barrio de avisos falsos. Crea la tuya y este se publica al volver.'} Tu texto queda guardado.</p>
      ${puente.cajaCuenta?.({ sinTitulo: true }) || '<a class="btn primario grande" href="#cuenta">Crear mi cuenta</a>'}`);
  }
  function abrirNiveles() {
    const fila = (n, t, d) => `<li><b class="num">${n}</b><span><b>${t}</b><span class="suave chico">${d}</span></span></li>`;
    abrirHoja(`<header><h2 id="hoja-titulo" tabindex="-1" data-primero>Cómo subir de nivel</h2><button class="btn icono" type="button" data-cerrar aria-label="Cerrar">${ic('i-x')}</button></header>
      <p>Subes cuando <b>aciertas</b>, no cuando publicas mucho. Mientras más alto tu nivel, más pesa tu palabra.</p>
      <h3>Qué suma puntos</h3>
      <ul class="suma">
        ${fila('+20', 'Una mascota volvió a casa', 'Con el aviso que tú publicaste o ayudaste a resolver.')}
        ${fila('+10', 'Tu aviso se confirmó', 'Otros vecinos dijeron «Lo vi» y el aviso quedó confirmado.')}
        ${fila('+8', 'Frenaste una falsa alarma', 'Marcaste «Falsa alarma» y tenías razón.')}
        ${fila('+6', 'Se arregló algo del barrio', 'Avisaste una luminaria o un basural, y quedó verificado.')}
        ${fila('+5', 'Confirmaste bien', 'Dijiste «Lo vi» en un aviso que resultó cierto.')}
        ${fila('+3', 'Tu primer aviso', 'Una sola vez, para partir.')}
        ${fila('0', 'Comentar, dar las gracias o publicar más', 'Sirve al barrio, pero no da puntos: así nadie los junta a puro escribir.')}
      </ul>
      <h3>Los niveles</h3>
      <div class="tabla-niveles"><table><thead><tr><th scope="col">Nivel</th><th scope="col">Puntos</th><th scope="col">Tu palabra</th></tr></thead><tbody>
        ${NIVELES.map(([n, u, w]) => `<tr><th scope="row">${n}</th><td class="num">${u}</td><td class="num">${w}×</td></tr>`).join('')}</tbody></table></div>
      <ul class="principios">
        <li><b>Sin cuenta</b>, todos los avisos del mismo lugar valen como uno solo, sean diez o diez mil.</li>
        <li><b>Con cuenta</b>, tu voto pesa según tu nivel desde el día siguiente a crearla.</li>
        <li><b>Equivocarte de buena fe no quita puntos.</b> Pero si te equivocas seguido, tu palabra pesa menos.</li>
        <li><b>Nadie decide solo.</b> Para confirmar o descartar un aviso siempre hace falta más de un vecino.</li>
      </ul>
      ${puente.cuenta?.yo() ? '<div><button class="btn grande" type="button" data-cerrar>Entendido</button></div>' : puente.cajaCuenta?.({ sinTitulo: true }) || ''}`);
  }
  function pintarListo(r, categoria) {
    const c = CAT[categoria] || CAT.otro;
    const v = $('#vista');
    const titulo = !r ? 'Quedó guardado' : r.nuevo ? 'Aviso publicado' : 'Te sumaste a un aviso';
    const texto = !r ? 'No hay señal. Lo enviamos solo apenas vuelva la conexión.'
      : r.nuevo ? 'Tus vecinos ya lo ven en su línea. Si alguien lo confirma, gana peso.'
        : `Alguien ya lo había avisado. ${r.incidente.reporteros > 1 ? 'Ahora son ' + r.incidente.reporteros + ' vecinos.' : 'El tuyo quedó sumado al que ya estaba.'}`;
    v.innerHTML = `${recorridoHtml(4)}<section class="seccion vacio">
        ${c.urgente ? '' : quiltro('feliz')}<h2>${titulo}</h2><p>${texto}</p>
        ${c.urgente ? `<p><b>Si hay peligro, llama.</b> Las llamadas funcionan sin internet.</p><div class="llamadas">${c.numeros.slice(0, 2).map((n, i) => llamadaHtml(n, i === 0 ? 'destacada' : '')).join('')}</div>` : ''}
        <div class="acciones"><a class="btn primario" href="#mapa">Ver el mapa</a>
        ${r ? `<button class="btn" type="button" data-compartir="${r.incidente.id}">${ic('i-compartir')}Compartir</button>` : ''}</div>
      </section>${puente.cuenta?.yo() ? '' : puente.cajaCuenta?.({ titulo: 'Que tu palabra pese', texto: 'Ese era tu único aviso sin cuenta. Con la tuya avisas las veces que haga falta y ganas puntos cuando aciertas.' }) || ''}`;
    if (r) {
      const i = estado.avisos.findIndex((a) => a.id === r.incidente.id);
      const inc = { ...r.incidente, distancia_m: 0, mio: true };
      if (i >= 0) estado.avisos[i] = inc; else estado.avisos.unshift(inc);
    }
    v.focus();
  }
  function registrarMio(id) {
    if (!estado.misAvisos.includes(id)) estado.misAvisos = [id, ...estado.misAvisos].slice(0, 50);
    guardado.escribir('misAvisos', estado.misAvisos);
  }

  // ---- Semana ----
  async function vistaSemana(v) {
    v.innerHTML = `${pestanasBarrio('semana')}<section class="seccion"><h2>Tu semana</h2><p class="suave">A 1 km de tu cuadra, comparado con las 4 semanas anteriores.</p></section>
      <div id="semana" class="seccion" aria-busy="true"><p class="suave">Cargando…</p></div>`;
    const p = await ubicar();
    const q = redondo(p);
    try {
      pintarSemana(await api(`/resumen?lat=${q.lat}&lon=${q.lon}`));
    } catch (e) {
      $('#semana') && ($('#semana').innerHTML = errorHtml(e));
    }
  }
  function pintarSemana(r) {
    const caja = $('#semana');
    if (!caja) return;
    caja.removeAttribute('aria-busy');
    const tope = Math.max(4, ...r.lineas.map((l) => Math.max(l.semana, l.normal ?? 0)));
    const pct = (n) => Math.round((n / tope) * 100);
    caja.innerHTML = `<section class="tablero"><p class="titular">${esc(r.titular)}</p>
        ${r.consejo ? `<p class="consejo">${ic('i-info')}<span>${esc(r.consejo)}</span></p>` : ''}</section>
      <section class="seccion"><h2>Por línea</h2>
        <ul class="escala">${r.lineas.map((l) => `<li class="fam-${l.familia}" aria-label="${NOMBRE_FAM[l.familia]}: ${l.semana} esta semana${l.normal != null ? `, lo normal ${nf(l.normal, 1)}` : ''}">
          <span aria-hidden="true">${NOMBRE_FAM[l.familia]}</span>
          <span class="pista" aria-hidden="true"><span class="barra-valor" data-ancho="${pct(l.semana)}"></span>${l.normal != null ? `<span class="normal" data-izq="${pct(l.normal)}"></span>` : ''}</span>
          <span class="valor" aria-hidden="true">${l.semana}</span></li>`).join('')}</ul>
        <p class="leyenda-escala"><span><i class="m-semana"></i>Esta semana</span>${r.normal != null ? '<span><i class="m-normal"></i>Lo normal</span>' : '<span>Aún no hay historia para saber qué es lo normal.</span>'}</p>
      </section>
      ${r.detalle.length ? `<section class="seccion"><h2>Lo que pasó</h2><ul class="lista-puntos">${r.detalle.map((d) => `<li>${esc(d)}</li>`).join('')}</ul></section>` : ''}
      ${r.buenas_noticias ? `<section class="seccion"><h2>Buenas noticias</h2><p>${plural(r.buenas_noticias, 'aviso terminó bien', 'avisos terminaron bien')}: resueltos o con la mascota de vuelta en casa.</p></section>` : ''}`;
    requestAnimationFrame(() => {
      $$('[data-ancho]', caja).forEach((el) => { el.style.width = el.dataset.ancho + '%'; });
      $$('[data-izq]', caja).forEach((el) => { el.style.left = el.dataset.izq + '%'; });
    });
  }

  // ---- Yo ----
  async function vistaYo(v) {
    const fijasYo = [{ id: 'ayuda', titulo: 'Números de emergencia y qué hacer', texto: '133, 131, 132 y guías para cada caso', icono: 'i-fono', href: '#ayuda', orden: 10 }];
    if (APOYO_URL) fijasYo.push({ id: 'apoyo', titulo: 'Apoya el proyecto', texto: 'Con lo que quieras. Paga el servidor y las mejoras.', icono: 'i-huella', href: APOYO_URL, orden: 80 });
    v.innerHTML = `<section class="seccion" id="perfil" aria-busy="true"><h2>Tu recorrido</h2><p class="suave">Cargando…</p></section>
      <ul class="entradas">${entradasDe('yo', fijasYo).map(entradaHtml).join('')}</ul>
      ${ajustesHtml()}${contactosHtml()}${privacidadHtml()}`;
    try {
      pintarPerfil(await api('/perfil', { auth: true }));
    } catch (e) {
      $('#perfil') && ($('#perfil').innerHTML = `<h2>Tu recorrido</h2>${errorHtml(e)}`);
    }
  }
  function pintarPerfil(p) {
    const caja = $('#perfil');
    if (!caja) return;
    caja.removeAttribute('aria-busy');
    const i = Math.max(0, NIVELES.findIndex(([n]) => n === p.nivel));
    const [, base] = NIVELES[i];
    const sig = NIVELES[i + 1];
    const avance = sig ? Math.round(((p.puntos - base) / (sig[1] - base)) * 100) : 100;
    const ganados = new Set(p.logros.map((l) => l.nombre));
    const h = p.historial;
    const invita = !p.con_cuenta && p.cuentas_disponibles ? puente.cajaCuenta?.({ texto: p.aviso_usado ? 'Ya usaste tu único aviso sin cuenta. Con la tuya sigues avisando, y tu palabra pesa más cada vez que aciertas.' : 'Sin cuenta puedes publicar un solo aviso y tu voto no pesa por nivel. Con la tuya avisas las veces que haga falta.' }) || '' : '';
    caja.innerHTML = `${invita}<h2>Tu recorrido</h2>
      <div class="tablero"><div class="fila">${quiltro('feliz')}<div><p class="estado-titulo" data-matriz>${esc(p.nivel)}</p>
        <p class="suave num">${plural(p.puntos, 'punto', 'puntos')}${p.peso != null ? ` · tu palabra pesa ${nf(p.peso, 2)}×` : ''}</p></div></div>
        ${sig ? `<div class="seccion"><div class="progreso" role="progressbar" aria-label="Avance a ${sig[0]}" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${avance}"><span data-ancho="${avance}"></span></div>
        <p class="suave chico num">Te faltan ${plural(p.siguiente_nivel_en, 'punto', 'puntos')} para ${sig[0]}.</p></div>` : ''}</div>
      <ol class="niveles">${NIVELES.map(([n, u], k) => `<li class="${k < i ? 'pasado' : k === i ? 'actual' : 'futuro'}" ${k === i ? 'aria-current="step"' : ''}><b>${n}</b><span class="suave chico num">${u ? `desde ${u} puntos` : 'el comienzo'}</span></li>`).join('')}</ol>
      <p class="suave chico">Los puntos premian acertar, no publicar más.${p.con_cuenta && p.peso == null ? ' Tu voto empieza a pesar por nivel al día siguiente de crear tu cuenta.' : ''}</p>
      <div><button class="btn" type="button" data-accion="ver-niveles">${ic('i-semana')}Cómo subir de nivel</button></div>
      <h3>Logros</h3>
      <ul class="logros">${LOGROS.map(([n, d, icono]) => `<li class="logro ${ganados.has(n) ? '' : 'bloqueado'}"><span class="disco">${ic(icono)}</span>
        <div><b>${n}</b><p class="chico">${d}${ganados.has(n) ? '' : ' · pendiente'}</p></div></li>`).join('')}</ul>
      <h3>Tus números</h3>
      <dl class="datos">
        <dt>Avisos confirmados</dt><dd>${h.reportes_confirmados}</dd>
        <dt>Avisos que no se confirmaron</dt><dd>${h.reportes_descartados}</dd>
        <dt>Confirmaciones acertadas</dt><dd>${h.confirmaciones_acertadas}</dd>
        <dt>Falsas alarmas detectadas</dt><dd>${h.desmentidos_acertados}</dd>
        <dt>Mascotas de vuelta</dt><dd>${h.mascotas}</dd>
        <dt>Arreglos verificados</dt><dd>${h.arreglos}</dd>
      </dl>`;
    requestAnimationFrame(() => $$('[data-ancho]', caja).forEach((el) => { el.style.width = el.dataset.ancho + '%'; }));
  }
  function ajustesHtml() {
    const a = estado.ajustes;
    const notif = 'Notification' in window && Notification.permission === 'granted';
    return `<section class="seccion"><h2>Ajustes</h2><div>
      <div class="ajuste"><span><b id="l-radio">Largo de tu línea</b><span class="suave chico">Hasta dónde ves avisos.</span></span></div>
      <div class="segmentos" role="group" aria-labelledby="l-radio">${RADIOS.map((r) => `<button type="button" data-radio="${r}" aria-pressed="${r === a.radio}">${radioTxt(r)}</button>`).join('')}</div>
      <label class="ajuste"><span><b>Solo avisos urgentes</b><span class="suave chico">Robos en curso, disparos, incendios y accidentes.</span></span>
        <input type="checkbox" role="switch" class="interruptor" data-ajuste="soloUrgentes" ${a.soloUrgentes ? 'checked' : ''}></label>
      <div class="ajuste"><span><b>Accesibilidad</b><span class="suave chico">Letra, contraste, voz, vibración y pedir ayuda sin hablar.</span></span>
        <button class="btn" type="button" data-accion="acceso">Abrir</button></div>
      <div class="ajuste"><span><b id="l-mov">Movimiento</b><span class="suave chico">Animaciones de la app. «Como el sistema» sigue la opción de tu teléfono.</span></span></div>
      <div class="segmentos" role="group" aria-labelledby="l-mov">${[['sistema', 'Como el sistema'], ['pleno', 'Completo'], ['reducido', 'Reducido']].map(([k, t]) => `<button type="button" data-movimiento="${k}" aria-pressed="${(a.movimiento || 'sistema') === k}">${t}</button>`).join('')}</div>
      <div class="ajuste"><span><b>Notificaciones</b><span class="suave chico">Máximo 3 al día, salvo urgencias. Siempre te contamos cuando algo ya pasó.</span></span>
        <button class="btn" type="button" data-accion="notificaciones" ${notif ? 'aria-pressed="true"' : ''}>${notif ? 'Activadas' : 'Activar'}</button></div>
    </div></section>`;
  }
  function contactosHtml() {
    const lista = estado.contactos;
    return `<section class="seccion" id="contactos"><h2>Contactos de confianza</h2>
      <p class="suave">Con SOS les mandas un mensaje con tu ubicación exacta. Quedan guardados solo en este teléfono.</p>
      <ul class="contactos">${lista.map((c, i) => `<li><span><b>${esc(c.nombre)}</b> <span class="suave num">${esc(c.fono)}</span></span>
        <button class="btn icono" type="button" data-quitar="${i}" aria-label="Quitar a ${esc(c.nombre)}">${ic('i-x')}</button></li>`).join('')}</ul>
      ${lista.length < 5 ? `<form class="seccion" id="form-contacto">
        <div class="campo"><label for="c-nombre">Nombre</label><input id="c-nombre" name="nombre" autocomplete="off" maxlength="40" required></div>
        <div class="campo"><label for="c-fono">Teléfono</label><input id="c-fono" name="fono" type="tel" inputmode="tel" autocomplete="off" maxlength="16" placeholder="+56 9 1234 5678" required></div>
        <div><button class="btn" type="submit">${ic('i-mas')}Agregar contacto</button></div></form>` : '<p class="suave chico">Puedes guardar hasta 5 contactos.</p>'}
    </section>`;
  }
  function privacidadHtml() {
    return `<section class="seccion"><h2>Tu privacidad</h2>
      <ul class="principios">
        <li>Nunca guardamos tu nombre, tu correo ni tu número. Si creas cuenta con Google o con tu correo, queda solo una huella que no se puede leer.</li>
        <li>Tu ubicación exacta no sale del teléfono: al servidor llega redondeada a unos 100 m.</li>
        <li>Lo que avisas se desvincula de tu código 30 días después de cerrado el aviso.</li>
        <li>La IA viene apagada. Si el servidor la activa, solo recibe el texto, nunca tu ubicación.</li>
        <li>Nadie ve quién denunció un aviso ni a quién dejaste de ver.</li>
      </ul>
      ${docEnlacesHtml()}
      <details><summary>Servidor</summary>
        <div class="campo"><label for="srv">Dirección del servidor</label><input id="srv" inputmode="url" autocomplete="off" placeholder="https://…" value="${esc(guardado.leer('servidor', ''))}"></div>
        <div><button class="btn" type="button" data-accion="guardar-servidor">Guardar</button></div>
      </details>
      <div class="ajuste"><span><b>Borrar mis datos</b><span class="suave chico">Borra tu código, puntos, votos, denuncias, bloqueos y ajustes, aquí y en el servidor.</span></span>
        <button class="btn" type="button" data-accion="borrar" aria-live="polite">Borrar</button></div>
    </section>`;
  }

  // ---- Ayuda ----
  function vistaAyuda(v) {
    const guias = [
      ['Están robando ahora', 'No salgas ni enfrentes a nadie. Llama al 133 desde un lugar seguro y di la dirección con calles cercanas. Después avisa aquí lo que pasa, no cómo son las personas.'],
      ['Hay un incendio', 'Llama al 132. Sal y aléjate; no vuelvas por cosas. Deja libre el paso a Bomberos.'],
      ['Hay un accidente', 'Llama al 131. No muevas a las personas heridas, salvo peligro inmediato. No grabes ni publiques fotos.'],
      ['Ves algo raro', 'Mira desde lejos y describe lo que hace, no cómo es. Si no hay peligro inmediato, el *4242 recibe datos anónimos.'],
      ['Se perdió tu mascota', 'Avisa con su nombre, tamaño y color, y dónde la viste por última vez. Si alguien la ve, que no la persiga: se asusta y arranca.'],
      ['Se cortó la luz o el agua', 'Avisa aquí para saber si es solo tu casa o toda la cuadra, y reclama a la empresa con tu número de cliente.'],
    ];
    v.innerHTML = `<section class="seccion"><h2>Números de emergencia</h2><p class="suave">Llamar funciona aunque no haya internet.</p>
        <div class="llamadas">${['133', '131', '132', '134', '*4242'].map((n, i) => llamadaHtml(n, i === 0 ? 'destacada' : '')).join('')}</div></section>
      <section class="seccion"><h2>Qué hacer si…</h2><div>${guias.map(([t, d]) => `<details><summary>${t}</summary><p>${d}</p></details>`).join('')}</div></section>
      <section class="seccion"><h2>Otros números</h2><ul class="principios">
        <li><b>1455</b>: orientación en violencia contra la mujer (SernamEG).</li>
        <li><b>149</b>: Fono Familia de Carabineros.</li>
        <li><b>147</b>: Fono Niños de Carabineros.</li>
        <li><b>Comisaría Virtual</b>: denuncias en línea sin ir a la comisaría.</li></ul></section>
      <section class="seccion"><h2>Cómo funciona</h2>
        <p class="lema">Sospechamos de situaciones, no de personas.</p>
        <ul class="principios">
          <li>Los avisos describen conductas. La app frena rasgos físicos, nacionalidad e insultos antes de publicar.</li>
          <li>Los vecinos confirman o desmienten, y los avisos caducan solos.</li>
          <li>Todo es gratis y sin límite de lectura. El <a href="https://github.com/blostdevx/sospechoso" rel="noopener">código es abierto</a> (AGPL-3.0).</li>
          <li>Lo urgente nunca depende de la red ni de la IA: el botón SOS llama directo.</li>
        </ul>
        <div><button class="btn" type="button" data-accion="ver-reglas">Ver las reglas de la cuadra</button></div>
        ${docEnlacesHtml()}</section>
      ${entradasDe('ayuda').length ? `<ul class="entradas">${entradasDe('ayuda').map(entradaHtml).join('')}</ul>` : ''}`;
  }

  // ---------- SOS ----------
  let antesDeHoja = null;
  let trasAceptar = null;
  // Mientras la hoja está abierta, lo de atrás queda inerte: el foco no se escapa.
  const fondoDeHoja = () => $$('.saltar, .app, .nav, .bienvenida');
  let hojaNum = 0;
  function abrirHoja(html) {
    hojaNum++;
    if ($('#velo').classList.contains('oculto')) antesDeHoja = document.activeElement;
    trasAceptar = null;
    $('#hoja').innerHTML = html;
    $('#velo').classList.remove('oculto');
    $('#hoja').scrollTop = 0;
    document.body.style.overflow = 'hidden';
    fondoDeHoja().forEach((el) => { el.inert = true; });
    ($('#hoja [data-primero]') || $('#hoja a, #hoja button'))?.focus();
  }
  function cerrarHoja() {
    if ($('#velo').classList.contains('oculto')) return;
    trasAceptar = null;
    $('#velo').classList.add('oculto');
    document.body.style.overflow = '';
    // Con la bienvenida abierta, la app sigue tapada.
    const tapada = $('.bienvenida');
    if (tapada) document.body.style.overflow = 'hidden';
    fondoDeHoja().forEach((el) => { el.inert = !!tapada && el !== tapada; });
    (antesDeHoja?.isConnected && antesDeHoja !== document.body ? antesDeHoja : $('#vista'))?.focus({ preventScroll: true });
  }
  function smsHref(p) {
    const fonos = estado.contactos.map((c) => c.fono.replace(/[^\d+]/g, '')).join(',');
    const donde = p && p.fuente === 'gps' ? ` ${edadLugar(p) ? 'Mi última ubicación conocida, de ' + edadLugar(p) : 'Estoy aquí'}: https://www.openstreetmap.org/?mlat=${p.lat.toFixed(5)}&mlon=${p.lon.toFixed(5)}#map=18/${p.lat.toFixed(5)}/${p.lon.toFixed(5)}` : '';
    return `sms:${fonos}?body=${encodeURIComponent(`Necesito ayuda.${donde} (enviado con SOSpechoso)`)}`;
  }
  async function abrirSos() {
    const n = estado.contactos.length;
    abrirHoja(`<header><h2 id="hoja-titulo">¿Qué necesitas?</h2><button class="btn icono" type="button" data-cerrar aria-label="Cerrar">${ic('i-x')}</button></header>
      <div class="llamadas"><a class="llamada principal" data-primero href="tel:133"><span class="numero">133</span><span><span class="quien">Carabineros</span><span class="cuando">Delito en curso o peligro</span></span>${ic('i-fono')}</a>
        ${llamadaHtml('131')}${llamadaHtml('132')}</div>
      <div class="donde"><b>Dile al 133 dónde estás</b><span class="coords" id="coords">Buscando tu ubicación…</span>
        <span class="suave chico">El 133 no ve tu ubicación: léela o di dos calles cercanas.</span></div>
      ${n ? `<a class="btn grande" id="sms" href="${smsHref(estado.posicion)}">${ic('i-mensaje')}Avisar a ${plural(n, 'contacto de confianza', 'contactos de confianza')}</a>
        <p class="suave chico">Tu ubicación exacta va solo a tus contactos, no a SOSpechoso.</p>`
        : `<p class="suave">Agrega contactos de confianza en <a href="#yo" data-cerrar>Yo</a> para avisarles con un toque.</p>`}`);
    puente.emitir('sos', $('#hoja'));
    const mostrar = (p) => {
      const coords = $('#coords');
      if (coords) coords.textContent = p.fuente !== 'gps' ? 'No pudimos ubicarte. Di la calle, el número y dos calles cercanas.'
        : `${p.lat.toFixed(5)}, ${p.lon.toFixed(5)} (${margenTxt(p) || 'aproximada'})${edadLugar(p) || margen(p) > 150 ? '. Puede estar corrida: di dos calles cercanas.' : ''}`;
      const sms = $('#sms');
      if (sms) sms.href = smsHref(p);
    };
    mostrar(await ubicar({ forzar: true, emergencia: true, alMejorar: (x) => mostrar({ ...x, fuente: 'gps' }) }));
  }

  // ---------- reglas, denuncias y bloqueos ----------
  const aceptoTerminos = () => guardado.leer('terminos', null) === VERSION_TERMINOS;
  function reglasHtml() {
    return `<ol class="reglas">
      <li><b>Conductas, no personas.</b><span>Cuenta qué pasa, no cómo es alguien: nada de rasgos, ropa, piel ni nacionalidad.</span></li>
      <li><b>Nada de funas ni justicia por mano propia.</b><span>No publiques para exponer, amenazar ni llamar a castigar a nadie.</span></li>
      <li><b>En peligro, primero el 133.</b><span>La app no reemplaza a Carabineros, al SAMU ni a Bomberos. <a href="tel:133">Llamar al 133</a></span></li>
      <li><b>Ubicación aproximada y datos mínimos.</b><span>Tu ubicación llega redondeada a unos 100 m. No guardamos tu nombre, tu correo ni tu número.</span></li>
      <li><b>Puedes borrar todo cuando quieras.</b><span>En Yo, con Borrar mis datos.</span></li>
    </ol>`;
  }
  function docEnlacesHtml() {
    return `<ul class="doc-enlaces">
      <li><a href="privacidad.html">${ic('i-escudo')}<span><b>Política de privacidad</b><span class="suave chico">Qué guardamos, para qué y por cuánto tiempo.</span></span>${ic('i-sigue')}</a></li>
      <li><a href="terminos.html">${ic('i-documento')}<span><b>Términos de uso</b><span class="suave chico">Las reglas para publicar y cómo se modera.</span></span>${ic('i-sigue')}</a></li>
    </ul>
    <p class="firma-vt">Software mantenido por la comunidad. Hecho con cariño en Chile por <a href="https://vigoris.tech" rel="noopener">Vigoris Tech</a> <button class="firma-quiltro" type="button" data-accion="vt-saludo" aria-label="Saludar al quiltro">${quiltro('duerme')}</button></p>`;
  }
  function abrirTerminos({ alPublicar = false } = {}) {
    const listo = aceptoTerminos();
    const intro = alPublicar
      ? `<p class="franja-aviso">${ic('i-info')}<span>Para publicar, primero acepta las reglas. Son cinco y se leen en un minuto.</span></p>`
      : `<p class="suave">${listo ? 'Ya las aceptaste. Aquí están para cuando quieras repasarlas.' : 'Cinco reglas para que la app ayude y no asuste. Puedes mirar sin aceptarlas; para publicar, sí.'}</p>`;
    const pie = listo
      ? `<div><button class="btn grande" type="button" data-cerrar>Volver</button></div>`
      : `<div class="acciones apiladas"><button class="btn primario grande" type="button" data-accion="aceptar-terminos">${ic('i-check')}Acepto</button>
          <button class="enlace" type="button" data-cerrar>${alPublicar ? 'Ahora no' : 'Ahora no, solo quiero mirar'}</button></div>`;
    abrirHoja(`<header><h2 id="hoja-titulo" tabindex="-1" data-primero>Las reglas de la cuadra</h2><button class="btn icono" type="button" data-cerrar aria-label="Cerrar">${ic('i-x')}</button></header>
      ${intro}${reglasHtml()}
      <p class="chico">Para mayores de 18 años. Todo el detalle en los <a href="terminos.html">términos de uso</a> y la <a href="privacidad.html">política de privacidad</a>.</p>
      ${pie}`);
  }
  function aceptarTerminos() {
    guardado.escribir('terminos', VERSION_TERMINOS);
    guardado.escribir('terminosFecha', new Date().toISOString());
    const seguir = trasAceptar;
    cerrarHoja();
    if (seguir) seguir();
    else tostada('Gracias. Ya puedes avisar cuando lo necesites.');
  }

  function abrirOpciones(id) {
    const a = estado.avisos.find((x) => x.id === id);
    if (!a || a.mio) return;
    const c = CAT[a.categoria] || CAT.otro;
    const meta = [distancia(a.distancia_m), hace(estado.ahora - a.creado)].filter(Boolean).join(' · ');
    const denuncia = estado.denunciados.includes(id)
      ? `<p class="franja-aviso">${ic('i-check')}<span>Ya denunciaste este aviso. Gracias por cuidar la cuadra.</span></p>`
      : `<form id="form-denuncia" class="seccion" data-id="${a.id}" novalidate>
          <fieldset class="motivos" aria-describedby="denuncia-ayuda">
            <legend>Denunciar este aviso</legend>
            <p class="suave" id="denuncia-ayuda">Elige el motivo. Nadie sabrá que fuiste tú.</p>
            ${MOTIVOS_DENUNCIA.map(([clave, titulo, detalle]) => `<label class="opcion"><input type="radio" name="motivo" value="${clave}"><span><b>${titulo}</b><span class="suave">${detalle}</span></span></label>`).join('')}
            <p class="error-campo" id="denuncia-error" role="alert"></p>
          </fieldset>
          <button class="btn primario grande" type="submit">${ic('i-bandera')}Enviar denuncia</button>
          <p class="suave chico">Si 3 vecinos distintos lo denuncian, el aviso se oculta para todos y queda en revisión.</p>
        </form>`;
    abrirHoja(`<header><h2 id="hoja-titulo" tabindex="-1" data-primero>¿Algo anda mal con este aviso?</h2><button class="btn icono" type="button" data-cerrar aria-label="Cerrar">${ic('i-x')}</button></header>
      <div class="hoja-aviso fam-${c.familia}"><span class="disco">${ic(c.icono)}</span>
        <div><b>${esc(a.nombre)}</b><span class="suave chico num">${esc(meta)}</span><p class="texto">${esc(a.texto)}</p></div></div>
      ${denuncia}
      <section class="seccion aparte">
        <p class="suave">¿Prefieres no ver lo que publica quien escribió este aviso? Esa persona no se entera.</p>
        <div><button class="btn" type="button" data-accion="bloquear" data-id="${a.id}">${ic('i-no-ver')}No ver avisos de esta persona</button></div>
        <p class="error-campo" id="bloqueo-error" role="alert"></p>
      </section>`);
  }
  const errorRed = (e) => (e.sinRed ? 'Sin conexión. Inténtalo cuando vuelva la señal.' : e.message);
  async function enviarDenuncia(form) {
    const id = Number(form.dataset.id);
    const motivo = form.elements.motivo.value;
    const error = $('#denuncia-error');
    if (!motivo) {
      error.textContent = 'Elige un motivo para enviar la denuncia.';
      form.querySelector('input[name="motivo"]')?.focus();
      return;
    }
    const boton = form.querySelector('[type="submit"]');
    boton.classList.add('cargando');
    boton.disabled = true;
    try {
      await api(`/incidentes/${id}/denuncias`, { metodo: 'POST', cuerpo: { motivo }, auth: true });
      estado.denunciados = [id, ...estado.denunciados.filter((x) => x !== id)].slice(0, 100);
      guardado.escribir('denunciados', estado.denunciados);
      cerrarHoja();
      tostada('Gracias. Recibimos tu denuncia y nadie sabrá que fuiste tú.');
    } catch (e) {
      boton.classList.remove('cargando');
      boton.disabled = false;
      error.textContent = errorRed(e);
    }
  }
  async function bloquear(boton) {
    const id = Number(boton.dataset.id);
    boton.classList.add('cargando');
    boton.disabled = true;
    try {
      await api('/bloqueos', { metodo: 'POST', cuerpo: { incidente: id }, auth: true });
      estado.avisos = estado.avisos.filter((a) => a.id !== id);
      if (conAvisos()) repintar();
      cerrarHoja();
      tostada('Listo. Ya no verás avisos de esta persona.');
      cargarCerca();
    } catch (e) {
      boton.classList.remove('cargando');
      boton.disabled = false;
      $('#bloqueo-error').textContent = errorRed(e);
    }
  }

  // ---------- en vivo ----------
  let fuenteVivo = null;
  let intentoVivo = 0;
  let relojVivo = 0;
  function conectarVivo() {
    clearTimeout(relojVivo);
    fuenteVivo?.close();
    const p = estado.posicion;
    if (!p || !window.EventSource) return;
    const q = redondo(p);
    fuenteVivo = new EventSource(`${servidor()}/api/v1/eventos?lat=${q.lat}&lon=${q.lon}&radio=${estado.ajustes.radio}`);
    const mia = fuenteVivo;
    mia.onopen = () => {
      if (intentoVivo) cargarCerca(); // lo que pasó mientras estaba cortado
      intentoVivo = 0;
    };
    // El navegador reintenta los cortes de red, pero se rinde si el servidor responde
    // con error (al reiniciarse o estar lleno). El azar evita que vuelvan todos juntos.
    mia.onerror = () => {
      if (mia !== fuenteVivo || mia.readyState !== 2) return;
      intentoVivo += 1;
      relojVivo = setTimeout(conectarVivo, Math.min(120000, 2000 * 2 ** Math.min(intentoVivo, 6)) * (0.5 + Math.random() / 2));
    };
    // El SSE no lleva token: antes de alertar, la lista filtrada del servidor
    // confirma que el aviso no es de alguien que bloqueaste. Sin red, alerta igual.
    const porAvisar = new Map();
    const manejar = (ev) => {
      let d;
      try { d = JSON.parse(ev.data); } catch { return; }
      if (d.aviso) porAvisar.set(d.incidente.id, d.incidente);
      clearTimeout(manejar.t);
      manejar.t = setTimeout(async () => {
        const cargo = await cargarCerca({ llega: d.tipo === 'nuevo' ? d.incidente.id : null });
        for (const [id, inc] of porAvisar) if (!cargo || estado.avisos.some((a) => a.id === id)) alertar(inc);
        porAvisar.clear();
      }, 250 + Math.random() * 750); // repartido: muchos vecinos reciben el aviso a la vez
    };
    fuenteVivo.addEventListener('nuevo', manejar);
    fuenteVivo.addEventListener('actualizado', manejar);
  }
  function cupoDelDia() {
    const hoy = new Date().toISOString().slice(0, 10);
    if (estado.conteoDia.dia !== hoy) estado.conteoDia = { dia: hoy, n: 0 };
    if (estado.conteoDia.n >= 3) return false;
    estado.conteoDia.n += 1;
    guardado.escribir('conteoDia', estado.conteoDia);
    return true;
  }
  function alertar(inc) {
    if (estado.misAvisos.includes(inc.id)) return;
    const politica = puente.politicaAlerta?.(inc); // módulo mapa: perfil, horario tranquilo y tus líneas
    if (politica === false) return;
    if (politica === undefined && ((estado.ajustes.soloUrgentes && !inc.urgente) || (!inc.urgente && !cupoDelDia()))) return;
    const titulo = `${inc.nombre} ${distancia(inc.distancia_m)}`;
    const cuerpo = inc.urgente ? 'No salgas a enfrentar a nadie. Si hay peligro, llama al 133.' : inc.texto;
    tostada(`${titulo}: ${ETIQUETAS[inc.estado]}`);
    if (!sinMovimiento()) navigator.vibrate?.(inc.urgente ? [180, 90, 180] : 60);
    notificar(titulo, cuerpo);
    puente.emitir('alerta', { titulo, cuerpo, urgente: !!inc.urgente });
    estado.notificados[inc.id] = { t: Date.now(), nombre: inc.nombre };
    guardado.escribir('notificados', estado.notificados);
  }
  function revisarYaPaso() {
    let cambio = false;
    for (const [id, n] of Object.entries(estado.notificados)) {
      const a = estado.avisos.find((x) => x.id === Number(id));
      if (a && !ACTIVOS.has(a.estado)) {
        notificar(`Ya pasó: ${n.nombre}`, a.estado === 'descartado' ? 'Los vecinos lo marcaron como falsa alarma.' : 'El aviso se cerró.');
        delete estado.notificados[id];
        cambio = true;
      } else if (Date.now() - n.t > 2 * 86400e3) {
        delete estado.notificados[id];
        cambio = true;
      }
    }
    if (cambio) guardado.escribir('notificados', estado.notificados);
  }
  async function notificar(title, body) {
    try {
      if (enTauri) { await invocar('plugin:notification|notify', { options: { title, body } }); return; }
      if ('Notification' in window && Notification.permission === 'granted' && document.visibilityState !== 'visible') new Notification(title, { body, icon: 'icono.svg' });
    } catch { /* sin permiso */ }
  }

  // ---------- pendientes sin señal ----------
  let enviando = false;
  async function enviarPendientes() {
    if (enviando || !estado.pendientes.length) return;
    enviando = true;
    const quedan = [];
    for (const p of estado.pendientes) {
      const c = CAT[p.cuerpo.categoria];
      if (Date.now() - p.t > (c?.urgente ? 30 * 60e3 : 24 * 3600e3)) {
        tostada(c?.urgente ? 'Una alerta guardada venció a los 30 minutos y no se envió. Si sigue pasando, avisa de nuevo.' : 'Un aviso guardado quedó muy viejo y no se envió.');
        continue;
      }
      if (p.cuenta && !puente.cuenta?.yo()) { quedan.push(p); continue; }
      try {
        const r = await api('/reportes', { metodo: 'POST', cuerpo: p.cuerpo, auth: true });
        registrarMio(r.incidente.id);
      } catch (e) {
        if (e.datos?.detalle?.codigo === 'cuenta_requerida') quedan.push({ ...p, cuenta: true });
        else if (e.sinRed || e.estado === 429 || e.estado >= 500) quedan.push(p);
      }
    }
    const enviados = estado.pendientes.length - quedan.length;
    estado.pendientes = quedan;
    guardado.escribir('pendientes', quedan);
    enviando = false;
    pintarPendientes();
    if (enviados && conAvisos()) cargarCerca();
  }

  // ---------- tostada ----------
  let relojTostada = 0;
  function tostada(texto) {
    const t = $('#tostada');
    t.textContent = texto;
    t.classList.remove('oculto');
    clearTimeout(relojTostada);
    relojTostada = setTimeout(() => t.classList.add('oculto'), 4200);
  }

  // ---------- ajustes ----------
  const mqMovimiento = matchMedia('(prefers-reduced-motion: reduce)');
  function aplicarAjustes() {
    const raiz = document.documentElement;
    const a = estado.ajustes;
    raiz.dataset.letra = a.letra || (a.letraGrande ? 'grande' : 'normal');
    // Sin elegir nada, el contraste sigue al sistema.
    raiz.dataset.contraste = (a.contraste ?? matchMedia('(prefers-contrast: more)').matches) ? 'alto' : 'normal';
    raiz.toggleAttribute('data-facil', !!a.facil);
    raiz.toggleAttribute('data-botones', !!a.botones);
    const m = estado.ajustes.movimiento || 'sistema';
    document.documentElement.dataset.mov = m === 'sistema' ? (mqMovimiento.matches ? 'suave' : 'pleno') : m;
  }
  mqMovimiento.addEventListener?.('change', () => aplicarAjustes());
  function guardarAjustes() {
    guardado.escribir('ajustes', estado.ajustes);
    aplicarAjustes();
    puente.emitir('ajustes', estado.ajustes);
  }
  async function cargarCategorias() {
    try {
      // Sin red, la APK las saca de sospechoso-core.
      const lista = await api('/categorias').catch((e) => (enTauri ? invocar('categorias') : Promise.reject(e)));
      for (const c of lista) {
        const local = CAT[c.clave];
        if (!local) continue;
        Object.assign(local, { nombre: c.nombre, familia: c.familia, urgente: c.urgente, instante: c.avisa_al_instante, numeros: c.numeros.map((n) => n.numero) });
        for (const n of c.numeros) NUMEROS[n.numero] = [n.nombre, n.cuando];
      }
    } catch { /* usamos el respaldo */ }
  }

  // ---------- eventos ----------
  let confirmaBorrar = false;
  async function alClic(e) {
    if (performance.now() - ultimoArrastre < 350) return; // soltar un arrastre no es un toque
    if (e.target.id === 'velo') { cerrarHojaAnimada(); return; }
    const t = e.target.closest('[data-voto],[data-compartir],[data-opciones],[data-cat],[data-accion],[data-radio],[data-quitar],[data-unir],[data-cerrar],[data-ver],[data-filtro],[data-movimiento]');
    if (!t) return;
    if (t.dataset.ver) { abrirAvisoAnimado(Number(t.dataset.ver), t); return; }
    if (t.dataset.movimiento) {
      estado.ajustes.movimiento = t.dataset.movimiento;
      guardarAjustes();
      $$('[data-movimiento]').forEach((x) => x.setAttribute('aria-pressed', String(x === t)));
      return;
    }
    if (t.dataset.filtro !== undefined) {
      estado.filtro = t.dataset.filtro || null;
      repintar();
      return;
    }
    const b = estado.borrador;
    if (t.dataset.cerrar !== undefined) { cerrarHojaAnimada(); return; }
    if (t.dataset.voto) return votar(t);
    if (t.dataset.compartir) return compartir(Number(t.dataset.compartir));
    if (t.dataset.opciones) return abrirOpciones(Number(t.dataset.opciones));
    if (t.dataset.cat) { b.categoria = t.dataset.cat; b.paso = 2; b.unirA = null; pintarAvisar(); $('#vista').focus(); return; }
    if (t.dataset.unir) { const id = Number(t.dataset.unir); b.unirA = b.unirA === id ? null : id; pintarMismos(); return; }
    if (t.dataset.radio) {
      estado.ajustes.radio = Number(t.dataset.radio);
      guardarAjustes();
      $$('[data-radio]').forEach((x) => x.setAttribute('aria-pressed', String(x === t)));
      estado.avisos = [];
      conectarVivo();
      pintarLugar();
      centrarMapa();
      if (conAvisos()) cargarCerca();
      return;
    }
    if (t.dataset.quitar) {
      estado.contactos.splice(Number(t.dataset.quitar), 1);
      guardado.escribir('contactos', estado.contactos);
      $('#contactos').outerHTML = contactosHtml();
      return;
    }
    switch (t.dataset.accion) {
      case 'reintentar': render(estado.vista); break;
      case 'si-aqui': marcarPosicion(estado.posicion); tostada('Listo: guardamos este punto.'); break;
      case 'ubicarme': {
        t.classList.add('cargando');
        const p = await ubicar({ forzar: true, soltar: true });
        if (p.fuente !== 'gps') tostada('No pudimos leer tu ubicación. Revisa el permiso o márcala en el mapa.');
        refrescarLugar();
        if (t.isConnected && t.closest('#hoja')) abrirLugar(); else t.classList.remove('cargando');
        break;
      }
      case 'sin-categoria': b.categoria = null; b.paso = 2; pintarAvisar(); $('#texto')?.focus(); break;
      case 'cambiar-cat': b.paso = 1; pintarAvisar(); break;
      case 'atras': b.paso = Math.max(1, b.paso - 1); pintarAvisar(); break;
      case 'ordenar': ordenar(t); break;
      case 'usar-propuesta':
        if (b.propuesta) {
          b.texto = b.propuesta.texto;
          b.categoria = b.propuesta.categoria;
          b.propuesta = null;
          pintarAvisar();
        }
        break;
      case 'descartar-propuesta': b.propuesta = null; $('#propuesta').innerHTML = ''; break;
      case 'a-publicar': aPublicar(); break;
      case 'gruesa': b.gruesa = true; publicar($('[data-accion="publicar"]')); break;
      case 'publicar': publicar(t); break;
      case 'aceptar-terminos': aceptarTerminos(); break;
      case 'ver-reglas': abrirTerminos(); break;
      case 'ver-niveles': abrirNiveles(); break;
      case 'centrar': {
        const p = await ubicar({ forzar: true });
        tostada(p.fuente === 'gps' ? 'Mapa centrado en ti.' : 'No pudimos leer tu ubicación. Revisa el permiso en el teléfono.');
        pintarLugar();
        centrarMapa();
        cargarCerca();
        break;
      }
      case 'panel': {
        fijarPanel($('#panel-cerca').dataset.abierto !== '1');
        break;
      }
      case 'ver-familia': estado.filtro = t.dataset.dato || null; ir('mapa'); break;
      case 'invitar': invitar(); break;
      case 'lugar': abrirLugar(); break;
      case 'bloquear': bloquear(t); break;
      case 'notificaciones': {
        let ok = false;
        try {
          if (enTauri) ok = (await invocar('plugin:notification|request_permission')) === 'granted';
          else if ('Notification' in window) ok = (await Notification.requestPermission()) === 'granted';
        } catch { /* sin soporte */ }
        t.textContent = ok ? 'Activadas' : 'No disponibles';
        t.setAttribute('aria-pressed', String(ok));
        break;
      }
      case 'guardar-servidor': {
        const val = $('#srv').value.trim();
        if (val && !/^https?:\/\//.test(val)) { tostada('La dirección debe empezar con http:// o https://'); break; }
        // La APK solo permite http:// hacia el computador de desarrollo (CSP y network_security_config).
        if (val && enTauri && !/^(https:\/\/|http:\/\/(10\.0\.2\.2|127\.0\.0\.1):8080(\/|$))/.test(val)) { tostada('En la app, la dirección debe empezar con https://'); break; }
        guardado.escribir('servidor', val);
        guardado.escribir('token', null);
        tostada('Servidor guardado.');
        conectarVivo();
        break;
      }
      case 'borrar':
        if (!confirmaBorrar) {
          confirmaBorrar = true;
          t.textContent = '¿Seguro? Toca otra vez';
          setTimeout(() => { confirmaBorrar = false; if (t.isConnected) t.textContent = 'Borrar'; }, 5000);
          break;
        }
        // Si el servidor no pudo, no se borra lo local: sin el código ya no habría cómo pedirlo de nuevo.
        try { if (guardado.leer('token', null)) await api('/dispositivos/yo', { metodo: 'DELETE', auth: true }); } catch (err) {
          confirmaBorrar = false;
          t.textContent = 'Borrar';
          tostada(err.sinRed ? 'Sin conexión no podemos borrar lo del servidor. Inténtalo con internet.' : err.message);
          break;
        }
        try { Object.keys(localStorage).filter((k) => k.startsWith('sosp.')).forEach((k) => localStorage.removeItem(k)); } catch { /* nada */ }
        location.hash = 'mapa';
        location.reload();
        break;
      default: puente.acciones[t.dataset.accion]?.(t, e); break;
    }
  }
  function alCambiar(e) {
    if (e.target.name === 'motivo' && $('#denuncia-error')) $('#denuncia-error').textContent = '';
    const k = e.target.dataset.ajuste;
    if (!k) return;
    estado.ajustes[k] = e.target.checked;
    guardarAjustes();
  }
  function alEnviar(e) {
    if (e.target.id === 'form-denuncia') { e.preventDefault(); enviarDenuncia(e.target); return; }
    if (e.target.id !== 'form-contacto') return;
    e.preventDefault();
    const nombre = e.target.nombre.value.trim();
    const fono = e.target.fono.value.trim();
    if (!nombre || fono.replace(/\D/g, '').length < 8) { tostada('Revisa el nombre y el teléfono.'); return; }
    estado.contactos.push({ nombre, fono });
    guardado.escribir('contactos', estado.contactos);
    $('#contactos').outerHTML = contactosHtml();
    tostada(`${nombre} quedó como contacto de confianza.`);
  }

  // ---------- puente para módulos ----------
  // Los archivos de web/modulos/ se cargan antes que este y dejan su función en
  // window.SOSP_MODULOS. Aquí reciben el puente, antes de la primera pantalla:
  // pueden agregar vistas (puente.vistas), acciones para data-accion="..."
  // (puente.acciones) y oyentes (puente.oir('cerca' | 'vivo' | 'vista', fn)).
  const oyentes = {};
  const puente = {
    $, $$, esc, ic, api, ubicar, estado, guardado, enTauri, invocar, CAT, CATS, FAMILIAS, NOMBRE_FAM, NUMEROS,
    abrirHoja, cerrarHoja, tostada, render, ir, servidor, plural, distancia, rumbo, hora, redondo, cuerpoVoto, radioTxt, estacionHtml,
    accionesHtml, errorHtml, llamadaHtml, notificar, smsHref, quiltro,
    vistas: VISTAS,
    acciones: {},
    // Tarjetas en Comunidad, Yo o Ayuda: { donde, id, titulo, texto, icono, href | accion, familia, orden }.
    entradas,
    // Instancia de MapLibre del inicio (también llega con oir('mapa')).
    mapa: null,
    abrirAviso, repintar, centrarMapa, token, marcarPosicion, margenTxt, edadLugar, guardarBorrador, enviarPendientes, matrizHtml, guardarAjustes, marcarNav, sinMovimiento, enMano, marcaConCuenta,
    // Promesas que la pantalla de carga espera (con tope) antes de abrirse.
    esperas: [],
    oir(evento, fn) { (oyentes[evento] ||= []).push(fn); },
    emitir(evento, datos) { (oyentes[evento] || []).forEach((fn) => { try { fn(datos); } catch (err) { console.error(err); } }); },
  };
  (window.SOSP_MODULOS || []).forEach((m) => { try { m(puente); } catch (err) { console.error('módulo', err); } });
  window.SOSP = puente;

  // ---------- arranque ----------
  function medirBarras() {
    const raiz = document.documentElement.style;
    const medir = () => {
      raiz.setProperty('--alto-barra', $('.barra').offsetHeight + 'px');
      raiz.setProperty('--alto-nav', (matchMedia('(min-width: 1024px)').matches ? 0 : $('.nav').offsetHeight) + 'px');
      mapaUI.mapa?.resize();
      ajustarMargenMapa();
    };
    medir();
    if (window.ResizeObserver) { const ro = new ResizeObserver(medir); ro.observe($('.barra')); ro.observe($('.nav')); }
    window.addEventListener('resize', medir);
  }
  // La pantalla de carga viene escrita en index.html y muestra el avance real: cuenta, avisos y
  // cada cuadro del mapa. Se abre cuando el mapa terminó de dibujarse. Nadie queda encerrado:
  // a los 5 s se ofrece entrar igual y a los 20 s se abre sola.
  const carga = {
    caja: $('#carga'), hecho: 0, cuenta: false, avisos: false, estilo: false, pedidos: new Set(), listos: new Set(), mapaOk: false,
    pintar() {
      if (!this.caja) return;
      const pide = this.conMapa;
      const cuadros = this.estilo ? this.listos.size / Math.max(8, this.pedidos.size) : 0;
      let n = 5 + (this.cuenta ? 15 : 0) + (this.avisos || !pide ? 15 : 0);
      n += pide ? (this.estilo ? 15 : 0) + Math.min(1, cuadros) * 45 : 60;
      if (this.mapaOk || !pide) n = (this.cuenta && (this.avisos || !pide)) ? 100 : Math.max(n, 80);
      else n = Math.min(n, 96);
      this.hecho = Math.max(this.hecho, Math.round(n));
      const via = $('.carga-via', this.caja);
      via.setAttribute('aria-valuenow', this.hecho);
      $('.carga-riel', via).style.transform = 'scaleX(' + this.hecho / 100 + ')';
      // cada estación se enciende cuando la línea ya llegó a ella, no antes
      const van = this.hecho;
      const encender = () => $$('i', via).forEach((el, k) => { if (van >= k * 25) el.classList.add('lista'); });
      if (sinMovimiento()) encender(); else setTimeout(encender, 250);
      $('.carga-n', this.caja).textContent = this.hecho + ' %';
      const paso = this.hecho >= 100 ? 'Listo' : !this.cuenta && !this.estilo ? 'Abriendo tu barrio' : pide && !this.mapaOk ? (this.estilo ? 'Dibujando tus calles' : 'Buscando el mapa') : 'Buscando tu cuadra';
      const txt = $('.carga-paso', this.caja);
      if (txt.textContent !== paso) txt.textContent = paso;
      if (this.hecho >= 100) this.fin?.();
    },
    // Llamado al crear el mapa: cuenta cuadros pedidos y dibujados.
    seguir(mapa) {
      if (!this.caja) return;
      const clave = (e) => e.sourceId + '/' + e.tile.tileID.key;
      const pedir = (e) => { if (e.tile) { this.pedidos.add(clave(e)); this.pintar(); } };
      const llegar = (e) => { if (e.tile) { this.pedidos.add(clave(e)); this.listos.add(clave(e)); this.pintar(); } };
      mapa.on('sourcedataloading', pedir);
      mapa.on('sourcedata', llegar);
      mapa.once('style.load', () => { this.estilo = true; this.pintar(); });
      this.soltar = () => { mapa.off('sourcedataloading', pedir); mapa.off('sourcedata', llegar); };
    },
    mapaListo() {
      this.mapaOk = true;
      this.pintar();
      // La ubicación puede tardar o estar esperando permiso: con el mapa listo no se hace esperar más.
      setTimeout(() => { this.avisos = true; this.pintar(); }, 1500);
    },
  };
  async function abrirPuerta() {
    const caja = carga.caja;
    if (!caja) return;
    caja.classList.add('viva');
    carga.conMapa = estado.vista === 'mapa';
    const dormir = (ms) => new Promise((r) => setTimeout(r, ms));
    const listo = new Promise((ok) => { carga.fin = ok; });
    Promise.allSettled(puente.esperas).then(() => { carga.cuenta = true; carga.pintar(); });
    puente.oir('avisos', () => { carga.avisos = true; carga.pintar(); });
    carga.pintar();
    const igual = $('.carga-igual', caja);
    const entrar = new Promise((ok) => igual.addEventListener('click', ok, { once: true }));
    const ofrecer = setTimeout(() => { igual.hidden = false; }, 5000);
    await Promise.race([Promise.all([listo, dormir(sinMovimiento() ? 400 : 1100)]), entrar, dormir(20000)]);
    clearTimeout(ofrecer);
    carga.soltar?.();
    // Deja ver el «100 %» un instante antes de abrir.
    if (carga.hecho >= 100) await dormir(sinMovimiento() ? 120 : 420);
    caja.classList.add('se-va');
    await dormir(sinMovimiento() ? 240 : 620);
    caja.remove();
    carga.caja = null;
    puente.emitir('listo');
    // Si la ubicación llegó después que el mapa, el mapa va hacia ella.
    if (!estado.posicion) ubicar().then((p) => { if (p.fuente === 'gps') { pintarLugar(); centrarMapa(); } });
  }
  function iniciar() {
    aplicarAjustes();
    recuperarBorrador();
    $('.marca-quiltro').innerHTML = quiltro('duerme');
    $('.palabra').innerHTML = matrizHtml('SOSpechoso', { fondo: false, rojas: 3 });
    encender($('.palabra'));
    matrizar();
    new MutationObserver(matrizar).observe(document.body, { childList: true, subtree: true });
    $('#boton-sos').addEventListener('click', abrirSos);
    window.addEventListener('hashchange', () => {
      const hacia = location.hash.slice(1);
      transicion(tipoVista(estado.vista, hacia), () => { cerrarHoja(); render(hacia); });
    });
    document.addEventListener('click', alClic);
    document.addEventListener('input', alEscribir);
    document.addEventListener('change', alCambiar);
    document.addEventListener('submit', alEnviar);
    document.addEventListener('keydown', (e) => { if (e.key === 'Escape') cerrarHoja(); });
    window.addEventListener('online', () => { enviarPendientes(); conectarVivo(); });
    document.fonts?.ready.then(() => requestAnimationFrame(dibujarVia));
    setInterval(() => {
      if (document.visibilityState !== 'visible') return;
      enviarPendientes();
      if (conAvisos()) cargarCerca();
    }, 60000);
    render(location.hash.slice(1) || 'mapa', { foco: false });
    cargarCategorias();
    enviarPendientes();
    ubicacionSilenciosa().then(() => {
      conectarVivo();
      if (conAvisos() && estado.posicion?.fuente === 'gps') cargarCerca();
    });
    if (!enTauri && 'serviceWorker' in navigator && window.isSecureContext) navigator.serviceWorker.register('sw.js').catch(() => {});
    pintarLugar();
    medirBarras();
    hojaArrastrable();
    abrirPuerta();
  }
  iniciar();
})();
