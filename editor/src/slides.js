// PowerPoint files: slides drawn from the model the Rust side reads, with
// shapes to move and resize, text to edit (the Word editor's text model and
// commands), slides to add, copy, delete and reorder, and a slide show.
import { EditorState, TextSelection, AllSelection } from 'prosemirror-state';
import { EditorView } from 'prosemirror-view';
import { DOMSerializer } from 'prosemirror-model';
import { keymap } from 'prosemirror-keymap';
import { baseKeymap, splitBlockAs } from 'prosemirror-commands';
import { history, undo, redo, undoDepth, redoDepth } from 'prosemirror-history';
import { schema, clipboardSerializer } from './schema.js';
import { textsOf, textAt, dress, slideText } from './slide-text.js';
import * as C from './commands.js';
import { t } from './i18n.js';
import { icon } from './icons.js';
import { upright } from './photo.js';
import { MM, printNodes } from './print.js';

const PX = 9525; // EMU in a pixel at 96 dpi
const ser = DOMSerializer.fromSchema(schema);
const clone = (v) => JSON.parse(JSON.stringify(v));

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

// The corners of shapes with straight sides, in percent of their box (the common ones).
const SHAPES = {
  triangle: '50 0,100 100,0 100',
  rtTriangle: '0 0,100 100,0 100',
  diamond: '50 0,100 50,50 100,0 50',
  parallelogram: '25 0,100 0,75 100,0 100',
  trapezoid: '25 0,75 0,100 100,0 100',
  pentagon: '50 0,100 38,82 100,18 100,0 38',
  hexagon: '25 0,75 0,100 50,75 100,25 100,0 50',
  octagon: '29 0,71 0,100 29,100 71,71 100,29 100,0 71,0 29',
  homePlate: '0 0,80 0,100 50,80 100,0 100',
  chevron: '0 0,80 0,100 50,80 100,0 100,20 50',
  rightArrow: '0 25,65 25,65 0,100 50,65 100,65 75,0 75',
  leftArrow: '100 25,35 25,35 0,0 50,35 100,35 75,100 75',
  upArrow: '25 100,25 35,0 35,50 0,100 35,75 35,75 100',
  downArrow: '25 0,25 65,0 65,50 100,100 65,75 65,75 0',
  star5: '50 0,61 35,98 35,68 57,79 91,50 70,21 91,32 57,2 35,39 35',
};
const LAYOUT_ZH = {
  'Title Slide': '标题幻灯片', 'Title and Content': '标题和内容', 'Section Header': '节标题', 'Two Content': '两栏内容',
  Comparison: '比较', 'Title Only': '仅标题', Blank: '空白', 'Content with Caption': '内容与标题',
  'Picture with Caption': '图片与标题', 'Title and Vertical Text': '标题和竖排文字', 'Vertical Title and Text': '竖排标题与文本',
};
const COLORS = ['000000', '404040', '7F7F7F', 'BFBFBF', 'FFFFFF', '1F4E79', '2E75B6', '538135', 'C55A11', '7F6000',
  'C00000', 'FF0000', 'FFC000', 'FFFF00', '92D050', '00B050', '00B0F0', '0070C0', '002060', '7030A0'];
const SIZES = [10, 12, 14, 16, 18, 20, 24, 28, 32, 36, 40, 44, 54, 60, 72, 96];
const FONTS = ['微软雅黑', '宋体', '黑体', '楷体', '等线', 'Calibri', 'Arial', 'Times New Roman', 'Georgia', 'Segoe UI'];
const IMG_EXT = { 'image/png': 'png', 'image/jpeg': 'jpg', 'image/gif': 'gif', 'image/bmp': 'bmp', 'image/webp': 'webp' };
const SHOWS = /^image\/(png|jpeg|gif|bmp|webp|svg\+xml)$/;

// colours are printed as they are, not left out to save ink
const SHOWN = '#print { -webkit-print-color-adjust: exact; print-color-adjust: exact; } #print .ph-empty::before { content: none; } ';
// A fill as CSS: a colour of 6 or 8 digits, or a gradient written by the Rust side.
const paint = (v) => (!v || v === 'none' ? null : /^[0-9a-f]{6,8}$/i.test(v) ? `#${v}` : v);
const DASH = { dash: '4 3', sysDash: '3 1', lgDash: '8 3', dot: '1 3', sysDot: '1 1', dashDot: '4 3 1 3', lgDashDot: '8 3 1 3', lgDashDotDot: '8 3 1 3 1 3' };
const ENDS = { diamond: 'M0,5L5,0L10,5L5,10z', oval: 'M0,5a5,5 0 1,0 10,0a5,5 0 1,0 -10,0', arrow: 'M1,1L9,5L1,9' };
const own = (o, k) => (Object.hasOwn(o, k) ? o[k] : undefined); // names come from the file
let arrows = 0;
let decks = 0;
// What was copied last from a slide: shapes with everything they need, or a whole slide.
// The clipboard says by its token whether that is what is on it.
let copied = null;
const TOKEN = /data-offsed-copy="([\w-]+)"/;
// what a level of the outline decides about a paragraph
const LEVEL = { css: null, lvl: null, bullet: null, auto: null, ppr: '', end: null, typed: null, align: null };
const isEmptyText = (doc) => !doc.content?.some((p) => p.content?.length);

export class Deck {
  constructor(editor, root, hooks) {
    this.ed = editor;
    this.hooks = hooks; // { toast, changed }
    this.m = JSON.parse(editor.model());
    this.layouts = Object.fromEntries(this.m.layouts.map((l) => [l.key, l]));
    this.cur = 0;
    this.sel = -1;
    this.editing = null;
    this.urls = new Map();
    this.past = [];
    this.future = [];
    this.dirty = false;
    this.version = 0; // grows with every change
    this.id = (decks += 1);
    this.inList = false; // the list of slides was clicked last: keys are for the slide
    this.root = root;
    this.build();
    this.renderThumbs();
    this.go(0);
    this.onKey = (e) => this.key(e);
    document.addEventListener('keydown', this.onKey);
    this.onClip = (e) => this.clipboard(e);
    for (const k of ['copy', 'cut', 'paste']) document.addEventListener(k, this.onClip, true);
    this.onResize = () => this.fit();
    window.addEventListener('resize', this.onResize);
  }

  destroy() {
    this.stopEdit();
    document.removeEventListener('keydown', this.onKey);
    for (const k of ['copy', 'cut', 'paste']) document.removeEventListener(k, this.onClip, true);
    window.removeEventListener('resize', this.onResize);
    for (const u of this.urls.values()) if (u) URL.revokeObjectURL(u);
    try { this.ed.free(); } catch { /* already freed */ }
  }

  get slide() { return this.m.slides[this.cur]; }
  get W() { return this.m.size.cx / PX; }
  get H() { return this.m.size.cy / PX; }

  // Also true for text that is still being typed.
  isDirty() { return this.dirty || !!(this.editing && !this.editing.view.state.doc.eq(this.editing.start)); }

  // ------------------------------------------------------------ changes and undo

