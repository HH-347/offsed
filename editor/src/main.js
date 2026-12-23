// offsed: a small Word editor. The page, toolbar and file handling.
import { EditorState, Plugin, TextSelection } from 'prosemirror-state';
import { EditorView, Decoration, DecorationSet } from 'prosemirror-view';
import { Fragment, Slice } from 'prosemirror-model';
import { keymap } from 'prosemirror-keymap';
import { baseKeymap, chainCommands, splitBlockAs } from 'prosemirror-commands';
import { history, undo, redo, undoDepth, redoDepth, closeHistory } from 'prosemirror-history';
import { dropCursor } from 'prosemirror-dropcursor';
import { gapCursor } from 'prosemirror-gapcursor';
import {
  tableEditing, goToNextCell, isInTable, addRowBefore, addRowAfter, addColumnBefore, addColumnAfter,
  deleteRow, deleteColumn, deleteTable,
} from 'prosemirror-tables';

import initWasm, { WordEditor, SlideEditor, setFileType } from '../../web/pkg/offsed_web.js';
import loadCore from '../../web/pkg/offsed_web_bg.wasm';

import { schema, theme, session, clipboardSerializer, fontName, HIGHLIGHT_COLORS, cssFont, cssAlign, isHex, styleClass, withoutSection, layout, tableStyles } from './schema.js';
import { lists, listPlugin, listOf, kindOf, format } from './lists.js';
import * as C from './commands.js';
import { findPlugin, findKey, setQuery, findNext, replaceCurrent, replaceAll } from './find.js';
import { t, lang, setLang } from './i18n.js';
import { icon, TEXT_MARK, SHEET_MARK, SLIDE_MARK } from './icons.js';
import { ParagraphView, grid, newLines, charStyles, typedMarks, setTabsLater } from './lines.js';
import { Pager, pagesPlugin, fill } from './pages.js';
import { controlsPlugin, closeControl } from './controls.js';
import { pageSetup } from './page-setup.js';
import { Deck } from './slides.js';
import { host, isDesktop, TYPES, extOf } from './host.js';
import { Workbook } from './sheet.js';
import { setRegion } from './region.js';
import { PAPER } from './print.js';
import { printSetup, printSheet } from './sheet-print.js';
import notices from './notices.txt';
import { startRecovery, now as copyNow, forgetCopy, leftCopies, readCopy, dropCopy } from './recovery.js';

// ---------------------------------------------------------------- tiny DOM helper

function h(tag, props = {}, ...kids) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (v == null || v === false) continue;
    if (k === 'class') el.className = v;
    else if (k === 'html') el.innerHTML = v;
    else if (k.startsWith('on')) el.addEventListener(k.slice(2), v);
    else if (k === 'style' && typeof v === 'object') Object.assign(el.style, v);
    else el.setAttribute(k, v === true ? '' : v);
  }
  for (const c of kids.flat()) if (c != null && c !== false) el.append(c.nodeType ? c : document.createTextNode(String(c)));
  return el;
}

// ---------------------------------------------------------------- state

let editor = null; // the Rust/WebAssembly side of the open document
let model = null;
let view = null;
let file = null; // { name, path?, handle? }
let savedDoc = null;
let zoom = 1;
const mediaUrls = new Map();
const app = document.getElementById('app');

let mode = 'word'; // the kind of file that is open: 'word', 'sheet' or 'deck'
let sheet = null; // the open workbook, when mode is 'sheet'
let deck = null; // the open presentation, when mode is 'deck'
const EXT_OF = { word: 'docx', sheet: 'xlsx', deck: 'pptx' };
// What a Word document has besides its text: the page of its last section, its headers
// and footers by part, and what of that is in the file.
const word = { page: null, savedPage: '', parts: new Map(), savedParts: new Map(), evenOdd: false, edits: 0, touched: new Set(), pageWas: false };
let pager = null; // lays the text out on pages
let side = null; // the header or footer that is being typed in: { view, name, page, kind, el, bar }
const active = () => side?.view || view; // what the toolbar works on
const wordChanged = () => !view.state.doc.eq(savedDoc) || JSON.stringify(word.page) !== word.savedPage || changedParts().length > 0;
const changedParts = () => [...word.parts].filter(([name, doc]) => { const was = word.savedParts.get(name); return !was || !doc.eq(was); });
// Is there anything that is not in the file yet, what is being typed right now included?
const isDirty = () => (mode === 'sheet' ? !!sheet?.dirty : mode === 'deck' ? !!deck?.isDirty() : !!(view && savedDoc && wordChanged()));
const twPt = (v) => (Number(v) || 0) / 20;

// ---------------------------------------------------------------- messages

let toastTimer = 0;
function toast(msg, kind = '') {
  const el = document.getElementById('toast');
  el.textContent = msg;
  el.className = `toast up ${kind}`;
  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => { el.className = 'toast'; }, kind === 'error' ? 6000 : 2600);
}

// A small dialog. buttons: [{label, value, primary}] → resolves with the value.
function dialog(title, body, buttons) {
  return new Promise((resolve) => {
    const prev = document.activeElement;
    const close = (v) => { wrap.remove(); prev?.focus?.(); resolve(v); };
    const box = h('div', { class: 'dialog', role: 'dialog', 'aria-modal': 'true', 'aria-label': title },
      h('h2', {}, title),
      body,
      h('div', { class: 'dialog-buttons' }, buttons.map((b) => h('button', {
        class: b.primary ? 'btn primary' : 'btn', type: 'button', onclick: () => close(typeof b.value === 'function' ? b.value() : b.value),
      }, b.label))));
    const wrap = h('div', { class: 'scrim', onmousedown: (e) => { if (e.target === wrap) close(null); } }, box);
    wrap.addEventListener('keydown', (e) => {
      if (e.key === 'Escape') { e.stopPropagation(); close(null); }
      if (e.key === 'Enter' && e.target.tagName === 'INPUT') {
        e.preventDefault();
        const p = buttons.find((b) => b.primary);
        if (p) close(typeof p.value === 'function' ? p.value() : p.value);
      }
    });
    document.body.append(wrap);
    (box.querySelector('input') || box.querySelector('.btn.primary'))?.focus();
  });
}

// Gives the keyboard back to the document, after a button or a dialog.
function focusDocument() {
  if (mode === 'sheet') sheet?.focus(); else if (mode === 'deck') deck?.editing?.view.focus(); else active()?.focus();
}

async function askToSave() {
  if (!isDirty()) return true;
  const r = await dialog(t('askSave', file?.name || t('untitled')), null, [
    { label: t('saveBtn'), value: 'save', primary: true },
    { label: t('discard'), value: 'discard' },
    { label: t('cancel'), value: null },
  ]);
  if (r === 'save') return save();
  if (r === 'discard') await forgetCopy(); else focusDocument();
  return r === 'discard';
}

// ---------------------------------------------------------------- popups

let openPopup = null;
function closePopup() {
  if (openPopup) { openPopup.el.remove(); openPopup.anchor?.setAttribute('aria-expanded', 'false'); openPopup = null; }
}
function popup(anchor, content) {
  const same = openPopup?.anchor === anchor;
  closePopup();
  if (same) return null;
  const el = h('div', { class: 'popup' }, content);
  document.body.append(el);
  const r = anchor.getBoundingClientRect();
  const w = el.offsetWidth;
  el.style.left = `${Math.max(6, Math.min(r.left, window.innerWidth - w - 6))}px`;
  el.style.top = `${r.bottom + 4}px`;
  anchor.setAttribute('aria-expanded', 'true');
  openPopup = { el, anchor };
  return el;
}
document.addEventListener('mousedown', (e) => {
  if (openPopup && !openPopup.el.contains(e.target) && !openPopup.anchor.contains(e.target)) closePopup();
});
document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape' && openPopup) { const a = openPopup.anchor; closePopup(); a.focus(); }
});

// ---------------------------------------------------------------- running commands

// Each toolbar action is its own step for Undo, as in Word.
function run(cmd) {
  const v = active();
  if (!v) return false;
  const ok = cmd(v.state, (tr) => v.dispatch(closeHistory(tr)), v);
  v.focus();
  return ok;
}

// ---------------------------------------------------------------- toolbar

const ui = {}; // controls that show the state of the selection

function btn(name, title, onclick, opts = {}) {
  const b = h('button', {
    class: `tb ${opts.cls || ''}`, type: 'button', title, 'aria-label': title,
    'aria-pressed': opts.toggle ? 'false' : null,
    onmousedown: (e) => e.preventDefault(), // keep the text selection
    onclick,
    html: opts.text ? `<span class="tb-text ${opts.text[1] || ''}">${opts.text[0]}</span>` : icon(name),
  });
  if (opts.key) ui[opts.key] = b;
  return b;
}

const group = (...kids) => h('div', { class: 'tb-group' }, kids);

// A text box with a list under it (fonts and sizes).
function combo(key, width, items, apply, label) {
  const input = h('input', { class: 'combo-in', style: { width }, 'aria-label': label, title: label, spellcheck: 'false' });
  const arrow = h('button', { class: 'combo-arrow', type: 'button', tabindex: '-1', 'aria-label': label, html: icon('chevron', 'ic sm'), onmousedown: (e) => e.preventDefault() });
  const wrap = h('div', { class: 'combo' }, input, arrow);
  const show = () => {
    const list = h('div', { class: 'menu', role: 'listbox' });
    for (const it of items()) {
      if (it.sep) { list.append(h('div', { class: 'menu-sep' })); continue; }
      list.append(h('button', {
        class: 'menu-item', type: 'button', role: 'option', style: it.style || null,
        onmousedown: (e) => e.preventDefault(),
        onclick: () => { closePopup(); apply(it.value); },
      }, it.label));
    }
    const p = popup(wrap, list);
    p?.querySelector(`[aria-selected="true"]`)?.scrollIntoView({ block: 'nearest' });
  };
  arrow.addEventListener('click', show);
  input.addEventListener('keydown', (e) => {
    if (e.key === 'Enter') { e.preventDefault(); apply(input.value.trim(), true); }
    if (e.key === 'ArrowDown') { e.preventDefault(); show(); }
    if (e.key === 'Escape') { input.value = input.dataset.v || ''; active()?.focus(); }
  });
  input.addEventListener('focus', () => input.select());
  input.addEventListener('blur', () => { input.value = input.dataset.v || ''; });
  ui[key] = input;
  return wrap;
}

// Office's standard colours.
const COLORS = [
  '000000', '404040', '7F7F7F', 'BFBFBF', 'FFFFFF', '1F4E79', '2E75B6', '538135', 'C55A11', '7F6000',
  'C00000', 'FF0000', 'FFC000', 'FFFF00', '92D050', '00B050', '00B0F0', '0070C0', '002060', '7030A0',
];
let lastColor = 'C00000';
let lastHighlight = 'yellow';

