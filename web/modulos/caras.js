// Busca caras dentro del teléfono: la foto nunca sale de aquí. AGPL-3.0-or-later.
// Corre en un Worker para no trabar la pantalla. Detector: pico.js (MIT), en vendor/pico.
/* global pico, importScripts */
'use strict';
importScripts('../vendor/pico/pico.js');
let clasificar = null;
const cargar = async () => {
  if (clasificar) return;
  const r = await fetch('../vendor/pico/facefinder');
  if (!r.ok) throw new Error('sin modelo');
  clasificar = pico.unpack_cascade(new Int8Array(await r.arrayBuffer()));
};
self.onmessage = async (e) => {
  try {
    await cargar();
    const { w, h, rgba, umbral } = e.data;
    const gris = new Uint8Array(w * h);
    for (let i = 0; i < gris.length; i++) gris[i] = (2 * rgba[i * 4] + 7 * rgba[i * 4 + 1] + rgba[i * 4 + 2]) / 10;
    const todas = pico.run_cascade({ pixels: gris, nrows: h, ncols: w, ldim: w }, clasificar, { shiftfactor: 0.1, minsize: 22, maxsize: Math.max(w, h), scalefactor: 1.1 });
    const caras = pico.cluster_detections(todas, 0.2).filter((d) => d[3] > umbral).slice(0, 40).map(([y, x, lado, q]) => ({ x, y, lado, q }));
    self.postMessage({ caras });
  } catch (x) {
    self.postMessage({ error: String(x) });
  }
};
