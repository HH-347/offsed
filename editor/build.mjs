// Build the editor into one self-contained HTML file (default: editor/dist/index.html).
// The same file is the desktop app's window and the page that runs in a browser.
// Needs web/pkg/ from wasm-bindgen (see web/build.sh).
import { build } from 'esbuild';
import { readFileSync, writeFileSync, mkdirSync, statSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const out = process.argv[2] || join(here, 'dist', 'index.html');

const js = await build({
  entryPoints: [join(here, 'src', 'main.js')],
  bundle: true,
  format: 'esm',
  minify: true,
  target: 'es2022',
  write: false,
  loader: { '.wasm': 'binary' },
  legalComments: 'none',
  logLevel: 'warning',
});
const code = js.outputFiles[0].text;
if (code.toLowerCase().includes('</script')) throw new Error('script contains </script');

const css = [
  'node_modules/prosemirror-view/style/prosemirror.css',
  'node_modules/prosemirror-gapcursor/style/gapcursor.css',
  'node_modules/prosemirror-tables/style/tables.css',
  'src/app.css',
].map((f) => readFileSync(join(here, f), 'utf8')).join('\n');
const cssMin = (await build({ stdin: { contents: css, loader: 'css' }, minify: true, write: false, logLevel: 'warning' })).outputFiles[0].text;

const page = readFileSync(join(here, 'index.html'), 'utf8')
  .replace('/*__CSS__*/', () => cssMin)
  .replace('/*__JS__*/', () => code);
mkdirSync(dirname(out), { recursive: true });
writeFileSync(out, page);
console.log(`wrote ${out} (${(statSync(out).size / 1e6).toFixed(2)} MB)`);
