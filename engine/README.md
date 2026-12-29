# The libraries offsed changes

offsed's spreadsheets run on [IronCalc](https://github.com/ironcalc/IronCalc), an open-source engine written in Rust, and the web version uses its view, too. The program paints its documents with [vello_cpu](https://github.com/linebender/vello), and [egui](https://github.com/emilk/egui) lays out the texts of its toolbars and dialogs with epaint. offsed changes IronCalc in many places and the other two in one, and this folder says how:

- `ironcalc.rev` has the two commits of IronCalc it starts from: a recent one for the engine, and an older one for the view (`webapp/`), which is smaller and has all we need.
- `patches/` is what offsed changes, one patch for each.
- `fetch.sh` gets them and applies the patches: the results are in `build/`, and the program in `../app` is built with them.
- `build.sh` does the same and then builds the engine and its view for the web page, into `editor/engine/`.

## IronCalc

What the patch does, roughly:

- **Results.** Number and date formats show what Excel shows, `yyyy年m月d日` and `[>=1000000]0.0,,"M"` included. `SUM(Jan:Mar!B5)` works, `SUMPRODUCT` takes any function inside it, `COUNTIF` reads `">50%"` as a number, and functions for one value also work on lists. Formulas with cells of another file, or with a function that isn't there, keep the value the file has for them.
- **Files.** It opens workbooks that IronCalc couldn't: without styles, "strict" ones, with cells that don't say where they are, with what-if tables. It reads rows in any order.
- **Rows, columns, copy and paste.** Text that looks like a number ("00123", an 18-digit ID) stays text when it is moved, copied or filled. Ranges, named ranges and conditional formats follow when their first or last row is deleted or moved. The text of a copy, for other programs, has the empty cells at its beginning, too.
- **What you type.** Phone numbers, codes and dates are read the way Excel reads them, with the date order of your region. In a percent cell 15 is 15%, Alt+Enter starts a new line, and a column gets wide enough for a date or a long number, unless you gave it a width. A number that has no room still shows as `####`, never cut off.
- **Speed.** Formulas over whole columns, rows or sheets no longer look at millions of empty cells, and tens of thousands of merged cells are no trouble.
- **Filters.** Rows that a filter hides are left alone: clearing, deleting, copying, pasting, filling and formatting only reach the rows you can see.
- **New.** Sorting, filters, searching, input methods such as Pinyin typed straight into a cell, and saving a cell you are still typing in. Filling goes on with dates, times, `Item 1` and the names of days and months, in Chinese too.
- **Whole columns, rows and sheets.** Formatting, clearing or copying them no longer makes a cell for each place, which with everything selected took all the memory there is. No formula makes an array or a text that large, either, and the cells of a long result are gone when its formula is.
- **Size.** Without its feature `full` the engine leaves out the tables of all time zones and the large regular expressions; the program needs neither.

Loading and saving files is done by offsed itself ([`src/xlsx`](../src/xlsx)): only the cells you changed go into the file, everything else in it stays as it was.

To work on the engine, run `engine/fetch.sh` once: `engine/build/ironcalc` is then a copy with the patch applied, and stays as it is until the patch changes. Change it there; `IRONCALC=/path/to/it engine/build.sh` builds a copy somewhere else for the web page.

## vello_cpu

It keeps the letters it has painted in large pictures, to use them again. One of these took 64 MB of memory, and was gone through again with each new letter. In offsed one takes 4 MB, there are more of them if needed, and the first picture of the window is there in a third of the time.

## epaint

It counted some letters of Arabic and Hebrew words twice. In a text field the cursor then went to places behind the end of the text, and that ended the program.
