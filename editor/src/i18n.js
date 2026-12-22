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
    notWord: '现在只能打开 Word 文件（.docx）。Excel 和 PowerPoint 正在制作中。',
    oldFormat: '这是旧格式（.doc），请先用其他软件另存为 .docx。',
    rawTip: '这部分内容（如批注、修订、域、文本框）不能在这里编辑，保存时会原样保留。',
    pageBreakLabel: '分页符', zoom: '缩放', lang: 'English',
    newDeck: '新建 PowerPoint 演示文稿', newSlide: '新建幻灯片', dupSlide: '复制这张幻灯片', delSlide: '删除这张幻灯片', slideUp: '上移', slideDown: '下移',
    textBox: '文本框', present: '放映', exitShow: '单击或按 → 下一张，按 Esc 退出', slides: '幻灯片',
    deckHint: '单击选中，拖动移动，拖四角改大小；双击文字就能改。', addTitle: '单击添加标题', addText: '单击添加文本',
    obj_chart: '图表（在这里不能改）', obj_diagram: 'SmartArt 图形（在这里不能改）', obj_object: '嵌入的对象（在这里不能改）', obj_picture: '图片',
    readOnlyObj: '这个对象在这里不能编辑，保存时会原样保留。', slideN: (n) => `第 ${n} 张幻灯片`, slideOf: (n, m) => `第 ${n} 张，共 ${m} 张`,
    noSlides: '没有幻灯片', slideDeleted: '已删除，按 Ctrl+Z 可以撤销', pickText: '先选中一个文本框',
    newSheet: '新建 Excel 表格', oldSheet: '旧的 .xls 和 .csv 文件还打不开，请先另存为 .xlsx。', notYet: '旧的 .ppt 文件还打不开，请先另存为 .pptx。',
    lostWarn: (list) => `这个文件里有${list}，offsed 还不能保存这些。直接保存的话它们会丢失，想留着原文件就用“另存为”。`,
    listSep: '、', lost_charts: '图表', lost_pictures: '图片', lost_drawings: '形状', lost_pivot: '数据透视表', lost_comments: '批注', lost_macros: '宏',
    lostTitle: '保存前先看一下', saveAsNew: '另存为新文件', saveAnyway: '仍然保存',
    removeLink: '删除链接', typeHere: '在这里输入…', downloaded: (n) => `已下载 ${n}`, printFailed: '这里不能打印。请用 offsed 程序，或在浏览器里直接打开这个网页再打印。', noDownloads: '这里不能保存文件。',
    headerTip: '页眉和页脚在这里只能看，不能改；保存时会原样保留。',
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
    notWord: 'Only Word files (.docx) open for now. Excel and PowerPoint are on the way.',
    oldFormat: 'This is an old .doc file. Save it as .docx with another program first.',
    rawTip: 'This part (a comment, tracked change, field or text box) cannot be edited here. It is kept as it is when you save.',
    pageBreakLabel: 'Page break', zoom: 'Zoom', lang: '中文',
    newDeck: 'New PowerPoint presentation', newSlide: 'New slide', dupSlide: 'Duplicate this slide', delSlide: 'Delete this slide', slideUp: 'Move up', slideDown: 'Move down',
    textBox: 'Text box', present: 'Present', exitShow: 'Click or press → for the next slide, Esc to stop', slides: 'Slides',
    deckHint: 'Click to select, drag to move, drag a corner to resize. Double-click text to change it.', addTitle: 'Click to add a title', addText: 'Click to add text',
    obj_chart: 'Chart (can\'t be changed here)', obj_diagram: 'SmartArt (can\'t be changed here)', obj_object: 'Embedded object (can\'t be changed here)', obj_picture: 'Picture',
    readOnlyObj: 'This object can\'t be edited here. It is kept as it is when you save.', slideN: (n) => `Slide ${n}`, slideOf: (n, m) => `Slide ${n} of ${m}`,
    noSlides: 'No slides', slideDeleted: 'Deleted. Press Ctrl+Z to undo.', pickText: 'Select a text box first',
    newSheet: 'New Excel workbook', oldSheet: 'Old .xls and .csv files can\'t be opened yet. Save them as .xlsx first.', notYet: 'Old .ppt files can\'t be opened yet. Save them as .pptx first.',
    lostWarn: (list) => `This file has ${list}, which offsed can't save yet. Saving over it would lose them, so use Save as to keep the original.`,
    listSep: ', ', lost_charts: 'charts', lost_pictures: 'pictures', lost_drawings: 'shapes', lost_pivot: 'pivot tables', lost_comments: 'comments', lost_macros: 'macros',
    lostTitle: 'Before you save', saveAsNew: 'Save as a new file', saveAnyway: 'Save anyway',
    removeLink: 'Remove link', typeHere: 'Start typing…', downloaded: (n) => `Downloaded ${n}`, printFailed: 'Printing is not available here. Use the offsed program, or open this page directly in a browser and print from there.', noDownloads: 'Saving files is not available here.',
    headerTip: 'Headers and footers can be seen here but not changed. They are kept as they are when you save.',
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
