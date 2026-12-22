// Editing commands used by the toolbar and the keyboard.
import { TextSelection } from 'prosemirror-state';
import { schema } from './schema.js';
import { lists, listOf, kindOf } from './lists.js';

export const SIZES = [8, 9, 10, 10.5, 11, 12, 14, 16, 18, 20, 22, 24, 26, 28, 36, 48, 72];
export const CN_SIZES = [
  ['初号', 42], ['小初', 36], ['一号', 26], ['小一', 24], ['二号', 22], ['小二', 18], ['三号', 16],
  ['小三', 15], ['四号', 14], ['小四', 12], ['五号', 10.5], ['小五', 9], ['六号', 7.5],
];

// Style info for working out what text looks like when no mark says otherwise.
export const styleInfo = { props: {}, defaults: {}, defaultId: '' };

function propsOf(styleId) {
  return styleInfo.props[styleId || styleInfo.defaultId] || {};
}

// The paragraphs touched by the selection, with their positions.
export function selectedParagraphs(state) {
  const out = [];
  const { from, to } = state.selection;
  state.doc.nodesBetween(from, to, (node, pos) => {
    if (node.type === schema.nodes.paragraph) { out.push({ node, pos }); return false; }
    return true;
  });
  if (!out.length) {
    const $f = state.selection.$from;
    for (let d = $f.depth; d > 0; d--) {
      if ($f.node(d).type === schema.nodes.paragraph) { out.push({ node: $f.node(d), pos: $f.before(d) }); break; }
    }
  }
  return out;
}

export function setParaAttrs(fn) {
  return (state, dispatch) => {
    const paras = selectedParagraphs(state);
    if (!paras.length) return false;
    if (dispatch) {
      const tr = state.tr;
      for (const { node, pos } of paras) {
        const next = fn(node.attrs, node);
        if (next) tr.setNodeMarkup(pos, null, { ...node.attrs, ...next });
      }
      dispatch(tr.scrollIntoView());
    }
    return true;
  };
}

export const setAlign = (align) => setParaAttrs(() => ({ align }));
export const setStyle = (style) => setParaAttrs(() => ({ style: style || null }));
export const setLineSpacing = (x) => setParaAttrs((a) => ({ spacing: { ...(a.spacing || {}), 'w:line': String(Math.round(240 * x)), 'w:lineRule': 'auto' } }));
export const toggleFirstLine = () => (state, dispatch) => {
  const paras = selectedParagraphs(state);
  const has = paras.length && paras.every(({ node }) => node.attrs.ind && (node.attrs.ind['w:firstLineChars'] || node.attrs.ind['w:firstLine']));
  return setParaAttrs((a) => {
    const ind = { ...(a.ind || {}) };
    delete ind['w:firstLine']; delete ind['w:firstLineChars']; delete ind['w:hanging']; delete ind['w:hangingChars'];
    if (!has) { ind['w:firstLineChars'] = '200'; ind['w:firstLine'] = '420'; }
    return { ind: Object.keys(ind).length ? ind : null };
  })(state, dispatch);
};

export function toggleList(kind) {
  return (state, dispatch) => {
    const paras = selectedParagraphs(state);
    if (!paras.length) return false;
    const inKind = (a) => { const l = listOf(a); return l && kindOf(l.id) === kind; };
    if (paras.every(({ node }) => inKind(node.attrs))) {
      return setParaAttrs((a) => ({ num: lists.styleNum[a.style] ? { id: '0', lvl: 0 } : null }))(state, dispatch);
    }
    // join the list just above; otherwise a numbered list starts again at 1
    const first = paras[0].pos;
    const $p = state.doc.resolve(first);
    const before = $p.index() > 0 ? $p.parent.child($p.index() - 1) : null;
    let id;
    if (before && before.type === schema.nodes.paragraph && inKind(before.attrs)) id = listOf(before.attrs).id;
    else if (kind === 'bullet' || !used(state.doc, lists.ids.decimal)) id = lists.ids[kind];
    else if (dispatch) id = lists.newList(kind);
    else id = lists.ids[kind];
    return setParaAttrs((a) => ({ num: { id, lvl: inKind(a) ? listOf(a).lvl || 0 : 0 } }))(state, dispatch);
  };
}

function used(doc, id) {
  let found = false;
  doc.descendants((n) => {
    if (found) return false;
    if (n.type === schema.nodes.paragraph) { if (listOf(n.attrs)?.id === id) found = true; return false; }
    return true;
  });
  return found;
}

