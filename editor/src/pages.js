// Pages: where the text of a Word document goes over to the next one, the sheets of
// paper it lies on with their headers and footers, and printing them.
//
// The text stays one piece. It is measured, and at every place where a page ends a
// gap is put into it that is as high as what is left of the page, the margins and
// the space between two sheets. For paper, each page gets a copy of its part.
import { Plugin, PluginKey, TextSelection } from 'prosemirror-state';
import { Decoration, DecorationSet } from 'prosemirror-view';
import { draw, setTabs, setTabsLater } from './lines.js';
import { format } from './lists.js';
import { printNodes } from './print.js';

const PX = 96 / 1440; // of a twip
const BETWEEN = 16; // from one sheet to the next, on the screen
const LINE = 15; // the line above footnotes, with its space

export const pagesKey = new PluginKey('pages');
// Holds the gaps. The pager works out where they go after every change.
export const pagesPlugin = new Plugin({
  key: pagesKey,
  state: {
    init: () => DecorationSet.empty,
    apply: (tr, old) => tr.getMeta(pagesKey) || (tr.docChanged ? old.map(tr.mapping, tr.doc) : old),
  },
  props: {
    decorations: (state) => pagesKey.getState(state),
    handleKeyDown(view, e) {
      const way = { ArrowUp: -1, ArrowDown: 1 }[e.key];
      return !!way && !e.ctrlKey && !e.metaKey && !e.altKey && !view.composing && overGap(view, way, e.shiftKey);
    },
  },
});

// Up or down a line from one page to another within a paragraph. (Browsers lose their
// way at the gap, and end up at the end of the document.)
function overGap(view, way, select) {
  const { selection: s, doc } = view.state;
  if (!(s instanceof TextSelection)) return false;
  const p = view.domAtPos(s.$head.start()).node;
  const gaps = (p.nodeType === 1 ? p : p.parentElement).closest('p')?.querySelectorAll('.g-line');
  if (!gaps?.length) return false;
  const high = Number.parseFloat(getComputedStyle(gaps[0].closest('p')).lineHeight) || 20;
  const scale = gaps[0].getBoundingClientRect().height / gaps[0].offsetHeight || 1;
  // where a line ends for want of room, one place is at its end and at the next one's start
  for (const side of [1, -1]) {
    const c = view.coordsAtPos(s.head, side);
    for (const g of gaps) {
      const r = g.getBoundingClientRect();
      const far = way > 0 ? r.top - c.bottom : c.top - r.bottom;
      if (Math.abs(far) > (high * scale) * 0.7) continue;
      const to = view.posAtCoords({ left: c.left, top: way > 0 ? r.bottom + (high * scale) / 2 : r.top - (high * scale) / 2 });
      if (!to) return false;
      const head = doc.resolve(to.pos);
      view.dispatch(view.state.tr.setSelection(select ? TextSelection.between(s.$anchor, head) : TextSelection.near(head)).scrollIntoView());
      return true;
    }
  }
  return false;
}

function h(tag, cls, ...kids) {
  const el = document.createElement(tag);
  if (cls) el.className = cls;
  el.append(...kids);
  return el;
}

// ---------------------------------------------------------------- measuring

const range = document.createRange();
const isGap = (el) => el.classList.contains('gap');

// The pieces of a paragraph in their order: texts, and elements that are one piece.
function leaves(el, out = []) {
  for (const n of el.childNodes) {
    if (n.nodeType === 3) { if (n.data) out.push(n); } else if (n.nodeType === 1 && !isGap(n) && !n.classList.contains('marker')) {
      if (n.matches('.pic, img, .raw, .control, .tab, .page-break, br')) out.push(n); else leaves(n, out);
    }
  }
  return out;
}

function rectsOf(leaf) {
  if (leaf.nodeType !== 3) return [leaf.getBoundingClientRect()];
  range.selectNodeContents(leaf);
  return range.getClientRects();
}

// What a paragraph has around its lines: space, and lines around it.
function edges(p) {
  const s = getComputedStyle(p);
  const n = (k) => Number.parseFloat(s[k]) || 0;
  return [n('paddingTop') + n('borderTopWidth'), n('paddingBottom') + n('borderBottomWidth')];
}

// The lines of a paragraph: where each begins and ends, without a space between them.
function linesOf(p, at) {
  const box = p.getBoundingClientRect();
  const [above, below] = edges(p);
  const [top, bottom] = [at(box.top) + above, at(box.bottom) - below];
  const rects = [];
  for (const l of leaves(p)) {
    if (l.nodeType === 1 && l.matches('.page-break, br')) continue;
    for (const r of rectsOf(l)) if (r.height) rects.push([at(r.top), at(r.bottom)]);
  }
  rects.sort((a, b) => a[0] - b[0]);
  const lines = [];
  for (const [a, b] of rects) {
    const last = lines.at(-1);
    if (last && (a + b) / 2 < last.bottom) last.bottom = Math.max(last.bottom, b); else lines.push({ top: a, bottom: b });
  }
  if (!lines.length) return [{ top, bottom }];
  for (let i = 1; i < lines.length; i++) {
    const cut = (lines[i - 1].bottom + lines[i].top) / 2;
    lines[i - 1].bottom = cut;
    lines[i].top = cut;
  }
  lines[0].top = top;
  lines.at(-1).bottom = bottom;
  return lines;
}

