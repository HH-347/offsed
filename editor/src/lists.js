// Numbered and bulleted lists: Word stores a list id and level on each
// paragraph (or on its style); the numbers themselves are drawn here.
import { Plugin, PluginKey } from 'prosemirror-state';
import { Decoration, DecorationSet } from 'prosemirror-view';

export const lists = {
  numbering: {}, styleNum: {}, ids: { bullet: '', decimal: '' },
  // makes a list that starts again at 1 (set by the app; needs the open file)
  newList: (kind) => lists.ids[kind],
};

// 'bullet' or 'decimal' (any numbered list) for a list id.
export function kindOf(id) {
  return lists.numbering[id]?.levels?.[0]?.fmt === 'bullet' ? 'bullet' : 'decimal';
}

const ROMAN = [[1000, 'm'], [900, 'cm'], [500, 'd'], [400, 'cd'], [100, 'c'], [90, 'xc'], [50, 'l'], [40, 'xl'], [10, 'x'], [9, 'ix'], [5, 'v'], [4, 'iv'], [1, 'i']];
const CN = '〇一二三四五六七八九';
function roman(n) { let s = ''; for (const [v, r] of ROMAN) while (n >= v) { s += r; n -= v; } return s; }
function letters(n) { let s = ''; while (n > 0) { n -= 1; s = String.fromCharCode(97 + (n % 26)) + s; n = Math.floor(n / 26); } return s; }
function chinese(n) {
  if (n <= 10) return n === 10 ? '十' : CN[n];
  if (n < 20) return '十' + CN[n % 10];
  if (n < 100) return CN[Math.floor(n / 10)] + '十' + (n % 10 ? CN[n % 10] : '');
  return String(n);
}
export function format(n, fmt) {
  switch (fmt) {
    case 'lowerLetter': return letters(n);
    case 'upperLetter': return letters(n).toUpperCase();
    case 'lowerRoman': return roman(n);
    case 'upperRoman': return roman(n).toUpperCase();
    case 'chineseCounting': case 'chineseCountingThousand': case 'chineseLegalSimplified': case 'ideographDigital': return chinese(n);
    case 'ideographTraditional': return '甲乙丙丁戊己庚辛壬癸'[(n - 1) % 10];
    case 'decimalEnclosedCircle': case 'decimalEnclosedCircleChinese': return n <= 20 ? String.fromCharCode(0x2460 + n - 1) : String(n);
    case 'decimalZero': return String(n).padStart(2, '0');
    case 'numberInDash': return `- ${n} -`;
    case 'none': return '';
    default: return String(n);
  }
}

// The list a paragraph belongs to: its own numbering, or its style's.
export function listOf(attrs) {
  const own = attrs.num;
  if (own) return own.id === '0' ? null : own;
  return lists.styleNum[attrs.style] || null;
}

function compute(doc) {
  const decos = [];
  const counters = {};
  doc.descendants((node, pos) => {
    if (node.type.name !== 'paragraph') return true;
    const num = listOf(node.attrs);
    if (!num) return false;
    const def = lists.numbering[num.id];
    const levels = def ? def.levels : null;
    if (!levels || !levels.length) return false;
    const lvl = Math.min(Math.max(num.lvl || 0, 0), levels.length - 1);
    const c = (counters[num.id] ||= []);
    c[lvl] = c[lvl] == null ? (levels[lvl].start ?? 1) : c[lvl] + 1;
    for (let i = lvl + 1; i < 9; i++) c[i] = null;
    const L = levels[lvl];
    let text = L.fmt === 'bullet' ? (L.text || '•') : (L.text || `%${lvl + 1}.`).replace(/%(\d)/g, (_, d) => {
      const i = Number(d) - 1;
      const v = c[i] ?? levels[i]?.start ?? 1;
      return format(v, levels[i]?.fmt || 'decimal');
    });
    if (!text) return false;
    const hanging = (L.hanging || 360) / 20;
    decos.push(Decoration.widget(pos + 1, () => {
      const s = document.createElement('span');
      s.className = 'marker';
      s.textContent = text;
      s.style.minWidth = `${hanging}pt`;
      return s;
    }, { side: -1, key: `m${pos}-${text}`, ignoreSelection: true }));
    const ind = node.attrs.ind;
    if (!ind || (ind['w:left'] == null && ind['w:start'] == null)) {
      decos.push(Decoration.node(pos, pos + node.nodeSize, { style: `margin-left:${(L.left || 0) / 20}pt;text-indent:-${hanging}pt` }));
    }
    return false;
  });
  return DecorationSet.create(doc, decos);
}

export const listKey = new PluginKey('lists');
export const listPlugin = new Plugin({
  key: listKey,
  state: {
    init: (_, state) => compute(state.doc),
    apply: (tr, old) => (tr.docChanged || tr.getMeta(listKey) ? compute(tr.doc) : old),
  },
  props: { decorations: (state) => listKey.getState(state) },
  // Pasted lists arrive with placeholder ids; give them the document's own list ids.
  appendTransaction(trs, _old, state) {
    if (!trs.some((t) => t.docChanged)) return null;
    let tr = null;
    state.doc.descendants((node, pos) => {
      if (node.type.name === 'paragraph' && node.attrs.num && String(node.attrs.num.id).startsWith('__')) {
        const id = node.attrs.num.id === '__decimal' ? lists.ids.decimal : lists.ids.bullet;
        tr = (tr || state.tr).setNodeMarkup(pos, null, { ...node.attrs, num: { ...node.attrs.num, id } });
      }
      return node.type.name !== 'paragraph';
    });
    return tr;
  },
});