  snapshot() { return JSON.stringify({ slides: this.m.slides, cur: this.cur }); }
  remember(snap = this.snapshot()) {
    this.past.push(snap);
    if (this.past.length > 40) this.past.shift();
    this.future = [];
  }
  touched() {
    this.version += 1;
    this.dirty = true;
    this.showHistory();
    this.hooks.changed();
  }
  showHistory() {
    const text = this.editing?.view.state;
    this.bUndo.disabled = !this.past.length && !(text && undoDepth(text));
    this.bRedo.disabled = !this.future.length && !(text && redoDepth(text));
  }
  restore(snap) {
    const s = JSON.parse(snap);
    this.m.slides = s.slides;
    this.cur = Math.min(s.cur, this.m.slides.length - 1);
    this.sel = -1;
    this.renderThumbs();
    this.go(Math.max(0, this.cur));
    this.touched();
  }
  // While a text is being edited these are for what was typed there.
  undo() {
    if (this.editing && undo(this.editing.view.state, this.editing.view.dispatch)) return;
    this.stopEdit();
    if (!this.past.length) return;
    this.future.push(this.snapshot());
    this.restore(this.past.pop());
  }
  redo() {
    if (this.editing && redo(this.editing.view.state, this.editing.view.dispatch)) return;
    this.stopEdit();
    if (!this.future.length) return;
    this.past.push(this.snapshot());
    this.restore(this.future.pop());
  }

  // ------------------------------------------------------------ frame

  build() {
    const b = (name, label, fn, cls = '') => h('button', {
      class: `tb ${cls}`, type: 'button', title: label, 'aria-label': label, html: icon(name),
      onmousedown: (e) => e.preventDefault(), onclick: fn,
    });
    const tb = (label, fn, cls, text) => h('button', {
      class: `tb ${cls || ''}`, type: 'button', title: label, 'aria-label': label,
      onmousedown: (e) => e.preventDefault(), onclick: fn, html: `<span class="tb-text ${text[1]}">${text[0]}</span>`,
    });
    this.size = h('input', { class: 'combo-in deck-size', list: 'deck-sizes', title: t('size'), 'aria-label': t('size') });
    this.size.addEventListener('change', () => { const n = Number.parseFloat(this.size.value); if (n > 0) this.format(C.setSize(n)); });
    this.font = h('select', { class: 'style-sel', title: t('font'), 'aria-label': t('font'), onchange: (e) => { if (e.target.value) this.format(C.setFont(e.target.value)); } },
      h('option', { value: '' }, t('font')), FONTS.map((f) => h('option', { value: f, style: `font-family:"${f}"` }, f)));
    this.colorBar = h('span', { class: 'swatch-bar', style: { background: '#C00000' } });
    const color = b('color', t('color'), (e) => this.palette(e.currentTarget));
    color.append(this.colorBar);
    this.tools = h('div', { class: 'tools', role: 'toolbar' },
      h('div', { class: 'tb-group' }, this.bUndo = b('undo', t('undo'), () => this.undo()), this.bRedo = b('redo', t('redo'), () => this.redo())),
      h('div', { class: 'tb-group' },
        h('button', { class: 'tb wide', type: 'button', onmousedown: (e) => e.preventDefault(), onclick: (e) => this.layoutMenu(e.currentTarget) },
          h('span', { html: icon('new') }), h('span', { class: 'tb-label' }, t('newSlide'))),
        b('copy', t('dupSlide'), () => this.duplicate()),
        b('delTable', t('delSlide'), () => this.removeSlide()),
        b('up', t('slideUp'), () => this.moveSlide(-1)),
        b('down', t('slideDown'), () => this.moveSlide(1))),
      h('div', { class: 'tb-group' },
        h('button', { class: 'tb wide', type: 'button', onmousedown: (e) => e.preventDefault(), onclick: () => this.addTextBox() },
          h('span', { html: icon('textbox') }), h('span', { class: 'tb-label' }, t('textBox'))),
        b('image', t('image'), () => this.pickImage())),
      h('div', { class: 'tb-group' }, this.font,
        h('div', { class: 'combo' }, this.size, h('datalist', { id: 'deck-sizes' }, SIZES.map((s) => h('option', { value: s })))),
        b('grow', t('grow'), () => this.format(C.stepSize(1))), b('shrink', t('shrink'), () => this.format(C.stepSize(-1)))),
      h('div', { class: 'tb-group' },
        this.bBold = tb(t('bold'), () => this.format(C.toggleOnOff('bold')), '', ['B', 'b']),
        this.bItalic = tb(t('italic'), () => this.format(C.toggleOnOff('italic')), '', ['I', 'i']),
        this.bUnder = tb(t('underline'), () => this.format(C.toggleUnderline()), '', ['U', 'u']),
        tb(t('strike'), () => this.format(C.toggleSimple('strike', { on: true })), '', ['S', 's']),
        color),
      h('div', { class: 'tb-group' },
        b('alignLeft', t('left'), () => this.format(C.setAlign('left'))),
        b('alignCenter', t('center'), () => this.format(C.setAlign('center'))),
        b('alignRight', t('right'), () => this.format(C.setAlign('right')))),
      h('div', { class: 'tb-group' },
        h('button', { class: 'tb wide', type: 'button', onclick: () => this.present() }, h('span', { html: icon('play') }), h('span', { class: 'tb-label' }, t('present')))));
    this.side = h('nav', { class: 'deck-side', 'aria-label': t('slides') });
    this.slideEl = h('div', { class: 'slide' });
    this.wrap = h('div', { class: 'slide-wrap' }, this.slideEl);
    this.stage = h('main', { class: 'deck-stage' }, this.wrap);
    this.stage.addEventListener('pointerdown', (e) => this.down(e));
    this.stage.addEventListener('dblclick', (e) => this.dbl(e));
    this.status = h('footer', { class: 'status' }, h('span', { class: 'deck-count' }), h('span', {}, t('deckHint')));
    this.root.replaceChildren(this.tools, h('div', { class: 'deck-main' }, this.side, this.stage), this.status);
    this.showHistory();
  }

  fit() {
    const r = this.stage.getBoundingClientRect();
    const s = Math.max(0.1, Math.min((r.width - 40) / this.W, (r.height - 40) / this.H));
    this.scale = s;
    this.slideEl.style.zoom = s;
    this.slideEl.style.setProperty('--deck-zoom', s);
    this.wrap.style.width = `${this.W * s}px`;
    this.wrap.style.height = `${this.H * s}px`;
  }

  // ------------------------------------------------------------ drawing

  url(key) {
    if (!key) return null;
    if (this.urls.has(key)) return this.urls.get(key);
    let u = null;
    try {
      const type = this.ed.media_type(key);
      if (SHOWS.test(type)) u = URL.createObjectURL(new Blob([this.ed.media(key)], { type }));
    } catch { u = null; }
    this.urls.set(key, u);
    return u;
  }