function colorButton() {
  const main = btn('color', t('color'), () => run(C.setColor(lastColor)), { cls: 'split-main' });
  const bar = h('span', { class: 'swatch-bar', style: { background: `#${lastColor}` } });
  main.append(bar);
  const more = h('button', {
    class: 'tb split-arrow', type: 'button', 'aria-label': t('color'), title: t('color'), html: icon('chevron', 'ic sm'),
    onmousedown: (e) => e.preventDefault(),
    onclick: () => {
      const pick = (hex) => { closePopup(); if (hex) { lastColor = hex; bar.style.background = `#${hex}`; } run(C.setColor(hex)); };
      const custom = h('input', { type: 'color', class: 'sr', onchange: (e) => pick(e.target.value.slice(1).toUpperCase()) });
      popup(more, h('div', { class: 'palette' },
        h('button', { class: 'pal-auto', type: 'button', onclick: () => pick(null) }, h('span', { class: 'chip', style: { background: '#000' } }), t('auto')),
        h('div', { class: 'pal-grid' }, COLORS.map((c) => h('button', {
          class: 'chip', type: 'button', title: `#${c}`, 'aria-label': `#${c}`, style: { background: `#${c}` }, onclick: () => pick(c),
        }))),
        h('label', { class: 'pal-more' }, custom, t('more'))));
    },
  });
  return h('div', { class: 'split' }, main, more);
}

function highlightButton() {
  const main = btn('highlight', t('highlight'), () => run(C.setHighlight(lastHighlight)), { cls: 'split-main' });
  const bar = h('span', { class: 'swatch-bar', style: { background: HIGHLIGHT_COLORS[lastHighlight] } });
  main.append(bar);
  const more = h('button', {
    class: 'tb split-arrow', type: 'button', 'aria-label': t('highlight'), title: t('highlight'), html: icon('chevron', 'ic sm'),
    onmousedown: (e) => e.preventDefault(),
    onclick: () => {
      const pick = (v) => { closePopup(); if (v) { lastHighlight = v; bar.style.background = HIGHLIGHT_COLORS[v]; } run(C.setHighlight(v)); };
      popup(more, h('div', { class: 'palette' },
        h('div', { class: 'pal-grid hl' }, Object.entries(HIGHLIGHT_COLORS).filter(([k]) => k !== 'white').map(([k, c]) => h('button', {
          class: 'chip', type: 'button', title: k, 'aria-label': k, style: { background: c }, onclick: () => pick(k),
        }))),
        h('button', { class: 'pal-auto', type: 'button', onclick: () => pick(null) }, h('span', { class: 'chip none' }), t('none'))));
    },
  });
  return h('div', { class: 'split' }, main, more);
}

function menuButton(name, title, items) {
  const b = btn(name, title, () => {
    const list = h('div', { class: 'menu' }, items().map((it) => h('button', {
      class: `menu-item ${it.on ? 'on' : ''}`, type: 'button', onmousedown: (e) => e.preventDefault(),
      onclick: () => { closePopup(); it.run(); },
    }, it.label)));
    popup(b, list);
  });
  return b;
}

function tableButton() {
  const b = btn('table', t('table'), () => {
    const N = 8;
    const label = h('div', { class: 'grid-label' }, t('table'));
    const cells = [];
    const grid = h('div', { class: 'grid-pick', style: { gridTemplateColumns: `repeat(${N}, 18px)` } });
    for (let r = 1; r <= N; r++) {
      for (let c = 1; c <= N; c++) {
        const cell = h('button', {
          class: 'gp', type: 'button', 'aria-label': `${r} × ${c}`,
          onmouseenter: () => { for (const x of cells) x.el.classList.toggle('on', x.r <= r && x.c <= c); label.textContent = `${r} × ${c}`; },
          onfocus: () => { for (const x of cells) x.el.classList.toggle('on', x.r <= r && x.c <= c); label.textContent = `${r} × ${c}`; },
          onclick: () => { closePopup(); run(C.insertTable(r, c, contentWidthTwips())); },
        });
        cells.push({ el: cell, r, c });
        grid.append(cell);
      }
    }
    popup(b, h('div', { class: 'grid-wrap' }, grid, label));
  });
  return b;
}

function lineSpacingButton() {
  return menuButton('lineSpacing', t('lineSpacing'), () => {
    const cur = C.selectedParagraphs(active().state)[0]?.node.attrs.spacing?.['w:line'];
    return [1, 1.15, 1.5, 2, 2.5, 3].map((x) => ({
      label: x.toFixed(x % 1 ? 2 : 1).replace(/0$/, '').replace(/\.$/, '.0'),
      on: cur && Number(cur) === Math.round(240 * x),
      run: () => run(C.setLineSpacing(x)),
    }));
  });
}

const FONTS_ZH = ['宋体', '黑体', '微软雅黑', '楷体', '仿宋', '等线'];
const FONTS_LATIN = ['Calibri', 'Cambria', 'Times New Roman', 'Arial', 'Georgia', 'Verdana', 'Tahoma', 'Segoe UI', 'Consolas', 'Courier New'];

// Windows' Chinese fonts are stored under either name; the box shows the one people know.
const ZH_NAMES = { SimSun: '宋体', SimHei: '黑体', 'Microsoft YaHei': '微软雅黑', KaiTi: '楷体', FangSong: '仿宋', DengXian: '等线', NSimSun: '新宋体' };
const shownFont = (f) => (lang === 'zh' && ZH_NAMES[f]) || f;

function fontItems() {
  const docFonts = [...new Set([...(model?.fonts || []), theme.minorLatin, theme.majorLatin, theme.minorEa, theme.majorEa].filter(Boolean))];
  const known = new Set([...FONTS_ZH, ...FONTS_LATIN]);
  const extra = docFonts.filter((f) => !known.has(f) && !known.has(shownFont(f)));
  const item = (f) => ({ label: f, value: f, style: `font-family:"${f}"` });
  const first = lang === 'zh' ? FONTS_ZH : FONTS_LATIN;
  const second = lang === 'zh' ? FONTS_LATIN : FONTS_ZH;
  return [...extra.map(item), ...(extra.length ? [{ sep: true }] : []), ...first.map(item), { sep: true }, ...second.map(item)];
}

function sizeItems() {
  const nums = C.SIZES.map((s) => ({ label: String(s), value: String(s) }));
  if (lang !== 'zh') return nums;
  return [...C.CN_SIZES.map(([n, v]) => ({ label: `${n}  (${v})`, value: String(v) })), { sep: true }, ...nums];
}

function parseSize(v) {
  const cn = C.CN_SIZES.find(([n]) => n === v);
  if (cn) return cn[1];
  const n = Number.parseFloat(v);
  return n >= 1 && n <= 1638 ? Math.round(n * 2) / 2 : null;
}

function styleOptions() {
  const list = model?.styles.list || [];
  const name = (s) => t('styleNames')[s.name.toLowerCase()] || s.name;
  const def = list.find((s) => s.id === model.styles.default);
  const order = ['title', 'subtitle', 'heading 1', 'heading 2', 'heading 3', 'heading 4', 'quote', 'list paragraph', 'no spacing'];
  const rank = (s) => { const i = order.indexOf(s.name.toLowerCase()); return i < 0 ? 100 : i; };
  const rest = list.filter((s) => s !== def && !s.hidden && rank(s) < 100).sort((a, b) => rank(a) - rank(b));
  const others = list.filter((s) => s !== def && !s.hidden && !s.missing && rank(s) === 100).sort((a, b) => a.name.localeCompare(b.name));
  return [{ id: '', label: def ? name(def) : t('styleNames').normal }, ...rest.map((s) => ({ id: s.id, label: name(s) })), ...others.map((s) => ({ id: s.id, label: name(s) }))];
}

function buildStyleSelect() {
  const sel = h('select', { class: 'style-sel', 'aria-label': t('style'), title: t('style'), onchange: (e) => run(C.setStyle(e.target.value)) });
  ui.style = sel;
  return sel;
}

function fillStyleSelect() {
  const sel = ui.style;
  sel.replaceChildren(...styleOptions().map((o) => h('option', { value: o.id }, o.label)));
}

function buildToolbar() {
  const bar = h('div', { class: 'tools', role: 'toolbar', 'aria-label': 'Format' },
    group(btn('undo', `${t('undo')} (Ctrl+Z)`, () => run(undo), { key: 'undo' }), btn('redo', `${t('redo')} (Ctrl+Y)`, () => run(redo), { key: 'redo' })),
    group(buildStyleSelect()),
    group(
      combo('font', '8.5em', fontItems, (v) => v && run(C.setFont(v)), t('font')),
      combo('size', '3.4em', sizeItems, (v) => { const n = parseSize(v); if (n) run(C.setSize(n)); else syncToolbar(); }, t('size')),
      btn('grow', `${t('grow')} (Ctrl+])`, () => run(C.stepSize(1))),
      btn('shrink', `${t('shrink')} (Ctrl+[)`, () => run(C.stepSize(-1))),
    ),
    group(
      btn('', `${t('bold')} (Ctrl+B)`, () => run(C.toggleOnOff('bold')), { toggle: true, key: 'bold', text: ['B', 'b'] }),
      btn('', `${t('italic')} (Ctrl+I)`, () => run(C.toggleOnOff('italic')), { toggle: true, key: 'italic', text: ['I', 'i'] }),
      btn('', `${t('underline')} (Ctrl+U)`, () => run(C.toggleUnderline()), { toggle: true, key: 'underline', text: ['U', 'u'] }),
      btn('', t('strike'), () => run(C.toggleSimple('strike', { on: true })), { toggle: true, key: 'strike', text: ['S', 's'] }),
      btn('', `${t('sup')} (Ctrl+Shift+=)`, () => run(C.toggleSimple('sup')), { toggle: true, key: 'sup', text: ['x²', 'x'] }),
      btn('', `${t('sub')} (Ctrl+=)`, () => run(C.toggleSimple('sub')), { toggle: true, key: 'sub', text: ['x₂', 'x'] }),
      colorButton(),
      highlightButton(),
      btn('clear', t('clear'), () => run(C.clearFormatting())),
    ),
    group(
      btn('alignLeft', `${t('left')} (Ctrl+L)`, () => run(C.setAlign('left')), { toggle: true, key: 'left' }),
      btn('alignCenter', `${t('center')} (Ctrl+E)`, () => run(C.setAlign('center')), { toggle: true, key: 'center' }),
      btn('alignRight', `${t('right')} (Ctrl+R)`, () => run(C.setAlign('right')), { toggle: true, key: 'right' }),
      btn('justify', `${t('justify')} (Ctrl+J)`, () => run(C.setAlign('both')), { toggle: true, key: 'both' }),
    ),
    group(
      btn('bullets', t('bullets'), () => run(C.toggleList('bullet')), { toggle: true, key: 'bullet' }),
      btn('numbering', t('numbering'), () => run(C.toggleList('decimal')), { toggle: true, key: 'decimal' }),
      btn('outdent', t('outdent'), () => run(C.indent(-1))),
      btn('indent', t('indentMore'), () => run(C.indent(1))),
      btn('firstLine', t('firstLine'), () => run(C.toggleFirstLine()), { toggle: true, key: 'firstLine' }),
      lineSpacingButton(),
    ),
    group(
      btn('image', t('image'), pickImage),
      tableButton(),
      btn('pageBreak', `${t('pageBreak')} (Ctrl+Enter)`, () => run(C.insertPageBreak())),
      btn('link', `${t('link')} (Ctrl+K)`, editLink),
    ),
    group(
      btn('pageSetup', t('pageSetup'), changePage),
      btn('headFoot', t('headFoot'), () => { if (side) closeSide(); else editSide(pager.current(), 'header'); }, { toggle: true, key: 'headFoot' }),
    ),
    group(btn('find', `${t('find')} (Ctrl+F)`, () => openFind(false))),
  );
  return bar;
}

