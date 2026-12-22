// Opening and saving files: through the desktop app (Tauri) when it runs as
// the .exe, otherwise through the browser.

export const DOCX_MIME = 'application/vnd.openxmlformats-officedocument.wordprocessingml.document';
// The kinds of file offsed saves.
export const KINDS = {
  docx: { ext: 'docx', mime: DOCX_MIME, label: 'Word' },
  xlsx: { ext: 'xlsx', mime: 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet', label: 'Excel' },
  pptx: { ext: 'pptx', mime: 'application/vnd.openxmlformats-officedocument.presentationml.presentation', label: 'PowerPoint' },
};
const kindOf = (k) => KINDS[k] || KINDS.docx;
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
  async save(bytes, ref, kind) {
    if (!ref?.path) return this.saveAs(bytes, ref, kind);
    await tauri.core.invoke('write_file', bytes, { headers: { path: encodeURIComponent(ref.path) } });
    return { name: baseName(ref.path), path: ref.path };
  },
  async saveAs(bytes, ref, kind) {
    const k = kindOf(kind);
    const path = await tauri.core.invoke('pick_save', { name: ref?.name || `document.${k.ext}`, ext: k.ext, lang: lang() });
    if (!path) return null;
    return this.save(bytes, { path });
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

function pickWithInput(accept) {
  return new Promise((resolve) => {
    const input = document.createElement('input');
    input.type = 'file';
    input.accept = accept;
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
const PICK_TYPES = [{
  description: 'Office',
  accept: { [DOCX_MIME]: ['.docx'], [KINDS.xlsx.mime]: ['.xlsx', '.xlsm'], [KINDS.pptx.mime]: ['.pptx'] },
}];
const saveTypes = (k) => [{ description: k.label, accept: { [k.mime]: [`.${k.ext}`] } }];

const browser = {
  kind: 'browser',
  async pickOpen(accept = '.docx,.docm,.dotx,.doc,.xlsx,.pptx') {
    if (canPick) {
      try {
        const [handle] = await window.showOpenFilePicker({ types: PICK_TYPES, excludeAcceptAllOption: false });
        return fromFile(await handle.getFile(), handle);
      } catch (e) {
        if (e?.name === 'AbortError') return null;
      }
    }
    const file = await pickWithInput(accept);
    return file ? fromFile(file) : null;
  },
  fromFile,
  async save(bytes, ref, kind) {
    if (ref?.handle) {
      try {
        if ((await ref.handle.requestPermission?.({ mode: 'readwrite' })) !== 'denied') {
          const w = await ref.handle.createWritable();
          await w.write(bytes);
          await w.close();
          return { name: ref.handle.name, handle: ref.handle };
        }
      } catch {
        return this.saveAs(bytes, ref, kind, true); // the file cannot be written: download a copy
      }
    }
    return this.saveAs(bytes, ref, kind); // a new file: ask where it goes, where the browser can
  },
  async saveAs(bytes, ref, kind, quiet) {
    const k = kindOf(kind);
    const name = ref?.name || `document.${k.ext}`;
    if (typeof window.claude?.use === 'function') {
      // inside Claude: its downloads ask the person where the file goes
      const dl = await window.claude.use('downloads');
      if (!dl) throw Object.assign(new Error('downloads unavailable'), { code: 'unavailable' });
      await dl.save({ filename: name, data: new Blob([bytes], { type: k.mime }) });
      return { name, downloaded: true };
    }
    if (canPick && !quiet) {
      try {
        const handle = await window.showSaveFilePicker({ suggestedName: name, types: saveTypes(k) });
        const w = await handle.createWritable();
        await w.write(bytes);
        await w.close();
        return { name: handle.name, handle };
      } catch (e) {
        if (e?.name === 'AbortError') return null;
      }
    }
    const url = URL.createObjectURL(new Blob([bytes], { type: k.mime }));
    const a = document.createElement('a');
    a.href = url;
    a.download = name;
    document.body.append(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 60000);
    return { name, downloaded: true };
  },
  async initialFile() { return null; },
  setTitle(title) { document.title = title; },
  onCloseRequest(ask, isDirty) {
    window.addEventListener('beforeunload', (e) => {
      if (isDirty()) { e.preventDefault(); e.returnValue = ''; }
    });
  },
  onFileDrop() { /* handled by the page's own drop events */ },
  // A page shown inside Claude runs in a frame that may not print.
  canPrint: !(window.self !== window.top && typeof window.claude?.use === 'function'),
  print() { window.print(); },
};

export const host = isDesktop ? desktop : browser;
