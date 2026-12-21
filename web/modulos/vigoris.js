// Firma de Vigoris Tech, saludo a quienes miran el código y sorpresas.
// Nunca aparecen con una hoja abierta (SOS incluido) ni con un aviso urgente a la vista.
(window.SOSP_MODULOS = window.SOSP_MODULOS || []).push(function (s) {
  'use strict';
  const { $, tostada, quiltro } = s;
  const FRASES = [
    'Guau. Traducción: todo tranquilo en la cuadra.',
    'El quiltro no muerde. Sospecha de situaciones, no de personas.',
    'Vigoris Tech: programado con marraqueta y té.',
    'Encontraste al vecino más confiable del barrio.',
    'Ya, última caricia. Hay una cuadra que cuidar.',
  ];
  let n = 0;
  const calma = () => $('#velo').classList.contains('oculto') && $('#tostada').classList.contains('oculto') &&
    !document.querySelector('.panel-estado.urgente, .tablero.urgente, .g-alerta-activa');
  const reducido = () => document.documentElement.dataset.mov === 'reducido' || matchMedia('(prefers-reduced-motion: reduce)').matches;

  function despertar(caja) {
    if (!caja) return;
    caja.innerHTML = quiltro('feliz');
    setTimeout(() => { if (caja.isConnected) caja.innerHTML = quiltro('duerme'); }, 4200);
  }
  function saludar(caja) {
    if (!calma()) return;
    despertar(caja);
    tostada(FRASES[n++ % FRASES.length]);
  }
  s.acciones['vt-saludo'] = () => saludar($('.firma-quiltro'));

  // Cinco toques seguidos al quiltro de la marca.
  let toques = 0;
  let ultimo = 0;
  document.addEventListener('click', (e) => {
    if (!e.target.closest?.('.marca-quiltro')) return;
    const t = Date.now();
    toques = t - ultimo < 900 ? toques + 1 : 1;
    ultimo = t;
    if (toques >= 5) { toques = 0; saludar($('.marca-quiltro')); }
  });

  // Arriba, arriba, abajo, abajo...
  const CLAVE = ['ArrowUp', 'ArrowUp', 'ArrowDown', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'ArrowLeft', 'ArrowRight', 'b', 'a'];
  let paso = 0;
  document.addEventListener('keydown', (e) => {
    if (e.target.closest?.('input, textarea, select')) return;
    const k = e.key.length === 1 ? e.key.toLowerCase() : e.key;
    paso = k === CLAVE[paso] ? paso + 1 : k === CLAVE[0] ? 1 : 0;
    if (paso < CLAVE.length) return;
    paso = 0;
    if (!calma()) return;
    tostada('Próxima estación: Vigoris Tech. Cuidado con el quiltro al cruzar.');
    if (reducido() || document.querySelector('.vt-paseo')) return;
    const via = document.createElement('div');
    via.className = 'vt-paseo';
    via.setAttribute('aria-hidden', 'true');
    via.innerHTML = quiltro('feliz');
    document.body.append(via);
    setTimeout(() => via.remove(), 5200);
  });

  console.log('%c SOSpechoso %c por Vigoris Tech y la comunidad ', 'background:#161514;color:#ffd21f;font:700 18px monospace;padding:6px', 'background:#ffd21f;color:#161514;font:700 18px monospace;padding:6px');
  console.log([
    '   / \\__      Hola, hacker. Este quiltro ya te olió.',
    '  (    @\\___  Si vienes a romper algo, rómpelo con cariño:',
    '  /         O  prueba solo con tus propios datos, sin botar el',
    ' /   (_____/   servicio ni publicar avisos falsos. Aquí hay',
    '/_____/   U    vecinos de verdad pidiendo ayuda.',
    '',
    '¿Encontraste una falla? Cuéntanos antes que a nadie: /.well-known/security.txt',
    '¿Alguien te pidió pegar código aquí? Es una estafa: cierra esta ventana.',
  ].join('\n'));
});