  drawSlide(el, slide, own) {
    el.style.width = `${this.W}px`;
    el.style.height = `${this.H}px`;
    if (this.m.theme.link) el.style.setProperty('--link', `#${this.m.theme.link}`);
    const layout = this.layouts[slide.layout] || {};
    const bg = slide.bg || layout.bg || { color: 'FFFFFF' };
    el.style.background = bg.img && this.url(bg.img) ? `center/cover no-repeat url(${this.url(bg.img)})` : paint(bg.color) || '#FFFFFF';
    el.replaceChildren(
      ...(layout.under || []).map((s) => this.shapeEl(s)),
      ...slide.shapes.map((s, i) => { const e = this.shapeEl(s, own ? '' : null); if (own) { e.classList.add('own'); e.dataset.i = i; } return e; }));
  }

  // `path` names the shape's texts for editing; null when it is only shown.
  shapeEl(sh, path = null) {
    if (sh.locked) path = null;
    const to = (step) => (path == null ? null : path ? `${path}/${step}` : step);
    const el = h('div', { class: `shp k-${sh.kind}` });
    Object.assign(el.style, { left: `${sh.x / PX}px`, top: `${sh.y / PX}px`, width: `${Math.max(1, sh.w / PX)}px`, height: sh.kind === 'table' ? 'auto' : `${Math.max(1, sh.h / PX)}px` });
    const tf = [];
    if (sh.rot) tf.push(`rotate(${sh.rot}deg)`);
    if (sh.flipH && sh.kind !== 'line') tf.push('scaleX(-1)');
    if (sh.flipV && sh.kind !== 'line') tf.push('scaleY(-1)');
    if (tf.length) el.style.transform = tf.join(' ');
    const line = sh.line && sh.line.color ? sh.line : null;
    const lw = line ? Math.max(1, line.w / PX) : 0;
    switch (sh.kind) {
      case 'line': {
        const [x1, y1, x2, y2] = [sh.flipH ? 100 : 0, sh.flipV ? 100 : 0, sh.flipH ? 0 : 100, sh.flipV ? 0 : 100];
        const color = `#${line ? line.color : '000000'}`;
        const end = (type, k) => {
          if (!type) return ['', ''];
          const id = `arrow${(arrows += 1)}`;
          const shape = own(ENDS, type) || 'M0,0L10,5L0,10z';
          const open = type === 'arrow';
          return [`<marker id="${id}" viewBox="0 0 10 10" refX="${/diamond|oval/.test(type) ? 5 : 9}" refY="5" markerWidth="${lw < 2 ? 6 : 3.5}" markerHeight="${lw < 2 ? 6 : 3.5}" orient="auto-start-reverse"><path d="${shape}" fill="${open ? 'none' : color}" stroke="${open ? color : 'none'}" stroke-width="2"/></marker>`, ` marker-${k}="url(#${id})"`];
        };
        const [from, a1] = end(line?.head, 'start');
        const [to, a2] = end(line?.tail, 'end');
        const dash = own(DASH, line?.dash)?.split(' ').map((n) => n * Math.max(1, lw)).join(' ');
        el.innerHTML = `<svg width="100%" height="100%" style="overflow:visible"><defs>${from}${to}</defs><line x1="${x1}%" y1="${y1}%" x2="${x2}%" y2="${y2}%" stroke="${color}" stroke-width="${lw || 1}"${dash ? ` stroke-dasharray="${dash}"` : ''}${a1}${a2}/></svg>`;
        break;
      }
      case 'pic': {
        const u = this.url(sh.img);
        if (u) {
          const img = h('img', { src: u, alt: sh.name || '', draggable: 'false' });
          if (sh.crop && sh.crop.some((c) => c)) {
            const [l, tt, r, b] = sh.crop;
            const fw = 1 - l - r;
            const fh = 1 - tt - b;
            Object.assign(img.style, { position: 'absolute', width: `${100 / fw}%`, height: `${100 / fh}%`, left: `${(-l / fw) * 100}%`, top: `${(-tt / fh) * 100}%` });
            el.style.overflow = 'hidden';
          }
          el.append(img);
        } else {
          el.append(h('div', { class: 'shp-other' }, t('obj_picture')));
        }
        if (line) el.style.outline = `${lw}px solid #${line.color}`;
        break;
      }
      case 'table': el.append(this.tableEl(sh, to)); break;
      case 'group':
        for (const c of sh.children || []) el.append(this.shapeEl(c, to(`g${c.n}`)));
        break;
      case 'other': el.append(h('div', { class: 'shp-other', title: t('readOnlyObj') }, t(`obj_${sh.what}`))); break;
      default: {
        const stroke = line ? `stroke="#${line.color}" stroke-width="${lw}" stroke-linejoin="round" vector-effect="non-scaling-stroke"` : '';
        const svg = (w, hh, inner) => `<svg width="100%" height="100%" viewBox="0 0 ${Math.max(1, w)} ${Math.max(1, hh)}" preserveAspectRatio="none" style="overflow:visible">${inner}</svg>`;
        if (sh.paths?.length) { // drawn by hand
          const fill = /#[0-9a-f]{6,8}/i.exec(paint(sh.fill) || '')?.[0] || 'none';
          el.innerHTML = sh.paths.map((p) => svg(p.w, p.h, `<path d="${p.d}" fill="${p.fill ? fill : 'none'}" ${p.line ? stroke : ''}/>`)).join('');
          break;
        }
        const box = h('div', { class: 'shp-fill' });
        box.style.background = this.url(sh.fillImg) ? `center/100% 100% no-repeat url(${this.url(sh.fillImg)})` : paint(sh.fill) || 'transparent';
        const corners = own(SHAPES, sh.geom);
        if (corners) box.style.clipPath = `polygon(${corners.replace(/[\d.]+/g, '$&%')})`;
        else if (line) box.style.border = `${lw}px ${/dot/i.test(line.dash) ? 'dotted' : line.dash ? 'dashed' : 'solid'} #${line.color}`;
        if (sh.geom === 'ellipse') box.style.borderRadius = '50%';
        else if (sh.geom === 'roundRect') box.style.borderRadius = `${Math.min(sh.w, sh.h) / PX / 6}px`;
        el.append(box);
        if (corners && line) el.insertAdjacentHTML('beforeend', svg(100, 100, `<polygon points="${corners}" fill="none" ${stroke}/>`));
      }
    }
    if (sh.text) el.append(this.textEl(sh, path));
    return el;
  }

  bodyEl(tx) {
    const body = h('div', { class: 'tx-body' });
    if (tx.scale && tx.scale !== 1) body.style.setProperty('--fs', tx.scale);
    try {
      const doc = schema.nodeFromJSON(tx.doc);
      body.append(ser.serializeFragment(doc.content));
      dress(body, doc);
    } catch { body.textContent = ''; }
    return body;
  }

  cellBody(tx) {
    const body = this.bodyEl(tx);
    this.turn(body, tx.vert);
    return body;
  }

  // Text that runs down or up the page.
  turn(el, vert) {
    if (!vert || vert === 'horz') return;
    el.style.writingMode = 'vertical-rl';
    if (vert === 'vert' || vert === 'vert270') el.style.textOrientation = 'sideways';
    if (vert === 'vert270') el.style.rotate = '180deg';
  }

