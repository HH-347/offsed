// Find and replace inside the document.
import { Plugin, PluginKey, TextSelection } from 'prosemirror-state';
import { closeHistory } from 'prosemirror-history';
import { Decoration, DecorationSet } from 'prosemirror-view';

export const findKey = new PluginKey('find');

function escapeRe(s) { return s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'); }

// All matches as {from, to}, searching each paragraph's text.
export function findAll(doc, query, caseSensitive) {
  if (!query) return [];
  const re = new RegExp(escapeRe(query), caseSensitive ? 'g' : 'gi');
  const out = [];
  doc.descendants((node, pos) => {
    if (!node.isTextblock) return true;
    // map text offsets back to document positions (atoms count as one position)
    let text = '';
    const map = [];
    node.forEach((child, offset) => {
      if (child.isText) {
        for (let i = 0; i < child.text.length; i++) map.push(pos + 1 + offset + i);
        text += child.text;
      } else {
        map.push(-1);
        text += '￼';
      }
    });
    for (const m of text.matchAll(re)) {
      if (!m[0]) continue;
      const a = map[m.index];
      const b = map[m.index + m[0].length - 1];
      if (a >= 0 && b >= 0) out.push({ from: a, to: b + 1 });
    }
    return false;
  });
  return out;
}

export const findPlugin = new Plugin({
  key: findKey,
  state: {
    init: () => ({ query: '', cs: false, matches: [], current: -1 }),
    apply(tr, s) {
      const meta = tr.getMeta(findKey);
      let next = meta ? { ...s, ...meta } : s;
      if (meta || (tr.docChanged && next.query)) {
        next = { ...next, matches: findAll(tr.doc, next.query, next.cs) };
        if (next.current >= next.matches.length) next.current = next.matches.length - 1;
      }
      return next;
    },
  },
  props: {
    decorations(state) {
      const s = findKey.getState(state);
      if (!s.query || !s.matches.length) return null;
      return DecorationSet.create(state.doc, s.matches.map((m, i) => Decoration.inline(m.from, m.to, { class: i === s.current ? 'find-hit current' : 'find-hit' })));
    },
  },
});

export function setQuery(view, query, cs) {
  view.dispatch(view.state.tr.setMeta(findKey, { query, cs, current: -1 }));
  return findKey.getState(view.state).matches.length;
}

export function findNext(view, dir = 1) {
  const s = findKey.getState(view.state);
  if (!s.matches.length) return 0;
  const head = view.state.selection.from;
  let i;
  if (dir > 0) {
    i = s.matches.findIndex((m) => m.from > (s.current >= 0 ? s.matches[s.current].from : head - 1));
    if (i < 0) i = 0;
  } else {
    const cur = s.current >= 0 ? s.matches[s.current].from : head;
    i = -1;
    for (let k = s.matches.length - 1; k >= 0; k--) if (s.matches[k].from < cur) { i = k; break; }
    if (i < 0) i = s.matches.length - 1;
  }
  const m = s.matches[i];
  view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, m.from, m.to)).setMeta(findKey, { current: i }).scrollIntoView());
  return s.matches.length;
}

export function replaceCurrent(view, text) {
  const s = findKey.getState(view.state);
  if (s.current < 0 || !s.matches[s.current]) return findNext(view, 1);
  const m = s.matches[s.current];
  const tr = view.state.tr;
  if (text) tr.insertText(text, m.from, m.to); else tr.delete(m.from, m.to);
  view.dispatch(tr.setMeta(findKey, { current: s.current - 1 }));
  return findNext(view, 1);
}

export function replaceAll(view, text) {
  const s = findKey.getState(view.state);
  if (!s.matches.length) return 0;
  const tr = view.state.tr;
  for (let i = s.matches.length - 1; i >= 0; i--) {
    const m = s.matches[i];
    if (text) tr.insertText(text, m.from, m.to); else tr.delete(m.from, m.to);
  }
  view.dispatch(closeHistory(tr.setMeta(findKey, { current: -1 })));
  return s.matches.length;
}