// The place in the DOM where the line that begins at `y` starts.
function startOf(p, y, at) {
  for (const l of leaves(p)) {
    const rects = [...rectsOf(l)].filter((r) => r.height);
    if (!rects.length || at(Math.max(...rects.map((r) => (r.top + r.bottom) / 2))) < y) continue;
    if (l.nodeType === 1) return { node: l.parentNode, offset: [...l.parentNode.childNodes].indexOf(l) };
    let [a, b] = [0, l.length - 1];
    while (a < b) {
      const m = (a + b) >> 1;
      range.setStart(l, m);
      range.setEnd(l, m + 1);
      const r = range.getBoundingClientRect();
      if (r.height && at((r.top + r.bottom) / 2) < y) a = m + 1; else b = m;
    }
    return { node: l, offset: a };
  }
  return null;
}

// What the text is made of, from top to bottom, with what is in controls.
function flowOf(root) {
  const out = [];
  let index = -1;
  const walk = (el, top) => {
    for (const c of el.children) {
      if (isGap(c) || !c.matches('p, table, .sdt, .raw-block')) continue;
      if (top) index += 1;
      if (!c.getClientRects().length) continue; // a mark nobody sees
      if (c.matches('.sdt')) walk(c, false); else out.push({ el: c, index });
    }
  };
  walk(root, true);
  return out;
}

// Where a row can be cut at or above `y` without going through a line of any cell.
function cutRow(row, y, at) {
  const lines = [...row.cells].flatMap((c) => [...c.querySelectorAll('p')].flatMap((p) => linesOf(p, at)));
  let cut = y;
  for (let again = true; again;) {
    again = false;
    for (const l of lines) if (l.top < cut - 0.5 && l.bottom > cut + 0.5) { cut = l.top; again = true; }
  }
  // something has to be left on each side of it
  return lines.some((l) => l.bottom <= cut + 0.5) && lines.some((l) => l.top >= cut - 0.5) ? cut : null;
}

// Works out the pages. `sheet(section, first, page before)` gives the margins and the
// room of one; `sections` are { page, from, to } by number of block; `notes` are the
// footnotes, { y, high } by where their numbers stand. Every page has the part of the
// text it shows (`from` and `to`), and `brk` with the place before which its gap goes.
function paginate(root, at, sections, flowAt, sheet, notes) {
  const flow = flowOf(root);
  const sectionOf = (index) => sections.find((s) => index <= s.to) || sections.at(-1);
  const pages = [];
  let page = null;
  const open = (from, section, first, brk) => {
    page = { from, to: from, section, first, brk, head: 0, ...sheet(section, first, page) };
    pages.push(page);
  };
  // What the footnotes of the text between two heights take of a page.
  const below = (a, b) => {
    let sum = 0;
    for (const n of notes) if (n.y >= a && n.y < b) sum += n.high;
    return sum && sum + LINE;
  };
  const end = () => page.from + page.room;
  const fits = (y) => y + (notes.length ? below(page.from + page.head, y) : 0) <= end() + 0.5;
  const inside = (y) => { page.to = Math.max(page.to, y); };
  let section = sectionOf(0);
  open(0, section, true, null);

  for (let i = 0; i < flow.length; i++) {
    const { el, index } = flow[i];
    const box = el.getBoundingClientRect();
    const isText = el.tagName === 'P';
    const top = at(box.top);
    const bottom = at(box.bottom) - (isText ? edges(el)[1] : 0);
    const rules = flowAt(el, index);
    const before = { el, kind: 'block', after: flow[i - 1]?.el };

    // The space above it counts where somebody wanted a new page, but not where a page is just full.
    const withSpace = () => top - (Number.parseFloat(getComputedStyle(el).marginTop) || 0);

    const now = sectionOf(index);
    if (now !== section) {
      section = now;
      if (section.page.kind !== 'continuous' && i) open(withSpace(), section, true, before);
    } else if (rules.break && top > page.from + 0.5 && i) {
      open(withSpace(), section, false, before);
    }

    // a page break the person put in the text: what comes after it is on a new page
    if (isText) {
      if (flow[i].forced && top > page.from + 0.5) open(withSpace(), section, false, before);
      const all = leaves(el).filter((l) => l.nodeType === 3 || l.matches('.page-break') || (l.tagName !== 'BR' && l.getBoundingClientRect().width));
      all.forEach((l, k) => {
        if (l.nodeType === 3 || !l.matches('.page-break')) return;
        inside(at(l.getBoundingClientRect().top));
        if (all[k + 1]) {
          const r = rectsOf(all[k + 1])[0] || l.getBoundingClientRect();
          const y = at((r.top + r.bottom) / 2) - (Number.parseFloat(getComputedStyle(el).lineHeight) || r.height / at.scale) / 2;
          open(y, section, false, { el, kind: 'line', y });
        } else if (flow[i + 1]) flow[i + 1] = { ...flow[i + 1], forced: true }; // the next one starts the page
        else open(bottom, section, false, { el, kind: 'end' });
      });
    } else if (flow[i].forced && top > page.from + 0.5) open(top, section, false, before);

    if (fits(bottom)) { inside(bottom); continue; }

    // it does not fit: the page goes over within it, or before it
    const whole = () => {
      const start = page.brk ? flow.findIndex((f) => f.el === page.brk.el) : 0; // the first one on this page
      if (i <= start) return false;
      // what must stay with this one goes along, unless that is all there is on the page
      let j = i;
      while (j > start && flowAt(flow[j - 1].el, flow[j - 1].index).next) j -= 1;
      if (j <= start) j = i;
      const e = flow[j].el;
      const y = at(e.getBoundingClientRect().top);
      page.to = Math.min(page.to, y);
      open(y, section, false, { el: e, kind: 'block', after: flow[j - 1]?.el });
      i = j - 1; // look at it again, on the new page
      return true;
    };

    if (el.tagName === 'TABLE') {
      const rows = [...el.rows].filter((r) => !isGap(r));
      const heads = [];
      for (const r of rows) { if (r.dataset.head) heads.push(r); else break; }
      let moved = false;
      for (let k = 0; k < rows.length; k++) {
        const r = rows[k].getBoundingClientRect();
        const [a, b] = [at(r.top), at(r.bottom)];
        if (fits(b)) { inside(b); continue; }
        const again = k >= heads.length && heads.length ? heads : [];
        const high = again.reduce((n, x) => n + x.getBoundingClientRect().height, 0) / at.scale;
        const cut = rows[k].dataset.keep ? null : cutRow(rows[k], end() - (notes.length ? below(page.from + page.head, end()) : 0), at);
        if (cut != null && cut > page.from + 0.5) {
          inside(cut);
          open(cut - high, section, false, { el: rows[k], kind: 'cut', y: cut, again });
          page.head = high;
          k -= 1; // the rest of the row
        } else if (a > page.from + page.head + 0.5) {
          if (k === 0 && whole()) { moved = true; break; }
          open(a - high, section, false, { el: rows[k], kind: 'row', again });
          page.head = high;
          k -= 1;
        } else {
          // a row that no page is high enough for
          page.room = b - page.from;
          inside(b);
        }
      }
      if (moved) continue;
      inside(bottom);
      continue;
    }

    const lines = isText ? linesOf(el, at) : [];
    if (lines.length < 2 || rules.lines) {
      if (whole()) continue;
      if (lines.length < 2) { page.room = Math.max(page.room, bottom - page.from); inside(bottom); continue; }
    }
    let s = Math.max(0, lines.findIndex((l) => l.top >= page.from - 0.5)); // the first line on this page
    let moved = false;
    while (s < lines.length) {
      let n = s; // the first line that does not fit
      while (n < lines.length && fits(lines[n].bottom)) n += 1;
      if (n === lines.length) break;
      let k = n;
      if (rules.widow !== false) {
        // no line of a paragraph alone at the top or at the bottom of a page
        if (lines.length - n === 1 && n - s >= 2) k = n - 1;
        if (s === 0 && k < 2) k = 0;
      }
      if (k === 0 && whole()) { moved = true; break; }
      if (k === 0) k = n;
      if (k === s) {
        // a line that no page is high enough for
        page.room = lines[s].bottom - page.from + below(page.from, lines[s].bottom);
        inside(lines[s].bottom);
        k = s + 1;
        if (k === lines.length) break;
      }
      inside(lines[k].top);
      open(lines[k].top, section, false, { el, kind: 'line', y: lines[k].top });
      s = k;
    }
    if (moved) continue;
    inside(bottom);
  }
  return pages;
}

