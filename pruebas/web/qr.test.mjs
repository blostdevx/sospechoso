// Pruebas del codificador QR propio y del código corto del afiche
// (web/modulos/comunidad.js). Correr con: node --test pruebas/web/
//
// Además de vectores conocidos de la norma, cada símbolo se decodifica aquí
// con un lector independiente: formato, desenmascarado, bloques, síndromes de
// Reed-Solomon en cero y el texto de vuelta.
import { test } from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';

const fuente = readFileSync(new URL('../../web/modulos/comunidad.js', import.meta.url), 'utf8');
const ventana = { SOSP_MODULOS: [] };
vm.runInNewContext(fuente, { window: ventana, TextEncoder, console });
const { QR, codigoCorto, leerCodigo } = ventana.SOSP_QR;
const I = QR.interno;
// Los arreglos vienen de otro contexto de vm: se comparan por contenido.
const igual = (a, b) => assert.deepEqual(JSON.parse(JSON.stringify(a)), b);

test('Reed-Solomon: ejemplo HELLO WORLD 1-M de la norma', () => {
  const datos = [32, 91, 11, 120, 209, 114, 220, 77, 67, 64, 236, 17, 236, 17, 236, 17];
  igual(I.resto(datos, I.divisor(10)), [196, 35, 39, 119, 235, 215, 231, 226, 93, 23]);
});

test('bits de formato y de versión (tablas de la norma)', () => {
  const M = ['101010000010010', '101000100100101', '101111001111100', '101101101001011', '100010111111001', '100000011001110', '100111110010111', '100101010100000'];
  const L = ['111011111000100', '111001011110011', '111110110101010', '111100010011101', '110011000101111', '110001100011000', '110110001000001', '110100101110110'];
  M.forEach((b, k) => assert.equal(I.bitsFormato(0, k).toString(2).padStart(15, '0'), b));
  L.forEach((b, k) => assert.equal(I.bitsFormato(1, k).toString(2).padStart(15, '0'), b));
  assert.equal(I.bitsVersion(7).toString(2).padStart(18, '0'), '000111110010010100');
  assert.equal(I.bitsVersion(40).toString(2).padStart(18, '0'), '101000110001101001');
});

test('patrones de alineación', () => {
  igual(I.alineacion(1), []);
  igual(I.alineacion(2), [6, 18]);
  igual(I.alineacion(7), [6, 22, 38]);
  igual(I.alineacion(32), [6, 34, 60, 86, 112, 138]);
  igual(I.alineacion(40), [6, 30, 58, 86, 114, 142, 170]);
});

// ---------- lector independiente ----------
const NIVELES = { 1: 'L', 0: 'M', 3: 'Q', 2: 'H' };
const MASCARA = [
  (x, y) => (x + y) % 2 === 0, (x, y) => y % 2 === 0, (x) => x % 3 === 0, (x, y) => (x + y) % 3 === 0,
  (x, y) => (Math.floor(x / 3) + Math.floor(y / 2)) % 2 === 0, (x, y) => ((x * y) % 2) + ((x * y) % 3) === 0,
  (x, y) => (((x * y) % 2) + ((x * y) % 3)) % 2 === 0, (x, y) => (((x + y) % 2) + ((x * y) % 3)) % 2 === 0,
];
const BLOQUES = { L: [[1, 26, 19], [1, 44, 34], [1, 70, 55]], M: [[1, 26, 16], [1, 44, 28], [1, 70, 44]], Q: [[1, 26, 13], [1, 44, 22], [2, 35, 17]], H: [[1, 26, 9], [1, 44, 16], [2, 35, 13]] };

function exp(n) { let x = 1; for (let i = 0; i < n; i++) x = I.mult(x, 2); return x; }
function sindromesCero(bloque, nEcc) {
  for (let i = 0; i < nEcc; i++) {
    const a = exp(i);
    let s = 0;
    for (const c of bloque) s = I.mult(s, a) ^ c;
    if (s !== 0) return false;
  }
  return true;
}

