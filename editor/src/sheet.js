// Excel files. The engine (IronCalc, see engine/) works on the cells and shows
// them. It does not know charts, pictures, drop-down lists and much else, so the
// file as it was opened is kept, and saving puts only what changed into it
// (src/xlsx in the core).
import { IronCalc, Model, init } from '@ironcalc/workbook';
import loadEngine from '../engine/wasm_bg.wasm';
import { createElement, createRef } from 'react';
import { createRoot } from 'react-dom/client';
import { sheetForEngine, sheetInfo, sheetMerge, setFileType } from '../../web/pkg/offsed_web.js';
import { dateOrder } from './region.js';
import { decode, encode, parse, separator, typed, write } from './csv.js';

let ready = null;
// starts the engine and the view's interface texts
const start = () => (ready ||= loadEngine().then((wasm) => init({ module_or_path: wasm })));

function timezone() {
  try { return Intl.DateTimeFormat().resolvedOptions().timeZone || 'UTC'; } catch { return 'UTC'; }
}

// Makes a model; the engine does not know every time zone the system may name.
function withZone(make) {
  try { return make(timezone()); } catch (e) {
    if (timezone() === 'UTC') throw e;
    return make('UTC');
  }
}

// The engine calls the two ways to write a date after countries.
const locale = () => (dateOrder() === 'dmy' ? 'en-GB' : 'en');

function read(bytes, name, filters = []) {
  const m = withZone((tz) => Model.fromXlsx(sheetForEngine(bytes), name, locale(), tz, 'en'));
  // This also works out every formula: files written by other programs may not hold
  // the results.
  m.loadFilters(filters);
  return m;
}

export class Workbook {
  static async open(bytes, name) {
    await start();
    const info = JSON.parse(sheetInfo(bytes));
    const model = read(bytes, name, info.filters);
    model.setSelectedSheet(info.active);
    return new Workbook(model, name, { bytes, info });
  }

  // A new workbook counts as an empty file that was opened: saving is always the same.
  static async blank(name) {
    await start();
    const model = withZone((tz) => new Model(name, locale(), tz, 'en'));
    const bytes = model.toXlsx();
    const book = new Workbook(model, name, { bytes, info: { active: 0, filters: [] } });
    book.before = { bytes, sheets: model.getWorksheetsProperties() };
    return book;
  }

  // A CSV file becomes a workbook; what is needed to write it again is kept.
  static async csv(bytes, name) {
    await start();
    const { text, encoding, bom } = decode(bytes);
    const sep = separator(text);
    const rows = parse(text, sep);
    const filled = withZone((tz) => new Model(name, locale(), tz, 'en'));
    filled.pasteCsvText({ sheet: 0, row: 1, column: 1, width: 1, height: 1 }, write(rows.map((r) => r.map(typed)), '\t', '\n'));
    // columns as wide as what is in them, within reason
    const wide = (s) => [...s].reduce((n, c) => n + (c > '\u2e80' ? 2 : 1), 0);
    const count = Math.min(16384, rows.reduce((n, r) => Math.max(n, r.length), 0));
    for (let c = 0; c < count; c++) {
      const longest = rows.slice(0, 200).reduce((n, r) => Math.max(n, wide(r[c] || '')), 0);
      filled.setColumnsWidth(0, c + 1, c + 1, Math.min(360, Math.max(70, longest * 8 + 14)));
    }
    const whole = filled.toXlsx();
    filled.free();
    // (opened again, so that Undo does not empty the sheet)
    const book = await Workbook.open(whole, name);
    book.text = { encoding, bom, sep, newline: text.includes('\r\n') ? '\r\n' : '\n', rows, shown: book.values(0) };
    return book;
  }

  constructor(model, name, original) {
    this.model = model;
    this.name = name;
    this.original = original; // { bytes, info } of the file
    this.before = null; // what the engine makes of the file without any change
    this.ref = createRef();
    // The engine queues every change for syncing; an empty queue has a fixed size.
    this.quiet = model.flushSendQueue().length;
    this.changed = false;
  }

  // Dates in some old files from a Mac count from 1904, which the engine does not know.
  get oldDates() { return !!this.original.info.from1904; }

  show(el, lang, onNotice) {
    this.el = el;
    this.root = createRoot(el);
    this.root.render(createElement(IronCalc, { model: this.model, rootContainer: el, ref: this.ref, onNotice }));
    this.timer = setInterval(() => this.poll(), 400);
    // the view sets its handle once it has rendered
    const whenReady = () => (this.ref.current ? this.setLanguage(lang) : setTimeout(whenReady, 30));
    whenReady();
  }

  poll() {
    if (this.model.flushSendQueue().length > this.quiet) this.changed = true;
  }

  // Tells whether something changed since it was last asked for.
  get version() { return this.model.flushSendQueue().length; }

  get dirty() {
    this.poll();
    return this.changed || !!this.ref.current?.isEditing();
  }

  setLanguage(l) { this.ref.current?.setLanguage(l === 'zh' ? 'zh-CN' : 'en-US'); }
  refresh() { this.ref.current?.refresh(); }
  focus() { this.ref.current?.focus(); }

  // Takes over the cell that is being typed in. Returns the reason if that is not possible.
  commit() { return this.ref.current?.commitEditing() ?? null; }

