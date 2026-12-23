// CSV files: text with a value between commas (or semicolons, or tabs). They come
// without saying how they are encoded; Excel in China writes GBK.

const HAN = /\p{Script=Han}/u;

// The text of a file, and how it was encoded.
export function decode(bytes) {
  const starts = (...b) => b.every((x, i) => bytes[i] === x);
  if (starts(0xef, 0xbb, 0xbf)) return { text: new TextDecoder().decode(bytes), encoding: 'utf-8', bom: true };
  if (starts(0xff, 0xfe)) return { text: new TextDecoder('utf-16le').decode(bytes), encoding: 'utf-16le', bom: true };
  if (starts(0xfe, 0xff)) return { text: new TextDecoder('utf-16be').decode(bytes), encoding: 'utf-16be', bom: true };
  for (const encoding of ['utf-8', 'gb18030']) {
    try {
      const text = new TextDecoder(encoding, { fatal: true }).decode(bytes);
      // (nearly any text in a western language can be read as GBK, into rare characters)
      if (encoding === 'utf-8' || looksChinese(text)) return { text, encoding, bom: false };
    } catch { /* not that */ }
  }
  return { text: new TextDecoder('windows-1252').decode(bytes), encoding: 'windows-1252', bom: false };
}

// Real Chinese text is mostly made of the characters at the start of the GB2312
// list, which are sorted by how they sound; the others are sorted by how they look.
let common = null;
function looksChinese(text) {
  if (!common) {
    const list = new Uint8Array((0xd7 - 0xb0 + 1) * 94 * 2);
    let i = 0;
    for (let a = 0xb0; a <= 0xd7; a++) for (let b = 0xa1; b <= 0xfe; b++) { list[i++] = a; list[i++] = b; }
    common = new Set(new TextDecoder('gb18030').decode(list));
  }
  let known = 0;
  let all = 0;
  for (const c of text.slice(0, 20000)) if (HAN.test(c)) { all++; if (common.has(c)) known++; }
  return all > 0 && known / all > 0.8;
}

// What separates the values: what the first lines have most of, outside quotes.
export function separator(text) {
  const plain = text.slice(0, 20000).replace(/"(?:[^"]|"")*"/g, '');
  const lines = plain.split(/\r\n|\r|\n/).filter((l) => l).slice(0, 20);
  let best = ',';
  let most = 0;
  for (const s of [',', '\t', ';']) {
    const counts = lines.map((l) => l.split(s).length - 1);
    const score = Math.min(...counts) * 1000 + counts.reduce((a, b) => a + b, 0);
    if (score > most) { most = score; best = s; }
  }
  return best;
}

// The values, row by row.
export function parse(text, sep) {
  const rows = [];
  let row = [];
  let i = 0;
  const n = text.length;
  while (i <= n) {
    let value;
    if (text[i] === '"') {
      value = '';
      i++;
      while (i < n) {
        const q = text.indexOf('"', i);
        if (q < 0) { value += text.slice(i); i = n; break; }
        value += text.slice(i, q);
        i = q + 1;
        if (text[i] !== '"') break;
        value += '"';
        i++;
      }
      // (what comes between the quote and the separator does not belong there; it is kept)
      const from = i;
      while (i < n && text[i] !== sep && text[i] !== '\n' && text[i] !== '\r') i++;
      value += text.slice(from, i);
    } else {
      const from = i;
      while (i < n && text[i] !== sep && text[i] !== '\n' && text[i] !== '\r') i++;
      value = text.slice(from, i);
    }
    row.push(value);
    if (i < n && text[i] === sep) { i++; if (i === n) { row.push(''); break; } continue; }
    rows.push(row);
    row = [];
    if (i >= n) break;
    i += text[i] === '\r' && text[i + 1] === '\n' ? 2 : 1;
    if (i >= n) break; // the last line ends with a line break
  }
  if (row.length) rows.push(row);
  return rows;
}

export function write(rows, sep, newline) {
  const special = new RegExp(`["\\r\\n${sep === '\t' ? '\\t' : sep}]|^\\s|\\s$`);
  return rows.map((r) => r.map((v) => (special.test(v) ? `"${v.replace(/"/g, '""')}"` : v)).join(sep) + newline).join('');
}

// The bytes of a text, encoded as it was. Characters that the old encoding does
// not have make it UTF-8 with a mark, which Excel understands.
export function encode(text, { encoding, bom }) {
  const utf8 = (mark) => {
    const b = new TextEncoder().encode(text);
    return mark ? new Uint8Array([0xef, 0xbb, 0xbf, ...b]) : b;
  };
  if (encoding === 'utf-8') return utf8(bom);
  if (encoding === 'utf-16le' || encoding === 'utf-16be') {
    const out = new Uint8Array(2 + text.length * 2);
    const view = new DataView(out.buffer);
    const little = encoding === 'utf-16le';
    view.setUint16(0, 0xfeff, little);
    for (let i = 0; i < text.length; i++) view.setUint16(2 + i * 2, text.charCodeAt(i), little);
    return out;
  }
  const table = tableOf(encoding);
  const out = [];
  for (const c of text) {
    const code = c.codePointAt(0);
    if (code < 0x80) { out.push(code); continue; }
    const b = table.get(c);
    if (!b) return utf8(true);
    out.push(...b);
  }
  return new Uint8Array(out);
}

// How an encoding with one or two bytes writes its characters: the browser only
// knows how to read them, so everything is read once.
const tables = new Map();
function tableOf(encoding) {
  if (tables.has(encoding)) return tables.get(encoding);
  const table = new Map();
  const decoder = new TextDecoder(encoding);
  const add = (...b) => {
    const c = decoder.decode(new Uint8Array(b));
    if ([...c].length === 1 && c !== '�' && !table.has(c)) table.set(c, b);
  };
  if (encoding === 'windows-1252') for (let a = 0x80; a <= 0xff; a++) add(a);
  else for (let a = 0x81; a <= 0xfe; a++) for (let b = 0x40; b <= 0xfe; b++) if (b !== 0x7f) add(a, b);
  tables.set(encoding, table);
  return table;
}

// How a value is typed into a cell so that it stays what it is: numbers become
// numbers, but not those that would lose digits, and nothing becomes a formula.
export function typed(value) {
  if (/^[=@]/.test(value) || /^[+-](?![\d.])/.test(value) || /^[+-]?0\d/.test(value) || /^'/.test(value)) return `'${value}`;
  return value;
}
