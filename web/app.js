// offsed web app. The Rust core (compiled to WebAssembly) does all the file work;
// this script only draws the page. Nothing is uploaded anywhere.
async function offsedApp() {
  const $ = (id) => document.getElementById(id);

  // ---------- words ----------
  const T = {
    zh: {
      tagline: '在浏览器里批量修改 Word、PowerPoint、Excel 里的文字，字体、颜色和排版保持不变。',
      privacy: '文件只在你的浏览器里处理，不会上传到任何地方。',
      loading: '正在加载…',
      tabReplace: '替换文字', tabFill: '按名单生成', tabText: '查看文字',
      files: '文件', addFiles: '添加文件', dropHint: '或者把 .docx、.pptx、.xlsx 拖到这里', dropOne: '或者把文件拖到这里',
      sampleNote: '这些是示例文件，删掉后换成你自己的就行。',
      find: '查找', replaceWith: '替换为', regex: '正则表达式', ignoreCase: '忽略大小写', masters: '包括幻灯片母版和版式',
      run: (n) => (n > 1 ? `替换并下载 ${n} 个文件` : '替换并下载'),
      countTotal: (n) => `${n} 处会被替换`, countFile: (n) => `${n} 处`,
      noFiles: '先在左边添加 Word、PowerPoint 或 Excel 文件。',
      typeToStart: '在左边输入要查找的文字，所有要改的地方都会在这里标出来，确认后再下载。',
      noMatch: (q) => `没有找到“${q}”。`,
      more: (n) => `还有 ${n} 段没有显示，下载的文件里都会替换。`,
      working: '处理中…', saved: (n) => `已保存 ${n}`, declined: '已取消保存。',
      noDownloads: '这里不能保存文件。请在浏览器或电脑上打开这个页面。', saveFailed: '保存失败。',
      errOld: '这是旧格式文件（.doc / .ppt / .xls），请先在 Office 或 WPS 里另存为 .docx / .pptx / .xlsx。',
      errNotOffice: '不是 Word、PowerPoint 或 Excel 文件。', errRegex: '正则表达式写得不对：',
      step1: '模板', step1Hint: '在 Word、PowerPoint 或 Excel 文件里，用 {{列名}} 标出要填的地方。', chooseTemplate: '选择模板',
      placeholders: '模板里的占位符：', noPlaceholders: '模板里没有找到 {{列名}} 这样的占位符。',
      missingCols: (c) => `名单里没有这些列，它们会保持原样：${c}`,
      step2: '名单', step2Hint: '上传 Excel 或 CSV 文件，或者从表格里复制后粘贴到下面。第一行是列名。', chooseList: '选择名单文件',
      pastePh: '在这里粘贴表格', rows: (n) => `共 ${n} 行`, pasted: '粘贴的表格',
      step3: '文件名', step3Hint: '用 {{列名}} 组成每个文件的名字。', example: '第一个文件：',
      generate: (n) => (n > 0 ? `生成 ${n} 个文件` : '生成文件'),
      fillEmpty: '选好模板和名单后，这里会显示每一份填好的样子。',
      noFilled: '这一行没有可以填进模板的内容。',
      page: (i, n) => `第 ${i} 份，共 ${n} 份`, prev: '上一份', next: '下一份',
      made: (n) => `已生成 ${n} 个文件`,
      filter: '筛选', filterPh: '只显示包含这些字的段落', copyAll: '复制全部文字', saveTxt: '下载 .txt', copied: '已复制',
      paragraphs: (n) => `${n} 段`, moreText: (n) => `还有 ${n} 段没有显示`,
      noFilesText: '先在左边添加文件，这里会列出里面的全部文字。',
      footer: 'offsed 是开源软件，使用 MIT 许可。也有命令行版本，可以写进脚本里批量处理。',
      source: 'GitHub 上的源代码和命令行版本', remove: (n) => `移除 ${n}`,
      slide: (n) => `幻灯片 ${n}`, notes: (n) => `备注 ${n}`, layout: (n) => `版式 ${n}`, master: (n) => `母版 ${n}`,
      body: '正文', header: '页眉', footer2: '页脚', footnotes: '脚注', endnotes: '尾注', comments: '批注',
      chart: '图表', shape: '形状', cells: '单元格', sheet: (n) => `工作表 ${n}`,
      fail: '无法启动：',
    },
    en: {
      tagline: 'Find and replace text, or mail-merge a list, in Word, PowerPoint and Excel files. Fonts, colours and layout stay exactly as they were.',
      privacy: 'Your files are processed in this browser and never uploaded.',
      loading: 'Loading…',
      tabReplace: 'Replace text', tabFill: 'Mail merge', tabText: 'Read text',
      files: 'Files', addFiles: 'Add files', dropHint: 'or drop .docx, .pptx or .xlsx files here', dropOne: 'or drop a file here',
      sampleNote: 'These are sample files. Remove them and add your own.',
      find: 'Find', replaceWith: 'Replace with', regex: 'Regular expression', ignoreCase: 'Ignore case', masters: 'Include slide masters and layouts',
      run: (n) => (n > 1 ? `Replace and download ${n} files` : 'Replace and download'),
      countTotal: (n) => `${n} ${n === 1 ? 'change' : 'changes'} to make`, countFile: (n) => `${n}`,
      noFiles: 'Add a Word, PowerPoint or Excel file on the left to start.',
      typeToStart: 'Type what to find on the left. Every change shows here, marked up, before you download.',
      noMatch: (q) => `No matches for “${q}”.`,
      more: (n) => `${n} more ${n === 1 ? 'paragraph' : 'paragraphs'} not shown; the download changes them all.`,
      working: 'Working…', saved: (n) => `Saved ${n}`, declined: 'Save cancelled.',
      noDownloads: 'Files cannot be saved here. Open this page in a browser or on a computer.', saveFailed: 'Could not save the file.',
      errOld: 'This is an old-format file (.doc, .ppt, .xls). Save it as .docx, .pptx or .xlsx first.',
      errNotOffice: 'Not a Word, PowerPoint or Excel file.', errRegex: 'The regular expression is not valid: ',
      step1: 'Template', step1Hint: 'In a Word, PowerPoint or Excel file, mark each spot to fill with {{column}}.', chooseTemplate: 'Choose template',
      placeholders: 'Placeholders in the template:', noPlaceholders: 'No {{column}} placeholders found in the template.',
      missingCols: (c) => `The list has no column for ${c}; those stay as they are.`,
      step2: 'List', step2Hint: 'Upload an Excel or CSV file, or copy cells from a spreadsheet and paste them below. The first row holds the column names.', chooseList: 'Choose list file',
      pastePh: 'Paste a table here', rows: (n) => `${n} ${n === 1 ? 'row' : 'rows'}`, pasted: 'Pasted table',
      step3: 'File names', step3Hint: 'Build each file name from {{column}} values.', example: 'First file: ',
      generate: (n) => (n > 0 ? `Make ${n} ${n === 1 ? 'file' : 'files'}` : 'Make files'),
      fillEmpty: 'Choose a template and a list, and each filled file shows here.',
      noFilled: 'Nothing in this row fills the template.',
      page: (i, n) => `File ${i} of ${n}`, prev: 'Previous file', next: 'Next file',
      made: (n) => `Made ${n} ${n === 1 ? 'file' : 'files'}`,
      filter: 'Filter', filterPh: 'Show only paragraphs containing…', copyAll: 'Copy all text', saveTxt: 'Download .txt', copied: 'Copied',
      paragraphs: (n) => `${n} ${n === 1 ? 'paragraph' : 'paragraphs'}`, moreText: (n) => `${n} more not shown`,
      noFilesText: 'Add files on the left to list all their text here.',
      footer: 'offsed is open source under the MIT licence. There is also a command-line version for scripts and batch jobs.',
      source: 'Source code and command-line version on GitHub', remove: (n) => `Remove ${n}`,
      slide: (n) => `Slide ${n}`, notes: (n) => `Notes ${n}`, layout: (n) => `Layout ${n}`, master: (n) => `Master ${n}`,
      body: 'Body', header: 'Header', footer2: 'Footer', footnotes: 'Footnotes', endnotes: 'Endnotes', comments: 'Comments',
      chart: 'Chart', shape: 'Shape', cells: 'Cells', sheet: (n) => `Sheet ${n}`,
      fail: 'Could not start: ',
    },
  };
  const store = {
    get(k) { try { return localStorage.getItem('offsed:' + k); } catch { return null; } },
    set(k, v) { try { localStorage.setItem('offsed:' + k, v); } catch { /* storage unavailable */ } },
  };
  let lang = store.get('lang') || ((navigator.language || '').toLowerCase().startsWith('zh') ? 'zh' : 'en');
  const t = (k, ...a) => {
    const v = T[lang][k] ?? T.en[k] ?? k;
    return typeof v === 'function' ? v(...a) : v;
  };

  // ---------- helpers ----------
  function h(tag, attrs, ...kids) {
    const el = document.createElement(tag);
    for (const [k, v] of Object.entries(attrs || {})) {
      if (v == null || v === false) continue;
      if (k === 'class') el.className = v;
      else if (k.startsWith('on')) el.addEventListener(k.slice(2), v);
      else el.setAttribute(k, v === true ? '' : v);
    }
    for (const c of kids.flat()) if (c != null && c !== false) el.append(c);
    return el;
  }
  const frame = () => new Promise((r) => requestAnimationFrame(() => setTimeout(r, 0)));
  const debounce = (fn, ms) => { let id; return () => { clearTimeout(id); id = setTimeout(fn, ms); }; };
  const size = (n) => (n < 1024 ? `${n} B` : n < 1048576 ? `${(n / 1024).toFixed(0)} KB` : `${(n / 1048576).toFixed(1)} MB`);
  const stem = (n) => n.replace(/\.[^.]+$/, '');
  const ext = (n) => (n.match(/\.([^.]+)$/) || ['', 'docx'])[1];
  const fromB64 = (b) => Uint8Array.from(atob(b), (c) => c.charCodeAt(0));
  function errText(e) {
    const m = String(e?.message ?? e);
    if (/old binary Office/.test(m)) return t('errOld');
    if (/not an Office file|not a Word, PowerPoint or Excel/.test(m)) return t('errNotOffice');
    if (/invalid pattern/.test(m)) return t('errRegex') + m.replace(/^invalid pattern:\s*/, '');
    return m;
  }
  let toastId;
  function say(msg) {
    const el = $('toast');
    el.textContent = msg;
    el.classList.add('on');
    clearTimeout(toastId);
    toastId = setTimeout(() => el.classList.remove('on'), 2600);
  }
  function status(id, msg, bad) {
    const el = $(id);
    el.textContent = msg || '';
    el.classList.toggle('err', !!bad);
  }
  const MIME = {
    docx: 'application/vnd.openxmlformats-officedocument.wordprocessingml.document',
    pptx: 'application/vnd.openxmlformats-officedocument.presentationml.presentation',
    xlsx: 'application/vnd.openxmlformats-officedocument.spreadsheetml.sheet',
    zip: 'application/zip', txt: 'text/plain;charset=utf-8',
  };
  // Save a file: through Claude's downloads when the page runs inside Claude, else a normal download.
  async function save(name, bytes) {
    if (typeof window.claude?.use === 'function') {
      let dl = null;
      try { dl = await window.claude.use('downloads'); } catch { dl = null; }
      if (!dl) { say(t('noDownloads')); return false; }
      try {
        await dl.save({ filename: name, data: new Blob([bytes]) });
        say(t('saved', name));
        return true;
      } catch (e) {
        say(e?.code === 'declined' ? t('declined') : t('saveFailed'));
        return false;
      }
    }
    const url = URL.createObjectURL(new Blob([bytes], { type: MIME[ext(name).toLowerCase()] || 'application/octet-stream' }));
    const a = h('a', { href: url, download: name });
    document.body.append(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 60000);
    say(t('saved', name));
    return true;
  }

  // ---------- start the WebAssembly core ----------
  await __wbg_init({ module_or_path: fromB64(WASM_B64) });

  let seq = 0;
  function openDoc(name, bytes) {
    const f = { id: ++seq, name, size: bytes.length, kind: 'other', doc: null, err: '', cache: null };
    try {
      f.doc = new Doc(bytes);
      f.kind = f.doc.kind;
    } catch (e) {
      f.err = errText(e);
    }
    return f;
  }
  const freeDoc = (f) => { try { f?.doc?.free(); } catch { /* already freed */ } };

  const S = {
    tab: 'replace',
    files: [], sample: true,
    tpl: null, list: null, table: null, tableErr: '', pattern: '', patternTouched: false, page: 0, fillSample: true,
  };

  // ---------- shared pieces ----------
  const LETTER = { word: 'W', powerpoint: 'P', excel: 'X', table: '≡', other: '?', bad: '!' };
  function chip(f, onRemove) {
    const kind = f.err ? 'bad' : f.kind in LETTER ? f.kind : 'other';
    return h('li', { class: 'file' + (f.err ? ' bad' : '') },
      h('span', { class: 'badge ' + kind, 'aria-hidden': 'true' }, LETTER[kind]),
      h('span', { class: 'name', title: f.name }, f.name, f.err ? h('span', { class: 'err' }, f.err) : null),
      f.size ? h('span', { class: 'size' }, size(f.size)) : null,
      onRemove ? h('button', { type: 'button', class: 'x', 'aria-label': t('remove', f.name), onclick: onRemove }, '×') : null);
  }
  function place(at, kind) {
    let m;
    if ((m = at.match(/^slide(\d+)$/))) return t('slide', m[1]);
    if ((m = at.match(/^notesSlide(\d+)$/))) return t('notes', m[1]);
    if ((m = at.match(/^slideLayout(\d+)$/))) return t('layout', m[1]);
    if ((m = at.match(/^slideMaster(\d+)$/))) return t('master', m[1]);
    if (at === 'document') return t('body');
    if (/^header\d+$/.test(at)) return t('header');
    if (/^footer\d+$/.test(at)) return t('footer2');
    if (at === 'footnotes' || at === 'endnotes' || at === 'comments') return t(at);
    if (/^chart\d+$/.test(at)) return t('chart');
    if (/^data\d+$/.test(at)) return 'SmartArt';
    if (/^drawing\d+$/.test(at)) return kind === 'excel' ? t('shape') : 'SmartArt';
    if (at === 'sharedStrings') return t('cells');
    if ((m = at.match(/^sheet(\d+)$/))) return t('sheet', m[1]);
    return at;
  }
  function fileHead(f, right) {
    const kind = f.kind in LETTER ? f.kind : 'other';
    return h('div', { class: 'pfile' },
      h('span', { class: 'badge ' + kind, 'aria-hidden': 'true' }, LETTER[kind]),
      h('span', {}, f.name), h('span', { class: 'n' }, right));
  }
  // A paragraph marked up like a proof: deleted text struck in red, new text on non-photo blue.
  function proofItem(it, kind) {
    const p = h('p', { class: 'doc' });
    let cur = 0;
    it.del.forEach(([s, e], i) => {
      if (s > cur) p.append(it.before.slice(cur, s));
      p.append(h('del', {}, it.before.slice(s, e)));
      const [a, b] = it.ins[i];
      if (b > a) p.append(h('ins', {}, it.after.slice(a, b)));
      cur = e;
    });
    p.append(it.before.slice(cur));
    if (it.before.length > 320) {
      p.classList.add('clip');
      p.addEventListener('click', () => p.classList.remove('clip'));
    }
    return h('div', { class: 'item' }, h('div', { class: 'at' }, place(it.at, kind)), p);
  }
  function dropZone(zone, input, onFiles) {
    zone.querySelector('button').addEventListener('click', () => input.click());
    input.addEventListener('change', () => { const fs = [...input.files]; input.value = ''; onFiles(fs); });
    zone.addEventListener('dragover', (e) => { e.preventDefault(); zone.classList.add('over'); });
    zone.addEventListener('dragleave', () => zone.classList.remove('over'));
    zone.addEventListener('drop', (e) => { e.preventDefault(); zone.classList.remove('over'); onFiles([...e.dataTransfer.files]); });
  }
  // Stop the browser from opening a file dropped outside a drop area.
  window.addEventListener('dragover', (e) => e.preventDefault());
  window.addEventListener('drop', (e) => e.preventDefault());
  const readFile = async (file) => new Uint8Array(await file.arrayBuffer());

  // ---------- the files for "Replace text" and "Read text" ----------
  async function addFiles(list) {
    if (!list.length) return;
    if (S.sample) { S.files.forEach(freeDoc); S.files = []; S.sample = false; }
    for (const file of list) {
      const f = openDoc(file.name, await readFile(file));
      const same = S.files.findIndex((x) => x.name === f.name);
      if (same >= 0) { freeDoc(S.files[same]); S.files[same] = f; } else S.files.push(f);
    }
    renderAll();
  }
  function removeFile(f) {
    freeDoc(f);
    S.files = S.files.filter((x) => x !== f);
    if (!S.files.length) S.sample = false;
    renderAll();
  }

  // ---------- Replace text ----------
  const opts = () => ({
    find: $('find').value, repl: $('repl').value,
    regex: $('regex').checked, ic: $('ic').checked, masters: $('masters').checked,
  });
  function renderReplace() {
    $('r-files').replaceChildren(...S.files.map((f) => chip(f, () => removeFile(f))));
    $('r-sample').hidden = !S.sample;
    $('masters-row').hidden = !S.files.some((f) => f.kind === 'powerpoint');
    const o = opts();
    const box = $('r-proof');
    const run = $('r-run');
    const ok = S.files.filter((f) => f.doc);
    const empty = (msg) => { box.replaceChildren(h('p', { class: 'empty' }, msg)); run.disabled = true; run.textContent = t('run', 0); };
    if (!ok.length) return empty(t('noFiles'));
    if (!o.find) return empty(t('typeToStart'));
    let total = 0;
    let withHits = 0;
    const parts = [];
    for (const f of ok) {
      let res;
      try {
        res = JSON.parse(f.doc.preview(o.find, o.repl, o.regex, o.ic, o.masters, 60));
      } catch (e) {
        return empty(errText(e));
      }
      if (!res.count) continue;
      total += res.count;
      withHits += 1;
      parts.push(fileHead(f, t('countFile', res.count)));
      for (const it of res.items) parts.push(proofItem(it, f.kind));
      if (res.more) parts.push(h('p', { class: 'more' }, t('more', res.more)));
    }
    if (!total) return empty(t('noMatch', o.find));
    box.replaceChildren(h('p', { class: 'total' }, t('countTotal', total)), ...parts);
    run.disabled = false;
    run.textContent = t('run', withHits);
  }
  async function runReplace() {
    const o = opts();
    const run = $('r-run');
    run.disabled = true;
    status('r-status', t('working'));
    await frame();
    try {
      const out = [];
      const used = new Set();
      for (const f of S.files) {
        if (!f.doc) continue;
        const r = f.doc.replace(o.find, o.repl, o.regex, o.ic, o.masters);
        if (r.count) {
          let name = f.name;
          for (let k = 2; used.has(name); k++) name = `${stem(f.name)} (${k}).${ext(f.name)}`;
          used.add(name);
          out.push([name, r.bytes]);
        }
        r.free();
      }
      if (out.length === 1) await save(out[0][0], out[0][1]);
      else if (out.length > 1) {
        const z = new ZipBuilder();
        for (const [n, b] of out) z.add(n, b);
        const data = z.finish();
        z.free();
        await save('offsed-replaced.zip', data);
      }
      status('r-status', '');
    } catch (e) {
      status('r-status', errText(e), true);
    }
    run.disabled = false;
  }

  // ---------- Mail merge ----------
  const fm = () => $('f-masters').checked;
  function rowObj(i) {
    const o = {};
    S.table.headers.forEach((hd, j) => { o[hd] = S.table.rows[i][j] ?? ''; });
    o._n = String(i + 1);
    return o;
  }
  function phList() {
    if (!S.tpl?.doc) return [];
    try { return JSON.parse(S.tpl.doc.placeholders(fm())); } catch { return []; }
  }
  function defaultPattern(ph) {
    const cols = S.table?.headers || [];
    const key = ['name', 'Name', 'NAME', '姓名', '名字', '名称'].find((k) => ph.includes(k) && cols.includes(k))
      || ph.find((k) => cols.includes(k)) || '_n';
    return `{{${key}}} ${S.tpl ? stem(S.tpl.name) : ''}`.trim();
  }
  function nameFor(i, row) {
    let base = file_name(S.pattern || '{{_n}}', JSON.stringify(row));
    if (!base || base === 'untitled') base = `${stem(S.tpl.name)}-${String(i + 1).padStart(3, '0')}`;
    return `${base}.${ext(S.tpl.name)}`;
  }
  function setTable(bytes, file) {
    try {
      S.table = JSON.parse(read_table(bytes));
      S.tableErr = '';
    } catch (e) {
      S.table = null;
      S.tableErr = errText(e);
    }
    S.list = file;
    S.page = 0;
    if (!S.patternTouched) S.pattern = '';
  }
  async function setTemplate(list) {
    const file = list[0];
    if (!file) return;
    freeDoc(S.tpl);
    S.tpl = openDoc(file.name, await readFile(file));
    S.fillSample = false;
    if (!S.patternTouched) S.pattern = '';
    S.page = 0;
    renderFill();
  }
  async function setListFile(list) {
    const file = list[0];
    if (!file) return;
    const bytes = await readFile(file);
    $('paste').value = '';
    const kind = /\.xls[xm]$/i.test(file.name) ? 'excel' : 'table';
    setTable(bytes, { name: file.name, size: bytes.length, kind, err: '' });
    S.fillSample = false;
    renderFill();
  }
  function onPaste() {
    const text = $('paste').value;
    if (!text.trim()) { S.table = null; S.tableErr = ''; S.list = null; renderFill(); return; }
    setTable(new TextEncoder().encode(text), { name: t('pasted'), size: 0, kind: 'table', err: '' });
    S.fillSample = false;
    renderFill();
  }
  function renderFill() {
    $('f-masters-row').hidden = S.tpl?.kind !== 'powerpoint';
    $('f-tpl').replaceChildren(...(S.tpl ? [chip(S.tpl, () => { freeDoc(S.tpl); S.tpl = null; renderFill(); })] : []));
    $('f-list').replaceChildren(...(S.list ? [chip(S.list, () => { S.list = null; S.table = null; S.tableErr = ''; $('paste').value = ''; renderFill(); })] : []));
    const ph = phList();
    const phBox = $('f-ph');
    phBox.replaceChildren();
    if (S.tpl?.doc) {
      if (!ph.length) phBox.append(h('p', { class: 'status err' }, t('noPlaceholders')));
      else {
        const missing = ph.filter((p) => p !== '_n' && S.table && !S.table.headers.includes(p));
        phBox.append(h('p', { class: 'hint' }, t('placeholders')),
          ...ph.map((p) => h('span', { class: 'ph' + (S.table ? (missing.includes(p) ? ' miss' : ' ok') : '') }, `{{${p}}}`)));
        if (missing.length) phBox.append(h('p', { class: 'status err' }, t('missingCols', missing.join(lang === 'zh' ? '、' : ', '))));
      }
    }
    // the list as a small table
    const tb = $('f-table');
    tb.replaceChildren();
    if (S.tableErr) tb.append(h('p', { class: 'status err' }, S.tableErr));
    else if (S.table) {
      const head = h('tr', {}, S.table.headers.map((c) => h('th', { class: ph.includes(c) ? 'used' : null, title: c }, c)));
      const rows = S.table.rows.slice(0, 5).map((r) => h('tr', {}, S.table.headers.map((_, j) => h('td', { title: r[j] ?? '' }, r[j] ?? ''))));
      tb.append(h('table', { class: 'tbl' }, h('thead', {}, head), h('tbody', {}, rows)),
        h('p', { class: 'note' }, t('rows', S.table.rows.length)));
    }
    // file names
    if (!S.patternTouched && !S.pattern && S.tpl) S.pattern = defaultPattern(ph);
    if ($('pattern').value !== S.pattern) $('pattern').value = S.pattern;
    const ready = !!(S.tpl?.doc && S.table && S.table.rows.length && ph.length);
    $('f-example').replaceChildren(...(ready ? [t('example'), h('strong', {}, nameFor(0, rowObj(0)))] : []));
    const run = $('f-run');
    run.disabled = !ready;
    run.textContent = t('generate', ready ? S.table.rows.length : 0);
    renderFillProof(ready);
  }
  function renderFillProof(ready) {
    const box = $('f-proof');
    if (!ready) { box.replaceChildren(h('p', { class: 'empty' }, t('fillEmpty'))); return; }
    const n = S.table.rows.length;
    S.page = Math.min(Math.max(S.page, 0), n - 1);
    const row = rowObj(S.page);
    let res;
    try {
      res = JSON.parse(S.tpl.doc.preview_fill(JSON.stringify(row), fm(), 80));
    } catch (e) {
      box.replaceChildren(h('p', { class: 'empty' }, errText(e)));
      return;
    }
    const pager = h('div', { class: 'pager' },
      h('button', { type: 'button', class: 'btn', 'aria-label': t('prev'), disabled: S.page === 0 ? true : null, onclick: () => { S.page -= 1; renderFillProof(true); } }, '‹'),
      h('span', {}, t('page', S.page + 1, n)),
      h('button', { type: 'button', class: 'btn', 'aria-label': t('next'), disabled: S.page >= n - 1 ? true : null, onclick: () => { S.page += 1; renderFillProof(true); } }, '›'));
    const parts = [pager, fileHead({ name: nameFor(S.page, row), kind: S.tpl.kind }, '')];
    if (!res.count) parts.push(h('p', { class: 'empty' }, t('noFilled')));
    for (const it of res.items) parts.push(proofItem(it, S.tpl.kind));
    if (res.more) parts.push(h('p', { class: 'more' }, t('more', res.more)));
    box.replaceChildren(...parts);
  }
  async function runFill() {
    const run = $('f-run');
    run.disabled = true;
    const n = S.table.rows.length;
    try {
      const used = new Set();
      const files = [];
      for (let i = 0; i < n; i++) {
        const row = rowObj(i);
        let name = nameFor(i, row);
        for (let k = 2; used.has(name); k++) name = `${stem(nameFor(i, row))} (${k}).${ext(S.tpl.name)}`;
        used.add(name);
        files.push([name, S.tpl.doc.fill(JSON.stringify(row), fm())]);
        if (i % 10 === 9) { status('f-status', `${t('working')} ${i + 1} / ${n}`); await frame(); }
      }
      if (files.length === 1) await save(files[0][0], files[0][1]);
      else {
        const z = new ZipBuilder();
        for (const [nm, b] of files) z.add(nm, b);
        const data = z.finish();
        z.free();
        await save(`${stem(S.tpl.name)}.zip`, data);
      }
      status('f-status', t('made', n));
    } catch (e) {
      status('f-status', errText(e), true);
    }
    run.disabled = false;
  }

  // ---------- Read text ----------
  function dumpOf(f) {
    const m = $('masters').checked;
    if (!f.cache || f.cache.m !== m) {
      let items = [];
      try { items = JSON.parse(f.doc.dump(m)); } catch (e) { items = [{ at: '', text: errText(e) }]; }
      f.cache = { m, items };
    }
    return f.cache.items;
  }
  function highlight(text, q) {
    if (!q) return [text];
    const re = new RegExp(q.replace(/[.*+?^${}()|[\]\\]/g, '\\$&'), 'gi');
    const out = [];
    let cur = 0;
    for (const m of text.matchAll(re)) {
      if (!m[0]) break;
      out.push(text.slice(cur, m.index), h('mark', {}, m[0]));
      cur = m.index + m[0].length;
    }
    out.push(text.slice(cur));
    return out;
  }
  function textOf() {
    return S.files.filter((f) => f.doc)
      .map((f) => `== ${f.name} ==\n` + dumpOf(f).map((i) => `[${place(i.at, f.kind)}] ${i.text}`).join('\n'))
      .join('\n\n');
  }
  function renderText() {
    $('t-files').replaceChildren(...S.files.map((f) => chip(f, () => removeFile(f))));
    const box = $('t-proof');
    const ok = S.files.filter((f) => f.doc);
    $('t-copy').disabled = !ok.length;
    $('t-save').disabled = !ok.length;
    if (!ok.length) { box.replaceChildren(h('p', { class: 'empty' }, t('noFilesText'))); return; }
    const q = $('filter').value.trim();
    const parts = [];
    for (const f of ok) {
      const all = dumpOf(f);
      const shown = q ? all.filter((i) => i.text.toLowerCase().includes(q.toLowerCase())) : all;
      parts.push(fileHead(f, t('paragraphs', shown.length)));
      for (const it of shown.slice(0, 400)) {
        parts.push(h('div', { class: 'item' }, h('div', { class: 'at' }, place(it.at, f.kind)), h('p', { class: 'doc' }, highlight(it.text, q))));
      }
      if (shown.length > 400) parts.push(h('p', { class: 'more' }, t('moreText', shown.length - 400)));
    }
    box.replaceChildren(...parts);
  }
  async function copyAll() {
    const text = textOf();
    try {
      await navigator.clipboard.writeText(text);
    } catch {
      const ta = h('textarea', { class: 'sr' }, text);
      document.body.append(ta);
      ta.select();
      document.execCommand('copy');
      ta.remove();
    }
    say(t('copied'));
  }

  // ---------- page ----------
  function applyWords() {
    document.documentElement.lang = lang === 'zh' ? 'zh-CN' : 'en';
    for (const el of document.querySelectorAll('[data-t]')) el.textContent = t(el.dataset.t);
    $('paste').placeholder = t('pastePh');
    $('filter').placeholder = t('filterPh');
    for (const b of document.querySelectorAll('[data-lang]')) b.setAttribute('aria-pressed', String(b.dataset.lang === lang));
  }
  function showTab(tab) {
    S.tab = ['replace', 'fill', 'text'].includes(tab) ? tab : 'replace';
    for (const id of ['replace', 'fill', 'text']) {
      $(id).hidden = id !== S.tab;
      $('tab-' + id).setAttribute('aria-selected', String(id === S.tab));
    }
  }
  function renderAll() {
    renderReplace();
    renderFill();
    renderText();
  }

  // sample files, so the page opens mid-use
  for (const name of ['deck.pptx', 'budget.xlsx', 'invitation.docx']) S.files.push(openDoc(name, fromB64(SAMPLES[name])));
  S.tpl = openDoc('invitation.docx', fromB64(SAMPLES['invitation.docx']));
  setTable(fromB64(SAMPLES['guests.csv']), { name: 'guests.csv', size: fromB64(SAMPLES['guests.csv']).length, kind: 'table', err: '' });
  $('find').value = 'ACME';
  $('repl').value = 'Globex';
  for (const id of ['regex', 'ic', 'masters']) $(id).checked = store.get(id) === '1';

  // events
  for (const b of document.querySelectorAll('[data-lang]')) {
    b.addEventListener('click', () => { lang = b.dataset.lang; store.set('lang', lang); applyWords(); renderAll(); });
  }
  for (const id of ['replace', 'fill', 'text']) {
    $('tab-' + id).addEventListener('click', () => { showTab(id); history.replaceState(null, '', '#' + id); });
  }
  window.addEventListener('hashchange', () => showTab(location.hash.slice(1)));
  $('r-form').addEventListener('submit', (e) => e.preventDefault());
  const later = debounce(renderReplace, 150);
  $('find').addEventListener('input', later);
  $('repl').addEventListener('input', later);
  for (const id of ['regex', 'ic', 'masters']) {
    $(id).addEventListener('change', () => { store.set(id, $(id).checked ? '1' : '0'); renderReplace(); renderText(); });
  }
  $('r-run').addEventListener('click', runReplace);
  dropZone($('r-drop'), $('r-input'), addFiles);
  dropZone($('t-drop'), $('t-input'), addFiles);
  dropZone($('f-drop'), $('f-input'), setTemplate);
  dropZone($('l-drop'), $('l-input'), setListFile);
  $('paste').addEventListener('input', debounce(onPaste, 250));
  $('pattern').addEventListener('input', () => { S.pattern = $('pattern').value; S.patternTouched = true; renderFill(); });
  $('f-masters').addEventListener('change', () => renderFill());
  $('f-run').addEventListener('click', runFill);
  $('filter').addEventListener('input', debounce(renderText, 120));
  $('t-copy').addEventListener('click', copyAll);
  $('t-save').addEventListener('click', () => {
    const one = S.files.filter((f) => f.doc);
    save(one.length === 1 ? `${stem(one[0].name)}.txt` : 'offsed-text.txt', new TextEncoder().encode(textOf()));
  });

  applyWords();
  showTab(location.hash.slice(1));
  renderAll();
  $('loading').hidden = true;
}

offsedApp().catch((e) => {
  const el = document.getElementById('loading');
  el.hidden = false;
  el.textContent = 'offsed could not start: ' + (e?.message ?? e);
});