// The cells of a row: where they are, and the line below them as CSS.
function cellsOf(row, across) {
  const outer = getComputedStyle(row.closest('table'));
  return [...row.cells].map((c) => {
    const r = c.getBoundingClientRect();
    const s = getComputedStyle(c);
    const line = [s.borderBottom, s.borderTop, outer.borderBottom].find((b) => !/ none /.test(b) && !b.startsWith('0px'));
    return { x: across(r.left), w: across(r.right) - across(r.left), line };
  });
}

// The blocks of a text that is laid out, with those in controls: where each is, and the
// space above it that is its own.
function piecesOf(root) {
  const zero = root.getBoundingClientRect().top;
  const out = [];
  const add = (el, dx, rest) => {
    if (el.matches('.sdt')) {
      for (const c of el.children) add(c, el.style.getPropertyValue('--dx') || dx, el.style.getPropertyValue('--rest') || rest);
      return;
    }
    const r = el.getBoundingClientRect();
    if (!r.height && !el.getClientRects().length) return;
    if (dx) { el.style.setProperty('--dx', dx); el.style.setProperty('--rest', rest); }
    out.push({ el, top: r.top - zero, bottom: r.bottom - zero, above: Number.parseFloat(getComputedStyle(el).marginTop) || 0 });
  };
  for (const el of root.children) add(el, '', '');
  return out;
}

// Copies of the blocks from `a` to `z` for a page that shows the text from `from` to
// `to`, and where the first one begins. Of a table only the rows that are seen: one
// that goes over a hundred pages is not copied a hundred times.
function visible(blocks, a, z, from, to) {
  const cut = (b) => (b.el.tagName === 'TABLE' ? someRows(b, from, to) : null);
  const first = cut(blocks[a]);
  let top = first ? first.top : blocks[a].top - blocks[a].above;
  const parts = [first?.el || blocks[a].el.cloneNode(true)];
  for (let i = a + 1; i <= z; i++) parts.push(cut(blocks[i])?.el || blocks[i].el.cloneNode(true));
  // spaces depend on the paragraphs before and after
  if (blocks[a - 1]?.el.tagName === 'P' && !first) {
    parts.unshift(blocks[a - 1].el.cloneNode(true));
    top = blocks[a - 1].top - blocks[a - 1].above;
  }
  if (blocks[z + 1]?.el.tagName === 'P') parts.push(blocks[z + 1].el.cloneNode(true));
  return { top, parts };
}

