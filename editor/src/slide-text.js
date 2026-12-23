// The texts on a slide: where they are in a shape, what their paragraphs look
// like, and what may be pasted into them.
import { Plugin } from 'prosemirror-state';
import { Fragment, Slice } from 'prosemirror-model';
import { Decoration, DecorationSet } from 'prosemirror-view';
import { schema, isHex } from './schema.js';
import { format } from './lists.js';

// Every text of a shape with its path, as the Rust side names them: '' is the
// shape's own, 'c1,3' the fourth cell in the second row of a table, 'g2' the
// third shape of a group, 'g2/c1,3' a cell of a table in a group.
export function textsOf(sh, path = '') {
  if (sh.locked) return [];
  const to = (step) => (path ? `${path}/${step}` : step);
  const out = sh.text ? [{ path, holder: sh }] : [];
  sh.table?.rows.forEach((r, i) => r.cells.forEach((c, j) => { if (c.text) out.push({ path: to(`c${i},${j}`), holder: c }); }));
  for (const k of sh.children || []) out.push(...textsOf(k, to(`g${k.n}`)));
  return out;
}
export const textAt = (sh, path) => textsOf(sh).find((x) => x.path === path)?.holder;

const FORMATS = [['alphaLc', 'lowerLetter'], ['alphaUc', 'upperLetter'], ['romanLc', 'lowerRoman'], ['romanUc', 'upperRoman'], ['circleNum', 'decimalEnclosedCircle'], ['ea1', 'chineseCounting']];
export function numberText(type, n) {
  const s = format(n, FORMATS.find(([k]) => type.startsWith(k))?.[1]);
  if (type.endsWith('ParenBoth')) return `(${s})`;
  if (type.endsWith('ParenR')) return `${s})`;
  if (type.endsWith('Period')) return `${s}.`;
  if (type.endsWith('Minus')) return `${s}-`;
  return s;
}

// For each paragraph: its bullet or number, with the colour and size of its first
// text, and the size of its smallest text where that is not the size of its level
// (a line is as high as the largest text in it, so the paragraph must not hold it up).
export function looks(doc) {
  const seen = []; // per level: the last number and how it was written
  const out = [];
  doc.forEach((p) => {
    const { auto, bullet, css } = p.attrs;
    const lvl = p.attrs.lvl || 0;
    let bu = bullet || null;
    if (auto) {
      const last = seen[lvl]?.type === auto.type ? seen[lvl].n : (auto.start || 1) - 1;
      bu = numberText(auto.type, last + 1);
      // empty lines are not counted
      if (p.content.size) seen.splice(lvl, seen.length, { type: auto.type, n: last + 1 });
    } else {
      seen.length = Math.min(seen.length, lvl);
    }
    const base = Number(/font-size:([\d.]+)pt/.exec(css || '')?.[1]) || 18;
    const sizes = [];
    p.forEach((n) => { if (n.type.name !== 'hard_break') sizes.push(sizeOf(n.marks)); });
    if (!sizes.length) sizes.push((p.attrs.typed || []).find((m) => m.type === 'size')?.attrs.pt || null);
    const own = sizes.filter(Boolean);
    const color = bu && p.firstChild?.marks.find((m) => m.type.name === 'color')?.attrs.map['w:val'];
    out.push({
      bu, color: isHex(color) ? `#${color}` : null, first: bu && sizes[0],
      size: own.length ? Math.min(...own) : 0, base: own.length < sizes.length ? base : 0,
    });
  });
  return out;
}
const sizeOf = (marks) => marks.find((m) => m.type.name === 'size')?.attrs.pt || null;
function css({ size, base, color, first }) {
  const pt = (n) => `calc(${n}pt * var(--fs, 1))`;
  return [
    size && `font-size:${base ? `min(${pt(size)}, ${base}pt)` : pt(size)}`,
    color && `--first:${color}`,
    first ? `--bsize:${pt(first)}` : size && base && `--bsize:${base}pt`,
  ].filter(Boolean).join(';');
}

