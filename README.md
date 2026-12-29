# offsed

A small, free editor for Word, Excel and PowerPoint files that you don't have to install.

Most people don't actually need Office. They need to open the file someone emailed them, fix a typo, change a date, update a few numbers or swap a name on a slide, and send it back. The usual options for that are paying for Microsoft 365, installing a few gigabytes of LibreOffice, putting up with WPS and its ads, or uploading the file to some website and hoping it comes back looking the same.

offsed is what I wanted instead. It's a single `offsed.exe` of about 9 MB, and that is all of it: no Office, no browser engine, no .NET, no installer. Double-click it and you're editing. It doesn't need the internet, doesn't ask you to sign in and never sends your files anywhere. When you save, you get a normal `.docx`, `.xlsx` or `.pptx` back. What offsed can't show or edit, like a chart, stays in the file.

It's free and open source. I made it because I had this problem myself, not to sell anything.

## Who it's for

If you open Office files now and then rather than all day, this is for you. A few people I had in mind:

- You get the odd Word or Excel file and a subscription feels silly for that.
- Your laptop is old or cheap, and a big office suite is slow on it or won't fit. offsed starts in a blink and gets by with about 40 MB of memory.
- You're on a work or school computer where you can't install software. offsed isn't installed, so there's no admin password to ask for. It runs fine from your Downloads folder or a USB stick.
- The file is private (a contract, a payslip, a CV, a medical letter) and you'd rather not upload it to an online converter just to change one line.
- You have a pile of files to change at once, like 200 certificates from a name list or an old company name in every template. The command-line tool further down does that in seconds.

It's probably not for you if you write long documents with tracked changes, build financial models full of charts and pivot tables, or design presentations from scratch with animations. Use the real thing for those. offsed doesn't try to replace it, only to cover the everyday stuff.

## What you can do

**Word.** Type and format text: fonts and sizes (Chinese size names too), bold, italic, underline, colours and highlight. Headings, bullets and numbering, indents and line spacing, tables, pictures, page breaks and links. You see the text on real pages, with headers, footers and footnotes, and can change the headers and footers, the paper size and the margins. Forms can be filled in: click a field and type, pick or tick. There's find and replace and a word count, and you can print or save as PDF.

