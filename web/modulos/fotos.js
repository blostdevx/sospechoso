// Módulo fotos: fotos en los avisos, privadas por diseño. AGPL-3.0-or-later.
// En el teléfono la foto se achica a 720p y se vuelve a dibujar en un canvas
// (eso le borra EXIF y GPS). Las caras se buscan en el mismo teléfono (modulos/caras.js)
// y se tapan solas; después la persona tapa con el dedo, o con botones, lo que falte.
// Lo tapado no se puede destapar: se pinta sobre los píxeles. La foto se sube
// después de publicar, así nunca atrasa el aviso.
(window.SOSP_MODULOS = window.SOSP_MODULOS || []).push(function (s) {
  'use strict';
  const { $, $$, esc, ic } = s;
  const MAX = 3;
  const LADO = 1600;
  const LARGO = 1280;
  const CORTO = 720;
  const VENTANA = 30 * 60;
  const ACTIVOS = new Set(['sin_confirmar', 'probable', 'confirmado']);
  const hayDetector = 'Worker' in window;
  const PINCELES = [['Chico', 1.3], ['Mediano', 2.3], ['Grande', 3.6]];
  const GUIA = {
    delito: 'La foto es del lugar o de lo dañado: la reja, la ventana, el auto. Nunca de una persona: no se aceptan fotos de sospechosos.',
    convivencia: 'Fotografía el lugar o el problema, nunca a una persona. No se aceptan fotos de vecinos ni de sospechosos.',
    emergencia: 'Muestra el lugar desde lejos y seguro. No fotografíes a personas heridas ni a quienes están ayudando.',
    mascotas: 'Una foto clara de la mascota ayuda a que vuelva a casa. Que no salgan personas ni patentes.',
    barrio: 'Muestra el problema: el poste, el basural, el corte. Que no salgan personas ni patentes.',
  };
  const firme = (fam) => fam === 'delito' || fam === 'convivencia';

  // Íconos propios, en el mismo trazo que el resto.
  document.querySelector('svg defs')?.insertAdjacentHTML('beforeend',
    '<symbol id="i-camara" viewBox="0 0 24 24"><path d="M3.5 8h3.3l1.8-2.8h6.8L17.2 8h3.3v11h-17z"/><circle cx="12" cy="13.2" r="3.6"/></symbol>' +
    '<symbol id="i-galeria" viewBox="0 0 24 24"><rect x="3" y="4" width="18" height="16" rx="2"/><circle cx="8.5" cy="9.5" r="1.8"/><path d="m21 15.5-5-5L6 20"/></symbol>' +
    '<symbol id="i-tapar" viewBox="0 0 24 24"><rect x="4" y="4" width="16" height="16" rx="2"/><path d="M4 9.3h16M4 14.7h16M9.3 4v16M14.7 4v16"/></symbol>' +
    '<symbol id="i-sube" viewBox="0 0 24 24"><path d="M12 19V5M6 11l6-6 6 6"/></symbol>' +
    '<symbol id="i-baja" viewBox="0 0 24 24"><path d="M12 5v14M6 13l6 6 6-6"/></symbol>');

  // Misma regla que servidor() en app.js: en la APK el servidor es otro origen.
  function base() {
    const propio = s.guardado.leer('servidor', '');
    if (propio) return propio.replace(/\/+$/, '');
    if (!s.enTauri && /^https?:$/.test(location.protocol)) return '';
    return 'https://sospechoso.vigoris.tech';
  }
  const ahora = () => (s.estado.ahora || Math.floor(Date.now() / 1000)) + Math.max(0, Math.round((Date.now() - (s.estado.actualizado || Date.now())) / 1000));
  const aviso = (id) => s.estado.avisos.find((a) => a.id === id);
  const minutosQuedan = (a) => Math.max(0, Math.floor((VENTANA - (ahora() - a.creado)) / 60));
  const puedeAgregar = (a, fotos) => !!a && a.mio && ACTIVOS.has(a.estado) && minutosQuedan(a) >= 1 && fotos.length < MAX;

  // ---------- listas de fotos por aviso ----------
  const listas = new Map(); // id del aviso -> { fotos, t }
  const porPedir = new Set();
  const enCurso = new Set();
  let relojPedir = 0;
  function pedir(ids, { forzar = false } = {}) {
    for (const id of ids) {
      const l = listas.get(id);
      if (!forzar && l && Date.now() - l.t < 60e3) continue;
      if (!enCurso.has(id)) porPedir.add(id);
    }
    if (porPedir.size) { clearTimeout(relojPedir); relojPedir = setTimeout(cargarListas, 30); }
  }
  async function cargarListas() {
    const ids = [...porPedir].slice(0, 100);
    ids.forEach((id) => { porPedir.delete(id); enCurso.add(id); });
    try {
      const r = await s.api('/fotos?incidentes=' + ids.join(','), { conToken: true });
      for (const id of ids) listas.set(id, { fotos: r?.[id] || [], t: Date.now() });
    } catch {
      for (const id of ids) listas.set(id, { fotos: listas.get(id)?.fotos || [], t: Date.now() - 45e3 });
    } finally {
      ids.forEach((id) => enCurso.delete(id));
    }
    ids.forEach(pintarHuecos);
    if (porPedir.size) cargarListas();
  }

  // Las imágenes llegan por fetch y se muestran como data: (la CSP de la APK no
  // deja cargar <img> desde el servidor, pero sí conectarse a él).
  const imagenes = new Map();
  function dataUrl(url) {
    if (!imagenes.has(url)) {
      const p = fetch(url)
        .then((r) => { if (!r.ok) throw new Error(String(r.status)); return r.blob(); })
        .then((b) => new Promise((ok, mal) => { const fr = new FileReader(); fr.onload = () => ok(fr.result); fr.onerror = mal; fr.readAsDataURL(b); }));
      p.catch(() => imagenes.delete(url));
      imagenes.set(url, p);
      if (imagenes.size > 40) imagenes.delete(imagenes.keys().next().value);
    }
    return imagenes.get(url);
  }
  let relojImg = 0;
  function programarCarga() { cancelAnimationFrame(relojImg); relojImg = requestAnimationFrame(cargarImagenes); }
  function cargarImagenes() {
    for (const img of $$('img[data-foto]:not([src])')) {
      if (img.dataset.cargando) continue;
      img.dataset.cargando = '1';
      const url = base() + '/api/v1/fotos/' + img.dataset.foto + (img.dataset.tam === 'mini' ? '?tam=mini' : '');
      dataUrl(url).then((src) => { img.src = src; }, () => {
        delete img.dataset.cargando;
        img.closest('.foto-mini, .foto-det, .marco')?.classList.add('fallo');
      });
    }
  }

  // ---------- en la línea: miniaturas ----------
  const nombreFoto = (f, i, n) => 'Ver foto' + (n > 1 ? ' ' + (i + 1) + ' de ' + n : '') + (f.alt ? ': ' + f.alt : '');
  function miniHtml(a, fotos) {
    return fotos.map((f, i) => '<button class="foto-mini" type="button" data-accion="foto-ver" data-inc="' + a.id + '" data-i="' + i + '" aria-label="' + esc(nombreFoto(f, i, fotos.length)) + '">' +
      '<img alt="" width="' + f.ancho + '" height="' + f.alto + '" data-foto="' + esc(f.id) + '" data-tam="mini" decoding="async"></button>').join('') +
      (puedeAgregar(a, fotos) ? '<button class="foto-mini agregar" type="button" data-accion="foto-galeria" data-inc="' + a.id + '">' + ic('i-camara') + '<span>Agregar foto</span></button>' : '');
  }
  function estacion(a) {
    const l = listas.get(a.id);
    if (!l || Date.now() - l.t > 60e3) pedir([a.id]);
    const html = l ? miniHtml(a, l.fotos) : '';
    if (html) programarCarga();
    return '<div class="fotos-mini" data-fotos-de="' + a.id + '"' + (html ? '' : ' hidden') + '>' + html + '</div>';
  }
  function pintarHuecos(id) {
    const a = aviso(id);
    const l = listas.get(id);
    if (!a || !l) return;
    for (const caja of $$('[data-fotos-de="' + id + '"]')) {
      const html = miniHtml(a, l.fotos);
      caja.innerHTML = html;
      caja.hidden = !html;
    }
    pintarDetalle(id);
    programarCarga();
  }

  // ---------- en el detalle del aviso ----------
  function pintarDetalle(id) {
    const caja = $('[data-fotos-det="' + id + '"]');
    const a = aviso(id);
    if (!caja || !a) return;
    const fotos = listas.get(id)?.fotos || [];
    const agregar = puedeAgregar(a, fotos);
    caja.hidden = !fotos.length && !agregar;
    caja.innerHTML = (fotos.length ? '<h3 class="solo-lector">Fotos del aviso</h3><div class="fotos-fila">' + fotos.map((f, i) =>
      '<button class="foto-det" type="button" data-accion="foto-ver" data-inc="' + id + '" data-i="' + i + '" aria-label="' + esc(nombreFoto(f, i, fotos.length)) + '">' +
      '<img alt="" width="' + f.ancho + '" height="' + f.alto + '" data-foto="' + esc(f.id) + '"' + (fotos.length > 1 ? ' data-tam="mini"' : '') + ' decoding="async"></button>').join('') + '</div>' : '') +
      (agregar ? '<div class="acciones"><button class="btn" type="button" data-accion="foto-camara" data-inc="' + id + '">' + ic('i-camara') + 'Sacar foto</button>' +
        '<button class="btn" type="button" data-accion="foto-galeria" data-inc="' + id + '">' + ic('i-galeria') + 'De la galería</button></div>' +
        '<p class="suave chico">Puedes sumar fotos a tu aviso por ' + s.plural(minutosQuedan(a), 'minuto', 'minutos') + ' más.</p>' : '');
    programarCarga();
  }
  s.oir('detalle', (d) => {
    if (!d?.caja || !d.aviso) return;
    const sec = document.createElement('section');
    sec.className = 'fotos-det';
    sec.dataset.fotosDet = d.aviso.id;
    sec.hidden = true;
    const cuerpo = $('#det-cuerpo');
    const colocar = () => {
      const texto = cuerpo?.isConnected && cuerpo.querySelector('.det-texto');
      if (texto) { if (texto.nextElementSibling !== sec) texto.after(sec); } else if (!sec.isConnected) d.caja.append(sec);
    };
    colocar();
    if (cuerpo && window.MutationObserver) new MutationObserver(colocar).observe(cuerpo, { childList: true });
    pintarDetalle(d.aviso.id);
    pedir([d.aviso.id], { forzar: true });
  });
  s.oir('avisos', (lista) => pedir((lista || []).map((a) => a.id)));

  // ---------- visor: la foto en grande ----------
  function abrirVisor(id, i) {
    const fotos = listas.get(id)?.fotos || [];
    if (!fotos.length) return;
    i = Math.max(0, Math.min(i, fotos.length - 1));
    const f = fotos[i];
    const a = aviso(id);
    const c = s.CAT[a?.categoria] || s.CAT.otro;
    const n = fotos.length;
    s.abrirHoja('<header><h2 id="hoja-titulo" tabindex="-1" data-primero>' + (n > 1 ? 'Foto ' + (i + 1) + ' de ' + n : 'Foto') + (a ? ': ' + esc(a.nombre) : '') + '</h2>' +
        '<button class="btn icono" type="button" data-cerrar aria-label="Cerrar">' + ic('i-x') + '</button></header>' +
      '<figure class="foto-grande fam-' + c.familia + '"><div class="marco"><img data-foto="' + esc(f.id) + '" width="' + f.ancho + '" height="' + f.alto + '" alt="' + esc(f.alt || 'Foto del aviso, sin descripción') + '"></div>' +
        '<figcaption>' + (f.alt ? esc(f.alt) : '<span class="suave">Quien la subió no agregó una descripción.</span>') + '</figcaption></figure>' +
      (n > 1 ? '<div class="fotos-nav"><button class="btn" type="button" data-accion="foto-ver" data-inc="' + id + '" data-i="' + ((i - 1 + n) % n) + '">' + ic('i-vuelve') + 'Anterior</button>' +
        '<button class="btn" type="button" data-accion="foto-ver" data-inc="' + id + '" data-i="' + ((i + 1) % n) + '">Siguiente' + ic('i-sigue') + '</button></div>' : '') +
      '<p class="nota-privacidad">' + ic('i-escudo') + '<span>Quien avisó tapó caras y patentes, y la app le quitó al archivo la ubicación y los datos ocultos. Subida a las ' + s.hora(f.creado).replace(/\.$/, '') + '.</span></p>' +
      '<div class="acciones">' + (a ? '<button class="btn" type="button" data-accion="foto-volver" data-inc="' + id + '">' + ic('i-vuelve') + 'Volver al aviso</button>' : '') +
        (f.mia ? '<button class="btn" type="button" data-accion="foto-borrar" data-inc="' + id + '" data-foto="' + esc(f.id) + '">' + ic('i-basura') + '<span>Borrar esta foto</span></button>'
          : (a ? '<button class="btn" type="button" data-opciones="' + id + '" aria-haspopup="dialog">' + ic('i-bandera') + 'Se ve una cara o una patente</button>' : '')) + '</div>');
    programarCarga();
  }
  let confirmaBorrar = null;
  async function borrarFoto(t) {
    const id = Number(t.dataset.inc);
    const clave = t.dataset.foto;
    if (confirmaBorrar !== clave) {
      confirmaBorrar = clave;
      t.querySelector('span').textContent = '¿Seguro? Toca otra vez para borrarla';
      setTimeout(() => { if (confirmaBorrar === clave) confirmaBorrar = null; if (t.isConnected) t.querySelector('span').textContent = 'Borrar esta foto'; }, 5000);
      return;
    }
    confirmaBorrar = null;
    t.classList.add('cargando');
    t.disabled = true;
    try {
      await s.api('/fotos/' + clave, { metodo: 'DELETE', auth: true });
      const l = listas.get(id);
      if (l) l.fotos = l.fotos.filter((f) => f.id !== clave);
      s.cerrarHoja();
      pintarHuecos(id);
      s.tostada('Foto borrada. Ya no la ve nadie.');
    } catch (e) {
      t.classList.remove('cargando');
      t.disabled = false;
      s.tostada(e.sinRed ? 'Sin conexión. Inténtalo cuando vuelva la señal.' : e.message);
    }
  }

  // ---------- en Avisar: adjuntar antes de publicar ----------
  let adjuntas = [];
  let borradorDe = null;
  const categoriaActual = () => s.CAT[s.estado.borrador.categoria] || null;
  function seccionHtml() {
    const c = categoriaActual();
    const fam = c?.familia || 'barrio';
    const urgente = !!c?.urgente;
    const lleno = adjuntas.length >= MAX;
    const cuerpo =
      (urgente ? '<p>Primero publica: la foto se sube después y no atrasa el aviso.</p>' : '') +
      '<p class="fotos-guia' + (firme(fam) ? ' firme' : '') + '">' + ic(firme(fam) ? 'i-alto' : 'i-info') + '<span>' + GUIA[fam] + '</span></p>' +
      (adjuntas.length ? '<ul class="fotos-adjuntas" aria-label="Fotos listas para subir">' + adjuntas.map((f, i) =>
        '<li><img src="' + f.mini + '" alt="' + esc(f.alt || 'Foto ' + (i + 1) + ', sin descripción') + '" width="' + f.ancho + '" height="' + f.alto + '">' +
        '<button class="enlace" type="button" data-accion="foto-quitar" data-i="' + i + '" aria-label="Quitar la foto ' + (i + 1) + '">Quitar</button></li>').join('') + '</ul>' : '') +
      (lleno ? '<p class="suave chico">Ya tienes 3 fotos, el máximo por aviso.</p>'
        : '<div class="acciones"><button class="btn" type="button" data-accion="foto-camara">' + ic('i-camara') + 'Sacar foto</button>' +
          '<button class="btn" type="button" data-accion="foto-galeria">' + ic('i-galeria') + 'De la galería</button></div>') +
      '<p class="suave chico">Antes de subirla, la app le quita la ubicación y los datos ocultos del archivo. También intenta tapar las caras: revísalas tú, y tapa patentes y números de casa.</p>';
    const extra = ' <span class="suave">(opcional' + (adjuntas.length ? ', ' + adjuntas.length + ' de ' + MAX : '') + ')</span>';
    const titulo = 'Foto' + extra;
    if (urgente) {
      return '<details class="seccion fotos-aviso" id="fotos-aviso"' + (adjuntas.length ? ' open' : '') + '><summary><span id="t-fotos" tabindex="-1">' + ic('i-camara') + '<span>Agregar una foto' + extra + '</span></span></summary>' + cuerpo + '</details>';
    }
    return '<section class="seccion fotos-aviso" id="fotos-aviso" aria-labelledby="t-fotos"><h2 id="t-fotos" tabindex="-1">' + titulo + '</h2>' + cuerpo + '</section>';
  }
  function repintarSeccion() {
    const sec = $('#fotos-aviso');
    if (sec) sec.outerHTML = seccionHtml();
  }
  function previaHtml() {
    if (!adjuntas.length) return '';
    return '<div class="fotos-mini previa">' + adjuntas.map((f, i) => '<img src="' + f.mini + '" alt="' + esc(f.alt || 'Foto ' + (i + 1) + ', sin descripción') + '" width="' + f.ancho + '" height="' + f.alto + '">').join('') + '</div>' +
      '<p class="suave chico">' + s.plural(adjuntas.length, 'foto se sube', 'fotos se suben') + ' justo después de publicar.</p>';
  }
  s.oir('avisar', (b) => {
    if (borradorDe && b !== borradorDe && adjuntas.length) {
      adjuntas = [];
      s.tostada('La foto no se subió: el aviso quedó esperando señal.');
    }
    borradorDe = b;
    if (b.paso === 2) {
      const ancla = $('#mismos') || $('#seguir')?.closest('.acciones');
      ancla?.insertAdjacentHTML('beforebegin', seccionHtml());
    } else if (b.paso === 3) {
      $('.linea-previa .estacion .texto')?.insertAdjacentHTML('afterend', previaHtml());
    }
  });

  // ---------- después de publicar ----------
  let fallidas = null;
  function cajaListo() {
    const sec = $('#vista .seccion.vacio');
    if (!sec) return null;
    let caja = $('#fotos-subida');
    if (!caja) {
      const ancla = sec.querySelector(':scope > .acciones');
      const html = '<div class="fotos-subida" id="fotos-subida" role="status"></div>';
      if (ancla) ancla.insertAdjacentHTML('beforebegin', html); else sec.insertAdjacentHTML('beforeend', html);
      caja = $('#fotos-subida');
    }
    return caja;
  }
  async function subirVarias(id, fotos) {
    const caja = cajaListo();
    const mostrar = (clase, html) => { if (caja?.isConnected) { caja.className = 'fotos-subida ' + clase; caja.innerHTML = html; } };
    const malas = [];
    let error = '';
    for (let i = 0; i < fotos.length; i++) {
      mostrar('', ic('i-sube') + '<span>Subiendo ' + (fotos.length > 1 ? 'foto ' + (i + 1) + ' de ' + fotos.length : 'la foto') + '…</span>');
      try { await subir(id, fotos[i]); } catch (e) { malas.push(fotos[i]); error = e.message; }
    }
    listas.delete(id);
    pedir([id], { forzar: true });
    const buenas = fotos.length - malas.length;
    if (!malas.length) {
      mostrar('ok', ic('i-check') + '<span>' + (buenas > 1 ? 'Listo: ' + buenas + ' fotos agregadas al aviso.' : 'Listo: la foto quedó en el aviso.') + '</span>');
      if (!caja?.isConnected) s.tostada('Foto agregada al aviso.');
      fallidas = null;
      return;
    }
    fallidas = { id, fotos: malas };
    mostrar('fallo', ic('i-alto') + '<span>' + (buenas ? buenas + ' subida, ' : '') + s.plural(malas.length, 'foto no se subió', 'fotos no se subieron') + ': ' + esc(error) +
      ' Tu aviso sí se publicó.</span><button class="btn" type="button" data-accion="foto-reintentar">Reintentar</button>');
    if (!caja?.isConnected) s.tostada('La foto no se subió, pero tu aviso sí se publicó.');
  }
  s.oir('publicado', (inc) => {
    const fotos = adjuntas;
    adjuntas = [];
    borradorDe = s.estado.borrador;
    if (!inc?.id) return;
    if (fotos.length) { subirVarias(inc.id, fotos); return; }
    // En urgencias la foto se ofrece recién ahora: el aviso ya salió.
    const c = s.CAT[inc.categoria];
    const caja = c?.urgente && cajaListo();
    if (caja) {
      caja.className = 'fotos-subida ofrecer';
      caja.innerHTML = '<span>¿Tienes una foto del lugar, tomada desde lejos y seguro? Puedes sumarla durante 30 minutos.</span>' +
        '<div class="acciones"><button class="btn" type="button" data-accion="foto-camara" data-inc="' + inc.id + '">' + ic('i-camara') + 'Sacar foto</button>' +
        '<button class="btn" type="button" data-accion="foto-galeria" data-inc="' + inc.id + '">' + ic('i-galeria') + 'De la galería</button></div>';
    }
  });

  async function subir(id, foto) {
    const token = s.guardado.leer('token', null);
    const ctrl = new AbortController();
    const reloj = setTimeout(() => ctrl.abort(), 60000);
    let r;
    try {
      r = await fetch(base() + '/api/v1/incidentes/' + id + '/fotos' + (foto.alt ? '?alt=' + encodeURIComponent(foto.alt) : ''), {
        method: 'POST', body: foto.blob, signal: ctrl.signal,
        headers: { 'Content-Type': foto.blob.type || 'image/jpeg', Authorization: 'Bearer ' + token },
      });
    } catch {
      throw new Error('Sin conexión.');
    } finally {
      clearTimeout(reloj);
    }
    const datos = await r.json().catch(() => null);
    if (!r.ok) throw new Error(r.status === 413 ? 'La foto pesa más de 2 MB.' : datos?.error || 'Error ' + r.status);
    return datos;
  }

  // ---------- elegir la foto ----------
  function elegir(camara, destino) {
    const inp = document.createElement('input');
    inp.type = 'file';
    inp.accept = 'image/*';
    inp.className = 'oculto';
    if (camara) inp.setAttribute('capture', 'environment');
    inp.addEventListener('change', () => {
      const f = inp.files && inp.files[0];
      inp.remove();
      if (f) abrirEditor(f, destino);
    });
    document.body.appendChild(inp);
    inp.click();
  }
  async function leer(f) {
    if (window.createImageBitmap) {
      try { return await createImageBitmap(f, { imageOrientation: 'from-image' }); } catch { /* opción no soportada */ }
      try { return await createImageBitmap(f); } catch { /* sigue */ }
    }
    // Respaldo con data: (la CSP no permite blob: en imágenes).
    const url = await new Promise((ok, mal) => { const fr = new FileReader(); fr.onload = () => ok(fr.result); fr.onerror = mal; fr.readAsDataURL(f); });
    const img = new Image();
    img.src = url;
    await img.decode();
    return img;
  }

  // ---------- editor: tapar ----------
  let ed = null;
  async function abrirEditor(archivo, destino) {
    if (archivo.type && !/^image\//.test(archivo.type)) { s.tostada('Eso no es una foto. Elige una imagen.'); return; }
    let fuente;
    try { fuente = await leer(archivo); } catch { s.tostada('No pudimos abrir esa foto. Prueba con otra.'); return; }
    const W = fuente.naturalWidth || fuente.width;
    const H = fuente.naturalHeight || fuente.height;
    const k = Math.min(1, LADO / Math.max(W, H));
    const canvas = document.createElement('canvas');
    canvas.width = Math.max(1, Math.round(W * k));
    canvas.height = Math.max(1, Math.round(H * k));
    const ctx = canvas.getContext('2d', { willReadFrequently: true });
    ctx.imageSmoothingQuality = 'high';
    ctx.drawImage(fuente, 0, 0, canvas.width, canvas.height);
    fuente.close?.();
    ed = {
      canvas, ctx, destino,
      B: Math.max(12, Math.round(Math.max(canvas.width, canvas.height) / 36)),
      hechos: new Set(), mira: { x: canvas.width / 2, y: canvas.height / 2 }, pincel: 1, arrastre: null, tapados: 0,
    };
    prepararLienzo(ed);
    pintarEditor();
    detectarCaras(ed);
  }
  const fam = () => (ed?.destino?.id ? s.CAT[aviso(ed.destino.id)?.categoria] : categoriaActual())?.familia || 'barrio';
  function pintarEditor() {
    const f = fam();
    s.abrirHoja('<header><h2 id="hoja-titulo" tabindex="-1" data-primero>Tapa lo que no debe verse</h2>' +
        '<button class="btn icono" type="button" data-cerrar aria-label="Cerrar sin usar la foto">' + ic('i-x') + '</button></header>' +
      '<p>Toca o arrastra sobre caras, patentes y números de casa. Lo que tapes no se puede destapar.</p>' +
      (firme(f) ? '<p class="fotos-guia firme">' + ic('i-alto') + '<span>' + GUIA[f] + '</span></p>' : '') +
      '<p class="fotos-caras" id="foto-caras" role="status">' + (hayDetector ? ic('i-mira') + '<span>Buscando caras para taparlas…</span>'
        : ic('i-info') + '<span>Este teléfono no tapa caras solo. Revisa la foto con calma y tápalas tú.</span>') + '</p>' +
      '<div class="editor-foto"><div class="lienzo"><div class="mira" aria-hidden="true"></div></div>' +
        '<p class="solo-lector" id="mira-pos" aria-live="polite"></p>' +
        '<div class="pincel"><p class="etiqueta" id="t-pincel">Tamaño del pincel</p><div class="segmentos" role="group" aria-labelledby="t-pincel">' +
          PINCELES.map(([n], i) => '<button type="button" data-accion="foto-pincel" data-i="' + i + '" aria-pressed="' + (i === ed.pincel) + '">' + n + '</button>').join('') + '</div></div>' +
        '<details class="sin-arrastrar"><summary>Tapar con botones, sin arrastrar</summary>' +
          '<p class="suave chico">Mueve la mira hasta lo que quieras tapar y toca Tapar aquí. Con teclado: flechas y Enter sobre la foto.</p>' +
          '<div class="mando"><div class="cruceta" role="group" aria-label="Mover la mira">' +
            '<button class="btn icono arriba" type="button" data-accion="foto-mover" data-dx="0" data-dy="-1" aria-label="Mover la mira arriba">' + ic('i-sube') + '</button>' +
            '<button class="btn icono izq" type="button" data-accion="foto-mover" data-dx="-1" data-dy="0" aria-label="Mover la mira a la izquierda">' + ic('i-vuelve') + '</button>' +
            '<button class="btn icono der" type="button" data-accion="foto-mover" data-dx="1" data-dy="0" aria-label="Mover la mira a la derecha">' + ic('i-sigue') + '</button>' +
            '<button class="btn icono abajo" type="button" data-accion="foto-mover" data-dx="0" data-dy="1" aria-label="Mover la mira abajo">' + ic('i-baja') + '</button>' +
          '</div><button class="btn tapar" type="button" data-accion="foto-tapar">' + ic('i-tapar') + 'Tapar aquí</button></div></details></div>' +
      '<div class="campo"><label for="foto-alt">Describe la foto para quien no puede verla <span class="suave">(opcional)</span></label>' +
        '<input id="foto-alt" maxlength="150" autocomplete="off" placeholder="' + esc(f === 'mascotas' ? 'Ej: Perrita café con collar rojo' : f === 'barrio' ? 'Ej: Poste apagado frente a la plaza' : 'Ej: Reja doblada en la entrada del pasaje') + '" aria-describedby="foto-alt-ayuda">' +
        '<p class="suave chico" id="foto-alt-ayuda">Cuenta qué se ve del lugar o de lo dañado, nunca cómo es una persona.</p></div>' +
      '<div class="foto-cierre"><label class="opcion foto-revisada"><input type="checkbox" id="foto-revisada"><span><b>' +
        (firme(f) ? 'Revisé: la foto es del lugar, no de una persona, y no se ven caras ni patentes (o las tapé).' : 'Revisé: no se ven caras ni patentes, o las tapé.') +
        '</b><span class="suave">Fíjate también en reflejos, ventanas y números de casa.</span></span></label>' +
      '<p class="error-campo" id="foto-error" role="alert"></p></div>' +
      '<div class="acciones apiladas"><button class="btn primario grande" type="button" data-accion="foto-usar">' + ic('i-check') + (ed.destino.id ? 'Subir esta foto' : 'Usar esta foto') + '</button>' +
        '<button class="enlace" type="button" data-accion="foto-otra">Elegir otra foto</button></div>');
    $('#hoja .lienzo').prepend(ed.canvas);
    moverMira(ed.mira, false);
  }
  function prepararLienzo(e) {
    const c = e.canvas;
    c.tabIndex = 0;
    c.setAttribute('role', 'application');
    c.setAttribute('aria-roledescription', 'editor de foto');
    c.setAttribute('aria-label', 'Tu foto. Flechas para mover la mira, Enter para tapar.');
    c.setAttribute('aria-describedby', 'mira-pos');
    const punto = (ev) => {
      const r = c.getBoundingClientRect();
      return { x: (ev.clientX - r.left) * c.width / r.width, y: (ev.clientY - r.top) * c.height / r.height };
    };
    c.addEventListener('pointerdown', (ev) => {
      if (ev.button > 0) return;
      ev.preventDefault();
      c.setPointerCapture?.(ev.pointerId);
      e.arrastre = punto(ev);
      pincelar(e.arrastre);
      moverMira(e.arrastre, false);
    });
    c.addEventListener('pointermove', (ev) => {
      const p = punto(ev);
      moverMira(p, false);
      if (!e.arrastre) return;
      const a = e.arrastre;
      const d = Math.hypot(p.x - a.x, p.y - a.y);
      const paso = e.B / 2;
      for (let t = paso; t < d; t += paso) pincelar({ x: a.x + (p.x - a.x) * t / d, y: a.y + (p.y - a.y) * t / d });
      pincelar(p);
      e.arrastre = p;
    });
    const fin = () => {
      if (!e.arrastre) return;
      e.arrastre = null;
      anunciar(e.tapados ? 'Tapado.' : '');
    };
    c.addEventListener('pointerup', fin);
    c.addEventListener('pointercancel', fin);
    c.addEventListener('keydown', (ev) => {
      const pasos = { ArrowUp: [0, -1], ArrowDown: [0, 1], ArrowLeft: [-1, 0], ArrowRight: [1, 0] };
      if (pasos[ev.key]) { ev.preventDefault(); mover(...pasos[ev.key], ev.shiftKey ? 3 : 1); return; }
      if (ev.key === 'Enter' || ev.key === ' ') { ev.preventDefault(); taparAqui(); }
    });
  }
  const radio = () => ed.B * PINCELES[ed.pincel][1];
  function zona(p) {
    const h = ['a la izquierda', 'al centro', 'a la derecha'][Math.min(2, Math.floor(p.x / ed.canvas.width * 3))];
    const v = ['arriba', 'al medio', 'abajo'][Math.min(2, Math.floor(p.y / ed.canvas.height * 3))];
    return v === 'al medio' && h === 'al centro' ? 'en el centro' : v + ' ' + h;
  }
  function anunciar(extra) {
    const el = $('#mira-pos');
    if (el && ed) el.textContent = [extra, 'Mira ' + zona(ed.mira) + '.'].filter(Boolean).join(' ');
  }
  function moverMira(p, avisar = true) {
    if (!ed) return;
    const c = ed.canvas;
    ed.mira = { x: Math.max(0, Math.min(c.width, p.x)), y: Math.max(0, Math.min(c.height, p.y)) };
    const m = $('#hoja .mira');
    if (m) {
      m.style.left = (ed.mira.x / c.width * 100) + '%';
      m.style.top = (ed.mira.y / c.height * 100) + '%';
      m.style.width = (radio() * 2 / c.width * 100) + '%';
    }
    if (avisar) anunciar();
  }
  function mover(dx, dy, veces = 1) {
    const paso = Math.max(ed.B, Math.round(Math.max(ed.canvas.width, ed.canvas.height) / 16)) * veces;
    moverMira({ x: ed.mira.x + dx * paso, y: ed.mira.y + dy * paso });
  }
  function taparAqui() {
    if (!ed) return;
    const n = pincelar(ed.mira);
    anunciar(n ? 'Tapado ' + zona(ed.mira) + '.' : 'Esa zona ya estaba tapada.');
  }
  const pincelar = (p) => {
    const r = radio();
    return taparZona(p.x - r, p.y - r, p.x + r, p.y + r, (mx, my, x0, y0, B) =>
      Math.hypot(mx - p.x, my - p.y) <= r || (p.x >= x0 && p.x < x0 + B && p.y >= y0 && p.y < y0 + B));
  };
  // Pixelado fuerte en una grilla fija: cada bloque queda de un solo color
  // (promedio con un poco de ruido) y se marca como hecho, así no se puede
  // recuperar ni «destapar». Se pinta sobre los píxeles del canvas.
  function taparZona(ax, ay, bx, by, dentro = () => true) {
    const { ctx, canvas, B, hechos } = ed;
    const cols = Math.ceil(canvas.width / B);
    const filas = Math.ceil(canvas.height / B);
    const c0 = Math.max(0, Math.floor(ax / B)), c1 = Math.min(cols - 1, Math.floor(bx / B));
    const f0 = Math.max(0, Math.floor(ay / B)), f1 = Math.min(filas - 1, Math.floor(by / B));
    if (c1 < c0 || f1 < f0) return 0;
    const x0 = c0 * B, y0 = f0 * B;
    const w = Math.min(canvas.width, (c1 + 1) * B) - x0, h = Math.min(canvas.height, (f1 + 1) * B) - y0;
    let img = null;
    let n = 0;
    for (let f = f0; f <= f1; f++) {
      for (let c = c0; c <= c1; c++) {
        const clave = f * cols + c;
        if (hechos.has(clave) || !dentro(c * B + B / 2, f * B + B / 2, c * B, f * B, B)) continue;
        img ||= ctx.getImageData(x0, y0, w, h);
        const d = img.data;
        const bx0 = c * B - x0, by0 = f * B - y0, bx1 = Math.min(bx0 + B, w), by1 = Math.min(by0 + B, h);
        let r = 0, g = 0, b = 0, m = 0;
        for (let y = by0; y < by1; y++) for (let x = bx0; x < bx1; x++) { const i = (y * w + x) * 4; r += d[i]; g += d[i + 1]; b += d[i + 2]; m++; }
        const ruido = () => (Math.random() - 0.5) * 18;
        const col = [r / m + ruido(), g / m + ruido(), b / m + ruido()].map((v) => Math.max(0, Math.min(255, Math.round(v))));
        for (let y = by0; y < by1; y++) for (let x = bx0; x < bx1; x++) { const i = (y * w + x) * 4; d[i] = col[0]; d[i + 1] = col[1]; d[i + 2] = col[2]; d[i + 3] = 255; }
        hechos.add(clave);
        n++;
      }
    }
    if (img) ctx.putImageData(img, x0, y0);
    ed.tapados += n;
    return n;
  }
  // Las caras se buscan aquí mismo, en un Worker: derecha y con la foto inclinada
  // a cada lado, porque el detector solo conoce caras más o menos derechas.
  const GIROS = [0, -0.45, 0.45];
  const LADO_BUSCA = 720;
  async function buscarCaras(canvas) {
    const obrero = new Worker('modulos/caras.js');
    const pedir = (m) => new Promise((ok, mal) => {
      const reloj = setTimeout(() => mal(new Error('demora')), 15000);
      obrero.onmessage = (r) => { clearTimeout(reloj); if (r.data.error) mal(new Error(r.data.error)); else ok(r.data.caras); };
      obrero.onerror = () => { clearTimeout(reloj); mal(new Error('sin detector')); };
      obrero.postMessage(m, [m.rgba.buffer]);
    });
    try {
      const k = Math.min(1, LADO_BUSCA / Math.max(canvas.width, canvas.height));
      const w = Math.round(canvas.width * k), h = Math.round(canvas.height * k);
      const c = document.createElement('canvas');
      c.width = w;
      c.height = h;
      const x = c.getContext('2d', { willReadFrequently: true });
      const halladas = [];
      for (const giro of GIROS) {
        x.setTransform(1, 0, 0, 1, 0, 0);
        x.clearRect(0, 0, w, h);
        x.translate(w / 2, h / 2);
        x.rotate(giro);
        x.drawImage(canvas, -w / 2, -h / 2, w, h);
        const caras = await pedir({ w, h, rgba: x.getImageData(0, 0, w, h).data, umbral: giro ? 8 : 5 });
        const co = Math.cos(-giro), se = Math.sin(-giro);
        for (const f of caras) {
          const dx = f.x - w / 2, dy = f.y - h / 2;
          const cara = { x: (dx * co - dy * se + w / 2) / k, y: (dx * se + dy * co + h / 2) / k, lado: f.lado / k };
          if (!halladas.some((o) => Math.hypot(o.x - cara.x, o.y - cara.y) < Math.max(o.lado, cara.lado) * 0.5)) halladas.push(cara);
        }
      }
      return halladas;
    } finally { obrero.terminate(); }
  }
  async function detectarCaras(e) {
    if (!hayDetector) return;
    let caras = null;
    try { caras = await buscarCaras(e.canvas); } catch { /* la persona las tapa a mano */ }
    if (ed !== e) return;
    for (const f of caras || []) taparZona(f.x - f.lado * 0.65, f.y - f.lado * 0.75, f.x + f.lado * 0.65, f.y + f.lado * 0.75);
    const caja = $('#foto-caras');
    if (!caja) return;
    caja.innerHTML = caras === null ? ic('i-info') + '<span>No pudimos buscar caras en esta foto. Revísala con calma y tápalas tú.</span>'
      : caras.length ? ic('i-check') + '<span>Tapamos ' + s.plural(caras.length, 'cara', 'caras') + ' automáticamente. Revisa si quedó alguna, y tapa patentes y números de casa.</span>'
        : ic('i-info') + '<span>No encontramos caras, pero el detector a veces no las ve. Revisa la foto con calma.</span>';
    caja.classList.toggle('ok', !!caras?.length);
  }

  // ---------- exportar: el canvas se vuelve a codificar (sin EXIF ni GPS) ----------
  const aBlob = (c, tipo, q) => new Promise((ok) => c.toBlob(ok, tipo, q));
  async function exportar(c) {
    // Se edita en grande, para encontrar bien las caras, y se manda en 720p.
    const k = Math.min(1, LARGO / Math.max(c.width, c.height), CORTO / Math.min(c.width, c.height));
    const m = document.createElement('canvas');
    m.width = Math.round(c.width * k);
    m.height = Math.round(c.height * k);
    const x = m.getContext('2d');
    x.imageSmoothingQuality = 'high';
    x.drawImage(c, 0, 0, m.width, m.height);
    let blob = await aBlob(m, 'image/webp', 0.8);
    if (!blob || blob.type !== 'image/webp') blob = await aBlob(m, 'image/jpeg', 0.8);
    return blob;
  }
  function miniatura(c, lado = 240) {
    const k = Math.min(1, lado / Math.max(c.width, c.height));
    const m = document.createElement('canvas');
    m.width = Math.round(c.width * k);
    m.height = Math.round(c.height * k);
    m.getContext('2d').drawImage(c, 0, 0, m.width, m.height);
    return m.toDataURL('image/jpeg', 0.75);
  }
  async function usar(boton) {
    const error = $('#foto-error');
    const revisada = $('#foto-revisada');
    if (!revisada.checked) {
      error.textContent = 'Marca que revisaste la foto antes de usarla.';
      revisada.focus();
      return;
    }
    const alt = $('#foto-alt').value.trim().replace(/\s+/g, ' ').slice(0, 150);
    boton.classList.add('cargando');
    boton.disabled = true;
    const e = ed;
    const blob = await exportar(e.canvas);
    if (!blob) {
      error.textContent = 'No pudimos preparar la foto. Prueba con otra.';
      boton.classList.remove('cargando');
      boton.disabled = false;
      return;
    }
    const foto = { blob, alt, mini: miniatura(e.canvas), ancho: e.canvas.width, alto: e.canvas.height };
    if (e.destino.id) {
      try {
        await subir(e.destino.id, foto);
      } catch (err) {
        error.textContent = 'No se subió: ' + err.message;
        boton.classList.remove('cargando');
        boton.disabled = false;
        return;
      }
      ed = null;
      listas.delete(e.destino.id);
      s.cerrarHoja();
      pedir([e.destino.id], { forzar: true });
      const caja = $('#fotos-subida');
      if (caja) { caja.className = 'fotos-subida ok'; caja.innerHTML = ic('i-check') + '<span>Listo: la foto quedó en el aviso.</span>'; }
      s.tostada('Foto agregada al aviso.');
      return;
    }
    adjuntas.push(foto);
    ed = null;
    s.cerrarHoja();
    repintarSeccion();
    $('#t-fotos')?.focus();
    s.tostada(categoriaActual()?.urgente ? 'Foto lista. Se sube justo después de publicar.' : 'Foto lista. Se sube cuando publiques el aviso.');
  }

  // ---------- acciones ----------
  const destinoDe = (t) => (t.dataset.inc ? { id: Number(t.dataset.inc) } : {});
  Object.assign(s.acciones, {
    'foto-camara': (t) => elegir(true, destinoDe(t)),
    'foto-galeria': (t) => elegir(false, destinoDe(t)),
    'foto-otra': () => { const d = ed?.destino || {}; s.cerrarHoja(); ed = null; elegir(false, d); },
    'foto-usar': (t) => { if (ed) usar(t); },
    'foto-pincel': (t) => {
      if (!ed) return;
      ed.pincel = Number(t.dataset.i);
      $$('[data-accion="foto-pincel"]').forEach((b) => b.setAttribute('aria-pressed', String(b === t)));
      moverMira(ed.mira, false);
    },
    'foto-mover': (t) => { if (ed) mover(Number(t.dataset.dx), Number(t.dataset.dy)); },
    'foto-tapar': () => taparAqui(),
    'foto-quitar': (t) => {
      adjuntas.splice(Number(t.dataset.i), 1);
      repintarSeccion();
      $('#t-fotos')?.focus();
    },
    'foto-ver': (t) => abrirVisor(Number(t.dataset.inc), Number(t.dataset.i || 0)),
    'foto-volver': (t) => s.abrirAviso?.(Number(t.dataset.inc)),
    'foto-borrar': (t) => borrarFoto(t),
    'foto-reintentar': () => { if (fallidas) { const f = fallidas; fallidas = null; subirVarias(f.id, f.fotos); } },
  });
  document.addEventListener('change', (e) => { if (e.target.id === 'foto-revisada' && e.target.checked) $('#foto-error').textContent = ''; });

  // Enganche de estacionHtml en app.js: miniaturas en la línea.
  s.fotos = { estacion };
});
