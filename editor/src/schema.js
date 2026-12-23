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

const twipPt = (v) => `${(Number(v) || 0) / 20}pt`;

// Inline CSS for a paragraph's own (direct) formatting.
export function paraStyle(a) {
  const css = [];
  if (a.align) css.push(`text-align:${cssAlign(a.align)}`);
  const ind = a.ind || {};
  const left = ind['w:left'] ?? ind['w:start'];
  if (left != null) css.push(`margin-left:${twipPt(left)}`);
  const right = ind['w:right'] ?? ind['w:end'];
  if (right != null) css.push(`margin-right:${twipPt(right)}`);
  if (ind['w:firstLineChars'] != null) css.push(`text-indent:${Number(ind['w:firstLineChars']) / 100}em`);
  else if (ind['w:firstLine'] != null) css.push(`text-indent:${twipPt(ind['w:firstLine'])}`);
  if (ind['w:hanging'] != null) css.push(`text-indent:-${twipPt(ind['w:hanging'])}`);
  const sp = a.spacing || {};
  // Word adds the space after one paragraph to the space before the next, so padding, not margin
  if (sp['w:before'] != null) css.push(`padding-top:${twipPt(sp['w:before'])}`);
  if (sp['w:after'] != null) css.push(`padding-bottom:${twipPt(sp['w:after'])}`);
  if (sp['w:line'] != null) {
    const rule = sp['w:lineRule'] || 'auto';
    css.push(rule === 'auto' ? `line-height:${(Number(sp['w:line']) / 240) * 1.15}` : `line-height:${twipPt(sp['w:line'])}`);
  }
  return css.join(';');
}

const paraAttrs = {
  ppr: { default: '' }, style: { default: null }, align: { default: null }, num: { default: null }, ind: { default: null }, spacing: { default: null },
  // slides: outline level, the look worked out from the slide master, bullet or numbering,
  // the end-of-paragraph mark, and the marks for text typed on an empty line
  lvl: { default: null }, css: { default: null }, bullet: { default: null }, auto: { default: null }, end: { default: null }, typed: { default: null },
};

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
            return same(dom) ? a : { align: a.align || null, ind: a.ind || null, spacing: a.spacing || null };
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
        return ['p', { class: `ps-${(a.style || '').replace(/[^\w-]/g, '_') || 'default'}`, style: paraStyle(a) || null }, 0];
      },
    },
    table: {
      content: 'table_row+',
      tableRole: 'table',
      isolating: true,
      group: 'block',
      attrs: { tblpr: { default: '' }, grid: { default: [] } },
      parseDOM: [{ tag: 'table', getAttrs: (dom) => (same(dom) ? json(dom.getAttribute('data-t'), {}) : {}) }],
      toDOM(node) { return ['table', { class: `tbl ${bordered(node.attrs.tblpr) ? 'tbl-b' : 'tbl-n'}` }, ['tbody', 0]]; },
    },
    table_row: {
      content: 'table_cell+',
      tableRole: 'row',
      attrs: { trpr: { default: '' } },
      parseDOM: [{ tag: 'tr', getAttrs: (dom) => (same(dom) ? json(dom.getAttribute('data-t'), {}) : {}) }],
      toDOM() { return ['tr', 0]; },
    },
    table_cell: {
      content: 'block+',
      tableRole: 'cell',
      isolating: true,
      attrs: { tcpr: { default: '' }, colspan: { default: 1 }, rowspan: { default: 1 }, colwidth: { default: null }, vmerge: { default: null }, w: { default: null } },
      parseDOM: ['td', 'th'].map((tag) => ({
        tag,
        getAttrs: (dom) => ({ ...(same(dom) ? json(dom.getAttribute('data-t'), {}) : {}), colspan: Number(dom.getAttribute('colspan') || 1) }),
      })),
      toDOM(node) {
        const a = node.attrs;
        return ['td', { colspan: a.colspan > 1 ? a.colspan : null, class: a.vmerge === 'continue' ? 'vcont' : null, style: a.w ? `width:${a.w / 20}pt` : null }, 0];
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
      toDOM() { return ['span', { class: 'tab' }, ' ']; },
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
    raw: {
      inline: true, group: 'inline', atom: true,
      attrs: { xml: {}, label: { default: '' }, kind: { default: 'other' } },
      parseDOM: [
        { tag: 'span.raw', getAttrs: (dom) => (same(dom) ? json(dom.getAttribute('data-t'), false) : false) },
        { tag: 'span.raw', ignore: true },
      ],
      toDOM(node) {
        return ['span', { class: 'raw', 'data-kind': node.attrs.kind, title: t('rawTip'), contenteditable: 'false' }, node.attrs.label || ''];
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
      toDOM: (m) => ['span', { style: `font-family:${fontFamily(m.attrs.map)}` }],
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
    // Run formatting the editor does not model; kept so saving never drops it.
    rprx: {
      attrs: { xml: { default: '' } },
      parseDOM: [{ tag: 'span[data-rprx]', getAttrs: (dom) => (same(dom) ? { xml: dom.getAttribute('data-rprx') } : false) }],
      toDOM: (m) => ['span', { class: /w:rStyle w:val="Hyperlink"/.test(m.attrs.xml) ? 'link' : m.attrs.xml.includes('<a:hlinkClick') ? 'hlink' : null }],
    },
  },
});

// Does a table show its borders? (A table with no style and no borders gets
// light guide lines on screen only, as in Word.)
function bordered(tblpr) {
  if (!tblpr) return true;
  const b = tblpr.match(/<w:tblBorders>([\s\S]*?)<\/w:tblBorders>/);
  if (b) return [...b[1].matchAll(/w:val="([^"]+)"/g)].some((m) => !/^(nil|none)$/.test(m[1]));
  const st = tblpr.match(/<w:tblStyle w:val="([^"]*)"/);
  return !!st && !/^(TableNormal|NormalTable|PlainTable[2-5]?|TableGridLight)$/i.test(st[1]);
}

