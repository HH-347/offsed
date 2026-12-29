//! The words of the interface, in Chinese and English.

use std::sync::atomic::{AtomicBool, Ordering};

static CHINESE: AtomicBool = AtomicBool::new(false);

pub fn chinese() -> bool {
    CHINESE.load(Ordering::Relaxed)
}
pub fn set_chinese(on: bool) {
    CHINESE.store(on, Ordering::Relaxed);
}

/// The words, in the language in use
pub fn t() -> &'static Words {
    if chinese() { &ZH } else { &EN }
}

/// Puts values where the text has `{}`.
pub fn fill(text: &str, values: &[&dyn std::fmt::Display]) -> String {
    let mut out = String::new();
    let mut rest = text;
    for v in values {
        let Some((before, after)) = rest.split_once("{}") else { break };
        out.push_str(before);
        out.push_str(&v.to_string());
        rest = after;
    }
    out + rest
}

macro_rules! words {
    ($($key:ident: $zh:literal, $en:literal;)*) => {
        pub struct Words { $(pub $key: &'static str,)* }
        static ZH: Words = Words { $($key: $zh,)* };
        static EN: Words = Words { $($key: $en,)* };
    };
}

words! {
    app_tag: "小巧的 Word、Excel、PowerPoint 编辑器。不用装 Office，没网也能用。", "A small editor for Word, Excel and PowerPoint files. No Office needed, and it works offline.";
    new_doc: "新建 Word 文档", "New Word document";
    new_sheet: "新建 Excel 表格", "New Excel workbook";
    new_deck: "新建 PowerPoint 演示文稿", "New PowerPoint presentation";
    open_file: "打开文件…", "Open file…";
    drop_hint: "也可以把 Word、Excel、PowerPoint 文件拖到这里", "or drop a Word, Excel or PowerPoint file here";
    recent: "最近打开", "Recent";
    home: "首页", "Home";
    new: "新建", "New";
    open: "打开", "Open";
    save: "保存", "Save";
    save_as: "另存为", "Save as";
    print: "打印", "Print";
    export_pdf: "存为 PDF…", "Save as PDF…";
    undo: "撤销", "Undo";
    redo: "重做", "Redo";
    style: "样式", "Style";
    font: "字体", "Font";
    size: "字号", "Size";
    grow: "增大字号", "Bigger text";
    shrink: "减小字号", "Smaller text";
    bold: "加粗", "Bold";
    italic: "倾斜", "Italic";
    underline: "下划线", "Underline";
    strike: "删除线", "Strikethrough";
    sup: "上标", "Superscript";
    sub: "下标", "Subscript";
    color: "字体颜色", "Font colour";
    highlight: "突出显示", "Highlight";
    clear: "清除格式", "Clear formatting";
    painter: "格式刷", "Copy the formatting";
    auto: "自动", "Automatic";
    none: "无", "None";
    more_colors: "更多颜色…", "More colours…";
    left: "左对齐", "Align left";
    center: "居中", "Centre";
    right: "右对齐", "Align right";
    justify: "两端对齐", "Justify";
    bullets: "项目符号", "Bullets";
    numbering: "编号", "Numbering";
    outdent: "减少缩进", "Decrease indent";
    indent: "增加缩进", "Increase indent";
    first_line: "首行缩进", "First-line indent";
    line_spacing: "行距", "Line spacing";
    image: "图片", "Picture";
    table: "表格", "Table";
    page_break: "分页符", "Page break";
    link: "链接", "Link";
    find: "查找和替换", "Find and replace";
    row_above: "在上方插入行", "Insert row above";
    row_below: "在下方插入行", "Insert row below";
    col_left: "在左侧插入列", "Insert column left";
    col_right: "在右侧插入列", "Insert column right";
    del_row: "删除行", "Delete row";
    del_col: "删除列", "Delete column";
    del_table: "删除表格", "Delete table";
    find_ph: "查找", "Find";
    replace_ph: "替换为", "Replace with";
    prev: "上一个", "Previous";
    next: "下一个", "Next";
    replace: "替换", "Replace";
    replace_all: "全部替换", "Replace all";
    match_case: "区分大小写", "Match case";
    close: "关闭", "Close";
    result: "{} 个结果", "{} result";
    results: "{} 个结果", "{} results";
    replaced: "已替换 {} 处", "Replaced {}";
    words: "{} 字", "{} words";
    characters: "{} 个字符", "{} characters";
    untitled: "未命名", "Untitled";
    saved: "已保存", "Saved";
    save_failed: "保存失败：{}", "Could not save: {}";
    open_failed: "打开失败：{}", "Could not open: {}";
    ask_save: "要保存对“{}”的修改吗？", "Save the changes to “{}”?";
    discard: "不保存", "Don't save";
    cancel: "取消", "Cancel";
    ok: "确定", "OK";
    link_url: "网址", "Address";
    link_text: "显示的文字", "Text to show";
    insert: "插入", "Insert";
    remove_link: "删除链接", "Remove link";
    open_link: "打开链接", "Open the link";
    old_format: "这是旧格式的文件，这里打不开。请先用别的软件另存为 .{}。", "This is a file in the old format, which can't be opened here. Save it as .{} with another program first.";
    locked: "这个文件加了密码，offsed 打不开。请先在 Office 或 WPS 里去掉密码再试。", "This file has a password, so offsed can't open it. Remove the password in Office or WPS first.";
    cannot_open: "“{}”不是 Word、Excel 或 PowerPoint 文件。", "“{}” is not a Word, Excel or PowerPoint file.";
    bad_cell: "单元格里的内容存不进去：{}", "The cell can't take this: {}";
    part_of_array: "数组公式的单元格要一起改：请先选中它的全部单元格。", "The cells of an array formula can only be changed together. Select all of them first.";
    filter_in_the_way: "筛选把中间的几行藏起来了。请先取消筛选，再合并。", "A filter hides rows between them. Switch it off before you merge.";
    merged_in_the_way: "这里有合并的单元格，请先取消合并。", "Merged cells are in the way. Split them first.";
    no_room: "下面或右边的位置不够，放不下。", "There isn't enough room below or to the right.";
    sheet_exists: "已经有同名的工作表了。", "There is a sheet with this name already.";
    bad_sheet_name: "工作表不能用这个名字。", "A sheet can't have this name.";
    not_saved_before: "上次没来得及保存", "Not saved last time";
    restore: "恢复", "Restore";
    drop_copy: "不要了", "Delete";
    later: "以后再说", "Later";
    no_write_title: "没能保存到原来的文件", "The file could not be saved over";
    no_write_text: "“{}”可能是只读的，或者正被别的程序打开。换个名字或位置就能存下来。（{}）", "“{}” may be read-only, or open in another program. Another name or place will work. ({})";
    loss_title: "这次保存会少东西", "Something would be left out";
    loss_text: "这个文件里的图表、图片、批注之类没能一起保存，直接存的话它们会丢。最好另存为新文件，把原文件留着。", "The charts, pictures, comments and the like in this file could not be saved with it, so saving over it would lose them. Better save as a new file and keep the original.";
    save_as_new: "另存为新文件", "Save as a new file";
    save_anyway: "仍然保存", "Save anyway";
    saved_no_macros: "已保存，宏没有一起保存", "Saved, without the macros";
    saved_csv: "已保存。CSV 只存这张表的内容，不存格式和公式。", "Saved. A CSV file keeps the values of this sheet, not formats or formulas.";
    raw_tip: "这部分内容（如批注、修订、域、文本框）不能在这里编辑，保存时会原样保留。", "This part (a comment, tracked change, field or text box) cannot be edited here. It is kept as it is when you save.";
    zoom: "缩放", "Zoom";
    zoom_in: "放大", "Zoom in";
    zoom_out: "缩小", "Zoom out";
    language: "English", "中文";
    about: "关于 offsed", "About offsed";
    version: "版本 {}", "Version {}";
    about_text: "免费的开源软件，用的是 MIT 许可证。源代码在", "Free and open source, under the MIT licence. The source is at";
    privacy: "隐私", "Privacy";
    privacy_text: "你的文件只在这台电脑上。offsed 没有服务器，不联网，也不收集任何东西。为了防止突然断电或者崩溃，没保存的内容每半分钟会在这台电脑上留一份副本，一保存就删掉。另外它会记住你选的语言和最近打开过的文件。", "Your files stay on this computer. offsed has no server, never goes online and collects nothing. In case the power goes or it crashes, a copy of unsaved work is kept on this computer every half minute, and deleted as soon as you save. It also remembers your language and the files you opened last.";
    made_with: "用到的开源组件和它们的许可证", "What it is made with, and the licences";
    new_slide: "新建幻灯片", "New slide";
    dup_slide: "复制这张幻灯片", "Duplicate this slide";
    del_slide: "删除这张幻灯片", "Delete this slide";
    hide_slide: "放映时隐藏", "Hide in the show";
    show_slide: "放映时显示", "Show in the show";
    slide_up: "上移", "Move up";
    slide_down: "下移", "Move down";
    text_box: "文本框", "Text box";
    present: "放映", "Present";
    exit_show: "单击或按 → 下一张，按 Esc 退出", "Click or press → for the next slide, Esc to stop";
    deck_hint: "单击选中，拖动移动，拖四角改大小；双击文字就能改。", "Click to select, drag to move, drag a corner to resize. Double-click text to change it.";
    add_title: "单击添加标题", "Click to add a title";
    add_subtitle: "单击添加副标题", "Click to add a subtitle";
    add_text: "单击添加文本", "Click to add text";
    obj_chart: "图表（在这里不能改）", "Chart (can't be changed here)";
    obj_diagram: "SmartArt 图形（在这里不能改）", "SmartArt (can't be changed here)";
    obj_object: "嵌入的对象（在这里不能改）", "Embedded object (can't be changed here)";
    read_only_object: "这个对象在这里不能编辑，保存时会原样保留。", "This object can't be edited here. It is kept as it is when you save.";
    slide_of: "第 {} 张，共 {} 张", "Slide {} of {}";
    no_slides: "没有幻灯片", "No slides";
    slide_deleted: "已删除，按 Ctrl+Z 可以撤销", "Deleted. Press Ctrl+Z to undo.";
    pick_text: "先选中一个文本框", "Select a text box first";
    type_here: "在这里输入…", "Start typing…";
    page_setup: "页面设置", "Page setup";
    head_foot: "页眉和页脚", "Header and footer";
    header: "页眉", "Header";
    footer: "页脚", "Footer";
    page_number: "插入页码", "Page number";
    page_count: "插入总页数", "Number of pages";
    done: "完成", "Done";
    page_of: "第 {} 页，共 {} 页", "Page {} of {}";
    pages: "一共 {} 页", "Pages: {}";
    none_on_first: "这份文档设了“首页不同”，第一页没有页眉页脚。可以在后面的页里改。", "In this document the first page is different, and has no header or footer. Change them on a later page.";
    none_on_even: "这份文档设了“奇偶页不同”，双数页没有页眉页脚。", "In this document left pages are different, and have no header or footer.";
    paper: "纸张", "Paper";
    orientation: "方向", "Orientation";
    portrait: "纵向", "Portrait";
    landscape: "横向", "Landscape";
    margins: "页边距（厘米）", "Margins (cm)";
    margins_inch: "页边距（英寸）", "Margins (inches)";
    top_m: "上", "Top";
    bottom_m: "下", "Bottom";
    left_m: "左", "Left";
    right_m: "右", "Right";
    custom_paper: "自定义", "Custom";
    fill_in: "填写", "Fill in";
    print_file: "打印“{}”", "Print “{}”";
    print_now: "打印…", "Print…";
    fit_width: "缩小到一页宽", "Shrink to one page wide";
    repeat_top: "每页都印第 {} 行", "Print row {} on every page";
    no_charts: "图表和图片不会印出来。", "Charts and pictures are not printed.";
    nothing_to_print: "这张表是空的，没有东西可以打印", "This sheet is empty, so there is nothing to print";
    on_each_page: "每页放", "On each page";
    one_slide: "1 张", "1 slide";
    several_slides: "{} 张（A4 讲义）", "{} slides (A4 handout)";
    went_wrong: "刚才 offsed 出错了，已经重新打开。最后一步可能要再做一次。", "offsed ran into a problem and started again. The last step may have to be repeated.";
    gives_up: "offsed 又出错了，只好关闭。没保存的内容留了副本，下次打开时可以恢复。", "offsed ran into a problem again and has to close. A copy of what you haven't saved is kept: you can restore it the next time you open offsed.";
    no_printer: "没有找到打印机", "No printer was found";
    print_failed: "打印失败：{}", "Could not print: {}";
    sent_to_printer: "已发送到打印机", "Sent to the printer";
    // the spreadsheet
    fill_color: "填充颜色", "Fill colour";
    borders: "边框", "Borders";
    border_all: "所有框线", "All borders";
    border_outer: "外侧框线", "Outside borders";
    border_inner: "内部框线", "Inside borders";
    border_top: "上框线", "Top border";
    border_bottom: "下框线", "Bottom border";
    border_left: "左框线", "Left border";
    border_right: "右框线", "Right border";
    border_none: "无框线", "No border";
    merge: "合并单元格", "Merge cells";
    unmerge: "取消合并", "Unmerge";
    wrap: "自动换行", "Wrap text";
    top: "顶端对齐", "Align top";
    middle: "垂直居中", "Align middle";
    bottom: "底端对齐", "Align bottom";
    number_format: "数字格式", "Number format";
    f_general: "常规", "General";
    f_number: "数字", "Number";
    f_money: "货币", "Currency";
    f_date: "日期", "Date";
    f_long_date: "长日期", "Long date";
    f_time: "时间", "Time";
    f_percent: "百分比", "Percent";
    f_science: "科学记数", "Scientific";
    f_text: "文本", "Text";
    f_custom: "自定义…", "Custom…";
    percent: "百分比", "Percent";
    money: "货币", "Currency";
    more_decimals: "增加小数位", "More decimals";
    fewer_decimals: "减少小数位", "Fewer decimals";
    sort_up: "升序", "Sort A to Z";
    sort_down: "降序", "Sort Z to A";
    filter: "筛选", "Filter";
    filter_off: "取消筛选", "Remove the filter";
    filter_all: "全选", "Select all";
    filter_empty: "（空白）", "(Empty)";
    filter_clear: "清除这一列的筛选", "Clear this column's filter";
    freeze: "冻结窗格", "Freeze panes";
    freeze_here: "冻结到这里", "Freeze up to here";
    freeze_row: "冻结首行", "Freeze the first row";
    freeze_col: "冻结首列", "Freeze the first column";
    unfreeze: "取消冻结", "Unfreeze";
    sum: "求和", "Sum";
    average: "平均值", "Average";
    count: "计数", "Count";
    maximum: "最大值", "Largest";
    minimum: "最小值", "Smallest";
    cut: "剪切", "Cut";
    copy: "复制", "Copy";
    paste: "粘贴", "Paste";
    delete: "删除", "Delete";
    bad_picture: "“{}”不是能用的图片（PNG、JPG、GIF、BMP）", "“{}” is not a picture that works here (PNG, JPG, GIF, BMP)";
    paste_plain: "只粘贴文字", "Paste as plain text";
    change_link: "修改链接…", "Change the link…";
    paste_values: "只粘贴值", "Paste values only";
    insert_rows: "插入 {} 行", "Insert {} rows";
    insert_row: "插入行", "Insert a row";
    insert_cols: "插入 {} 列", "Insert {} columns";
    insert_col: "插入列", "Insert a column";
    delete_rows: "删除行", "Delete rows";
    delete_cols: "删除列", "Delete columns";
    hide_rows: "隐藏行", "Hide rows";
    show_rows: "取消隐藏行", "Unhide rows";
    hide_cols: "隐藏列", "Hide columns";
    show_cols: "取消隐藏列", "Unhide columns";
    fit_cols: "列宽适合内容", "Fit the width";
    clear_contents: "清除内容", "Clear the contents";
    clear_formats: "清除格式", "Clear the formatting";
    clear_everything: "全部清除", "Clear everything";
    add_sheet: "新建工作表", "New sheet";
    rename: "重命名", "Rename";
    duplicate: "复制工作表", "Duplicate";
    delete_sheet: "删除工作表", "Delete the sheet";
    hide_sheet: "隐藏", "Hide";
    show_sheet: "取消隐藏“{}”", "Unhide “{}”";
    move_left: "左移", "Move left";
    move_right: "右移", "Move right";
    tab_color: "标签颜色", "Tab colour";
    show_grid: "显示网格线", "Show the grid lines";
    all_sheets: "所有工作表", "All sheets";
    sheet_drawings: "这张表里有图表或图片。offsed 不显示它们，保存时会原样保留。", "This sheet has charts or pictures. offsed doesn't show them, but keeps them when you save.";
    name_box: "单元格", "Cell";
    comma: "千位分隔", "Thousands separator";
    ask_merge: "合并后只留下第一格的内容，另外 {} 格会清空。", "Merging keeps only what is in the first cell. What is in {} more will be lost.";
    ask_delete_sheet: "要删除“{}”吗？", "Delete “{}”?";
    no_more_rows: "没有放得下的地方", "There is no room for that";
    pdf_saved: "已存为 PDF", "Saved as PDF";
    normal: "正文", "Normal";
}

/// Names of Word's own styles
pub fn style_name(name: &str) -> &str {
    if !chinese() {
        return match name {
            "heading 1" => "Heading 1",
            "heading 2" => "Heading 2",
            "heading 3" => "Heading 3",
            "heading 4" => "Heading 4",
            _ => name,
        };
    }
    match name.to_lowercase().as_str() {
        "normal" => "正文",
        "title" => "标题",
        "subtitle" => "副标题",
        "heading 1" => "标题 1",
        "heading 2" => "标题 2",
        "heading 3" => "标题 3",
        "heading 4" => "标题 4",
        "list paragraph" => "列表段落",
        "quote" => "引用",
        "no spacing" => "无间隔",
        _ => name,
    }
}
