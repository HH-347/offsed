# The spreadsheet engine

offsed's spreadsheets run on [IronCalc](https://github.com/ironcalc/IronCalc), an open-source engine written in Rust, and use its view. This folder says which version, and how offsed changes it:

- `ironcalc.rev` has the two commits it starts from: a recent one for the engine, and an older one for the view (`webapp/`), which is smaller and has all we need.
- `patches/offsed.patch` is what offsed changes, in one patch.
- `fetch.sh` fetches those commits, puts them together and applies the patch: the result is in `build/ironcalc`, and the program in `../app` is built with it.
- `build.sh` does the same and then builds the engine and its view for the web page, into `editor/engine/`.

What the patch does, roughly:

- **Results.** Number and date formats show what Excel shows, `yyyy年m月d日` and `[>=1000000]0.0,,"M"` included. `SUM(Jan:Mar!B5)` works, `SUMPRODUCT` takes any function inside it, `COUNTIF` reads `">50%"` as a number, and functions for one value also work on lists. Formulas with cells of another file, or with a function that isn't there, keep the value the file has for them.
- **Files.** It opens workbooks that IronCalc couldn't: without styles, "strict" ones, with cells that don't say where they are, with what-if tables. It reads rows in any order.
- **Rows, columns, copy and paste.** Text that looks like a number ("00123", an 18-digit ID) stays text when it is moved, copied or filled. Ranges, named ranges and conditional formats follow when their first or last row is deleted or moved.
- **What you type.** Phone numbers, codes and dates are read the way Excel reads them, with the date order of your region.
- **Speed.** Lookups over whole columns no longer look at a million empty cells.
- **New.** Sorting, filters, searching, input methods such as Pinyin typed straight into a cell, and saving a cell you are still typing in. Filling goes on with dates, times, `Item 1` and the names of days and months, in Chinese too.
- **Size.** Without its feature `full` the engine leaves out the tables of all time zones and the large regular expressions; the program needs neither.

Loading and saving files is done by offsed itself ([`src/xlsx`](../src/xlsx)): only the cells you changed go into the file, everything else in it stays as it was.

To work on the engine, run `engine/fetch.sh` once: `engine/build/ironcalc` is then a copy with the patch applied, and stays as it is until the patch changes. Change it there; `IRONCALC=/path/to/it engine/build.sh` builds a copy somewhere else for the web page.
