//! Word files: pages to type on, with their headers and footers, tables, pictures and
//! the fields of forms.

mod bars;
pub use bars::Day;
mod boxes;
mod commands;
mod draw;
mod look;
mod pages;
mod paste;

use crate::app::{Built, Cx, Document, Tools};
use crate::canvas::{Canvas, Ink, Pictures};
use crate::host::{Clip, Kind};
use crate::i18n::{fill, t};
use crate::rich::doc::*;
use crate::rich::edit::{Editor, Fragment, set_grid, word_at};
use crate::rich::format::{self, Command};
use crate::rich::keys::{Act, Places, typing};
use crate::rich::{clip, find};
use crate::text::{Look, TextEngine};
use crate::tools::{Find, FindBar, scrollbar};
use boxes::{BlockBox, Boxes};
use draw::{Hits, Selected, Sheet, side_box};
use egui::{Color32, CursorIcon, Key, PointerButton, Pos2, Rect, Sense, Stroke, Ui, Vec2, pos2, vec2};
use look::{Props, Styles, TableLook, WordDress};
use offsed::docx::WordDoc;
use pages::{Layout, Notes, Paper, Source, lay_out};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Points of the paper in those of the window, at 100 %
const FULL: f32 = 4.0 / 3.0;
/// Around the sheets, in points of the paper
const AROUND: f32 = 18.0;
/// How long a picture may wait for the layout of a long text
const BUDGET: Duration = Duration::from_millis(14);
const FOREVER: Duration = Duration::from_secs(3600);

/// Everything that says how the text is laid out, and the layout
struct Book {
    file: WordDoc,
    styles: Rc<Styles>,
    /// Headers and footers by the name of their part
    parts: HashMap<String, Doc>,
    notes: Notes,
    even_odd: bool,
    boxes: Boxes,
    layout: Layout,
    /// The text that is laid out
    laid: Option<Doc>,
    /// Something besides the text has changed
    stale: bool,
    printed: bool,
}

impl Book {
    fn lay(&mut self, engine: &mut TextEngine, doc: &Doc, time: Duration) {
        let same = !self.stale && self.laid.as_ref().is_some_and(|d| d.is_same(doc));
        if same && self.layout.complete {
            return;
        }
        let nothing = Value::Null;
        let paper = Paper::parse(doc.page.as_deref().unwrap_or(&nothing));
        let src = Source { doc, paper: &paper, parts: &self.parts, even_odd: self.even_odd, notes: &self.notes, styles: &self.styles, printed: self.printed };
        self.layout = lay_out(&src, engine, &mut self.boxes, time);
        self.laid = Some(doc.clone());
        self.stale = false;
    }
    /// Lays out at least as far as a place in the text.
    fn lay_to(&mut self, engine: &mut TextEngine, doc: &Doc, to: &Pos) {
        self.lay(engine, doc, BUDGET);
        if !self.layout.complete && self.layout.items.last().is_none_or(|i| i.path[0] <= to.path[0]) {
            self.lay(engine, doc, FOREVER);
        }
    }
    /// The text of a header or footer as a layout of its own, where it is on the desk
    fn side(&mut self, engine: &mut TextEngine, page: usize, kind: &str, doc: &Doc) -> Layout {
        let Some(p) = self.layout.pages.get(page) else { return Layout::default() };
        let (corner, wide) = (vec2(p.x, p.y), p.wide);
        let (at, stack) = side_box(engine, &mut self.boxes, &self.styles, self.printed, &self.layout, page, kind, doc);
        Layout::of_stack(&stack, at + corner, wide)
    }
}

/// Where the letters of the text are
struct Body<'a> {
    book: &'a mut Book,
    engine: &'a mut TextEngine,
    page: f32,
}

impl Places for Body<'_> {
    fn caret(&mut self, doc: &Doc, at: &Pos, at_line_end: bool) -> Option<Rect> {
        self.book.lay_to(self.engine, doc, at);
        self.book.layout.caret(at, at_line_end).map(|c| c.1)
    }
    fn beside_line(&mut self, doc: &Doc, at: &Pos, at_line_end: bool, x: f32, down: bool) -> Option<(Pos, bool)> {
        self.book.lay_to(self.engine, doc, at);
        self.book.layout.beside_line(at, at_line_end, x, down)
    }
    fn line_ends(&mut self, doc: &Doc, at: &Pos, at_line_end: bool) -> Option<(Pos, Pos)> {
        self.book.lay_to(self.engine, doc, at);
        self.book.layout.line_ends(at, at_line_end)
    }
    fn hit(&mut self, doc: &Doc, p: Pos2) -> Option<(Pos, bool)> {
        self.book.lay(self.engine, doc, FOREVER);
        self.book.layout.hit(p)
    }
    fn page(&self) -> f32 {
        self.page
    }
}

/// The same for a header or footer
struct Margin<'a> {
    book: &'a mut Book,
    engine: &'a mut TextEngine,
    page: usize,
    kind: &'static str,
}

impl Places for Margin<'_> {
    fn caret(&mut self, doc: &Doc, at: &Pos, at_line_end: bool) -> Option<Rect> {
        self.book.side(self.engine, self.page, self.kind, doc).caret(at, at_line_end).map(|c| c.1)
    }
    fn beside_line(&mut self, doc: &Doc, at: &Pos, at_line_end: bool, x: f32, down: bool) -> Option<(Pos, bool)> {
        self.book.side(self.engine, self.page, self.kind, doc).beside_line(at, at_line_end, x, down)
    }
    fn line_ends(&mut self, doc: &Doc, at: &Pos, at_line_end: bool) -> Option<(Pos, Pos)> {
        self.book.side(self.engine, self.page, self.kind, doc).line_ends(at, at_line_end)
    }
    fn hit(&mut self, doc: &Doc, p: Pos2) -> Option<(Pos, bool)> {
        self.book.side(self.engine, self.page, self.kind, doc).hit(p)
    }
    fn page(&self) -> f32 {
        0.0
    }
}

/// A header or footer that is being typed in
struct Side {
    name: String,
    page: usize,
    kind: &'static str,
    ed: Editor,
}

enum Drag {
    Text,
    /// The size of a picture: which sides go along, and how large it was
    Picture { at: Pos, from: Pos2, way: (f32, f32), size: Vec2, now: Vec2 },
    /// The line right of a column of a table
    Column { table: Path, column: usize, from: f32, now: f32, limits: (f32, f32) },
}

enum Todo {
    Paste { plain: bool },
    PickPicture,
    OpenLink(String),
}

enum Dialog {
    Link { url: String, label: String, had: bool },
    Page(bars::PageSetup),
}

/// What the view was like in the last picture, to see whether the cursor has moved
#[derive(Clone, PartialEq)]
struct Seen {
    version: u64,
    anchor: Pos,
    focus: Pos,
    side: bool,
}

pub struct Word {
    book: Book,
    main: Editor,
    side: Option<Side>,
    /// What is in the file
    saved: (Doc, HashMap<String, Doc>),
    /// The page, the headers and footers as they were opened
    opened: (Option<Rc<Value>>, HashMap<String, Doc>),
    unsaved: bool,
    /// Changes in headers and footers that are closed again
    before: u64,
    pictures: Pictures,
    zoom: f32,
    /// Shows a whole page at once if the window is small
    fit: bool,
    /// The part of the desk that is shown begins here
    top: f32,
    left: f32,
    /// Where the view was in the window
    view: Rect,
    /// Scrolls to the cursor
    follow: bool,
    seen: Option<Seen>,
    blink: Instant,
    drag: Option<Drag>,
    hits: Hits,
    find: Option<FindBar>,
    todo: Option<Todo>,
    to_clipboard: Option<Clip>,
    dialog: Option<Dialog>,
    /// A field of a form that is being filled in
    filling: Option<bars::Filling>,
    color: Ink,
    highlight: &'static str,
    number: u64,
    /// Words and characters, and the version they are of
    counted: (u64, (usize, usize)),
}

