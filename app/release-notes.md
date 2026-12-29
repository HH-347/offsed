**Test version.** A small editor for Word, Excel and PowerPoint files. Download the `.exe` below and double-click it. There's nothing to install, and it works offline.

If your PC won't run it, take the `web.html` file instead: save it, double-click it, and the same kind of editor opens in Chrome or Edge. It works offline too, and your files don't leave your computer.

**New in this version**

- **No browser inside any more.** Until now offsed was a web page in a window, and needed WebView2, a part of Microsoft Edge. I've rewritten all of it in Rust, the pages, the spreadsheet, the slides and every button, so the one `.exe` really is everything it needs. On the same PC, a small Word file now opens in 0.1 seconds instead of 0.7, and takes 40 MB of memory instead of 390. The `.exe` itself got bigger for that, 9 MB instead of 6.4.
- Excel: drag the corner of a cell down, and dates, months, weekdays, times and things like "Item 1" go on by themselves. The last version made nonsense of dates there.
- Excel: clearing or formatting a whole sheet is quick now. And if you copy a table whose first cell is empty, its first row no longer shifts when you paste it into another program.
- PowerPoint: print two, four or six slides on a page.
- PowerPoint: copy and paste whole things, not only their text: pictures, tables, coloured boxes, and complete slides, also from one file into another. Tab and Shift+Tab move a line in and out, and Delete removes the slide you clicked in the list.
- Excel: columns get wider by themselves when a date or a long number needs it, instead of showing `#####`. Alt+Enter really starts a second line. In a percent cell, 15 means 15%.
- Excel: merging cells that all have something in them asks you first. Before, it just refused.
- Photos taken with a phone no longer lie on their side when you put them into a file.
- Should offsed ever crash, it starts again and brings back what you had open, unsaved changes included.

**Fixed**

- Excel, and this one matters: with a filter on, Delete, copying and deleting rows also hit the rows the filter was hiding. Now only the rows you can see are touched. Version 0.1.0-preview.3 and older do have this bug.
- Excel: if you added a sheet and never typed in it, the saved file couldn't be opened again. Files that happened to open now.
- PowerPoint: after deleting slides, a file with sections, custom shows or links between slides still pointed to them.
- Word: the text of a text box showed up twice.
- Web version: on a phone, a new Word document only took taps in a thin strip at the top. After the last slide of a show you ended up on an empty "slide NaN". And a number too long for its column lost its first digits, so you read a different number.

**Good to know**

- It isn't code-signed yet. Windows may say "Windows protected your PC": click *More info*, then *Run anyway*. A PC with Smart App Control turned on will block it, so use the web version there.
- Comments, tracked changes, charts and SmartArt can't be edited. They're kept as they are.
- Old `.doc`, `.xls` and `.ppt` files and files with a password don't open.
- If you used an earlier version: it kept its settings in `%LOCALAPPDATA%\io.github.hh-347.offsed`, and this one doesn't use that folder. You can delete it.
