// Toolbar icons: 20×20, drawn with the current text colour.
const P = {
  new: '<path d="M5 2.5h6.5L15 6v11.5H5z"/><path d="M11.5 2.5V6H15"/><path d="M10 9v6M7 12h6"/>',
  open: '<path d="M2.5 5.5v10h13l2-7H6.5l-2 7"/><path d="M2.5 5.5v-2h5l1.5 2h6v3"/>',
  save: '<path d="M4 3.5h9.5l2.5 2.5v10.5H4z"/><path d="M7 3.5v4h6v-4"/><path d="M7 16.5v-5h6v5"/>',
  saveAs: '<path d="M3.5 3.5h8l2.5 2.5v3"/><path d="M3.5 3.5v13h5"/><path d="M6.5 3.5v3.5h5"/><path d="M11 17.5l1-3 5-5 2 2-5 5z"/>',
  print: '<path d="M6 8V3.5h8V8"/><path d="M6 14H3.5V8h13v6H14"/><path d="M6 11.5h8v5H6z"/>',
  undo: '<path d="M7.5 5L4 8.5 7.5 12"/><path d="M4 8.5h7.5a4 4 0 0 1 0 8H9"/>',
  redo: '<path d="M12.5 5L16 8.5 12.5 12"/><path d="M16 8.5H8.5a4 4 0 0 0 0 8H11"/>',
  grow: '<path d="M3 16l4-11h1l4 11M4.5 12h6"/><path d="M14 8l2.5-3L19 8"/>',
  shrink: '<path d="M3 16l4-11h1l4 11M4.5 12h6"/><path d="M14 5l2.5 3L19 5"/>',
  clear: '<path d="M4 16l4-11h1l2 5.5"/><path d="M5.5 12H9"/><path d="M12.5 12.5l5 5M17.5 12.5l-5 5"/>',
  color: '<path d="M6 13L9.5 3.5h1L14 13M7.2 10h5.6"/>',
  highlight: '<path d="M6 12.5l7.5-7.5 2.5 2.5-7.5 7.5H6z"/><path d="M11.5 7l2.5 2.5"/>',
  alignLeft: '<path d="M3 4.5h14M3 8.5h9M3 12.5h14M3 16.5h9"/>',
  alignCenter: '<path d="M3 4.5h14M5.5 8.5h9M3 12.5h14M5.5 16.5h9"/>',
  alignRight: '<path d="M3 4.5h14M8 8.5h9M3 12.5h14M8 16.5h9"/>',
  justify: '<path d="M3 4.5h14M3 8.5h14M3 12.5h14M3 16.5h14"/>',
  bullets: '<circle cx="4.5" cy="5.5" r="1.1" fill="currentColor" stroke="none"/><circle cx="4.5" cy="10" r="1.1" fill="currentColor" stroke="none"/><circle cx="4.5" cy="14.5" r="1.1" fill="currentColor" stroke="none"/><path d="M8 5.5h9M8 10h9M8 14.5h9"/>',
  numbering: '<path d="M3.5 4l1.2-.8V8"/><path d="M3.3 12.3c.2-.7 2.4-.9 2.2.5-.1.8-2.2 1.9-2.2 3.2h2.4"/><path d="M8.5 5.5h8.5M8.5 10h8.5M8.5 14.5h8.5"/>',
  outdent: '<path d="M3 4.5h14M9 8.5h8M9 12.5h8M3 16.5h14"/><path d="M6.5 8L4 10.5 6.5 13"/>',
  indent: '<path d="M3 4.5h14M9 8.5h8M9 12.5h8M3 16.5h14"/><path d="M3.5 8L6 10.5 3.5 13"/>',
  firstLine: '<path d="M8 4.5h9M3 8.5h14M3 12.5h14M3 16.5h10"/><path d="M3 2.5v4"/>',
  lineSpacing: '<path d="M9 4.5h8M9 8.5h8M9 12.5h8M9 16.5h8"/><path d="M5 3v14M3 5l2-2 2 2M3 15l2 2 2-2"/>',
  image: '<rect x="2.5" y="4" width="15" height="12" rx="1"/><circle cx="7" cy="8" r="1.4"/><path d="M3 15l4.5-4.5 3 3 2-2 5 5"/>',
  table: '<rect x="2.5" y="3.5" width="15" height="13" rx="1"/><path d="M2.5 8h15M2.5 12.3h15M7.5 3.5v13M12.5 3.5v13"/>',
  pageBreak: '<path d="M5 2.5v5h10v-5"/><path d="M5 17.5v-5h10v5"/><path d="M2.5 10h2M7 10h2M11 10h2M15.5 10h2"/>',
  pageSetup: '<path d="M4.5 2.5h11v15h-11z"/><path d="M7.5 2.5v15M12.5 2.5v15M4.5 5.5h11M4.5 14.5h11" stroke-width="1"/>',
  headFoot: '<path d="M4.5 2.5h11v15h-11z"/><path d="M7 5h6M7 15h6"/><path d="M4.5 7.5h11M4.5 12.5h11" stroke-width="1" stroke-dasharray="1.5 1.5"/>',
  link: '<path d="M8.5 11.5a3 3 0 0 0 4.2 0l3-3a3 3 0 0 0-4.2-4.2l-1 1"/><path d="M11.5 8.5a3 3 0 0 0-4.2 0l-3 3a3 3 0 0 0 4.2 4.2l1-1"/>',
  find: '<circle cx="8.5" cy="8.5" r="5"/><path d="M12.2 12.2l5 5"/>',
  chevron: '<path d="M5.5 8l4.5 4.5L14.5 8"/>',
  close: '<path d="M5 5l10 10M15 5L5 15"/>',
  up: '<path d="M5.5 12.5L10 8l4.5 4.5"/>',
  down: '<path d="M5.5 8l4.5 4.5L14.5 8"/>',
  rowAbove: '<rect x="2.5" y="9.5" width="15" height="8" rx="1"/><path d="M2.5 13.5h15M10 2v6M7 5h6"/>',
  rowBelow: '<rect x="2.5" y="2.5" width="15" height="8" rx="1"/><path d="M2.5 6.5h15M10 12v6M7 15h6"/>',
  colLeft: '<rect x="9.5" y="2.5" width="8" height="15" rx="1"/><path d="M13.5 2.5v15M2 10h6M5 7v6"/>',
  colRight: '<rect x="2.5" y="2.5" width="8" height="15" rx="1"/><path d="M6.5 2.5v15M12 10h6M15 7v6"/>',
  delRow: '<rect x="2.5" y="6" width="15" height="8" rx="1"/><path d="M7.5 8l5 4M12.5 8l-5 4"/>',
  delCol: '<rect x="6" y="2.5" width="8" height="15" rx="1"/><path d="M8 7.5l4 5M12 7.5l-4 5"/>',
  delTable: '<rect x="2.5" y="3.5" width="15" height="13" rx="1"/><path d="M6.5 7.5l7 5M13.5 7.5l-7 5"/>',
  zoomIn: '<path d="M5 10h10M10 5v10"/>',
  zoomOut: '<path d="M5 10h10"/>',
  more: '<circle cx="4.5" cy="10" r="1.2" fill="currentColor" stroke="none"/><circle cx="10" cy="10" r="1.2" fill="currentColor" stroke="none"/><circle cx="15.5" cy="10" r="1.2" fill="currentColor" stroke="none"/>',
  home: '<path d="M3 9.5L10 3.5l7 6"/><path d="M5 8v8.5h10V8"/>',
  copy: '<rect x="6.5" y="6.5" width="10" height="10" rx="1.5"/><path d="M13.5 6.5V4.5a1 1 0 0 0-1-1h-8a1 1 0 0 0-1 1v8a1 1 0 0 0 1 1h2"/>',
  textbox: '<rect x="2.5" y="4" width="15" height="12" rx="1" stroke-dasharray="2 2"/><path d="M7 8h6M10 8v5"/>',
  play: '<path d="M6.5 4.5v11l9-5.5z"/>',
};