  textEl(sh, path) {
    const tx = sh.text;
    const [l, tp, r, b] = (tx.inset || [91440, 45720, 91440, 45720]).map((v) => `${v / PX}px`);
    const box = h('div', { class: `tx a-${tx.anchor || 't'}${tx.wrap === false ? ' nowrap' : ''}`, 'data-path': path });
    const first = tx.doc.content?.[0]?.attrs || {};
    const side = first.align || /text-align:(\w+)/.exec(first.css || '')?.[1];
    // text wider than its shape runs over on the side it is not aligned to
    if (tx.wrap === false) box.style.alignItems = { center: 'center', right: 'flex-end' }[side] || 'flex-start';
    box.style.padding = `${tp} ${r} ${b} ${l}`;
    this.turn(box, tx.vert);
    const body = this.bodyEl(tx);
    if (path != null && sh.ph && isEmptyText(tx.doc)) {
      body.classList.add('ph-empty');
      body.dataset.hint = t({ title: 'addTitle', ctrTitle: 'addTitle', subTitle: 'addSubtitle' }[sh.ph] || 'addText');
      if (side) body.style.setProperty('--side', side);
    }
    box.append(body);
    return box;
  }

  tableEl(sh, to) {
    const tb = sh.table;
    const total = tb.cols.reduce((a, b) => a + b, 0) || 1;
    const line = (l) => (l ? `${Math.max(1, l.w / PX)}px solid #${l.color}` : null);
    return h('table', { class: 'shp-table' },
      h('colgroup', {}, tb.cols.map((w) => h('col', { style: `width:${(w / total) * 100}%` }))),
      h('tbody', {}, tb.rows.map((r, i) => h('tr', { style: `height:${r.h / PX}px` }, r.cells.map((c, j) => {
        if (c.skip) return null;
        const [l, tp, rt, b] = c.text.inset.map((v) => `${v / PX}px`);
        const [bl, bt, br, bb] = c.lines.map(line);
        return h('td', {
          colspan: c.span > 1 ? c.span : null, rowspan: c.rows > 1 ? c.rows : null, 'data-path': to(`c${i},${j}`),
          class: c.lines.some(Boolean) ? null : 'bare',
          style: {
            background: paint(c.fill), padding: `${tp} ${rt} ${b} ${l}`,
            verticalAlign: { ctr: 'middle', b: 'bottom' }[c.text.anchor] || 'top',
            borderLeft: bl, borderTop: bt, borderRight: br, borderBottom: bb,
          },
        }, this.cellBody(c.text));
      })))));
  }

  renderThumbs() {
    this.side.replaceChildren(...this.m.slides.map((s, i) => {
      const mini = h('div', { class: 'slide' });
      this.drawSlide(mini, s, false);
      mini.style.zoom = 150 / this.W;
      const btn = h('button', { class: `thumb${i === this.cur ? ' on' : ''}${s.hidden ? ' hidden-slide' : ''}`, type: 'button', 'aria-label': t('slideN', i + 1), onclick: () => { this.go(i); this.inList = true; } },
        h('span', { class: 'thumb-n' }, i + 1), h('div', { class: 'thumb-box', style: { width: '150px', height: `${(150 * this.H) / this.W}px` } }, mini));
      return btn;
    }));
    this.root.querySelector('.deck-count').textContent = this.m.slides.length ? t('slideOf', this.cur + 1, this.m.slides.length) : t('noSlides');
  }

  refreshThumb() {
    const btn = this.side.children[this.cur];
    if (!btn) return;
    const mini = btn.querySelector('.slide');
    this.drawSlide(mini, this.slide, false);
    mini.style.zoom = 150 / this.W;
  }

  go(i) {
    this.stopEdit();
    this.cur = Math.max(0, Math.min(i, this.m.slides.length - 1));
    this.sel = -1;
    [...this.side.children].forEach((b, n) => b.classList.toggle('on', n === this.cur));
    this.side.children[this.cur]?.scrollIntoView({ block: 'nearest' });
    this.draw();
    this.root.querySelector('.deck-count').textContent = this.m.slides.length ? t('slideOf', this.cur + 1, this.m.slides.length) : t('noSlides');
  }

  draw() {
    this.fit();
    if (!this.slide) { this.slideEl.replaceChildren(); return; }
    this.drawSlide(this.slideEl, this.slide, true);
    this.markSel();
  }

  markSel() {
    for (const e of this.slideEl.querySelectorAll('.shp.own')) e.classList.toggle('sel', Number(e.dataset.i) === this.sel);
    this.slideEl.querySelectorAll('.hd').forEach((e) => e.remove());
    const el = this.slideEl.querySelector(`.shp.own[data-i="${this.sel}"]`);
    if (el && !this.slide.shapes[this.sel]?.locked) {
      for (const c of ['nw', 'ne', 'sw', 'se']) el.append(h('span', { class: `hd hd-${c}`, 'data-h': c }));
    }
    this.syncTools();
  }

  // ------------------------------------------------------------ pointer

  // The path of the text under the pointer, or null: in a table or a group it
  // depends on where, a shape with one text gives that.
  pathAt(shapeEl, target) {
    const sh = this.slide?.shapes[Number(shapeEl.dataset.i)];
    if (!sh || sh.locked) return null;
    if (sh.text) return '';
    const own = target.closest('[data-path]') || target.closest('.shp')?.querySelector(':scope > [data-path]');
    return own && shapeEl.contains(own) ? own.dataset.path : null;
  }

  down(e) {
    this.inList = false;
    const shapeEl = e.target.closest('.shp.own');
    const at = shapeEl ? this.pathAt(shapeEl, e.target) : null;
    if (this.editing && shapeEl && Number(shapeEl.dataset.i) === this.editing.i && at != null) {
      if (at === this.editing.path) return; // typing
      e.preventDefault();
      this.startEdit(this.editing.i, at, e); // another cell, or another text of the group
      return;
    }
    if (this.editing) this.stopEdit();
    if (!shapeEl) {
      this.sel = -1;
      this.markSel();
      return;
    }
    const i = Number(shapeEl.dataset.i);
    const sh = this.slide.shapes[i];
    const wasSel = this.sel === i;
    this.sel = i;
    this.markSel();
    if (sh.locked) return;
    const handle = e.target.dataset?.h;
    const el = this.slideEl.querySelector(`.shp.own[data-i="${i}"]`);
    // a table can be higher than its rows say, when their text needs it
    const start = { x: e.clientX, y: e.clientY, sx: sh.x, sy: sh.y, sw: sh.w, sh: sh.kind === 'table' ? Math.max(sh.h, el.offsetHeight * PX) : sh.h };
    const snap = this.snapshot();
    let moved = false;
    e.preventDefault();
    const move = (ev) => {
      const dx = ((ev.clientX - start.x) / this.scale) * PX;
      const dy = ((ev.clientY - start.y) / this.scale) * PX;
      if (!moved && Math.abs(ev.clientX - start.x) + Math.abs(ev.clientY - start.y) < 4) return;
      moved = true;
      if (!handle) {
        sh.x = Math.round(start.sx + dx);
        sh.y = Math.round(start.sy + dy);
      } else {
        let { sx: x, sy: y, sw: w, sh: hh } = start;
        if (handle.includes('e')) w = start.sw + dx;
        if (handle.includes('s')) hh = start.sh + dy;
        if (handle.includes('w')) { w = start.sw - dx; x = start.sx + dx; }
        if (handle.includes('n')) { hh = start.sh - dy; y = start.sy + dy; }
        if (sh.kind === 'pic' && start.sw && start.sh) {
          // pictures keep their shape
          const k = Math.max(w / start.sw, hh / start.sh);
          const nw = start.sw * k;
          const nh = start.sh * k;
          if (handle.includes('w')) x = start.sx + start.sw - nw;
          if (handle.includes('n')) y = start.sy + start.sh - nh;
          w = nw;
          hh = nh;
        }
        const min = PX * 8;
        sh.x = Math.round(x); sh.y = Math.round(y); sh.w = Math.round(Math.max(min, w)); sh.h = Math.round(Math.max(min, hh));
      }
      Object.assign(el.style, { left: `${sh.x / PX}px`, top: `${sh.y / PX}px`, width: `${sh.w / PX}px`, height: `${sh.h / PX}px` });
    };
    const up = () => {
      window.removeEventListener('pointermove', move);
      window.removeEventListener('pointerup', up);
      if (moved) {
        sh.moved = true;
        if (handle && sh.table) {
          const [cols, rows] = [sh.table.cols, sh.table.rows];
          const kw = sh.w / (cols.reduce((a, b) => a + b, 0) || 1);
          const kh = sh.h / (rows.reduce((a, r) => a + r.h, 0) || 1);
          sh.table.cols = cols.map((c) => Math.round(c * kw));
          for (const r of rows) r.h = Math.round(r.h * kh);
        }
        this.remember(snap);
        this.touched();
        this.draw();
        this.refreshThumb();
      } else if (wasSel && at != null) {
        this.startEdit(i, at, e);
      }
    };
    window.addEventListener('pointermove', move);
    window.addEventListener('pointerup', up);
  }

