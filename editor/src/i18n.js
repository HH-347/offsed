// Interface words in Chinese and English.
const T = {
  zh: {
    appTag: '小巧的 Word、Excel、PowerPoint 编辑器。不用装 Office，没网也能用。',
    newDoc: '新建 Word 文档', openFile: '打开文件…', dropHint: '也可以把 Word、Excel、PowerPoint 文件拖到这里',
    recent: '最近打开', soon: '',
    new: '新建', open: '打开', save: '保存', saveAs: '另存为', print: '打印 / 导出 PDF',
    undo: '撤销', redo: '重做', style: '样式', font: '字体', size: '字号', grow: '增大字号', shrink: '减小字号',
    bold: '加粗', italic: '倾斜', underline: '下划线', strike: '删除线', sup: '上标', sub: '下标',
    color: '字体颜色', highlight: '突出显示', clear: '清除格式', auto: '自动', none: '无', more: '更多颜色…',
    left: '左对齐', center: '居中', right: '右对齐', justify: '两端对齐',
    bullets: '项目符号', numbering: '编号', outdent: '减少缩进', indentMore: '增加缩进', firstLine: '首行缩进',
    lineSpacing: '行距', image: '图片', table: '表格', pageBreak: '分页符', link: '链接', find: '查找和替换',
    rowAbove: '在上方插入行', rowBelow: '在下方插入行', colLeft: '在左侧插入列', colRight: '在右侧插入列',
    delRow: '删除行', delCol: '删除列', delTable: '删除表格',
    findPh: '查找', replacePh: '替换为', prev: '上一个', next: '下一个', replace: '替换', replaceAll: '全部替换',
    matchCase: '区分大小写', close: '关闭', results: (n) => `${n} 个结果`, replaced: (n) => `已替换 ${n} 处`,
    words: (w, c) => `${w} 字 · ${c} 个字符`, untitled: '未命名',
    saved: '已保存', saveFailed: '保存失败：', openFailed: '打开失败：',
    askSave: (n) => `要保存对“${n}”的修改吗？`, saveBtn: '保存', discard: '不保存', cancel: '取消',
    linkUrl: '网址', linkText: '显示的文字', insert: '插入', ok: '确定',
    oldFormat: (x) => `这是旧格式的文件，这里打不开。请先用别的软件另存为 .${x}。`, locked: '这个文件加了密码，offsed 打不开。请先在 Office 或 WPS 里去掉密码再试。',
    cannotOpen: (n) => `“${n}”不是 Word、Excel 或 PowerPoint 文件。`, badCell: '单元格里的内容存不进去：',
    printSlides: '打印幻灯片', onEachPage: '每页放', slidesPerPage: (n) => (n === 1 ? '1 张（适合存成 PDF）' : `${n} 张（A4 讲义）`),
    printSheet: (n) => `打印“${n}”`, paper: '纸张', orientation: '方向', portrait: '纵向', landscape: '横向', fitWidth: '缩小到一页宽', repeatTop: (r) => `每页都印第 ${r} 行`, printNow: '打印', noCharts: '图表和图片不会印出来。', nothingToPrint: '这张表是空的，没有东西可以打印',
    notSavedBefore: '上次没来得及保存', restore: '恢复', dropCopy: '不要了', later: '以后再说',
    noWriteTitle: '没能保存到原来的文件', noWriteText: (n, why) => `“${n}”可能是只读的，或者正被别的程序打开。换个名字或位置就能存下来。（${why}）`,
    lossTitle: '这次保存会少东西', lossText: '这个文件里的图表、图片、批注之类没能一起保存，直接存的话它们会丢。最好另存为新文件，把原文件留着。',
    savedNoMacros: '已保存，宏没有一起保存', savedCsv: '已保存。CSV 只存这张表的内容，不存格式和公式。', oldDates: '这个文件的日期是按旧版 Mac Excel 的方式存的，在这里会早显示 4 年；文件里的日期不会被改动。',
    rawTip: '这部分内容（如批注、修订、域、文本框）不能在这里编辑，保存时会原样保留。',
    pageBreakLabel: '分页符', zoom: '缩放', lang: 'English',
    about: '关于 offsed', version: (v) => `版本 ${v}`, aboutText: '免费的开源软件，用的是 MIT 许可证。源代码在', privacy: '隐私',
    privacyText: '你的文件只在这台电脑上。offsed 没有服务器，不联网，也不收集任何东西。为了防止突然断电或者崩溃，没保存的内容每半分钟会在这台电脑上留一份副本，一保存就删掉。另外它会记住你选的语言，桌面版还会记住最近打开过的文件。',
    madeWith: '用到的开源组件和它们的许可证',
    newDeck: '新建 PowerPoint 演示文稿', newSlide: '新建幻灯片', dupSlide: '复制这张幻灯片', delSlide: '删除这张幻灯片', slideUp: '上移', slideDown: '下移',
    textBox: '文本框', present: '放映', exitShow: '单击或按 → 下一张，按 Esc 退出', slides: '幻灯片',
    deckHint: '单击选中，拖动移动，拖四角改大小；双击文字就能改。', addTitle: '单击添加标题', addText: '单击添加文本',
    obj_chart: '图表（在这里不能改）', obj_diagram: 'SmartArt 图形（在这里不能改）', obj_object: '嵌入的对象（在这里不能改）', obj_picture: '图片',
    readOnlyObj: '这个对象在这里不能编辑，保存时会原样保留。', slideN: (n) => `第 ${n} 张幻灯片`, slideOf: (n, m) => `第 ${n} 张，共 ${m} 张`,
    noSlides: '没有幻灯片', slideDeleted: '已删除，按 Ctrl+Z 可以撤销', pickText: '先选中一个文本框',
    newSheet: '新建 Excel 表格',
    saveAsNew: '另存为新文件', saveAnyway: '仍然保存',
    removeLink: '删除链接', typeHere: '在这里输入…', downloaded: (n) => `已下载 ${n}`, printFailed: '这里不能打印。请用 offsed 程序，或在浏览器里直接打开这个网页再打印。', noDownloads: '这里不能保存文件。',
    pageSetup: '页面设置', headFoot: '页眉和页脚', header: '页眉', footer: '页脚', pageNumber: '插入页码', pageCount: '插入总页数', done: '完成', pageOf: (n, m) => `第 ${n} 页，共 ${m} 页`,
    noneOnFirst: '这份文档设了“首页不同”，第一页没有页眉页脚。可以在后面的页里改。', noneOnEven: '这份文档设了“奇偶页不同”，双数页没有页眉页脚。',
    margins: '页边距', topM: '上', bottomM: '下', leftM: '左', rightM: '右', customPaper: '自定义', cm: '厘米', inch: '英寸', fillIn: '填写',
    styleNames: { normal: '正文', title: '标题', subtitle: '副标题', 'heading 1': '标题 1', 'heading 2': '标题 2', 'heading 3': '标题 3', 'heading 4': '标题 4', 'list paragraph': '列表段落', quote: '引用', 'no spacing': '无间隔' },
  },
  en: {
    appTag: 'A small editor for Word, Excel and PowerPoint files. No Office needed, and it works offline.',
    newDoc: 'New Word document', openFile: 'Open file…', dropHint: 'or drop a Word, Excel or PowerPoint file here',
    recent: 'Recent', soon: '',
    new: 'New', open: 'Open', save: 'Save', saveAs: 'Save as', print: 'Print / export PDF',
    undo: 'Undo', redo: 'Redo', style: 'Style', font: 'Font', size: 'Size', grow: 'Bigger text', shrink: 'Smaller text',
    bold: 'Bold', italic: 'Italic', underline: 'Underline', strike: 'Strikethrough', sup: 'Superscript', sub: 'Subscript',
    color: 'Font colour', highlight: 'Highlight', clear: 'Clear formatting', auto: 'Automatic', none: 'None', more: 'More colours…',
    left: 'Align left', center: 'Centre', right: 'Align right', justify: 'Justify',
    bullets: 'Bullets', numbering: 'Numbering', outdent: 'Decrease indent', indentMore: 'Increase indent', firstLine: 'First-line indent',
    lineSpacing: 'Line spacing', image: 'Picture', table: 'Table', pageBreak: 'Page break', link: 'Link', find: 'Find and replace',
    rowAbove: 'Insert row above', rowBelow: 'Insert row below', colLeft: 'Insert column left', colRight: 'Insert column right',
    delRow: 'Delete row', delCol: 'Delete column', delTable: 'Delete table',
    findPh: 'Find', replacePh: 'Replace with', prev: 'Previous', next: 'Next', replace: 'Replace', replaceAll: 'Replace all',
    matchCase: 'Match case', close: 'Close', results: (n) => `${n} ${n === 1 ? 'result' : 'results'}`, replaced: (n) => `Replaced ${n}`,
    words: (w, c) => `${w} words, ${c} characters`, untitled: 'Untitled',
    saved: 'Saved', saveFailed: 'Could not save: ', openFailed: 'Could not open: ',
    askSave: (n) => `Save the changes to “${n}”?`, saveBtn: 'Save', discard: "Don't save", cancel: 'Cancel',
    linkUrl: 'Address', linkText: 'Text to show', insert: 'Insert', ok: 'OK',
    oldFormat: (x) => `This is a file in the old format, which can't be opened here. Save it as .${x} with another program first.`, locked: 'This file has a password, so offsed can\'t open it. Remove the password in Office or WPS first.',
    cannotOpen: (n) => `“${n}” is not a Word, Excel or PowerPoint file.`, badCell: 'The cell can\'t take this: ',
    printSlides: 'Print the slides', onEachPage: 'On each page', slidesPerPage: (n) => (n === 1 ? '1 slide (for a PDF)' : `${n} slides (A4 handout)`),
    printSheet: (n) => `Print “${n}”`, paper: 'Paper', orientation: 'Orientation', portrait: 'Portrait', landscape: 'Landscape', fitWidth: 'Shrink to one page wide', repeatTop: (r) => `Print row ${r} on every page`, printNow: 'Print', noCharts: 'Charts and pictures are not printed.', nothingToPrint: 'This sheet is empty, so there is nothing to print',
    notSavedBefore: 'Not saved last time', restore: 'Restore', dropCopy: 'Delete', later: 'Later',
    noWriteTitle: 'The file could not be saved over', noWriteText: (n, why) => `“${n}” may be read-only, or open in another program. Another name or place will work. (${why})`,
    lossTitle: 'Something would be left out', lossText: 'The charts, pictures, comments and the like in this file could not be saved with it, so saving over it would lose them. Better save as a new file and keep the original.',
    savedNoMacros: 'Saved, without the macros', savedCsv: 'Saved. A CSV file keeps the values of this sheet, not formats or formulas.', oldDates: 'The dates in this file are stored the way old Excel for Mac did it, so they show 4 years early here. The file itself keeps them as they are.',
    rawTip: 'This part (a comment, tracked change, field or text box) cannot be edited here. It is kept as it is when you save.',
    pageBreakLabel: 'Page break', zoom: 'Zoom', lang: '中文',
    about: 'About offsed', version: (v) => `Version ${v}`, aboutText: 'Free and open source, under the MIT licence. The source is at', privacy: 'Privacy',
    privacyText: 'Your files stay on this computer. offsed has no server, never goes online and collects nothing. In case the power goes or it crashes, a copy of unsaved work is kept on this computer every half minute, and deleted as soon as you save. It also remembers your language and, in the desktop version, the files you opened last.',
    madeWith: 'What it is made with, and the licences',
    newDeck: 'New PowerPoint presentation', newSlide: 'New slide', dupSlide: 'Duplicate this slide', delSlide: 'Delete this slide', slideUp: 'Move up', slideDown: 'Move down',
    textBox: 'Text box', present: 'Present', exitShow: 'Click or press → for the next slide, Esc to stop', slides: 'Slides',
    deckHint: 'Click to select, drag to move, drag a corner to resize. Double-click text to change it.', addTitle: 'Click to add a title', addText: 'Click to add text',
    obj_chart: 'Chart (can\'t be changed here)', obj_diagram: 'SmartArt (can\'t be changed here)', obj_object: 'Embedded object (can\'t be changed here)', obj_picture: 'Picture',
    readOnlyObj: 'This object can\'t be edited here. It is kept as it is when you save.', slideN: (n) => `Slide ${n}`, slideOf: (n, m) => `Slide ${n} of ${m}`,
    noSlides: 'No slides', slideDeleted: 'Deleted. Press Ctrl+Z to undo.', pickText: 'Select a text box first',
    newSheet: 'New Excel workbook',
    saveAsNew: 'Save as a new file', saveAnyway: 'Save anyway',
    removeLink: 'Remove link', typeHere: 'Start typing…', downloaded: (n) => `Downloaded ${n}`, printFailed: 'Printing is not available here. Use the offsed program, or open this page directly in a browser and print from there.', noDownloads: 'Saving files is not available here.',
    pageSetup: 'Page setup', headFoot: 'Header and footer', header: 'Header', footer: 'Footer', pageNumber: 'Page number', pageCount: 'Number of pages', done: 'Done', pageOf: (n, m) => `Page ${n} of ${m}`,
    noneOnFirst: 'In this document the first page is different, and has no header or footer. Change them on a later page.', noneOnEven: 'In this document left pages are different, and have no header or footer.',
    margins: 'Margins', topM: 'Top', bottomM: 'Bottom', leftM: 'Left', rightM: 'Right', customPaper: 'Custom', cm: 'cm', inch: 'in', fillIn: 'Fill in',
    styleNames: { normal: 'Normal', title: 'Title', subtitle: 'Subtitle', 'heading 1': 'Heading 1', 'heading 2': 'Heading 2', 'heading 3': 'Heading 3', 'heading 4': 'Heading 4', 'list paragraph': 'List paragraph', quote: 'Quote', 'no spacing': 'No spacing' },
  },
};

function pick() {
  try {
    const s = localStorage.getItem('offsed:lang');
    if (s === 'zh' || s === 'en') return s;
  } catch { /* storage unavailable */ }
  return (navigator.language || '').toLowerCase().startsWith('zh') ? 'zh' : 'en';
}

export let lang = pick();
export function setLang(l) {
  lang = l;
  try { localStorage.setItem('offsed:lang', l); } catch { /* storage unavailable */ }
}
export function t(key, ...args) {
  const v = T[lang][key] ?? T.en[key] ?? key;
  return typeof v === 'function' ? v(...args) : v;
}