function leer(m) {
  const n = m.length;
  const v = (n - 17) / 4;
  assert.ok(v >= 1 && v <= 3, 'el lector de prueba cubre las versiones 1 a 3');
  let f = 0;
  for (let i = 0; i <= 5; i++) f |= m[i][8] << i;
  f |= m[7][8] << 6; f |= m[8][8] << 7; f |= m[8][7] << 8;
  for (let i = 9; i < 15; i++) f |= m[8][14 - i] << i;
  let f2 = 0;
  for (let i = 0; i < 8; i++) f2 |= m[8][n - 1 - i] << i;
  for (let i = 8; i < 15; i++) f2 |= m[n - 15 + i][8] << i;
  assert.equal(f, f2, 'las dos copias del formato coinciden');
  const datosFormato = (f ^ 0x5412) >>> 10;
  const nivel = NIVELES[datosFormato >> 3];
  const mascara = datosFormato & 7;
  assert.equal(I.bitsFormato(datosFormato >> 3, mascara), f, 'BCH del formato válido');
  // Módulos de función para versiones 1 a 3.
  const fija = (x, y) => (x <= 8 && y <= 8) || (x >= n - 8 && y <= 8) || (x <= 8 && y >= n - 8) || x === 6 || y === 6 ||
    (v >= 2 && Math.abs(x - (n - 7)) <= 2 && Math.abs(y - (n - 7)) <= 2);
  const bits = [];
  let subir = true;
  for (let col = n - 1; col > 0; col -= 2) {
    if (col === 6) col = 5;
    for (let k = 0; k < n; k++) {
      const y = subir ? n - 1 - k : k;
      for (const x of [col, col - 1]) if (!fija(x, y)) bits.push(Number(m[y][x] !== MASCARA[mascara](x, y)));
    }
    subir = !subir;
  }
  const palabras = [];
  for (let i = 0; i + 8 <= bits.length; i += 8) palabras.push(bits.slice(i, i + 8).reduce((a, b) => a * 2 + b, 0));
  const [nb, total, datos] = BLOQUES[nivel][v - 1];
  const bloques = Array.from({ length: nb }, (_, b) => Array.from({ length: total }, (_, i) => palabras[i * nb + b]));
  for (const b of bloques) assert.ok(sindromesCero(b, total - datos), 'síndromes de Reed-Solomon en cero');
  const flujo = bloques.flatMap((b) => b.slice(0, datos)).flatMap((c) => c.toString(2).padStart(8, '0').split('').map(Number));
  const num = (desde, largo) => flujo.slice(desde, desde + largo).reduce((a, b) => a * 2 + b, 0);
  assert.equal(num(0, 4), 4, 'modo byte');
  const largo = num(4, 8);
  const bytes = Array.from({ length: largo }, (_, i) => num(12 + i * 8, 8));
  return { version: v, nivel, mascara, texto: new TextDecoder().decode(Uint8Array.from(bytes)) };
}

test('cada símbolo se lee de vuelta con el mismo texto', () => {
  const casos = [
    ['http://127.0.0.1:8084/#aviso/1', 'M'],
    ['https://sospechoso.cl/#aviso/123456', 'M'],
    ['Canela, perrita café · ñandú', 'Q'],
    ['https://sospechoso.cl/#aviso/7', 'L'],
    ['SOS', 'H'],
  ];
  for (const [texto, nivel] of casos) {
    const r = leer(QR.matriz(texto, nivel));
    assert.equal(r.texto, texto);
    assert.equal(r.nivel, nivel);
  }
});

test('elige la versión más chica que alcanza', () => {
  assert.equal(QR.matriz('https://sospechoso.cl/#aviso/12', 'M').length, 29);
  assert.equal(QR.matriz('x'.repeat(14), 'M').length, 21);
  assert.equal(QR.matriz('x'.repeat(15), 'M').length, 25);
  assert.throws(() => QR.matriz('x'.repeat(3000), 'M'));
});

test('el SVG trae zona de silencio, solo blanco y negro', () => {
  const s = QR.svg('https://sospechoso.cl/#aviso/12', { clase: 'af-qr', etiqueta: 'Código QR' });
  assert.match(s, /viewBox="0 0 37 37"/);
  assert.match(s, /fill="#fff"/);
  assert.match(s, /fill="#000"/);
  assert.match(s, /aria-label="Código QR"/);
});

test('código corto: ida y vuelta, y detecta errores de tipeo', () => {
  for (const id of [1, 31, 32, 1000, 32767, 99999, 1234567]) {
    const c = codigoCorto(id);
    assert.match(c, /^[0-9A-HJKMNP-TV-Z]{4,6}$/);
    assert.equal(leerCodigo(c), id);
    assert.equal(leerCodigo(c.toLowerCase().replace(/0/g, 'o')), id, 'acepta minúsculas y O por 0');
    assert.equal(leerCodigo(c.slice(0, 2) + '-' + c.slice(2)), id);
    const malo = c.slice(0, -2) + (c.at(-2) === 'A' ? 'B' : 'A') + c.at(-1);
    assert.equal(leerCodigo(malo), null, 'un carácter cambiado no calza');
  }
  assert.equal(leerCodigo(''), null);
  assert.equal(leerCodigo('¿?'), null);
});
