# Privacy

offsed doesn't collect anything. There is no account, no server, no usage statistics and no update check. Your files are read from where you open them and written where you save them, and nowhere else. The program can't load anything from the internet either, even if a document asks it to.

## What it keeps on your computer

- **A copy of unsaved work.** While a file has changes you haven't saved, offsed writes a copy of it every half minute, so that a crash or a power cut doesn't cost you your work. The copy is deleted as soon as you save, or close the file without saving. After a crash it stays until you restore or delete it on the start screen.
- **The names of the last eight files you opened**, for the list on the start screen (desktop version only).
- **The language you picked.**

In the desktop version all of this is in `%LOCALAPPDATA%\io.github.hh-347.offsed`. In the web version it's in the browser's storage for that page. Delete it and nothing is left.

## What other programs may do

The desktop version draws its window with Microsoft's WebView2, which is a part of Windows and follows the diagnostic settings you chose in Windows. If you download offsed from GitHub, GitHub sees that, as with any website.

## Questions

Open an [issue](https://github.com/HH-347/offsed/issues). Please don't attach private documents to it, because everyone can read it.
