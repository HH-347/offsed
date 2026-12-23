# The spreadsheet engine

offsed's spreadsheets run on [IronCalc](https://github.com/ironcalc/IronCalc), an open-source engine written in Rust, and use its view. This folder says which version, and how offsed changes it:

- `ironcalc.rev` is the commit it starts from.
- `patches/offsed.patch` is what offsed changes, in one patch.
- `build.sh` fetches that commit, applies the patch and builds everything into `editor/engine/`.

What the patch does, roughly:

- **Files.** It opens workbooks that IronCalc couldn't: without styles, "strict" ones, with cells that don't say where they are, with what-if tables. It reads rows in any order.
- **Rows, columns, copy and paste.** Text that looks like a number ("00123", an 18-digit ID) stays text when it is moved, copied or filled. Ranges, named ranges and conditional formats follow when their first or last row is deleted or moved.
- **What you type.** Phone numbers, codes and dates are read the way Excel reads them, with the date order of your region.
- **Speed.** Lookups over whole columns no longer look at a million empty cells.
- **New.** Sorting, filters, searching, input methods such as Pinyin typed straight into a cell, and saving a cell you are still typing in.

Loading and saving files is done by offsed itself ([`src/xlsx`](../src/xlsx)): only the cells you changed go into the file, everything else in it stays as it was.

To work on the engine, clone IronCalc, check out that commit, apply the patch, and build your copy with `IRONCALC=/path/to/it engine/build.sh`.
