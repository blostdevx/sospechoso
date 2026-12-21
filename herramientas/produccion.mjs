// Arma target/prod: la copia que se despliega, con la web minificada, ofuscada y
// firmada. La fuente de web/ no se toca. Uso: node herramientas/produccion.mjs
// Dependencias: npm install en esta carpeta, o SOSP_MODULOS=/ruta/a/node_modules.
import { createRequire } from 'node:module';
import { createHash } from 'node:crypto';
import { cpSync, mkdirSync, readFileSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { dirname, extname, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const aqui = dirname(fileURLToPath(import.meta.url));
const raiz = resolve(aqui, '..');
const req = createRequire(process.env.SOSP_MODULOS ? join(resolve(process.env.SOSP_MODULOS), 'x.js') : join(aqui, 'x.js'));
const esbuild = req('esbuild');
const ofuscador = req('javascript-obfuscator');
const { minify } = req('html-minifier-terser');

const instancia = JSON.parse(readFileSync(join(aqui, 'instancia.json'), 'utf8'));
const prod = join(raiz, 'target', 'prod');
rmSync(prod, { recursive: true, force: true });
mkdirSync(prod, { recursive: true });
for (const f of ['Cargo.toml', 'Cargo.lock', 'Dockerfile', '.dockerignore', 'fly.toml', 'crates']) cpSync(join(raiz, f), join(prod, f), { recursive: true });

const FIRMA = `
   / \\__        SOSpechoso
  (    @\\___    hecho con cariño en Chile por Vigoris Tech
  /         O   https://vigoris.tech
 /   (_____/
/_____/   U     Software mantenido por la comunidad.

  Sospechamos de situaciones, no de personas.
`;
const HACKER = `
  Hola, hacker. Si viniste a mirar el código: bienvenido, siéntate, hay té.
  Si encontraste una falla, cuéntanos en /.well-known/security.txt
  Si viniste a botar esto: aquí hay vecinos pidiendo ayuda. El quiltro te mira.
`;
const bloque = (extra = '') => '/*!' + FIRMA + extra + '*/\n';

const web = join(raiz, 'web');
const lista = (d) => readdirSync(d, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? lista(join(d, e.name)) : [join(d, e.name)]));
const archivos = lista(web).map((f) => relative(web, f)).sort();
const huella = createHash('sha256');
archivos.forEach((f) => huella.update(f).update(readFileSync(join(web, f))));
huella.update(JSON.stringify(instancia));
const version = huella.digest('hex').slice(0, 10);

// Sin eval ni new Function: la CSP del servidor solo permite scripts propios.
const OPCIONES = {
  compact: true, target: 'browser', seed: 7, identifierNamesGenerator: 'hexadecimal', renameGlobals: false, renameProperties: false,
  stringArray: true, stringArrayEncoding: ['base64'], stringArrayThreshold: 0.85, stringArrayRotate: true, stringArrayShuffle: true,
  stringArrayWrappersCount: 1, stringArrayWrappersType: 'function', numbersToExpressions: true, simplify: true,
  controlFlowFlattening: true, controlFlowFlatteningThreshold: 0.3, deadCodeInjection: false, transformObjectKeys: false, splitStrings: false,
  selfDefending: false, debugProtection: false, disableConsoleOutput: false, sourceMap: false,
};
const HTML = { collapseWhitespace: true, conservativeCollapse: true, removeComments: true, minifyCSS: true, removeRedundantAttributes: true, keepClosingSlash: true };

for (const f of archivos) {
  const destino = join(prod, 'web', f);
  mkdirSync(dirname(destino), { recursive: true });
  const ext = extname(f);
  // Lo ajeno (mapas, letras) va intacto, con su licencia.
  if (f.startsWith('vendor') || f.startsWith('fuentes') || !['.js', '.css', '.html', '.svg', '.webmanifest'].includes(ext)) { cpSync(join(web, f), destino); continue; }
  let s = readFileSync(join(web, f), 'utf8');
  if (ext === '.js') {
    if (f === 'sw.js') s = s.replace(/const CACHE = '[^']+'/, () => "const CACHE = 'sospechoso-" + version + "'");
    const m = esbuild.transformSync(s, { loader: 'js', minify: true, legalComments: 'none', target: 'es2022' }).code;
    s = ofuscador.obfuscate(m, OPCIONES).getObfuscatedCode();
    if (/\beval\(|\bFunction\(/.test(s)) throw new Error(f + ': la ofuscación dejó eval o Function');
    s = bloque(f === 'app.js' ? HACKER : '') + s + '\n';
  } else if (ext === '.css') {
    s = bloque() + esbuild.transformSync(s, { loader: 'css', minify: true, legalComments: 'none' }).code;
  } else if (ext === '.html') {
    s = s.replace(/<span class="marcador">\[([^\]]+)\]<\/span>/g, (_, k) => {
      if (!instancia[k]) throw new Error(f + ': falta «' + k + '» en instancia.json');
      return instancia[k];
    });
    s = (await minify(s, HTML)).replace(/^<!doctype html>/i, (d) => d + '\n<!--' + FIRMA + HACKER + '-->\n') + '\n';
  } else if (ext === '.webmanifest') s = JSON.stringify(JSON.parse(s));
  else s = s.replace(/<!--[\s\S]*?-->/g, '').trim() + '\n';
  writeFileSync(destino, s);
}
console.log('Listo: ' + relative(process.cwd(), prod) + ' (' + version + ', ' + archivos.length + ' archivos)');