function buildTableBar() {
  const tb = (name, label, cmd) => h('button', {
    class: 'tb wide', type: 'button', title: label, onmousedown: (e) => e.preventDefault(), onclick: () => run(cmd),
  }, h('span', { html: icon(name) }), h('span', { class: 'tb-label' }, label));
  const bar = h('div', { class: 'tablebar', hidden: true },
    tb('rowAbove', t('rowAbove'), addRowBefore), tb('rowBelow', t('rowBelow'), addRowAfter),
    tb('colLeft', t('colLeft'), addColumnBefore), tb('colRight', t('colRight'), addColumnAfter),
    tb('delRow', t('delRow'), deleteRow), tb('delCol', t('delCol'), deleteColumn), tb('delTable', t('delTable'), deleteTable));
  ui.tablebar = bar;
  return bar;
}

function setPressed(key, on) {
  const b = ui[key];
  if (b && b.getAttribute('aria-pressed') !== String(!!on)) b.setAttribute('aria-pressed', String(!!on));
}

function syncToolbar() {
  if (!view || !ui.bold) return;
  const s = active().state;
  ui.undo.disabled = undoDepth(s) === 0;
  ui.redo.disabled = redoDepth(s) === 0;
  setPressed('bold', C.isOn(s, 'bold'));
  setPressed('italic', C.isOn(s, 'italic'));
  const u = C.currentMark(s, 'underline');
  setPressed('underline', u && u.attrs.val !== 'none');
  setPressed('strike', C.currentMark(s, 'strike')?.attrs.on);
  setPressed('sup', C.currentMark(s, 'sup'));
  setPressed('sub', C.currentMark(s, 'sub'));

  const paras = C.selectedParagraphs(s);
  const p = paras[0]?.node;
  const sp = C.styleInfo.props[p?.attrs.style || C.styleInfo.defaultId] || {};
  const al = p?.attrs.align || sp.align || 'left';
  for (const k of ['left', 'center', 'right', 'both']) setPressed(k, al === k || (k === 'left' && al === 'start') || (k === 'both' && al === 'distribute'));
  const l = p ? listOf(p.attrs) : null;
  setPressed('bullet', l && kindOf(l.id) === 'bullet');
  setPressed('decimal', l && kindOf(l.id) === 'decimal');
  const ind = p?.attrs.ind;
  setPressed('firstLine', ind && (ind['w:firstLineChars'] || ind['w:firstLine']));

  // style box
  const sid = p?.attrs.style && p.attrs.style !== C.styleInfo.defaultId ? p.attrs.style : '';
  if (ui.style.value !== sid) {
    if (![...ui.style.options].some((o) => o.value === sid)) {
      const st = model.styles.list.find((x) => x.id === sid);
      ui.style.append(h('option', { value: sid }, st ? (t('styleNames')[st.name.toLowerCase()] || st.name) : sid));
    }
    ui.style.value = sid;
  }
  // font and size boxes
  const fm = C.currentMark(s, 'font');
  const fname = fm ? fontName(fm.attrs.map) : (sp.ea && lang === 'zh' ? sp.ea : sp.ascii) || (lang === 'zh' && C.styleInfo.defaults.ea ? C.styleInfo.defaults.ea : C.styleInfo.defaults.ascii) || '';
  setBox(ui.font, shownFont(fname));
  setBox(ui.size, String(C.currentSize(s)));
  ui.tablebar.hidden = !isInTable(s);
}

function setBox(input, v) {
  input.dataset.v = v;
  if (document.activeElement !== input) input.value = v;
}

// ---------------------------------------------------------------- images

const PICTURE_TYPES = /^image\/(png|jpeg|gif|bmp|webp|svg\+xml|x-icon|vnd\.microsoft\.icon)$/;

function mediaUrl(rid) {
  if (!rid || !editor) return null;
  if (mediaUrls.has(rid)) return mediaUrls.get(rid);
  let url = null;
  try {
    const type = editor.media_type(rid);
    if (PICTURE_TYPES.test(type)) {
      const bytes = editor.media(rid);
      if (bytes.length) url = URL.createObjectURL(new Blob([bytes], { type }));
    }
  } catch { url = null; }
  mediaUrls.set(rid, url);
  return url;
}

function walkJson(node, fn) {
  fn(node);
  for (const c of node.content || []) walkJson(c, fn);
}

function contentWidthPt() {
  const pg = word.page;
  return twPt(pg.w - pg.left - pg.right - (pg.gutter || 0));
}
const contentWidthTwips = () => Math.round(contentWidthPt() * 20);

const EXT = { 'image/png': 'png', 'image/jpeg': 'jpg', 'image/gif': 'gif', 'image/bmp': 'bmp', 'image/webp': 'webp', 'image/svg+xml': 'svg' };

// Put a picture file into the document; returns an image node sized to fit the page.
async function imageNode(blob) {
  const ext = EXT[blob.type];
  if (!ext) return null;
  const bytes = new Uint8Array(await blob.arrayBuffer());
  const url = URL.createObjectURL(new Blob([bytes], { type: blob.type }));
  const size = await new Promise((resolve) => {
    const img = new Image();
    img.onload = () => resolve([img.naturalWidth || 300, img.naturalHeight || 200]);
    img.onerror = () => resolve([300, 200]);
    img.src = url;
  });
  const rid = editor.add_image(bytes, ext);
  mediaUrls.set(rid, url);
  let [w, h2] = size; // px
  const maxW = (contentWidthPt() * 4) / 3;
  if (w > maxW) { h2 = (h2 * maxW) / w; w = maxW; }
  return schema.nodes.image.create({ rid, cx: Math.round(w * 9525), cy: Math.round(h2 * 9525), alt: blob.name || '', src: url });
}

async function insertImages(files, pos) {
  const v = active();
  for (const f of files) {
    const node = await imageNode(f);
    if (!node) continue;
    const tr = v.state.tr;
    if (pos != null) { tr.insert(pos, node); pos += node.nodeSize; } else tr.replaceSelectionWith(node);
    v.dispatch(tr.scrollIntoView());
  }
  v.focus();
}

function pickImage() {
  const input = h('input', { type: 'file', accept: 'image/png,image/jpeg,image/gif,image/bmp,image/webp', multiple: true, style: { display: 'none' } });
  input.addEventListener('change', () => { insertImages([...input.files]); input.remove(); });
  document.body.append(input);
  input.click();
}

// Pasted pictures: ones from this document keep their id; pictures given as
// data inside the pasted text are added to the file; the rest are left out.
function fixPastedImages(fragment) {
  const out = [];
  fragment.forEach((node) => {
    if (node.type === schema.nodes.image && !node.attrs.rid) {
      // a picture from another part of this document
      const own = node.attrs.src && [...mediaUrls].find(([, u]) => u === node.attrs.src);
      if (own) { out.push(node.type.create({ ...node.attrs, rid: own[0] }, null, node.marks)); return; }
      const m = /^data:(image\/[\w.+-]+);base64,(.*)$/.exec(node.attrs.src || '');
      if (m && EXT[m[1]]) {
        const bin = atob(m[2]);
        const bytes = new Uint8Array(bin.length);
        for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
        const rid = editor.add_image(bytes, EXT[m[1]]);
        const url = URL.createObjectURL(new Blob([bytes], { type: m[1] }));
        mediaUrls.set(rid, url);
        out.push(node.type.create({ ...node.attrs, rid, src: url }, null, node.marks));
      }
      return;
    }
    out.push(node.isLeaf ? node : node.copy(fixPastedImages(node.content)));
  });
  return Fragment.from(out);
}

class ImageView {
  constructor(node, v, getPos) {
    this.view = v;
    this.node = node;
    this.getPos = getPos;
    this.dom = h('span', { class: 'pic' });
    this.handle = h('span', { class: 'pic-handle', title: '' });
    this.handle.addEventListener('pointerdown', (e) => this.resize(e));
    this.render();
  }
  render() {
    const a = this.node.attrs;
    const w = a.cx / 9525;
    const hgt = a.cy / 9525;
    const src = a.src || mediaUrl(a.rid);
    let inner;
    if (src) {
      inner = h('img', { src, alt: a.alt || '', draggable: 'false', style: { width: `${w}px`, height: `${hgt}px` } });
    } else {
      inner = h('span', { class: 'pic-missing', style: { width: `${w}px`, height: `${hgt}px` } }, a.alt || 'EMF');
    }
    this.box = inner;
    this.dom.replaceChildren(inner, this.handle);
  }
  update(node) {
    if (node.type !== this.node.type) return false;
    const same = node.attrs.cx === this.node.attrs.cx && node.attrs.cy === this.node.attrs.cy && node.attrs.src === this.node.attrs.src;
    this.node = node;
    if (!same) this.render();
    return true;
  }
  selectNode() { this.dom.classList.add('sel'); }
  deselectNode() { this.dom.classList.remove('sel'); }
  stopEvent(e) { return e.target === this.handle; }
  ignoreMutation() { return true; }
  resize(e) {
    e.preventDefault();
    e.stopPropagation();
    const startX = e.clientX;
    const a = this.node.attrs;
    const w0 = a.cx / 9525;
    const ratio = a.cy / a.cx || 1;
    const maxW = (contentWidthPt() * 4) / 3;
    let w = w0;
    this.handle.setPointerCapture(e.pointerId);
    const move = (ev) => {
      w = Math.max(16, Math.min(maxW, w0 + (ev.clientX - startX) / zoom));
      this.box.style.width = `${w}px`;
      this.box.style.height = `${w * ratio}px`;
    };
    const up = () => {
      this.handle.removeEventListener('pointermove', move);
      this.handle.removeEventListener('pointerup', up);
      const pos = this.getPos();
      if (pos == null || Math.abs(w - w0) < 1) return;
      const { state } = this.view;
      const node = state.doc.nodeAt(pos);
      this.view.dispatch(state.tr.setNodeMarkup(pos, null, { ...node.attrs, cx: Math.round(w * 9525), cy: Math.round(w * ratio * 9525) }));
    };
    this.handle.addEventListener('pointermove', move);
    this.handle.addEventListener('pointerup', up);
  }
}