function someRows(b, from, to) {
  const rows = [...b.el.rows];
  if (rows.length < 8) return null;
  if (!b.rows) {
    // where they are; and how wide the columns, which a table finds out from all its rows
    b.rows = rows.map((r) => { const q = r.getBoundingClientRect(); return [q.top, q.bottom]; });
    const box = b.el.getBoundingClientRect();
    b.rows = b.rows.map(([x, y]) => [x - box.top + b.top, y - box.top + b.top]);
    b.wide = box.width;
    const cols = [];
    for (const r of rows.slice(0, 200)) {
      let n = 0;
      for (const c of r.cells) {
        const q = c.getBoundingClientRect();
        cols[n] ??= q.left - box.left;
        n += c.colSpan;
        cols[n] ??= q.right - box.left;
      }
    }
    b.cols = cols;
  }
  let k = b.rows.findIndex((r) => r[1] > from + 0.01);
  let n = b.rows.findLastIndex((r) => r[0] < to - 0.01);
  if (k < 0 || n < k) return null;
  k = Math.max(0, k - 1); // (its line below is the one above the first one)
  n = Math.min(rows.length - 1, n + 1);
  const table = b.el.cloneNode(false);
  table.style.tableLayout = 'fixed';
  table.style.width = `${b.wide}px`;
  const group = document.createElement('colgroup');
  for (let i = 1; i < b.cols.length; i++) {
    const col = document.createElement('col');
    if (b.cols[i] != null && b.cols[i - 1] != null) col.style.width = `${b.cols[i] - b.cols[i - 1]}px`;
    group.append(col);
  }
  // rows nobody sees stand for those left out: which row is the first, an odd or the
  // last one decides how it looks
  const unseen = () => { const r = document.createElement('tr'); r.style.display = 'none'; return r; };
  const body = document.createElement('tbody');
  for (let i = k <= 3 ? k : 2 + (k % 2); i > 0; i--) body.append(unseen());
  for (let i = k; i <= n; i++) body.append(rows[i].cloneNode(true));
  if (n < rows.length - 1) body.append(unseen());
  table.append(group, body);
  return { el: table, top: b.rows[k][0] };
}

const columnsOf = (table) => Math.max(1, ...[...(table?.rows || [])].slice(0, 50).filter((r) => !isGap(r)).map((r) => [...r.cells].reduce((n, c) => n + c.colSpan, 0)));

// ---------------------------------------------------------------- the sheets

const mm = (v) => (Number(v) || 0) * PX;

export class Pager {
  // `hooks`: view(), page() (of the last section), parts (documents of headers and
  // footers by name), evenOdd(), changed(pages)
  constructor(page, sheets, hooks) {
    this.page = page;
    this.sheets = sheets;
    this.hooks = hooks;
    this.pages = [];
    this.timer = 0;
    this.heights = new Map();
    this.texts = new WeakMap(); // of notes, drawn
    this.editing = null; // the header or footer that is being typed in: { page, kind }
    this.over = h('div', 'over'); // what lies over the text
    this.over.setAttribute('aria-hidden', 'true');
    this.places = document.createElement('style'); // where the text of each section stands
    page.append(this.places, this.over);
  }

  destroy() { clearTimeout(this.timer); }

  sections() {
    const out = [];
    let from = 0;
    this.hooks.view().state.doc.forEach((n, _, i) => {
      if (n.attrs.sect) { out.push({ from, to: i, page: n.attrs.sect }); from = i + 1; }
    });
    out.push({ from, to: Infinity, page: this.hooks.page() });
    return out;
  }

  // Where the text of each section stands when the sheets lie one below the other, the
  // narrower ones in the middle: `x` of the sheet, `dx` of the text from where the text
  // of all sections begins, and `rest`, what its width lacks to that of all of them.
  geometry(sections) {
    const all = sections.map(({ from, to, page: p }) => {
      const left = mm(p.left + (p.gutter || 0));
      return { from, to, page: p, w: mm(p.w), left, wide: Math.max(40, mm(p.w) - left - mm(p.right)) };
    });
    const w = Math.max(...all.map((g) => g.w));
    for (const g of all) g.x = (w - g.w) / 2;
    const left = Math.min(...all.map((g) => g.x + g.left));
    const wide = Math.max(...all.map((g) => g.x + g.left + g.wide)) - left;
    for (const g of all) {
      g.dx = g.x + g.left - left;
      g.rest = wide - g.wide;
    }
    return { all, w, left, wide, many: all.some((g) => g.rest > 0.01) };
  }

  // The part with the header or footer of a page, by name; null if it has none.
  part(section, first, number, kind) {
    const refs = section.page.refs?.[kind] || {};
    const which = section.page.first && first ? 'first' : this.hooks.evenOdd() && number % 2 === 0 ? 'even' : 'default';
    const name = refs[which] || (which === 'default' ? `new:${kind}` : '');
    return this.hooks.parts.has(name) ? name : null;
  }

  // How high a header or footer is in a page this wide, and what it looks like.
  side(name, wide) {
    const doc = this.hooks.parts.get(name);
    const key = `${name} ${wide}`;
    const known = this.heights.get(key);
    if (known?.doc === doc) return known;
    const el = h('div', 'hf doc', draw(doc));
    el.style.cssText = `position:absolute;visibility:hidden;width:${wide}px`;
    this.page.append(el);
    const scale = el.getBoundingClientRect().width / wide || 1;
    el.querySelectorAll('p').forEach((p) => setTabs(p, scale));
    const entry = { doc, el, high: el.getBoundingClientRect().height / scale };
    el.remove();
    el.style.cssText = '';
    this.heights.set(key, entry);
    return entry;
  }