export function icon(name, cls = 'ic') {
  return `<svg class="${cls}" viewBox="0 0 20 20" width="20" height="20" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${P[name] || ''}</svg>`;
}

// The page-with-a-W mark used on the start screen and for the app.
export const WORD_MARK = '<svg viewBox="0 0 48 48" width="48" height="48" aria-hidden="true"><path d="M12 5h17l9 9v29H12z" fill="#fff" stroke="currentColor" stroke-width="2" stroke-linejoin="round"/><path d="M29 5v9h9" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"/><rect x="6" y="18" width="22" height="18" rx="2" fill="var(--word)"/><path d="M10 22l2.5 10 2.5-7 2.5 7 2.5-10" fill="none" stroke="#fff" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" transform="translate(1.5 0)"/></svg>';

// The same page mark for spreadsheets: a green tab with a grid.
export const EXCEL_MARK = '<svg viewBox="0 0 48 48" width="48" height="48" aria-hidden="true"><path d="M12 5h17l9 9v29H12z" fill="#fff" stroke="currentColor" stroke-width="2" stroke-linejoin="round"/><path d="M29 5v9h9" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"/><path d="M27 22h7M27 28h7M27 34h7" stroke="#1d6f42" stroke-width="2" stroke-linecap="round"/><rect x="6" y="18" width="22" height="18" rx="2" fill="#1d6f42"/><path d="M12 22l10 10M22 22L12 32" fill="none" stroke="#fff" stroke-width="2.4" stroke-linecap="round"/></svg>';

// PowerPoint: an orange tab with a slide.
export const PPT_MARK = '<svg viewBox="0 0 48 48" width="48" height="48" aria-hidden="true"><path d="M12 5h17l9 9v29H12z" fill="#fff" stroke="currentColor" stroke-width="2" stroke-linejoin="round"/><path d="M29 5v9h9" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round"/><rect x="26" y="22" width="9" height="12" rx="1" fill="none" stroke="#c43e1c" stroke-width="2"/><rect x="6" y="18" width="22" height="18" rx="2" fill="#c43e1c"/><path d="M13 32V22h4.5a3 3 0 0 1 0 6H13" fill="none" stroke="#fff" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round"/></svg>';