// Puts the looks on paragraphs that were drawn without an editor.
export function dress(body, doc) {
  looks(doc).forEach((l, i) => {
    const p = body.children[i];
    if (!p) return;
    if (l.bu) p.dataset.bu = l.bu;
    p.style.cssText += css(l);
    // a line break at the end starts a new line
    let last = p;
    while (last.lastChild) last = last.lastChild;
    if (last.nodeName === 'BR') last.after('\u200b');
  });
}

function decorate(doc) {
  const all = looks(doc);
  const out = [];
  doc.forEach((p, pos, i) => {
    const attrs = { style: css(all[i]) };
    if (all[i].bu) attrs['data-bu'] = all[i].bu;
    if (attrs.style || all[i].bu) out.push(Decoration.node(pos, pos + p.nodeSize, attrs));
  });
  return DecorationSet.create(doc, out);
}

export const slideText = () => new Plugin({
  state: { init: (_, s) => decorate(s.doc), apply: (tr, old) => (tr.docChanged ? decorate(tr.doc) : old) },
  props: { decorations(s) { return this.getState(s); }, transformPasted: forSlide },
  appendTransaction(trs, _old, state) {
    // text typed on an empty line looks the way the line says
    const { $from, empty } = state.selection;
    const p = $from.parent;
    if (empty && !state.storedMarks && p.attrs.typed?.length && !p.content.size) {
      return state.tr.setStoredMarks(p.attrs.typed.map((m) => schema.markFromJSON(m)));
    }
    if (!trs.some((tr) => tr.docChanged)) return null;
    // pasted paragraphs take the look of the ones they are pasted into
    let like = null;
    let tr = null;
    state.doc.forEach((n) => { if (!like && n.attrs.css != null) like = n.attrs; });
    if (!like) return null;
    state.doc.forEach((n, pos) => {
      if (n.attrs.css != null) { like = n.attrs; return; }
      const { css, lvl, bullet, auto, ppr } = like;
      tr = (tr || state.tr).setNodeMarkup(pos, null, { ...n.attrs, css, lvl, bullet, auto, ppr });
    });
    return tr;
  },
});

// Slides hold paragraphs of text; tables, pictures and Word's own objects do
// not go into them. What they say does.
const MARKS = new Set(['bold', 'italic', 'underline', 'strike', 'color', 'size', 'font', 'sup', 'sub', 'rprx']);
const INLINE = new Set(['text', 'hard_break']);
export function forSlide(slice) {
  const line = (node) => {
    const out = [];
    node.forEach((c) => {
      const marks = c.marks.filter((m) => MARKS.has(m.type.name));
      if (INLINE.has(c.type.name)) out.push(c.mark(marks));
      else if (c.type.name === 'tab') out.push(schema.text('\t', marks));
      else if (c.type.name === 'raw' && c.attrs.kind === 'field' && c.attrs.xml.startsWith('<a:fld')) out.push(c);
      else if (c.attrs.label) out.push(schema.text(c.attrs.label, marks));
    });
    return out;
  };
  if (slice.content.firstChild?.isInline) return new Slice(Fragment.from(line(slice.content)), 0, 0);
  const paras = [];
  slice.content.descendants((n) => {
    if (n.type.name === 'paragraph') {
      const { css, lvl, bullet, auto, end, typed, ppr, align } = n.attrs;
      if (n.content.size && !line(n).length) return false; // only a picture
      paras.push(schema.nodes.paragraph.create(css != null ? { css, lvl, bullet, auto, end, typed, ppr, align } : { align }, line(n)));
      return false;
    }
    if (n.type.name === 'raw_block' && n.attrs.label) paras.push(schema.nodes.paragraph.create(null, schema.text(n.attrs.label)));
    return true;
  });
  if (!paras.length) return Slice.empty;
  return new Slice(Fragment.from(paras), Math.min(1, slice.openStart), Math.min(1, slice.openEnd));
}
