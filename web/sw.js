// Service worker: la app abre aunque no haya señal (solo en navegador).
const CACHE = 'sospechoso-v7';
const BASE = ['./', 'index.html', 'privacidad.html', 'terminos.html', 'estilos.css', 'mundo.css', 'movimiento.css', 'fuentes/jetbrains-mono-latin.woff2', 'fuentes/jetbrains-mono-latin-ext.woff2', 'app.js', 'modulos/vigoris.js', 'modulos/vigoris.css', 'modulos/cuenta.js', 'modulos/cuenta.css', 'modulos/viaje.js', 'modulos/viaje.css', 'modulos/acceso.js', 'modulos/acceso.css', 'modulos/tutorial.js', 'modulos/tutorial.css', 'modulos/bienvenida.js', 'modulos/bienvenida.css', 'documento.css', 'documento.js', 'icono.svg', 'manifest.webmanifest', 'fuentes/atkinson-hyperlegible-next-latin.woff2', 'fuentes/atkinson-hyperlegible-next-latin-ext.woff2'];

self.addEventListener('install', (e) => {
  e.waitUntil(caches.open(CACHE).then((c) => c.addAll(BASE)).then(() => self.skipWaiting()));
});

self.addEventListener('activate', (e) => {
  e.waitUntil(
    caches.keys().then((ks) => Promise.all(ks.filter((k) => k !== CACHE).map((k) => caches.delete(k)))).then(() => self.clients.claim()),
  );
});

self.addEventListener('fetch', (e) => {
  const url = new URL(e.request.url);
  if (e.request.method !== 'GET' || url.pathname.startsWith('/api/')) return;
  e.respondWith(
    fetch(e.request)
      .then((r) => {
        if (r.ok) {
          const copia = r.clone();
          caches.open(CACHE).then((c) => c.put(e.request, copia)).catch(() => {});
        }
        return r;
      })
      .catch(() => caches.match(e.request).then((r) => r || caches.match('index.html'))),
  );
});

// ---------- alertas con la app cerrada (web/modulos/push.js, docs/push.md) ----------
// El navegador ya descifró el contenido (RFC 8291). Nunca trae coordenadas: solo
// en qué zona tuya pasó y a cuántos metros, y los nombres de tus zonas se leen de
// este teléfono.
function sospNombresZonas() {
  return new Promise((ok) => {
    const r = indexedDB.open('sosp-push', 1);
    r.onupgradeneeded = () => r.result.createObjectStore('kv');
    r.onerror = () => ok(null);
    r.onsuccess = () => {
      const db = r.result;
      const pedido = db.transaction('kv', 'readonly').objectStore('kv').get('zonas');
      pedido.onsuccess = () => { db.close(); ok(Array.isArray(pedido.result) ? pedido.result : null); };
      pedido.onerror = () => { db.close(); ok(null); };
    };
  });
}

async function sospMostrarPush(d) {
  const tipo = d && typeof d.tipo === 'string' ? d.tipo : 'aviso';
  const id = Number.isSafeInteger(d && d.id) ? d.id : null;
  let titulo = String((d && d.titulo) || 'SOSpechoso').slice(0, 80);
  let cuerpo = String((d && d.linea) || '').slice(0, 200);
  if (tipo === 'aviso') {
    const nombres = (await sospNombresZonas()) || [];
    const nombre = Number.isInteger(d.zona) ? nombres[d.zona] : undefined;
    titulo += nombre ? ' cerca de ' + nombre : nombre === null ? ' cerca de ti' : ' cerca de tu zona';
    const m = Number(d.metros);
    if (m > 0) cuerpo = 'A unos ' + (m < 1000 ? m.toLocaleString('es-CL') + ' m' : (m / 1000).toLocaleString('es-CL', { maximumFractionDigits: 1 }) + ' km') + '. ' + cuerpo;
  }
  // Con la app a la vista, la app ya avisó: no se repite (salvo en Safari, que exige mostrar cada una).
  const ventanas = await self.clients.matchAll({ type: 'window', includeUncontrolled: true });
  const ua = self.navigator.userAgent;
  const estricto = /AppleWebKit/.test(ua) && !/Chrome|Chromium|Edg|Firefox/.test(ua);
  if (!estricto && tipo !== 'prueba' && ventanas.some((c) => c.focused)) return;
  return self.registration.showNotification(titulo, {
    body: cuerpo,
    icon: 'icono.svg',
    badge: 'icono.svg',
    lang: 'es-CL',
    tag: id ? 'aviso-' + id : 'sosp-' + tipo,
    renotify: tipo === 'aviso',
    silent: tipo === 'cierre',
    requireInteraction: !!(d && d.urgente),
    timestamp: Date.now(),
    data: { id, tipo },
  });
}

self.addEventListener('push', (e) => {
  let d = null;
  try { d = e.data ? e.data.json() : null; } catch { d = null; }
  e.waitUntil(sospMostrarPush(d || { tipo: 'aviso', titulo: 'SOSpechoso', linea: 'Hay un aviso nuevo cerca.' }));
});

self.addEventListener('notificationclick', (e) => {
  e.notification.close();
  const d = e.notification.data || {};
  const vista = d.tipo === 'prueba' ? 'app-cerrada' : 'mapa';
  const destino = new URL(d.id ? './?aviso=' + d.id + '#mapa' : './#' + vista, self.registration.scope).href;
  e.waitUntil((async () => {
    const ventanas = await self.clients.matchAll({ type: 'window', includeUncontrolled: true });
    const abierta = ventanas.find((c) => new URL(c.url).origin === self.location.origin);
    if (abierta) {
      await abierta.focus().catch(() => {});
      abierta.postMessage({ tipo: 'sosp-abrir', id: d.id || null, vista });
      return;
    }
    await self.clients.openWindow(destino);
  })());
});

// Si el navegador renueva la suscripción, se pide otra con la misma clave; la app
// le cuenta al servidor la nueva dirección la próxima vez que se abra.
self.addEventListener('pushsubscriptionchange', (e) => {
  const opciones = e.oldSubscription && e.oldSubscription.options;
  if (opciones) e.waitUntil(self.registration.pushManager.subscribe(opciones).catch(() => {}));
});
