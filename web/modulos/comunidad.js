// Módulo comunidad: novedades de un aviso, «La vi» con mensaje privado a quien
// avisó, afiche de mascota con código QR, borrador de denuncia y código de afiche.
// Se registra antes de que arranque app.js. AGPL-3.0-or-later.
(function () {
  'use strict';

  // ---------- código QR propio (modo byte, niveles L/M/Q/H, versiones 1 a 40) ----------
  // Sigue la norma ISO/IEC 18004. Pruebas en pruebas/web/qr.test.mjs.
  const QR = (() => {
    const NIVEL = { L: [0, 1], M: [1, 0], Q: [2, 3], H: [3, 2] }; // [fila de tabla, bits de formato]
    const ECC_POR_BLOQUE = [
      [-1, 7, 10, 15, 20, 26, 18, 20, 24, 30, 18, 20, 24, 26, 30, 22, 24, 28, 30, 28, 28, 28, 28, 30, 30, 26, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
      [-1, 10, 16, 26, 18, 24, 16, 18, 22, 22, 26, 30, 22, 22, 24, 24, 28, 28, 26, 26, 26, 26, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28, 28],
      [-1, 13, 22, 18, 26, 18, 24, 18, 22, 20, 24, 28, 26, 24, 20, 30, 24, 28, 28, 26, 30, 28, 30, 30, 30, 30, 28, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
      [-1, 17, 28, 22, 16, 22, 28, 26, 26, 24, 28, 24, 28, 22, 24, 24, 30, 28, 28, 26, 28, 30, 24, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30, 30],
    ];
    const BLOQUES = [
      [-1, 1, 1, 1, 1, 1, 2, 2, 2, 2, 4, 4, 4, 4, 4, 6, 6, 6, 6, 7, 8, 8, 9, 9, 10, 12, 12, 12, 13, 14, 15, 16, 17, 18, 19, 19, 20, 21, 22, 24, 25],
      [-1, 1, 1, 1, 2, 2, 4, 4, 4, 5, 5, 5, 8, 9, 9, 10, 10, 11, 13, 14, 16, 17, 17, 18, 20, 21, 23, 25, 26, 28, 29, 31, 33, 35, 37, 38, 40, 43, 45, 47, 49],
      [-1, 1, 1, 2, 2, 4, 4, 6, 6, 8, 8, 8, 10, 12, 16, 12, 17, 16, 18, 21, 20, 23, 23, 25, 27, 29, 34, 34, 35, 38, 40, 43, 45, 48, 51, 53, 56, 59, 62, 65, 68],
      [-1, 1, 1, 2, 4, 4, 4, 5, 6, 8, 8, 11, 11, 16, 16, 18, 16, 19, 21, 25, 25, 25, 34, 30, 32, 35, 37, 40, 42, 45, 48, 51, 54, 57, 60, 63, 66, 70, 74, 77, 81],
    ];
    const modulosDatos = (v) => {
      let n = (16 * v + 128) * v + 64;
      if (v >= 2) {
        const a = Math.floor(v / 7) + 2;
        n -= (25 * a - 10) * a - 55;
        if (v >= 7) n -= 36;
      }
      return n;
    };
    const palabrasDatos = (v, f) => Math.floor(modulosDatos(v) / 8) - ECC_POR_BLOQUE[f][v] * BLOQUES[f][v];
    const bit = (x, i) => ((x >>> i) & 1) !== 0;

    // Cuerpo de Galois GF(256) con el polinomio 0x11D.
    function mult(x, y) {
      let z = 0;
      for (let i = 7; i >= 0; i--) {
        z = (z << 1) ^ ((z >>> 7) * 0x11d);
        z ^= ((y >>> i) & 1) * x;
      }
      return z;
    }
    function divisor(grado) {
      const r = new Array(grado).fill(0);
      r[grado - 1] = 1;
      let raiz = 1;
      for (let i = 0; i < grado; i++) {
        for (let j = 0; j < r.length; j++) {
          r[j] = mult(r[j], raiz);
          if (j + 1 < r.length) r[j] ^= r[j + 1];
        }
        raiz = mult(raiz, 0x02);
      }
      return r;
    }
    function resto(datos, div) {
      const r = div.map(() => 0);
      for (const b of datos) {
        const f = b ^ r.shift();
        r.push(0);
        div.forEach((c, i) => { r[i] ^= mult(c, f); });
      }
      return r;
    }
    function bitsFormato(formato, mascara) {
      const d = (formato << 3) | mascara;
      let r = d;
      for (let i = 0; i < 10; i++) r = (r << 1) ^ ((r >>> 9) * 0x537);
      return ((d << 10) | r) ^ 0x5412;
    }
    function bitsVersion(v) {
      let r = v;
      for (let i = 0; i < 12; i++) r = (r << 1) ^ ((r >>> 11) * 0x1f25);
      return (v << 12) | r;
    }
    function alineacion(v) {
      if (v === 1) return [];
      const n = Math.floor(v / 7) + 2;
      const paso = Math.floor((v * 8 + n * 3 + 5) / (n * 4 - 4)) * 2;
      const r = [6];
      for (let p = v * 4 + 10; r.length < n; p -= paso) r.splice(1, 0, p);
      return r;
    }
    const MASCARAS = [
      (x, y) => (x + y) % 2 === 0,
      (x, y) => y % 2 === 0,
      (x) => x % 3 === 0,
      (x, y) => (x + y) % 3 === 0,
      (x, y) => (Math.floor(x / 3) + Math.floor(y / 2)) % 2 === 0,
      (x, y) => ((x * y) % 2) + ((x * y) % 3) === 0,
      (x, y) => (((x * y) % 2) + ((x * y) % 3)) % 2 === 0,
      (x, y) => (((x + y) % 2) + ((x * y) % 3)) % 2 === 0,
    ];

    // Datos + corrección de errores, intercalados por bloque.
    function palabras(texto, v, f) {
      const bytes = Array.from(new TextEncoder().encode(texto));
      const cap = palabrasDatos(v, f) * 8;
      const bits = [];
      const poner = (x, n) => { for (let i = n - 1; i >= 0; i--) bits.push((x >>> i) & 1); };
      poner(4, 4);
      poner(bytes.length, v <= 9 ? 8 : 16);
      bytes.forEach((b) => poner(b, 8));
      poner(0, Math.min(4, cap - bits.length));
      poner(0, (8 - (bits.length % 8)) % 8);
      for (let p = 0xec; bits.length < cap; p ^= 0xec ^ 0x11) poner(p, 8);
      const datos = [];
      for (let i = 0; i < bits.length; i += 8) datos.push(bits.slice(i, i + 8).reduce((a, b) => (a << 1) | b, 0));
      const nb = BLOQUES[f][v];
      const ecc = ECC_POR_BLOQUE[f][v];
      const total = Math.floor(modulosDatos(v) / 8);
      const cortos = nb - (total % nb);
      const largoCorto = Math.floor(total / nb);
      const div = divisor(ecc);
      const bloques = [];
      for (let i = 0, k = 0; i < nb; i++) {
        const d = datos.slice(k, k + largoCorto - ecc + (i < cortos ? 0 : 1));
        k += d.length;
        const e = resto(d, div);
        if (i < cortos) d.push(0);
        bloques.push(d.concat(e));
      }
      const r = [];
      for (let i = 0; i < bloques[0].length; i++) {
        bloques.forEach((b, j) => { if (i !== largoCorto - ecc || j >= cortos) r.push(b[i]); });
      }
      return r;
    }

    function penalidad(m) {
      const n = m.length;
      let p = 0;
      let oscuros = 0;
      for (let eje = 0; eje < 2; eje++) {
        for (let i = 0; i < n; i++) {
          const fila = [];
          for (let j = 0; j < n; j++) fila.push(eje ? m[j][i] : m[i][j]);
          let corrida = 1;
          for (let j = 1; j <= n; j++) {
            if (j < n && fila[j] === fila[j - 1]) corrida++;
            else { if (corrida >= 5) p += corrida - 2; corrida = 1; }
          }
          const claro = (k) => k < 0 || k >= n || !fila[k];
          for (let j = 0; j + 7 <= n; j++) {
            if (fila[j] && !fila[j + 1] && fila[j + 2] && fila[j + 3] && fila[j + 4] && !fila[j + 5] && fila[j + 6]) {
              const antes = [1, 2, 3, 4].every((d) => claro(j - d));
              const despues = [7, 8, 9, 10].every((d) => claro(j + d));
              if (antes) p += 40;
              if (despues) p += 40;
            }
          }
        }
      }
      for (let y = 0; y < n; y++) {
        for (let x = 0; x < n; x++) {
          if (m[y][x]) oscuros++;
          if (x < n - 1 && y < n - 1 && m[y][x] === m[y][x + 1] && m[y][x] === m[y + 1][x] && m[y][x] === m[y + 1][x + 1]) p += 3;
        }
      }
      const total = n * n;
      p += (Math.ceil(Math.abs(oscuros * 20 - total * 10) / total) - 1) * 10;
      return p;
    }

    // Matriz de módulos (true = oscuro). Elige la versión más chica que alcance.
    function matriz(texto, nivel = 'M') {
      const [f, formato] = NIVEL[nivel] || NIVEL.M;
      const largo = new TextEncoder().encode(texto).length;
      let v = 1;
      while (v <= 40 && 4 + (v <= 9 ? 8 : 16) + largo * 8 > palabrasDatos(v, f) * 8) v++;
      if (v > 40) throw new Error('El texto no cabe en un código QR');
      const n = v * 4 + 17;
      const m = Array.from({ length: n }, () => new Array(n).fill(false));
      const fija = Array.from({ length: n }, () => new Array(n).fill(false));
      const poner = (x, y, oscuro) => { m[y][x] = oscuro; fija[y][x] = true; };
      for (let i = 0; i < n; i++) { poner(6, i, i % 2 === 0); poner(i, 6, i % 2 === 0); }
      for (const [cx, cy] of [[3, 3], [n - 4, 3], [3, n - 4]]) {
        for (let dy = -4; dy <= 4; dy++) {
          for (let dx = -4; dx <= 4; dx++) {
            const d = Math.max(Math.abs(dx), Math.abs(dy));
            const x = cx + dx;
            const y = cy + dy;
            if (x >= 0 && x < n && y >= 0 && y < n) poner(x, y, d !== 2 && d !== 4);
          }
        }
      }
      const al = alineacion(v);
      al.forEach((ax, i) => al.forEach((ay, j) => {
        if ((i === 0 && j === 0) || (i === 0 && j === al.length - 1) || (i === al.length - 1 && j === 0)) return;
        for (let dy = -2; dy <= 2; dy++) for (let dx = -2; dx <= 2; dx++) poner(ax + dx, ay + dy, Math.max(Math.abs(dx), Math.abs(dy)) !== 1);
      }));
      const formatear = (mascara) => {
        const b = bitsFormato(formato, mascara);
        for (let i = 0; i <= 5; i++) poner(8, i, bit(b, i));
        poner(8, 7, bit(b, 6));
        poner(8, 8, bit(b, 7));
        poner(7, 8, bit(b, 8));
        for (let i = 9; i < 15; i++) poner(14 - i, 8, bit(b, i));
        for (let i = 0; i < 8; i++) poner(n - 1 - i, 8, bit(b, i));
        for (let i = 8; i < 15; i++) poner(8, n - 15 + i, bit(b, i));
        poner(8, n - 8, true);
      };
      formatear(0);
      if (v >= 7) {
        const b = bitsVersion(v);
        for (let i = 0; i < 18; i++) {
          const a = n - 11 + (i % 3);
          const c = Math.floor(i / 3);
          poner(a, c, bit(b, i));
          poner(c, a, bit(b, i));
        }
      }
      const datos = palabras(texto, v, f);
      let i = 0;
      for (let der = n - 1; der >= 1; der -= 2) {
        if (der === 6) der = 5;
        for (let k = 0; k < n; k++) {
          for (let j = 0; j < 2; j++) {
            const x = der - j;
            const y = ((der + 1) & 2) === 0 ? n - 1 - k : k;
            if (!fija[y][x] && i < datos.length * 8) {
              m[y][x] = bit(datos[i >>> 3], 7 - (i & 7));
              i++;
            }
          }
        }
      }
      const enmascarar = (k) => {
        for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) if (!fija[y][x] && MASCARAS[k](x, y)) m[y][x] = !m[y][x];
      };
      let mejor = 0;
      let menor = Infinity;
      for (let k = 0; k < 8; k++) {
        enmascarar(k);
        formatear(k);
        const p = penalidad(m);
        if (p < menor) { menor = p; mejor = k; }
        enmascarar(k);
      }
      enmascarar(mejor);
      formatear(mejor);
      return m;
    }

    // SVG en blanco y negro puro con zona de silencio de 4 módulos.
    function svg(texto, { nivel = 'M', clase = '', etiqueta = '' } = {}) {
      const m = matriz(texto, nivel);
      const t = m.length + 8;
      let d = '';
      m.forEach((fila, y) => {
        for (let x = 0; x < fila.length; x++) {
          if (!fila[x]) continue;
          let l = 1;
          while (fila[x + l]) l++;
          d += 'M' + (x + 4) + ' ' + (y + 4) + 'h' + l + 'v1h-' + l + 'z';
          x += l - 1;
        }
      });
      const rol = etiqueta ? 'role="img" aria-label="' + etiqueta.replace(/"/g, '&quot;') + '"' : 'aria-hidden="true"';
      return '<svg class="' + clase + '" viewBox="0 0 ' + t + ' ' + t + '" ' + rol + ' shape-rendering="crispEdges"><rect width="' + t + '" height="' + t + '" fill="#fff"/><path d="' + d + '" fill="#000"/></svg>';
    }

    return { matriz, svg, interno: { mult, divisor, resto, bitsFormato, bitsVersion, alineacion, palabras, palabrasDatos } };
  })();

  // ---------- código corto del afiche: base 32 de Crockford + dígito verificador ----------
  const ALFABETO = '0123456789ABCDEFGHJKMNPQRSTVWXYZ';
  function codigoCorto(id) {
    let n = Math.floor(Number(id));
    if (!(n > 0)) return '';
    let s = '';
    while (n > 0) { s = ALFABETO[n % 32] + s; n = Math.floor(n / 32); }
    s = s.padStart(3, '0');
    let suma = 0;
    for (let i = 0; i < s.length; i++) suma += ALFABETO.indexOf(s[i]) * (2 * i + 1);
    return s + ALFABETO[suma % 32];
  }
  function leerCodigo(texto) {
    const s = String(texto || '').toUpperCase().replace(/[\s.·-]/g, '').replace(/O/g, '0').replace(/[IL]/g, '1').replace(/U/g, 'V');
    if (s.length < 4 || s.length > 9 || [...s].some((c) => !ALFABETO.includes(c))) return null;
    let id = 0;
    for (const c of s.slice(0, -1)) id = id * 32 + ALFABETO.indexOf(c);
    return id > 0 && codigoCorto(id) === s ? id : null;
  }

  // Para las pruebas (pruebas/web/qr.test.mjs).
  window.SOSP_QR = { QR, codigoCorto, leerCodigo };

  // ---------- módulo ----------
  (window.SOSP_MODULOS = window.SOSP_MODULOS || []).push(function (s) {
    const { $, esc, ic, api, estado, guardado, CAT, tostada, abrirHoja, plural, hora } = s;
    const ACTIVOS = new Set(['sin_confirmar', 'probable', 'confirmado']);
    const CIERRE = { descartado: 'Los vecinos lo marcaron como falsa alarma', resuelto: 'Se resolvió', caducado: 'El aviso caducó' };
    const MOTIVOS = {
      origen: 'Nacionalidad u origen', color_de_piel: 'Color de piel', estigma: 'Prejuicio', insulto: 'Insulto',
      autotutela: 'Llamado a hacer justicia', senas_fisicas: 'Rasgos físicos', acusacion: 'Acusación a alguien',
      dato_personal: 'Dato personal', sin_conducta: 'Falta la conducta', largo: 'Largo del texto', rumor: 'Suena a cadena o rumor',
      manipulacion: 'Intenta saltarse las reglas',
    };
    const RAPIDAS = {
      delito: ['Llegó Carabineros', 'Ya se fueron', 'Sigue pasando', 'Ya está más tranquilo'],
      emergencia: ['Llegaron los bomberos', 'Llegó la ambulancia', 'Cortaron el tránsito', 'Ya está controlado'],
      convivencia: ['Bajaron el volumen', 'Sigue igual', 'Ya terminó'],
      mascotas: ['La vieron hace poco', 'Sigue perdida'],
      barrio: ['Vino la cuadrilla', 'Sigue igual', 'Ya lo arreglaron'],
    };
    const NOVEDAD_MAX = 140;
    const MENSAJE_MAX = 280;
    const TIRAS = 8;
    const catDe = (a) => CAT[a.categoria] || CAT.otro;
    const activo = (a) => ACTIVOS.has(a.estado);
    const reducido = () => matchMedia('(prefers-reduced-motion: reduce)').matches;
    const iso = (t) => new Date(t * 1000).toISOString();
    const fechaLarga = (t) => new Date(t * 1000).toLocaleDateString('es-CL', { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' });
    function fechaHora(t) {
      const d = new Date(t * 1000);
      if (d.toDateString() === new Date().toDateString()) return hora(t);
      return d.toLocaleDateString('es-CL', { day: 'numeric', month: 'short' }).replace('.', '') + ', ' + hora(t);
    }
    function hace(t) {
      const seg = Math.max(0, Math.floor(Date.now() / 1000) - t);
      if (seg < 60) return 'recién';
      if (seg < 3600) return 'hace ' + Math.floor(seg / 60) + ' min';
      if (seg < 86400) return 'hace ' + Math.floor(seg / 3600) + ' h';
      const d = Math.floor(seg / 86400);
      return 'hace ' + d + (d === 1 ? ' día' : ' días');
    }
    const migas = (href, texto) => '<nav class="com-migas" aria-label="Volver"><a href="' + href + '">' + ic('i-vuelve') + esc(texto) + '</a></nav>';
    function cargando(b, si) {
      b.classList.toggle('cargando', si);
      b.disabled = si;
    }

    // Íconos propios del módulo, en el mismo trazo que el resto.
    const defs = document.querySelector('svg.oculto defs');
    if (defs && !document.getElementById('i-doc')) {
      defs.insertAdjacentHTML('beforeend',
        '<symbol id="i-doc" viewBox="0 0 24 24"><path d="M6 3h8l4 4v14H6z"/><path d="M14 3v4h4M9 12h6M9 16h6"/></symbol>' +
        '<symbol id="i-externo" viewBox="0 0 24 24"><path d="M14 4h6v6M20 4l-9 9"/><path d="M18 14v6H4V6h6"/></symbol>' +
        '<symbol id="i-imprimir" viewBox="0 0 24 24"><path d="M7 9V3h10v6"/><rect x="3" y="9" width="18" height="8" rx="2"/><path d="M7 14h10v7H7z"/></symbol>' +
        '<symbol id="i-foto" viewBox="0 0 24 24"><path d="M4 7h3l2-3h6l2 3h3v13H4z"/><circle cx="12" cy="13" r="3.5"/></symbol>' +
        '<symbol id="i-tijera" viewBox="0 0 24 24"><circle cx="6" cy="6" r="3"/><circle cx="6" cy="18" r="3"/><path d="M8.5 7.5 20 18M8.5 16.5 20 6"/></symbol>');
    }

    // Dirección pública de la app: a ella apuntan el QR y los enlaces.
    function baseWeb() {
      const propio = guardado.leer('servidor', '');
      if (propio) return propio.replace(/\/+$/, '') + '/';
      if (!s.enTauri && /^https?:$/.test(location.protocol)) return location.origin + location.pathname.replace(/[^/]*$/, '');
      return null;
    }
    const enlaceAviso = (id) => (baseWeb() || location.href.split('#')[0]) + '#aviso/' + id;

    function medir(a) {
      const p = estado.posicion;
      if (!p || p.fuente !== 'gps') return;
      const r = Math.PI / 180;
      const dla = (a.lat - p.lat) * r;
      const dlo = (a.lon - p.lon) * r;
      const h = Math.sin(dla / 2) ** 2 + Math.cos(p.lat * r) * Math.cos(a.lat * r) * Math.sin(dlo / 2) ** 2;
      a.distancia_m = Math.round(2 * 6371000 * Math.asin(Math.sqrt(h)));
      const y = Math.sin(dlo) * Math.cos(a.lat * r);
      const x = Math.cos(p.lat * r) * Math.sin(a.lat * r) - Math.sin(p.lat * r) * Math.cos(a.lat * r) * Math.cos(dlo);
      a.rumbo = Math.round((Math.atan2(y, x) / r + 360) % 360);
    }
    const misVotos = {};
    function completar(a) {
      const local = estado.avisos.find((x) => x.id === a.id);
      a.mio = estado.misAvisos.includes(a.id) || !!local?.mio;
      a.mi_voto = misVotos[a.id] || local?.mi_voto;
      medir(a);
      return a;
    }

    function pistasHtml(v) {
      if (!v?.hallazgos?.length) return '';
      const grupos = new Map();
      for (const h of v.hallazgos) {
        const g = grupos.get(h.motivo) || { ...h, fragmentos: [] };
        if (h.fragmento && !g.fragmentos.includes(h.fragmento)) g.fragmentos.push(h.fragmento);
        if (h.gravedad === 'bloqueo') g.gravedad = 'bloqueo';
        grupos.set(h.motivo, g);
      }
      return [...grupos.values()].map((h) => '<li class="' + h.gravedad + '">' + ic(h.gravedad === 'bloqueo' ? 'i-alto' : 'i-info') + '<div><b>' +
        esc(MOTIVOS[h.motivo] || h.motivo) + (h.fragmentos.length ? ': ' + h.fragmentos.map((f) => '«' + esc(f) + '»').join(', ') : '') +
        '</b>' + esc(h.consejo) + '</div></li>').join('');
    }

    // ---------- pie de cada estación en la línea de la cuadra ----------
    const resumenes = new Map();
    let porPedir = new Set();
    let relojResumen = 0;
    function pedirResumen(id) {
      const r = resumenes.get(id);
      if (r && Date.now() - r.t < 30000) return;
      porPedir.add(id);
      clearTimeout(relojResumen);
      relojResumen = setTimeout(traerResumenes, 80);
    }
    async function traerResumenes() {
      const ids = [...porPedir].slice(0, 60);
      porPedir = new Set();
      if (!ids.length) return;
      ids.forEach((id) => resumenes.set(id, { t: Date.now(), datos: resumenes.get(id)?.datos || null }));
      try {
        const lista = await api('/comunidad/estaciones?ids=' + ids.join(','), { conToken: true });
        for (const r of lista) {
          resumenes.set(r.id, { t: Date.now(), datos: r });
          const caja = document.querySelector('[data-com-pie="' + r.id + '"]');
          const a = estado.avisos.find((x) => x.id === r.id);
          if (caja && a) caja.innerHTML = pieContenido(a);
        }
      } catch { /* sin red: queda el enlace */ }
    }
    function pieContenido(a) {
      const r = resumenes.get(a.id)?.datos;
      const c = catDe(a);
      const n = r?.novedades || 0;
      const partes = [];
      if (activo(a) || n) partes.push('<a class="com-ver" href="#aviso/' + a.id + '">' + ic('i-mensaje') + '<span>' + (n ? plural(n, 'novedad', 'novedades') : 'Novedades') + '</span><span class="solo-lector"> de ' + esc(a.nombre) + '</span></a>');
      if (a.mio && r?.mensajes) partes.push('<a class="com-chip com-alerta" href="#aviso/' + a.id + '">' + plural(r.mensajes, 'mensaje', 'mensajes') + '</a>');
      if (a.mio && a.categoria === 'mascota_perdida' && activo(a)) partes.push('<a class="com-chip" href="#afiche/' + a.id + '">' + ic('i-huella') + 'Hacer afiche</a>');
      if (a.mio && c.familia === 'delito') partes.push('<button class="com-chip" type="button" data-accion="com-denuncia" data-id="' + a.id + '">' + ic('i-doc') + 'Pasar a denuncia</button>');
      const ultima = r?.ultima ? '<p class="com-ultima"><span class="com-hora num">' + fechaHora(r.ultima.creado) + '</span> ' + esc(r.ultima.texto) + '</p>' : '';
      return (partes.length ? '<div class="com-pie-fila">' + partes.join('') + '</div>' : '') + ultima;
    }
    function pie(a) {
      pedirResumen(a.id);
      return '<div class="com-pie" data-com-pie="' + a.id + '">' + pieContenido(a) + '</div>';
    }

    // ---------- vista de un aviso (#aviso/ID): a ella lleva el QR del afiche ----------
    let turno = 0;
    const ultimo = { aviso: null, afiche: null };
    let actual = null;

    const argDe = (vista, arg) => arg ?? (location.hash.match(new RegExp('^#' + vista + '/([^/?#]+)')) || [])[1];
    const enVista = (vista) => String(estado.vista).startsWith(vista);
    async function vistaAviso(v, arg) {
      const mio = ++turno;
      arg = argDe('aviso', arg);
      const id = Number(arg) || leerCodigo(arg) || (arg ? 0 : ultimo.aviso);
      ultimo.aviso = id;
      v.innerHTML = migas('#barrio', 'Tu barrio') + '<div id="com-aviso" class="com-aviso" aria-busy="true"><p class="suave">Cargando el aviso…</p></div>';
      if (!id) { noExiste(); return; }
      try {
        const [a, n] = await Promise.all([api('/incidentes/' + id), api('/incidentes/' + id + '/novedades', { conToken: true })]);
        if (mio !== turno || !enVista('aviso')) return;
        estado.ahora = n.ahora;
        actual = { a: completar(a), n };
        pintarAviso();
      } catch (e) {
        if (mio !== turno || !enVista('aviso')) return;
        if (e.estado === 404) { noExiste(); return; }
        const caja = $('#com-aviso');
        caja.removeAttribute('aria-busy');
        caja.innerHTML = s.errorHtml(e);
      }
    }
    function noExiste() {
      const caja = $('#com-aviso');
      if (!caja) return;
      caja.removeAttribute('aria-busy');
      caja.innerHTML = '<section class="seccion vacio">' + s.quiltro('duerme') + '<h2>Este aviso ya no está</h2>' +
        '<p>Los avisos se cierran y se borran solos con el tiempo. Si llegaste desde un afiche, revisa el código.</p>' +
        '<div class="acciones"><a class="btn primario" href="#barrio">Ver mi barrio</a><a class="btn" href="#codigo">Escribir un código</a></div></section>';
    }

    function ficha(a) {
      const tmp = document.createElement('ol');
      tmp.innerHTML = s.estacionHtml(a);
      const li = tmp.firstElementChild;
      li.querySelector('.votos')?.remove();
      li.querySelector('.compartir')?.remove();
      li.removeAttribute('id');
      li.querySelector('.cab')?.insertAdjacentHTML('beforeend', '<button class="btn icono compartir" type="button" data-accion="com-compartir" data-id="' + a.id + '" aria-label="Compartir el enlace de este aviso">' + ic('i-compartir') + '</button>');
      return li.outerHTML;
    }
    function votosHtml(a) {
      if (!activo(a)) return '';
      const b = (valor, icono, texto) => '<button class="voto" type="button" data-accion="com-votar" data-valor="' + valor + '" data-id="' + a.id + '" aria-pressed="' + (a.mi_voto === valor) + '">' + ic(icono) + '<span>' + texto + '</span></button>';
      if (a.mio) {
        const t = a.categoria === 'mascota_perdida' ? 'Ya volvió a casa: cerrar el aviso' : a.categoria === 'mascota_encontrada' ? 'Ya volvió con su familia: cerrar el aviso' : 'Tu aviso: marcar como resuelto';
        return '<div class="votos uno">' + b('resuelto', 'i-resuelto', t) + '</div>';
      }
      if (a.categoria === 'mascota_perdida') {
        return '<div class="votos dos" role="group" aria-label="¿La viste?"><button class="voto" type="button" data-accion="com-la-vi">' + ic('i-ojo') + '<span>La vi</span></button>' + b('resuelto', 'i-resuelto', 'Ya volvió a casa') + '</div>';
      }
      return '<div class="votos" role="group" aria-label="¿Lo viste?">' + b('lo_vi', 'i-ojo', 'Lo vi') + b('falsa_alarma', 'i-falsa', 'Falsa alarma') + b('resuelto', 'i-resuelto', 'Ya pasó') + '</div>';
    }
    function herramientasHtml(a) {
      const c = catDe(a);
      if (a.categoria === 'mascota_perdida') {
        return '<section class="seccion" aria-labelledby="com-t-her"><h2 id="com-t-her">Para encontrarla</h2>' +
          (activo(a) ? '<a class="btn primario grande" href="#afiche/' + a.id + '">' + ic('i-huella') + 'Hacer afiche con código QR</a>' +
            '<p class="suave chico">Imprímelo y pégalo en postes, almacenes y la feria. Quien lo escanee te escribe por aquí, sin ver tu teléfono.</p>' : '') +
          '</section>' + mensajesCaja('Mensajes de quienes la vieron');
      }
      if (a.categoria === 'mascota_encontrada') return mensajesCaja('Mensajes de quienes la buscan');
      if (c.familia === 'delito') {
        return '<section class="seccion" aria-labelledby="com-t-her"><h2 id="com-t-her">¿Vas a denunciar?</h2>' +
          '<p class="franja-aviso com-no-es">' + ic('i-info') + '<span>Un aviso en SOSpechoso no es una denuncia: no le llega a Carabineros ni a la Fiscalía.</span></p>' +
          '<div><button class="btn primario" type="button" data-accion="com-denuncia" data-id="' + a.id + '">' + ic('i-doc') + 'Pasar a denuncia</button></div></section>';
      }
      return '';
    }
    const mensajesCaja = (titulo) => '<section class="seccion" id="com-mensajes" aria-labelledby="com-t-msj" aria-busy="true"><h2 id="com-t-msj">' + titulo + '</h2><p class="suave">Cargando…</p></section>';

    function laViHtml(a) {
      const perdida = a.categoria === 'mascota_perdida';
      return '<section class="seccion com-lavi" id="com-lavi" aria-labelledby="com-t-lavi">' +
        '<h2 id="com-t-lavi">' + (perdida ? '¿La viste?' : '¿Es tuya o sabes de quién es?') + '</h2>' +
        '<p>' + (perdida ? 'Cuéntale a su familia dónde y cuándo la viste. No la persigas: se asusta y arranca.' : 'Escríbele a quien la encontró. Te va a pedir una foto o un detalle para confirmar.') + '</p>' +
        '<form id="com-form-mensaje" class="seccion" data-id="' + a.id + '" data-cat="' + a.categoria + '" novalidate>' +
        '<div class="campo"><label for="com-msj">Tu mensaje</label>' +
        '<textarea id="com-msj" maxlength="' + MENSAJE_MAX + '" placeholder="' + (perdida ? 'Ej: La vi hace 10 minutos en la esquina de la plaza, iba hacia el norte.' : 'Ej: Es de mi vecina, se llama Toby y tiene una mancha blanca en la pata.') + '" aria-describedby="com-msj-ayuda com-msj-cont"></textarea>' +
        '<span class="contador num" id="com-msj-cont">0/' + MENSAJE_MAX + '</span></div>' +
        '<p class="nota-privacidad" id="com-msj-ayuda">' + ic('i-escudo') + '<span>Le llega solo a quien avisó. Tú no ves su teléfono y esa persona no ve el tuyo, salvo que lo escribas.</span></p>' +
        '<ul class="pistas" id="com-msj-pistas" aria-live="polite"></ul>' +
        '<div><button class="btn primario" type="submit">' + ic('i-mensaje') + (perdida ? 'Enviar a su familia' : 'Enviar a quien la encontró') + '</button></div></form></section>';
    }

    function novedadesHtml(a, n) {
      const lista = n.novedades;
      const hito = (cl, t, txt) => '<li class="com-hito ' + cl + '"><span class="com-hora num">' + (t ? '<time datetime="' + iso(t) + '">' + fechaHora(t) + '</time>' : '') + '</span><p>' + txt + '</p></li>';
      const hitos = [hito('inicio', a.creado, 'Se publicó el aviso' + (a.reporteros > 1 ? '. Lo avisaron ' + a.reporteros + ' vecinos' : ''))]
        .concat(lista.map((x) => hito(x.nuevo ? 'nuevo' : '', x.creado, esc(x.texto) + (x.mia ? ' <span class="com-quien">Tú</span>' : x.de_quien_aviso ? ' <span class="com-quien">Quien avisó</span>' : ''))));
      if (!activo(a)) hitos.push(hito('fin', a.actualizado, CIERRE[a.estado] || 'El aviso se cerró'));
      const rap = RAPIDAS[catDe(a).familia] || [];
      const form = '<form class="com-form-novedad seccion" id="com-form-novedad" data-id="' + a.id + '" novalidate>' +
        '<div class="campo"><label for="com-nov">¿Qué está pasando ahora?</label>' +
        (rap.length ? '<div class="com-rapidas" role="group" aria-label="Frases para empezar">' + rap.map((t) => '<button type="button" class="com-rapida" data-accion="com-rapida" data-texto="' + esc(t) + '">' + esc(t) + '</button>').join('') + '</div>' : '') +
        '<input id="com-nov" maxlength="' + NOVEDAD_MAX + '" autocomplete="off" enterkeyhint="send" placeholder="Ej: ' + esc(rap[0] || 'Ya se fueron') + '" aria-describedby="com-nov-ayuda">' +
        '<div class="com-ayuda-fila"><p id="com-nov-ayuda" class="suave chico">Lo que ves, en una frase. Nada sobre cómo son las personas.</p><span class="contador num" id="com-nov-cont">0/' + NOVEDAD_MAX + '</span></div></div>' +
        '<ul class="pistas" id="com-nov-pistas" aria-live="polite"></ul>' +
        '<div><button class="btn primario" type="submit">Publicar novedad</button></div></form>';
      return '<header><h2 id="com-t-nov">Novedades</h2>' + (lista.length ? '<span class="suave chico num">' + plural(lista.length, 'novedad', 'novedades') + '</span>' : '') + '</header>' +
        '<ol class="com-tiempo" data-estado="' + a.estado + '">' + hitos.join('') + '</ol>' +
        (activo(a) ? (lista.length ? '' : '<p class="suave chico">Aún no hay novedades. Si ves algo nuevo, cuéntalo en una frase.</p>') + form : '<p class="suave chico">El aviso se cerró: ya no recibe novedades.</p>');
    }

    function pintarAviso() {
      const caja = $('#com-aviso');
      if (!caja || !actual) return;
      const { a, n } = actual;
      const c = catDe(a);
      caja.removeAttribute('aria-busy');
      caja.innerHTML = '<section class="seccion" aria-labelledby="com-t-aviso"><h2 id="com-t-aviso" class="solo-lector">Aviso: ' + esc(a.nombre) + '</h2>' +
        '<ol class="estaciones com-ficha">' + ficha(a) + '</ol>' + votosHtml(a) + '</section>' +
        (a.mio ? herramientasHtml(a) : '') +
        (!a.mio && c.familia === 'mascotas' && activo(a) ? laViHtml(a) : '') +
        '<section class="seccion com-novedades fam-' + c.familia + '" id="com-novedades" aria-labelledby="com-t-nov">' + novedadesHtml(a, n) + '</section>';
      if (a.mio && c.familia === 'mascotas') cargarMensajes(a);
    }

    async function cargarMensajes(a) {
      const caja = $('#com-mensajes');
      if (!caja) return;
      const perdida = a.categoria === 'mascota_perdida';
      const titulo = '<h2 id="com-t-msj">' + (perdida ? 'Mensajes de quienes la vieron' : 'Mensajes de quienes la buscan') + '</h2>';
      try {
        const r = await api('/incidentes/' + a.id + '/mensajes', { auth: true });
        if (!caja.isConnected) return;
        const m = r.mensajes;
        caja.removeAttribute('aria-busy');
        caja.innerHTML = '<header>' + titulo + (m.length ? '<span class="suave chico num">' + plural(m.length, 'mensaje', 'mensajes') + '</span>' : '') + '</header>' +
          '<p class="suave chico">Solo tú los ves. Nadie ve tu teléfono ni sabe quién eres.</p>' +
          (m.length ? '<ul class="com-mensajes">' + m.map((x) => '<li><p class="com-hora num"><time datetime="' + iso(x.creado) + '">' + hace(x.creado) + '</time></p><p>' + esc(x.texto) + '</p></li>').join('') + '</ul>'
            : '<p class="com-vacio">Aún no te escriben. Cuando alguien escanee tu afiche y toque «La vi», el mensaje aparece aquí.</p>') +
          '<p class="nota-privacidad">' + ic('i-escudo') + '<span>' + (perdida ? 'Ojo con las estafas: nunca pagues por adelantado para «recuperar» a tu mascota.' : 'Antes de entregarla, pide una foto o un detalle que solo su familia sepa.') + '</span></p>';
      } catch (e) {
        if (!caja.isConnected) return;
        caja.removeAttribute('aria-busy');
        caja.innerHTML = titulo + '<p class="suave">' + (e.estado === 403 ? 'Este teléfono no aparece como quien publicó el aviso.' : e.sinRed ? 'Sin conexión: los mensajes se cargan cuando vuelva la señal.' : esc(e.message)) + '</p>';
      }
    }

    async function votar(t) {
      const id = Number(t.dataset.id);
      const voto = t.dataset.valor;
      cargando(t, true);
      try {
        const inc = await api('/incidentes/' + id + '/votos', { metodo: 'POST', cuerpo: s.cuerpoVoto(voto), auth: true });
        misVotos[id] = voto;
        const i = estado.avisos.findIndex((x) => x.id === id);
        if (i >= 0) {
          const p = estado.avisos[i];
          estado.avisos[i] = { ...p, ...inc, mi_voto: voto, distancia_m: p.distancia_m, rumbo: p.rumbo, mio: p.mio };
        }
        if (actual?.a.id === id) {
          actual.a = completar(inc);
          pintarAviso();
          (document.querySelector('[data-accion="com-votar"][data-valor="' + voto + '"]') || $('#com-t-aviso'))?.focus();
        }
        tostada({ lo_vi: 'Gracias. Tu confirmación le da peso al aviso.', falsa_alarma: 'Anotado. Si otros vecinos tampoco lo ven, se descarta.', resuelto: 'Anotado como resuelto.' }[voto]);
      } catch (e) {
        cargando(t, false);
        tostada(e.sinRed ? 'Sin conexión. Inténtalo cuando vuelva la señal.' : e.message);
      }
    }

    async function recargarNovedades(id, nueva) {
      const n = await api('/incidentes/' + id + '/novedades', { conToken: true });
      if (!actual || actual.a.id !== id) return;
      n.novedades.forEach((x) => { if (x.id === nueva) x.nuevo = true; });
      actual.n = n;
      const sec = $('#com-novedades');
      if (sec) sec.innerHTML = novedadesHtml(actual.a, n);
    }

    async function enviarNovedad(form) {
      const id = Number(form.dataset.id);
      const campo = $('#com-nov');
      const texto = campo.value.trim();
      const pistas = $('#com-nov-pistas');
      if (texto.length < 3) {
        pistas.innerHTML = '<li class="bloqueo">' + ic('i-alto') + '<div><b>Falta la novedad</b>Escríbela en una frase, por ejemplo: «Llegaron los bomberos».</div></li>';
        campo.focus();
        return;
      }
      const b = form.querySelector('[type=submit]');
      cargando(b, true);
      try {
        const r = await api('/incidentes/' + id + '/novedades', { metodo: 'POST', cuerpo: { texto }, auth: true });
        resumenes.delete(id);
        await recargarNovedades(id, r.novedad.id).catch(() => {});
        tostada('Novedad publicada. Tus vecinos la ven bajo el aviso.');
        $('#com-nov')?.focus();
      } catch (e) {
        cargando(b, false);
        if (e.estado === 422) {
          pistas.innerHTML = '<li class="bloqueo">' + ic('i-alto') + '<div><b>No se publicó</b>Ajusta lo marcado y vuelve a intentar.</div></li>' + pistasHtml(e.datos?.detalle);
          campo.focus();
        } else {
          tostada(e.sinRed ? 'Sin conexión. Inténtalo cuando vuelva la señal.' : e.message);
        }
      }
    }

    async function enviarMensaje(form) {
      const id = Number(form.dataset.id);
      const perdida = form.dataset.cat === 'mascota_perdida';
      const area = $('#com-msj');
      const texto = area.value.trim();
      const pistas = $('#com-msj-pistas');
      if (texto.length < 8) {
        pistas.innerHTML = '<li class="bloqueo">' + ic('i-alto') + '<div><b>Cuéntalo un poco más</b>' + (perdida ? 'Dónde y cuándo la viste, en una o dos frases.' : 'Por qué crees que es tuya, en una o dos frases.') + '</div></li>';
        area.focus();
        return;
      }
      const b = form.querySelector('[type=submit]');
      cargando(b, true);
      try {
        await api('/incidentes/' + id + '/mensajes', { metodo: 'POST', cuerpo: { texto }, auth: true });
        // «La vi» también cuenta como confirmación pública (sin el texto).
        if (perdida) api('/incidentes/' + id + '/votos', { metodo: 'POST', cuerpo: s.cuerpoVoto('lo_vi'), auth: true }).then(() => { misVotos[id] = 'lo_vi'; }).catch(() => {});
        const sec = $('#com-lavi');
        sec.innerHTML = '<div class="com-enviado" tabindex="-1">' + s.quiltro('feliz') + '<div><h2>Mensaje enviado</h2><p>' +
          (perdida ? 'Le llegó a su familia. Gracias por mirar con atención.' : 'Le llegó a quien la encontró.') + '</p></div></div>';
        sec.querySelector('.com-enviado').focus();
      } catch (e) {
        cargando(b, false);
        if (e.estado === 422) {
          pistas.innerHTML = pistasHtml(e.datos?.detalle);
          area.focus();
        } else {
          tostada(e.sinRed ? 'Sin conexión. Inténtalo cuando vuelva la señal.' : e.message);
        }
      }
    }

    async function compartirEnlace(t) {
      const id = Number(t.dataset.id);
      const a = actual?.a;
      const url = enlaceAviso(id);
      const texto = a ? 'SOSpechoso · ' + a.nombre + ': ' + a.texto : 'Aviso en SOSpechoso';
      if (navigator.share) {
        try { await navigator.share({ text: texto, url }); return; } catch (e) { if (e.name === 'AbortError') return; }
      }
      try {
        await navigator.clipboard.writeText(texto + '\n' + url);
        tostada('Enlace copiado. Pégalo en WhatsApp.');
      } catch {
        tostada('No se pudo compartir desde aquí.');
      }
    }

    // ---------- borrador de denuncia ----------
    function confirmaciones(a) {
      const conf = a.confirmaciones ? plural(a.confirmaciones, 'vecino más lo confirmó', 'vecinos más lo confirmaron') : 'nadie más lo ha confirmado todavía';
      const desm = a.desmentidos ? ', y ' + plural(a.desmentidos, 'lo marcó', 'lo marcaron') + ' como falsa alarma' : '';
      return plural(a.reporteros, 'vecino lo avisó', 'vecinos lo avisaron') + '; ' + conf + desm + '.';
    }
    function borrador(a, n) {
      const c = catDe(a);
      const l = [
        'BORRADOR DE DENUNCIA',
        '',
        'Qué pasó:',
        c.nombre + '. ' + a.texto,
        '',
        'Dónde (aproximado):',
        'Cerca de las coordenadas ' + a.lat.toFixed(4) + ', ' + a.lon.toFixed(4) + ' (punto aproximado, a unos 100 metros).',
        '[Escribe la dirección exacta o las dos calles más cercanas.]',
        '',
        'Cuándo:',
        'Avisado el ' + fechaLarga(a.creado) + ' a las ' + hora(a.creado) + '.',
        '[Si pasó antes, escribe la hora aproximada.]',
        '',
        'Vecinos que lo confirmaron:',
        confirmaciones(a),
      ];
      if (n?.novedades?.length) l.push('', 'Lo que se supo después:', ...n.novedades.map((x) => '- ' + fechaHora(x.creado) + ': ' + x.texto));
      l.push('', 'Lo que falta agregar:', '[Qué se llevaron o dañaron, si hubo personas heridas y qué hicieron quienes participaron.]');
      return l.join('\n');
    }
    async function abrirDenuncia(t) {
      const id = Number(t.dataset.id);
      let a = actual?.a.id === id ? actual.a : estado.avisos.find((x) => x.id === id);
      let n = actual?.a.id === id ? actual.n : null;
      cargando(t, true);
      try {
        if (!a) a = await api('/incidentes/' + id);
        if (!n) n = await api('/incidentes/' + id + '/novedades').catch(() => ({ novedades: [] }));
      } catch (e) {
        cargando(t, false);
        tostada(e.sinRed ? 'Sin conexión. Inténtalo cuando vuelva la señal.' : e.message);
        return;
      }
      cargando(t, false);
      abrirHoja('<header><h2 id="hoja-titulo">Borrador de denuncia</h2><button class="btn icono" type="button" data-cerrar aria-label="Cerrar">' + ic('i-x') + '</button></header>' +
        '<p class="franja-aviso com-no-es">' + ic('i-info') + '<span>Un aviso en SOSpechoso no es una denuncia: para que se investigue, hay que hacerla ante Carabineros, la PDI o la Fiscalía.</span></p>' +
        '<div class="campo"><label for="com-den">Revísalo y complétalo</label>' +
        '<textarea id="com-den" class="com-den" rows="14" aria-describedby="com-den-ayuda">' + esc(borrador(a, n)) + '</textarea>' +
        '<p id="com-den-ayuda" class="suave chico">Cambia lo que está entre corchetes. Describe lo que hicieron, no cómo son.</p></div>' +
        '<div class="com-den-acciones">' +
        '<button class="btn primario grande" type="button" data-accion="com-copiar" data-primero>' + ic('i-copiar') + 'Copiar</button>' +
        '<a class="btn grande" href="https://www.comisariavirtual.cl" target="_blank" rel="noopener noreferrer">' + ic('i-externo') + 'Abrir Comisaría Virtual</a>' +
        '<a class="btn grande" href="tel:*4242">' + ic('i-fono') + 'Denuncia anónima *4242</a></div>' +
        '<p class="suave chico">La Comisaría Virtual te pedirá entrar con tu ClaveÚnica. En el *4242 (Denuncia Seguro) puedes dar el dato sin decir tu nombre.</p>');
    }
    async function copiarDenuncia() {
      const area = $('#com-den');
      if (!area) return;
      try {
        await navigator.clipboard.writeText(area.value);
        tostada('Copiado. Pégalo en la Comisaría Virtual o tenlo a mano al llamar.');
      } catch {
        area.focus();
        area.select();
        tostada('Selecciona el texto y cópialo con el menú del teléfono.');
      }
    }

    // ---------- afiche de mascota (#afiche/ID) ----------
    const fotos = new Map(); // solo en memoria: la foto nunca se sube ni se guarda
    let afiche = null;

    async function vistaAfiche(v, arg) {
      const mio = ++turno;
      const id = Number(argDe('afiche', arg)) || ultimo.afiche;
      ultimo.afiche = id;
      v.innerHTML = migas('#aviso/' + id, 'Volver al aviso') + '<div id="com-afiche" aria-busy="true"><p class="suave">Preparando el afiche…</p></div>';
      let a = estado.avisos.find((x) => x.id === id);
      try {
        a = await api('/incidentes/' + id);
      } catch (e) {
        if (mio !== turno) return;
        if (!a) {
          if (e.estado === 404) { v.innerHTML = migas('#barrio', 'Tu barrio') + '<div id="com-aviso"></div>'; noExiste(); return; }
          const caja = $('#com-afiche');
          caja.removeAttribute('aria-busy');
          caja.innerHTML = s.errorHtml(e);
          return;
        }
      }
      if (mio !== turno || !enVista('afiche')) return;
      const d = Object.assign({ titulo: 'Se busca', nombre: '', desc: a.texto.slice(0, 160), donde: '', fono: '', papel: 'carta' }, guardado.leer('afiche.' + id, {}));
      afiche = { a, d };
      pintarAficheVista();
    }

    function controlesHtml() {
      const { a, d } = afiche;
      const foto = fotos.has(a.id);
      const opcion = (t) => '<option' + (d.titulo === t ? ' selected' : '') + '>' + t + '</option>';
      const papel = (k, t) => '<button type="button" data-accion="com-papel" data-papel="' + k + '" aria-pressed="' + (d.papel === k) + '">' + t + '</button>';
      return '<section class="seccion" aria-labelledby="com-t-afiche"><h2 id="com-t-afiche">Afiche para imprimir</h2>' +
        '<p class="suave">Con código QR y tiras para arrancar. Quien lo escanee le avisa a tu teléfono por SOSpechoso.</p>' +
        (baseWeb() ? '' : '<p class="franja-aviso">' + ic('i-info') + '<span>Para que el código QR funcione, escribe la dirección del servidor en Yo › Servidor.</span></p>') + '</section>' +
        '<form id="com-afiche-form" class="seccion com-afiche-form" novalidate>' +
        '<div class="campo"><span class="etiqueta" id="com-l-papel">Papel</span><div class="segmentos com-dos" role="group" aria-labelledby="com-l-papel">' + papel('carta', 'Carta') + papel('a4', 'A4') + '</div></div>' +
        '<div class="campo"><label for="af-titulo">Encabezado</label><select id="af-titulo" data-af="titulo">' + ['Se busca', '¿La has visto?', '¿Lo has visto?'].map(opcion).join('') + '</select></div>' +
        '<div class="campo"><label for="af-nombre">Nombre de tu mascota</label><input id="af-nombre" data-af="nombre" maxlength="24" autocomplete="off" placeholder="Ej: Canela" value="' + esc(d.nombre) + '"></div>' +
        '<div class="campo"><label for="af-desc">Cómo es</label><textarea id="af-desc" data-af="desc" maxlength="160" rows="3" aria-describedby="af-desc-cont">' + esc(d.desc) + '</textarea>' +
        '<span class="contador num" id="af-desc-cont">' + d.desc.length + '/160</span></div>' +
        '<div class="campo"><label for="af-donde">Dónde se perdió <span class="suave">(opcional)</span></label><input id="af-donde" data-af="donde" maxlength="48" autocomplete="off" placeholder="Ej: Plaza Yungay" value="' + esc(d.donde) + '"></div>' +
        '<div class="campo"><span class="etiqueta" id="com-l-foto">Foto <span class="suave">(opcional)</span></span>' +
        '<div class="acciones"><input id="af-foto" type="file" accept="image/*" class="solo-lector com-foto-input" aria-describedby="af-foto-ayuda"><label class="btn" for="af-foto">' + ic('i-foto') + (foto ? 'Cambiar foto' : 'Elegir foto') + '</label>' +
        (foto ? '<button class="btn" type="button" data-accion="com-quitar-foto">Quitar foto</button>' : '') + '</div>' +
        '<p class="nota-privacidad" id="af-foto-ayuda">' + ic('i-escudo') + '<span>La foto queda solo en este teléfono, para el afiche. No se sube a ningún lado.</span></p></div>' +
        '<div class="campo"><label for="af-fono">Tu teléfono en el afiche <span class="suave">(opcional)</span></label>' +
        '<input id="af-fono" data-af="fono" type="tel" inputmode="tel" maxlength="16" autocomplete="off" placeholder="+56 9 1234 5678" aria-describedby="af-fono-ojo" value="' + esc(d.fono) + '">' +
        '<p class="com-advertencia" id="af-fono-ojo">' + ic('i-alto') + '<span><b>Piénsalo antes de ponerlo.</b> Cualquiera que pase lo verá, también quienes llaman para cobrar por un falso rescate. Sin teléfono, igual te escriben por la app.</span></p></div>' +
        '</form>';
    }
    function aficheHtml() {
      const { a, d } = afiche;
      const foto = fotos.get(a.id);
      const base = baseWeb();
      const url = base ? base + '#aviso/' + a.id : null;
      const codigo = codigoCorto(a.id);
      const la = d.titulo === '¿Lo has visto?' ? 'lo' : 'la';
      const fecha = new Date(a.creado * 1000).toLocaleDateString('es-CL', { day: 'numeric', month: 'long' });
      const sitio = (base || '').replace(/^https?:\/\//, '').replace(/\/$/, '');
      const qrGrande = url ? QR.svg(url, { clase: 'af-qr', etiqueta: 'Código QR: abre el aviso en SOSpechoso' }) : '';
      const qrTira = url ? QR.svg(url, { clase: 'af-qr-tira' }) : '';
      const tira = '<li>' + qrTira + '<span class="af-tira-txt"><b>' + codigo + '</b><span>' + (d.fono ? esc(d.fono) : 'SOSpechoso') + '</span></span></li>';
      return '<article class="afiche" data-papel="' + d.papel + '" aria-label="Vista previa del afiche">' +
        '<header class="af-cab"><p class="af-titulo">' + esc(d.titulo) + '</p></header>' +
        '<div class="af-foto' + (foto ? '' : ' vacia') + '">' + (foto ? '<img src="' + foto + '" alt="Foto de ' + esc(d.nombre || 'la mascota') + '">' : '<svg class="af-huella" aria-hidden="true"><use href="#i-huella"/></svg><span>Pega aquí una foto</span>') + '</div>' +
        '<div class="af-info"><div class="af-datos">' +
        (d.nombre ? '<p class="af-nombre">' + esc(d.nombre) + '</p>' : '') +
        '<p class="af-desc">' + esc(d.desc) + '</p>' +
        '<p class="af-donde"><span class="af-parada" aria-hidden="true"></span><span>Se perdió ' + (d.donde ? 'cerca de ' + esc(d.donde) + ', ' : '') + 'el ' + esc(fecha) + '</span></p></div>' +
        (url ? '<div class="af-escanea">' + qrGrande + '<p>¿' + (la === 'la' ? 'La' : 'Lo') + ' viste? Escanea y avisa</p></div>' : '') + '</div>' +
        '<p class="af-pie">No ' + la + ' persigas: se asusta y arranca. Avísale a su familia por SOSpechoso' + (d.fono ? ' o llama al <b class="num">' + esc(d.fono) + '</b>' : ', sin llamadas') + '.' +
        (sitio ? ' Sin cámara: entra a <b>' + esc(sitio) + '/#codigo</b> y escribe <b class="af-cod">' + codigo + '</b>.' : ' Código del aviso: <b class="af-cod">' + codigo + '</b>.') + '</p>' +
        '<div class="af-recorte"><svg class="af-tijera" aria-hidden="true"><use href="#i-tijera"/></svg>' +
        '<ul class="af-tiras" aria-label="Tiras para arrancar, cada una con el código">' + tira.repeat(TIRAS) + '</ul></div></article>';
    }
    function ajustarAfiche() {
      const af = $('.afiche');
      if (!af) return;
      const t = af.querySelector('.af-titulo');
      let k = 15;
      t.style.setProperty('--af-t', k);
      while (k > 6 && t.scrollWidth > t.clientWidth + 1) { k -= 0.5; t.style.setProperty('--af-t', k); }
      let e = 1;
      af.style.setProperty('--af-k', e);
      while (e > 0.55 && af.scrollHeight > af.clientHeight + 1) { e -= 0.05; af.style.setProperty('--af-k', e.toFixed(2)); }
    }
    function repintarAfiche() {
      const marco = $('#com-afiche-marco');
      if (!marco || !afiche) return;
      marco.innerHTML = aficheHtml();
      ajustarAfiche();
    }
    function pintarAficheVista(foco) {
      const caja = $('#com-afiche');
      if (!caja) return;
      caja.removeAttribute('aria-busy');
      caja.innerHTML = controlesHtml() +
        '<div class="com-afiche-marco" id="com-afiche-marco"></div>' +
        '<div class="seccion com-afiche-acciones"><button class="btn primario grande" type="button" data-accion="com-imprimir">' + ic('i-imprimir') + 'Imprimir o guardar PDF</button>' +
        '<p class="suave chico">Sale bien en blanco y negro. Recorta las tiras de abajo por la línea punteada, sin llegar al borde.</p>' +
        (s.enTauri ? '<p class="suave chico">Si desde la app no se abre la impresión, abre este aviso en el navegador del teléfono y vuelve a intentar.</p>' : '') + '</div>';
      repintarAfiche();
      document.fonts?.ready.then(ajustarAfiche);
      if (foco) $(foco)?.focus();
    }
    function guardarAfiche() {
      guardado.escribir('afiche.' + afiche.a.id, afiche.d);
    }
    function leerArchivo(f) {
      return new Promise((ok, mal) => {
        const r = new FileReader();
        r.onload = () => ok(r.result);
        r.onerror = mal;
        r.readAsDataURL(f);
      });
    }
    function cargarImagen(src) {
      return new Promise((ok, mal) => {
        const img = new Image();
        img.onload = () => ok(img);
        img.onerror = mal;
        img.src = src;
      });
    }
    async function cargarFoto(input) {
      const f = input.files?.[0];
      if (!f || !afiche) return;
      if (!f.type.startsWith('image/')) { tostada('Elige una imagen.'); return; }
      try {
        const img = await cargarImagen(await leerArchivo(f));
        const k = Math.min(1, 1400 / Math.max(img.naturalWidth, img.naturalHeight));
        const cv = document.createElement('canvas');
        cv.width = Math.round(img.naturalWidth * k);
        cv.height = Math.round(img.naturalHeight * k);
        cv.getContext('2d').drawImage(img, 0, 0, cv.width, cv.height);
        fotos.set(afiche.a.id, cv.toDataURL('image/jpeg', 0.86));
      } catch {
        tostada('No pudimos leer esa foto. Prueba con otra.');
        return;
      }
      pintarAficheVista('label[for="af-foto"]');
      tostada('Foto lista. Queda solo en este teléfono.');
    }

    // ---------- código de afiche (#codigo) ----------
    function vistaCodigo(v) {
      ++turno;
      v.innerHTML = migas('#comunidad', 'Tu comunidad') + '<section class="seccion" aria-labelledby="com-t-cod"><h2 id="com-t-cod">¿Tienes un código de afiche?</h2>' +
        '<p class="suave">Está bajo el código QR y en cada tira. Con él llegas al aviso aunque tu teléfono no lea el QR.</p>' +
        '<form id="com-form-codigo" class="seccion" novalidate><div class="campo"><label for="com-cod">Código</label>' +
        '<input id="com-cod" class="com-cod-input" autocomplete="off" autocapitalize="characters" spellcheck="false" maxlength="12" placeholder="Ej: ' + codigoCorto(1234) + '" aria-describedby="com-cod-error"></div>' +
        '<p id="com-cod-error" class="com-error" role="alert"></p>' +
        '<div><button class="btn primario" type="submit">Ver el aviso' + ic('i-sigue') + '</button></div></form></section>';
    }

    // ---------- tus avisos para el afiche o la denuncia (#afiches, #denuncias) ----------
    const LISTAS = {
      afiches: {
        titulo: 'Afiche de mascota perdida',
        intro: 'Arma un afiche para imprimir, con código QR y tiras para arrancar. Quien lo escanee te escribe por la app, sin ver tu teléfono.',
        filtro: (a) => a.categoria === 'mascota_perdida' && activo(a),
        boton: (a) => '<a class="btn primario" href="#afiche/' + a.id + '">' + ic('i-huella') + 'Hacer afiche</a>',
        vacio: '<p>No tienes avisos activos de mascota perdida. Primero avisa que se perdió: después vuelves aquí y armas el afiche.</p>' +
          '<div class="acciones"><button class="btn primario" type="button" data-accion="com-avisar-mascota">' + ic('i-huella') + 'Avisar que se perdió</button></div>',
      },
      denuncias: {
        titulo: 'Borrador de denuncia',
        intro: 'Un aviso en SOSpechoso no es una denuncia. Desde un aviso tuyo de delito armamos un texto ordenado para que denuncies más rápido.',
        filtro: (a) => catDe(a).familia === 'delito',
        boton: (a) => '<button class="btn primario" type="button" data-accion="com-denuncia" data-id="' + a.id + '">' + ic('i-doc') + 'Pasar a denuncia</button>',
        vacio: '<p>No tienes avisos de delito. Si te robaron o viste un delito, puedes denunciar directo:</p>' +
          '<div class="com-den-acciones"><a class="btn grande" href="https://www.comisariavirtual.cl" target="_blank" rel="noopener noreferrer">' + ic('i-externo') + 'Abrir Comisaría Virtual</a>' +
          '<a class="btn grande" href="tel:*4242">' + ic('i-fono') + 'Denuncia anónima *4242</a></div>',
      },
    };
    async function vistaLista(v, tipo) {
      const mio = ++turno;
      const cfg = LISTAS[tipo];
      v.innerHTML = migas('#comunidad', 'Tu comunidad') + '<section class="seccion" aria-labelledby="com-t-lista"><h2 id="com-t-lista">' + cfg.titulo + '</h2><p class="suave">' + cfg.intro + '</p></section>' +
        '<section class="seccion" id="com-lista" aria-busy="true" aria-label="Tus avisos"><p class="suave">Buscando tus avisos…</p></section>';
      const ids = estado.misAvisos.slice(0, 30);
      const avisos = (await Promise.all(ids.map((id) => api('/incidentes/' + id).catch(() => null)))).filter(Boolean).map(completar).filter(cfg.filtro);
      if (mio !== turno) return;
      const caja = $('#com-lista');
      if (!caja) return;
      caja.removeAttribute('aria-busy');
      caja.innerHTML = avisos.length
        ? '<h3>Tus avisos</h3><ul class="com-items">' + avisos.map((a) => '<li class="com-item fam-' + catDe(a).familia + '"><div class="cab">' + ic(catDe(a).icono) + '<b>' + esc(a.nombre) + '</b></div>' +
          '<p class="suave chico num">' + hace(a.creado) + ' · ' + plural(a.reporteros + a.confirmaciones, 'vecino', 'vecinos') + '</p><p class="com-item-texto">' + esc(a.texto) + '</p>' +
          '<div class="acciones">' + cfg.boton(a) + '<a class="btn" href="#aviso/' + a.id + '">Ver el aviso</a></div></li>').join('') + '</ul>'
        : cfg.vacio;
    }

    // ---------- registro ----------
    Object.assign(s.vistas, {
      aviso: vistaAviso,
      afiche: vistaAfiche,
      codigo: vistaCodigo,
      afiches: (v) => vistaLista(v, 'afiches'),
      denuncias: (v) => vistaLista(v, 'denuncias'),
    });
    // #aviso/ID y #afiche/ID: el router busca la vista por el hash completo, así
    // que registramos cada una antes de que app.js reaccione al cambio de hash.
    function ruta(hash) {
      const m = /^#?(aviso|afiche)\/([^/?#]+)$/.exec(hash || '');
      if (m && !s.vistas[m[1] + '/' + m[2]]) s.vistas[m[1] + '/' + m[2]] = (v) => (m[1] === 'aviso' ? vistaAviso : vistaAfiche)(v, m[2]);
    }
    ruta(location.hash);
    window.addEventListener('hashchange', () => ruta(location.hash));

    // Cada estación de aviso que aparezca (línea del barrio, hojas del mapa)
    // recibe su pie con las novedades y, si es tuya, el afiche o la denuncia.
    function decorar(raiz) {
      const lis = raiz.matches?.('li.estacion[data-id]') ? [raiz] : raiz.querySelectorAll ? raiz.querySelectorAll('li.estacion[data-id]') : [];
      for (const li of lis) {
        if (li.closest('.com-ficha, .linea-previa') || li.querySelector('.com-pie')) continue;
        const a = estado.avisos.find((x) => x.id === Number(li.dataset.id));
        if (a) li.insertAdjacentHTML('beforeend', pie(a));
      }
    }
    new MutationObserver((cambios) => {
      for (const c of cambios) for (const n of c.addedNodes) if (n.nodeType === 1) decorar(n);
    }).observe(document.body, { childList: true, subtree: true });

    s.entradas?.push(
      { donde: 'comunidad', id: 'com-afiche', titulo: 'Afiche de mascota perdida', texto: 'Para imprimir, con código QR y tiras para arrancar. Te escriben sin ver tu teléfono.', icono: 'i-huella', href: '#afiches', familia: 'mascotas', orden: 30 },
      { donde: 'comunidad', id: 'com-denuncia', titulo: 'Borrador de denuncia', texto: 'Pasa tu aviso de delito a un texto ordenado para la Comisaría Virtual o el *4242.', icono: 'i-doc', href: '#denuncias', familia: 'delito', orden: 40 },
      { donde: 'comunidad', id: 'com-codigo', titulo: 'Código de afiche', texto: '¿Viste un afiche y no puedes escanear el QR? Escribe su código.', icono: 'i-mira', href: '#codigo', familia: 'mascotas', orden: 45 },
      { donde: 'comunidad', id: 'com-datos', titulo: 'Datos abiertos', texto: 'Cuántos avisos hay por semana y por zona, sin datos de nadie. Para juntas de vecinos y municipios.', icono: 'i-semana', href: 'datos.html', familia: 'barrio', orden: 80 },
    );
    Object.assign(s.acciones, {
      'com-votar': votar,
      'com-denuncia': abrirDenuncia,
      'com-copiar': copiarDenuncia,
      'com-compartir': compartirEnlace,
      'com-imprimir': () => { ajustarAfiche(); window.print(); },
      'com-la-vi': () => {
        const campo = $('#com-msj');
        campo?.scrollIntoView({ block: 'center', behavior: reducido() ? 'auto' : 'smooth' });
        campo?.focus({ preventScroll: true });
      },
      'com-rapida': (t) => {
        const campo = $('#com-nov');
        if (!campo) return;
        campo.value = t.dataset.texto;
        $('#com-nov-cont').textContent = campo.value.length + '/' + NOVEDAD_MAX;
        campo.focus();
      },
      'com-papel': (t) => {
        afiche.d.papel = t.dataset.papel;
        guardarAfiche();
        document.querySelectorAll('[data-accion="com-papel"]').forEach((b) => b.setAttribute('aria-pressed', String(b === t)));
        repintarAfiche();
      },
      'com-avisar-mascota': () => {
        Object.assign(estado.borrador, { paso: 2, categoria: 'mascota_perdida', unirA: null });
        s.ir('avisar');
      },
      'com-quitar-foto': () => {
        fotos.delete(afiche.a.id);
        pintarAficheVista('label[for="af-foto"]');
      },
    });
    document.addEventListener('submit', (e) => {
      const f = e.target;
      if (f.id === 'com-form-novedad') { e.preventDefault(); enviarNovedad(f); }
      else if (f.id === 'com-form-mensaje') { e.preventDefault(); enviarMensaje(f); }
      else if (f.id === 'com-afiche-form') e.preventDefault();
      else if (f.id === 'com-form-codigo') {
        e.preventDefault();
        const id = leerCodigo($('#com-cod').value);
        const err = $('#com-cod-error');
        if (id) s.ir('aviso/' + id);
        else { err.textContent = 'Ese código no calza. Revisa las letras y números: son 4 o 5, bajo el código QR.'; $('#com-cod').focus(); }
      }
    });
    document.addEventListener('input', (e) => {
      const t = e.target;
      if (t.id === 'com-nov') $('#com-nov-cont').textContent = t.value.length + '/' + NOVEDAD_MAX;
      else if (t.id === 'com-msj') $('#com-msj-cont').textContent = t.value.length + '/' + MENSAJE_MAX;
      else if (t.dataset?.af && afiche) {
        afiche.d[t.dataset.af] = t.value;
        if (t.id === 'af-desc') $('#af-desc-cont').textContent = t.value.length + '/160';
        guardarAfiche();
        repintarAfiche();
      }
    });
    document.addEventListener('change', (e) => { if (e.target.id === 'af-foto') cargarFoto(e.target); });
  });
})();
