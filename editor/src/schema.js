// The document schema. It mirrors the JSON that the Rust core (src/docx.rs)
// produces from a .docx and turns back into one.
import { Schema, DOMSerializer } from 'prosemirror-model';
import { t } from './i18n.js';

// Which open document the editor holds; copied content carries it so that
// ids that only mean something inside one file are not pasted into another.
export const session = { id: '' };
const same = (dom) => dom.getAttribute('data-doc') === session.id && session.id !== '';
const json = (s, d) => { try { return JSON.parse(s); } catch { return d; } };

const HIGHLIGHT = {
  yellow: '#ffff00', green: '#00ff00', cyan: '#00ffff', magenta: '#ff00ff', blue: '#0000ff', red: '#ff0000',
  darkBlue: '#000080', darkCyan: '#008080', darkGreen: '#008000', darkMagenta: '#800080', darkRed: '#800000',
  darkYellow: '#808000', darkGray: '#808080', lightGray: '#c0c0c0', black: '#000000', white: '#ffffff',
};
export const HIGHLIGHT_COLORS = HIGHLIGHT;

// Theme font names, filled in when a document opens.
export const theme = { majorLatin: '', minorLatin: '', majorEa: '', minorEa: '' };
const THEME_KEYS = {
  majorHAnsi: 'majorLatin', majorAscii: 'majorLatin', minorHAnsi: 'minorLatin', minorAscii: 'minorLatin',
  majorEastAsia: 'majorEa', minorEastAsia: 'minorEa',
};
// Names and colours come from the file. Nothing in them may end the CSS value
// they are put in, or a crafted file could load something from the internet.
export const cssFont = (f) => (/^[A-Za-z][\w-]*$/.test(f) ? f : `"${String(f).replace(/["\\\x00-\x1f\x7f]/g, '')}"`);
export const isHex = (c) => /^[0-9a-f]{6}$/i.test(c);
const ALIGN = { both: 'justify', distribute: 'justify', thaiDistribute: 'justify', start: 'left', end: 'right', left: 'left', center: 'center', right: 'right' };
export const cssAlign = (a) => ALIGN[a] || 'left';

// CSS font-family for a w:rFonts attribute map.
export function fontFamily(map) {
  const pick = (direct, th) => map[direct] || theme[THEME_KEYS[map[th]]] || '';
  const list = [pick('w:ascii', 'w:asciiTheme'), pick('w:eastAsia', 'w:eastAsiaTheme'), map['w:hAnsi']]
    .filter(Boolean);
  return [...new Set(list)].map(cssFont).join(', ');
}
// The font name the toolbar shows for a w:rFonts map.
export function fontName(map) {
  return map['w:eastAsia'] && /[^\x00-\x7f]/.test(map['w:eastAsia']) ? map['w:eastAsia']
    : map['w:ascii'] || map['w:hAnsi'] || map['w:eastAsia'] || theme[THEME_KEYS[map['w:asciiTheme']]] || '';
}

