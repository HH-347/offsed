// Build the editor into one self-contained HTML file (default: editor/dist/index.html).
// The same file is the desktop app's window and the page that runs in a browser.
// Needs web/pkg/ from wasm-bindgen (see web/build.sh).
import { createHash } from 'node:crypto';
import { build } from 'esbuild';
import { readFileSync, writeFileSync, mkdirSync, statSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const out = process.argv[2] || join(here, 'dist', 'index.html');

// The IronCalc spreadsheet view: use the engine build that reads and writes
// .xlsx, give it a Chinese interface, and keep its engine on English function
// names (Chinese Excel uses them too).
const zh = readFileSync(join(here, 'src', 'sheet-zh.json'), 'utf8');
const workbook = {
  name: 'ironcalc-workbook',
  setup(b) {
    b.onResolve({ filter: /^@ironcalc\/wasm$/ }, () => ({ path: join(here, 'node_modules/@ironcalc/wasm-xlsx/wasm.js') }));
    b.onLoad({ filter: /@ironcalc[\\/]workbook[\\/]dist[\\/]ironcalc\.js$/ }, (args) => {
      let src = readFileSync(args.path, 'utf8');
      const patch = (from, to) => {
        if (!src.includes(from)) throw new Error(`IronCalc changed; cannot find: ${from}`);
        src = src.replace(from, to);
      };
      patch('"en-GB": { translation: hs },', `"en-GB": { translation: hs },\n\t"zh-CN": { translation: ${zh} },`);
      patch('t.setLanguage(n);', 'if (n !== "zh") t.setLanguage(n);');
      return { contents: src, loader: 'js' };
    });
  },
};

const js = await build({
  entryPoints: [join(here, 'src', 'main.js')],
  bundle: true,
  format: 'esm',
  minify: true,
  target: 'es2022',
  write: false,
  loader: { '.wasm': 'binary' },
  define: { 'process.env.NODE_ENV': '"production"' },
  plugins: [workbook],
  legalComments: 'none',
  logLevel: 'warning',
});
const code = js.outputFiles[0].text;
if (code.toLowerCase().includes('</script')) throw new Error('script contains </script');

const css = [
  'node_modules/prosemirror-view/style/prosemirror.css',
  'node_modules/prosemirror-gapcursor/style/gapcursor.css',
  'node_modules/prosemirror-tables/style/tables.css',
  'node_modules/@ironcalc/workbook/dist/ironcalc.css',
  'src/app.css',
].map((f) => readFileSync(join(here, f), 'utf8')).join('\n');
const cssMin = (await build({ stdin: { contents: css, loader: 'css' }, minify: true, write: false, logLevel: 'warning' })).outputFiles[0].text;

// Only this page's own script may run, and nothing may be loaded from anywhere.
// (ipc: is how the desktop app's window talks to the program itself.)
const csp = [
  "default-src 'none'",
  `script-src 'sha256-${createHash('sha256').update(code).digest('base64')}' 'wasm-unsafe-eval'`,
  "style-src 'unsafe-inline'",
  'img-src blob: data:',
  'font-src data:',
  'connect-src ipc: http://ipc.localhost',
  "form-action 'none'",
  "base-uri 'none'",
].join('; ');

const page = readFileSync(join(here, 'index.html'), 'utf8')
  .replace('/*__CSP__*/', () => csp)
  .replace('/*__CSS__*/', () => cssMin)
  .replace('/*__JS__*/', () => code);
mkdirSync(dirname(out), { recursive: true });
writeFileSync(out, page);
console.log(`wrote ${out} (${(statSync(out).size / 1e6).toFixed(2)} MB)`);