// ---------------------------------------------------------------- links

async function editLink() {
  const v = active();
  if (!v) return;
  const s = v.state;
  const cur = C.currentMark(s, 'link');
  const url = h('input', { type: 'url', class: 'field', value: cur?.attrs.href || '', placeholder: 'https://' });
  const text = h('input', { type: 'text', class: 'field', value: s.doc.textBetween(s.selection.from, s.selection.to, ' ') });
  const body = h('div', { class: 'form' },
    h('label', {}, h('span', {}, t('linkUrl')), url),
    s.selection.empty ? h('label', {}, h('span', {}, t('linkText')), text) : null);
  const buttons = [{ label: cur ? t('ok') : t('insert'), value: 'ok', primary: true }, { label: t('cancel'), value: null }];
  if (cur) buttons.splice(1, 0, { label: t('removeLink'), value: 'remove' });
  const r = await dialog(t('link'), body, buttons);
  if (r === 'remove') {
    const { from, to } = linkRange(v.state) || v.state.selection;
    v.dispatch(v.state.tr.removeMark(from, to, schema.marks.link));
  } else if (r === 'ok') {
    let href = url.value.trim();
    if (!href) return v.focus();
    if (!/^[a-z][\w+.-]*:/i.test(href) && !href.startsWith('#')) href = (href.includes('@') && !href.includes('/') ? 'mailto:' : 'https://') + href;
    if (cur && v.state.selection.empty) {
      const rng = linkRange(v.state);
      if (rng) {
        v.dispatch(v.state.tr.removeMark(rng.from, rng.to, schema.marks.link).addMark(rng.from, rng.to, schema.marks.link.create({ href })));
        return v.focus();
      }
    }
    run(C.setLink(href, text.value.trim()));
  }
  v.focus();
}

// The extent of the link around the cursor.
function linkRange(state) {
  const { $from } = state.selection;
  const mark = schema.marks.link.isInSet($from.marks());
  if (!mark) return null;
  const parent = $from.parent;
  const start = $from.start();
  let from = null;
  let to = null;
  parent.forEach((child, offset) => {
    const has = mark.isInSet(child.marks);
    const a = start + offset;
    const b = a + child.nodeSize;
    if (has && from == null && b >= $from.pos - 0) from = a;
    if (has && from != null) to = b;
    if (!has && from != null && to != null && to < $from.pos) { from = null; to = null; }
  });
  return from != null && to != null ? { from, to } : null;
}

// ---------------------------------------------------------------- find bar

// The bar to find and replace. `doc` is what it works on:
// search(text, matchCase), next(direction) and replace(text) return how many there
// are, replaceAll(text) how many were replaced.
function findBar(doc) {
  const q = h('input', { class: 'field find-q', type: 'search', placeholder: t('findPh'), 'aria-label': t('findPh') });
  const r = h('input', { class: 'field find-r', type: 'text', placeholder: t('replacePh'), 'aria-label': t('replacePh') });
  const cs = h('input', { type: 'checkbox' });
  const count = h('span', { class: 'find-count', 'aria-live': 'polite' });
  const show = (n) => { count.textContent = q.value ? t('results', n) : ''; };
  const update = () => show(doc.search(q.value, cs.checked));
  q.addEventListener('input', update);
  cs.addEventListener('change', update);
  const onEnter = (el, fn) => el.addEventListener('keydown', (e) => {
    if (e.key === 'Enter' && !e.isComposing) { e.preventDefault(); show(fn(e)); }
  });
  onEnter(q, (e) => doc.next(e.shiftKey ? -1 : 1));
  onEnter(r, () => doc.replace(r.value));
  const close = () => { el.hidden = true; doc.search('', false); doc.focus(); };
  const b = (name, label, fn) => h('button', { class: 'tb', type: 'button', title: label, 'aria-label': label, html: icon(name), onclick: fn });
  const tbtn = (label, fn) => h('button', { class: 'btn small', type: 'button', onclick: fn }, label);
  const el = h('div', { class: 'findbar', hidden: true, onkeydown: (e) => { if (e.key === 'Escape') { e.preventDefault(); close(); } } },
    q, b('up', t('prev'), () => show(doc.next(-1))), b('down', t('next'), () => show(doc.next(1))), count,
    h('span', { class: 'find-rep' }, r,
      tbtn(t('replace'), () => show(doc.replace(r.value))),
      tbtn(t('replaceAll'), () => { toast(t('replaced', doc.replaceAll(r.value))); update(); })),
    h('label', { class: 'find-case' }, cs, t('matchCase')),
    b('close', t('close'), close));
  const open = (text, replace) => {
    el.hidden = false;
    if (text) q.value = text;
    update();
    const f = replace ? r : q;
    f.focus();
    f.select();
  };
  return { el, open, close };
}

const wordFind = {
  search: (text, matchCase) => setQuery(view, text, matchCase),
  next: (direction) => findNext(view, direction),
  replace: (text) => replaceCurrent(view, text),
  replaceAll: (text) => replaceAll(view, text),
  focus: () => view.focus(),
};
const sheetFind = {
  search: (text, matchCase) => sheet.search(text, matchCase),
  next: (direction) => sheet.next(direction),
  replace: (text) => sheet.replace(text),
  replaceAll: (text) => sheet.replaceAll(text),
  focus: () => sheet.focus(),
};

function openFind(replace) {
  if (mode === 'sheet') {
    if (sheet && !sheet.commit()) ui.sheetFind.open('', replace);
    return;
  }
  if (!view || mode !== 'word') return;
  closeSide();
  const { from, to } = view.state.selection;
  const sel = view.state.doc.textBetween(from, to, ' ');
  ui.wordFind.open(sel.length < 80 && !sel.includes('\n') ? sel : '', replace);
}

// ---------------------------------------------------------------- the document's look

