// Excel files: the IronCalc engine (formulas, styles, .xlsx in and out) and its
// spreadsheet view, inside offsed's own window frame.
import { Model } from '@ironcalc/wasm-xlsx';
import engineWasm from '@ironcalc/wasm-xlsx/wasm_bg.wasm';
import { createElement, createRef } from 'react';
import { createRoot } from 'react-dom/client';
import { IronCalc, init } from '@ironcalc/workbook';

let ready = null;
// starts the engine and the view's interface texts
const start = () => (ready ||= init({ module_or_path: engineWasm }));

function timezone() {
  try { return Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC'; } catch { return 'UTC'; }
}

export async function openWorkbook(bytes, name) {
  await start();
  let m;
  try {
    m = Model.fromXlsx(bytes, name, 'en', timezone(), 'en');
  } catch (e) {
    if (timezone() === 'UTC') throw e;
    m = Model.fromXlsx(bytes, name, 'en', 'UTC', 'en');
  }
  // work out every formula: files written by other programs may not hold the results
  m.evaluate();
  return m;
}

export async function newWorkbook(name) {
  await start();
  try { return new Model(name, 'en', timezone(), 'en'); } catch { return new Model(name, 'en', 'UTC', 'en'); }
}

// Shows a workbook in `el`. Returns { model, changed(), save(), destroy(), setLanguage(lang) }.
export function showWorkbook(el, model, lang) {
  const ref = createRef();
  const root = createRoot(el);
  root.render(createElement(IronCalc, { model, rootContainer: el, ref }));
  // The engine queues every change for syncing; an empty queue has a fixed size.
  const base = model.flushSendQueue().length;
  let changed = false;
  const poll = () => { if (model.flushSendQueue().length > base) changed = true; };
  const timer = setInterval(poll, 400);
  const view = {
    model,
    changed() { poll(); return changed; },
    markSaved() { poll(); changed = false; },
    save() { return model.toXlsx(); },
    setLanguage(l) { ref.current?.setLanguage(l === 'zh' ? 'zh-CN' : 'en-US'); },
    destroy() { clearInterval(timer); root.unmount(); try { model.free(); } catch { /* already freed */ } },
  };
  // the component sets its handle once it has rendered
  const setLang = () => (ref.current ? view.setLanguage(lang) : setTimeout(setLang, 30));
  setLang();
  return view;
}

// Parts of an .xlsx that the engine does not carry over when it saves.
const LOST = [
  [/^xl\/charts\//, 'charts'], [/^xl\/media\//, 'pictures'], [/^xl\/drawings\//, 'drawings'],
  [/^xl\/pivotTables\//, 'pivot'], [/^xl\/comments|^xl\/threadedComments\//, 'comments'], [/^xl\/vbaProject\.bin$/, 'macros'],
];
export function unsupportedParts(bytes) {
  const found = new Set();
  for (const name of zipNames(bytes)) for (const [re, what] of LOST) if (re.test(name)) found.add(what);
  return [...found];
}

// The file names in a zip archive, from its central directory.
function zipNames(b) {
  const dv = new DataView(b.buffer, b.byteOffset, b.byteLength);
  let end = -1;
  for (let i = b.length - 22; i >= Math.max(0, b.length - 65557); i--) {
    if (dv.getUint32(i, true) === 0x06054b50) { end = i; break; }
  }
  if (end < 0) return [];
  const count = dv.getUint16(end + 10, true);
  let p = dv.getUint32(end + 16, true);
  const names = [];
  const dec = new TextDecoder();
  for (let n = 0; n < count && p + 46 <= b.length; n++) {
    if (dv.getUint32(p, true) !== 0x02014b50) break;
    const len = dv.getUint16(p + 28, true);
    const extra = dv.getUint16(p + 30, true);
    const comment = dv.getUint16(p + 32, true);
    names.push(dec.decode(b.subarray(p + 46, p + 46 + len)));
    p += 46 + len + extra + comment;
  }
  return names;
}