  // Margins and room of one page. Headers that need more than the margin push the text.
  sheet(section, first, before) {
    const p = section.page;
    const number = first && p.start != null ? p.start : (before?.number || 0) + 1;
    const [w, high] = [mm(p.w), mm(p.h)];
    const [left, right] = [mm(p.left + (p.gutter || 0)), mm(p.right)];
    const wide = Math.max(40, w - left - right);
    const head = this.part(section, first, number, 'header');
    const foot = this.part(section, first, number, 'footer');
    let [top, bottom] = [mm(p.top), mm(p.bottom)];
    if (head) top = Math.max(top, mm(p.header) + this.side(head, wide).high);
    if (foot) bottom = Math.max(bottom, mm(p.footer) + this.side(foot, wide).high);
    const x = this.geo.all.find((g) => g.page === p)?.x || 0;
    return { x, w, high, left, wide, top, bottom, head: 0, header: head, footer: foot, number, room: Math.max(60, high - top - bottom) };
  }

  // Lays out a document that is on the page. Gives its pages.
  measure(root) {
    const box = root.getBoundingClientRect();
    const style = getComputedStyle(root);
    const scale = box.width / (this.geo.wide + Number.parseFloat(style.paddingLeft) + Number.parseFloat(style.paddingRight)) || 1;
    const zero = box.top + Number.parseFloat(style.paddingTop) * scale;
    const at = (y) => (y - zero) / scale;
    at.scale = scale;
    setTabsLater(scale);
    const doc = this.hooks.view().state.doc;
    const rules = new Map();
    const flowAt = (el, index) => {
      let r = rules.get(el);
      if (!r) {
        // (a paragraph in a control has its rules from the style only)
        const node = doc.maybeChild(index);
        r = this.hooks.rules(node?.type.name === 'paragraph' ? node : null);
        rules.set(el, r);
      }
      return r;
    };
    this.at = at;
    const { foot, end } = this.findNotes(root, at);
    const pages = paginate(root, at, this.geo.all, flowAt, (section, first, before) => this.sheet(section, first, before), foot);
    this.placeNotes(pages, foot, end);
    const x0 = box.left + Number.parseFloat(style.paddingLeft) * scale - this.geo.left * scale;
    for (const p of pages) {
      // (higher than its paper when something on it cannot be split)
      p.tall = Math.max(p.high, p.top + p.room + p.bottom);
      if (p.brk?.kind === 'cut') p.cells = cellsOf(p.brk.el, (x) => (x - x0) / scale);
    }
    return pages;
  }

  // The foot- and endnotes with a number in the text, in their order, with how high
  // each is. Where notes begin anew on every page, their numbers are not known yet.
  findNotes(root, at) {
    const out = { foot: [], end: [] };
    const all = this.hooks.notes?.();
    if (!all) return out;
    const count = { foot: 0, end: 0 };
    for (const el of root.querySelectorAll('.raw[data-kind="note"]')) {
      if (el.closest('.gap')) continue;
      const [kind, id, own] = el.dataset.instr.split(':');
      const set = all[kind];
      if (!set) continue;
      if (!own) {
        count[kind] += 1;
        this.number(el, set, kind, count[kind]);
      }
      const doc = set.texts.get(id);
      const r = el.getBoundingClientRect();
      if (!doc || !r.height) continue;
      const y = at((r.top + r.bottom) / 2);
      let wide = this.geo.all[0].wide;
      if (this.geo.many) {
        let top = el;
        while (top.parentElement !== root) top = top.parentElement;
        const i = [...root.children].indexOf(top);
        wide = this.geo.all.find((g) => i <= g.to).wide;
      }
      out[kind].push({ el, doc, own, wide, y, high: this.note(doc, wide).high });
    }
    out.foot.sort((a, b) => a.y - b.y);
    return out;
  }

  number(el, set, kind, n) {
    const text = format((set.start || 1) + n - 1, set.fmt || (kind === 'end' ? 'lowerRoman' : 'decimal'));
    if (el.textContent !== text) el.textContent = text;
    return text;
  }

  // Which notes stand on which page. Endnotes come after the text, on more pages if
  // there is no room.
  placeNotes(pages, foot, end) {
    const set = this.hooks.notes?.().foot;
    pages.forEach((p, i) => {
      p.foot = foot.filter((n) => n.y >= p.from + p.head && (i === pages.length - 1 || n.y < p.to));
      if (set?.restart === 'eachPage') p.foot.filter((n) => !n.own).forEach((n, k) => this.number(n.el, set, 'foot', k + 1));
      p.end = [];
    });
    let p = pages.at(-1);
    let y = p.to - p.from + LINE;
    for (const n of end) {
      const room = p.room - (p.foot.length ? p.foot.reduce((a, b) => a + b.high, LINE) : 0);
      if (y + n.high > room && y > LINE) {
        p = { from: p.to, to: p.to, section: p.section, first: false, brk: { kind: 'none' }, foot: [], end: [], ...this.sheet(p.section, false, p) };
        pages.push(p);
        y = 0;
      }
      p.end.push({ ...n, top: y });
      y += n.high;
    }
  }

  // The text of a note, drawn in this width.
  note(doc, wide) {
    const known = this.texts.get(doc);
    if (known?.wide === wide) return known;
    const el = h('div', 'doc', draw(doc));
    el.style.cssText = `position:absolute;visibility:hidden;min-height:0;width:${wide}px`;
    this.page.append(el);
    const scale = el.getBoundingClientRect().width / wide || 1;
    el.querySelectorAll('p').forEach((q) => setTabs(q, scale));
    const entry = { wide, el, high: el.getBoundingClientRect().height / scale };
    el.remove();
    el.style.cssText = 'min-height:0';
    this.texts.set(doc, entry);
    return entry;
  }