  dbl(e) {
    const shapeEl = e.target.closest('.shp.own');
    if (!shapeEl || this.editing) return;
    const at = this.pathAt(shapeEl, e.target);
    if (at != null) this.startEdit(Number(shapeEl.dataset.i), at, e);
  }

  // ------------------------------------------------------------ text editing

  // Edits one text of a shape; `at` is the pointer event that asked for it.
  startEdit(i, path = '', at = null) {
    this.stopEdit();
    const sh = this.slide.shapes[i];
    const tx = sh && textAt(sh, path)?.text;
    const el = this.slideEl.querySelector(`.shp.own[data-i="${i}"]`);
    const body = [...(el?.querySelectorAll('[data-path]') || [])].find((x) => x.dataset.path === path)?.querySelector('.tx-body');
    if (!tx || !body) return;
    this.sel = i;
    this.markSel();
    body.classList.remove('ph-empty');
    body.replaceChildren();
    const doc = schema.nodeFromJSON(tx.doc);
    // a new line goes on in the look of the one before
    const marksHere = (s) => s.storedMarks || (s.selection.$to.parentOffset ? s.selection.$from.marks() : null);
    const enter = (s, d, v) => {
      const marks = marksHere(s);
      const split = splitBlockAs((node) => ({ type: node.type, attrs: marks ? { ...node.attrs, typed: marks.map((m) => m.toJSON()) } : node.attrs }));
      return split(s, d && ((tr) => { if (marks) tr.ensureMarks(marks); d(tr); }), v);
    };
    const put = (type) => (s, d) => {
      if (d) d(s.tr.replaceSelectionWith(type.create(null, null, marksHere(s)), false).scrollIntoView());
      return true;
    };
    const cell = (step) => () => {
      const cells = textsOf(sh).filter((x) => x.path.includes('c'));
      const to = cells[cells.findIndex((x) => x.path === path) + step];
      if (to) this.startEdit(i, to.path);
      return true;
    };
    const inTable = /(^|\/)c/.test(path);
    // (Chrome does not go to a line that begins with a bullet)
    const edge = (to) => (s, d) => { if (d) d(s.tr.setSelection(to(s.doc)).scrollIntoView()); return true; };
    // Tab at the beginning of a line takes it one level down in the outline, Shift+Tab up
    // again. Within a line it is a tab.
    const level = (step) => (s, d) => {
      const { $from, $to } = s.selection;
      const part = $from.parentOffset > 0 || ($to.parentOffset > 0 && $to.parentOffset < $to.parent.content.size);
      if (step > 0 && $from.sameParent($to) && part) {
        if (d) d(s.tr.insertText('\t').scrollIntoView());
        return true;
      }
      const { tr } = s;
      s.doc.nodesBetween($from.pos, $to.pos, (n, pos) => {
        if (n.type !== schema.nodes.paragraph) return true;
        const place = { slide: this.slide.key, n: sh.n, piece: sh.piece, path, empty: !n.content.size };
        const to = Math.max(0, Math.min(8, (n.attrs.lvl || 0) + step));
        const attrs = JSON.parse(this.ed.at_level(JSON.stringify(place), JSON.stringify(n.attrs), to));
        if (attrs) tr.setNodeMarkup(pos, null, { ...n.attrs, ...LEVEL, ...attrs });
        return false;
      });
      if (d && tr.docChanged) d(tr);
      return true;
    };
    const view = new EditorView({ mount: body }, {
      state: EditorState.create({
        doc,
        plugins: [
          keymap({
            Enter: enter, 'Shift-Enter': put(schema.nodes.hard_break),
            Tab: inTable ? cell(1) : level(1), 'Shift-Tab': inTable ? cell(-1) : level(-1),
            'Mod-Home': edge(TextSelection.atStart), 'Mod-End': edge(TextSelection.atEnd),
            'Mod-z': undo, 'Mod-y': redo, 'Mod-Shift-z': redo,
            'Mod-b': C.toggleOnOff('bold'), 'Mod-i': C.toggleOnOff('italic'), 'Mod-u': C.toggleUnderline(),
            'Mod-e': C.setAlign('center'), 'Mod-l': C.setAlign('left'), 'Mod-r': C.setAlign('right'),
            'Mod-]': C.stepSize(1), 'Mod-[': C.stepSize(-1),
            Escape: () => { this.stopEdit(); return true; },
          }),
          keymap(baseKeymap),
          history(),
          slideText(),
        ],
      }),
      clipboardSerializer,
      dispatchTransaction: (tr) => {
        view.updateState(view.state.applyTransaction(tr).state);
        this.syncTools();
        if (tr.docChanged) { this.version += 1; this.showHistory(); this.hooks.changed(); }
      },
    });
    this.editing = { i, path, view, start: doc, snap: this.snapshot() };
    el.classList.add('editing');
    view.focus();
    const under = at && view.posAtCoords({ left: at.clientX, top: at.clientY });
    const { tr, doc: d } = view.state;
    view.dispatch(tr.setSelection(under ? TextSelection.near(d.resolve(under.pos)) : TextSelection.atEnd(d)));
    this.syncTools();
  }

