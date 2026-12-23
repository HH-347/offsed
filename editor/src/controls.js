// Filling in forms: a click on a field ticks it, or opens a small box to choose or type.
import { NodeSelection, Plugin, TextSelection } from 'prosemirror-state';
import { setControl } from '../../web/pkg/offsed_web.js';
import { schema } from './schema.js';
import { format as numeral } from './lists.js';
import { t, lang } from './i18n.js';

function h(tag, props = {}, ...kids) {
  const el = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (v == null || v === false) continue;
    if (k === 'class') el.className = v; else if (k.startsWith('on')) el.addEventListener(k.slice(2), v); else el.setAttribute(k, v === true ? '' : v);
  }
  el.append(...kids.flat().filter(Boolean));
  return el;
}

// A day written the way the form wants it ("yyyy'年'M'月'd'日'", "d MMMM yyyy", ...).
export function writeDay(iso, pattern, language) {
  const d = new Date(`${iso}T00:00:00`);
  if (Number.isNaN(d.getTime())) return '';
  let locale = language || (lang === 'zh' ? 'zh-CN' : navigator.language);
  try { Intl.getCanonicalLocales(locale); } catch { locale = 'en-GB'; }
  if (!pattern) return new Intl.DateTimeFormat(locale).format(d);
  const word = (o) => new Intl.DateTimeFormat(locale, o).format(d);
  const [y, m, day] = [d.getFullYear(), d.getMonth() + 1, d.getDate()];
  const cn = (n) => numeral(n, 'chineseCounting');
  const say = {
    yyyy: y, yy: String(y).slice(2), MMMM: word({ month: 'long' }), MMM: word({ month: 'short' }), MM: String(m).padStart(2, '0'), M: m,
    dddd: word({ weekday: 'long' }), ddd: word({ weekday: 'short' }), dd: String(day).padStart(2, '0'), d: day,
    EEEE: [...String(y)].map((c) => '〇一二三四五六七八九'[c]).join(''), O: cn(m), A: cn(day),
  };
  return pattern.replace(/'([^']*)'|"([^"]*)"|yyyy|yy|M{1,4}|d{1,4}|E{4}|O|A/g, (x, a, b) => a ?? b ?? say[x] ?? x);
}

// Puts something in the control at `pos`.
function fill(view, pos, value) {
  const old = view.state.doc.nodeAt(pos);
  if (old?.type !== schema.nodes.control) return;
  const made = schema.nodeFromJSON(JSON.parse(setControl(old.attrs.xml, JSON.stringify(value))));
  const around = old.marks.filter((m) => m.type === schema.marks.link || m.type === schema.marks.change);
  const node = made.type.create({ ...made.attrs, up: old.attrs.up }, null, around.reduce((l, m) => m.addToSet(l), made.marks));
  if (node.eq(old)) return;
  view.dispatch(view.state.tr.replaceWith(pos, pos + 1, node));
}

let open = null;
export function closeControl(save = true) {
  if (!open) return;
  const { box, done } = open;
  open = null;
  if (save) done();
  box.remove();
}

// The next thing to fill in after `pos` (or before it).
function next(view, pos, step) {
  const all = [];
  view.state.doc.descendants((n, p) => { if (n.type === schema.nodes.control && !n.attrs.info?.locked) all.push(p); });
  const i = all.indexOf(pos);
  return i < 0 ? undefined : all[i + step];
}

