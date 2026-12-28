**Test version.** A small editor for Word, Excel and PowerPoint files. Download the `.exe` below and double-click it. There's nothing to install, and it works offline.

If your PC won't run it, take the `web.html` file instead: save it, double-click it, and the same kind of editor opens in Chrome or Edge. It works offline too, and your files don't leave your computer.

**New in this version**

- **No browser inside any more.** Until now offsed was a web page in a window, and needed WebView2, a part of Microsoft Edge. I've rewritten all of it in Rust, the pages, the spreadsheet, the slides and every button, so the one `.exe` really is everything it needs. On the same PC, a small Word file now opens in 0.1 seconds instead of 0.7, and takes 40 MB of memory instead of 390. The `.exe` itself got bigger for that, 9 MB instead of 6.4.
- Excel: drag the corner of a cell down, and dates, months, weekdays, times and things like "Item 1" go on by themselves. The last version made nonsense of dates there.
- Excel: clearing or formatting a whole sheet is quick now. And if you copy a table whose first cell is empty, its first row no longer shifts when you paste it into another program.
- PowerPoint: print two, four or six slides on a page.
- Photos taken with a phone no longer lie on their side when you put them into a file.
- Should offsed ever crash, it starts again and brings back what you had open, unsaved changes included.
- Fixed: if you added a sheet and never typed in it, the saved Excel file couldn't be opened again. Files that happened to open now.

**Good to know**

- It isn't code-signed yet. Windows may say "Windows protected your PC": click *More info*, then *Run anyway*. A PC with Smart App Control turned on will block it, so use the web version there.
- Comments, tracked changes, charts and SmartArt can't be edited. They're kept as they are.
- Old `.doc`, `.xls` and `.ppt` files and files with a password don't open.
- If you used an earlier version: it kept its settings in `%LOCALAPPDATA%\io.github.hh-347.offsed`, and this one doesn't use that folder. You can delete it.
