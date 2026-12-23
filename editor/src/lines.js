// How high lines are and where tabs end, as Word has it: single spacing is what the
// font says (more for Chinese, Japanese and Korean fonts), and in documents with a
// line grid every line takes whole grid lines.
import { DOMSerializer } from 'prosemirror-model';
import { schema, cssFont, fontFamily, theme, isHex, styleClass } from './schema.js';
import { styleInfo } from './commands.js';

export const grid = { pitch: 0, tab: 720 }; // of the open document, in twips

const serializer = DOMSerializer.fromSchema(schema);
const EAST = /[\u2e80-\u9fff\uac00-\ud7ff\uf900-\ufaff\uff00-\uffef]/;
const EAST_FONT = /[\u2e80-\u9fff\uac00-\ud7ff]|^(NSimSun|SimSun|SimHei|KaiTi|FangSong|DengXian|Microsoft (YaHei|JhengHei)|P?MingLiU|MS P?(Mincho|Gothic)|Yu (Mincho|Gothic)|Meiryo|Malgun|Batang|Gulim|Dotum|ST(Song|Kaiti|Fangsong|Xihei|Zhongsong|Heiti)|Source Han|Noto (Sans|Serif) CJK)/i;

const ctx = document.createElement('canvas').getContext('2d');
const known = new Map();
// Height of a line of single-spaced text against the size of the font.
function lineOf(name) {
  let f = known.get(name);
  if (f == null) {
    const font = name ? `${cssFont(name)}, sans-serif` : 'sans-serif';
    if (EAST_FONT.test(name)) {
      // Word adds three tenths. A font this computer lacks counts as one like SimSun.
      const wide = (css) => { ctx.font = `100px ${css}`; return ctx.measureText('中文Ag').width; };
      const there = ['monospace', 'serif'].some((other) => wide(`${cssFont(name)}, ${other}`) !== wide(other));
      ctx.font = `100px ${font}`;
      const m = ctx.measureText('x');
      f = (there ? (m.fontBoundingBoxAscent + m.fontBoundingBoxDescent) / 100 : 1) * 1.3;
    } else {
      const probe = document.createElement('div');
      probe.style.cssText = `position:absolute;visibility:hidden;font:100px/normal ${font}`;
      probe.textContent = 'x';
      document.body.append(probe);
      f = probe.offsetHeight / 100 || 1.17;
      probe.remove();
    }
    known.set(name, f);
  }
  return f;
}

const THEME = { majorHAnsi: 'majorLatin', majorAscii: 'majorLatin', minorHAnsi: 'minorLatin', minorAscii: 'minorLatin', majorEastAsia: 'majorEa', minorEastAsia: 'minorEa' };
const face = (map, k) => map[`w:${k}`] || theme[THEME[map[`w:${k}Theme`]]] || '';

// The size of the text in a paragraph and the height of its lines, as CSS.
export function linesOf(p) {
  const d = styleInfo.defaults || {};
  const s = styleInfo.props[p.attrs.style || styleInfo.defaultId] || {};
  const base = { pt: s.pt || d.pt || 11, ascii: s.ascii || d.ascii || '', ea: s.ea || d.ea || '' };
  let tallest = 0;
  let size = 0; // of the tallest
  let least = 0;
  const add = (pt, name) => {
    const high = pt * lineOf(name);
    if (high > tallest) { tallest = high; size = pt; }
    least = least ? Math.min(least, pt) : pt;
  };
  p.forEach((n) => {
    if (!n.isText && !n.attrs.label) return;
    const text = n.isText ? n.text : n.attrs.label;
    const mark = (k) => n.marks.find((m) => m.type.name === k);
    const pt = mark('size')?.attrs.pt || base.pt;
    const map = mark('font')?.attrs.map || {};
    if (EAST.test(text)) add(pt, face(map, 'eastAsia') || base.ea);
    if (/[\u0021-\u02ff\u0370-\u1fff]/.test(text)) add(pt, face(map, 'ascii') || base.ascii);
  });
  if (!tallest) {
    // nothing but spaces; or empty, then it is as high as its mark at the end
    const marks = p.firstChild ? p.firstChild.marks.map((m) => m.toJSON()) : p.attrs.typed || [];
    const mark = (k) => marks.find((m) => m.type === k)?.attrs;
    add(mark('size')?.pt || base.pt, face(mark('font')?.map || {}, 'ascii') || base.ascii);
  }
  const sp = p.attrs.spacing || {};
  const own = sp['w:line'] != null ? { v: Number(sp['w:line']) || 240, rule: sp['w:lineRule'] || 'auto' } : s.line;
  const line = own || d.line || { v: 240, rule: 'auto' };
  const flow = { ...d.flow, ...s.flow, ...p.attrs.flow };
  const pitch = flow.snap === false ? 0 : grid.pitch / 20;
  let high;
  if (line.rule === 'exact') high = `${line.v / 20}pt`;
  else {
    const natural = pitch ? Math.ceil(tallest / pitch - 0.01) * pitch : tallest;
    if (line.rule === 'atLeast') high = `${Math.max(line.v / 20, natural)}pt`;
    else {
      const one = pitch ? `${natural}pt` : Math.round((tallest / size) * 1000) / 1000;
      // the style of a table around it can say something else than the document does
      high = `calc(${one} * ${own ? own.v / 240 : `var(--line, ${line.v / 240})`})`;
    }
  }
  // Two fonts in a line make it higher, as each sits differently in it. So if all of
  // the text has one that is not that of the style, the paragraph has it as well.
  let font = null;
  const all = p.firstChild ? [] : [p.attrs.typed?.find((m) => m.type === 'font')?.attrs.map];
  p.forEach((n) => { if (n.isText) all.push(n.marks.find((m) => m.type.name === 'font')?.attrs.map); });
  if (all.length && all.every(Boolean)) {
    const [one, ...more] = all.map(fontFamily);
    if (one && more.every((f) => f === one)) font = `${one}, var(--doc-fallback)`;
  }
  return { size: `${least}pt`, high, font };
}

