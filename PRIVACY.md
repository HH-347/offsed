# Privacy

offsed doesn't collect anything. There is no account, no server, no usage statistics and no update check. Your files are read from where you open them and written where you save them, and nowhere else. The program can't load anything from the internet either, even if a document asks it to.

## What it keeps on your computer

- **A copy of unsaved work.** While a file has changes you haven't saved, offsed writes a copy of it every half minute, so that a crash or a power cut doesn't cost you your work. The copy is deleted as soon as you save, or close the file without saving. After a crash it stays until you restore or delete it on the start screen.
- **The names of the last eight files you opened**, for the list on the start screen (desktop version only).
- **The language you picked.**
- **The place of the last crash in the program**, if there was one: one line like `offsed 0.1.0 on windows: src/word/pages.rs:120:9`, with nothing about your files (desktop version only).

In the desktop version all of this is in `%LOCALAPPDATA%\offsed`. In the web version it's in the browser's storage for that page. Delete it and nothing is left.

## What other programs may do

If you download offsed from GitHub, GitHub sees that, as with any website. When you click a link in a document, your browser opens it.

## Questions

Open an [issue](https://github.com/HH-347/offsed/issues). Please don't attach private documents to it, because everyone can read it.