  // Takes over what was typed so far; the person can go on typing.
  keepTyped() {
    if (!this.editing) return;
    const { i, path, view, start, snap } = this.editing;
    const doc = view.state.doc;
    const sh = this.slide?.shapes[i];
    const holder = sh && textAt(sh, path);
    if (!holder || doc.eq(start)) return;
    holder.text.doc = doc.toJSON();
    holder.textChanged = true;
    this.remember(snap);
    this.editing.start = doc;
    this.editing.snap = this.snapshot();
    this.touched();
  }

  stopEdit() {
    if (!this.editing) return;
    this.keepTyped();
    const { view } = this.editing;
    this.editing = null;
    view.destroy();
    this.showHistory();
    this.draw();
    this.refreshThumb();
  }

  // Formatting goes to the text being edited, or to all the text of the selected shape.
  format(cmd) {
    if (this.editing) {
      const { view } = this.editing;
      cmd(view.state, view.dispatch, view);
      view.focus();
      return;
    }
    const sh = this.slide?.shapes[this.sel];
    const texts = sh ? textsOf(sh) : [];
    if (!texts.length) { this.hooks.toast(t('pickText')); return; }
    const done = [];
    for (const { holder } of texts) {
      const doc = schema.nodeFromJSON(holder.text.doc);
      let state = EditorState.create({ doc });
      state = state.apply(state.tr.setSelection(new AllSelection(doc)));
      let out = null;
      cmd(state, (tr) => { out = state.apply(tr); });
      if (out && !out.doc.eq(doc)) done.push([holder, out.doc]);
    }
    if (!done.length) return;
    this.remember();
    for (const [holder, doc] of done) {
      holder.text.doc = doc.toJSON();
      holder.textChanged = true;
    }
    this.touched();
    this.draw();
    this.refreshThumb();
  }

  syncTools() {
    let state = null;
    if (this.editing) state = this.editing.view.state;
    else {
      const sh = this.slide?.shapes[this.sel];
      const first = sh && textsOf(sh)[0];
      if (first) {
        const doc = schema.nodeFromJSON(first.holder.text.doc);
        state = EditorState.create({ doc, selection: TextSelection.atStart(doc) });
      }
    }
    this.bBold.setAttribute('aria-pressed', String(!!state && C.isOn(state, 'bold')));
    this.bItalic.setAttribute('aria-pressed', String(!!state && C.isOn(state, 'italic')));
    const u = state && C.currentMark(state, 'underline');
    this.bUnder.setAttribute('aria-pressed', String(!!u && u.attrs.val !== 'none'));
    if (document.activeElement !== this.size) this.size.value = state ? String(C.currentSize(state)) : '';
  }

  // ------------------------------------------------------------ menus

  popup(anchor, content) {
    document.querySelector('.popup')?.remove();
    const p = h('div', { class: 'popup' }, content);
    document.body.append(p);
    const r = anchor.getBoundingClientRect();
    p.style.left = `${Math.max(6, Math.min(r.left, window.innerWidth - p.offsetWidth - 6))}px`;
    p.style.top = `${r.bottom + 4}px`;
    const off = (e) => { if (!p.contains(e.target) && !anchor.contains(e.target)) { p.remove(); document.removeEventListener('mousedown', off); } };
    setTimeout(() => document.addEventListener('mousedown', off));
    return p;
  }

  layoutMenu(anchor) {
    const name = (l) => (document.documentElement.lang.startsWith('zh') && LAYOUT_ZH[l.name]) || l.name || l.key;
    const p = this.popup(anchor, h('div', { class: 'menu' }, this.m.layouts.map((l) => h('button', {
      class: 'menu-item', type: 'button', onclick: () => { p.remove(); this.newSlide(l.key); },
    }, name(l)))));
  }

  palette(anchor) {
    const pick = (c) => {
      document.querySelector('.popup')?.remove();
      if (c) this.colorBar.style.background = `#${c}`;
      this.format(C.setColor(c));
    };
    this.popup(anchor, h('div', { class: 'palette' },
      h('button', { class: 'pal-auto', type: 'button', onclick: () => pick(null) }, h('span', { class: 'chip', style: { background: '#000' } }), t('auto')),
      h('div', { class: 'pal-grid' }, COLORS.map((c) => h('button', { class: 'chip', type: 'button', 'aria-label': `#${c}`, style: { background: `#${c}` }, onmousedown: (e) => e.preventDefault(), onclick: () => pick(c) })))));
  }

  // ------------------------------------------------------------ slides

  newSlide(layout) {
    this.stopEdit();
    let s;
    try { s = JSON.parse(this.ed.new_slide(layout)); } catch (e) { this.hooks.toast(String(e?.message || e), 'error'); return; }
    this.remember();
    this.m.slides.splice(this.cur + 1, 0, s);
    this.renderThumbs();
    this.go(this.cur + 1);
    this.touched();
  }

  duplicate() {
    this.stopEdit();
    if (!this.slide) return;
    let key;
    try { key = this.ed.duplicate_slide(this.slide.copyOf || this.slide.key); } catch (e) { this.hooks.toast(String(e?.message || e), 'error'); return; }
    this.remember();
    const copy = clone(this.slide);
    copy.key = key;
    this.m.slides.splice(this.cur + 1, 0, copy);
    this.renderThumbs();
    this.go(this.cur + 1);
    this.touched();
  }

  removeSlide() {
    this.stopEdit();
    if (!this.slide) return;
    this.remember();
    this.m.slides.splice(this.cur, 1);
    this.renderThumbs();
    this.go(Math.min(this.cur, this.m.slides.length - 1));
    this.touched();
    this.hooks.toast(t('slideDeleted'));
  }

  moveSlide(d) {
    this.stopEdit();
    const j = this.cur + d;
    if (!this.slide || j < 0 || j >= this.m.slides.length) return;
    this.remember();
    const [s] = this.m.slides.splice(this.cur, 1);
    this.m.slides.splice(j, 0, s);
    this.renderThumbs();
    this.go(j);
    this.touched();
  }

  addTextBox() {
    this.stopEdit();
    if (!this.slide) return;
    this.remember();
    const w = Math.round(this.m.size.cx * 0.4);
    const sh = {
      new: true, kind: 'shape', geom: 'rect', fill: null, line: null,
      x: Math.round((this.m.size.cx - w) / 2), y: Math.round(this.m.size.cy * 0.4), w, h: Math.round(this.m.size.cy * 0.12),
      text: { anchor: 't', inset: [91440, 45720, 91440, 45720], wrap: true,
        doc: { type: 'doc', content: [{ type: 'paragraph', attrs: { css: 'font-size:18pt;color:#000000;line-height:1.2', lvl: 0 } }] } },
    };
    this.slide.shapes.push(sh);
    this.touched();
    this.sel = this.slide.shapes.length - 1;
    this.draw();
    this.startEdit(this.sel);
  }

  pickImage() {
    const input = h('input', { type: 'file', accept: 'image/png,image/jpeg,image/gif,image/bmp,image/webp', style: { display: 'none' } });
    input.addEventListener('change', () => { if (input.files[0]) this.addImage(input.files[0]); input.remove(); });
    document.body.append(input);
    input.click();
  }

