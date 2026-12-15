# offsed

**A small Word editor that needs no Office.** Open a `.docx`, change the words and how they look, save. One portable `offsed.exe` that starts in a moment, works offline and installs nothing. The same editor also runs in a web browser.

Excel and PowerPoint are on the way. offsed is free and open source; it is made to solve a problem, not to sell anything.

[中文说明](#中文说明)

## The editor

What you can do, picked from what most people use Word for:

- New, open, save, save as, print and export to PDF (print, then *Save as PDF*)
- Cut, copy, paste, undo, redo, find and replace
- Font, size (including Chinese sizes 初号 to 六号), bold, italic, underline, strikethrough, superscript, subscript, font colour, highlight, clear formatting
- Alignment, bullets, numbering, indent, first-line indent, line spacing, heading styles
- Pictures (resize by dragging the corner), tables (add and delete rows and columns), page breaks, links
- Word count, zoom, Chinese and English interface

What it does not edit, it keeps: comments, tracked changes, text boxes, fields and equations show in grey and are saved exactly as they were. Headers and footers show but cannot be changed yet. Old `.doc` files need to be saved as `.docx` first.

### Download

Get `offsed-…-windows-x64.exe` from [Releases](../../releases) and run it; there is no installer. It needs Microsoft Edge WebView2, which Windows 10 and 11 already have. Open a file by dragging it onto the window or onto `offsed.exe`, or with *Open with*.

The program is not code-signed yet, so Windows SmartScreen may warn before the first start, and a PC with Smart App Control turned on blocks it. Until it is signed, the web version below does the same job.

### In a browser

The editor is one self-contained web page. Files are opened and saved on your own computer; nothing is uploaded. Build it with the steps below, then open `editor/dist/index.html`; it works straight from disk, offline too.

### Building

```bash
web/build.sh dist/tools.html             # the WebAssembly core (needs the wasm32-unknown-unknown target and wasm-bindgen-cli 0.2.130)
cd editor && npm ci && node build.mjs     # the editor page: editor/dist/index.html
cd ../app && cargo build --release        # the desktop app: app/target/release/offsed.exe
```

The core that reads and writes Word files is Rust ([`src/docx.rs`](src/docx.rs)); the page uses ProseMirror; the desktop app is [Tauri](https://tauri.app).

## Command line: `sed` for Office files

The `offsed` command reads, finds-and-replaces and mail-merges `.docx`, `.pptx` and `.xlsx` with every font, colour and layout kept exactly as it was.

```bash
offsed replace "ACME Corp" "Globex Inc" *.docx *.pptx *.xlsx
```

### Why

Office tools usually either *read* files or *generate* new ones. Editing an existing file without breaking it is the hard part, because Word and PowerPoint split one line of text across many formatted "runs":

```xml
<w:r><w:rPr><w:b/></w:rPr><w:t>AC</w:t></w:r><w:r><w:t>ME</w:t></w:r>
```

A naive search for `ACME` in the XML finds nothing. `offsed` joins the runs of each paragraph, searches the joined text, and writes the result back into the original runs. Only the changed text nodes are touched; every other byte of the file is copied as is.

- One single binary for Word, PowerPoint and Excel
- Formatting is preserved, including text split across bold, coloured or styled runs
- Finds text in headers, footers, tables, text boxes, speaker notes, chart titles and Excel shapes
- Excel formulas are never touched
- Fast: replacing text in 100,000 Excel cells takes about 0.4 s (an openpyxl script needs about 6 s)
- Safe by default: writes `NAME-edited.EXT` unless you pass `--in-place`
- Wildcards like `*.docx` work on Windows too

### Install

Download `offsed-cli-…` for your system from [Releases](../../releases), or with Rust installed:

```bash
cargo install --git https://github.com/HH-347/offsed
```

### Try the examples

The [`examples`](examples) folder has a Word invitation template, a guest list, a slide deck and a spreadsheet. On Windows, double-click `examples\demo.bat` next to `offsed.exe`; it runs `dump`, `replace` and `fill` and opens the results.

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

makes `out/Alice invitation.docx`, `out/Bob invitation.docx`, … `{{_n}}` is the row number. A replacement takes the formatting of the first character of its placeholder.

### Batch tools in the browser

The [`web`](web) folder builds replace and mail merge as one web page (`web/build.sh dist/tools.html`). Files are processed in the browser and never uploaded.

### Limits

- Text is matched within one paragraph (or one Excel cell). A line break inside a paragraph also splits it.
- Old binary formats (`.doc`, `.ppt`, `.xls`) are not supported; save them as the newer format first.
- Sheet names and Excel comments are not edited yet.

## License

MIT

---

## 中文说明

**不用装 Office 的小巧 Word 编辑器。** 打开 `.docx`，改文字、改格式、保存。只有一个 `offsed.exe`，不用安装，断网也能用，打开很快。同一个编辑器也能在浏览器里用。

Excel 和 PowerPoint 正在制作中。offsed 免费开源，是为了帮人解决问题，不是为了卖。

### 能做什么

按大多数人平时用 Word 的功能来做：

- 新建、打开、保存、另存为、打印、导出 PDF（打印时选“另存为 PDF”）
- 剪切、复制、粘贴、撤销、重做、查找和替换
- 字体、字号（含初号到六号）、加粗、倾斜、下划线、删除线、上标、下标、字体颜色、突出显示、清除格式
- 对齐、项目符号、编号、缩进、首行缩进、行距、标题样式
- 插入图片（拖角改大小）、表格（增删行列）、分页符、链接
- 字数统计、缩放、中英文界面

改不了的内容会原样保留：批注、修订、文本框、域、公式显示为灰色，保存时一个字都不动。页眉页脚目前只能看。旧的 `.doc` 文件请先另存为 `.docx`。

### 下载

在 [Releases](../../releases) 下载 `offsed-…-windows-x64.exe`，双击就能用，不用安装。需要 WebView2（Windows 10 和 11 自带）。可以把文件拖到窗口或 `offsed.exe` 上打开，也可以用“打开方式”。

程序目前还没有数字签名，第一次运行时 Windows 可能提示风险；开启了“智能应用控制”的电脑会直接拦截。签名之前，可以先用浏览器版，功能一样。

### 命令行工具

另外还有 `offsed` 命令行工具（Releases 里的 `offsed-cli-…`），用来批量替换和批量生成文件：


**Office 文件版的 `sed`。** 一个命令行程序搞定 Word、PowerPoint、Excel：查看文字、批量替换、按表格批量生成文件。不需要装 Office，也不需要 Python。改完以后字体、颜色、排版完全不变。

#### 快速试用

`examples` 文件夹里有请柬模板、宾客名单、PPT 和 Excel 示例。Windows 上双击 `examples\demo.bat`（和 `offsed.exe` 放在一起），就能看到三个命令的效果，结果会自动打开。

#### 常用命令

```bash
# 查看文件里的全部文字
offsed dump 报告.docx

# 批量替换（默认另存为 文件名-edited，加 --in-place 才覆盖原文件）
offsed replace "旧公司名" "新公司名" *.docx *.pptx *.xlsx

# 正则替换
offsed replace -r '(\d{4})年' '$1 年' 合同.docx

# 批量生成：模板里写 {{姓名}}，CSV 第一行写列名
offsed fill 请柬模板.docx 宾客名单.csv -o 输出 --name "{{姓名}} 请柬"
```

CSV 可以直接用 Excel 另存为 “CSV UTF-8”，中文不会乱码。

#### 为什么不会弄乱格式

Word 和 PPT 常常把一句话拆成好几段，每段有自己的格式（比如一个字加粗、一个字变红）。`offsed` 会先把同一段落的文字拼起来再查找，替换后写回原来的格式段里；文件中其他内容一个字节都不动。
