// SOSpechoso — estilo propio del mapa (esquema OpenMapTiles). AGPL-3.0-or-later.
// Andén de día y túnel de noche: suelo apagado, calles en el color regla,
// sin comercios ni puntos de interés, nombres de calles legibles.
(function () {
  'use strict';
  const TEMAS = {
    anden: {
      suelo: '#e9e5da', parque: '#dde0ca', agua: '#c6d3d8', edificio: '#dfd9cb', edificioBorde: '#cbc4b4',
      menor: '#cbc4b4', media: '#b3ab99', mayor: '#968e7c', sendero: '#c4bdac', tren: '#8f887a',
      texto: '#3f3b35', textoSuave: '#59544b', halo: '#e9e5da', aguaTexto: '#3d5862',
    },
    tunel: {
      suelo: '#161513', parque: '#1a1d15', agua: '#11181b', edificio: '#211f1b', edificioBorde: '#2b2823',
      menor: '#36332d', media: '#47433b', mayor: '#5a554b', sendero: '#2e2b26', tren: '#5f5a50',
      texto: '#c8c2b5', textoSuave: '#a39d90', halo: '#161513', aguaTexto: '#86a0aa',
    },
  };
  const ancho = (pares) => ['interpolate', ['exponential', 1.6], ['zoom'], ...pares];
  const nombre = ['coalesce', ['get', 'name:es'], ['get', 'name'], ['get', 'name:latin']];

  window.SOSP_ESTILO_MAPA = function (cfg, oscuro) {
    const c = TEMAS[oscuro ? 'tunel' : 'anden'];
    const fuente = /\{z\}/.test(cfg.teselas) ? { tiles: [cfg.teselas], minzoom: 0, maxzoom: 14 } : { url: cfg.teselas };
    const calle = (id, clases, color, pares, extra = {}) => ({
      id, type: 'line', source: 'calles', 'source-layer': 'transportation',
      filter: ['all', ['match', ['get', 'class'], clases, true, false], ['!=', ['get', 'brunnel'], 'tunnel']],
      layout: { 'line-join': 'round', 'line-cap': 'round' },
      paint: { 'line-color': color, 'line-width': ancho(pares), ...extra },
    });
    return {
      version: 8,
      name: 'SOSpechoso ' + (oscuro ? 'túnel' : 'andén'),
      glyphs: cfg.glifos,
      sources: { calles: { type: 'vector', ...fuente, attribution: cfg.atribucion } },
      layers: [
        { id: 'suelo', type: 'background', paint: { 'background-color': c.suelo } },
        { id: 'verde', type: 'fill', source: 'calles', 'source-layer': 'landcover',
          filter: ['match', ['get', 'class'], ['grass', 'wood'], true, false], paint: { 'fill-color': c.parque, 'fill-opacity': 0.7 } },
        { id: 'parques', type: 'fill', source: 'calles', 'source-layer': 'park', paint: { 'fill-color': c.parque } },
        { id: 'agua', type: 'fill', source: 'calles', 'source-layer': 'water',
          filter: ['!=', ['get', 'brunnel'], 'tunnel'], paint: { 'fill-color': c.agua } },
        { id: 'cauces', type: 'line', source: 'calles', 'source-layer': 'waterway', minzoom: 11,
          filter: ['!=', ['get', 'brunnel'], 'tunnel'], paint: { 'line-color': c.agua, 'line-width': ancho([11, 0.6, 16, 3]) } },
        { id: 'edificios', type: 'fill', source: 'calles', 'source-layer': 'building', minzoom: 15,
          paint: { 'fill-color': c.edificio, 'fill-outline-color': c.edificioBorde, 'fill-opacity': ['interpolate', ['linear'], ['zoom'], 15, 0, 16, 1] } },
        { id: 'tuneles', type: 'line', source: 'calles', 'source-layer': 'transportation', minzoom: 13,
          filter: ['all', ['==', ['get', 'brunnel'], 'tunnel'], ['match', ['get', 'class'], ['motorway', 'trunk', 'primary', 'secondary', 'tertiary', 'minor'], true, false]],
          layout: { 'line-join': 'round' }, paint: { 'line-color': c.menor, 'line-opacity': 0.45, 'line-dasharray': [1.5, 1.5], 'line-width': ancho([13, 1, 18, 8]) } },
        { id: 'tren', type: 'line', source: 'calles', 'source-layer': 'transportation', minzoom: 12,
          filter: ['all', ['match', ['get', 'class'], ['rail', 'transit'], true, false], ['!=', ['get', 'brunnel'], 'tunnel']],
          paint: { 'line-color': c.tren, 'line-width': ancho([12, 0.8, 18, 2.5]), 'line-dasharray': [3, 2] } },
        calle('senderos', ['path', 'track'], c.sendero, [15, 0.6, 18, 2], { 'line-dasharray': [1, 1.6] }),
        calle('servicio', ['service'], c.menor, [14, 0.4, 16, 2, 18, 6]),
        calle('menores', ['minor'], c.menor, [11, 0.4, 13, 1.2, 15, 3.5, 16, 6, 18, 16]),
        calle('medias', ['tertiary', 'secondary'], c.media, [9, 0.5, 12, 1.4, 14, 3.5, 16, 8, 18, 20]),
        calle('mayores', ['primary', 'trunk', 'motorway'], c.mayor, [7, 0.6, 10, 1.4, 13, 3, 16, 10, 18, 24]),
        { id: 'nombres-agua', type: 'symbol', source: 'calles', 'source-layer': 'water_name', minzoom: 12,
          layout: { 'text-field': nombre, 'text-font': ['Noto Sans Italic'], 'text-size': 13 },
          paint: { 'text-color': c.aguaTexto, 'text-halo-color': c.halo, 'text-halo-width': 1.5 } },
        { id: 'nombres-parques', type: 'symbol', source: 'calles', 'source-layer': 'park', minzoom: 15,
          filter: ['has', 'name'],
          layout: { 'text-field': nombre, 'text-font': ['Noto Sans Regular'], 'text-size': 13, 'text-max-width': 8 },
          paint: { 'text-color': c.textoSuave, 'text-halo-color': c.halo, 'text-halo-width': 1.5 } },
        { id: 'nombres-calles', type: 'symbol', source: 'calles', 'source-layer': 'transportation_name', minzoom: 13,
          filter: ['match', ['get', 'class'], ['motorway', 'trunk', 'primary', 'secondary', 'tertiary', 'minor', 'service'], true, false],
          layout: {
            'symbol-placement': 'line', 'text-field': nombre, 'text-font': ['Noto Sans Regular'],
            'text-size': ['interpolate', ['linear'], ['zoom'], 13, 12, 16, 14, 18, 16],
            'text-max-angle': 30, 'symbol-spacing': 320, 'text-padding': 4,
          },
          paint: { 'text-color': c.texto, 'text-halo-color': c.halo, 'text-halo-width': 2 } },
        { id: 'barrios', type: 'symbol', source: 'calles', 'source-layer': 'place', minzoom: 12, maxzoom: 16,
          filter: ['match', ['get', 'class'], ['suburb', 'neighbourhood', 'quarter'], true, false],
          layout: {
            'text-field': nombre, 'text-font': ['Noto Sans Bold'], 'text-transform': 'uppercase', 'text-letter-spacing': 0.08,
            'text-size': ['interpolate', ['linear'], ['zoom'], 12, 11, 15, 13], 'text-max-width': 9,
          },
          paint: { 'text-color': c.textoSuave, 'text-halo-color': c.halo, 'text-halo-width': 2 } },
        { id: 'ciudades', type: 'symbol', source: 'calles', 'source-layer': 'place', maxzoom: 13,
          filter: ['match', ['get', 'class'], ['city', 'town', 'village'], true, false],
          layout: { 'text-field': nombre, 'text-font': ['Noto Sans Bold'], 'text-size': ['interpolate', ['linear'], ['zoom'], 8, 13, 12, 16] },
          paint: { 'text-color': c.texto, 'text-halo-color': c.halo, 'text-halo-width': 2 } },
      ],
    };
  };
})();
