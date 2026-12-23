// Build the editor into one self-contained HTML file (default: editor/dist/index.html).
// The same file is the desktop app's window and the page that runs in a browser.
// Needs web/pkg/ from wasm-bindgen (see web/build.sh).
import { createHash } from 'node:crypto';
import { build } from 'esbuild';
import { existsSync, readFileSync, writeFileSync, mkdirSync, statSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { gzipSync } from 'node:zlib';

const here = dirname(fileURLToPath(import.meta.url));
const out = process.argv[2] || join(here, 'dist', 'index.html');

// The spreadsheet: IronCalc with our changes, which engine/build.sh puts into
// editor/engine/ (its engine as WebAssembly, its view as TypeScript).
const engine = join(here, 'engine');
if (!existsSync(join(engine, 'wasm_bg.wasm'))) throw new Error('editor/engine/ is missing: run engine/build.sh first');
const ironcalc = {
  name: 'ironcalc',
  setup(b) {
    b.onResolve({ filter: /^@ironcalc\/workbook$/ }, () => ({ path: join(engine, 'view', 'index.ts') }));
    b.onResolve({ filter: /^@ironcalc\/wasm$/ }, () => ({ path: join(engine, 'wasm.js') }));
    // its icons are used as React components
    b.onResolve({ filter: /\.svg\?react$/ }, (a) => ({ path: join(a.resolveDir, a.path.replace('?react', '')), namespace: 'icon' }));
    b.onLoad({ filter: /./, namespace: 'icon' }, (a) => {
      const [, attrs, inner] = /<svg([^>]*)>([\s\S]*)<\/svg>/.exec(readFileSync(a.path, 'utf8'));
      const props = {};
      for (const [, k, v] of attrs.matchAll(/([\w:-]+)="([^"]*)"/g)) props[k.replace(/-(\w)/g, (_, c) => c.toUpperCase())] = v;
      return {
        contents: `import { createElement } from 'react';
          const own = ${JSON.stringify(props)};
          const inner = { __html: ${JSON.stringify(inner)} };
          export default (props) => createElement('svg', { ...own, ...props, dangerouslySetInnerHTML: inner });`,
        resolveDir: here,
      };
    });
  },
};

// WebAssembly goes into the page compressed; it is unpacked when it is first used.
const wasm = {
  name: 'wasm',
  setup(b) {
    b.onLoad({ filter: /\.wasm$/ }, (a) => ({
      contents: `const packed = ${JSON.stringify(gzipSync(readFileSync(a.path), { level: 9 }).toString('base64'))};
        export default async function load() {
          const bytes = Uint8Array.from(atob(packed), (c) => c.charCodeAt(0));
          return new Response(new Blob([bytes]).stream().pipeThrough(new DecompressionStream('gzip'))).arrayBuffer();
        }`,
    }));
  },
};

// A release has the number of its tag; other builds say which commit they are from.
const version = process.env.OFFSED_VERSION || /^version = "(.*)"/m.exec(readFileSync(join(here, '../app/Cargo.toml'), 'utf8'))[1];

const js = await build({
  entryPoints: [join(here, 'src', 'main.js')],
  bundle: true,
  format: 'esm',
  minify: true,
  target: 'es2022',
  write: false,
  outdir: 'out',
  jsx: 'automatic',
  define: { 'process.env.NODE_ENV': '"production"', VERSION: JSON.stringify(version) },
  plugins: [ironcalc, wasm],
  legalComments: 'none', // (the licences are in src/notices.txt)
  logLevel: 'warning',
  metafile: true,
});
if (process.env.INPUTS) writeFileSync(process.env.INPUTS, JSON.stringify(Object.keys(js.metafile.inputs)));
const output = (ext) => js.outputFiles.find((f) => f.path.endsWith(ext)).text;
const code = output('.js');
if (code.toLowerCase().includes('</script')) throw new Error('script contains </script');

// (the spreadsheet's styles come first, so that ours can change them)
const css = output('.css') + [
  'node_modules/prosemirror-view/style/prosemirror.css',
  'node_modules/prosemirror-gapcursor/style/gapcursor.css',
  'node_modules/prosemirror-tables/style/tables.css',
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
