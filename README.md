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

我自己电脑上没装 Office，也不想装 WPS。平时只是偶尔要改个 Word 文件：改几个字、调一下字号、加个表格，为这点事装一个几个 G 的软件，实在不值得。所以做了 offsed。

它就是一个 `offsed.exe`，几 MB 大，双击就开，不用安装，没网也能用。打开 `.docx`，改完直接保存，还是原来的 Word 文件。

现在只做了 Word，Excel 和 PowerPoint 在做。完全免费，代码公开。

### 能做些什么

功能不多，挑的是平时用得最多的那些：

- 新建、打开、保存、另存为，打印，或者打印时选“另存为 PDF”
- 复制粘贴、撤销、查找替换
- 改字体和字号（五号、小四这种也有），加粗、斜体、下划线、删除线、上下标、字体颜色、高亮
- 对齐、项目符号、编号、缩进、首行缩进、行距、标题样式
- 插图片（拖右下角调大小）、插表格、分页符、链接
- 字数统计、缩放，界面可以切中文或英文

有些东西它改不了，比如批注、修订记录、文本框、公式。这些会显示成灰色，你不用管，保存时会原封不动留着。页眉页脚暂时只能看，不能改。

老的 `.doc` 格式打不开，得先用别的软件另存成 `.docx`。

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
