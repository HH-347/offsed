// Collects the licences of everything offsed is made of: into app/notices.txt for the
// program, and editor/src/notices.txt for the web page. Both show them under "About".
// Run it after changing what offsed depends on:
//
//   node tools/notices.mjs
//
// Needs editor/node_modules (npm ci), the WebAssembly core (web/build.sh) and the
// sources of the engine (engine/fetch.sh). Cargo fetches the sources of crates that are
// missing.
import { execFileSync } from 'node:child_process';
import { existsSync, mkdtempSync, readFileSync, readdirSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const changed = join(root, 'engine/build');
const ironcalc = join(changed, 'ironcalc');
// "name version": { name, version, license, dir }
const page = new Map();
const program = new Map();

// ---- the page: what esbuild really puts into it
const list = join(mkdtempSync(join(tmpdir(), 'notices-')), 'inputs.json');
execFileSync('node', ['build.mjs', join(dirname(list), 'page.html')], { cwd: join(root, 'editor'), env: { ...process.env, INPUTS: list }, stdio: ['ignore', 'ignore', 'inherit'] });
for (const path of JSON.parse(readFileSync(list, 'utf8'))) {
  const m = /^(.*node_modules\/((?:@[^/]+\/)?[^/]+))\//.exec(path);
  if (!m) continue;
  const dir = join(root, 'editor', m[1]);
  const p = JSON.parse(readFileSync(join(dir, 'package.json'), 'utf8'));
  page.set(`${p.name} ${p.version}`, { name: p.name, version: p.version, license: p.license, dir, by: p.author?.name || p.author });
}

// ---- Rust: the crates in the program and in the two WebAssembly files, without
// what only takes part in building them
function crates(found, manifest, target, ...more) {
  const meta = JSON.parse(execFileSync('cargo', ['metadata', '--format-version', '1', '--locked', '--manifest-path', manifest, '--filter-platform', target, ...more], { maxBuffer: 1 << 28, stdio: ['ignore', 'pipe', 'inherit'] }));
  const packages = new Map(meta.packages.map((p) => [p.id, p]));
  const nodes = new Map(meta.resolve.nodes.map((n) => [n.id, n]));
  const seen = new Set();
  const walk = (id) => {
    if (seen.has(id)) return;
    seen.add(id);
    const p = packages.get(id);
    if (p.targets.some((t) => t.kind.includes('proc-macro'))) return;
    if (p.source || p.manifest_path.startsWith(changed)) found.set(`${p.name} ${p.version}`, { name: p.name, version: p.version, license: p.license, dir: dirname(p.manifest_path), by: p.authors.map((a) => a.replace(/\s*<.*>/, '')).join(', ') });
    for (const d of nodes.get(id).deps) if (d.dep_kinds.some((k) => k.kind == null)) walk(d.pkg);
  };
  walk(meta.packages.find((p) => p.manifest_path === manifest).id);
}
crates(page, join(root, 'web/Cargo.toml'), 'wasm32-unknown-unknown');
crates(page, join(ironcalc, 'bindings/wasm/Cargo.toml'), 'wasm32-unknown-unknown', '--features', 'xlsx');
for (const t of ['x86_64-pc-windows-msvc', 'x86_64-unknown-linux-gnu']) crates(program, join(root, 'app/Cargo.toml'), t);

// ---- which licence it is used under, and whose it is
const ORDER = ['MIT', 'ISC', 'BSD-3-Clause', 'BSD-2-Clause', 'Zlib', 'Apache-2.0', 'Unicode-3.0', 'Unicode-DFS-2016', 'BSL-1.0', '0BSD', 'CC0-1.0', 'Unlicense', 'MPL-2.0'];
function choose(expression) {
  const e = String(expression || '').replaceAll('/', ' OR ').replace(/ WITH [\w.-]+/g, '').replace(/[()]/g, ' ');
  // "A AND B": both; "A OR B": the one that comes first above
  return e.split(/\s+AND\s+/).map((part) => {
    const options = part.split(/\s+OR\s+/).map((s) => s.trim());
    return ORDER.find((l) => options.includes(l)) || options[0];
  });
}
const files = (dir) => readdirSync(dir).filter((f) => /^(licen[cs]e|copying|notice|unlicense)/i.test(f) && !/\.(spdx|html)$/i.test(f));
function owners(p, licence) {
  const lines = new Set();
  for (const f of files(p.dir)) {
    if (/apache/i.test(f) && licence !== 'Apache-2.0') continue;
    let text = '';
    try { text = readFileSync(join(p.dir, f), 'utf8'); } catch { continue; }
    for (const l of text.split(/\r?\n/)) {
      const line = l.replace(/^[\s*#>-]+/, '').trim();
      if (/^(copyright|©|\(c\))\s*(\(c\)|©|\d|[A-Z])/i.test(line) && !/\[(yyyy|name)|^\(c\) [a-z]|copyright (notice|owner|holder|license|statement|law|and)/i.test(line) && line.length < 200) lines.add(line);
    }
  }
  return [...lines].slice(0, 6);
}
// ---- their texts, each once
const text = (l) => {
  const own = join(root, 'tools/licences', `${l}.txt`);
  if (existsSync(own)) return readFileSync(own, 'utf8').trim();
  throw new Error(`tools/licences/${l}.txt is missing`);
};
function write(to, found) {
  const groups = new Map();
  const missing = [];
  for (const p of [...found.values()].sort((a, b) => a.name.localeCompare(b.name) || a.version.localeCompare(b.version))) {
    for (const l of choose(p.license)) {
      if (!ORDER.includes(l)) missing.push(`${p.name} ${p.version}: ${p.license}`);
      if (!groups.has(l)) groups.set(l, []);
      const who = owners(p, l);
      groups.get(l).push(`${p.name} ${p.version}${who.length ? `\n    ${who.join('\n    ')}` : p.by ? `\n    ${p.by}` : ''}${l === 'MPL-2.0' ? `\n    source: https://crates.io/crates/${p.name}/${p.version}` : ''}`);
    }
  }
  if (missing.length) throw new Error(`licences nobody has looked at yet:\n${missing.join('\n')}`);
  const out = [
    'offsed is free software under the MIT licence. It is made with the work of many others: the programs and libraries below, and the standard library of Rust (MIT or Apache-2.0, the Rust Project contributors). The names of languages, months and currencies in spreadsheets come from the Unicode CLDR (Copyright © 1991-present Unicode, Inc.). IronCalc, vello_cpu and epaint have been changed for offsed; the changes are in engine/patches of the source.',
  ];
  for (const l of ORDER.filter((x) => groups.has(x))) out.push('', '='.repeat(72), l, '='.repeat(72), '', groups.get(l).join('\n'), '', '-'.repeat(72), '', text(l));
  if (!groups.has('Unicode-3.0')) out.push('', '='.repeat(72), 'Unicode-3.0 (CLDR data)', '='.repeat(72), '', text('Unicode-3.0'));
  writeFileSync(join(root, to), `${out.join('\n')}\n`);
  console.log(to, [...groups].map(([l, p]) => `${l}: ${p.length}`).join(', '));
}
write('app/notices.txt', program);
write('editor/src/notices.txt', page);