fn new_number() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1 << 40);
    NEXT.fetch_add(1 << 8, Ordering::Relaxed)
}

/// How text looks where no table says otherwise
fn plain_dress(styles: &Styles) -> WordDress<'_> {
    WordDress { styles, around: None, notes: None, page: None, note: None, printed: false }
}

impl Word {
    pub fn open(bytes: Vec<u8>) -> anyhow::Result<Word> {
        Self::from_file(WordDoc::open(bytes)?)
    }
    pub fn blank() -> anyhow::Result<Word> {
        Self::from_file(WordDoc::blank()?)
    }
    fn from_file(file: WordDoc) -> anyhow::Result<Word> {
        let model = file.model()?;
        let mut doc = Doc::from_json(&model["doc"]);
        doc.page = Some(Rc::new(model["page"].clone()));
        let parts: HashMap<String, Doc> = model["parts"].as_object().into_iter().flatten().map(|(k, v)| (k.clone(), Doc::from_json(v))).collect();
        Ok(Word {
            book: Book {
                file,
                styles: Rc::new(Styles::parse(&model)),
                parts: parts.clone(),
                notes: Notes::parse(&model["notes"]),
                even_odd: model["evenOdd"] == true,
                boxes: Boxes::default(),
                layout: Layout::default(),
                laid: None,
                stale: true,
                printed: false,
            },
            saved: (doc.clone(), parts.clone()),
            opened: (doc.page.clone(), parts),
            main: Editor::new(doc),
            side: None,
            unsaved: false,
            before: 0,
            pictures: Pictures::default(),
            zoom: 1.0,
            fit: true,
            top: -AROUND,
            left: 0.0,
            view: Rect::NOTHING,
            follow: false,
            seen: None,
            blink: Instant::now(),
            drag: None,
            hits: Hits::default(),
            find: None,
            todo: None,
            to_clipboard: None,
            dialog: None,
            filling: None,
            color: Ink::rgb(0xc00000),
            highlight: "yellow",
            number: new_number(),
            counted: (u64::MAX, (0, 0)),
        })
    }

    /// The text that is being typed in: that of the pages, or a header or footer
    fn ed(&self) -> &Editor {
        self.side.as_ref().map_or(&self.main, |s| &s.ed)
    }
    fn ed_mut(&mut self) -> &mut Editor {
        self.side.as_mut().map_or(&mut self.main, |s| &mut s.ed)
    }
    fn scale(&self) -> f32 {
        self.zoom * FULL
    }
    /// A number for this text, so that what is copied knows where it belongs. Each header
    /// and footer has its own: ids mean something else there.
    fn text_number(&self) -> u64 {
        let Some(s) = &self.side else { return self.number };
        let mut names: Vec<&String> = self.book.parts.keys().collect();
        names.sort();
        self.number + 1 + names.iter().position(|n| **n == s.name).unwrap_or(0) as u64
    }

    /// Has to be called after every change of a header or footer.
    fn keep_side(&mut self) {
        if let Some(s) = &self.side {
            if self.book.parts.get(&s.name).is_none_or(|d| !d.is_same(&s.ed.doc)) {
                self.book.parts.insert(s.name.clone(), s.ed.doc.clone());
                self.book.stale = true;
            }
        }
    }

    /// What a table around the cursor says about the text in it
    fn around(&self) -> Option<Props> {
        let ed = self.ed();
        let (a, _) = ed.range();
        let (table, row, cell) = ed.doc.cell_of(&a.path)?;
        let t = ed.doc.table(&table)?;
        Some(TableLook::new(&self.book.styles, t).cell(t, row, cell, t.rows.len()).props)
    }
    /// How the text looks that is selected
    fn now(&self) -> Option<format::Now> {
        let around = self.around();
        format::now(self.ed(), &WordDress { around: around.as_ref(), ..plain_dress(&self.book.styles) })
    }
    fn format(&mut self, command: &Command) {
        let (around, styles) = (self.around(), self.book.styles.clone());
        let dress = WordDress { around: around.as_ref(), ..plain_dress(&styles) };
        format::apply(self.ed_mut(), command, &dress);
    }
    /// How wide the text is where the cursor is, in twentieths of a point
    fn wide(&self) -> f64 {
        let nothing = Value::Null;
        let last = Paper::parse(self.main.doc.page.as_deref().unwrap_or(&nothing));
        let section = match &self.side {
            Some(s) => self.book.layout.pages.get(s.page).map(|p| p.section),
            None => self.book.layout.find(&self.main.focus.path).map(|f| self.book.layout.items[f.0].section),
        };
        let wide = section.and_then(|s| self.book.layout.papers.get(s)).unwrap_or(&last).wide();
        f64::from((wide * 20.0).round())
    }

    // ------------------------------------------------------------ headers and footers

    /// Starts typing in the header or footer of a page.
    fn edit_side(&mut self, page: usize, kind: &'static str, cx: &mut Cx) {
        self.close_side();
        let layout = &self.book.layout;
        let Some(p) = layout.pages.get(page) else { return };
        let even = self.book.even_odd && p.number % 2 == 0;
        let Some(name) = layout.papers[p.section].part(kind, p.first, even) else {
            cx.notes.say(if layout.papers[p.section].first && p.first { t().none_on_first } else { t().none_on_even });
            return;
        };
        if !self.book.parts.contains_key(&name) {
            let attrs = if kind == "footer" { json!({"align": "center"}) } else { json!({}) };
            self.book.parts.insert(name.clone(), Doc::from_json(&json!({"content": [{"type": "paragraph", "attrs": attrs}]})));
            self.book.stale = true;
        }
        let mut ed = Editor::new(self.book.parts[&name].clone());
        ed.go(ed.doc.end(), false);
        self.side = Some(Side { name, page, kind, ed });
        self.find = None;
        self.hits = Hits::default();
        self.follow = true;
        self.blink = Instant::now();
    }
    fn close_side(&mut self) {
        self.keep_side();
        self.filling = None;
        let Some(s) = self.side.take() else { return };
        self.before += s.ed.version;
        self.book.stale = true;
        // one that was never filled in is not there
        if is_empty_new(&s.name, &s.ed.doc) {
            self.book.parts.remove(&s.name);
        }
    }
    /// The header or footer at a point of the desk: on which page, and which one
    fn margin_at(&self, p: Pos2) -> Option<(usize, &'static str)> {
        let layout = &self.book.layout;
        let i = layout.page_near(p.y);
        let page = layout.pages.get(i)?;
        if !page.rect().contains(p) {
            return None;
        }
        if p.y < page.y + page.top {
            Some((i, "header"))
        } else if p.y > page.y + page.tall - page.bottom {
            Some((i, "footer"))
        } else {
            None
        }
    }
    /// The page in the middle of the window
    fn current_page(&self) -> usize {
        let middle = self.top + self.view.height() / self.scale() / 2.0;
        self.book.layout.page_near(middle)
    }
    fn insert_page_field(&mut self, name: &str) {
        let Some(s) = &self.side else { return };
        let layout = &self.book.layout;
        let shown = if name == "PAGE" { layout.pages.get(s.page).map_or(1, |p| p.number as usize) } else { layout.pages.len() };
        let run = |inner: &str| format!("<w:r>{inner}</w:r>");
        let xml = [
            run("<w:fldChar w:fldCharType=\"begin\"/>"),
            run(&format!("<w:instrText xml:space=\"preserve\"> {name} </w:instrText>")),
            run("<w:fldChar w:fldCharType=\"separate\"/>"),
            run(&format!("<w:t>{shown}</w:t>")),
            run("<w:fldChar w:fldCharType=\"end\"/>"),
        ];
        let atom = Atom::new("raw", json!({"xml": xml.concat(), "label": shown.to_string(), "kind": "field", "instr": name}));
        self.ed_mut().insert_atom(atom);
    }