  async addImage(picture) {
    const file = await upright(picture);
    const ext = IMG_EXT[file.type];
    if (!ext || !this.slide) return;
    this.stopEdit();
    const bytes = new Uint8Array(await file.arrayBuffer());
    const url = URL.createObjectURL(new Blob([bytes], { type: file.type }));
    const [nw, nh] = await new Promise((res) => { const im = new Image(); im.onload = () => res([im.naturalWidth, im.naturalHeight]); im.onerror = () => res([400, 300]); im.src = url; });
    const key = this.ed.add_image(bytes, ext);
    this.urls.set(key, url);
    let w = nw * PX;
    let hh = nh * PX;
    const k = Math.min(1, (this.m.size.cx * 0.6) / w, (this.m.size.cy * 0.6) / hh);
    w = Math.round(w * k);
    hh = Math.round(hh * k);
    this.remember();
    this.slide.shapes.push({ new: true, kind: 'pic', img: key, x: Math.round((this.m.size.cx - w) / 2), y: Math.round((this.m.size.cy - hh) / 2), w, h: hh });
    this.sel = this.slide.shapes.length - 1;
    this.touched();
    this.draw();
    this.refreshThumb();
  }

  deleteShape() {
    if (this.sel < 0 || !this.slide) return;
    this.remember();
    this.slide.shapes.splice(this.sel, 1);
    this.sel = -1;
    this.touched();
    this.draw();
    this.refreshThumb();
  }

  // ------------------------------------------------------------ copying

  // While no text is being edited, whole shapes are copied, or the slide that was clicked in
  // the list.
  clipboard(e) {
    if (!this.root.isConnected || !e.clipboardData || document.querySelector('.scrim, .show')) return;
    if (/^(INPUT|SELECT|TEXTAREA)$/.test(document.activeElement?.tagName)) return;
    if (e.type !== 'paste') {
      if (!this.editing) this.copy(e);
      return;
    }
    const data = e.clipboardData;
    const html = data.getData('text/html');
    const text = data.getData('text/plain');
    const picture = !text.trim() && [...data.files].find((f) => IMG_EXT[f.type]);
    const own = copied && TOKEN.exec(html)?.[1] === copied.token;
    if (this.editing && !own && !picture) return;
    if (!own && !picture && !text.trim()) return;
    e.preventDefault();
    e.stopPropagation();
    if (own) this.pasteOwn();
    else if (picture) this.addImage(picture);
    else {
      this.addTextBox();
      const view = this.editing?.view;
      if (view && !(html && view.pasteHTML(html))) view.pasteText(text);
    }
  }

  // A shape with everything it needs to be put on another slide, also of another file.
  take(sh) {
    const piece = sh.piece ? this.ed.copy_piece(sh.piece) : sh.new ? null : this.ed.copy_shape(this.slide.key, sh.n);
    if (!piece && !sh.new) return null;
    const picture = sh.new && sh.img ? { bytes: this.ed.media(sh.img), ext: sh.img.split('.').pop() } : null;
    return { sh: clone(sh), piece, picture };
  }

  copy(e) {
    if (!this.slide || (this.sel < 0 && !this.inList)) return;
    const one = this.slide.shapes[this.sel];
    const shapes = (one ? [one] : this.slide.shapes).map((sh) => this.take(sh)).filter(Boolean);
    if (one && !shapes.length) return;
    e.preventDefault();
    copied?.shapes.forEach((s) => s.piece?.free());
    copied = {
      token: `${Date.now().toString(36)}-${Math.random().toString(36).slice(2)}`,
      from: this.id, size: this.m.size, shapes,
      slide: one ? null : clone(this.slide), layout: this.layouts[this.slide.layout]?.name,
    };
    // other programs get the text, or the picture
    const html = h('div', {}, h('span', { 'data-offsed-copy': copied.token }));
    const lines = [];
    for (const { sh } of shapes) {
      for (const { holder } of textsOf(sh)) {
        const doc = schema.nodeFromJSON(holder.text.doc);
        if (!doc.textContent) continue;
        html.append(clipboardSerializer.serializeFragment(doc.content));
        lines.push(doc.textBetween(0, doc.content.size, '\n', '\n'));
      }
    }
    const img = one?.kind === 'pic' && !lines.length && this.ed.media(one.img);
    if (img && img.length < 3e6 && SHOWS.test(this.ed.media_type(one.img))) {
      let bytes = '';
      for (let i = 0; i < img.length; i += 8192) bytes += String.fromCharCode(...img.subarray(i, i + 8192));
      html.append(h('img', { src: `data:${this.ed.media_type(one.img)};base64,${btoa(bytes)}` }));
    }
    e.clipboardData.setData('text/html', html.innerHTML);
    e.clipboardData.setData('text/plain', lines.join('\n'));
    if (e.type === 'cut') {
      if (one) this.deleteShape();
      else this.removeSlide();
    }
  }

  // The shape as one of this file, for a slide with this layout.
  settle({ sh, piece, picture }, layout) {
    let s = clone(sh);
    const elsewhere = copied.from !== this.id;
    if (piece) {
      const key = this.ed.add_piece(piece);
      // in another file it takes on the colours and fonts of that one
      const own = (elsewhere || s.ph) && JSON.parse(this.ed.piece_model(key, layout));
      if (own) {
        for (const { path, holder } of textsOf(s)) {
          const to = holder.textChanged && textAt(own, path);
          if (to) Object.assign(to, { textChanged: true, text: { ...to.text, doc: holder.text.doc } });
        }
        if (own.table) {
          own.table.cols = s.table.cols;
          own.table.rows.forEach((r, i) => { r.h = s.table.rows[i].h; });
        }
        s = Object.assign(own, { x: s.x, y: s.y, w: s.w, h: s.h });
      }
      Object.assign(s, { piece: key, moved: true });
      delete s.n;
    } else if (elsewhere && picture) {
      s.img = this.ed.add_image(picture.bytes, picture.ext);
    }
    delete s.ph;
    if (elsewhere) { // slides of another size
      s.x += Math.round((this.m.size.cx - copied.size.cx) / 2);
      s.y += Math.round((this.m.size.cy - copied.size.cy) / 2);
    }
    return s;
  }

  // Puts a shape on the slide, a little aside if there is one at the same place already.
  put(shape) {
    const s = this.settle(shape, this.slide.layout);
    const near = (a, b) => Math.abs(a - b) < 12700;
    while (this.slide.shapes.some((o) => near(o.x, s.x) && near(o.y, s.y))) { s.x += 14 * 12700; s.y += 14 * 12700; }
    this.remember();
    this.slide.shapes.push(s);
    this.sel = this.slide.shapes.length - 1;
    this.touched();
    this.draw();
    this.refreshThumb();
  }

  pasteOwn() {
    this.stopEdit();
    if (!copied.slide) {
      if (this.slide) for (const s of copied.shapes) this.put(s);
      return;
    }
    let slide = clone(copied.slide);
    if (copied.from === this.id) {
      slide.key = this.ed.duplicate_slide(slide.key);
    } else {
      // a slide with the layout of the same name, or without any, and all the shapes
      const named = (name) => this.m.layouts.find((l) => l.name === name);
      const { key } = named(copied.layout) || named('Blank') || this.m.layouts[0];
      const { hidden } = slide;
      slide = { ...JSON.parse(this.ed.new_slide(key)), hidden };
      slide.shapes = copied.shapes.map((s) => this.settle(s, key));
    }
    this.remember();
    this.m.slides.splice(this.cur + 1, 0, slide);
    this.renderThumbs();
    this.go(this.cur + 1);
    this.inList = true;
    this.touched();
  }

