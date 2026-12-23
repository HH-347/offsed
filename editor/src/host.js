// Opening and saving files: through the desktop app (Tauri) when it runs as
// the .exe, otherwise through the browser.

const MS = 'application/vnd.ms-';
const OX = 'application/vnd.openxmlformats-officedocument.';
// The files offsed opens and saves. `mode` is the editor for it.
export const TYPES = {
  docx: { mode: 'word', mime: `${OX}wordprocessingml.document`, zh: 'Word 文档', en: 'Word document' },
  docm: { mode: 'word', mime: `${MS}word.document.macroEnabled.12`, zh: '启用宏的 Word 文档', en: 'Word document with macros' },
  dotx: { mode: 'word', mime: `${OX}wordprocessingml.template`, zh: 'Word 模板', en: 'Word template' },
  dotm: { mode: 'word', mime: `${MS}word.template.macroEnabled.12`, zh: '启用宏的 Word 模板', en: 'Word template with macros' },
  xlsx: { mode: 'sheet', mime: `${OX}spreadsheetml.sheet`, zh: 'Excel 工作簿', en: 'Excel workbook' },
  xlsm: { mode: 'sheet', mime: `${MS}excel.sheet.macroEnabled.12`, zh: '启用宏的 Excel 工作簿', en: 'Excel workbook with macros' },
  xltx: { mode: 'sheet', mime: `${OX}spreadsheetml.template`, zh: 'Excel 模板', en: 'Excel template' },
  xltm: { mode: 'sheet', mime: `${MS}excel.template.macroEnabled.12`, zh: '启用宏的 Excel 模板', en: 'Excel template with macros' },
  csv: { mode: 'sheet', mime: 'text/csv', zh: 'CSV（只存内容）', en: 'CSV (values only)' },
  tsv: { mode: 'sheet', mime: 'text/tab-separated-values', zh: '制表符分隔的文本', en: 'Text between tabs' },
  pptx: { mode: 'deck', mime: `${OX}presentationml.presentation`, zh: 'PowerPoint 演示文稿', en: 'PowerPoint presentation' },
  pptm: { mode: 'deck', mime: `${MS}powerpoint.presentation.macroEnabled.12`, zh: '启用宏的 PowerPoint 演示文稿', en: 'PowerPoint presentation with macros' },
  ppsx: { mode: 'deck', mime: `${OX}presentationml.slideshow`, zh: 'PowerPoint 放映', en: 'PowerPoint show' },
  ppsm: { mode: 'deck', mime: `${MS}powerpoint.slideshow.macroEnabled.12`, zh: '启用宏的 PowerPoint 放映', en: 'PowerPoint show with macros' },
  potx: { mode: 'deck', mime: `${OX}presentationml.template`, zh: 'PowerPoint 模板', en: 'PowerPoint template' },
  potm: { mode: 'deck', mime: `${MS}powerpoint.template.macroEnabled.12`, zh: '启用宏的 PowerPoint 模板', en: 'PowerPoint template with macros' },
};
export const extOf = (name) => (/\.([^.\\/]+)$/.exec(name || '')?.[1] || '').toLowerCase();
const OPENS = Object.keys(TYPES);

const tauri = window.__TAURI__;

export const isDesktop = !!tauri?.core;

const baseName = (p) => p.split(/[\\/]/).pop();

// ---------------------------------------------------------------- desktop

const lang = () => (document.documentElement.lang.startsWith('zh') ? 'zh' : 'en');

const desktop = {
  kind: 'desktop',
  async pickOpen() {
    const path = await tauri.core.invoke('pick_open', { lang: lang() });
    return path ? this.read(path) : null;
  },
  async read(path) {
    const buf = await tauri.core.invoke('read_file', { path });
    return { name: baseName(path), path, bytes: new Uint8Array(buf) };
  },
  // Asks where a file goes. `types` are the endings to offer, the usual one first.
  async pickSave(name, types) {
    const path = await tauri.core.invoke('pick_save', { name, types: types.map((x) => [TYPES[x][lang()], x]) });
    return path ? { name: baseName(path), path } : null;
  },
  canWrite: (ref) => !!ref?.path,
  async write(ref, bytes) {
    await tauri.core.invoke('write_file', bytes, { headers: { path: encodeURIComponent(ref.path) } });
    return { name: baseName(ref.path), path: ref.path };
  },
  region: () => tauri.core.invoke('region'),
  openSite: () => tauri.core.invoke('open_site'),
  recovery: {
    keep: (meta, bytes) => tauri.core.invoke('recovery_keep', bytes, { headers: { meta: encodeURIComponent(JSON.stringify(meta)) } }),
    clear: () => tauri.core.invoke('recovery_clear'),
    list: () => tauri.core.invoke('recovery_list'),
    read: async (id) => new Uint8Array(await tauri.core.invoke('recovery_read', { id })),
    drop: (id) => tauri.core.invoke('recovery_drop', { id }),
  },
  async initialFile() {
    const path = await tauri.core.invoke('initial_file');
    return path ? this.read(path) : null;
  },
  setTitle(title) {
    tauri.core.invoke('set_title', { title }).catch(() => {});
  },
  // The window's close button: ask first when there are unsaved changes.
  onCloseRequest(ask) {
    let asking = false;
    tauri.event.listen('close-requested', async () => {
      if (asking) return;
      asking = true;
      try {
        if (await ask()) await tauri.core.invoke('quit');
      } finally {
        asking = false;
      }
    }).then(() => tauri.core.invoke('ready'));
  },
  onFileDrop(open) {
    tauri.event.listen('tauri://drag-drop', (e) => {
      const p = e.payload?.paths?.[0];
      if (p) open(p);
    });
  },
  canPrint: true,
  print() { window.print(); },
};