    // ------------------------------------------------------------ the page

    /// Gives all pages like this one another paper or other margins. Sections with
    /// another size keep it.
    fn set_page(&mut self, was: &Value, now: &Value) {
        let change = |page: &Value| {
            let mut page = page.clone();
            let same = page["w"] == was["w"] && page["h"] == was["h"];
            for k in ["top", "bottom", "left", "right"] {
                page[k] = now[k].clone();
            }
            if same {
                (page["w"], page["h"]) = (now["w"].clone(), now["h"].clone());
            }
            page
        };
        self.main.together(|ed| {
            for path in ed.doc.paras().into_iter().filter(|p| p.len() == 1) {
                if ed.doc.para(&path).is_some_and(|p| p.attr("sect").is_some()) {
                    if let Some(p) = ed.doc.para_mut(&path) {
                        let sect = change(&p.attrs["sect"]);
                        p.set("sect", sect);
                    }
                }
            }
            if let Some(page) = &ed.doc.page {
                ed.doc.page = Some(Rc::new(change(page)));
            }
        });
        self.fit = true;
    }
    /// The page that is shown, as the core has it
    fn page_now(&self) -> Value {
        let layout = &self.book.layout;
        let section = layout.pages.get(self.current_page()).map_or(0, |p| p.section);
        let ends = self.main.doc.blocks.iter().filter_map(|b| b.para()?.attr("sect"));
        ends.into_iter().nth(section).or(self.main.doc.page.as_deref()).cloned().unwrap_or(Value::Null)
    }

    // ------------------------------------------------------------ putting something in

    pub fn add_picture(&mut self, bytes: &[u8], name: &str) -> bool {
        let wide = self.wide();
        let Some(atom) = paste::new_picture(&mut self.book.file, bytes, name, None, wide) else { return false };
        self.ed_mut().insert_atom(atom);
        true
    }
    fn insert_table(&mut self, rows: usize, columns: usize) {
        let grid = vec![(self.wide() / columns as f64).floor() as i64; columns];
        let cell = |c: usize| Cell { attrs: Attrs::from_iter([("w".to_string(), json!(grid[c]))]), blocks: vec![para(Para::default())] };
        let rows = (0..rows).map(|_| Rc::new(Row { attrs: Attrs::new(), cells: (0..columns).map(cell).collect() })).collect();
        self.ed_mut().insert_table(Table { attrs: Attrs::from_iter([("grid".to_string(), json!(grid))]), rows });
    }

    // ------------------------------------------------------------ clipboard

    fn copy(&mut self, cut: bool) {
        if self.ed().is_collapsed() {
            return;
        }
        let piece = self.ed().fragment();
        let along = Rc::new(paste::Along::of(&piece, &self.book.file, &self.book.styles));
        let number = self.text_number();
        // (large pictures do not go to other programs: a whole album would be too much)
        let media = |key: &str| along.pictures.get(key).filter(|b| b.len() < 4 << 20).cloned();
        let dress = plain_dress(&self.book.styles);
        self.to_clipboard = Some(clip::copy(piece, number, &dress, &media, Some(along.clone())));
        if cut {
            self.ed_mut().delete_selection();
        }
    }
    fn paste(&mut self, clip: &Clip, plain: bool) {
        if let Some(image) = clip.image.as_ref().filter(|_| clip.text.trim().is_empty() && !plain) {
            if self.add_picture(image, "") {
                return;
            }
        }
        let (mut piece, from) = clip::paste(clip, self.text_number(), plain);
        if piece.blocks.is_empty() {
            return;
        }
        if plain || from == clip::From::Outside && clip.html.trim().is_empty() {
            // text without formats takes the look of where it goes
            let ed = self.ed();
            let (like, marks) = (ed.focus_para().map(|p| crate::rich::edit::without_section(&p.attrs)).unwrap_or_default(), ed.marks());
            let set = |b: &Rc<Block>| match b.para() {
                Some(p) => para(Para { attrs: like.clone(), content: Content::plain(&p.content.text, &marks) }),
                None => b.clone(),
            };
            piece = Fragment { blocks: piece.blocks.iter().map(set).collect(), ..piece };
        } else {
            let wide = self.wide();
            let along = clip::with::<paste::Along>();
            let book = &mut self.book;
            piece = paste::Fit::new(&mut book.file, Rc::make_mut(&mut book.styles), wide, along).piece(piece, from);
        }
        self.ed_mut().paste(piece);
    }

    // ------------------------------------------------------------ keys

    fn keys(&mut self, ui: &Ui, cx: &mut Cx) {
        let styles = self.book.styles.clone();
        let dress = plain_dress(&styles);
        let mut later = Vec::new();
        let page = (self.view.height() / self.scale() - 36.0).max(60.0);
        let mut act = |ed: &mut Editor, _: &mut dyn Places, act: Act| match act {
            Act::Format(f) if ed.in_table().is_none() => format::apply(ed, &f, &dress),
            Act::Enter if commands::picture(ed).is_none() && field(ed).is_none() => commands::enter(ed, &styles),
            Act::Start => commands::start(ed, &styles),
            Act::Break => {
                let marks = ed.marks();
                ed.insert(Content::plain("\n", &marks), crate::rich::edit::Step::Other);
            }
            Act::Tab { back } => {
                if ed.in_table().is_some() {
                    ed.next_cell(!back);
                } else if !commands::tab_in_list(ed, &styles, back) && !back {
                    ed.type_text("\t");
                }
            }
            other => later.push(other),
        };
        let Word { book, main, side, .. } = self;
        match side {
            Some(s) => typing(ui, &mut s.ed, &mut Margin { book, engine: cx.text, page: s.page, kind: s.kind }, &mut act),
            None => typing(ui, main, &mut Body { book, engine: cx.text, page }, &mut act),
        }
        for act in later {
            match act {
                Act::Format(f) => self.format(&f),
                Act::Enter => self.open_field(None),
                Act::PageBreak if self.side.is_none() => commands::page_break(&mut self.main),
                Act::Escape if self.side.is_some() => self.close_side(),
                Act::Copy => self.copy(false),
                Act::Cut => self.copy(true),
                Act::Paste { plain } => self.todo = Some(Todo::Paste { plain }),
                Act::Undo => self.ed_mut().undo(),
                Act::Redo => self.ed_mut().redo(),
                Act::Link => self.ask_link(),
                Act::Other(key, m) => self.key(key, m),
                _ => {}
            }
        }
        commands::leave_hint(self.ed_mut());
    }
    fn key(&mut self, key: Key, m: egui::Modifiers) {
        if !m.command {
            return;
        }
        match key {
            Key::Num1 | Key::Num2 | Key::Num3 if m.alt => {
                let name = match key {
                    Key::Num1 => "heading 1",
                    Key::Num2 => "heading 2",
                    _ => "heading 3",
                };
                let id = self.book.styles.list.iter().find(|s| s.name.to_lowercase() == name).map(|s| s.id.clone());
                if let Some(id) = id {
                    commands::set_style(self.ed_mut(), &id);
                }
            }
            Key::N if m.shift => commands::set_style(self.ed_mut(), ""),
            Key::L if m.shift => self.toggle_list(true),
            _ => {}
        }
    }
    fn toggle_list(&mut self, bullet: bool) {
        let Word { book, main, side, .. } = self;
        let ed = side.as_mut().map_or(main, |s| &mut s.ed);
        commands::toggle_list(ed, Rc::make_mut(&mut book.styles), &mut book.file, bullet);
    }
    fn ask_link(&mut self) {
        let now = commands::link_at(self.ed());
        let label = self.ed().selected_text();
        self.dialog = Some(Dialog::Link { had: now.is_some(), url: now.map(|l| l.0).unwrap_or_default(), label });
    }