  // A copy of the shape that is selected beside it, without the clipboard.
  double() {
    const was = copied;
    const taken = this.take(this.slide.shapes[this.sel]);
    copied = { from: this.id, size: this.m.size };
    if (taken) this.put(taken);
    taken?.piece?.free();
    copied = was;
  }

  // ------------------------------------------------------------ keys

  key(e) {
    if (!this.root.isConnected || e.defaultPrevented) return;
    if (document.querySelector('.scrim, .show')) return;
    const mod = e.ctrlKey || e.metaKey;
    if (this.editing) return;
    const inField = /^(INPUT|SELECT|TEXTAREA)$/.test(document.activeElement?.tagName);
    if (inField) return;
    if (mod && e.key.toLowerCase() === 'z') { e.preventDefault(); this.undo(); return; }
    if (mod && e.key.toLowerCase() === 'y') { e.preventDefault(); this.redo(); return; }
    if (e.key === 'F5') { e.preventDefault(); this.present(); return; }
    if (mod && e.key.toLowerCase() === 'd') { e.preventDefault(); if (this.sel >= 0) this.double(); else this.duplicate(); return; }
    if (this.sel >= 0) {
      const sh = this.slide.shapes[this.sel];
      if (e.key === 'Delete' || e.key === 'Backspace') { e.preventDefault(); this.deleteShape(); return; }
      if (e.key === 'Escape') { this.sel = -1; this.markSel(); return; }
      if (e.key === 'Enter' && sh && textsOf(sh).length) { e.preventDefault(); this.startEdit(this.sel, textsOf(sh)[0].path); return; }
      const step = (e.shiftKey ? 10 : 1) * 12700 * 4;
      const d = { ArrowLeft: [-step, 0], ArrowRight: [step, 0], ArrowUp: [0, -step], ArrowDown: [0, step] }[e.key];
      if (d && sh && !sh.locked) {
        e.preventDefault();
        this.remember();
        sh.x += d[0];
        sh.y += d[1];
        sh.moved = true;
        this.touched();
        this.draw();
        this.refreshThumb();
      }
      return;
    }
    if (this.inList && ['Delete', 'Backspace'].includes(e.key)) { e.preventDefault(); this.removeSlide(); return; }
    if (['PageDown', 'ArrowDown', 'ArrowRight'].includes(e.key)) { e.preventDefault(); this.go(this.cur + 1); }
    if (['PageUp', 'ArrowUp', 'ArrowLeft'].includes(e.key)) { e.preventDefault(); this.go(this.cur - 1); }
  }

  // ------------------------------------------------------------ slide show

  present() {
    this.stopEdit();
    const order = this.m.slides.map((s, i) => i).filter((i) => !this.m.slides[i].hidden);
    if (!order.length) return;
    let at = Math.max(0, order.indexOf(this.cur));
    const slide = h('div', { class: 'slide' });
    const show = h('div', { class: 'show', tabindex: '0' }, slide, h('div', { class: 'show-hint' }, t('exitShow')));
    const draw = () => {
      this.drawSlide(slide, this.m.slides[order[at]], false);
      const s = Math.min(window.innerWidth / this.W, window.innerHeight / this.H);
      slide.style.zoom = s;
    };
    const close = () => {
      document.removeEventListener('keydown', keys, true);
      window.removeEventListener('resize', draw);
      if (document.fullscreenElement) document.exitFullscreen().catch(() => {});
      show.remove();
      this.go(order[Math.min(at, order.length - 1)]);
    };
    const next = (d) => {
      at += d;
      if (at >= order.length) { close(); return; }
      at = Math.max(0, at);
      draw();
    };
    const keys = (e) => {
      e.stopPropagation();
      if (e.key === 'Escape') { e.preventDefault(); close(); } else if ([' ', 'Enter', 'ArrowRight', 'ArrowDown', 'PageDown', 'n'].includes(e.key)) { e.preventDefault(); next(1); } else if (['ArrowLeft', 'ArrowUp', 'PageUp', 'Backspace', 'p'].includes(e.key)) { e.preventDefault(); next(-1); }
    };
    show.addEventListener('click', () => next(1));
    show.addEventListener('contextmenu', (e) => { e.preventDefault(); next(-1); });
    document.addEventListener('keydown', keys, true);
    window.addEventListener('resize', draw);
    document.body.append(show);
    show.requestFullscreen?.().catch(() => {});
    draw();
    show.focus();
  }

  // ------------------------------------------------------------ printing

  // Slides on paper, or in a PDF: one on a page of its own size, or several on A4.
  async print(name, perPage = 1) {
    this.keepTyped();
    const slides = this.m.slides.filter((s) => !s.hidden).map((s) => {
      const el = h('div', { class: 'slide' });
      this.drawSlide(el, s, false);
      return el;
    });
    if (perPage === 1) {
      const css = `@page { size: ${this.W}px ${this.H}px; margin: 0; }
        #print .slide { break-after: page; break-inside: avoid; }
        #print .slide:last-child { break-after: auto; }`;
      return printNodes(slides, SHOWN + css, name);
    }
    const cols = perPage > 2 ? 2 : 1;
    const rows = perPage / cols;
    const [w, hh] = [180 * MM, 267 * MM]; // A4 without its margins
    const zoom = Math.min((w / cols - 12) / this.W, (hh / rows - 20) / this.H);
    const pages = [];
    slides.forEach((s, i) => {
      if (i % perPage === 0) pages.push(h('div', { class: 'handout' }));
      s.style.zoom = zoom;
      pages.at(-1).append(s);
    });
    const css = `@page { size: A4; margin: 15mm; }
      #print .handout { display: grid; grid-template-columns: repeat(${cols}, 1fr); grid-template-rows: repeat(${rows}, ${hh / rows - 1}px); place-items: center; break-after: page; }
      #print .handout:last-child { break-after: auto; }
      #print .slide { outline: 1px solid #999; }`;
    return printNodes(pages, SHOWN + css, name);
  }

  // ------------------------------------------------------------ saving

  edits() {
    this.keepTyped();
    return {
      slides: this.m.slides.map((s) => ({
        key: s.key,
        hidden: !!s.hidden,
        shapes: s.shapes.map((sh) => (sh.new
          ? { new: true, kind: sh.kind === 'pic' ? 'pic' : 'text', x: sh.x, y: sh.y, w: sh.w, h: sh.h, img: sh.img, doc: sh.text?.doc }
          : { n: sh.n, piece: sh.piece, moved: !!sh.moved, x: sh.x, y: sh.y, w: sh.w, h: sh.h, texts: textsOf(sh).filter((x) => x.holder.textChanged).map((x) => ({ path: x.path, doc: x.holder.text.doc })) })),
      })),
    };
  }

  save() {
    return this.ed.save(JSON.stringify(this.edits()));
  }

  markSaved() {
    this.dirty = false;
  }
}