let cache = new WeakMap();
// Forget what was worked out: another document, other styles or another grid.
export function newLines() { cache = new WeakMap(); }
function dress(dom, node) {
  let l = cache.get(node);
  if (!l) { l = linesOf(node); cache.set(node, l); }
  if (dom.style.fontSize !== l.size) dom.style.fontSize = l.size;
  if (dom.style.lineHeight !== l.high) dom.style.lineHeight = l.high;
  if (dom.ownFont !== l.font) { dom.ownFont = l.font; dom.style.fontFamily = l.font || ''; }
}

// Text typed on an empty line looks the way the line says.
export function typedMarks(state) {
  const { $from, empty } = state.selection;
  const p = $from.parent;
  if (!empty || state.storedMarks || !p.attrs.typed?.length || p.content.size) return null;
  return state.tr.setStoredMarks(p.attrs.typed.map((m) => schema.markFromJSON(m)));
}

// Paragraphs whose tabs have to be set again.
const tabsLater = new Set();
const hasTabs = (node) => { let y = false; node.forEach((c) => { y ||= c.type.name === 'tab' || c.attrs.kind === 'place'; }); return y; };

export class ParagraphView {
  constructor(node) {
    this.node = node;
    this.dom = serializer.serializeNode(node.type.create(node.attrs));
    this.contentDOM = this.dom;
    this.draw();
  }
  draw() {
    dress(this.dom, this.node);
    if (hasTabs(this.node)) { this.dom.pmNode = this.node; tabsLater.add(this.dom); }
  }
  update(node) {
    if (!node.sameMarkup(this.node)) return false;
    this.node = node;
    this.draw();
    return true;
  }
  ignoreMutation(m) { return m.type === 'attributes'; }
}

// A document drawn without an editor (headers and footers).
export function draw(doc) {
  const out = document.createDocumentFragment();
  out.append(serializer.serializeFragment(doc.content));
  const all = [...out.querySelectorAll('p')];
  doc.descendants((n) => {
    if (n.type.name !== 'paragraph') return true;
    const p = all.shift();
    if (!p) return false;
    dress(p, n);
    if (hasTabs(n)) p.pmNode = n;
    if (!n.content.size) p.append(document.createElement('br'));
    return false;
  });
  return out;
}

// The tab stops of a paragraph: those of its style and its own, in order.
function stopsOf(node) {
  const s = styleInfo.props[node.attrs.style || styleInfo.defaultId] || {};
  let list = [...(s.tabs || [])];
  for (const t of node.attrs.tabs || []) {
    list = list.filter((o) => o.pos !== t.pos);
    if (t.kind !== 'clear') list.push(t);
  }
  return list.sort((a, b) => a.pos - b.pos);
}

const PX = 96 / 1440; // of a twip
const FILL = { dot: 'dot', middleDot: 'dot', hyphen: 'dash', underscore: 'line', heavy: 'line' };