    // ------------------------------------------------------------ the pointer

    /// A point of the window on the desk
    fn on_desk(&self, p: Pos2) -> Pos2 {
        let o = self.origin();
        pos2((p.x - o.x) / self.scale(), (p.y - o.y) / self.scale())
    }
    /// Where the desk begins in the window
    fn origin(&self) -> Pos2 {
        let (scale, view) = (self.scale(), self.view);
        let wide = self.book.layout.width * scale;
        let free = view.width() - wide;
        let x = if free >= 2.0 * AROUND * scale { view.min.x + (free / 2.0).round() } else { view.min.x + (AROUND - self.left) * scale };
        pos2(x, view.min.y - self.top * scale)
    }

    fn hit(&mut self, p: Pos2, engine: &mut TextEngine) -> Option<(Pos, bool)> {
        match &self.side {
            Some(s) => {
                let (page, kind, doc) = (s.page, s.kind, s.ed.doc.clone());
                self.book.side(engine, page, kind, &doc).hit(p)
            }
            None => {
                self.book.lay(engine, &self.main.doc, BUDGET);
                self.book.layout.hit(p)
            }
        }
    }
    /// The atom under a point, and where it is
    fn atom_at(&mut self, p: Pos2, engine: &mut TextEngine) -> Option<(Pos, Atom, Rect)> {
        let (hit, _) = self.hit(p, engine)?;
        let len = OBJECT.len_utf8();
        for at in [Some(hit.at), hit.at.checked_sub(len)].into_iter().flatten() {
            let place = Pos::new(hit.path.clone(), at);
            let atom = self.ed().doc.para(&hit.path).filter(|q| q.text().is_char_boundary(at)).and_then(|q| q.content.atom_at(at)).cloned();
            let Some(atom) = atom else { continue };
            if let Some(r) = self.place_of(&place, len, engine).into_iter().find(|r| r.expand(0.5).contains(p)) {
                return Some((place, atom, r));
            }
        }
        None
    }
    /// Where a part of a line is on the desk
    fn place_of(&mut self, at: &Pos, len: usize, engine: &mut TextEngine) -> Vec<Rect> {
        let side = self.side.as_ref().map(|s| (s.page, s.kind, s.ed.doc.clone()));
        let own;
        let layout = match side {
            Some((page, kind, doc)) => {
                own = self.book.side(engine, page, kind, &doc);
                &own
            }
            None => {
                self.book.lay_to(engine, &self.main.doc, at);
                &self.book.layout
            }
        };
        let Some((i, place, p)) = layout.find(&at.path) else { return Vec::new() };
        let pictures = p.lines.pictures();
        let y = layout.items[i].top + place.y + p.text_y;
        let one = |r: Rect| {
            let o = layout.pages[layout.page_at(y + r.center().y)].origin();
            r.translate(vec2(o.x + place.x, o.y + y))
        };
        if let Some(r) = pictures.iter().find(|x| x.0 == at.at) {
            return vec![one(r.1)];
        }
        p.lines.areas(at.at..at.at + len).into_iter().map(|(_, r)| one(r)).collect()
    }

    /// Where the handles of the selected picture are on the desk
    fn picture_box(&mut self, cx: &mut Cx) -> Option<(Pos, Rect)> {
        let (_, at) = commands::picture(self.ed())?;
        let r = self.place_of(&at, OBJECT.len_utf8(), cx.text).first().copied()?;
        Some((at, r))
    }
    fn handle_at(&mut self, p: Pos2, cx: &mut Cx) -> Option<(Pos, Rect, (f32, f32))> {
        let near = 7.0 / self.scale();
        let (at, r) = self.picture_box(cx)?;
        let way = handles(r, self.scale()).into_iter().find(|h| h.0.distance(p) < near)?.1;
        Some((at, r, way))
    }

    /// The line between two columns of a table under a point: the table, the number of the
    /// column left of it, where it is, and how far it can go
    fn column_at(&self, p: Pos2) -> Option<(Path, usize, f32, (f32, f32))> {
        if self.side.is_some() {
            return None;
        }
        let layout = &self.book.layout;
        let page = layout.pages.get(layout.page_near(p.y))?;
        let o = page.origin();
        let y = p.y - o.y;
        if y < page.from + page.head || y > page.to {
            return None;
        }
        let i = layout.items.partition_point(|it| it.top <= y).checked_sub(1)?;
        let it = &layout.items[i];
        let BlockBox::Table(t) = &it.block else { return None };
        if y > it.bottom() {
            return None;
        }
        let near = 3.0 / self.scale();
        let x = p.x - o.x;
        let c = t.cell_at(pos2(x.clamp(t.columns[0] + 0.1, t.columns.last()? - 0.1), y - it.top))?;
        for edge in [c.area.min.x, c.area.max.x] {
            if (edge - x).abs() <= near {
                let k = t.columns.iter().position(|v| (v - edge).abs() < 0.1)?;
                let left = k.checked_sub(1)?;
                let least = 12.0;
                let most = t.columns.get(k + 1).map_or(page.wide.max(edge) + 40.0, |n| n - least);
                return Some((it.path.clone(), left, o.x + edge, (o.x + t.columns[left] + least, o.x + most)));
            }
        }
        None
    }
    fn move_column(&mut self, table: &Path, column: usize, by: f32) {
        let Some(BlockBox::Table(t)) = self.book.layout.items.iter().find(|i| i.path == *table).map(|i| i.block.clone()) else { return };
        let mut grid: Vec<f64> = t.columns.windows(2).map(|w| f64::from((w[1] - w[0]) * 20.0).round()).collect();
        let by = f64::from(by * 20.0).round();
        grid[column] += by;
        if let Some(next) = grid.get_mut(column + 1) {
            *next -= by;
        }
        self.main.begin(crate::rich::edit::Step::Other);
        if let Some(Block::Table(t)) = self.main.doc.block_mut(table) {
            if t.columns() == grid.len() {
                set_grid(t, grid);
            }
        }
    }