export function indent(delta) {
  return setParaAttrs((a) => {
    const l = listOf(a);
    if (l) return { num: { id: l.id, lvl: Math.min(8, Math.max(0, (l.lvl || 0) + delta)) } };
    const ind = { ...(a.ind || {}) };
    const left = Math.max(0, Number(ind['w:left'] ?? ind['w:start'] ?? 0) + delta * 420);
    delete ind['w:start'];
    delete ind['w:leftChars'];
    if (left) ind['w:left'] = String(left); else delete ind['w:left'];
    return { ind: Object.keys(ind).length ? ind : null };
  });
}

// ---- marks

function marksAt(state) {
  return state.storedMarks || state.selection.$from.marks();
}

export function currentMark(state, type) {
  const t = schema.marks[type];
  const { from, to, empty } = state.selection;
  if (empty) return t.isInSet(state.storedMarks || state.selection.$from.marks()) || null;
  let found = null;
  state.doc.nodesBetween(from, to, (node) => {
    if (!found && node.isText) found = t.isInSet(node.marks) || false;
    return found === null;
  });
  return found || null;
}

function paraAt(state) {
  const $f = state.selection.$from;
  for (let d = $f.depth; d > 0; d--) if ($f.node(d).type === schema.nodes.paragraph) return $f.node(d);
  return null;
}

// Is the selection bold (etc.) once paragraph styles are taken into account?
// Bold or italic from the paragraph's style (Word) or its master look (slides).
function styleFlag(p, type) {
  if (p?.attrs.css != null) {
    return type === 'bold' ? /font-weight:7/.test(p.attrs.css) : type === 'italic' ? /font-style:italic/.test(p.attrs.css) : false;
  }
  const props = propsOf(p?.attrs.style);
  if (type === 'bold') return !!(props.bold ?? styleInfo.defaults.bold);
  if (type === 'italic') return !!(props.italic ?? styleInfo.defaults.italic);
  return false;
}

export function isOn(state, type) {
  const m = currentMark(state, type);
  if (m) return m.attrs.on !== false;
  return styleFlag(paraAt(state), type);
}

export function setMark(type, attrs) {
  return (state, dispatch) => {
    const t = schema.marks[type];
    const { from, to, empty } = state.selection;
    if (!dispatch) return true;
    if (empty) {
      const marks = t.removeFromSet(state.storedMarks || state.selection.$from.marks());
      dispatch(state.tr.setStoredMarks(attrs === null ? marks : t.create(attrs).addToSet(marks)));
      return true;
    }
    const tr = state.tr.removeMark(from, to, t);
    if (attrs !== null) tr.addMark(from, to, t.create(attrs));
    dispatch(tr.scrollIntoView());
    return true;
  };
}

export function toggleOnOff(type) {
  return (state, dispatch) => {
    const now = isOn(state, type);
    const styleOn = styleFlag(paraAt(state), type);
    // back to what the style gives: drop the mark; otherwise say it explicitly
    return setMark(type, !now === styleOn ? null : { on: !now })(state, dispatch);
  };
}

export function toggleSimple(type, attrs = {}) {
  return (state, dispatch) => setMark(type, currentMark(state, type) ? null : attrs)(state, dispatch);
}

export function toggleUnderline() {
  return (state, dispatch) => {
    const m = currentMark(state, 'underline');
    const on = m && m.attrs.val !== 'none';
    return setMark('underline', on ? null : { val: 'single' })(state, dispatch);
  };
}

const CJK_FONTS = /^(SimSun|NSimSun|SimHei|KaiTi|FangSong|Microsoft YaHei|Microsoft JhengHei|DengXian|PMingLiU|MingLiU|MS Gothic|MS Mincho|Yu Gothic|Yu Mincho|Meiryo|Malgun Gothic|Source Han|Noto (Sans|Serif) (CJK|SC|TC|JP|KR))/i;
export const isCjkFont = (name) => /[^\x00-\x7f]/.test(name) || CJK_FONTS.test(name);

// A Chinese font applies to all text; a Latin font leaves the Chinese font as it was, as in Word.
export function setFont(name) {
  return (state, dispatch) => {
    if (!name) return setMark('font', null)(state, dispatch);
    const cur = currentMark(state, 'font')?.attrs.map || {};
    const map = isCjkFont(name)
      ? { 'w:ascii': name, 'w:hAnsi': name, 'w:eastAsia': name, 'w:cs': name }
      : { ...cur, 'w:ascii': name, 'w:hAnsi': name, 'w:cs': name };
    for (const k of ['w:asciiTheme', 'w:hAnsiTheme', 'w:cstheme']) delete map[k];
    if (isCjkFont(name)) delete map['w:eastAsiaTheme'];
    return setMark('font', { map })(state, dispatch);
  };
}
export const setSize = (pt) => setMark('size', pt ? { pt } : null);
export function setColor(hex) {
  return setMark('color', hex ? { map: { 'w:val': hex.replace('#', '').toUpperCase() } } : null);
}
export const setHighlight = (val) => setMark('highlight', val ? { val } : null);

