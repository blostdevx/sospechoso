// Informe de transparencia: lee /api/v1/transparencia y lo pinta por semana.
(() => {
  'use strict';
  const $ = (s, r = document) => r.querySelector(s);
  const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]);
  const nf = new Intl.NumberFormat('es-CL');
  // Las semanas parten el lunes a medianoche UTC.
  const dia = new Intl.DateTimeFormat('es-CL', { day: 'numeric', month: 'long', timeZone: 'UTC' });
  const rango = (s) => dia.format(new Date(s.inicio * 1000)) + ' al ' + dia.format(new Date(s.fin * 1000));
  const plural = (n, uno, varios) => nf.format(n) + ' ' + (n === 1 ? uno : varios);
  const suma = (o) => Object.values(o || {}).reduce((a, b) => a + b, 0);
  const cifra = (n, que, extra = '') => '<div class="op-cifra"><b>' + nf.format(n) + '</b><span>' + esc(que) + '</span>' + (extra ? '<span class="suave chico">' + esc(extra) + '</span>' : '') + '</div>';

  function desglose(titulo, valores, nombres) {
    const filas = Object.entries(valores || {}).filter(([, n]) => n > 0).sort((a, b) => b[1] - a[1]);
    return '<div class="op-grupo"><h3>' + esc(titulo) + '</h3>' + (filas.length
      ? '<dl class="op-desglose">' + filas.map(([k, n]) => '<div><dt>' + esc(nombres[k] || k) + '</dt><dd>' + nf.format(n) + '</dd></div>').join('') + '</dl>'
      : '<p class="suave">Ninguno</p>') + '</div>';
  }

  function pintar(d) {
    const nombres = {};
    for (const [lista, items] of Object.entries(d.motivos)) nombres[lista] = Object.fromEntries(items.map((m) => [m.clave, m.nombre]));
    const sem = [...d.semanas].sort((a, b) => b.inicio - a.inicio);
    const t = { den: 0, rev: 0, ret: 0, res: 0, ap: 0, aco: 0, rec: 0, fre: 0 };
    for (const s of sem) {
      t.den += suma(s.denuncias); t.rev += s.en_revision; t.ret += suma(s.retirados); t.res += suma(s.restaurados);
      t.ap += s.apelaciones.recibidas; t.aco += s.apelaciones.acogidas; t.rec += s.apelaciones.rechazadas; t.fre += s.frenados.total;
    }
    const total = $('#tr-total');
    total.removeAttribute('aria-busy');
    total.innerHTML = cifra(t.den, 'denuncias de vecinos') + cifra(t.rev, 'avisos pasaron a revisión') + cifra(t.ret, 'retirados tras revisar') +
      cifra(t.res, 'restaurados tras revisar') + cifra(t.ap, 'apelaciones recibidas', nf.format(t.aco) + ' acogidas, ' + nf.format(t.rec) + ' rechazadas') +
      cifra(t.fre, 'textos frenados antes de publicar');
    $('#tr-semanas').innerHTML = sem.map((s, i) => {
      const mov = suma(s.denuncias) + s.en_revision + suma(s.retirados) + suma(s.restaurados) + s.apelaciones.recibidas + s.frenados.total;
      const ap = s.apelaciones;
      return '<details class="op-semana"' + (i === 0 ? ' open' : '') + '><summary><span>Semana del ' + esc(rango(s)) + '</span><span class="suave">' +
        (mov ? plural(suma(s.denuncias), 'denuncia', 'denuncias') + ' · ' + plural(suma(s.retirados), 'retirado', 'retirados') + ' · ' + plural(s.frenados.total, 'frenado', 'frenados') : 'Sin movimiento') + '</span></summary>' +
        '<div class="op-semana-cuerpo">' +
        desglose('Denuncias por motivo', s.denuncias, nombres.denuncia) +
        desglose('Retirados por motivo', s.retirados, nombres.retiro) +
        desglose('Restaurados por motivo', s.restaurados, nombres.restauracion) +
        '<div class="op-grupo"><h3>Apelaciones</h3><dl class="op-desglose"><div><dt>Recibidas</dt><dd>' + nf.format(ap.recibidas) + '</dd></div><div><dt>Acogidas</dt><dd>' + nf.format(ap.acogidas) +
        '</dd></div><div><dt>Rechazadas</dt><dd>' + nf.format(ap.rechazadas) + '</dd></div></dl></div>' +
        desglose('Frenados antes de publicar', s.frenados.por_motivo, nombres.frenado) +
        '</div></details>';
    }).join('');
  }

  fetch('/api/v1/transparencia', { cache: 'no-store' })
    .then((r) => (r.ok ? r.json() : Promise.reject(new Error(String(r.status)))))
    .then(pintar)
    .catch(() => {
      const total = $('#tr-total');
      total.removeAttribute('aria-busy');
      total.innerHTML = '<p class="op-error" role="alert">No pudimos cargar el informe. Revisa tu conexión y vuelve a intentarlo.</p>';
    });
})();