  // The notes of a page: those at its bottom, and those that follow the text.
  drawNotes(p) {
    const copy = (n) => {
      const el = this.note(n.doc, n.wide).el.cloneNode(true);
      el.querySelectorAll('.raw[data-instr="self"]').forEach((s) => { s.textContent = n.el.textContent; });
      return el;
    };
    const out = [];
    if (p.foot?.length) {
      const el = h('div', 'notes', ...p.foot.map(copy));
      el.style.cssText = `left:${p.left}px;width:${p.wide}px;bottom:${p.bottom + p.tall - p.high}px`;
      out.push(el);
    }
    for (const n of p.end || []) {
      const el = h('div', 'notes end', copy(n));
      el.style.cssText = `left:${p.left}px;width:${p.wide}px;top:${p.top + n.top}px`;
      out.push(el);
    }
    return out;
  }

  // After a change: once the typing stops for a moment.
  later() {
    clearTimeout(this.timer);
    this.timer = setTimeout(() => {
      if (this.hooks.view()?.composing) this.later(); else this.layout();
    }, 220);
  }

  layout() {
    clearTimeout(this.timer);
    const view = this.hooks.view();
    if (!view || !this.page.isConnected) return;
    const root = view.dom;
    if (this.page.parentElement.classList.contains('fluid')) {
      setTabsLater(1);
      this.geo = this.geometry(this.sections());
      this.findNotes(root, (y) => y);
      this.pages = [];
      this.sheets.replaceChildren();
      this.over.replaceChildren();
      this.places.textContent = '';
      root.classList.remove('many');
      this.page.style.height = '';
      this.hooks.changed(this.pages);
      return;
    }
    const seen = this.cursorSeen(view);
    let pages;
    const gaps = [];
    const geo = this.geometry(this.sections());
    this.geo = geo;
    root.classList.add('measuring');
    root.classList.toggle('many', geo.many);
    this.page.style.width = `${geo.w}px`;
    const places = geo.many ? geo.all.map((g) => `#doc>:nth-child(n+${g.from + 1})${g.to < Infinity ? `:nth-child(-n+${g.to + 1})` : ''}{--dx:${g.dx}px;--rest:${g.rest}px}`).join('\n') : '';
    if (this.places.textContent !== places) this.places.textContent = places;
    try {
      Object.assign(root.style, { paddingTop: `${this.sheet(geo.all[0], true, null).top}px`, paddingLeft: `${geo.left}px`, paddingRight: `${geo.w - geo.left - geo.wide}px` });
      pages = this.measure(root);
      // where the sheets go, and the gaps between them
      let y = 0;
      for (const p of pages) {
        p.y = y;
        y += p.tall + BETWEEN;
      }
      for (let i = 1; i < pages.length; i++) {
        const [a, b] = [pages[i - 1], pages[i]];
        const high = Math.round((b.y + b.top - b.from - (a.y + a.top - a.from)) * 64) / 64;
        // (the heading rows that are repeated there take their part of it)
        gaps.push(...this.gaps(view, b.brk, b.brk.kind === 'row' ? high - b.head : high, i));
      }
      this.page.style.height = `${y - BETWEEN}px`;
    } finally {
      root.classList.remove('measuring');
    }
    this.pages = pages;
    this.show(view, gaps.filter(Boolean));
    this.drawSheets();
    if (seen && !this.cursorSeen(view)) view.dispatch(view.state.tr.scrollIntoView());
    this.hooks.changed(pages);
  }

  cursorSeen(view) {
    if (!view.hasFocus()) return false;
    try {
      const c = view.coordsAtPos(view.state.selection.head);
      const d = this.page.parentElement.getBoundingClientRect();
      return c.top >= d.top && c.bottom <= d.bottom;
    } catch { return false; }
  }

  // The gaps for one break: [position, kind, height, heading rows to repeat]. `high`
  // is how much lower what follows is on the screen than in the measured text.
  gaps(view, brk, high, n) {
    const before = (el) => el.pmViewDesc?.posBefore ?? null;
    const at = this.at;
    // a block goes down by a larger space above it, instead of the one it has
    const push = (el, end) => [before(el), 'push', Math.round((high + at(el.getBoundingClientRect().top) - end) * 64) / 64, null, el.pmViewDesc?.node.nodeSize];
    if (brk.kind === 'block') return [push(brk.el, at(brk.after.getBoundingClientRect().bottom))];
    if (brk.kind === 'none') return [];
    if (brk.kind === 'end') return [[view.state.doc.content.size, 'end', high]];
    if (brk.kind === 'row') return [[before(brk.el), 'row', high, brk.again, n]];
    const line = (p, y) => { const s = startOf(p, y, at); return s && [view.posAtDOM(s.node, s.offset), 'line', high]; };
    if (brk.kind === 'line') return [line(brk.el, brk.y)];
    // a row that is cut: in every one of its cells
    return [...brk.el.cells].map((c) => {
      for (const p of c.querySelectorAll('p')) {
        const lines = linesOf(p, at);
        const l = lines.findIndex((x) => x.top >= brk.y - 0.5);
        if (l < 0) continue;
        if (l > 0) return line(p, lines[l].top);
        const s = getComputedStyle(c);
        const above = p.previousElementSibling;
        return push(p, above ? at(above.getBoundingClientRect().bottom) : at(c.getBoundingClientRect().top) + Number.parseFloat(s.paddingTop) + Number.parseFloat(s.borderTopWidth) / 2);
      }
      return null;
    });
  }