// How this document wants spaces and tables laid out, filled in when it opens. Word
// takes the larger of the spaces after one paragraph and before the next, as margins
// do; old documents can ask for both.
export const layout = { after: 'margin-bottom', compat: 15 };
const twipPt = (v) => `${(Number(v) || 0) / 20}pt`;
// CSS that the Rust side wrote for lines and shading: nothing else gets through.
const cssBox = (v) => (/^[\w#.:; -]*$/.test(v || '') ? v || '' : '');
export const styleClass = (id) => String(id).replace(/[^\w-]/g, '_');

// Inline CSS for a paragraph's own (direct) formatting.
export function paraStyle(a) {
  const css = [];
  if (a.align) css.push(`text-align:${cssAlign(a.align)}`);
  const ind = a.ind || {};
  const left = ind['w:left'] ?? ind['w:start'];
  if (left != null) css.push(`margin-left:${twipPt(left)}`);
  const right = ind['w:right'] ?? ind['w:end'];
  if (right != null) css.push(`margin-right:calc(${twipPt(right)} + var(--rest, 0pt))`);
  if (ind['w:firstLineChars'] != null) css.push(`text-indent:${Number(ind['w:firstLineChars']) / 100}em`);
  else if (ind['w:firstLine'] != null) css.push(`text-indent:${twipPt(ind['w:firstLine'])}`);
  if (ind['w:hanging'] != null) css.push(`text-indent:-${twipPt(ind['w:hanging'])}`);
  const sp = a.spacing || {};
  const auto = (k) => /^(1|true|on)$/.test(sp[k] || '');
  if (auto('w:beforeAutospacing')) css.push('margin-top:14pt');
  else if (sp['w:before'] != null) css.push(`margin-top:${twipPt(sp['w:before'])}`);
  if (auto('w:afterAutospacing')) css.push(`${layout.after}:14pt`);
  else if (sp['w:after'] != null) css.push(`${layout.after}:${twipPt(sp['w:after'])}`);
  if (sp['w:line'] != null) {
    const rule = sp['w:lineRule'] || 'auto';
    css.push(rule === 'auto' ? `line-height:${(Number(sp['w:line']) / 240) * 1.15}` : `line-height:${twipPt(sp['w:line'])}`);
  }
  if (a.box) css.push(cssBox(a.box));
  return css.join(';');
}

// How a run looks that has formatting the editor has no button for.
function runStyle(xml) {
  const on = (name) => { const m = new RegExp(`<w:${name}(?: w:val="(\\w+)")?\\s*/>`).exec(xml); return !!m && !/^(0|false|off|none)$/.test(m[1] || ''); };
  const val = (name, what) => new RegExp(`<w:${name}(?: [^>]*)? w:${what}="(-?\\w+)"`).exec(xml)?.[1];
  const css = [];
  if (on('caps')) css.push('text-transform:uppercase');
  if (on('smallCaps')) css.push('font-variant-caps:small-caps');
  if (on('dstrike')) css.push('text-decoration:line-through double');
  if (on('vanish')) css.push('opacity:0.45;text-decoration:underline dotted');
  const gap = Number(val('spacing', 'val'));
  if (gap) css.push(`letter-spacing:${gap / 20}pt`);
  const wide = Number(val('w', 'val'));
  if (wide && wide !== 100) css.push(`font-stretch:${wide}%`);
  const fill = val('shd', 'fill');
  if (isHex(fill || '')) css.push(`background-color:#${fill}`);
  return css.join(';') || null;
}

const paraAttrs = {
  ppr: { default: '' }, style: { default: null }, align: { default: null }, num: { default: null }, ind: { default: null }, spacing: { default: null },
  // how it goes with page breaks, its tab stops, its lines and shading, and the page of the section it ends
  flow: { default: null }, tabs: { default: null }, box: { default: null }, sect: { default: null },
  // the marks for text typed on an empty line
  typed: { default: null },
  // slides: outline level, the look worked out from the slide master, bullet or numbering,
  // and the end-of-paragraph mark
  lvl: { default: null }, css: { default: null }, bullet: { default: null }, auto: { default: null }, end: { default: null },
};

// Attributes for a paragraph that goes on from one which ends a section: the end stays there.
export const withoutSection = (a) => (a.sect ? { ...a, sect: null, ppr: a.ppr.replace(/<w:sectPr(?:\s[^>]*)?(?:\/>|>[\s\S]*?<\/w:sectPr>)/, '') } : a);

function alignFromDom(dom) {
  const t = dom.style.textAlign;
  return { center: 'center', right: 'right', justify: 'both' }[t] || null;
}

export const schema = new Schema({
  nodes: {
    doc: { content: 'block+' },
    paragraph: {
      content: 'inline*',
      group: 'block',
      attrs: paraAttrs,
      parseDOM: [
        {
          tag: 'p[data-p]',
          getAttrs: (dom) => {
            const a = json(dom.getAttribute('data-p'), {});
            return same(dom) ? withoutSection(a) : { align: a.align || null, ind: a.ind || null, spacing: a.spacing || null };
          },
        },
        { tag: 'p', getAttrs: (dom) => ({ align: alignFromDom(dom) }) },
        { tag: 'h1', attrs: { style: 'Heading1' } },
        { tag: 'h2', attrs: { style: 'Heading2' } },
        { tag: 'h3', attrs: { style: 'Heading3' } },
        { tag: 'h4', attrs: { style: 'Heading3' } },
        { tag: 'div', getAttrs: (dom) => (dom.querySelector('p,div,table,h1,h2,h3,li') ? false : { align: alignFromDom(dom) }) },
        { tag: 'li', getAttrs: (dom) => ({ num: { id: dom.closest('ol') ? '__decimal' : '__bullet', lvl: 0 } }) },
      ],
      toDOM(node) {
        const a = node.attrs;
        if (a.css != null) {
          const al = { center: 'center', right: 'right', both: 'justify', left: 'left' }[a.align];
          return ['p', { class: 'sp', style: a.css + (al ? `;text-align:${al}` : '') }, 0];
        }
        // "automatic" space, as web pages have it: none within a list
        const loose = a.num && /^(1|true|on)$/.test(a.spacing?.['w:beforeAutospacing'] || a.spacing?.['w:afterAutospacing'] || '');
        return ['p', { class: `ps-${styleClass(a.style || '') || 'default'}${loose ? ' loose' : ''}`, style: paraStyle(a) || null }, 0];
      },
    },
    table: {
      content: 'table_row+',
      tableRole: 'table',
      isolating: true,
      group: 'block',
      attrs: { tblpr: { default: '' }, grid: { default: [] }, view: { default: null } },
      parseDOM: [{ tag: 'table', getAttrs: (dom) => (same(dom) ? json(dom.getAttribute('data-t'), {}) : {}) }],
      toDOM: tableDom,
    },
    // a control around paragraphs and tables
    sdt: {
      content: 'block+',
      group: 'block',
      isolating: true,
      attrs: { shell: { default: '' }, title: { default: null }, hint: { default: null } },
      parseDOM: [{ tag: 'div.sdt', getAttrs: (dom) => (same(dom) ? json(dom.getAttribute('data-t'), false) : false) }],
      toDOM(node) { return ['div', { class: `sdt${node.attrs.hint ? ' hint' : ''}`, 'data-title': node.attrs.title || null }, 0]; },
    },
    table_row: {
      content: 'table_cell+',
      tableRole: 'row',
      // wrap: the controls it is in; pre, post: bookmarks and the like before and after it;
      // look: lines and margins of its own
      attrs: { trpr: { default: '' }, look: { default: null }, wrap: { default: null }, pre: { default: null }, post: { default: null } },
      parseDOM: [{ tag: 'tr', getAttrs: (dom) => (same(dom) ? json(dom.getAttribute('data-t'), {}) : {}) }],
      toDOM(node) {
        const has = (name) => (new RegExp(`<w:${name}(?: w:val="(?:1|true|on)")?\\s*/>`).test(node.attrs.trpr) ? '1' : null);
        // rows that are repeated on every page, and rows that stay in one piece
        const high = Number(/<w:trHeight\b[^>]*w:val="(\d+)"/.exec(node.attrs.trpr)?.[1]);
        return ['tr', { 'data-head': has('tblHeader'), 'data-keep': has('cantSplit'), style: [high ? `height:${high / 20}pt` : '', ...rowLook(node.attrs.look)].filter(Boolean).join(';') || null }, 0];
      },
    },
    table_cell: {
      content: 'block+',
      tableRole: 'cell',
      isolating: true,
      // skip: there is no cell here in the file, as long as nothing is in it
      attrs: { tcpr: { default: '' }, skip: { default: null }, colspan: { default: 1 }, rowspan: { default: 1 }, colwidth: { default: null }, vmerge: { default: null }, w: { default: null }, box: { default: null }, wrap: { default: null }, pre: { default: null }, post: { default: null } },
      parseDOM: ['td', 'th'].map((tag) => ({
        tag,
        getAttrs: (dom) => ({ ...(same(dom) ? json(dom.getAttribute('data-t'), {}) : {}), colspan: Number(dom.getAttribute('colspan') || 1) }),
      })),
      toDOM(node) {
        const a = node.attrs;
        return ['td', { colspan: a.colspan > 1 ? a.colspan : null, class: a.vmerge === 'continue' ? 'vcont' : a.skip ? 'skip' : null, style: `${a.w ? `width:${a.w / 20}pt;` : ''}${cssBox(a.box)}` || null }, 0];
      },
    },
    raw_block: {
      group: 'block',
      atom: true,
      selectable: true,
      attrs: { xml: {}, label: { default: '' }, kind: { default: 'other' } },
      toDOM(node) {
        return ['div', { class: 'raw-block', 'data-kind': node.attrs.kind, contenteditable: 'false' }, node.attrs.label || ' '];
      },
    },
    text: { group: 'inline' },
    tab: {
      inline: true, group: 'inline', atom: true,
      parseDOM: [{ tag: 'span.tab' }],
      toDOM() { return ['span', { class: 'tab' }, '\t']; },
    },
    hard_break: {
      inline: true, group: 'inline', selectable: false,
      parseDOM: [{ tag: 'br' }],
      toDOM() { return ['br']; },
    },
    page_break: {
      inline: true, group: 'inline', atom: true,
      parseDOM: [{ tag: 'span.page-break' }],
      toDOM() { return ['span', { class: 'page-break', 'data-label': t('pageBreakLabel'), contenteditable: 'false' }]; },
    },
    image: {
      inline: true, group: 'inline', atom: true, draggable: true,
      attrs: { rid: {}, cx: { default: 914400 }, cy: { default: 914400 }, alt: { default: '' }, xml: { default: '' }, src: { default: null } },
      parseDOM: [
        { tag: 'img[data-t]', getAttrs: (dom) => (same(dom) ? { ...json(dom.getAttribute('data-t'), {}), src: dom.getAttribute('src') } : false) },
        { tag: 'img[src]', getAttrs: (dom) => ({ rid: '', src: dom.getAttribute('src'), cx: Math.round((dom.width || 200) * 9525), cy: Math.round((dom.height || 150) * 9525) }) },
      ],
      toDOM(node) {
        const a = node.attrs;
        return ['img', { src: a.src || '', alt: a.alt || '', style: `width:${Number(a.cx) / 9525}px;height:${Number(a.cy) / 9525}px` }];
      },
    },
    // something to fill in on a form
    control: {
      inline: true, group: 'inline', atom: true,
      attrs: { xml: {}, kind: { default: 'text' }, label: { default: '' }, empty: { default: null }, info: { default: {} }, up: { default: null } },
      parseDOM: [
        { tag: 'span.control', getAttrs: (dom) => (same(dom) ? json(dom.getAttribute('data-t'), false) : false) },
        { tag: 'span.control', ignore: true },
      ],
      toDOM(node) {
        const { kind, label, empty, info } = node.attrs;
        const locked = !!info?.locked;
        return ['span', {
          class: `control c-${/^\w+$/.test(kind) ? kind : 'text'}${empty ? ' hint' : ''}${locked ? ' locked' : ''}`,
          title: info?.title || null, contenteditable: 'false', role: locked ? null : 'button',
        }, label.trim() ? label : '\u2002\u2002\u2002\u2002\u2002'];
      },
    },
    raw: {
      inline: true, group: 'inline', atom: true,
      attrs: { xml: {}, label: { default: '' }, kind: { default: 'other' }, instr: { default: null } },
      parseDOM: [
        { tag: 'span.raw', getAttrs: (dom) => (same(dom) ? json(dom.getAttribute('data-t'), false) : false) },
        { tag: 'span.raw', ignore: true },
      ],
      toDOM(node) {
        const { kind, instr, label } = node.attrs;
        return ['span', { class: 'raw', 'data-kind': kind, 'data-instr': instr, title: kind === 'symbol' || kind === 'note' ? null : t('rawTip'), contenteditable: 'false' }, label || ''];
      },
    },
  },
  marks: {
    // The first ones are the outer elements: an underline takes the colour of what
    // is around it, and raised text is smaller than that.
    color: {
      attrs: { map: { default: {} } },
      parseDOM: [
        { tag: 'span[data-c]', getAttrs: (dom) => ({ map: json(dom.getAttribute('data-c'), {}) }) },
        { style: 'color', getAttrs: (v) => { const h = cssHex(v); return h ? { map: { 'w:val': h } } : false; } },
      ],
      toDOM: (m) => { const v = m.attrs.map['w:val']; return ['span', { style: isHex(v) ? `color:#${v}` : null }]; },
    },
    font: {
      attrs: { map: { default: {} } },
      parseDOM: [{ tag: 'span[data-f]', getAttrs: (dom) => ({ map: json(dom.getAttribute('data-f'), {}) }) }, { style: 'font-family', getAttrs: (v) => { const f = v.split(',')[0].replace(/["']/g, '').trim(); return f && !/^(inherit|initial|serif|sans-serif|monospace)$/.test(f) ? { map: { 'w:ascii': f, 'w:hAnsi': f, 'w:eastAsia': f, 'w:cs': f } } : false; } }],
      // (with the same fonts after it as the paragraph has: where a font is missing, two
      // others on one line would make it higher)
      toDOM: (m) => { const f = fontFamily(m.attrs.map); return ['span', { style: f ? `font-family:${f},var(--doc-fallback)` : null }]; },
    },
    size: {
      attrs: { pt: { default: 11 } },
      parseDOM: [{ style: 'font-size', getAttrs: (v) => { const pt = cssPt(v); return pt ? { pt } : false; } }],
      // on a slide, text can be shrunk to fit its box (--fs)
      toDOM: (m) => ['span', { style: `font-size:calc(${Number(m.attrs.pt) || 11}pt * var(--fs, 1))` }],
    },
    bold: {
      attrs: { on: { default: true } },
      parseDOM: [{ tag: 'b' }, { tag: 'strong' }, { style: 'font-weight', getAttrs: (v) => (/^(bold(er)?|[5-9]\d\d)$/.test(v) ? {} : false) }],
      toDOM: (m) => ['span', { style: `font-weight:${m.attrs.on ? 700 : 400}` }],
    },
    italic: {
      attrs: { on: { default: true } },
      parseDOM: [{ tag: 'i' }, { tag: 'em' }, { style: 'font-style=italic' }],
      toDOM: (m) => ['span', { style: `font-style:${m.attrs.on ? 'italic' : 'normal'}` }],
    },
    highlight: {
      attrs: { val: { default: 'yellow' } },
      parseDOM: [{ tag: 'span[data-hl]', getAttrs: (dom) => ({ val: dom.getAttribute('data-hl') }) }],
      toDOM: (m) => ['span', { style: HIGHLIGHT[m.attrs.val] ? `background-color:${HIGHLIGHT[m.attrs.val]}` : null }],
    },
    underline: {
      attrs: { val: { default: 'single' } },
      parseDOM: [{ tag: 'u' }, { style: 'text-decoration', getAttrs: (v) => (v.includes('underline') ? {} : false) }],
      toDOM: (m) => ['span', { class: m.attrs.val === 'none' ? 'u-none' : `u u-${String(m.attrs.val).replace(/\W/g, '')}` }],
    },
    strike: {
      attrs: { on: { default: true } },
      parseDOM: [{ tag: 's' }, { tag: 'strike' }, { tag: 'del' }, { style: 'text-decoration', getAttrs: (v) => (v.includes('line-through') ? {} : false) }],
      toDOM: (m) => ['span', { class: m.attrs.on ? 'strike' : null }],
    },
    sup: { excludes: 'sub', parseDOM: [{ tag: 'sup' }], toDOM: () => ['sup', 0] },
    sub: { excludes: 'sup', parseDOM: [{ tag: 'sub' }], toDOM: () => ['sub', 0] },
    link: {
      attrs: { href: { default: '' }, rid: { default: '' }, anchor: { default: null }, map: { default: {} } },
      inclusive: false,
      parseDOM: [
        { tag: 'a[data-t]', getAttrs: (dom) => { const a = json(dom.getAttribute('data-t'), {}); return same(dom) ? a : { ...a, rid: '' }; } },
        { tag: 'a[href]', getAttrs: (dom) => ({ href: dom.getAttribute('href') }) },
      ],
      toDOM: (m) => ['a', { href: m.attrs.href || (m.attrs.anchor ? `#${m.attrs.anchor}` : null), title: m.attrs.href || m.attrs.anchor || '', class: 'link' }],
    },
    // Text put in while changes were tracked.
    change: {
      attrs: { tag: { default: 'w:ins' }, map: { default: {} } },
      inclusive: false,
      toDOM: (m) => ['span', { class: 'ins', title: [m.attrs.map['w:author'], (m.attrs.map['w:date'] || '').slice(0, 10)].filter(Boolean).join(', ') || null }],
    },
    // Run formatting the editor does not model; kept so saving never drops it.
    rprx: {
      attrs: { xml: { default: '' } },
      parseDOM: [{ tag: 'span[data-rprx]', getAttrs: (dom) => (same(dom) ? { xml: dom.getAttribute('data-rprx') } : false) }],
      toDOM: (m) => {
        const x = m.attrs.xml;
        const style = /<w:rStyle w:val="([^"]*)"/.exec(x)?.[1];
        return ['span', { class: style === 'Hyperlink' ? 'link' : style ? `cs-${styleClass(style)}` : x.includes('<a:hlinkClick') ? 'hlink' : null, style: x.includes('<w:') ? runStyle(x) : null }];
      },
    },
  },
});

// A table as wide as its columns say, where it stands, and its lines. A new one looks
// like Word's "Table Grid".
const cssLine = (v) => (/^(none|[\d.]+pt (solid|double|dotted|dashed) #[0-9a-f]{6})$/i.test(v || '') ? v : '');
const cssPad = (pad) => `--pad:${[0, 108, 0, 108].map((d, i) => `${(pad[i] ?? d) / 20}pt`).join(' ')}`;
// Lines and margins that one row has instead of those of its table.
function rowLook(look) {
  const css = [];
  for (const [k, side] of [['h', 'insideH'], ['v', 'insideV'], ['t', 'top'], ['r', 'right'], ['b', 'bottom'], ['l', 'left']]) {
    if (cssLine(look?.lines?.[side])) css.push(`--${k}:${look.lines[side]}`);
  }
  if (look?.pad) css.push(cssPad(look.pad));
  return css;
}
function tableDom(node) {
  const v = node.attrs.view || { style: node.attrs.tblpr ? null : 'TableGrid', firstRow: true, firstCol: true, bands: true };
  const cols = node.firstChild ? node.firstChild.children.reduce((n, c) => n + (c.attrs.colspan || 1), 0) : 0;
  const grid = node.attrs.grid.slice(0, cols);
  const total = grid.reduce((a, b) => a + b, 0);
  const fits = total > 0 && grid.length === cols;
  const css = [];
  if (v.pct) css.push(`width:calc(${v.pct / 100} * (100% - var(--rest, 0pt)))`); else if (fits) css.push(`width:${total / 20}pt`);
  // columns make room for a long word (the others give it), unless they are fixed
  let long = false;
  node.descendants((n) => { if (n.isTextblock) long ||= /[^\s\u2e80-\u9fff\uac00-\ud7ff\uff00-\uffef-]{40}/.test(n.textContent); return !n.isTextblock && !long; });
  if (fits && (v.fixed || long)) css.push('table-layout:fixed');
  const pad = v.pad || [];
  if (v.align === 'center') css.push('margin-left:auto', 'margin-right:auto');
  else if (v.align === 'right' || v.align === 'end') css.push('margin-left:auto');
  // before Word 2013 the text of the first cell, not its line, stood at the margin
  else css.push(`margin-left:${(v.ind || 0) / 20 - (layout.compat < 15 ? (pad[3] ?? 108) / 20 : 0)}pt`);
  for (const side of ['top', 'right', 'bottom', 'left']) if (cssLine(v.lines?.[side])) css.push(`border-${side}:${cssLine(v.lines[side])}`);
  if (cssLine(v.lines?.insideH)) css.push(`--h:${v.lines.insideH}`);
  if (cssLine(v.lines?.insideV)) css.push(`--v:${v.lines.insideV}`);
  if (v.pad) css.push(cssPad(pad));
  const on = { fr: v.firstRow, lr: v.lastRow, fc: v.firstCol, lc: v.lastCol, bh: v.bands, bv: v.colBands };
  const lined = tables.lined.has(v.style) || Object.values(v.lines || {}).some((l) => l !== 'none');
  return ['table', { class: ['tbl', /^(center|right|end)$/.test(v.align) ? `t-${v.align === 'center' ? 'mid' : 'end'}` : '', v.style ? `ts-${styleClass(v.style)}` : '', lined ? '' : 'tbl-n', ...Object.keys(on).filter((k) => on[k])].filter(Boolean).join(' '), style: css.join(';') },
    ...(fits ? [['colgroup', {}, ...grid.map((w) => ['col', { style: `width:${v.pct ? `${(w / total) * 100}%` : `${w / 20}pt`}` }])]] : []),
    ['tbody', 0]];
}

// Table styles of the open document that draw lines (others get guides on the screen).
export const tables = { lined: new Set() };

// The CSS of the table styles. All rules count the same, so the later one wins, as in
// Word: the whole table, bands, first and last columns, first and last rows.
export function tableStyles(styles) {
  const rules = [];
  tables.lined.clear();
  const row = (n) => `:where(tr:nth-child(${n} of :not(.gap)))`;
  for (const [id, s] of Object.entries(styles || {})) {
    const T = `.doc table.ts-${styleClass(id)}`;
    const own = { ...s.lines };
    const css = [];
    for (const side of ['top', 'right', 'bottom', 'left']) if (cssLine(own[side])) css.push(`border-${side}:${own[side]}`);
    if (cssLine(own.insideH)) css.push(`--h:${own.insideH}`);
    if (cssLine(own.insideV)) css.push(`--v:${own.insideV}`);
    if (s.pad) css.push(cssPad(s.pad));
    if (Object.values(own).some((l) => l !== 'none') || Object.values(s.parts || {}).some((p) => Object.values(p.lines || {}).some((l) => l !== 'none'))) tables.lined.add(id);
    const w = s.parts?.whole || {};
    if (w.line?.rule === 'auto') css.push(`--line:${w.line.v / 240}`);
    if (css.length) rules.push(`${T}{${css.join(';')}}`);
    const space = [w.before != null && `margin-top:${twipPt(w.before)}`, w.after != null && `${layout.after}:${twipPt(w.after)}`, w.align && `text-align:${cssAlign(w.align)}`].filter(Boolean);
    if (space.length) rules.push(`${T} p{${space.join(';')}}`);
    const cells = (part, where, last) => {
      const p = s.parts?.[part];
      if (!p) return;
      const c = [];
      if (isHex(p.fill || '')) c.push(`background-color:#${p.fill}`);
      if (isHex(p.color || '')) c.push(`color:#${p.color}`);
      if (p.bold != null) c.push(`font-weight:${p.bold ? 700 : 400}`);
      if (p.italic != null) c.push(`font-style:${p.italic ? 'italic' : 'normal'}`);
      if (p.caps) c.push('text-transform:uppercase');
      const l = p.lines || {};
      if (part !== 'whole') for (const side of ['top', 'bottom']) if (cssLine(l[side])) c.push(`border-${side}:${l[side]}`);
      if (c.length) rules.push(`${T}${where}{${c.join(';')}}`);
      if (part === 'whole') return;
      // lines within the part, and at its ends
      if (cssLine(l.insideV)) rules.push(`${T}${where}:where(:not(:first-child)){border-left:${l.insideV}}`, `${T}${where}:where(:not(:last-child)){border-right:${l.insideV}}`);
      if (cssLine(l.left)) rules.push(`${T}${where}${last ? '' : ':where(:first-child)'}{border-left:${l.left}}`);
      if (cssLine(l.right)) rules.push(`${T}${where}${last ? '' : ':where(:last-child)'}{border-right:${l.right}}`);
    };
    const td = '>tbody>*>td';
    cells('whole', td);
    cells('band1Vert', `:where(.bv:not(.fc))${td}:where(:nth-child(odd))`, true);
    cells('band1Vert', `:where(.bv.fc)${td}:where(:nth-child(even))`, true);
    cells('band2Vert', `:where(.bv:not(.fc))${td}:where(:nth-child(even))`, true);
    cells('band2Vert', `:where(.bv.fc)${td}:where(:nth-child(odd):not(:first-child))`, true);
    cells('band1Horz', `:where(.bh:not(.fr))>tbody>${row('odd')}>td`);
    cells('band1Horz', `:where(.bh.fr)>tbody>${row('even')}>td`);
    cells('band2Horz', `:where(.bh:not(.fr))>tbody>${row('even')}>td`);
    cells('band2Horz', `:where(.bh.fr)>tbody>${row('2n+3')}>td`);
    cells('firstCol', `:where(.fc)${td}:where(:first-child)`, true);
    cells('lastCol', `:where(.lc)${td}:where(:last-child)`, true);
    cells('firstRow', `:where(.fr)>tbody>:where(tr:nth-child(1 of :not(.gap)),tr.again)>td`);
    cells('lastRow', `:where(.lr)>tbody>:where(tr:nth-last-child(1 of :not(.gap)))>td`);
  }
  return rules;
}

// What copying puts on the clipboard: the same HTML plus the Word details,
// so that pasting inside the document keeps headings, lists and pictures.
function withData(spec, extra) {
  const [tag, attrs, ...rest] = spec;
  if (attrs && typeof attrs === 'object' && !Array.isArray(attrs) && !attrs.nodeType) return [tag, { ...attrs, ...extra }, ...rest];
  return [tag, extra, attrs, ...rest].filter((x) => x !== undefined);
}
const doc = () => ({ 'data-doc': session.id });
// Other programs do not know our variables.
const plain = (spec) => {
  const style = spec[1]?.style;
  if (style) spec[1].style = style.replace(/calc\(([\d.-]+pt) \+ var\(--rest, 0pt\)\)/g, '$1').replace(/calc\(([\d.]+) \* \(100% - var\(--rest, 0pt\)\)\)/g, (_, k) => `${k * 100}%`);
  return spec;
};
const base = DOMSerializer.fromSchema(schema);
export const clipboardSerializer = new DOMSerializer(
  {
    ...base.nodes,
    paragraph: (n) => withData(plain(schema.nodes.paragraph.spec.toDOM(n)), { 'data-p': JSON.stringify(n.attrs), ...doc() }),
    table: (n) => withData(plain(schema.nodes.table.spec.toDOM(n)), { 'data-t': JSON.stringify(n.attrs), ...doc() }),
    table_row: (n) => withData(schema.nodes.table_row.spec.toDOM(n), { 'data-t': JSON.stringify(n.attrs), ...doc() }),
    table_cell: (n) => withData(schema.nodes.table_cell.spec.toDOM(n), { 'data-t': JSON.stringify(n.attrs), ...doc() }),
    sdt: (n) => withData(schema.nodes.sdt.spec.toDOM(n), { 'data-t': JSON.stringify(n.attrs), ...doc() }),
    control: (n) => withData(schema.nodes.control.spec.toDOM(n), { 'data-t': JSON.stringify(n.attrs), ...doc() }),
    image: (n) => withData(schema.nodes.image.spec.toDOM(n), { 'data-t': JSON.stringify({ ...n.attrs, src: null }), ...doc() }),
    raw: (n) => withData(schema.nodes.raw.spec.toDOM(n), { 'data-t': JSON.stringify(n.attrs), ...doc() }),
    raw_block: (n) => withData(schema.nodes.raw_block.spec.toDOM(n), { 'data-t': JSON.stringify(n.attrs), ...doc() }),
  },
  {
    ...base.marks,
    color: (m) => withData(schema.marks.color.spec.toDOM(m), { 'data-c': JSON.stringify(m.attrs.map) }),
    highlight: (m) => withData(schema.marks.highlight.spec.toDOM(m), { 'data-hl': m.attrs.val }),
    size: (m) => ['span', { style: `font-size:${Number(m.attrs.pt) || 11}pt` }],
    font: (m) => withData(['span', { style: `font-family:${fontFamily(m.attrs.map)}` }], { 'data-f': JSON.stringify(m.attrs.map) }),
    link: (m) => withData(schema.marks.link.spec.toDOM(m), { 'data-t': JSON.stringify(m.attrs), ...doc() }),
    rprx: (m) => withData(schema.marks.rprx.spec.toDOM(m), { 'data-rprx': m.attrs.xml, ...doc() }),
  },
);

function cssHex(v) {
  v = v.trim().toLowerCase();
  let m = v.match(/^#([0-9a-f]{6})$/);
  if (m) return m[1].toUpperCase();
  m = v.match(/^#([0-9a-f]{3})$/);
  if (m) return m[1].split('').map((c) => c + c).join('').toUpperCase();
  m = v.match(/^rgba?\((\d+),\s*(\d+),\s*(\d+)/);
  if (m) return [m[1], m[2], m[3]].map((n) => Number(n).toString(16).padStart(2, '0')).join('').toUpperCase();
  return null;
}
function cssPt(v) {
  const m = v.trim().match(/^([\d.]+)(pt|px)$/);
  if (!m) return null;
  const n = Number(m[1]);
  const pt = m[2] === 'pt' ? n : n * 0.75;
  return pt >= 1 && pt <= 400 ? Math.round(pt * 2) / 2 : null;
}