    /// Tells whether it moved the cursor: then nothing scrolls, for what is under the
    /// pointer is what was meant.
    fn pointer(&mut self, ui: &Ui, cx: &mut Cx, response: &egui::Response) -> bool {
        let before = (self.ed().anchor.clone(), self.ed().focus.clone(), self.side.is_some());
        self.point(ui, cx, response);
        let ed = self.ed();
        (&ed.anchor, &ed.focus, self.side.is_some()) != (&before.0, &before.1, before.2)
    }
    fn point(&mut self, ui: &Ui, cx: &mut Cx, response: &egui::Response) {
        let Some(pointer) = ui.input(|i| i.pointer.latest_pos()) else { return };
        let p = self.on_desk(pointer);
        let (pressed, right, down) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.button_pressed(PointerButton::Secondary), i.pointer.primary_down()));
        let m = ui.input(|i| i.modifiers);
        if response.contains_pointer() && (pressed || right) {
            self.press(p, m, right, cx);
        } else if self.drag.is_some() && down {
            self.move_drag(ui, pointer, p, m.shift, cx);
        }
        if !down {
            match self.drag.take() {
                Some(Drag::Picture { at, size, now, .. }) if now != size => {
                    if let Some(atom) = self.ed().doc.para(&at.path).and_then(|p| p.content.atom_at(at.at)).cloned() {
                        let mut atom = atom;
                        let attrs = Rc::make_mut(&mut atom.attrs);
                        attrs.insert("cx".into(), json!((now.x * 12700.0).round() as i64));
                        attrs.insert("cy".into(), json!((now.y * 12700.0).round() as i64));
                        commands::replace_atom(self.ed_mut(), &at, atom);
                    }
                }
                Some(Drag::Column { table, column, from, now, .. }) if (now - from).abs() > 0.4 => self.move_column(&table, column, now - from),
                _ => {}
            }
        }
        if response.triple_clicked() || response.double_clicked() {
            self.many_clicks(p, response.triple_clicked(), cx);
        }
        if response.contains_pointer() {
            let icon = self.cursor(p, m.command, cx);
            ui.output_mut(|o| o.cursor_icon = icon);
        }
    }

    fn press(&mut self, p: Pos2, m: egui::Modifiers, right: bool, cx: &mut Cx) {
        self.done_filling(true);
        if let Some(s) = &self.side {
            let (page, kind) = (s.page, s.kind);
            match self.margin_at(p) {
                Some(there) if there == (page, kind) => {}
                Some((page, kind)) => {
                    self.edit_side(page, kind, cx);
                    self.book.lay(cx.text, &self.main.doc, BUDGET);
                }
                None => {
                    self.close_side();
                    self.book.lay(cx.text, &self.main.doc, BUDGET);
                }
            }
        }
        if !right {
            if let Some((at, r, way)) = self.handle_at(p, cx) {
                self.drag = Some(Drag::Picture { at, from: p, way, size: r.size(), now: r.size() });
                return;
            }
            if let Some((table, column, x, limits)) = self.column_at(p) {
                self.drag = Some(Drag::Column { table, column, from: x, now: x, limits });
                return;
            }
        }
        let atom = self.atom_at(p, cx.text);
        let Some((at, end)) = self.hit(p, cx.text) else { return };
        self.blink = Instant::now();
        if right {
            // what is selected stays so if it was meant
            let (a, b) = self.ed().range();
            if a != b && at >= a && at <= b {
                return;
            }
        }
        if let Some((place, atom, _)) = &atom {
            let after = Pos::new(place.path.clone(), place.at + OBJECT.len_utf8());
            if atom.kind == "image" && !m.shift {
                self.ed_mut().select(place.clone(), after);
                return;
            }
            if atom.kind == "control" && !right && !m.shift {
                self.open_field(Some(place.clone()));
                return;
            }
        }
        if m.command && !right {
            self.ed_mut().go(at.clone(), false);
            if let Some((url, ..)) = self.over_link(&at) {
                self.todo = Some(Todo::OpenLink(url));
                return;
            }
        }
        let ed = self.ed_mut();
        ed.go(at, m.shift);
        ed.at_line_end = end;
        if !right {
            self.drag = Some(Drag::Text);
        }
        // "Click here to enter text": all of it is taken, so that typing replaces it
        let ed = self.ed();
        if let Some((control, hint)) = commands::hint_around(&ed.doc, &ed.focus.path) {
            if commands::text_in(&ed.doc, &control) == hint {
                let n = control.len();
                let inside: Vec<Path> = ed.doc.paras().into_iter().filter(|p| p.len() > n && p[..n] == control[..]).collect();
                if let (Some(first), Some(last)) = (inside.first().cloned(), inside.last().cloned()) {
                    let len = ed.doc.para(&last).map_or(0, |p| p.text().len());
                    self.ed_mut().select(Pos::new(first, 0), Pos::new(last, len));
                    self.drag = None;
                }
            }
        }
    }

    /// The link of the letters at a place
    fn over_link(&self, at: &Pos) -> Option<(String, Pos, Pos)> {
        let mut ed = Editor::new(self.ed().doc.clone());
        ed.go(at.clone(), false);
        commands::link_at(&ed)
    }

    fn move_drag(&mut self, ui: &Ui, pointer: Pos2, p: Pos2, shift: bool, cx: &mut Cx) {
        match &mut self.drag {
            Some(Drag::Picture { from, way, size, .. }) => {
                let by = p - *from;
                let mut s = vec2((size.x + way.0 * by.x).max(6.0), (size.y + way.1 * by.y).max(6.0));
                if way.0 != 0.0 && way.1 != 0.0 && !shift {
                    let k = (s.x / size.x).max(s.y / size.y);
                    s = *size * k;
                }
                let most = self.wide() as f32 / 20.0;
                if let Some(Drag::Picture { way, now, .. }) = &mut self.drag {
                    if s.x > most && way.0 != 0.0 {
                        s = if way.1 != 0.0 && !shift { s * (most / s.x) } else { vec2(most, s.y) };
                    }
                    *now = s;
                }
                return;
            }
            Some(Drag::Column { now, limits, .. }) => {
                *now = p.x.clamp(limits.0, limits.1);
                return;
            }
            Some(Drag::Text) => {}
            None => return,
        }
        // outside of the window it goes on by itself
        let over = if pointer.y < self.view.min.y { pointer.y - self.view.min.y } else { (pointer.y - self.view.max.y).max(0.0) };
        if over != 0.0 {
            self.top += over.clamp(-60.0, 60.0) * 0.35 / self.scale();
            self.limit();
            ui.ctx().request_repaint();
        }
        if let Some((at, end)) = self.hit(p, cx.text) {
            let ed = self.ed_mut();
            if at != ed.focus {
                ed.go(at, true);
                ed.at_line_end = end;
            }
        }
    }

    fn many_clicks(&mut self, p: Pos2, three: bool, cx: &mut Cx) {
        if self.side.is_none() {
            if let Some((page, kind)) = self.margin_at(p) {
                self.edit_side(page, kind, cx);
                return;
            }
        }
        if let Some((_, atom, _)) = self.atom_at(p, cx.text) {
            if atom.kind == "raw" && !matches!(atom.text("kind"), "marker" | "symbol" | "place") {
                cx.notes.say(t().raw_tip);
            }
            if atom.kind != "raw" {
                return;
            }
        }
        let Some((at, _)) = self.hit(p, cx.text) else { return };
        let ed = self.ed_mut();
        let Some(q) = ed.doc.para(&at.path) else { return };
        let (a, b) = if three { (0, q.text().len()) } else { word_at(q.text(), at.at) };
        ed.select(Pos::new(at.path.clone(), a), Pos::new(at.path, b));
    }

    fn cursor(&mut self, p: Pos2, command: bool, cx: &mut Cx) -> CursorIcon {
        match &self.drag {
            Some(Drag::Text) => return CursorIcon::Text,
            Some(Drag::Column { .. }) => return CursorIcon::ResizeColumn,
            Some(Drag::Picture { way, .. }) => return arrows(*way),
            None => {}
        }
        if let Some((_, _, way)) = self.handle_at(p, cx) {
            return arrows(way);
        }
        let layout = &self.book.layout;
        let on_paper = layout.pages.get(layout.page_near(p.y)).is_some_and(|page| page.rect().contains(p));
        if !on_paper {
            return CursorIcon::Default;
        }
        if self.column_at(p).is_some() {
            return CursorIcon::ResizeColumn;
        }
        if let Some((_, atom, _)) = self.atom_at(p, cx.text) {
            match atom.kind.as_str() {
                "image" => return CursorIcon::Default,
                "control" => return CursorIcon::PointingHand,
                _ => {}
            }
        }
        if command {
            if let Some((at, _)) = self.hit(p, cx.text) {
                if self.over_link(&at).is_some() {
                    return CursorIcon::PointingHand;
                }
            }
        }
        CursorIcon::Text
    }

    // ------------------------------------------------------------ scrolling

    fn limit(&mut self) {
        let (view, scale) = (self.view.size() / self.scale(), self.scale());
        let layout = &self.book.layout;
        let end = layout.height + AROUND - view.y;
        self.top = self.top.clamp(-AROUND, end.max(-AROUND));
        let over = layout.width + 2.0 * AROUND - view.x;
        self.left = if layout.width * scale + 2.0 * AROUND * scale <= self.view.width() { 0.0 } else { self.left.clamp(0.0, over.max(0.0)) };
    }
    fn wheel(&mut self, ui: &Ui, response: &egui::Response) {
        if !response.contains_pointer() {
            return;
        }
        let zoom = ui.input(|i| i.zoom_delta());
        if zoom != 1.0 {
            let at = ui.input(|i| i.pointer.latest_pos()).unwrap_or(self.view.center());
            self.set_zoom(self.zoom * zoom, at);
            return;
        }
        let by = ui.input(|i| i.smooth_scroll_delta()) / self.scale();
        self.top -= by.y;
        self.left -= by.x;
    }
    /// Another size; what is at this point of the window stays there.
    fn set_zoom(&mut self, zoom: f32, at: Pos2) {
        let p = self.on_desk(at);
        self.zoom = zoom.clamp(0.3, 3.0);
        self.fit = false;
        self.top = p.y - (at.y - self.view.min.y) / self.scale();
        self.left = p.x + AROUND - (at.x - self.view.min.x) / self.scale();
        self.limit();
    }
    fn caret_box(&mut self, cx: &mut Cx) -> Option<Rect> {
        let Word { book, main, side, .. } = self;
        match side {
            Some(s) => Margin { book, engine: cx.text, page: s.page, kind: s.kind }.caret(&s.ed.doc, &s.ed.focus, s.ed.at_line_end),
            None => Body { book, engine: cx.text, page: 0.0 }.caret(&main.doc, &main.focus, main.at_line_end),
        }
    }
    fn scroll_to_caret(&mut self, cx: &mut Cx) {
        let Some(c) = self.caret_box(cx) else { return };
        let view = self.view.size() / self.scale();
        let gap = (c.height() * 1.2).min(view.y / 4.0);
        if c.min.y - gap < self.top {
            self.top = c.min.y - gap;
        } else if c.max.y + gap > self.top + view.y {
            self.top = c.max.y + gap - view.y;
        }
        let x = c.min.x + AROUND;
        if x - 12.0 < self.left {
            self.left = x - 12.0;
        } else if x + 12.0 > self.left + view.x {
            self.left = x + 12.0 - view.x;
        }
        self.limit();
    }

    // ------------------------------------------------------------ finding

    fn search(&mut self, act: Find, cx: &mut Cx) {
        let Some(bar) = &self.find else { return };
        let (wanted, with, case) = (bar.text.clone(), bar.with.clone(), bar.match_case);
        self.look_for(&wanted, case);
        let n = self.hits.list.len();
        let (a, b) = self.main.range();
        let now = self.hits.list.iter().position(|h| h.0 == a.path && h.1 == a.at && b == Pos::new(h.0.clone(), h.2));
        match act {
            Find::Close => {
                self.find = None;
                self.hits = Hits::default();
            }
            Find::Search => {}
            _ if n == 0 => {}
            Find::Next | Find::Previous => {
                let to = if matches!(act, Find::Next) {
                    let after = self.hits.list.iter().position(|h| (&h.0, h.1) >= (&b.path, b.at));
                    now.map(|i| (i + 1) % n).or(after).unwrap_or(0)
                } else {
                    let before = self.hits.list.iter().rposition(|h| (&h.0, h.2) <= (&a.path, a.at));
                    now.map(|i| (i + n - 1) % n).or(before).unwrap_or(n - 1)
                };
                let h = self.hits.list[to].clone();
                self.main.select(Pos::new(h.0.clone(), h.1), Pos::new(h.0, h.2));
            }
            Find::Replace => {
                if now.is_some() {
                    let marks = self.main.marks();
                    self.main.insert(Content::plain(&with, &marks), crate::rich::edit::Step::Other);
                }
                self.search(Find::Next, cx);
                return;
            }
            Find::ReplaceAll => {
                let list = std::mem::take(&mut self.hits.list);
                self.main.together(|ed| {
                    // from the end, so that the places before stay right
                    for h in list.iter().rev() {
                        if let Some(p) = ed.doc.para_mut(&h.0) {
                            let marks = p.content.marks_after(h.1).cloned().unwrap_or_else(no_marks);
                            p.content.replace(h.1..h.2, Content::plain(&with, &marks));
                        }
                    }
                    ed.select(ed.anchor.clone(), ed.focus.clone());
                });
                cx.notes.say(fill(t().replaced, &[&n]));
                self.look_for(&wanted, case);
            }
        }
        self.current_hit();
        if let Some(bar) = &mut self.find {
            bar.count = Some(self.hits.list.len());
        }
    }
    fn look_for(&mut self, wanted: &str, case: bool) {
        self.hits = Hits { list: find::matches(&self.main.doc, wanted, case), current: None };
    }
    fn current_hit(&mut self) {
        let (a, b) = self.main.range();
        self.hits.current = self.hits.list.iter().position(|h| h.0 == a.path && h.1 == a.at && b.path == h.0 && b.at == h.2);
    }

    // ------------------------------------------------------------ painting

    fn stage(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let area = ui.available_rect_before_wrap();
        let bar = Rect::from_min_max(pos2(area.max.x - 13.0, area.min.y), area.max);
        // bars above that come and go do not move the text
        let old = self.view;
        if old != Rect::NOTHING && old.min.y != area.min.y {
            self.top += (area.min.y - old.min.y) / self.scale();
        }
        self.view = Rect::from_min_max(area.min, pos2(bar.min.x, area.max.y));
        if std::mem::take(&mut self.fit) {
            let nothing = Value::Null;
            let paper = Paper::parse(self.main.doc.page.as_deref().unwrap_or(&nothing));
            let room = self.view.width() / (paper.w + 2.0 * AROUND) / FULL;
            if room < self.zoom {
                self.zoom = ((room * 20.0).floor() / 20.0).clamp(0.5, 1.0);
            }
        }
        let id = egui::Id::unique("pages");
        let response = ui.interact(self.view, id, Sense::click_and_drag());
        let free = ui.memory(|m| m.focused()).is_none_or(|f| f == id) && self.filling.is_none();
        let keys = cx.keys && self.dialog.is_none();
        if keys && free {
            ui.memory_mut(|m| {
                m.request_focus(id);
                m.set_focus_lock_filter(id, egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true });
            });
            if !egui::Popup::is_any_open(ui.ctx()) {
                self.keys(ui, cx);
            }
        }
        self.keep_side();
        self.book.lay(cx.text, &self.main.doc, BUDGET);
        self.wheel(ui, &response);
        self.limit();
        let by_hand = keys && self.pointer(ui, cx, &response);
        self.keep_side();
        self.book.lay(cx.text, &self.main.doc, BUDGET);
        if self.side.as_ref().is_some_and(|s| s.page >= self.book.layout.pages.len()) {
            self.close_side();
            self.book.lay(cx.text, &self.main.doc, BUDGET);
        }
        if !self.book.layout.complete {
            ui.ctx().request_repaint();
        }
        self.after(cx, by_hand);
        self.limit();
        self.paint(ui, cx, id);
        self.stage_menu(&response, cx);
        self.show_field(ui, cx);
        self.show_side_bar(ui, cx);

        let (high, seen) = (self.book.layout.height + 2.0 * AROUND, self.view.height() / self.scale());
        if let Some(start) = scrollbar(ui, "pages", bar, (self.top + AROUND) / high, seen / high) {
            self.top = start * high - AROUND;
            self.limit();
            ui.ctx().request_repaint();
        }
    }

    /// Follows the cursor after it moved, and keeps what was found up to date.
    fn after(&mut self, cx: &mut Cx, by_hand: bool) {
        let ed = self.ed();
        let now = Seen { version: self.edits(), anchor: ed.anchor.clone(), focus: ed.focus.clone(), side: self.side.is_some() };
        if self.seen.as_ref() == Some(&now) && !self.follow {
            return;
        }
        let first = self.seen.is_none();
        let changed = self.seen.as_ref().is_some_and(|s| s.version != now.version);
        let everything = !ed.is_collapsed() && ed.range() == (ed.doc.start(), ed.doc.end());
        self.seen = Some(now);
        self.blink = Instant::now();
        if changed {
            if let Some(bar) = &self.find {
                let (wanted, case) = (bar.text.clone(), bar.match_case);
                self.look_for(&wanted, case);
                if let Some(bar) = &mut self.find {
                    bar.count = Some(self.hits.list.len());
                }
            }
        }
        self.current_hit();
        let sizing = matches!(self.drag, Some(Drag::Picture { .. } | Drag::Column { .. }));
        if std::mem::take(&mut self.follow) || !first && !everything && !sizing && !by_hand {
            self.scroll_to_caret(cx);
        }
    }
    fn edits(&self) -> u64 {
        self.main.version + self.before + self.side.as_ref().map_or(0, |s| s.ed.version)
    }

    fn paint(&mut self, ui: &mut Ui, cx: &mut Cx, id: egui::Id) {
        let (view, scale, origin) = (self.view, self.scale(), self.origin());
        let has_keys = ui.memory(|m| m.has_focus(id)) && ui.input(|i| i.focused);
        let ed = self.ed();
        let (a, b) = ed.range();
        let cells = ed.cells().map(|c| (c.table.clone(), ed.cells_in(&c)));
        let composing = (ed.composing > 0).then(|| (Pos::new(ed.focus.path.clone(), ed.focus.at.saturating_sub(ed.composing)), ed.focus.clone()));
        let selected = Selected { text: (a != b && cells.is_none()).then_some((a, b)), cells, composing };
        let side = self.side.as_ref().map(|s| (s.page, s.kind));
        let desk: Ink = cx.theme.desk.into();
        let dark = cx.theme.dark;
        let Word { book, pictures, hits, .. } = self;
        let engine = &mut *cx.text;
        cx.canvas.fill(ui.available_rect_before_wrap(), desk);
        cx.canvas.clip(view, |canvas| {
            for i in 0..book.layout.pages.len() {
                let p = &book.layout.pages[i];
                let at = origin + vec2(p.x, p.y) * scale;
                let paper = Rect::from_min_size(at, vec2(p.w, p.tall) * scale);
                if paper.max.y < view.min.y - 8.0 || paper.min.y > view.max.y + 8.0 {
                    continue;
                }
                // a soft line around the sheet
                for (grow, alpha) in [(3.0, 7), (2.0, 12), (1.0, 26)] {
                    canvas.fill(paper.expand(grow).translate(vec2(0.0, 0.5)), Ink::BLACK.alpha(if dark { alpha * 3 } else { alpha }));
                }
                canvas.placed(at, scale, |canvas| {
                    let mut sheet = Sheet {
                        canvas,
                        engine: &mut *engine,
                        boxes: &mut book.boxes,
                        pictures: &mut *pictures,
                        file: &book.file,
                        styles: &book.styles,
                        parts: &book.parts,
                        texts: &book.notes,
                        layout: &book.layout,
                        printed: book.printed,
                        selected: &selected,
                        hits: &*hits,
                        side,
                    };
                    sheet.page(i);
                });
            }
        });
        self.marks(ui, cx, has_keys);
    }

    /// The cursor, the handles of a picture, and what is being moved
    fn marks(&mut self, ui: &Ui, cx: &mut Cx, has_keys: bool) {
        let (scale, origin) = (self.scale(), self.origin());
        let place = |p: Pos2| origin + p.to_vec2() * scale;
        let painter = ui.painter().with_clip_rect(self.view);
        let accent = Color32::from_rgb(0x0b, 0x6b, 0x8a);
        let line = Stroke::new(1.5, accent);
        if let Some((_, r)) = self.picture_box(cx) {
            let mut on = Rect::from_min_max(place(r.min), place(r.max));
            if let Some(Drag::Picture { now, .. }) = &self.drag {
                on.max = on.min + *now * scale;
                painter.rect_filled(on, 0.0, accent.gamma_multiply(0.12));
            }
            painter.rect_stroke(on, 0.0, line, egui::StrokeKind::Outside);
            for (at, _) in handles(Rect::from_min_size(Pos2::ZERO, on.size()), 1.0) {
                painter.rect(Rect::from_center_size(on.min + at.to_vec2(), Vec2::splat(8.0)), 2.0, Color32::WHITE, line, egui::StrokeKind::Inside);
            }
        }
        if let Some(Drag::Column { now, .. }) = &self.drag {
            let x = place(pos2(*now, 0.0)).x;
            painter.extend(egui::Shape::dashed_line(&[pos2(x, self.view.min.y), pos2(x, self.view.max.y)], Stroke::new(1.0, accent), 4.0, 3.0));
        }
        let Some(c) = self.caret_box(cx) else { return };
        let mut c = Rect::from_min_max(place(c.min), place(c.max));
        // an empty document says that one can type here
        let ed = self.ed();
        if self.side.is_none() && ed.doc.blocks.len() == 1 && ed.doc.para(&[0]).is_some_and(|p| p.content.is_empty()) && ed.doc.blocks.first().is_some_and(|b| b.para().is_some_and(|p| self.book.styles.list_of(p).is_none())) {
            let size = (c.height() / 1.35).clamp(8.0, 40.0);
            let words = cx.text.line(t().type_here, &Look::new(crate::text::FALLBACK, size, Ink::rgb(0x8a949e)));
            let at = pos2(c.min.x + 3.0, c.center().y - words.size().y / 2.0);
            let view = self.view;
            cx.canvas.clip(view, |canvas| words.draw(canvas, at));
        }
        let since = self.blink.elapsed().as_millis();
        if has_keys && ed.is_collapsed() {
            if since / 530 % 2 == 0 {
                let dot = 1.0 / ui.ctx().pixels_per_point();
                let wide = (1.3 * self.zoom.max(0.9)).max(dot);
                c.min.x = (c.min.x / dot).round() * dot;
                painter.rect_filled(Rect::from_min_size(c.min, vec2(wide, c.height())), 0.0, Color32::BLACK);
            }
            ui.ctx().request_repaint_after(Duration::from_millis(530 - (since % 530) as u64));
        }
        if has_keys {
            let rect = Rect::from_min_size(c.min, vec2(1.0, c.height()));
            let over = std::mem::take(&mut self.ed_mut().interrupted);
            ui.output_mut(|o| o.ime = Some(egui::output::IMEOutput { purpose: egui::IMEPurpose::Normal, rect, cursor_rect: rect, should_interrupt_composition: over }));
        }
    }
}

