# offsed

**`sed` for Office files.** Read, find-and-replace and mail-merge `.docx`, `.pptx` and `.xlsx` from the command line, with no Microsoft Office, no Python and no LibreOffice. Every font, colour and layout stays exactly as it was.

[中文说明](#中文说明)

```bash
offsed replace "ACME Corp" "Globex Inc" *.docx *.pptx *.xlsx
```

## Why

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

## Install

Download a binary from [Releases](../../releases), or with Rust installed:

```bash
cargo install --git https://github.com/HH-347/offsed
```

### Try the examples

The [`examples`](examples) folder has a Word invitation template, a guest list, a slide deck and a spreadsheet. On Windows, double-click `examples\demo.bat` next to `offsed.exe`; it runs `dump`, `replace` and `fill` and opens the results.

## Usage

### Print all text

```bash
offsed dump report.docx
offsed dump deck.pptx --json        # one JSON object per line, good for scripts and AI agents
offsed dump budget.xlsx             # every cell with its address, e.g. [Sheet1!B2] 42
```

### Find and replace

```bash
offsed replace "2025" "2026" deck.pptx                    # writes deck-edited.pptx
offsed replace -i "acme" "Globex" *.docx --in-place        # ignore case, overwrite
offsed replace -r '(\d{4})-(\d\d)-(\d\d)' '$3/$2/$1' a.docx # regex with capture groups
offsed replace -n "TODO" "" *.docx                         # dry run: count only
offsed replace "Old Brand" "New Brand" deck.pptx --masters # also slide masters and layouts
```

### Mail merge: one file per row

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

## Web app

The [`web`](web) folder builds the same tools as a single web page: the Rust code is compiled to WebAssembly, so files are processed in the browser and never uploaded. Run `web/build.sh` (needs the `wasm32-unknown-unknown` target and `wasm-bindgen-cli`); the page lands in `dist/index.html` and also works when opened straight from disk.

## Limits

- Text is matched within one paragraph (or one Excel cell). A line break inside a paragraph also splits it.
- Old binary formats (`.doc`, `.ppt`, `.xls`) are not supported; save them as the newer format first.
- Sheet names and Excel comments are not edited yet.

## License

MIT

---

## 中文说明

**Office 文件版的 `sed`。** 一个命令行程序搞定 Word、PowerPoint、Excel：查看文字、批量替换、按表格批量生成文件。不需要装 Office，也不需要 Python。改完以后字体、颜色、排版完全不变。

### 快速试用

`examples` 文件夹里有请柬模板、宾客名单、PPT 和 Excel 示例。Windows 上双击 `examples\demo.bat`（和 `offsed.exe` 放在一起），就能看到三个命令的效果，结果会自动打开。

### 常用命令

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

### 为什么不会弄乱格式

Word 和 PPT 常常把一句话拆成好几段，每段有自己的格式（比如一个字加粗、一个字变红）。`offsed` 会先把同一段落的文字拼起来再查找，替换后写回原来的格式段里；文件中其他内容一个字节都不动。