  show(view, list) {
    const key = JSON.stringify(list.map(([pos, kind, high, again]) => [pos, kind, high, again?.length || 0]));
    if (key === this.shown && this.shownDoc === view.state.doc) return;
    this.shown = key;
    this.shownDoc = view.state.doc;
    const decos = [];
    for (const [pos, kind, high, again, n] of list) {
      if (pos == null) continue;
      if (kind === 'push') { decos.push(Decoration.node(pos, pos + n, { class: 'pushed', style: `--push:${high}px` })); continue; }
      const spec = { side: -1, ignoreSelection: true, key: `${kind}${high}` };
      const cols = kind === 'row' ? columnsOf(view.nodeDOM(pos)?.closest('table')) : 0;
      decos.push(Decoration.widget(pos, () => {
        if (kind === 'row') {
          const td = document.createElement('td');
          td.colSpan = cols;
          td.style.height = `${high}px`;
          return h('tr', 'gap', td);
        }
        const el = h(kind === 'line' ? 'span' : 'div', `gap g-${kind}`);
        el.style.height = `${high}px`;
        return el;
      }, spec));
      again?.forEach((row, k) => decos.push(Decoration.widget(pos, () => {
        const copy = row.cloneNode(true);
        copy.classList.add('gap', 'again');
        return copy;
      }, { ...spec, key: `head${n}.${k}.${row.textContent}` })));
    }
    view.dispatch(view.state.tr.setMeta(pagesKey, DecorationSet.create(view.state.doc, decos)).setMeta('addToHistory', false));
  }

  // A header or footer as it is on one page.
  drawSide(p, kind) {
    const name = p[kind];
    if (!name) return null;
    const el = this.side(name, p.wide).el.cloneNode(true);
    fill(el, format(p.number, p.section.page.numbers), this.pages.length);
    el.classList.add(kind);
    Object.assign(el.style, { left: `${p.left}px`, width: `${p.wide}px` });
    if (kind === 'header') el.style.top = `${mm(p.section.page.header)}px`; else el.style.bottom = `${mm(p.section.page.footer)}px`;
    return el;
  }

  // Where a row goes on to the next page: a line below and above it, none in between,
  // and the heading rows again.
  drawCuts() {
    const out = [];
    const box = (cls, x, y, w, high, css = '') => {
      const el = h('div', cls);
      el.style.cssText = `left:${x}px;top:${y}px;width:${w}px;height:${high}px;${css}`;
      out.push(el);
    };
    this.pages.forEach((b, i) => {
      if (!b.cells) return;
      const a = this.pages[i - 1];
      const from = a.y + a.top + a.to - a.from;
      const to = b.y + b.top + b.head;
      for (const c of b.cells) {
        for (const x of [c.x, c.x + c.w]) {
          box('band', x - 2, from, 4, a.y + a.tall - from);
          box('band between', x - 2, a.y + a.tall, 4, b.y - a.y - a.tall);
          box('band', x - 2, b.y, 4, b.top);
        }
        if (c.line) {
          box('', c.x, from, c.w, 0, `border-top:${c.line}`);
          if (!b.head) box('', c.x, to, c.w, 0, `border-top:${c.line}`);
        }
      }
      if (b.head) out.push(this.heading(b, b.x, b.y));
    });
    this.over.replaceChildren(...out);
  }

  // The heading rows of a table that goes on, for the top of a page.
  heading(p, x, y) {
    const table = p.brk.el.closest('table').cloneNode(false);
    const cols = p.brk.el.closest('table').querySelector(':scope > colgroup');
    if (cols) table.append(cols.cloneNode(true));
    table.append(h('tbody', '', ...p.brk.again.map((r) => { const c = r.cloneNode(true); c.classList.add('again'); return c; })));
    const block = h('div', `doc ${this.geo.many ? 'many' : ''}`, table);
    const g = this.geo.all.find((s) => s.page === p.section.page);
    table.style.setProperty('--dx', `${g.dx}px`);
    table.style.setProperty('--rest', `${g.rest}px`);
    block.style.cssText = `position:absolute;left:${x + p.left - g.dx}px;top:${y + p.top}px;width:${this.geo.wide}px;padding:0;min-height:0`;
    return block;
  }

  drawSheets() {
    this.drawCuts();
    const old = [...this.sheets.children];
    this.pages.forEach((p, i) => {
      const key = ['header', 'footer'].map((k) => (p[k] ? `${p[k]}` : '')).join() + [p.number, this.pages.length, p.wide, p.left, p.section.page.header, p.section.page.footer].join();
      const docs = [p.header, p.footer].map((n) => n && this.hooks.parts.get(n)).concat([...p.foot, ...p.end].flatMap((n) => [n.doc, n.el.textContent, n.top]));
      let el = old[i];
      if (!el) { el = h('div', 'leaf'); this.sheets.append(el); }
      Object.assign(el.style, { left: `${p.x}px`, top: `${p.y}px`, height: `${p.tall}px`, width: `${p.w}px` });
      if (el.key !== key || docs.length !== el.docs.length || docs.some((d, k) => d !== el.docs[k])) {
        el.key = key;
        el.docs = docs;
        el.replaceChildren(...['header', 'footer'].map((k) => this.drawSide(p, k)).filter(Boolean), ...this.drawNotes(p));
      }
    });
    old.slice(this.pages.length).forEach((el) => el.remove());
    this.hide();
  }

  // The drawn one is out of sight where the real one is being typed in.
  hide() {
    [...this.sheets.children].forEach((s, i) => {
      for (const k of ['header', 'footer']) s.querySelector(`.hf.${k}`)?.classList.toggle('away', this.editing?.page === i && this.editing.kind === k);
    });
  }

  // The page under a point of the window, and whether it is in the header or footer there.
  hit(x, y) {
    const box = this.page.getBoundingClientRect();
    const scale = box.width / this.page.offsetWidth || 1;
    const at = (y - box.top) / scale;
    const page = this.pages.findIndex((p) => at >= p.y && at < p.y + p.tall);
    if (page < 0) return null;
    const p = this.pages[page];
    const kind = at < p.y + p.top ? 'header' : at > p.y + p.tall - p.bottom ? 'footer' : null;
    return { page, kind };
  }

