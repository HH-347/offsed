// Printing a sheet: a plain table, split into pieces that fit the paper, which
// the browser puts on pages.
import { PAPER, MM, printNodes } from './print.js';

// The engine draws rows and columns larger than Excel prints them.
const colPx = (w) => (w > 0 ? (w / 9) * 7 + 5 : 0);
const rowPx = (h) => (h / 1.5625) * (4 / 3);

const LINE = {
  thin: '1px solid', medium: '2px solid', thick: '3px solid', double: '3px double', dotted: '1px dotted', hair: '1px dotted',
  mediumdashed: '2px dashed', mediumdashdot: '2px dashed', mediumdashdotdot: '2px dashed', slantdashdot: '2px dashed',
};
const esc = (s) => s.replace(/[&<>"]/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;' })[c]);
const cssString = (s) => `"${s.replace(/[\\"]/g, '\\$&').replace(/\n/g, '\\A ')}"`;

const colNumber = (name) => [...name].reduce((n, c) => n * 26 + c.charCodeAt(0) - 64, 0);
// `Sheet!$A$1:$G$24,Sheet!$A$30:$G$40` as areas; `$1:$2` as rows.
function areasOf(formula) {
  const areas = [];
  for (const m of formula.matchAll(/\$?([A-Z]{1,3})\$?(\d+)(?::\$?([A-Z]{1,3})\$?(\d+))?(?=$|,)/g)) {
    areas.push({ r1: Number(m[2]), c1: colNumber(m[1]), r2: Number(m[4] || m[2]), c2: colNumber(m[3] || m[1]) });
  }
  return areas;
}

// What is printed, and how, unless the person says something else.
export function printSetup(book) {
  const m = book.model;
  const sheet = m.getSelectedSheet();
  const props = m.getWorksheetsProperties()[sheet];
  const file = book.original.info.pages?.find((p) => p.sheet_id === props.sheet_id) || {};
  const name = (n) => m.getDefinedNameList().find((d) => d.scope === sheet && d.name.toLowerCase() === n)?.formula || '';
  const [lastRow, lastColumn] = m.getUsedArea(sheet);
  let areas = areasOf(name('_xlnm.print_area')).map((a) => ({ ...a, r2: Math.min(a.r2, Math.max(lastRow, a.r1)), c2: Math.min(a.c2, Math.max(lastColumn, a.c1)) }));
  if (!areas.length) areas = lastRow ? [{ r1: 1, c1: 1, r2: lastRow, c2: lastColumn }] : [];
  const rows = /\$?(\d+):\$?(\d+)(?=$|,)/.exec(name('_xlnm.print_titles'));
  const wide = areas.some((a) => widthOf(m, sheet, a) > (210 - 36) * MM * 1.6);
  return {
    sheet, areas, name: props.name, file,
    // rows that are on top of every page
    top: rows ? [Number(rows[1]), Number(rows[2])] : null,
    landscape: file.landscape ?? wide,
    paper: PAPER[file.paper] ? file.paper : /^en-(US|CA|PH)|^es-(MX|CO|CL)/.test(navigator.language) ? 1 : 9,
    fit: file.fit_width ? true : file.scale == null || file.scale === 100,
    scale: (file.scale || 100) / 100,
  };
}

const widthOf = (m, sheet, a) => {
  let w = 0;
  for (let c = a.c1; c <= a.c2; c++) w += colPx(m.getColumnWidth(sheet, c));
  return w;
};

export function printSheet(book, setup, name) {
  const m = book.model;
  const { sheet, file } = setup;
  const [, w, h] = PAPER[setup.paper];
  const [pageW, pageH] = setup.landscape ? [h, w] : [w, h];
  const inch = 25.4;
  const [left, right, top, bottom] = (file.margins || [0.7, 0.7, 0.75, 0.75]).map((v) => Math.min(v * inch, 60));
  const room = (pageW - left - right) * MM;

  const classes = new Map(); // the look of cells, each once
  const classOf = (css) => {
    if (!classes.has(css)) classes.set(css, `c${classes.size}`);
    return classes.get(css);
  };
  const color = (c) => { try { return c == null ? '' : m.resolveColor(c) || ''; } catch { return ''; } };
  const measure = document.createElement('canvas').getContext('2d');

  const merged = m.getMergedCells(sheet);
  const anchors = new Map(merged.map((x) => [`${x.row}-${x.column}`, x]));
  const covered = new Set();
  for (const x of merged) {
    for (let r = x.row; r < x.row + x.height; r++) for (let c = x.column; c < x.column + x.width; c++) if (r !== x.row || c !== x.column) covered.add(`${r}-${c}`);
  }

  const cell = (r, c, a, widths) => {
    if (covered.has(`${r}-${c}`)) return '';
    const { style, data_bar: bar } = m.getCellStyle(sheet, r, c);
    const { text, color: ofNumber } = m.getFormattedCell(sheet, r, c); // [Red]
    const x = anchors.get(`${r}-${c}`);
    const span = x ? [Math.min(x.height, a.r2 - r + 1), Math.min(x.width, a.c2 - c + 1)] : [1, 1];
    let width = 0;
    for (let k = 0; k < span[1]; k++) width += widths[c + k - a.c1];
    const f = style.font;
    const css = [`font:${f.i ? 'italic ' : ''}${f.b ? '700 ' : ''}${f.sz}pt/1.2 ${cssString(f.name || 'Calibri')},var(--doc-fallback)`];
    const line = [f.u && 'underline', f.strike && 'line-through'].filter(Boolean).join(' ');
    if (line) css.push(`text-decoration:${line}`);
    const ink = ofNumber || color(f.color);
    if (ink && !/^#000(000)?$/i.test(ink)) css.push(`color:${ink}`);
    const fill = color(style.fill.color);
    if (fill) css.push(`background:${fill}`);
    for (const side of ['left', 'right', 'top', 'bottom']) {
      const b = style.border[side];
      if (b) css.push(`border-${side}:${LINE[b.style] || '1px dashed'} ${color(b.color) || '#000'}`);
    }
    const kind = m.getCellType(sheet, r, c); // 1 number, 2 text, 4 TRUE or FALSE, 16 error
    const al = style.alignment || {};
    const align = { left: 'left', center: 'center', right: 'right', justify: 'justify', fill: 'left', distributed: 'center' }[al.horizontal] || (kind === 1 ? 'right' : kind === 2 ? 'left' : 'center');
    if (align !== 'left') css.push(`text-align:${align}`);
    const across = al.horizontal === 'centerContinuous' || al.horizontal === 'center_continuous';
    if (across) css.push('text-align:center');
    css.push(`vertical-align:${{ top: 'top', center: 'middle' }[al.vertical] || 'bottom'}`);
    let shown = text;
    if (al.wrap_text || text.includes('\n')) css.push('white-space:pre-wrap;overflow-wrap:anywhere');
    else if (text) {
      measure.font = `${f.b ? '700 ' : ''}${f.sz}pt ${cssString(f.name || 'Calibri')}, sans-serif`;
      const need = measure.measureText(text).width;
      if (need > width - 5) {
        if (kind === 1) {
          // part of a number would look like another number
          shown = '#'.repeat(Math.max(1, Math.floor((width - 6) / measure.measureText('#').width)));
        } else {
          // text goes over empty neighbours, as on the screen
          const empty = (k) => k >= a.c1 && k <= a.c2 && !covered.has(`${r}-${k}`) && m.getFormattedCellValue(sheet, r, k) === '';
          const free = align === 'right' ? empty(c - 1) : align === 'center' ? empty(c - 1) && empty(c + 1) : empty(c + span[1]);
          if (!free) css.push('overflow:hidden');
        }
      }
    }
    let inner = bar && !bar.show_value ? '' : esc(shown);
    if (bar) {
      // a bar goes from the axis to the value, in parts of the width
      const [value, axis] = [bar.value, bar.axis_position].map((v) => Math.min(1, Math.max(0, v || 0)) * 100);
      inner = `<i style="left:${Math.min(value, axis)}%;width:${Math.abs(value - axis)}%;background:${color(value >= axis ? bar.positive_color : bar.negative_color)}"></i>${inner}`;
    }
    return `<td class="${classOf(css.join(';'))}"${span[0] > 1 ? ` rowspan="${span[0]}"` : ''}${span[1] > 1 ? ` colspan="${span[1]}"` : ''}>${inner}</td>`;
  };

  const tables = [];
  for (const area of setup.areas) {
    const total = widthOf(m, sheet, area);
    if (!total) continue;
    const zoom = setup.fit ? Math.min(1, room / total) : setup.scale;
    // columns that do not fit go on pages of their own
    const pieces = [];
    let from = area.c1;
    let sum = 0;
    for (let c = area.c1; c <= area.c2; c++) {
      const cw = colPx(m.getColumnWidth(sheet, c));
      if (sum && (sum + cw) * zoom > room + 1) { pieces.push([from, c - 1]); from = c; sum = 0; }
      sum += cw;
    }
    pieces.push([from, area.c2]);
    for (const [c1, c2] of pieces) {
      const a = { ...area, c1, c2 };
      const widths = [];
      for (let c = c1; c <= c2; c++) widths.push(colPx(m.getColumnWidth(sheet, c)));
      const row = (r) => {
        const rh = m.getRowHeight(sheet, r);
        if (rh === 0) return ''; // hidden, by a filter for example
        const cells = [];
        for (let c = c1; c <= c2; c++) if (widths[c - c1] || anchors.has(`${r}-${c}`)) cells.push(cell(r, c, a, widths));
        return `<tr style="height:${rowPx(rh).toFixed(1)}px">${cells.join('')}</tr>`;
      };
      const rows = (r1, r2) => { let s = ''; for (let r = r1; r <= r2; r++) s += row(r); return s; };
      const [t1, t2] = setup.top || [0, 0];
      const repeat = setup.top && t1 <= area.r2;
      const head = repeat ? rows(t1, t2) : '';
      const body = repeat
        ? (t1 > area.r1 ? rows(area.r1, t1 - 1) : '') + rows(Math.max(t2 + 1, area.r1), area.r2)
        : rows(area.r1, area.r2);
      const table = document.createElement('table');
      table.className = file.grid_lines ? 'grid' : '';
      table.style.cssText = `width:${widths.reduce((x, y) => x + y, 0)}px;zoom:${zoom}`;
      table.innerHTML = `<colgroup>${widths.filter((x) => x).map((x) => `<col style="width:${x}px">`).join('')}</colgroup>${head ? `<thead>${head}</thead>` : ''}<tbody>${body}</tbody>`;
      tables.push(table);
    }
  }

  const css = [
    `@page { size: ${pageW}mm ${pageH}mm; margin: ${top}mm ${right}mm ${bottom}mm ${left}mm; ${marginText('top', file.header, setup.name, name)} ${marginText('bottom', file.footer, setup.name, name)} }`,
    `#print { color: #000; -webkit-print-color-adjust: exact; print-color-adjust: exact; }`,
    `#print table { border-collapse: collapse; table-layout: fixed; ${file.centered ? 'margin: 0 auto;' : ''} }`,
    '#print table + table { break-before: page; }',
    '#print tr { break-inside: avoid; }',
    '#print td { position: relative; padding: 0 2px; white-space: pre; overflow: visible; }',
    '#print td i { position: absolute; z-index: -1; top: 1px; bottom: 1px; opacity: 0.6; }',
    '#print .grid td { border: 1px solid #bbb; }',
    ...[...classes].map(([c, n]) => `#print .${n} { ${c} }`),
  ].join('\n');
  return printNodes(tables, css, name);
}

// Excel's header and footer: &L, &C and &R say where, &P is the page, and so on.
function marginText(edge, code, sheet, file) {
  if (!code) return '';
  const parts = { L: '', C: '', R: '' };
  let at = 'C';
  const now = new Date();
  const lit = (s) => { parts[at] += `${cssString(s)} `; };
  const re = /&(?:([LCR])|(P)|(N)|(D)|(T)|(F)|(A)|(&)|"[^"]*"|K[0-9A-F]{6}|K\d{2}[+-]\d{3}|\d+|[A-Z])|([^&]+)/gi;
  for (const [, where, page, pages, date, time, fileName, tab, and, text] of code.matchAll(re)) {
    if (where) at = where.toUpperCase();
    else if (page) parts[at] += 'counter(page) ';
    else if (pages) parts[at] += 'counter(pages) ';
    else if (date) lit(now.toLocaleDateString());
    else if (time) lit(now.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' }));
    else if (fileName) lit(file);
    else if (tab) lit(sheet);
    else if (and) lit('&');
    else if (text) lit(text);
  }
  return Object.entries({ left: parts.L, center: parts.C, right: parts.R })
    .filter(([, v]) => v)
    .map(([k, v]) => `@${edge}-${k} { content: ${v}; font: 9pt var(--doc-fallback); white-space: pre; }`).join(' ');
}