export function currentSize(state) {
  const m = currentMark(state, 'size');
  if (m) return m.attrs.pt;
  const p = paraAt(state);
  const css = p?.attrs.css && /font-size:([\d.]+)pt/.exec(p.attrs.css);
  if (css) return Number(css[1]);
  return propsOf(p?.attrs.style).pt ?? styleInfo.defaults.pt ?? 11;
}

export function stepSize(dir) {
  return (state, dispatch) => {
    const cur = currentSize(state);
    const next = dir > 0 ? SIZES.find((s) => s > cur) ?? cur + 4 : [...SIZES].reverse().find((s) => s < cur) ?? Math.max(1, cur - 1);
    return setSize(next)(state, dispatch);
  };
}

export function clearFormatting() {
  return (state, dispatch) => {
    const { from, to } = state.selection;
    if (dispatch) {
      const tr = state.tr;
      for (const n of ['bold', 'italic', 'underline', 'strike', 'color', 'highlight', 'size', 'font', 'sup', 'sub']) {
        tr.removeMark(from, to, schema.marks[n]);
      }
      tr.setStoredMarks([]);
      dispatch(tr);
    }
    return true;
  };
}

// ---- inserting

export function insertNode(node) {
  return (state, dispatch) => {
    if (dispatch) dispatch(state.tr.replaceSelectionWith(node).scrollIntoView());
    return true;
  };
}

export function insertPageBreak() {
  return (state, dispatch) => {
    if (!dispatch) return true;
    const tr = state.tr.replaceSelectionWith(schema.nodes.page_break.create());
    const pos = tr.selection.from;
    tr.split(pos);
    tr.setSelection(TextSelection.create(tr.doc, pos + 2));
    dispatch(tr.scrollIntoView());
    return true;
  };
}

export function insertTable(rows, cols, widthTwips) {
  return (state, dispatch) => {
    const { table, table_row, table_cell, paragraph } = schema.nodes;
    const grid = Array(cols).fill(Math.floor(widthTwips / cols));
    const rowNodes = [];
    for (let r = 0; r < rows; r++) {
      const cells = [];
      for (let c = 0; c < cols; c++) cells.push(table_cell.create({ w: grid[c] }, paragraph.create()));
      rowNodes.push(table_row.create(null, cells));
    }
    const t = table.create({ grid }, rowNodes);
    if (!dispatch) return true;
    const tr = state.tr;
    const { $from } = state.selection;
    const para = $from.parent;
    if (para.type === paragraph && !para.content.size && state.selection.empty) {
      // an empty line becomes the table, as in Word (a line stays after it)
      tr.insert($from.before(), t);
    } else {
      tr.replaceSelectionWith(t);
    }
    let at = null;
    tr.doc.descendants((n, pos) => {
      if (at != null) return false;
      if (n === t) { at = pos; return false; }
      return true;
    });
    if (at == null) { dispatch(tr); return true; }
    // there must be somewhere to type after the table
    const after = tr.doc.resolve(at + t.nodeSize);
    if (!after.nodeAfter) tr.insert(at + t.nodeSize, paragraph.create());
    tr.setSelection(TextSelection.create(tr.doc, at + 4));
    dispatch(tr.scrollIntoView());
    return true;
  };
}

export function setLink(href, text) {
  return (state, dispatch) => {
    if (!dispatch) return true;
    const { from, to, empty } = state.selection;
    const mark = schema.marks.link.create({ href });
    let tr = state.tr;
    if (empty) {
      tr = tr.insert(from, schema.text(text || href, [mark, ...marksAt(state).filter((m) => m.type !== schema.marks.link)]));
    } else {
      tr = tr.removeMark(from, to, schema.marks.link).addMark(from, to, mark);
    }
    dispatch(tr.scrollIntoView());
    return true;
  };
}

// Enter on an empty list item ends the list; Backspace at its start removes the bullet.
export function exitEmptyListItem(state, dispatch) {
  const { $from, empty } = state.selection;
  if (!empty) return false;
  const p = $from.parent;
  if (p.type !== schema.nodes.paragraph || p.content.size || !listOf(p.attrs)) return false;
  return setParaAttrs((a) => ({ num: lists.styleNum[a.style] ? { id: '0', lvl: 0 } : null }))(state, dispatch);
}
export function backspaceListStart(state, dispatch) {
  const { $from, empty } = state.selection;
  if (!empty || $from.parentOffset !== 0) return false;
  const p = $from.parent;
  if (p.type !== schema.nodes.paragraph || !listOf(p.attrs)) return false;
  return setParaAttrs((a) => ({ num: lists.styleNum[a.style] ? { id: '0', lvl: 0 } : null }))(state, dispatch);
}