  // The number of the page in the middle of the window.
  current() {
    const box = this.page.getBoundingClientRect();
    const desk = this.page.parentElement.getBoundingClientRect();
    const scale = box.width / this.page.offsetWidth || 1;
    const at = (desk.top + desk.height / 2 - box.top) / scale;
    let n = this.pages.findIndex((p) => at < p.y + p.tall);
    if (n < 0) n = this.pages.length - 1;
    return n;
  }

  // ---------------------------------------------------------------- paper

  // The pages for the printer: each a box of its size with its part of the text.
  paper() {
    const view = this.hooks.view();
    const copy = view.dom.cloneNode(true);
    copy.removeAttribute('contenteditable');
    copy.removeAttribute('id');
    copy.classList.remove('ProseMirror-focused');
    copy.querySelectorAll('.gap, .pic-handle, .ProseMirror-separator').forEach((e) => e.remove());
    const marks = ['pushed', 'sel', 'selectedCell', 'find-hit', 'current', 'empty', 'ProseMirror-selectednode'];
    copy.querySelectorAll(marks.map((m) => `.${m}`).join()).forEach((e) => e.classList.remove(...marks));
    copy.classList.add('printed');
    const originals = [...view.dom.querySelectorAll('p')].filter((p) => !p.closest('.gap'));
    copy.querySelectorAll('p').forEach((p, i) => { p.pmNode = originals[i]?.pmNode; });
    this.geo = this.geometry(this.sections());
    const { all, wide, many } = this.geo;
    copy.classList.toggle('many', many);
    copy.classList.remove('measuring');
    if (many) {
      [...copy.children].forEach((el, i) => {
        const g = all.find((s) => i <= s.to);
        el.style.setProperty('--dx', `${g.dx}px`);
        el.style.setProperty('--rest', `${g.rest}px`);
      });
    }
    copy.style.cssText = `width:${wide}px;padding:0;min-height:0`;
    const host = h('div', 'page', copy);
    host.style.cssText = 'position:fixed;left:-30000px;top:0;zoom:1;visibility:hidden';
    document.body.append(host);
    try {
      copy.querySelectorAll('p').forEach((p) => setTabs(p, 1));
      const shown = this.pages;
      const pages = this.measure(copy);
      this.pages = pages; // (for the number of pages in headers and footers)
      const blocks = piecesOf(copy);
      const out = pages.map((p, i) => {
        const sheet = h('section', 'paper', ...['header', 'footer'].map((k) => this.drawSide(p, k)).filter(Boolean), ...this.drawNotes(p));
        sheet.style.cssText = `width:${p.w}px;height:${p.tall}px`;
        sheet.dataset.size = `${p.w}x${p.tall}`;
        const from = p.from + p.head;
        const a = blocks.findIndex((b) => b.bottom > from + 0.01);
        const z = blocks.findLastIndex((b) => b.top < p.to - 0.01);
        if (a >= 0 && z >= a) {
          // the line below a table is a part of it, but nothing of what comes next
          const line = blocks[z].el.tagName === 'TABLE' ? 1 : 0;
          const high = line ? p.to - from + line : Math.floor(p.to - from);
          const { top, parts } = visible(blocks, a, z, from, p.to);
          const inner = h('div', copy.className, ...parts);
          const dx = all.find((g) => g.page === p.section.page).dx;
          inner.style.cssText = `display:flow-root;width:${wide}px;padding:0;min-height:0;margin-left:${p.left - dx}px;margin-top:${top - from}px`;
          const windowed = h('div', 'window', inner);
          windowed.style.cssText = `left:0;top:${p.top + p.head}px;width:${p.w}px;height:${Math.max(0, Math.min(p.room - p.head + line, high))}px`;
          sheet.append(windowed);
          // a row that goes on has a line where it is cut
          const cut = (cells, y) => {
            for (const c of cells || []) {
              if (!c.line) continue;
              const el = h('div', 'cut');
              el.style.cssText = `left:${c.x - p.x}px;top:${y}px;width:${c.w}px;border-top:${c.line}`;
              sheet.append(el);
            }
          };
          cut(pages[i + 1]?.cells, p.top + p.to - p.from);
          if (p.head) sheet.append(this.heading(p, 0, 0)); else cut(p.cells, p.top);
        }
        return sheet;
      });
      this.pages = shown;
      return out;
    } finally {
      host.remove();
    }
  }

  async print(name) {
    this.layout();
    const pages = this.paper();
    const sizes = [...new Set(pages.map((p) => p.dataset.size))];
    const css = sizes.map((s, i) => {
      const [w, high] = s.split('x');
      return `@page s${i} { size: ${w}px ${high}px; margin: 0; } #print .paper[data-size="${s}"] { page: s${i}; }`;
    });
    const [w, high] = sizes[0].split('x');
    css.unshift(`@page { size: ${w}px ${high}px; margin: 0; }`);
    css.push('#print .paper { break-after: page; break-inside: avoid; } #print .paper:last-child { break-after: auto; }');
    await printNodes(pages, css.join('\n'), name);
  }
}

// Puts the numbers of the page and of all pages where the text has a field for them.
export function fill(el, number, total) {
  for (const f of el.querySelectorAll('.raw[data-instr]')) {
    if (f.dataset.instr === 'PAGE') f.textContent = number;
    if (f.dataset.instr === 'NUMPAGES') f.textContent = total;
  }
}
