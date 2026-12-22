# offsed

I don't have Office on my computer, and I didn't want to install WPS either. Most of the time I only need to fix a few words in a Word file, change a number in a spreadsheet or update a slide. Installing a few gigabytes of software for that felt silly, so I made offsed.

It's a single `offsed.exe`, a few megabytes. Double-click it and it opens. There's nothing to install, and it works without internet. Open a Word, Excel or PowerPoint file, change it, save it, and it's still a normal Office file.

It's free and the code is open.

[中文说明](#中文说明)

## What it can do

It doesn't try to do everything. It does the things people use Office for most.

**Word**


- New, open, save, save as, and print. To get a PDF, print and pick *Save as PDF*.
- Copy and paste, undo, find and replace
- Fonts and sizes (including Chinese sizes like 五号 and 小四), bold, italic, underline, strikethrough, superscript and subscript, text colour, highlight
- Alignment, bullets, numbering, indents, first-line indent, line spacing, headings
- Pictures (drag the corner to resize), tables, page breaks, links
- Word count, zoom, and a Chinese or English interface

Some things it can't edit, like comments, tracked changes, text boxes and equations. Those show up in grey. You can leave them alone: they're saved exactly as they were. Headers and footers can be seen but not edited yet.

**Excel** (the spreadsheet part is [IronCalc](https://www.ironcalc.com), an open-source spreadsheet engine)

- Type numbers and text, formulas such as `SUM` and `IF` that work themselves out
- Several sheets, fonts, colours, borders, number formats, merged cells, column widths, freezing rows
- Insert and delete rows and columns

Charts, pictures and pivot tables in a workbook aren't kept when you save over it yet; offsed warns you and suggests *Save as* first.

**PowerPoint**

- Change any text on a slide, with the same formatting tools as Word
- Move and resize text boxes, shapes and pictures; add text boxes and pictures
- New slides from the deck's own layouts; copy, delete and reorder slides
- Present full screen (F5)

Charts and SmartArt show as grey boxes and are kept as they are.

Old `.doc`, `.xls` and `.ppt` files won't open. Save them in the newer format in another program first.

## Download

Get `offsed-…-windows-x64.exe` from [Releases](../../releases) and double-click it.

To open a file, click *Open*, drag the file into the window, or right-click the file and choose *Open with*.

It uses WebView2, which Windows 10 and 11 already have, so you shouldn't need to install anything.

The program isn't code-signed yet. The first time you run it, Windows may say "Windows protected your PC". Click *More info*, then *Run anyway*. If your PC has Smart App Control turned on, Windows will block it completely. In that case, use the web version for now. It does the same thing.

## Web version

The editor is also a single web page. Your files stay on your computer; nothing is uploaded. Build it with the steps below and open `editor/dist/index.html`. It works straight from the folder, offline too.

## Building it yourself

```bash
web/build.sh dist/tools.html             # the WebAssembly core (needs the wasm32-unknown-unknown target and wasm-bindgen-cli 0.2.130)
cd editor && npm ci && node build.mjs     # the editor page: editor/dist/index.html
cd ../app && cargo build --release        # the desktop app: app/target/release/offsed.exe
```

The part that reads and writes Word files is written in Rust ([`src/docx.rs`](src/docx.rs)). The editing page uses ProseMirror, and the desktop app is built with [Tauri](https://tauri.app).

## Command-line tool

If you need to change lots of files at once, there's also a command-line version. It replaces text across Word, PowerPoint and Excel files, and it can fill a template from a spreadsheet, like making one invitation per guest from a guest list. Fonts, colours and layout stay exactly as they were.

```bash
offsed replace "ACME Corp" "Globex Inc" *.docx *.pptx *.xlsx
```

### Why the formatting doesn't break

Word and PowerPoint often store one sentence in several small pieces, each with its own formatting. One letter might be bold, the next one red:

```xml
<w:r><w:rPr><w:b/></w:rPr><w:t>AC</w:t></w:r><w:r><w:t>ME</w:t></w:r>
```

Search the file for `ACME` and you won't find it. offsed first joins the pieces of each paragraph, searches that, then puts the new text back into the same pieces. Nothing else in the file is touched.

- One program for Word, PowerPoint and Excel
- Keeps the formatting, even when a word is split across bold, coloured or styled pieces
- Also finds text in headers, footers, tables, text boxes, speaker notes, chart titles and Excel shapes
- Never touches Excel formulas
- Fast: changing 100,000 Excel cells takes about 0.4 seconds (an openpyxl script takes about 6)
- Careful by default: it writes `NAME-edited.EXT` and leaves your file alone unless you add `--in-place`
- `*.docx` and other wildcards work on Windows too

### Install

Grab `offsed-cli-…` for your system from [Releases](../../releases). If you have Rust:

```bash
cargo install --git https://github.com/HH-347/offsed
```

### Try the examples

The [`examples`](examples) folder has a Word invitation, a guest list, a slide deck and a spreadsheet. On Windows, put `examples\demo.bat` next to `offsed.exe` and double-click it. It runs each command once and opens what it made.

### Usage

#### Print all text

```bash
offsed dump report.docx
offsed dump deck.pptx --json        # one JSON object per line, good for scripts and AI agents
offsed dump budget.xlsx             # every cell with its address, e.g. [Sheet1!B2] 42
```

#### Find and replace

```bash
offsed replace "2025" "2026" deck.pptx                    # writes deck-edited.pptx
offsed replace -i "acme" "Globex" *.docx --in-place        # ignore case, overwrite
offsed replace -r '(\d{4})-(\d\d)-(\d\d)' '$3/$2/$1' a.docx # regex with capture groups
offsed replace -n "TODO" "" *.docx                         # dry run: count only
offsed replace "Old Brand" "New Brand" deck.pptx --masters # also slide masters and layouts
```

#### Mail merge: one file per row

Put `{{column}}` placeholders in any Word, PowerPoint or Excel file, then:

```bash
offsed fill invitation.docx guests.csv -o out --name "{{name}} invitation"
```

```
guests.csv
name,date,table
Alice,2027-01-01,3
Bob,2027-01-01,5
```

gives you `out/Alice invitation.docx`, `out/Bob invitation.docx` and so on. `{{_n}}` is the row number. Each filled-in value looks like the first character of its placeholder, so a bold red `{{name}}` becomes a bold red name.

### Batch tools in the browser

The [`web`](web) folder turns replace and mail merge into a web page (`web/build.sh dist/tools.html`). Your files stay in your browser; nothing gets uploaded.

### Limits

- A match has to sit inside one paragraph (or one Excel cell). A line break inside a paragraph counts as a split too.
- Old `.doc`, `.ppt` and `.xls` files don't work. Save them in the newer format first.
- Sheet names and Excel comments aren't changed yet.

## License

MIT

---

## 中文说明

我自己电脑上没装 Office，也不想装 WPS。平时只是偶尔要改个 Word 文件、表格里的几个数，或者 PPT 上的几句话，为这点事装一个几个 G 的软件，实在不值得。所以做了 offsed。

它就是一个 `offsed.exe`，几 MB 大，双击就开，不用安装，没网也能用。Word、Excel、PowerPoint 文件都能打开，改完直接保存，还是原来的格式。

完全免费，代码公开。

### 能做些什么

功能不多，挑的是平时用得最多的那些。

**Word**


- 新建、打开、保存、另存为，打印，或者打印时选“另存为 PDF”
- 复制粘贴、撤销、查找替换
- 改字体和字号（五号、小四这种也有），加粗、斜体、下划线、删除线、上下标、字体颜色、高亮
- 对齐、项目符号、编号、缩进、首行缩进、行距、标题样式
- 插图片（拖右下角调大小）、插表格、分页符、链接
- 字数统计、缩放，界面可以切中文或英文

有些东西它改不了，比如批注、修订记录、文本框、公式。这些会显示成灰色，你不用管，保存时会原封不动留着。页眉页脚暂时只能看，不能改。

**Excel**（表格部分用的是开源的 [IronCalc](https://www.ironcalc.com) 表格引擎）

- 输入数字和文字，`SUM`、`IF` 这些公式会自己算好
- 多个工作表、字体、颜色、边框、数字格式、合并单元格、列宽、冻结行
- 插入和删除行列

表格里的图表、图片、数据透视表，直接保存会丢掉。遇到这种文件，offsed 会先提醒你，建议用“另存为”。

**PowerPoint**

- 幻灯片上的字都能改，格式工具和 Word 一样
- 文本框、形状、图片可以拖动、改大小；可以加文本框和图片
- 用这份 PPT 自带的版式新建幻灯片；复制、删除、调整顺序
- 全屏放映（按 F5）

图表和 SmartArt 显示成灰色方框，保存时原样保留。

老的 `.doc`、`.xls`、`.ppt` 格式打不开，得先用别的软件另存成新格式。

### 下载

到 [Releases](../../releases) 下载 `offsed-…-windows-x64.exe`，下载完双击就行。

打开文件有三种办法：点“打开”，把文件拖进窗口，或者在文件上右键选“打开方式”。

程序要用到 WebView2，Windows 10 和 11 一般都自带，不用另外装。

程序还没有数字签名，所以第一次打开时 Windows 可能会弹出“Windows 已保护你的电脑”，点“更多信息”，再点“仍要运行”就好。如果电脑开了“智能应用控制”，会被直接拦下来，这种情况可以先用网页版，功能是一样的。

### 命令行工具

如果你要一次改很多文件，还有一个命令行版本（Releases 里的 `offsed-cli-…`）。它能批量替换文字，也能拿一张表格批量生成文件，比如一份请柬模板加一张宾客名单，一次做出每个人的请柬。Word、PowerPoint、Excel 都支持，改完字体、颜色、排版都不会变。

#### 先试一下

`examples` 文件夹里有请柬模板、宾客名单、一份 PPT 和一份 Excel。把 `examples\demo.bat` 和 `offsed.exe` 放在一起，双击它，就能看到效果，生成的文件会自己打开。

#### 常用命令

```bash
# 看文件里有哪些字
offsed dump 报告.docx

# 批量替换（默认存成“文件名-edited”，加 --in-place 才会覆盖原文件）
offsed replace "旧公司名" "新公司名" *.docx *.pptx *.xlsx

# 用正则表达式替换
offsed replace -r '(\d{4})年' '$1 年' 合同.docx

# 批量生成：模板里写 {{姓名}}，CSV 第一行写列名
offsed fill 请柬模板.docx 宾客名单.csv -o 输出 --name "{{姓名}} 请柬"
```

宾客名单可以用 Excel 另存为“CSV UTF-8”，这样中文不会变成乱码。

#### 为什么格式不会乱

Word 和 PPT 经常把一句话拆成好几小段来存，每段带着自己的格式，比如这个字加粗、那个字是红色。直接搜字常常搜不到。offsed 会先把一个段落里的字拼起来再找，换好以后再放回原来那几小段里，所以格式不会动，文件里其他东西也一点不碰。