fn is_empty_new(name: &str, doc: &Doc) -> bool {
    name.starts_with("new:") && doc.blocks.len() == 1 && doc.para(&[0]).is_some_and(|p| p.content.is_empty())
}

/// The field of a form that is selected, and nothing else
fn field(ed: &Editor) -> Option<Pos> {
    let (a, b) = ed.range();
    let one = a.path == b.path && b.at == a.at + OBJECT.len_utf8();
    one.then(|| ed.doc.para(&a.path)?.content.atom_at(a.at).filter(|x| x.kind == "control").map(|_| a)).flatten()
}

/// The places to take a picture by, and which sides they move
fn handles(r: Rect, scale: f32) -> Vec<(Pos2, (f32, f32))> {
    let c = r.center();
    let mut out = vec![(r.right_bottom(), (1.0, 1.0)), (r.right_top(), (1.0, -1.0)), (r.left_bottom(), (-1.0, 1.0)), (r.left_top(), (-1.0, -1.0))];
    // those in the middle only where there is room for them
    if r.height() * scale > 34.0 {
        out.push((pos2(r.max.x, c.y), (1.0, 0.0)));
    }
    if r.width() * scale > 34.0 {
        out.push((pos2(c.x, r.max.y), (0.0, 1.0)));
    }
    out
}
fn arrows(way: (f32, f32)) -> CursorIcon {
    match way {
        (0.0, _) => CursorIcon::ResizeVertical,
        (_, 0.0) => CursorIcon::ResizeHorizontal,
        (x, y) if x * y > 0.0 => CursorIcon::ResizeNwSe,
        _ => CursorIcon::ResizeNeSw,
    }
}