**Excel.** Edit cells and formulas, which recalculate as you type. Work with several sheets, format numbers, fonts, colours and borders, merge cells, and insert or delete rows and columns. Sort, filter, search and print. CSV files open too, and keep their leading zeros. The spreadsheet part is built on [IronCalc](https://www.ironcalc.com), an open-source spreadsheet engine, with [some changes](engine).

**PowerPoint.** Change the text on a slide, also in tables and groups, with the same formatting tools as Word. Move, resize and copy shapes, tables and pictures, and add text boxes and pictures of your own. Add slides from the deck's own layouts, copy, delete and reorder slides, or bring some over from another file. Print or save as PDF, and present full screen with F5.

If the program or the computer crashes, offsed offers you the unsaved text the next time it starts. The interface is in English or Chinese.

## What it doesn't do yet

Better you hear it from me than find out halfway through:

- Old `.doc`, `.xls` and `.ppt` files don't open. Save them in the newer format first.
- Files with a password don't open either.
- In Word, comments, tracked changes, text boxes, equations and the text of footnotes can't be edited. They're saved untouched. Text in columns shows as one column, and a page can end a few lines earlier or later than in Word.
- In Excel, charts, pictures, comments and pivot tables aren't shown. They stay in the file, but they won't be on a printout.
- In PowerPoint, charts and SmartArt show as grey boxes. They're kept as they are, you just can't edit them.
- The program isn't code-signed yet. The first time you run it, Windows SmartScreen will warn you (click *More info*, then *Run anyway*). A PC with Smart App Control turned on will refuse to run it at all.

## Getting it

Download `offsed-…-windows-x64.exe` from [Releases](../../releases) and double-click it. That's the whole setup.

It runs on Windows 10 and 11 and needs nothing else to be there. To open a file, use the *Open* button, drag the file into the window, or right-click the file and pick *Open with*.

There's also a web version, `offsed-…-web.html`: the same kind of editor as one HTML file. Save it, double-click it, and it runs in Chrome or Edge, also offline, with your files never leaving your computer. That's handy on a PC that won't run unsigned programs, and on a Mac or Linux.

## The command-line tool

For changing lots of files at once there's a separate `offsed` command. It finds and replaces text in Word, PowerPoint and Excel files, and it can fill a template from a spreadsheet, one file per row. Fonts, colours and layout stay as they were.

```bash
offsed replace "ACME Corp" "Globex Inc" *.docx *.pptx *.xlsx
```

That last part is harder than it sounds. Word and PowerPoint often split a single word into several pieces, each with its own formatting, so a plain search for `ACME` in the file finds nothing:

```xml
<w:r><w:rPr><w:b/></w:rPr><w:t>AC</w:t></w:r><w:r><w:t>ME</w:t></w:r>
```

offsed joins the pieces of each paragraph, searches that, and puts the new text back into the same pieces. It also looks in headers, footers, tables, text boxes, speaker notes, chart titles and Excel shapes, and it leaves Excel formulas alone. Changing 100,000 cells takes about 0.4 seconds; the same job as an openpyxl script takes about 6. By default it writes `NAME-edited.EXT` next to your file and only overwrites the original if you add `--in-place`.

Get `offsed-cli-…` for your system from [Releases](../../releases), or build it with Rust:

```bash
cargo install --git https://github.com/HH-347/offsed
```

The [`examples`](examples) folder has a Word invitation, a guest list, a slide deck and a spreadsheet to try it on. On Windows, put `examples\demo.bat` next to `offsed.exe` and double-click it.

### Commands

```bash
offsed dump report.docx                                     # print all the text
offsed dump deck.pptx --json                                # one JSON object per line, for scripts
offsed dump budget.xlsx                                     # every cell with its address, e.g. [Sheet1!B2] 42

offsed replace "2025" "2026" deck.pptx                      # writes deck-edited.pptx
offsed replace -i "acme" "Globex" *.docx --in-place         # ignore case, overwrite
offsed replace -r '(\d{4})-(\d\d)-(\d\d)' '$3/$2/$1' a.docx # regex with capture groups
offsed replace -n "TODO" "" *.docx                          # dry run: only count
offsed replace "Old Brand" "New Brand" deck.pptx --masters  # also slide masters and layouts
```

### Mail merge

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

You get `out/Alice invitation.docx`, `out/Bob invitation.docx` and so on. `{{_n}}` is the row number. Each value takes the look of its placeholder, so a bold red `{{name}}` turns into a bold red name.

A few limits: a match has to sit inside one paragraph (or one Excel cell), old `.doc`, `.ppt` and `.xls` files don't work, and sheet names and Excel comments aren't changed yet.

## Building it yourself

For the Windows program you need Rust and nothing else:

```bash
engine/fetch.sh                           # gets the spreadsheet engine (once)
cd app && cargo build --release           # app/target/release/offsed.exe
```

It also builds and runs on Linux, though I only make releases for Windows so far.

The program is written in Rust from top to bottom. The code that reads and writes Office files is in [`src`](src) ([`docx.rs`](src/docx.rs), [`xlsx`](src/xlsx), [`pptx.rs`](src/pptx.rs)), and the window in [`app`](app). [egui](https://github.com/emilk/egui) does the toolbars and dialogs, [parley](https://github.com/linebender/parley) the lines of text and [vello_cpu](https://github.com/linebender/vello) the painting, without a graphics card.

The web version is a page of its own. It needs the `wasm32-unknown-unknown` target, wasm-bindgen-cli 0.2.130 and Node 22, and uses ProseMirror and the view of IronCalc:

```bash
(cd editor && npm ci)
engine/build.sh                           # the spreadsheet engine for the web (takes a few minutes, once)
web/build.sh dist/tools.html              # the WebAssembly core
(cd editor && node build.mjs && npm test) # the page: editor/dist/index.html
```

## Privacy

offsed has no server and collects nothing. [PRIVACY.md](PRIVACY.md) says what it keeps on your computer, and where.

## License

MIT. The licences of everything offsed is made with are in [notices.txt](app/notices.txt) (for the web version, [here](editor/src/notices.txt)), and in the program under *About offsed*.