  // The file as it is now, for a name that ends in `ext`. `complete` is false if
  // parts of the original could not be kept.
  save(ext) {
    if (ext === 'csv' || ext === 'tsv') return this.saveText(ext);
    const now = this.model.toXlsx();
    try {
      this.before ??= this.baseline();
      const info = {
        changes: this.model.getStructuralChanges(),
        before: this.before.sheets,
        after: this.model.getWorksheetsProperties(),
        filters: this.model.getWorksheetsProperties().map((_, i) => this.model.getFilters(i)),
        opened: this.original.info.active,
        active: this.model.getSelectedSheet(),
      };
      return { bytes: sheetMerge(this.original.bytes, this.before.bytes, now, JSON.stringify(info), ext), complete: true };
    } catch (e) {
      return { bytes: setFileType(now, ext), complete: false, reason: String(e?.message || e) };
    }
  }

  // What the cells of a sheet show, row by row.
  values(sheet) {
    const [last, width] = this.model.getUsedArea(sheet);
    const rows = Array.from({ length: last }, () => new Array(width).fill(''));
    for (let c = 0; c < width; c++) this.model.getColumnContents(sheet, c + 1, 1, last).forEach((x, r) => { rows[r][c] = x.text; });
    return rows;
  }

  // The sheet that is shown as CSV. Rows of the file that nobody touched are
  // written as they were, with the zeros at the end of "3.10".
  saveText(ext) {
    const t = this.text || { encoding: 'utf-8', bom: true, newline: '\r\n', rows: [], shown: [] };
    const rows = this.values(this.model.getSelectedSheet()).map((now, r) => {
      const was = t.shown[r];
      if (was && t.rows[r].length <= now.length && now.every((v, c) => v === (was[c] ?? ''))) return t.rows[r];
      return now.map((v, c) => (was && v === was[c] ? t.rows[r][c] ?? v : v));
    });
    return { bytes: encode(write(rows, ext === 'tsv' ? '\t' : t.sep || ',', t.newline), t), complete: true };
  }

  baseline() {
    const m = read(this.original.bytes, this.name);
    try {
      return { bytes: m.toXlsx(), sheets: m.getWorksheetsProperties() };
    } finally {
      m.free();
    }
  }

  // ---------------------------------------------------------------- finding

  // Looks for a text in the sheet that is shown; returns how many cells have it.
  search(text, matchCase) {
    this.query = { text, matchCase };
    this.sheet = this.model.getSelectedSheet();
    this.found = text ? this.model.findCells(this.sheet, text, matchCase, false) : [];
    return this.found.length;
  }

  // Is the sheet shown the one that was searched, and is nothing else changed?
  again() {
    if (this.query) this.search(this.query.text, this.query.matchCase);
    return this.found?.length || 0;
  }

  // Goes to the next cell with the text (or the previous one with -1).
  next(direction) {
    const n = this.again();
    if (!n) return 0;
    const { row, column } = this.model.getSelectedView();
    const order = ([r, c]) => r - row || c - column;
    const ahead = direction > 0 ? this.found.find((c) => order(c) > 0) : this.found.findLast((c) => order(c) < 0);
    this.goTo(...(ahead || this.found.at(direction > 0 ? 0 : -1)));
    return n;
  }

  // Replaces the text in the selected cell, if it is there, and goes on.
  replace(text) {
    this.again();
    const { row, column } = this.model.getSelectedView();
    if (this.found.some(([r, c]) => r === row && c === column)) {
      this.model.replaceInCells(this.sheet, [[row, column]], this.query.text, text, this.query.matchCase);
    }
    this.next(1);
    this.refresh();
    return this.again();
  }

  // Replaces it everywhere on the sheet, and returns in how many cells.
  replaceAll(text) {
    if (!this.again()) return 0;
    const n = this.model.replaceInCells(this.sheet, this.found, this.query.text, text, this.query.matchCase);
    this.refresh();
    return n;
  }

  // Selects a cell and makes sure it can be seen.
  goTo(row, column) {
    const m = this.model;
    const sheet = m.getSelectedSheet();
    m.setSelectedCell(row, column);
    const view = m.getSelectedView();
    const canvas = this.el.querySelector('canvas');
    const far = (from, to, size, room) => {
      let sum = 0;
      for (let i = from; i <= to && sum <= room; i++) sum += size(sheet, i);
      return sum > room;
    };
    let { top_row: top, left_column: left } = view;
    if (row > m.getFrozenRowsCount(sheet) && (row < top || far(top, row, (s, i) => m.getRowHeight(s, i), canvas.clientHeight - 60))) top = Math.max(m.getFrozenRowsCount(sheet) + 1, row - 4);
    if (column > m.getFrozenColumnsCount(sheet) && (column < left || far(left, column, (s, i) => m.getColumnWidth(s, i), canvas.clientWidth - 60))) left = Math.max(m.getFrozenColumnsCount(sheet) + 1, column - 2);
    if (top !== view.top_row || left !== view.left_column) m.setTopLeftVisibleCell(top, left);
    this.refresh();
  }

  markSaved() {
    this.poll();
    this.changed = false;
  }

  destroy() {
    clearInterval(this.timer);
    this.root?.unmount();
    try { this.model.free(); } catch { /* already freed */ }
  }
}