// A click on, or Enter in front of, the control at `pos`.
export function openControl(view, pos) {
  closeControl();
  const node = view.state.doc.nodeAt(pos);
  const el = view.nodeDOM(pos);
  if (node?.type !== schema.nodes.control || !el) return false;
  const { kind, label, empty, info } = node.attrs;
  if (info.locked) return true;
  if (kind === 'check') { fill(view, pos, { on: !info.on }); return true; }

  const was = empty ? '' : label;
  const box = h('div', { class: 'popup fill', role: 'dialog', 'aria-label': info.title || t('fillIn') });
  let done = () => {};
  const choose = (value) => { closeControl(false); fill(view, pos, value); view.focus(); };
  const input = (attrs, tag = 'input') => {
    const f = h(tag, { class: 'field', maxlength: info.max, 'aria-label': info.title || t('fillIn'), ...attrs });
    if (tag === 'textarea') f.value = attrs.value;
    return f;
  };
  if (info.title) box.append(h('div', { class: 'fill-title' }, info.title));
  if (kind === 'list' && !info.free) {
    box.append(h('div', { class: 'menu' }, info.options.map((o) => h('button', { class: `menu-item${o === was ? ' on' : ''}`, type: 'button', onclick: () => choose({ text: o }) }, o))));
  } else if (kind === 'date') {
    const f = input({ type: 'date', value: info.date || '' });
    done = () => { if (f.value && f.value !== info.date) fill(view, pos, { date: f.value, text: writeDay(f.value, info.format, info.lang) }); };
    box.append(f);
  } else {
    const f = input({ value: was, rows: 3, list: info.options ? 'fill-list' : null, type: 'text' }, info.lines ? 'textarea' : 'input');
    if (info.options) box.append(h('datalist', { id: 'fill-list' }, info.options.map((o) => h('option', { value: o }))));
    done = () => { if (f.value !== was) fill(view, pos, { text: f.value }); };
    box.append(f);
  }
  document.body.append(box);
  const r = el.getBoundingClientRect();
  box.style.left = `${Math.max(6, Math.min(r.left, window.innerWidth - box.offsetWidth - 6))}px`;
  box.style.top = `${r.bottom + 4 + box.offsetHeight > window.innerHeight ? Math.max(6, r.top - box.offsetHeight - 4) : r.bottom + 4}px`;
  open = { box, done };
  box.addEventListener('keydown', (e) => {
    if (e.isComposing) return;
    e.stopPropagation();
    if (e.key === 'Escape') { e.preventDefault(); closeControl(false); view.focus(); }
    if (e.key === 'Enter' && e.target.tagName === 'INPUT') { e.preventDefault(); closeControl(); view.focus(); }
    if (e.key === 'Tab') {
      e.preventDefault();
      const to = next(view, pos, e.shiftKey ? -1 : 1);
      closeControl();
      view.focus();
      if (to != null) go(view, to);
    }
  });
  (box.querySelector('.menu-item.on') || box.querySelector('input, textarea, button'))?.focus();
  box.querySelector('input[type=text], textarea')?.select();
  return true;
}

function go(view, pos) {
  view.dispatch(view.state.tr.setSelection(NodeSelection.create(view.state.doc, pos)).scrollIntoView());
  if (view.state.doc.nodeAt(pos).attrs.kind !== 'check') openControl(view, pos);
}

document.addEventListener('mousedown', (e) => { if (open && !open.box.contains(e.target)) closeControl(); }, true);

const HINT = /<w:rStyle w:val="PlaceholderText"\/>/i;
export const controlsPlugin = () => new Plugin({
  props: {
    handleClickOn(view, pos, node, nodePos, event, direct) {
      return direct && event.button === 0 && node.type === schema.nodes.control && openControl(view, nodePos);
    },
    handleClick(view, pos) {
      // "Click here to enter text": all of it is taken, so that typing replaces it
      const $p = view.state.doc.resolve(pos);
      for (let d = $p.depth; d > 0; d--) {
        const n = $p.node(d);
        if (n.type === schema.nodes.sdt && n.attrs.hint && n.textContent === n.attrs.hint) {
          view.dispatch(view.state.tr.setSelection(TextSelection.between(view.state.doc.resolve($p.start(d)), view.state.doc.resolve($p.end(d)))));
          return true;
        }
      }
      return false;
    },
    handleKeyDown(view, e) {
      const s = view.state.selection;
      const control = s instanceof NodeSelection && s.node.type === schema.nodes.control;
      if (!control || e.ctrlKey || e.metaKey || e.altKey) return false;
      if (e.key === 'Enter' || e.key === ' ') return openControl(view, s.from);
      if (e.key === 'Tab') { const to = next(view, s.from, e.shiftKey ? -1 : 1); if (to != null) { go(view, to); return true; } }
      return false;
    },
  },
  // What is typed in place of a hint is not a hint, and not grey.
  view: () => ({
    update(view) {
      if (view.composing) return;
      let tr = null;
      view.state.doc.descendants((n, pos) => {
        if (n.isTextblock) return false;
        if (n.type === schema.nodes.sdt && n.attrs.hint != null && n.textContent !== n.attrs.hint) {
          tr ||= view.state.tr;
          tr.setNodeMarkup(pos, null, { ...n.attrs, hint: null, shell: n.attrs.shell.replace(/<w:showingPlcHdr(?:\s[^>]*)?\/>/, '') });
          n.descendants((c, p) => {
            const m = c.marks.find((x) => x.type === schema.marks.rprx && HINT.test(x.attrs.xml));
            if (!m) return;
            const [from, to] = [pos + 1 + p, pos + 1 + p + c.nodeSize];
            tr.removeMark(from, to, m);
            const rest = m.attrs.xml.replace(HINT, '');
            if (rest) tr.addMark(from, to, schema.marks.rprx.create({ xml: rest }));
          });
        }
        return true;
      });
      if (tr) view.dispatch(tr);
    },
  }),
});