impl Document for Word {
    fn kind(&self) -> Kind {
        Kind::Word
    }
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        self.toolbar(ui, cx);
        self.table_bar(ui, cx);
        self.find_bar(ui, cx);
        self.status(ui, cx);
        self.stage(ui, cx);
        self.dialogs(ui, cx);
    }
    fn dirty(&self) -> bool {
        let (doc, parts) = &self.saved;
        let own = |s: &Side| parts.get(&s.name).map_or(!is_empty_new(&s.name, &s.ed.doc), |d| !d.is_same(&s.ed.doc));
        self.unsaved || !self.main.doc.is_same(doc) || self.side.as_ref().is_some_and(own) || self.book.parts.iter().any(|(n, d)| parts.get(n).map_or(!is_empty_new(n, d), |was| !was.is_same(d)))
    }
    fn version(&self) -> u64 {
        self.edits()
    }
    fn mark_saved(&mut self) {
        self.unsaved = false;
        self.saved = (self.main.doc.clone(), self.book.parts.clone());
    }
    fn mark_unsaved(&mut self) {
        self.unsaved = true;
    }
    fn commit(&mut self) -> Result<(), String> {
        let ed = self.ed_mut();
        if ed.composing > 0 {
            ed.compose("", true);
        }
        self.keep_side();
        Ok(())
    }
    fn build(&mut self, ending: &str) -> anyhow::Result<Built> {
        self.keep_side();
        let mut json = self.main.doc.to_json();
        let (page, parts) = &self.opened;
        if self.main.doc.page != *page {
            json["page"] = self.main.doc.page.as_deref().cloned().unwrap_or(Value::Null);
        }
        let changed = self.book.parts.iter().filter(|(n, d)| parts.get(*n).map_or(!is_empty_new(n, d), |was| !was.is_same(d)));
        json["parts"] = Value::Object(changed.map(|(n, d)| (n.clone(), d.to_json())).collect());
        let bytes = self.book.file.save(&json)?;
        Ok(Built { bytes: offsed::ooxml::retarget(bytes, ending)?, missing: None })
    }
    fn find(&mut self, replace: bool) {
        self.close_side();
        match &mut self.find {
            Some(bar) => bar.focus(replace),
            None => {
                let text = Some(self.main.selected_text()).filter(|t| t.chars().count() < 80 && !t.contains('\n')).unwrap_or_default();
                self.find = Some(FindBar::open(text, replace));
            }
        }
    }
    fn print_options(&mut self, ui: &mut Ui, _icons: &mut crate::icons::Icons) {
        let pages = self.book.layout.pages.len();
        ui.label(egui::RichText::new(fill(t().pages, &[&pages])).color(crate::theme::Theme::of(ui.ctx()).mute));
    }
    fn sheets(&mut self, engine: &mut TextEngine) -> Vec<Vec2> {
        self.close_side();
        (self.book.printed, self.book.stale) = (true, true);
        self.book.lay(engine, &self.main.doc, FOREVER);
        self.book.layout.pages.iter().map(|p| vec2(p.w, p.tall)).collect()
    }
    fn end_sheets(&mut self) {
        (self.book.printed, self.book.stale) = (false, true);
    }
    fn paint_sheet(&mut self, number: usize, canvas: &mut Canvas, engine: &mut TextEngine) {
        let Word { book, pictures, .. } = self;
        let mut sheet = Sheet {
            canvas,
            engine,
            boxes: &mut book.boxes,
            pictures,
            file: &book.file,
            styles: &book.styles,
            parts: &book.parts,
            texts: &book.notes,
            layout: &book.layout,
            printed: book.printed,
            selected: &Selected::default(),
            hits: &Hits::default(),
            side: None,
        };
        sheet.page(number);
    }
    fn place_of(&mut self, text: &str, engine: &mut TextEngine) -> Option<Rect> {
        let doc = self.ed().doc.clone();
        let (path, from, to) = find::matches(&doc, text, true).into_iter().next()?;
        let places = Word::place_of(self, &Pos::new(path, from), to - from, engine);
        let whole = places.into_iter().reduce(|a, b| a.union(b))?;
        let (origin, scale) = (self.origin(), self.scale());
        Some(Rect::from_min_max(origin + whole.min.to_vec2() * scale, origin + whole.max.to_vec2() * scale))
    }
    fn add_pictures(&mut self, files: &[std::path::PathBuf], notes: &mut crate::app::Notes) -> bool {
        for path in files {
            let name = crate::host::base_name(path);
            if !std::fs::read(path).is_ok_and(|bytes| self.add_picture(&bytes, &name)) {
                notes.warn(fill(t().bad_picture, &[&name]));
            }
        }
        true
    }
    fn work(&mut self, tools: &mut Tools) -> bool {
        if let Some(clip) = self.to_clipboard.take() {
            tools.host.set_clip(&clip);
        }
        match self.todo.take() {
            Some(Todo::Paste { plain }) => {
                let clip = tools.host.clip();
                self.paste(&clip, plain);
            }
            Some(Todo::PickPicture) => {
                let files = tools.host.pick_pictures();
                self.add_pictures(&files, tools.notes);
            }
            Some(Todo::OpenLink(link)) => tools.host.open_link(&link),
            None => return false,
        }
        true
    }
}