// Gives every tab in a paragraph the width to its stop. The paragraph has to be on
// the page; `scale` is how much larger than life it is drawn.
export function setTabs(p, scale = 1) {
  const node = p.pmNode;
  if (!node || !p.isConnected) return;
  const stops = stopsOf(node);
  const tabs = [...p.querySelectorAll('.tab, .raw[data-kind="place"]')];
  const placed = tabs.some((t) => t.dataset.instr);
  p.style.tabSize = `${grid.tab * PX}px`;
  if (p.ownRight != null) { p.style.marginRight = p.ownRight; p.ownRight = null; }
  const style = getComputedStyle(p);
  const indent = Number.parseFloat(style.marginLeft) || 0;
  // the browser counts from where the paragraph begins, Word from the margin
  const off = Math.abs(indent / (grid.tab * PX) - Math.round(indent / (grid.tab * PX))) > 0.02;
  const own = stops.length > 0 || placed || off;
  for (const t of tabs) { t.classList.toggle('set', own); t.style.width = ''; delete t.dataset.fill; }
  if (!own) return;
  const box = p.getBoundingClientRect();
  const wide = box.width / scale + indent + (Number.parseFloat(style.marginRight) || 0) - (Number.parseFloat(style.getPropertyValue('--rest')) || 0); // of the text on the page
  tabs.forEach((t, i) => {
    t.style.width = '0';
    const r = t.getBoundingClientRect();
    const x = (r.left - box.left) / scale + indent;
    const place = { left: 0, center: wide / 2, right: wide }[t.dataset.instr];
    let stop = place != null ? { pos: place / PX, kind: t.dataset.instr } : stops.find((s) => s.pos * PX > x + 0.5);
    if (!stop && indent > x + 0.5) stop = { pos: indent / PX, kind: 'left' };
    if (!stop) stop = { pos: (Math.floor(x / (grid.tab * PX) + 0.01) + 1) * grid.tab, kind: 'left' };
    let w = stop.pos * PX - x;
    // a stop further right than the text goes: the line goes on into the margin
    const more = stop.pos * PX - box.width / scale - indent;
    if (more > 0.5 && /^(right|end|center|decimal)$/.test(stop.kind)) {
      p.ownRight ??= p.style.marginRight;
      p.style.marginRight = `${(Number.parseFloat(style.marginRight) || 0) - more - 1}px`;
    }
    if (/^(right|end|center|decimal)$/.test(stop.kind)) {
      // the text after it, up to the next tab, ends there or stands around it
      const after = document.createRange();
      after.setStartAfter(t);
      if (tabs[i + 1]) after.setEndBefore(tabs[i + 1]); else after.setEndAfter(p.lastChild);
      let [a, b] = [Infinity, -Infinity];
      for (const q of after.getClientRects()) {
        if (q.top < r.bottom && q.bottom > r.top) { a = Math.min(a, q.left); b = Math.max(b, q.right); }
      }
      const text = b > a ? (b - a) / scale : 0;
      w -= stop.kind === 'center' ? text / 2 : text;
    }
    t.style.width = `${Math.max(0, w)}px`;
    if (stop.fill) t.dataset.fill = FILL[stop.fill] || '';
  });
}

export function setTabsLater(scale) {
  for (const p of tabsLater) setTabs(p, scale);
  tabsLater.clear();
}

// CSS for character styles, from the model.
export function charStyles(chars) {
  const rules = [];
  for (const [id, p] of Object.entries(chars || {})) {
    const css = [];
    if (p.pt) css.push(`font-size:${p.pt}pt`);
    if (p.bold != null) css.push(`font-weight:${p.bold ? 700 : 400}`);
    if (p.italic != null) css.push(`font-style:${p.italic ? 'italic' : 'normal'}`);
    if (p.caps) css.push('text-transform:uppercase');
    if (isHex(p.color || '')) css.push(`color:#${p.color}`);
    if (p.under && p.under !== 'none') css.push('text-decoration:underline');
    if (p.strike) css.push('text-decoration:line-through');
    if (p.vert === 'superscript' || p.vert === 'subscript') css.push(`vertical-align:${p.vert === 'subscript' ? 'sub' : 'super'}`, 'line-height:0', ...(p.pt ? [] : ['font-size:66%']));
    const fam = [p.ascii, p.ea].filter(Boolean).map(cssFont);
    if (fam.length) css.push(`font-family:${fam.join(',')},var(--doc-fallback)`);
    const name = `.cs-${styleClass(id)}`;
    if (css.length) rules.push(`.doc ${name}{${css.join(';')}}`);
    // raised by the style and by hand is raised once
    if (p.vert) rules.push(`.doc :is(sup,sub) ${name},.doc ${name} :is(sup,sub){vertical-align:baseline;font-size:inherit}`);
  }
  return rules;
}