function propsCss(p) {
  const css = [];
  if (p.pt) css.push(`font-size:${p.pt}pt`);
  if (p.bold != null) css.push(`font-weight:${p.bold ? 700 : 400}`);
  if (p.italic != null) css.push(`font-style:${p.italic ? 'italic' : 'normal'}`);
  if (p.caps) css.push('text-transform:uppercase');
  if (isHex(p.color)) css.push(`color:#${p.color}`);
  const fam = [p.ascii, p.ea].filter(Boolean).map(cssFont);
  if (fam.length) css.push(`font-family:${[...new Set(fam)].join(',')},var(--doc-fallback)`);
  if (p.align) css.push(`text-align:${cssAlign(p.align)}`);
  if (p.before != null) css.push(`margin-top:${twPt(p.before)}pt`);
  if (p.after != null) css.push(`${layout.after}:${twPt(p.after)}pt`);
  if (p.line) css.push(p.line.rule === 'auto' ? `line-height:${(p.line.v / 240) * 1.15}` : `line-height:${twPt(p.line.v)}pt`);
  if (p.left != null) css.push(`margin-left:${twPt(p.left)}pt`);
  if (p.right != null) css.push(`margin-right:calc(${twPt(p.right)}pt + var(--rest, 0pt))`);
  if (p.first != null) css.push(`text-indent:${twPt(p.first)}pt`);
  if (p.under && p.under !== 'none') css.push('text-decoration:underline');
  if (p.strike) css.push('text-decoration:line-through');
  if (/^[\w#.:; -]+$/.test(p.box || '')) css.push(p.box);
  return css.join(';');
}

function applyDocCss(m) {
  const pg = word.page;
  const styles = m.styles;
  const rules = [
    `.page{width:${twPt(pg.w)}pt}`,
    `#doc{padding:${twPt(pg.top)}pt ${twPt(pg.right)}pt ${twPt(pg.bottom)}pt ${twPt(pg.left + (pg.gutter || 0))}pt}`,
    `.doc{${propsCss({ ...styles.defaults, align: null, before: null, after: null, line: null, left: null, first: null })}}`,
    `.doc p{${propsCss({ before: styles.defaults.before ?? 0, after: styles.defaults.after ?? 0, line: styles.defaults.line || { v: 240, rule: 'auto' } })}}`,
    ...tableStyles(styles.tables),
  ];
  for (const s of styles.list) {
    const css = propsCss(s.props);
    if (!css) continue;
    const cls = styleClass(s.id);
    rules.push(`.doc p.ps-${cls}{${css}}`);
    if (s.props.contextual) {
      // "don't add space between paragraphs of the same style" (list styles use it)
      rules.push(`.doc p.ps-${cls}:has(+ p.ps-${cls}){${layout.after}:0}.doc p.ps-${cls} + p.ps-${cls}{margin-top:0}`);
    }
    if (s.id === styles.default) rules.push(`.doc p.ps-default{${css}}`);
  }
  rules.push(...charStyles(styles.chars));
  document.getElementById('doc-css').textContent = rules.join('\n');
}

function applyModel(m) {
  Object.assign(theme, m.theme);
  lists.numbering = m.numbering || {};
  lists.ids = { bullet: m.lists.bullet, decimal: m.lists.decimal };
  lists.newList = (kind) => {
    const id = editor.new_list(kind === 'bullet');
    const base = lists.numbering[lists.ids[kind]];
    lists.numbering[id] = { levels: (base?.levels || []).map((l) => ({ ...l, start: 1 })) };
    return id;
  };
  lists.styleNum = {};
  C.styleInfo.props = {};
  C.styleInfo.names = {};
  for (const s of m.styles.list) {
    if (s.props.num) lists.styleNum[s.id] = s.props.num;
    C.styleInfo.props[s.id] = s.props;
    C.styleInfo.names[s.id] = s.name;
  }
  C.styleInfo.defaults = m.styles.defaults;
  C.styleInfo.defaultId = m.styles.default;
  layout.after = m.addSpaces ? 'padding-bottom' : 'margin-bottom';
  layout.compat = m.compat;
  grid.pitch = m.page.grid;
  grid.tab = m.tab;
  newLines();
  applyDocCss(m);
}

// ---------------------------------------------------------------- editing behaviour

const HEADING = /^(heading|title|subtitle|标题)/i;
// Enter keeps the paragraph's formatting (and the list it is in), as Word does;
// after a heading the next paragraph is body text.
function enter(state, dispatch) {
  const marks = state.storedMarks || (state.selection.$to.parentOffset && state.selection.$from.marks());
  let section = false;
  return splitBlockAs((node, atEnd) => {
    if (node.type !== schema.nodes.paragraph) return null;
    const { ppr, sect } = node.attrs;
    section = !!sect;
    const name = C.styleInfo.names[node.attrs.style] || node.attrs.style || '';
    if (atEnd && HEADING.test(name)) return { type: node.type, attrs: section ? { ppr: /<w:sectPr[\s\S]*<\/w:sectPr>/.exec(ppr)?.[0].replace(/^/, '<w:pPr>') + '</w:pPr>', sect } : {} };
    return { type: node.type, attrs: node.attrs };
  })(state, dispatch && ((tr) => {
    if (marks) tr.ensureMarks(marks);
    if (section) {
      // the section ends with the second half
      const first = tr.selection.$from.before() - 1;
      const at = tr.doc.resolve(first).before();
      tr.setNodeMarkup(at, null, withoutSection(tr.doc.nodeAt(at).attrs));
    }
    dispatch(tr);
  }));
}

function insertTab(state, dispatch) {
  if (dispatch) dispatch(state.tr.replaceSelectionWith(schema.nodes.tab.create()).scrollIntoView());
  return true;
}

function listIndent(dir) {
  return (state, dispatch) => {
    const { $from, empty } = state.selection;
    const p = $from.parent;
    if (p.type !== schema.nodes.paragraph || !listOf(p.attrs)) return false;
    if (empty && $from.parentOffset > 0) return false;
    return C.indent(dir)(state, dispatch);
  };
}

function tabInTable(state, dispatch) {
  if (!isInTable(state)) return false;
  if (goToNextCell(1)(state, dispatch)) return true;
  // Tab in the last cell adds a row, as in Word
  if (!dispatch) return true;
  addRowAfter(state, (tr) => {
    dispatch(tr);
    goToNextCell(1)(view.state, view.dispatch);
  });
  return true;
}

function insertHardBreak(state, dispatch) {
  if (dispatch) dispatch(state.tr.replaceSelectionWith(schema.nodes.hard_break.create()).scrollIntoView());
  return true;
}

function appKeys() {
  const style = (id) => () => run(C.setStyle(id));
  return {
    Enter: chainCommands(C.exitEmptyListItem, enter),
    'Shift-Enter': insertHardBreak,
    'Mod-Enter': C.insertPageBreak(),
    Backspace: C.backspaceListStart,
    Tab: chainCommands(tabInTable, listIndent(1), insertTab),
    'Shift-Tab': chainCommands(goToNextCell(-1), listIndent(-1), () => true),
    'Mod-z': undo,
    'Mod-y': redo,
    'Mod-Shift-z': redo,
    'Mod-b': C.toggleOnOff('bold'),
    'Mod-i': C.toggleOnOff('italic'),
    'Mod-u': C.toggleUnderline(),
    'Mod-=': C.toggleSimple('sub'),
    'Mod-Shift-=': C.toggleSimple('sup'),
    'Mod-Shift-+': C.toggleSimple('sup'),
    'Mod-]': C.stepSize(1),
    'Mod-[': C.stepSize(-1),
    'Mod-Shift-.': C.stepSize(1),
    'Mod-Shift-,': C.stepSize(-1),
    'Mod-e': C.setAlign('center'),
    'Mod-l': C.setAlign('left'),
    'Mod-r': C.setAlign('right'),
    'Mod-j': C.setAlign('both'),
    'Mod-Shift-l': C.toggleList('bullet'),
    'Mod-Alt-1': () => style('Heading1')(),
    'Mod-Alt-2': () => style('Heading2')(),
    'Mod-Alt-3': () => style('Heading3')(),
    'Mod-Shift-n': () => style('')(),
    'Mod-k': () => { editLink(); return true; },
  };
}

// The widths of a table's columns go on fitting when columns come and go: the others
// give or take what is needed.
const columnWidths = new Plugin({
  appendTransaction(trs, before, state) {
    if (!trs.some((t) => t.docChanged)) return null;
    let tr = null;
    let known = null;
    state.doc.descendants((node, pos) => {
      if (node.type !== schema.nodes.table) return !node.isTextblock;
      const { grid } = node.attrs;
      const cells = node.firstChild.children;
      const cols = cells.reduce((n, c) => n + (c.attrs.colspan || 1), 0);
      if (!grid.length || grid.length >= cols) return true;
      if (!known) {
        // the cells there were, with the widths of their columns
        known = new Map();
        before.doc.descendants((t) => {
          if (t.type !== schema.nodes.table) return !t.isTextblock;
          t.forEach((r) => { let at = 0; r.forEach((c) => { const n = c.attrs.colspan || 1; known.set(c, t.attrs.grid.slice(at, at + n)); at += n; }); });
          return true;
        });
      }
      const total = grid.reduce((a, b) => a + b, 0);
      const wide = cells.flatMap((c) => { const w = known.get(c); const n = c.attrs.colspan || 1; return w?.length === n ? w : Array(n).fill(total / cols); });
      const sum = wide.reduce((a, b) => a + b, 0) || 1;
      tr = (tr || state.tr).setNodeMarkup(pos, null, { ...node.attrs, grid: wide.map((w) => Math.round((w * total) / sum)) });
      return true;
    });
    return tr;
  },
});

const emptyLines = new Plugin({ appendTransaction: (_trs, _old, state) => typedMarks(state) });

// Shows a hint in an empty document.
const placeholder = new Plugin({
  props: {
    decorations(state) {
      const d = state.doc;
      if (d.childCount !== 1 || d.firstChild.type !== schema.nodes.paragraph || d.firstChild.content.size) return null;
      return DecorationSet.create(d, [Decoration.node(0, d.firstChild.nodeSize, { class: 'empty', 'data-hint': t('typeHere') })]);
    },
  },
});

function makeState(doc, isSide) {
  return EditorState.create({
    doc,
    plugins: [
      controlsPlugin(),
      ...(isSide ? [keymap({ Escape: () => { closeSide(); return true; }, 'Mod-Enter': () => true })] : [pagesPlugin]),
      keymap(appKeys()),
      keymap(baseKeymap),
      history(),
      dropCursor({ color: '#0b6b8a', width: 2 }),
      gapCursor(),
      tableEditing(),
      columnWidths,
      emptyLines,
      listPlugin,
      ...(isSide ? [] : [findPlugin, placeholder]),
    ],
  });
}

// What the text and the headers and footers have in common.
const shared = {
  nodeViews: { image: (n, v, g) => new ImageView(n, v, g), paragraph: (n) => new ParagraphView(n) },
  clipboardSerializer,
  transformPasted: (slice) => new Slice(fixPastedImages(slice.content), slice.openStart, slice.openEnd),
  handlePaste(v, event, slice) {
    const files = [...(event.clipboardData?.files || [])].filter((f) => EXT[f.type]);
    if (files.length && !event.clipboardData.types.includes('text/html')) {
      insertImages(files);
      return true;
    }
    // Whole paragraphs pasted on an empty line keep their own look (a heading stays
    // a heading), as in Word.
    const { $from, empty } = v.state.selection;
    if (empty && $from.parent.type === schema.nodes.paragraph && !$from.parent.content.size
        && slice.content.childCount > 1 && slice.content.firstChild.type === schema.nodes.paragraph) {
      const from = $from.before();
      const tr = v.state.tr.replace(from, $from.after(), new Slice(slice.content, 0, 0));
      const end = from + slice.content.size;
      tr.setSelection(TextSelection.near(tr.doc.resolve(Math.min(end, tr.doc.content.size)), -1));
      v.dispatch(tr.scrollIntoView().setMeta('paste', true).setMeta('uiEvent', 'paste'));
      return true;
    }
    return false;
  },
};

function createView(state) {
  const mount = document.getElementById('doc');
  view = new EditorView({ mount }, {
    state,
    ...shared,
    handleDrop(v, event, slice, moved) {
      if (moved) return false;
      const files = [...(event.dataTransfer?.files || [])];
      if (!files.length) return false;
      const doc = files.find((f) => extOf(f.name) in TYPES);
      if (doc) { openPicked(host.fromFile?.(doc)); return true; }
      const pics = files.filter((f) => EXT[f.type]);
      if (!pics.length) return false;
      const pos = v.posAtCoords({ left: event.clientX, top: event.clientY });
      insertImages(pics, pos ? pos.pos : null);
      return true;
    },
    handleDoubleClickOn(v, pos, node) {
      if (node.type === schema.nodes.raw || node.type === schema.nodes.raw_block) { toast(t('rawTip')); return true; }
      return false;
    },
    dispatchTransaction(tr) {
      view.updateState(view.state.apply(tr));
      syncToolbar();
      if (tr.docChanged) { word.edits += 1; updateTitle(); countLater(); pager.later(); }
    },
    attributes: { spellcheck: 'false', 'aria-label': 'Document' },
  });
}

// ---------------------------------------------------------------- headers, footers and the page

// Starts typing in the header or footer of a page.
function editSide(page, kind) {
  closeSide();
  let p = pager?.pages[page];
  if (!p) return;
  const own = p.section.page;
  const which = own.first && p.first ? 'first' : word.evenOdd && p.number % 2 === 0 ? 'even' : 'default';
  const name = own.refs?.[kind]?.[which] || (which === 'default' ? `new:${kind}` : null);
  if (!name) { toast(t(which === 'first' ? 'noneOnFirst' : 'noneOnEven')); return; }
  if (!word.parts.has(name)) {
    word.parts.set(name, schema.node('doc', null, [schema.node('paragraph', kind === 'footer' ? { align: 'center' } : null)]));
    pager.layout();
    p = pager.pages[page];
  }
  const el = h('div', { class: 'doc hf side-edit' });
  const b = (label, onclick) => h('button', { class: 'btn small', type: 'button', onmousedown: (e) => e.preventDefault(), onclick }, label);
  const bar = h('div', { class: 'side-bar' }, h('span', {}, t(kind)),
    b(t('pageNumber'), () => insertField('PAGE', p.number)), b(t('pageCount'), () => insertField('NUMPAGES', pager.pages.length)), b(t('done'), () => { closeSide(); view.focus(); }));
  pager.page.append(el, bar);
  session.id = `${session.doc}/${name}`; // ids of links and pictures mean something else here
  const v = new EditorView({ mount: el }, {
    state: makeState(word.parts.get(name), true),
    ...shared,
    dispatchTransaction(tr) {
      v.updateState(v.state.apply(tr));
      syncToolbar();
      if (tr.docChanged) {
        word.parts.set(name, v.state.doc);
        word.edits += 1;
        updateTitle();
        pager.later();
      }
      if (side) numberSide();
    },
    attributes: { spellcheck: 'false', 'aria-label': t(kind) },
  });
  side = { view: v, name, page, kind, el, bar };
  pager.editing = { page, kind };
  pager.hide();
  pager.page.classList.add('in-side');
  placeSide();
  v.dispatch(v.state.tr.setSelection(TextSelection.atEnd(v.state.doc)));
  v.focus();
  setPressed('headFoot', true);
  el.scrollIntoView({ block: 'nearest' });
}

function insertField(name, number) {
  const run = (inner) => `<w:r>${inner}</w:r>`;
  const xml = `${run('<w:fldChar w:fldCharType="begin"/>')}${run(`<w:instrText xml:space="preserve"> ${name} </w:instrText>`)}${run('<w:fldChar w:fldCharType="separate"/>')}${run(`<w:t>${number}</w:t>`)}${run('<w:fldChar w:fldCharType="end"/>')}`;
  const v = side.view;
  v.dispatch(v.state.tr.replaceSelectionWith(schema.nodes.raw.create({ xml, label: String(number), kind: 'field', instr: name }), false).scrollIntoView());
  v.focus();
}

const numberSide = () => { const p = pager.pages[side.page]; fill(side.el, format(p?.number ?? 1, p?.section.page.numbers), pager.pages.length); };

// Puts the header or footer that is being typed in where its page has it.
function placeSide() {
  const p = pager.pages[side.page];
  if (!p) { closeSide(); return; }
  const top = side.kind === 'header';
  const pg = p.section.page;
  Object.assign(side.el.style, {
    left: `${p.x + p.left}px`, width: `${p.wide}px`,
    top: top ? `${p.y + pg.header / 15}px` : 'auto', bottom: top ? 'auto' : `calc(100% - ${p.y + p.tall - pg.footer / 15}px)`,
  });
  Object.assign(side.bar.style, { left: `${p.x + p.left}px`, top: top ? `${p.y + p.top + 4}px` : 'auto', bottom: top ? 'auto' : `calc(100% - ${p.y + p.tall - p.bottom - 4}px)` });
  numberSide();
  setTabsLater(pager.at?.scale || 1);
}

function closeSide() {
  if (!side) return;
  const { view: v, name, el, bar } = side;
  side = null;
  session.id = session.doc;
  // one that was never filled in is not there
  if (name.startsWith('new:') && !v.state.doc.textContent.trim() && v.state.doc.childCount === 1 && !v.state.doc.firstChild.content.size) word.parts.delete(name);
  closeControl();
  v.destroy();
  el.remove();
  bar.remove();
  pager.editing = null;
  pager.page.classList.remove('in-side');
  pager.layout();
  setPressed('headFoot', false);
  syncToolbar();
  updateTitle();
}

// How a paragraph goes with page breaks, from its style and itself.
function flowRules(node) {
  const style = C.styleInfo.props[node?.attrs.style || C.styleInfo.defaultId];
  return { ...C.styleInfo.defaults.flow, ...style?.flow, ...node?.attrs.flow };
}

// Paper, direction and margins. Sections with another size keep it.
async function changePage() {
  if (!pager?.sections) return;
  closeSide();
  const was = pager.pages[pager.current()]?.section.page || word.page;
  const now = await pageSetup(was, { dialog, h });
  focusDocument();
  if (!now) return;
  const change = (pg) => {
    const { top, bottom, left, right } = now;
    const same = pg.w === was.w && pg.h === was.h;
    return { ...pg, top, bottom, left, right, ...(same ? { w: now.w, h: now.h } : {}) };
  };
  const tr = view.state.tr;
  view.state.doc.forEach((n, pos) => { if (n.attrs.sect) tr.setNodeMarkup(pos, null, { ...n.attrs, sect: change(n.attrs.sect) }); });
  if (tr.docChanged) view.dispatch(tr);
  word.page = change(word.page);
  word.edits += 1;
  applyDocCss(model);
  pager.layout();
  fitLayout();
  updateTitle();
}

function showPages() {
  const el = document.getElementById('pages');
  if (!el || !pager) return;
  const n = pager.pages.length;
  const text = n ? t('pageOf', pager.current() + 1, n) : '';
  if (el.textContent !== text) el.textContent = text;
}

// ---------------------------------------------------------------- word count, title, zoom

let countTimer = 0;
function countLater() {
  clearTimeout(countTimer);
  countTimer = setTimeout(count, 250);
}
const CJK = /[㐀-鿿豈-﫿぀-ヿ가-힯]/g;
function count() {
  if (!view) return;
  const d = view.state.doc;
  const text = d.textBetween(0, d.content.size, '\n', ' ');
  const cjk = (text.match(CJK) || []).length;
  const latin = (text.replace(CJK, ' ').match(/[\p{L}\p{N}][\p{L}\p{N}'’_-]*/gu) || []).length;
  document.getElementById('words').textContent = t('words', cjk + latin, text.replace(/\s/g, '').length);
}

let lastTitle = '';
function updateTitle() {
  const name = file?.name || `${t('untitled')}.${EXT_OF[mode]}`;
  const dirty = isDirty();
  const el = document.getElementById('docname');
  if (el) {
    el.textContent = name;
    el.title = file?.path || name;
    el.parentElement.classList.toggle('dirty', dirty);
  }
  const title = `${dirty ? '● ' : ''}${name} - offsed`;
  if (title !== lastTitle) { lastTitle = title; host.setTitle(title); }
}
// a workbook reports its changes by being asked
setInterval(() => { if (mode === 'sheet' && sheet) updateTitle(); }, 600);

function setZoom(z) {
  zoom = Math.round(Math.min(3, Math.max(0.3, z)) * 100) / 100;
  document.documentElement.style.setProperty('--zoom', zoom);
  document.getElementById('zoomval').textContent = `${Math.round(zoom * 100)}%`;
  pager?.later();
}

// On a narrow screen the page reflows to the screen's width instead of shrinking.
function fitLayout() {
  if (!model) return;
  const desk = document.getElementById('desk');
  const pagePx = (twPt(word.page.w) * 4) / 3;
  const fluid = window.innerWidth < pagePx * 0.75 + 40;
  if (desk.classList.contains('fluid') !== fluid) {
    if (fluid) closeSide();
    desk.classList.toggle('fluid', fluid);
    pager?.layout();
  }
}
window.addEventListener('resize', fitLayout);

// ---------------------------------------------------------------- files

async function openPicked(promise) {
  try {
    const f = await promise;
    if (f) await openFile(f);
  } catch (e) {
    toast(t('openFailed') + (e?.message || e), 'error');
  }
}

// Why a file cannot be opened, in words; null if it looks right.
function cannotOpen(f, ext) {
  const b = f.bytes;
  const ole = b.length > 8 && [0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1].every((x, i) => b[i] === x);
  if (ole) {
    // an old binary file, or a new one with a password: that is wrapped in the old format
    const name = Uint8Array.from('EncryptedPackage'.split('').flatMap((c) => [c.charCodeAt(0), 0]));
    let at = b.indexOf(name[0]);
    while (at >= 0) {
      if (name.every((x, k) => b[at + k] === x)) return t('locked');
      at = b.indexOf(name[0], at + 1);
    }
    return t('oldFormat', { doc: 'docx', xls: 'xlsx', ppt: 'pptx' }[ext.slice(0, 3)] || 'docx');
  }
  if (ext in TYPES) return null;
  return t('cannotOpen', f.name);
}

async function openFile(f) {
  const ext = extOf(f.name);
  const problem = cannotOpen(f, ext);
  if (problem) { toast(problem, 'error'); return; }
  const kind = TYPES[ext].mode;
  if (kind === 'sheet') return openSheet(f);
  if (kind === 'deck') return openDeck(f);
  if (!(await askToSave())) return;
  let ed;
  try {
    ed = new WordEditor(f.bytes);
  } catch (e) {
    toast(t('openFailed') + (e?.message || e), 'error');
    return;
  }
  load(ed, f);
  remember(f);
}

async function newDocument() {
  if (!(await askToSave())) return;
  load(WordEditor.blank(), { name: `${t('untitled')}.docx` }, true);
}

// ---------------------------------------------------------------- Excel

async function newSheet() {
  return openSheet({ name: `${t('untitled')}.xlsx` }, true);
}

async function openSheet(f, isNew) {
  if (!(await askToSave())) return;
  let book;
  const title = f.name.replace(/\.[^.]+$/, '');
  try {
    // (a recovered CSV is a workbook inside)
    const text = /\.[ct]sv$/i.test(f.name) && !(f.bytes?.[0] === 0x50 && f.bytes[1] === 0x4b);
    book = isNew ? await Workbook.blank(title) : text ? await Workbook.csv(f.bytes, title) : await Workbook.open(f.bytes, title);
  } catch (e) {
    toast(t('openFailed') + (e?.message || e), 'error');
    return;
  }
  closeSheet();
  mode = 'sheet';
  file = isNew ? { name: f.name } : { name: f.name, path: f.path, handle: f.handle };
  showSheetShell();
  sheet = book;
  sheet.show(document.getElementById('sheet'), lang, toast);
  ui.sheetFind.el.hidden = true;
  const note = document.getElementById('sheet-note');
  note.hidden = !sheet.oldDates;
  note.textContent = sheet.oldDates ? t('oldDates') : '';
  updateTitle();
  if (!isNew) remember(f);
}

function closeSheet() {
  if (sheet) { sheet.destroy(); sheet = null; }
  if (deck) { deck.destroy(); deck = null; }
}

// ---------------------------------------------------------------- PowerPoint

async function newDeck() {
  return openDeck({ name: `${t('untitled')}.pptx` }, true);
}

async function openDeck(f, isNew) {
  if (!(await askToSave())) return;
  let ed;
  try {
    ed = isNew ? SlideEditor.blank() : new SlideEditor(f.bytes);
  } catch (e) {
    toast(t('openFailed') + (e?.message || e), 'error');
    return;
  }
  closeSheet();
  mode = 'deck';
  file = isNew ? { name: f.name } : { name: f.name, path: f.path, handle: f.handle };
  document.body.classList.add('editing');
  const body = h('div', { class: 'deck' });
  app.replaceChildren(h('div', { class: 'shell deck-shell' }, topBar(newDeck), body));
  try {
    deck = new Deck(ed, body, { toast, changed: updateTitle });
  } catch (e) {
    toast(t('openFailed') + (e?.message || e), 'error');
    mode = 'word';
    showHome();
    return;
  }
  updateTitle();
  if (!isNew) remember(f);
}

let sheetShell = null;
function showSheetShell() {
  document.body.classList.add('editing');
  if (!sheetShell) {
    ui.sheetFind = findBar(sheetFind);
    sheetShell = h('div', { class: 'shell sheet-shell' },
      topBar(newSheet),
      ui.sheetFind.el,
      h('div', { class: 'sheet-note', id: 'sheet-note', role: 'note', hidden: true }),
      h('div', { class: 'sheet', id: 'sheet' }));
  }
  if (sheetShell.parentNode !== app) app.replaceChildren(sheetShell);
}

function load(ed, f, isNew) {
  let m;
  let doc;
  let parts;
  const prev = { editor, urls: new Map(mediaUrls) };
  try {
    m = JSON.parse(ed.model());
    editor = ed; // pictures are read from the new document from here on
    mediaUrls.clear();
    const read = (json) => {
      walkJson(json, (n) => { if (n.type === 'image') n.attrs.src = mediaUrl(n.attrs.rid); });
      const d = schema.nodeFromJSON(json);
      d.check();
      return d;
    };
    doc = read(m.doc);
    parts = new Map(Object.entries(m.parts).map(([name, json]) => [name, read(json)]));
  } catch (e) {
    // keep the document that was open
    for (const u of mediaUrls.values()) if (u) URL.revokeObjectURL(u);
    mediaUrls.clear();
    for (const [k, v] of prev.urls) mediaUrls.set(k, v);
    editor = prev.editor;
    ed.free();
    toast(t('openFailed') + (e?.message || e), 'error');
    return;
  }
  for (const u of prev.urls.values()) if (u) URL.revokeObjectURL(u);
  prev.editor?.free();
  if (side) closeSide();
  closeSheet();
  mode = 'word';
  model = m;
  session.doc = Math.random().toString(36).slice(2);
  session.id = session.doc;
  Object.assign(word, { page: m.page, savedPage: JSON.stringify(m.page), parts, savedParts: new Map(parts), evenOdd: m.evenOdd, touched: new Set(), pageWas: false });
  word.notes = Object.fromEntries(Object.entries(m.notes || {}).map(([k, v]) => [k, { ...v, texts: new Map(Object.entries(v.texts).map(([id, d]) => [id, schema.nodeFromJSON(d)])) }]));
  applyModel(m);
  showEditor();
  fillStyleSelect();
  const state = makeState(doc);
  if (view) view.updateState(state); else createView(state);
  savedDoc = doc;
  file = isNew ? { name: f.name } : { name: f.name, path: f.path, handle: f.handle };
  ui.wordFind.el.hidden = true;
  fitLayout();
  pager.layout();
  syncToolbar();
  updateTitle();
  count();
  document.getElementById('desk').scrollTop = 0;
  view.focus();
}

function buildBytes() {
  const json = view.state.doc.toJSON();
  if (JSON.stringify(word.page) !== word.savedPage || word.pageWas) { json.page = word.page; word.pageWas = true; }
  // (every one that differs from the file as it was opened, saved since or not)
  json.parts = Object.fromEntries(changedParts().concat([...word.parts].filter(([n]) => word.touched.has(n))).map(([n, d]) => { word.touched.add(n); return [n, d.toJSON()]; }));
  return editor.save(JSON.stringify(json));
}

function wordSaved() {
  savedDoc = view.state.doc;
  word.savedPage = JSON.stringify(word.page);
  word.savedParts = new Map(word.parts);
}

// The open file as it is now, for a name that ends in `ext`.
function build(ext) {
  if (mode === 'sheet') return sheet.save(ext);
  return { bytes: setFileType(mode === 'deck' ? deck.save() : buildBytes(), ext), complete: true };
}

// The kinds of file to offer: the one it is, then the usual one.
function saveTypes() {
  const own = extOf(file.name);
  const usual = EXT_OF[mode];
  return [...new Set([TYPES[own]?.mode === mode ? own : usual, usual, ...(mode === 'sheet' ? ['csv'] : [])])];
}

let saving = false;
async function save(as) {
  if (saving || !(mode === 'sheet' ? sheet : mode === 'deck' ? deck : view)) return false;
  if (mode === 'sheet') {
    const problem = sheet.commit();
    if (problem) { toast(t('badCell') + problem, 'error'); return false; }
  }
  saving = true;
  try {
    let target = file;
    if (as || !host.canWrite(file)) {
      target = await host.pickSave(file.name, saveTypes());
      if (!target) return false;
    }
    const was = extOf(file.name);
    const ext = TYPES[extOf(target.name)]?.mode === mode ? extOf(target.name) : EXT_OF[mode];
    const { bytes, complete, reason } = build(ext);
    if (!complete) {
      console.error(reason);
      const r = await dialog(t('lossTitle'), h('p', { class: 'dialog-text' }, t('lossText')), [
        ...(as ? [] : [{ label: t('saveAsNew'), value: 'as', primary: true }]),
        { label: t('saveAnyway'), value: 'save', primary: as },
        { label: t('cancel'), value: null },
      ]);
      if (!r) return false;
      if (r === 'as') { saving = false; return await save(true); }
    }
    const ref = await write(target, bytes);
    if (!ref) return false;
    file = ref.downloaded ? { ...file, name: ref.name } : ref;
    if (mode === 'sheet') sheet.markSaved(); else if (mode === 'deck') deck.markSaved(); else wordSaved();
    await forgetCopy();
    updateTitle();
    if (ref.downloaded) toast(t('downloaded', file.name));
    else toast(ext === 'csv' || ext === 'tsv' ? t('savedCsv') : was.endsWith('m') && !ext.endsWith('m') ? t('savedNoMacros') : t('saved'));
    if (ref.path) remember({ name: file.name, path: ref.path });
    return true;
  } catch (e) {
    if (e?.code === 'declined') return false;
    toast(e?.code === 'unavailable' ? t('noDownloads') : t('saveFailed') + (e?.message || e), 'error');
    return false;
  } finally {
    saving = false;
  }
}

// Writes the file. If its place does not take it (read-only, or another program
// has it open), it can go somewhere else.
async function write(target, bytes) {
  try {
    return await host.write(target, bytes);
  } catch (e) {
    if (!host.canWrite(target)) throw e;
    const r = await dialog(t('noWriteTitle'), h('p', { class: 'dialog-text' }, t('noWriteText', target.name, String(e?.message || e))), [
      { label: t('saveAs'), value: 'as', primary: true },
      { label: t('cancel'), value: null },
    ]);
    if (!r) return null;
    const other = await host.pickSave(target.name, saveTypes());
    return other ? host.write(other, bytes) : null;
  }
}

// ---------------------------------------------------------------- work that was not saved

// What recovery.js copies: the open file with what is not saved yet.
const unsaved = {
  dirty: isDirty,
  // tells whether something changed since the last copy
  stamp: () => (mode === 'sheet' ? sheet.version : mode === 'deck' ? deck.version : word.edits),
  copy: () => {
    const ext = saveTypes()[0].replace(/^[ct]sv$/, 'xlsx');
    return { name: file.name, path: file.path, bytes: build(ext).bytes };
  },
};

// Opens a copy from before. It counts as not saved until the person saves it.
async function restore(copy) {
  const bytes = await readCopy(copy.id);
  if (!bytes) return;
  const before = file;
  await openFile({ name: copy.name, path: copy.path, bytes });
  if (file === before || file?.name !== copy.name) return; // it did not open
  if (mode === 'sheet') sheet.changed = true; else if (mode === 'deck') deck.touched(); else savedDoc = schema.nodes.doc.createAndFill();
  updateTitle();
  await copyNow();
  await dropCopy(copy.id);
}

// The list of copies, for the home screen or a dialog.
function copyList(copies, done) {
  const when = new Intl.DateTimeFormat(lang === 'zh' ? 'zh-CN' : undefined, { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });
  return copies.map((c) => {
    const row = h('div', { class: 'copy-item' },
      h('span', { class: 'r-name' }, c.name),
      h('span', { class: 'r-path' }, when.format(new Date(c.time))),
      h('button', { class: 'btn small primary', type: 'button', onclick: () => { done?.(); restore(c); } }, t('restore')),
      h('button', { class: 'btn small', type: 'button', onclick: async () => { await dropCopy(c.id); row.remove(); } }, t('dropCopy')));
    return row;
  });
}

async function print() {
  if (!host.canPrint) { toast(t('printFailed'), 'error'); return; }
  try {
    if (mode === 'sheet') await printTheSheet();
    else if (mode === 'deck') await printTheSlides();
    else if (view) { closeSide(); await pager.print(file.name); }
  } catch (e) {
    console.error(e);
    toast(t('printFailed'), 'error');
  }
}

async function printTheSlides() {
  if (!deck.m.slides.some((s) => !s.hidden)) return;
  const each = h('select', { class: 'field' }, [1, 2, 4, 6].map((n) => h('option', { value: n }, t('slidesPerPage', n))));
  const ok = await dialog(t('printSlides'), h('div', { class: 'form' }, h('label', {}, h('span', {}, t('onEachPage')), each)), [
    { label: t('printNow'), value: true, primary: true },
    { label: t('cancel'), value: false },
  ]);
  if (ok) await deck.print(file.name, Number(each.value));
}

async function printTheSheet() {
  if (!sheet || sheet.commit()) return;
  const setup = printSetup(sheet);
  if (!setup.areas.length) { toast(t('nothingToPrint')); return; }
  const select = (options, value) => {
    const s = h('select', { class: 'field' }, options.map(([v, label]) => h('option', { value: v }, label)));
    s.value = String(value);
    return s;
  };
  const way = select([['0', t('portrait')], ['1', t('landscape')]], setup.landscape ? 1 : 0);
  const paper = select(Object.entries(PAPER).map(([k, v]) => [k, v[0]]), setup.paper);
  const fit = h('input', { type: 'checkbox', checked: setup.fit });
  const first = setup.top || [setup.areas[0].r1, setup.areas[0].r1];
  const top = h('input', { type: 'checkbox', checked: !!setup.top || sheet.model.getFrozenRowsCount(setup.sheet) > 0 });
  const check = (box, label) => h('label', { class: 'check' }, box, label);
  const ok = await dialog(t('printSheet', setup.name), h('div', { class: 'form' },
    h('label', {}, h('span', {}, t('paper')), paper),
    h('label', {}, h('span', {}, t('orientation')), way),
    check(fit, t('fitWidth')),
    check(top, t('repeatTop', first[0] === first[1] ? first[0] : `${first[0]}–${first[1]}`)),
    setup.file.drawings ? h('p', { class: 'dialog-text' }, t('noCharts')) : null), [
    { label: t('printNow'), value: true, primary: true },
    { label: t('cancel'), value: false },
  ]);
  focusDocument();
  if (!ok) return;
  await printSheet(sheet, { ...setup, landscape: way.value === '1', paper: Number(paper.value), fit: fit.checked, top: top.checked ? first : null }, file.name);
}

// Recently opened files (desktop app only: the browser cannot reopen a file by its path).
function recent() {
  try { return JSON.parse(localStorage.getItem('offsed:recent') || '[]'); } catch { return []; }
}
function remember(f) {
  if (!f.path) return;
  const list = [{ name: f.name, path: f.path }, ...recent().filter((r) => r.path !== f.path)].slice(0, 8);
  try { localStorage.setItem('offsed:recent', JSON.stringify(list)); } catch { /* storage unavailable */ }
}

// ---------------------------------------------------------------- screens

function showHome() {
  app.replaceChildren(homeScreen());
  leftCopies().then((copies) => {
    const at = document.querySelector('.home-copies');
    if (!at || !copies.length) return;
    at.replaceChildren(h('h2', {}, t('notSavedBefore')), ...copyList(copies));
    at.hidden = false;
  });
  document.body.classList.remove('editing');
  host.setTitle('offsed');
}

function homeScreen() {
  const drop = h('div', { class: 'home-drop' }, t('dropHint'));
  const recentList = isDesktop ? recent() : [];
  const el = h('main', { class: 'home' },
    h('div', { class: 'home-inner' },
      h('div', { class: 'brand' },
        h('h1', { class: 'wordmark', 'aria-label': 'offsed' }, 'off', h('span', { class: 'caret', 'aria-hidden': 'true' }), 'sed'),
        h('p', { class: 'tag' }, t('appTag'))),
      h('div', { class: 'home-actions' },
        h('button', { class: 'big', type: 'button', onclick: newDocument }, h('span', { class: 'big-ic', html: TEXT_MARK }), h('span', {}, t('newDoc'))),
        h('button', { class: 'big', type: 'button', onclick: newSheet }, h('span', { class: 'big-ic', html: SHEET_MARK }), h('span', {}, t('newSheet'))),
        h('button', { class: 'big', type: 'button', onclick: newDeck }, h('span', { class: 'big-ic', html: SLIDE_MARK }), h('span', {}, t('newDeck'))),
        h('button', { class: 'big wide', type: 'button', onclick: () => openPicked(host.pickOpen()) }, h('span', { class: 'big-ic', html: icon('open', 'ic xl') }), h('span', {}, t('openFile')))),
      drop,
      h('section', { class: 'recent home-copies', hidden: true }),
      recentList.length ? h('section', { class: 'recent' },
        h('h2', {}, t('recent')),
        recentList.map((r) => h('button', {
          class: 'recent-item', type: 'button', title: r.path,
          onclick: () => openPicked(host.read(r.path).catch((e) => {
            try { localStorage.setItem('offsed:recent', JSON.stringify(recent().filter((x) => x.path !== r.path))); } catch { /* ignore */ }
            throw e;
          })),
        }, h('span', { class: 'r-name' }, r.name), h('span', { class: 'r-path' }, r.path.replace(/[\\/][^\\/]*$/, ''))))) : null,
      t('soon') ? h('p', { class: 'soon' }, t('soon')) : null,
      h('div', { class: 'home-foot' },
        h('button', { class: 'lang', type: 'button', onclick: switchLang }, t('lang')),
        h('button', { class: 'lang', type: 'button', onclick: about }, t('about')))));
  return el;
}

function about() {
  dialog(t('about'), h('div', { class: 'about' },
    h('p', {}, t('version', VERSION)),
    h('p', {}, `${t('aboutText')} `, h('a', { href: 'https://github.com/HH-347/offsed', target: '_blank', rel: 'noopener', onclick: (e) => { if (host.openSite) { e.preventDefault(); host.openSite(); } } }, 'github.com/HH-347/offsed')),
    h('h3', {}, t('privacy')),
    h('p', {}, t('privacyText')),
    h('details', {}, h('summary', {}, t('madeWith')), h('pre', { tabindex: 0 }, notices))), [{ label: t('close'), value: null, primary: true }]);
}

// The interface language. The editor's toolbar is rebuilt in the new language.
function switchLang() {
  setLang(lang === 'zh' ? 'en' : 'zh');
  document.documentElement.lang = lang === 'zh' ? 'zh-CN' : 'en';
  editorShell = null;
  sheetShell = null;
  if (mode === 'deck' && deck) {
    toast(t('lang'));
  } else if (mode === 'sheet' && sheet) {
    // the workbook stays open; only the frame around it is rebuilt
    const el = document.getElementById('sheet');
    const note = document.getElementById('sheet-note');
    showSheetShell();
    sheetShell.replaceChild(note, document.getElementById('sheet-note'));
    sheetShell.replaceChild(el, document.getElementById('sheet'));
    sheet.setLanguage(lang);
    updateTitle();
  } else if (document.body.classList.contains('editing') && view) {
    closeSide();
    const state = view.state;
    view.destroy();
    view = null;
    showEditor();
    fillStyleSelect();
    createView(state);
    fitLayout();
    pager.layout();
    syncToolbar();
    updateTitle();
    count();
  } else {
    showHome();
  }
}

let editorShell = null;
function showEditor() {
  document.body.classList.add('editing');
  if (!editorShell) editorShell = buildEditorShell();
  if (editorShell.parentNode !== app) app.replaceChildren(editorShell);
}

// The bar above a document: home, the file's name, and the file buttons.
function topBar(onNew) {
  return h('header', { class: 'bar' },
    h('button', { class: 'tb', type: 'button', title: 'offsed', 'aria-label': 'Home', html: icon('home'), onclick: goHome }),
    h('div', { class: 'title' }, h('span', { class: 'dot', 'aria-hidden': 'true' }), h('span', { id: 'docname' })),
    h('div', { class: 'bar-actions' },
      h('button', { class: 'tb', type: 'button', title: `${t('new')} (Ctrl+N)`, 'aria-label': t('new'), html: icon('new'), onclick: onNew }),
      h('button', { class: 'tb', type: 'button', title: `${t('open')} (Ctrl+O)`, 'aria-label': t('open'), html: icon('open'), onclick: () => openPicked(host.pickOpen()) }),
      h('button', { class: 'tb', type: 'button', title: `${t('save')} (Ctrl+S)`, 'aria-label': t('save'), html: icon('save'), onclick: () => save(false) }),
      h('button', { class: 'tb', type: 'button', title: `${t('saveAs')} (Ctrl+Shift+S)`, 'aria-label': t('saveAs'), html: icon('saveAs'), onclick: () => save(true) }),
      onNew === newSheet ? h('button', { class: 'tb', type: 'button', title: `${t('find')} (Ctrl+F)`, 'aria-label': t('find'), html: icon('find'), onclick: () => openFind(false) }) : null,
      h('button', { class: 'tb', type: 'button', title: `${t('print')} (Ctrl+P)`, 'aria-label': t('print'), html: icon('print'), onclick: print })));
}

async function goHome() {
  if (!(await askToSave())) return;
  savedDoc = null;
  closeSide();
  closeSheet();
  mode = 'word';
  showHome();
}

function buildEditorShell() {
  const top = topBar(newDocument);
  const sheets = h('div', { class: 'sheets', 'aria-hidden': 'true' });
  const page = h('div', { class: 'page' }, sheets, h('div', { class: 'doc', id: 'doc' }));
  const desk = h('main', { class: 'desk', id: 'desk' }, page);
  pager?.destroy();
  pager = new Pager(page, sheets, {
    view: () => view,
    page: () => word.page,
    parts: word.parts,
    evenOdd: () => word.evenOdd,
    notes: () => word.notes,
    rules: flowRules,
    changed: () => { if (side) placeSide(); showPages(); },
  });
  Object.defineProperty(pager.hooks, 'parts', { get: () => word.parts });
  desk.addEventListener('scroll', showPages, { passive: true });
  // two clicks in the margin at the top or bottom: the header or footer
  const inMargin = (e) => (e.target.closest('.side-edit, .side-bar') || desk.classList.contains('fluid') ? null : pager.hit(e.clientX, e.clientY));
  page.addEventListener('dblclick', (e) => {
    const hit = !side && inMargin(e);
    if (hit?.kind) { e.preventDefault(); editSide(hit.page, hit.kind); }
  }, true);
  page.addEventListener('mousedown', (e) => {
    if (!side || e.target.closest('.side-edit, .side-bar')) return;
    const hit = inMargin(e);
    if (hit?.kind) { e.preventDefault(); e.stopPropagation(); editSide(hit.page, hit.kind); } else closeSide();
  }, true);
  desk.addEventListener('wheel', (e) => {
    if (!e.ctrlKey) return;
    e.preventDefault();
    setZoom(zoom * (e.deltaY < 0 ? 1.1 : 1 / 1.1));
  }, { passive: false });
  desk.addEventListener('mousedown', (e) => {
    // clicking around the text puts the cursor at the end
    if ((e.target === desk || e.target === page || sheets.contains(e.target)) && view) {
      e.preventDefault();
      view.dispatch(view.state.tr.setSelection(TextSelection.atEnd(view.state.doc)));
      view.focus();
    }
  });
  const status = h('footer', { class: 'status' },
    h('span', { class: 'counts' }, h('span', { id: 'pages' }), h('span', { id: 'words' })),
    h('span', { class: 'zoom' },
      h('button', { class: 'tb sm', type: 'button', 'aria-label': `${t('zoom')} -`, html: icon('zoomOut', 'ic sm'), onclick: () => setZoom(zoom - 0.1) }),
      h('button', { class: 'zoomval', id: 'zoomval', type: 'button', title: t('zoom'), onclick: () => setZoom(1) }, '100%'),
      h('button', { class: 'tb sm', type: 'button', 'aria-label': `${t('zoom')} +`, html: icon('zoomIn', 'ic sm'), onclick: () => setZoom(zoom + 0.1) })));
  ui.wordFind = findBar(wordFind);
  return h('div', { class: 'shell' }, top, buildToolbar(), buildTableBar(), ui.wordFind.el, desk, status);
}

// ---------------------------------------------------------------- app-wide keys and drops

document.addEventListener('keydown', (e) => {
  if (e.defaultPrevented || !(e.ctrlKey || e.metaKey) || e.altKey) return;
  const k = e.key.toLowerCase();
  const editing = document.body.classList.contains('editing');
  const act = {
    s: editing && (() => save(e.shiftKey)),
    o: () => openPicked(host.pickOpen()),
    n: editing && mode === 'sheet' ? newSheet : editing && mode === 'deck' ? newDeck : newDocument,
    p: editing && print,
    f: editing && mode !== 'deck' && (() => openFind(false)),
    h: editing && mode !== 'deck' && (() => openFind(true)),
  }[k];
  if (act) { e.preventDefault(); act(); }
});

document.addEventListener('dragover', (e) => {
  if ([...(e.dataTransfer?.types || [])].includes('Files')) { e.preventDefault(); document.body.classList.add('dragging'); }
});
document.addEventListener('dragleave', (e) => { if (!e.relatedTarget) document.body.classList.remove('dragging'); });
document.addEventListener('drop', (e) => {
  document.body.classList.remove('dragging');
  const f = [...(e.dataTransfer?.files || [])][0];
  if (!f || e.defaultPrevented) return;
  e.preventDefault();
  openPicked(host.fromFile?.(f));
});

host.onCloseRequest(() => askToSave(), isDirty);
host.onFileDrop((path) => openPicked(host.read(path)));

// ---------------------------------------------------------------- start

(async () => {
  await initWasm({ module_or_path: await loadCore() });
  document.documentElement.lang = lang === 'zh' ? 'zh-CN' : 'en';
  await host.region().then((r) => r && setRegion(r)).catch(() => {});
  const first = await host.initialFile().catch(() => null);
  if (first) await openFile(first);
  if (!file) showHome();
  document.getElementById('boot')?.remove();
  startRecovery(unsaved);
  window.offsed = { open: (bytes, name) => openFile({ bytes, name }), save: () => build(saveTypes()[0]).bytes, dirty: isDirty, copyNow, view: () => view, sheet: () => sheet, deck: () => deck, newDocument, newSheet, newDeck };
  if (file) {
    // started with a file: the home screen, with what is left from before, was not shown
    const copies = await leftCopies();
    if (copies.length) dialog(t('notSavedBefore'), h('div', { class: 'recent copies' }, copyList(copies, () => document.querySelector('.scrim')?.remove())), [{ label: t('later'), value: null }]);
  }
})().catch((e) => {
  app.textContent = `offsed could not start: ${e?.message || e}`;
});
