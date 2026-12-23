**Test version.** A small editor for Word, Excel and PowerPoint files. Download the `.exe` below and double-click it. There's nothing to install, and it works offline.

If your PC won't run it, take the `web.html` file instead: save it, double-click it, and the same editor opens in Chrome or Edge. It works offline too, and your files don't leave your computer.

**New in this version**

- Excel files keep everything offsed doesn't show: charts, pictures, drop-down lists, filters, table styles, protection. Before, saving lost them.
- Formulas give what they give in Excel. I compared the results with those Excel had saved in more than 300 workbooks, and fixed what came out different: sums over several sheets, `SUMIF` and `COUNTIF` with percentages or dates, averages and `SUMPRODUCT` with conditions, `XLOOKUP`, Chinese date formats, fractions, red negative numbers.
- Cells that take their numbers from another file show the last ones Excel saved, not an error.
- Excel can sort, filter, search and print, and opens CSV files.
- Text like "00123" or a long ID number stays as it is when you copy, move or fill cells.
- Word shows real pages, with headers, footers and footnotes. You can change headers, footers, paper size and margins, and fill in forms.
- PowerPoint: change text in tables and groups, print, save as PDF.
- After a crash, offsed offers you the text you hadn't saved.
- Closing the window or pressing Ctrl+S while you're still typing in a cell or a text box no longer loses what you typed.
- Chinese, Japanese and Korean can be typed straight into a cell.
- Files that try to load something from the internet can't.

**Good to know**

- It needs WebView2, which Windows 10 and 11 already have.
- It isn't code-signed yet. Windows may say "Windows protected your PC": click *More info*, then *Run anyway*. A PC with Smart App Control turned on will block it, so use the web version there.
- Comments, tracked changes, charts and SmartArt can't be edited. They're kept as they are.
- Old `.doc`, `.xls` and `.ppt` files and files with a password don't open.