// What copying puts on the clipboard: the same HTML plus the Word details,
// so that pasting inside the document keeps headings, lists and pictures.
function withData(spec, extra) {
  const [tag, attrs, ...rest] = spec;
  if (attrs && typeof attrs === 'object' && !Array.isArray(attrs) && !attrs.nodeType) return [tag, { ...attrs, ...extra }, ...rest];
  return [tag, extra, attrs, ...rest].filter((x) => x !== undefined);
}
const doc = () => ({ 'data-doc': session.id });
const base = DOMSerializer.fromSchema(schema);
export const clipboardSerializer = new DOMSerializer(
  {
    ...base.nodes,
    paragraph: (n) => withData(schema.nodes.paragraph.spec.toDOM(n), { 'data-p': JSON.stringify(n.attrs), ...doc() }),
    table: (n) => withData(schema.nodes.table.spec.toDOM(n), { 'data-t': JSON.stringify(n.attrs), ...doc() }),
    table_row: (n) => withData(schema.nodes.table_row.spec.toDOM(n), { 'data-t': JSON.stringify(n.attrs), ...doc() }),
    table_cell: (n) => withData(schema.nodes.table_cell.spec.toDOM(n), { 'data-t': JSON.stringify(n.attrs), ...doc() }),
    image: (n) => withData(schema.nodes.image.spec.toDOM(n), { 'data-t': JSON.stringify({ ...n.attrs, src: null }), ...doc() }),
    raw: (n) => withData(schema.nodes.raw.spec.toDOM(n), { 'data-t': JSON.stringify(n.attrs), ...doc() }),
    raw_block: (n) => withData(schema.nodes.raw_block.spec.toDOM(n), { 'data-t': JSON.stringify(n.attrs), ...doc() }),
  },
  {
    ...base.marks,
    color: (m) => withData(schema.marks.color.spec.toDOM(m), { 'data-c': JSON.stringify(m.attrs.map) }),
    highlight: (m) => withData(schema.marks.highlight.spec.toDOM(m), { 'data-hl': m.attrs.val }),
    size: (m) => ['span', { style: `font-size:${Number(m.attrs.pt) || 11}pt` }],
    font: (m) => withData(schema.marks.font.spec.toDOM(m), { 'data-f': JSON.stringify(m.attrs.map) }),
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