// ---------------------------------------------------------------- browser

function pickWithInput(endings) {
  return new Promise((resolve) => {
    const input = document.createElement('input');
    input.type = 'file';
    input.accept = endings;
    input.style.display = 'none';
    input.addEventListener('change', () => {
      resolve(input.files[0] || null);
      input.remove();
    });
    input.addEventListener('cancel', () => { resolve(null); input.remove(); });
    document.body.append(input);
    input.click();
  });
}

async function fromFile(file, handle) {
  return { name: file.name, handle, bytes: new Uint8Array(await file.arrayBuffer()) };
}

const canPick = typeof window.showOpenFilePicker === 'function' && window.self === window.top;
const accept = (types) => Object.fromEntries(types.map((x) => [TYPES[x].mime, [`.${x}`]]));
// inside Claude: its downloads ask the person where the file goes
const inClaude = typeof window.claude?.use === 'function';

const browser = {
  kind: 'browser',
  async pickOpen() {
    if (canPick) {
      try {
        const [handle] = await window.showOpenFilePicker({ types: [{ description: 'Office', accept: accept(OPENS) }], excludeAcceptAllOption: false });
        return fromFile(await handle.getFile(), handle);
      } catch (e) {
        if (e?.name === 'AbortError') return null;
      }
    }
    const file = await pickWithInput([...OPENS, 'doc', 'xls', 'ppt'].map((x) => `.${x}`).join(','));
    return file ? fromFile(file) : null;
  },
  fromFile,
  async pickSave(name, types) {
    if (canPick && !inClaude) {
      try {
        const handle = await window.showSaveFilePicker({
          suggestedName: name,
          types: types.map((x) => ({ description: TYPES[x][lang()], accept: accept([x]) })),
        });
        return { name: handle.name, handle };
      } catch (e) {
        if (e?.name === 'AbortError') return null;
      }
    }
    return { name, download: true }; // the browser puts it where downloads go
  },
  canWrite: (ref) => !!ref?.handle,
  async write(ref, bytes) {
    if (ref.handle) {
      if ((await ref.handle.requestPermission?.({ mode: 'readwrite' })) !== 'denied') {
        const w = await ref.handle.createWritable();
        await w.write(bytes);
        await w.close();
        return { name: ref.handle.name, handle: ref.handle };
      }
      throw Object.assign(new Error('not allowed'), { code: 'denied' });
    }
    const data = new Blob([bytes], { type: TYPES[extOf(ref.name)]?.mime || 'application/octet-stream' });
    if (inClaude) {
      const dl = await window.claude.use('downloads');
      if (!dl) throw Object.assign(new Error('downloads unavailable'), { code: 'unavailable' });
      await dl.save({ filename: ref.name, data });
      return { name: ref.name, downloaded: true };
    }
    const url = URL.createObjectURL(data);
    const a = document.createElement('a');
    a.href = url;
    a.download = ref.name;
    document.body.append(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 60000);
    return { name: ref.name, downloaded: true };
  },
  region: async () => null,
  async initialFile() { return null; },
  setTitle(title) { document.title = title; },
  onCloseRequest(ask, isDirty) {
    window.addEventListener('beforeunload', (e) => {
      if (isDirty()) { e.preventDefault(); e.returnValue = ''; }
    });
  },
  onFileDrop() { /* handled by the page's own drop events */ },
  // A page shown inside Claude runs in a frame that may not print.
  canPrint: !(window.self !== window.top && inClaude),
  print() { window.print(); },
};

export const host = isDesktop ? desktop : browser;
