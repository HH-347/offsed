//! Changing a text: what is selected, typing, deleting, formats, copying, undoing.
//! Where lines end does not matter here.

use super::doc::*;
use serde_json::{Value, json};
use std::rc::Rc;
use std::time::{Duration, Instant};
use unicode_segmentation::UnicodeSegmentation;

/// Changes of the same kind that follow each other quickly are undone together.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Typing,
    Deleting,
    /// Text of an input method that is not certain yet
    Composing,
    Other,
}

#[derive(Clone)]
struct State {
    doc: Doc,
    anchor: Pos,
    focus: Pos,
}

pub struct Editor {
    pub doc: Doc,
    /// Where the selection began, and where it is made larger or smaller
    pub anchor: Pos,
    pub focus: Pos,
    /// At the place where a line is broken: the focus is at the end of the first one
    pub at_line_end: bool,
    /// How far right the cursor wants to be when it moves up and down
    pub goal: Option<f32>,
    /// Marks of what is typed next, if not those of the text around it
    pub stored: Option<Marks>,
    /// Goes up with every change
    pub version: u64,
    undo: Vec<State>,
    redo: Vec<State>,
    last: Option<(Step, Instant)>,
    /// How long the text of an input method is that is not certain yet; it is before the focus
    pub composing: usize,
    /// Something else was done while a word was composed. What there was of it stays, and
    /// the input method has to be told that it is over.
    pub interrupted: bool,
    /// Several changes are one step
    together: bool,
}

/// Cells of a table that are selected as such
#[derive(Clone, Debug, PartialEq)]
pub struct Cells {
    pub table: Path,
    pub rows: (usize, usize),
    /// Columns of the grid, not numbers of cells
    pub columns: (usize, usize),
}

/// A piece of a text that was copied
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Fragment {
    pub blocks: Blocks,
    /// The first (last) paragraph is only a part of one: it goes into the one it is put in
    pub open_start: bool,
    pub open_end: bool,
}

/// Attributes for a paragraph that goes on from one which ends a section: the end stays there.
pub fn without_section(attrs: &Attrs) -> Attrs {
    let mut a = attrs.clone();
    if a.get("sect").is_some_and(|s| !s.is_null()) {
        a.insert("sect".into(), Value::Null);
        if let Some(Value::String(ppr)) = a.get_mut("ppr") {
            if let Some((from, to)) = section_in(ppr) {
                ppr.replace_range(from..to, "");
            }
        }
    }
    a
}
/// Where the properties of a section are in those of a paragraph
fn section_in(ppr: &str) -> Option<(usize, usize)> {
    let from = ppr.find("<w:sectPr")?;
    let open = from + ppr[from..].find('>')? + 1;
    if ppr[..open].ends_with("/>") {
        return Some((from, open));
    }
    let end = "</w:sectPr>";
    Some((from, from + ppr[from..].find(end)? + end.len()))
}
/// The attributes with the end of a section that another paragraph has
fn with_section_of(attrs: &Attrs, other: &Attrs) -> Attrs {
    let mut a = without_section(attrs);
    let Some(sect) = other.get("sect").filter(|s| !s.is_null()) else { return a };
    a.insert("sect".into(), sect.clone());
    let own = other.get("ppr").and_then(Value::as_str).unwrap_or("");
    if let Some((from, to)) = section_in(own) {
        let ppr = a.get("ppr").and_then(Value::as_str).unwrap_or("");
        let section = &own[from..to];
        let ppr = match ppr.rfind("</w:pPr>") {
            Some(at) => format!("{}{section}{}", &ppr[..at], &ppr[at..]),
            None => format!("<w:pPr>{section}</w:pPr>"),
        };
        a.insert("ppr".into(), json!(ppr));
    }
    a
}

/// Something in the text that nobody sees, such as a bookmark
pub fn is_hidden(atom: &Atom) -> bool {
    atom.kind == "raw" && atom.text("label").is_empty() && atom.text("kind") != "place"
}

impl Editor {
    pub fn new(doc: Doc) -> Editor {
        let start = doc.start();
        Editor { doc, anchor: start.clone(), focus: start, at_line_end: false, goal: None, stored: None, version: 0, undo: Vec::new(), redo: Vec::new(), last: None, composing: 0, interrupted: false, together: false }
    }

    // ------------------------------------------------------------ the selection

    pub fn is_collapsed(&self) -> bool {
        self.anchor == self.focus
    }
    /// The two ends of what is selected, the first one first
    pub fn range(&self) -> (Pos, Pos) {
        if self.anchor <= self.focus { (self.anchor.clone(), self.focus.clone()) } else { (self.focus.clone(), self.anchor.clone()) }
    }
    /// Puts the cursor somewhere; with `extend`, what is between is selected.
    pub fn go(&mut self, to: Pos, extend: bool) {
        let to = self.valid(to);
        if to != self.focus || !extend && self.anchor != to {
            self.last = None;
            self.stored = None;
            self.interrupt();
        }
        self.focus = to;
        if !extend {
            self.anchor = self.focus.clone();
        }
        self.goal = None;
        self.at_line_end = false;
    }
    fn interrupt(&mut self) {
        self.interrupted |= self.composing > 0;
        self.composing = 0;
    }
    pub fn select(&mut self, from: Pos, to: Pos) {
        self.go(from, false);
        self.go(to, true);
    }
    pub fn select_all(&mut self) {
        // in a cell first the cell, then everything
        if let Some((table, row, cell)) = self.doc.cell_of(&self.focus.path) {
            let n = self.doc.table(&table).map_or(0, |t| t.rows[row].cells[cell].blocks.len());
            let inside = |i: usize| [&table[..], &[row, cell, i]].concat();
            let (from, to) = (Pos::new(inside(0), 0), inside(n.saturating_sub(1)));
            if let Some(p) = self.doc.para(&to) {
                let to = Pos::new(to, p.text().len());
                if self.range() != (from.clone(), to.clone()) {
                    self.select(from, to);
                    return;
                }
            }
        }
        self.select(self.doc.start(), self.doc.end());
    }

    /// A place that exists, as close as possible
    pub fn valid(&self, pos: Pos) -> Pos {
        if let Some(p) = self.doc.para(&pos.path) {
            let mut at = pos.at.min(p.text().len());
            while !p.text().is_char_boundary(at) {
                at -= 1;
            }
            return Pos::new(pos.path, at);
        }
        let path = self.doc.next(&pos.path, true).or_else(|| self.doc.next(&pos.path, false)).unwrap_or_else(|| self.doc.first());
        Pos::new(path, 0)
    }

    /// The cells that are selected, if the selection goes over more than one of a table
    pub fn cells(&self) -> Option<Cells> {
        let (a, b) = (&self.anchor.path, &self.focus.path);
        if a == b {
            return None;
        }
        // the outermost table that both ends are in, in different cells
        for n in 1..a.len().min(b.len()) {
            if a[..n] != b[..n] {
                return None;
            }
            let Some(t) = self.doc.table(&a[..n]) else { continue };
            let (ca, cb) = ((a[n], a[n + 1]), (b[n], b[n + 1]));
            if ca == cb {
                continue;
            }
            let span = |(r, c): (usize, usize)| {
                let from: usize = t.rows[r].cells[..c].iter().map(Cell::columns).sum();
                (from, from + t.rows[r].cells[c].columns() - 1)
            };
            let (x, y) = (span(ca), span(cb));
            return Some(Cells { table: a[..n].to_vec(), rows: (ca.0.min(cb.0), ca.0.max(cb.0)), columns: (x.0.min(y.0), x.1.max(y.1)) });
        }
        None
    }
    /// The cells in a part of a table, by row and number
    pub fn cells_in(&self, cells: &Cells) -> Vec<(usize, usize)> {
        let Some(t) = self.doc.table(&cells.table) else { return Vec::new() };
        let mut out = Vec::new();
        for r in cells.rows.0..=cells.rows.1.min(t.rows.len().saturating_sub(1)) {
            let mut at = 0;
            for (c, cell) in t.rows[r].cells.iter().enumerate() {
                if at <= cells.columns.1 && at + cell.columns() > cells.columns.0 {
                    out.push((r, c));
                }
                at += cell.columns();
            }
        }
        out
    }

    /// The paragraphs that are selected, or have the cursor in them
    pub fn paras(&self) -> Vec<Path> {
        if let Some(cells) = self.cells() {
            let inside = self.cells_in(&cells);
            let n = cells.table.len();
            let mut out = Vec::new();
            self.doc.each_para(&mut |p, _, _| {
                if p.len() > n && p[..n] == cells.table[..] && inside.contains(&(p[n], p[n + 1])) {
                    out.push(p.clone());
                }
                p[..n.min(p.len())] <= cells.table[..]
            });
            return out;
        }
        let (a, b) = self.range();
        self.doc.between(&a.path, &b.path)
    }
    /// The selected part of each of those paragraphs
    pub fn parts(&self) -> Vec<(Path, usize, usize)> {
        let whole = self.cells().is_some();
        let (a, b) = self.range();
        self.paras()
            .into_iter()
            .map(|p| {
                let len = self.doc.para(&p).map_or(0, |p| p.text().len());
                let from = if !whole && p == a.path { a.at } else { 0 };
                let to = if !whole && p == b.path { b.at } else { len };
                (p, from, to)
            })
            .collect()
    }

    pub fn focus_para(&self) -> Option<&Para> {
        self.doc.para(&self.focus.path)
    }

    /// The marks of what is typed at the cursor
    pub fn marks(&self) -> Marks {
        if let Some(m) = &self.stored {
            return m.clone();
        }
        let (a, _) = self.range();
        let Some(p) = self.doc.para(&a.path) else { return no_marks() };
        // an empty line can say how text on it looks
        if p.content.is_empty() {
            return marks_from(p.attr("typed"));
        }
        if self.is_collapsed() { p.content.marks_at(a.at) } else { p.content.marks_after(a.at).cloned().unwrap_or_else(|| p.content.marks_at(a.at)) }
    }
    /// The mark of a kind that the selected text begins with
    pub fn mark(&self, kind: Kind) -> Option<Mark> {
        if self.is_collapsed() || self.stored.is_some() {
            return find(&self.marks(), kind).cloned();
        }
        for (path, from, to) in self.parts() {
            if from < to {
                return find(self.doc.para(&path)?.content.marks_after(from)?, kind).cloned();
            }
        }
        find(&self.marks(), kind).cloned()
    }

    // ------------------------------------------------------------ undoing

    /// Has to be called before every change.
    pub fn begin(&mut self, step: Step) {
        if step != Step::Composing {
            self.interrupt();
        }
        let now = Instant::now();
        let goes_on = self.together || step != Step::Other && self.last.is_some_and(|(s, t)| s == step && (step == Step::Composing || now - t < Duration::from_millis(1200)));
        if !goes_on {
            self.undo.push(State { doc: self.doc.clone(), anchor: self.anchor.clone(), focus: self.focus.clone() });
            if self.undo.len() > 400 {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.last = Some((step, now));
        self.version += 1;
        self.goal = None;
        self.at_line_end = false;
    }
    /// Several changes that are undone together
    pub fn together(&mut self, change: impl FnOnce(&mut Editor)) {
        self.begin(Step::Other);
        let was = std::mem::replace(&mut self.together, true);
        change(self);
        self.together = was;
    }
    /// What comes next is a step of its own.
    pub fn cut_step(&mut self) {
        self.last = None;
    }
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }
    fn swap(&mut self, back: bool) {
        self.interrupt();
        let (from, to) = if back { (&mut self.undo, &mut self.redo) } else { (&mut self.redo, &mut self.undo) };
        let Some(state) = from.pop() else { return };
        to.push(State { doc: std::mem::replace(&mut self.doc, state.doc), anchor: std::mem::replace(&mut self.anchor, state.anchor), focus: std::mem::replace(&mut self.focus, state.focus) });
        self.version += 1;
        self.last = None;
        self.stored = None;
        self.goal = None;
    }
    pub fn undo(&mut self) {
        self.swap(true);
    }
    pub fn redo(&mut self) {
        self.swap(false);
    }

    // ------------------------------------------------------------ typing and deleting

    /// Takes away what is selected. The cursor is where it was.
    fn remove(&mut self) {
        if self.is_collapsed() {
            return;
        }
        let (a, b) = self.range();
        if let Some(cells) = self.cells() {
            for (r, c) in self.cells_in(&cells) {
                let first = [&cells.table[..], &[r, c, 0]].concat();
                if let Some(list) = self.doc.list_mut(&first) {
                    let attrs = list.first().and_then(|b| b.para()).map(|p| p.attrs.clone()).unwrap_or_default();
                    *list = vec![para(Para::new(attrs))];
                }
            }
            let (r, c) = self.cells_in(&cells).first().copied().unwrap_or((cells.rows.0, 0));
            self.focus = Pos::new([&cells.table[..], &[r, c, 0]].concat(), 0);
        } else if a.path == b.path {
            if let Some(p) = self.doc.para_mut(&a.path) {
                p.content.replace(a.at..b.at, Content::default());
            }
            self.focus = a;
        } else {
            self.remove_between(&a, &b);
            self.focus = self.valid(a);
        }
        self.anchor = self.focus.clone();
    }

    fn remove_between(&mut self, a: &Pos, b: &Pos) {
        // how far the ways to both are the same
        let same = a.path.iter().zip(&b.path).take_while(|(x, y)| x == y).count();
        // the level at which they part has to be one of blocks
        let mut level = same;
        while level > 0 && self.doc.list(&a.path[..=level]).is_none() {
            level -= 1;
        }
        let (i, j) = (a.path[level], b.path[level]);
        let plain = a.path.len() == level + 1 && b.path.len() == level + 1;
        if !plain {
            clear_from(&mut self.doc, a, level);
            clear_to(&mut self.doc, b, level);
            let at = a.path[..=level].to_vec();
            if let Some(list) = self.doc.list_mut(&at) {
                list.drain(i + 1..j);
            }
            return;
        }
        let end = self.doc.para(&b.path).cloned().unwrap_or_default();
        let Some(list) = self.doc.list_mut(&a.path) else { return };
        list.drain(i + 1..=j);
        let Some(first) = self.doc.para_mut(&a.path) else { return };
        // a paragraph of which nothing is left takes the look of the next one
        let attrs = if a.at == 0 { &end.attrs } else { &first.attrs };
        first.attrs = with_section_of(attrs, &end.attrs);
        let len = first.text().len();
        first.content.replace(a.at..len, end.content.slice(b.at..end.text().len()));
    }

    pub fn delete_selection(&mut self) {
        if !self.is_collapsed() {
            self.begin(Step::Other);
            self.remove();
        }
    }

    /// Puts something in place of what is selected; the cursor goes after it.
    pub fn insert(&mut self, content: Content, step: Step) {
        self.begin(step);
        self.insert_now(content);
    }
    fn insert_now(&mut self, content: Content) {
        self.remove();
        let at = self.focus.at;
        if let Some(p) = self.doc.para_mut(&self.focus.path) {
            p.content.replace(at..at, content.clone());
            self.focus.at = at + content.text.len();
        }
        self.anchor = self.focus.clone();
        self.stored = None;
    }
    pub fn type_text(&mut self, text: &str) {
        let marks = self.marks();
        let step = if self.is_collapsed() { Step::Typing } else { Step::Other };
        self.insert(Content::plain(text, &marks), step);
        // (more text goes with it, also after something was replaced)
        self.last = Some((Step::Typing, Instant::now()));
    }
    pub fn insert_atom(&mut self, atom: Atom) {
        let marks = self.marks();
        self.insert(Content::atom(atom, &marks), Step::Other);
    }

    /// Text of an input method: what is not certain yet takes the place of what was there
    /// before, and is replaced by what is.
    pub fn compose(&mut self, text: &str, certain: bool) {
        if self.composing == 0 && text.is_empty() {
            return;
        }
        let marks = self.marks();
        self.begin(Step::Composing);
        if self.composing > 0 {
            self.anchor = Pos::new(self.focus.path.clone(), self.focus.at.saturating_sub(self.composing));
        }
        let content = Content::plain(text, &marks);
        let len = content.text.len();
        self.insert_now(content);
        self.stored = (!certain).then_some(marks);
        self.composing = if certain { 0 } else { len };
        if certain || text.is_empty() {
            self.last = certain.then(|| (Step::Typing, Instant::now()));
        }
    }

    /// The place before or after a place, a character or a word further
    pub fn beside(&self, from: &Pos, forward: bool, word: bool) -> Pos {
        let Some(p) = self.doc.para(&from.path) else { return from.clone() };
        let text = p.text();
        let hidden = |at: usize| p.content.atom_at(at).is_some_and(is_hidden);
        let mut at = from.at;
        if forward {
            while at < text.len() && hidden(at) {
                at += OBJECT.len_utf8();
            }
            if at < text.len() {
                return Pos::new(from.path.clone(), if word { next_word(text, at) } else { at + first_cluster(&text[at..]) });
            }
            return self.doc.next(&from.path, true).map_or(Pos::new(from.path.clone(), at), |path| Pos::new(path, 0));
        }
        while at > 0 && text[..at].ends_with(OBJECT) && hidden(at - OBJECT.len_utf8()) {
            at -= OBJECT.len_utf8();
        }
        if at > 0 {
            return Pos::new(from.path.clone(), if word { word_start(text, at) } else { at - last_cluster(&text[..at]) });
        }
        self.doc.next(&from.path, false).map_or(Pos::new(from.path.clone(), at), |path| {
            let end = self.doc.para(&path).map_or(0, |p| p.text().len());
            Pos::new(path, end)
        })
    }

    pub fn move_by(&mut self, forward: bool, word: bool, extend: bool) {
        if !extend && !self.is_collapsed() && !word {
            let (a, b) = self.range();
            self.go(if forward { b } else { a }, false);
            return;
        }
        let to = self.beside(&self.focus, forward, word);
        self.go(to, extend);
    }

    /// Backspace and Delete
    pub fn delete(&mut self, forward: bool, word: bool) {
        if !self.is_collapsed() {
            self.delete_selection();
            return;
        }
        let to = self.beside(&self.focus, forward, word);
        if to == self.focus {
            return;
        }
        let (a, b) = if forward { (self.focus.clone(), to) } else { (to, self.focus.clone()) };
        if a.path != b.path && !self.can_join(&a.path, &b.path) {
            // at the edge of a cell or a table the cursor stops; before an object that is
            // no text, it is taken away
            self.take_neighbour(forward);
            return;
        }
        self.begin(Step::Deleting);
        self.anchor = a;
        self.focus = b;
        // (an empty line before a paragraph goes; the paragraph keeps its look)
        self.remove();
    }
    fn can_join(&self, a: &Path, b: &Path) -> bool {
        let n = a.len();
        n == b.len() && a[..n - 1] == b[..n - 1] && a[n - 1] + 1 == b[n - 1]
    }
    /// Next to a table or something that is carried along: an empty line goes, and what is
    /// carried along is selected no other way than by deleting it.
    fn take_neighbour(&mut self, forward: bool) {
        let path = self.focus.path.clone();
        let (Some(list), Some(i)) = (self.doc.list(&path), path.last().copied()) else { return };
        let beside = if forward { i.checked_add(1) } else { i.checked_sub(1) }.and_then(|j| Some((j, list.get(j)?)));
        let Some((j, block)) = beside else { return };
        let empty = self.focus_para().is_some_and(|p| p.content.is_empty());
        if matches!(&**block, Block::Raw { .. }) {
            self.begin(Step::Other);
            if let Some(list) = self.doc.list_mut(&path) {
                list.remove(j);
            }
            if j < i {
                *self.focus.path.last_mut().unwrap_or(&mut 0) = i - 1;
            }
            self.anchor = self.focus.clone();
        } else if empty && list.len() > 1 && self.next_is_para(&path) {
            self.begin(Step::Other);
            let to = self.beside(&self.focus, forward, false);
            if let Some(list) = self.doc.list_mut(&path) {
                list.remove(i);
            }
            let mut to = to;
            if forward && to.path.len() >= path.len() && to.path[..path.len() - 1] == path[..path.len() - 1] {
                to.path[path.len() - 1] -= 1;
            }
            self.focus = self.valid(to);
            self.anchor = self.focus.clone();
        }
    }
    /// After a table there has to be a paragraph; it can go only if another one follows.
    fn next_is_para(&self, path: &Path) -> bool {
        let Some(list) = self.doc.list(path) else { return false };
        let i = path[path.len() - 1];
        let before_table = i > 0 && matches!(&*list[i - 1], Block::Table(_));
        !before_table || list.get(i + 1).is_some_and(|b| b.para().is_some())
    }

    /// Enter: the paragraph becomes two. `look` gives the attributes of the second one,
    /// from the first one and whether the cursor was at its end.
    pub fn split(&mut self, look: &dyn Fn(&Para, bool) -> Attrs) {
        let marks = self.marks();
        self.begin(Step::Other);
        self.remove();
        let at = self.focus.at;
        let Some(p) = self.doc.para(&self.focus.path) else { return };
        let len = p.text().len();
        let second_attrs = look(p, at == len);
        let mut second = Para { attrs: with_section_of(&second_attrs, &p.attrs), content: p.content.slice(at..len) };
        let mut first = Para { attrs: without_section(&p.attrs), content: p.content.slice(0..at) };
        if first.content.is_empty() {
            first.set("typed", marks_to(&marks));
        }
        if second.content.is_empty() {
            second.set("typed", marks_to(&marks));
        }
        let path = self.focus.path.clone();
        let i = path[path.len() - 1];
        if let Some(list) = self.doc.list_mut(&path) {
            list[i] = para(first);
            list.insert(i + 1, para(second));
        }
        self.focus.at = 0;
        *self.focus.path.last_mut().unwrap_or(&mut 0) = i + 1;
        self.anchor = self.focus.clone();
        self.stored = (!marks.is_empty()).then_some(marks);
    }

    // ------------------------------------------------------------ formats

    /// Changes the marks of what is selected, or of what is typed next.
    pub fn change_marks(&mut self, change: &dyn Fn(&Para, &Marks) -> Marks) {
        if self.is_collapsed() {
            let Some(p) = self.focus_para() else { return };
            let marks = change(p, &self.marks());
            if p.content.is_empty() {
                // an empty line keeps the look for later
                self.begin(Step::Other);
                if let Some(p) = self.doc.para_mut(&self.focus.path) {
                    p.set("typed", marks_to(&marks));
                }
            }
            self.stored = Some(marks);
            return;
        }
        self.begin(Step::Other);
        for (path, from, to) in self.parts() {
            let Some(before) = self.doc.block(&path).cloned() else { continue };
            let Some(old) = before.para() else { continue };
            if let Some(p) = self.doc.para_mut(&path) {
                if from < to {
                    p.content.change_marks(from..to, &|m| change(old, m));
                } else if p.content.is_empty() {
                    let marks = change(old, &marks_from(p.attr("typed")));
                    p.set("typed", marks_to(&marks));
                }
            }
        }
    }
    pub fn set_mark(&mut self, kind: Kind, attrs: Option<Value>) {
        self.change_marks(&|_, m| with(m, kind, attrs.clone()));
    }
    /// Changes the attributes of the paragraphs that are selected.
    pub fn change_paras(&mut self, change: &dyn Fn(&mut Para)) {
        self.begin(Step::Other);
        for path in self.paras() {
            if let Some(p) = self.doc.para_mut(&path) {
                change(p);
            }
        }
    }

    // ------------------------------------------------------------ copying

    /// What is selected, without formats; of several paragraphs nothing
    pub fn selected_text(&self) -> String {
        let (a, b) = self.range();
        match self.doc.para(&a.path) {
            Some(p) if a.path == b.path => p.text()[a.at..b.at].replace(OBJECT, ""),
            _ => String::new(),
        }
    }

    pub fn fragment(&self) -> Fragment {
        let (a, b) = self.range();
        if let Some(cells) = self.cells() {
            let inside = self.cells_in(&cells);
            let Some(t) = self.doc.table(&cells.table) else { return Fragment::default() };
            let rows: Vec<Rc<Row>> = (cells.rows.0..=cells.rows.1)
                .map(|r| Rc::new(Row { attrs: t.rows[r].attrs.clone(), cells: t.rows[r].cells.iter().enumerate().filter(|(c, _)| inside.contains(&(r, *c))).map(|(_, c)| c.clone()).collect() }))
                .collect();
            let mut attrs = t.attrs.clone();
            let grid: Vec<f64> = t.grid().into_iter().skip(cells.columns.0).take(cells.columns.1 - cells.columns.0 + 1).collect();
            attrs.insert("grid".into(), json!(grid));
            return Fragment { blocks: vec![Rc::new(Block::Table(Table { attrs, rows }))], open_start: false, open_end: false };
        }
        if a.path == b.path {
            let Some(p) = self.doc.para(&a.path) else { return Fragment::default() };
            let content = p.content.slice(a.at..b.at);
            return Fragment { blocks: vec![para(Para { attrs: without_section(&p.attrs), content })], open_start: true, open_end: true };
        }
        // the blocks at the level where both ends are, cut at the ends
        let same = a.path.iter().zip(&b.path).take_while(|(x, y)| x == y).count();
        let mut level = same;
        while level > 0 && self.doc.list(&a.path[..=level]).is_none() {
            level -= 1;
        }
        let Some(list) = self.doc.list(&a.path[..=level]) else { return Fragment::default() };
        let mut part = Doc { blocks: list[a.path[level]..=b.path[level]].to_vec(), page: None };
        let shift = |p: &Pos| {
            let mut path = p.path[level..].to_vec();
            path[0] -= a.path[level];
            Pos::new(path, p.at)
        };
        let (from, to) = (shift(&a), shift(&b));
        clear_to(&mut part, &from, 0);
        clear_from(&mut part, &to, 0);
        for b in part.blocks.iter_mut() {
            if let Block::Para(p) = Rc::make_mut(b) {
                p.attrs = without_section(&p.attrs);
            }
        }
        let open = |b: Option<&Rc<Block>>| b.is_some_and(|b| b.para().is_some());
        Fragment { open_start: from.at > 0 && open(part.blocks.first()), open_end: open(part.blocks.last()), blocks: part.blocks }
    }

    /// Puts a copied piece in place of what is selected.
    pub fn paste(&mut self, piece: Fragment) {
        let Some(first) = piece.blocks.first() else { return };
        self.begin(Step::Other);
        self.remove();
        if let (1, true, true, Some(p)) = (piece.blocks.len(), piece.open_start, piece.open_end, first.para()) {
            self.insert_now(p.content.clone());
            return;
        }
        let path = self.focus.path.clone();
        let Some(here) = self.doc.para(&path).cloned() else { return };
        let (at, len, i) = (self.focus.at, here.text().len(), path[path.len() - 1]);
        let (left, right) = (here.content.slice(0..at), here.content.slice(at..len));
        let mut blocks = piece.blocks;
        // the first paragraph goes into this one, unless it is whole and this one is empty
        let keep = left.is_empty() && !piece.open_start;
        if !keep {
            match blocks.first().and_then(|b| b.para()).cloned() {
                Some(p) => {
                    let mut content = left;
                    content.append(p.content);
                    blocks[0] = para(Para { attrs: without_section(&here.attrs), content });
                }
                None => blocks.insert(0, para(Para { attrs: without_section(&here.attrs), content: left })),
            }
        }
        // and what was after the cursor comes after the last one
        let last = blocks.len() - 1;
        let end = match blocks.last().and_then(|b| b.para()).cloned() {
            Some(p) if piece.open_end => {
                let end = p.text().len();
                let look = if right.is_empty() || last == 0 { &p.attrs } else { &here.attrs };
                let attrs = with_section_of(look, &here.attrs);
                let mut content = p.content;
                content.append(right);
                blocks[last] = para(Para { attrs, content });
                (last, end)
            }
            _ => {
                blocks.push(para(Para { attrs: here.attrs.clone(), content: right }));
                (last + 1, 0)
            }
        };
        if let Some(list) = self.doc.list_mut(&path) {
            list.splice(i..=i, blocks);
        }
        let mut to = path;
        *to.last_mut().unwrap_or(&mut 0) = i + end.0;
        self.focus = self.valid(Pos::new(to, end.1));
        self.anchor = self.focus.clone();
        self.stored = None;
    }

    // ------------------------------------------------------------ tables

    /// Puts a table where the cursor is. An empty line becomes the table; a line stays after it.
    pub fn insert_table(&mut self, table: Table) {
        self.begin(Step::Other);
        self.remove();
        let path = self.focus.path.clone();
        let Some(here) = self.doc.para(&path).cloned() else { return };
        let i = path[path.len() - 1];
        let (at, len) = (self.focus.at, here.text().len());
        let mut blocks: Blocks = Vec::new();
        if at > 0 {
            blocks.push(para(Para { attrs: without_section(&here.attrs), content: here.content.slice(0..at) }));
        }
        let place = i + blocks.len();
        blocks.push(Rc::new(Block::Table(table)));
        blocks.push(para(Para { attrs: here.attrs.clone(), content: here.content.slice(at..len) }));
        if let Some(list) = self.doc.list_mut(&path) {
            list.splice(i..=i, blocks);
        }
        let mut to = path;
        *to.last_mut().unwrap_or(&mut 0) = place;
        to.extend([0, 0, 0]);
        self.focus = self.valid(Pos::new(to, 0));
        self.anchor = self.focus.clone();
    }

    /// The table the cursor is in, and which of its rows and columns
    pub fn in_table(&self) -> Option<Cells> {
        if let Some(cells) = self.cells() {
            return Some(cells);
        }
        let (table, row, cell) = self.doc.cell_of(&self.focus.path)?;
        let t = self.doc.table(&table)?;
        let from: usize = t.rows[row].cells[..cell].iter().map(Cell::columns).sum();
        let to = from + t.rows[row].cells[cell].columns() - 1;
        Some(Cells { table, rows: (row, row), columns: (from, to) })
    }

    pub fn change_table(&mut self, change: &dyn Fn(&mut Table)) {
        let Some(cells) = self.in_table() else { return };
        self.begin(Step::Other);
        if let Some(Block::Table(t)) = self.doc.block_mut(&cells.table) {
            change(t);
            if t.rows.is_empty() || t.rows.iter().all(|r| r.cells.is_empty()) {
                self.drop_table(&cells.table);
                return;
            }
        }
        // the cursor stays as near as possible
        let n = cells.table.len();
        let (rows, count) = self.doc.table(&cells.table).map_or((1, 1), |t| (t.rows.len(), t.rows.first().map_or(1, |r| r.cells.len())));
        for p in [&mut self.anchor, &mut self.focus] {
            if p.path.len() > n + 2 {
                p.path[n] = p.path[n].min(rows - 1);
                p.path[n + 1] = p.path[n + 1].min(count.max(1) - 1);
            }
        }
        self.anchor = self.valid(self.anchor.clone());
        self.focus = self.valid(self.focus.clone());
    }
    pub fn delete_table(&mut self) {
        let Some(cells) = self.in_table() else { return };
        self.begin(Step::Other);
        self.drop_table(&cells.table);
    }
    fn drop_table(&mut self, table: &Path) {
        let i = table[table.len() - 1];
        if let Some(list) = self.doc.list_mut(table) {
            list.remove(i);
            if list.is_empty() {
                list.push(para(Para::default()));
            }
        }
        self.focus = self.valid(Pos::new(table.clone(), 0));
        self.anchor = self.focus.clone();
    }

    /// Adds a row like the one the cursor is in.
    pub fn add_row(&mut self, below: bool) {
        let Some(cells) = self.in_table() else { return };
        let from = if below { cells.rows.1 } else { cells.rows.0 };
        self.change_table(&|t| {
            let mut row = (*t.rows[from]).clone();
            for c in &mut row.cells {
                let look = c.blocks.first().and_then(|b| b.para()).map(|p| p.attrs.clone()).unwrap_or_default();
                c.blocks = vec![para(Para::new(look))];
            }
            // (a heading row is one because somebody made it one)
            if let Some(Value::String(pr)) = row.attrs.get_mut("trpr") {
                *pr = pr.replace("<w:tblHeader/>", "");
            }
            for k in ["wrap", "pre", "post"] {
                row.attrs.remove(k);
            }
            t.rows.insert(from + usize::from(below), Rc::new(row));
        });
        if !below {
            return;
        }
        let n = cells.table.len();
        self.focus.path.truncate(n);
        self.focus.path.extend([from + 1, 0, 0]);
        self.focus.at = 0;
        self.focus = self.valid(self.focus.clone());
        self.anchor = self.focus.clone();
    }
    pub fn delete_rows(&mut self) {
        let Some(cells) = self.in_table() else { return };
        self.change_table(&|t| {
            t.rows.drain(cells.rows.0..=cells.rows.1.min(t.rows.len() - 1));
        });
    }
    /// Adds a column. The others give it room, so that the table stays as wide as it was.
    pub fn add_column(&mut self, right: bool) {
        let Some(cells) = self.in_table() else { return };
        let at = if right { cells.columns.1 + 1 } else { cells.columns.0 };
        self.change_table(&|t| {
            let mut grid = t.grid();
            let columns = t.columns();
            let total: f64 = grid.iter().sum();
            for row in t.rows.iter_mut().map(Rc::make_mut) {
                let mut from = 0;
                let mut place = row.cells.len();
                for (i, c) in row.cells.iter_mut().enumerate() {
                    if from >= at {
                        place = i;
                        break;
                    }
                    if from + c.columns() > at {
                        // a cell over several columns becomes wider
                        let n = c.columns() + 1;
                        c.attrs.insert("colspan".into(), json!(n));
                        place = usize::MAX;
                        break;
                    }
                    from += c.columns();
                }
                if place != usize::MAX {
                    let like = row.cells.get(if right { place.saturating_sub(1) } else { place }).or(row.cells.last());
                    let mut cell = like.cloned().unwrap_or(Cell { attrs: Attrs::new(), blocks: Vec::new() });
                    let look = cell.blocks.first().and_then(|b| b.para()).map(|p| p.attrs.clone()).unwrap_or_default();
                    cell.blocks = vec![para(Para::new(look))];
                    for k in ["colspan", "wrap", "pre", "post"] {
                        cell.attrs.remove(k);
                    }
                    row.cells.insert(place, cell);
                }
            }
            if grid.len() == columns && total > 0.0 {
                let like = grid[at.min(columns) - usize::from(right && at > 0)..].first().copied().unwrap_or(total / columns as f64);
                grid.insert(at.min(columns), like);
                let k = total / (total + like);
                set_grid(t, grid.into_iter().map(|w| (w * k).round()).collect());
            }
        });
        if right {
            let n = cells.table.len();
            if let Some(c) = self.focus.path.get_mut(n + 1) {
                *c += 1;
            }
            self.focus.at = 0;
            self.focus = self.valid(self.focus.clone());
            self.anchor = self.focus.clone();
        }
    }
    pub fn delete_columns(&mut self) {
        let Some(cells) = self.in_table() else { return };
        let (first, last) = cells.columns;
        self.change_table(&|t| {
            let grid = t.grid();
            let total: f64 = grid.iter().sum();
            for row in t.rows.iter_mut().map(Rc::make_mut) {
                let mut from = 0;
                row.cells.retain_mut(|c| {
                    let n = c.columns();
                    let (a, b) = (from, from + n - 1);
                    from += n;
                    let gone = b.min(last).checked_add(1).and_then(|e| e.checked_sub(a.max(first))).unwrap_or(0);
                    if gone > 0 && gone < n {
                        c.attrs.insert("colspan".into(), json!(n - gone));
                    }
                    gone < n
                });
            }
            t.rows.retain(|r| !r.cells.is_empty());
            let left: Vec<f64> = grid.iter().enumerate().filter(|(i, _)| *i < first || *i > last).map(|(_, w)| *w).collect();
            let sum: f64 = left.iter().sum();
            if sum > 0.0 {
                set_grid(t, left.into_iter().map(|w| (w * total / sum).round()).collect());
            }
        });
    }

    /// Tab goes to the next cell; in the last one it adds a row. Tells whether it went.
    pub fn next_cell(&mut self, forward: bool) -> bool {
        let Some((table, mut row, mut cell)) = self.doc.cell_of(&self.focus.path) else { return false };
        loop {
            let Some(t) = self.doc.table(&table) else { return false };
            if forward {
                cell += 1;
                if cell >= t.rows[row].cells.len() {
                    (row, cell) = (row + 1, 0);
                }
                if row >= t.rows.len() {
                    self.add_row(true);
                    return true;
                }
            } else if cell > 0 {
                cell -= 1;
            } else if row > 0 {
                row -= 1;
                cell = t.rows[row].cells.len().saturating_sub(1);
            } else {
                return true;
            }
            let c = &t.rows[row].cells[cell];
            if !c.is_continued() && !c.is_gap() {
                break;
            }
        }
        let first = [&table[..], &[row, cell, 0]].concat();
        let end = self.doc.list(&first).map_or(0, |l| l.len().saturating_sub(1));
        let last = [&table[..], &[row, cell, end]].concat();
        let at = self.doc.para(&last).map_or(0, |p| p.text().len());
        self.select(Pos::new(first, 0), Pos::new(last, at));
        true
    }
}

/// Sets the widths of the columns, and those the cells say themselves.
pub fn set_grid(t: &mut Table, grid: Vec<f64>) {
    for row in t.rows.iter_mut().map(Rc::make_mut) {
        let mut at = 0;
        for c in &mut row.cells {
            let n = c.columns();
            let w: f64 = grid.iter().skip(at).take(n).sum();
            if c.attrs.get("w").is_some_and(|v| !v.is_null()) && w > 0.0 {
                c.attrs.insert("w".into(), json!(w.round() as i64));
            }
            at += n;
        }
    }
    t.attrs.insert("grid".into(), json!(grid.iter().map(|w| w.round() as i64).collect::<Vec<_>>()));
}

/// Takes away the text after a place in the block it is in; cells stay, empty.
fn clear_from(doc: &mut Doc, from: &Pos, level: usize) {
    clear(doc, from, level, true);
}
/// The same for the text before a place
fn clear_to(doc: &mut Doc, to: &Pos, level: usize) {
    clear(doc, to, level, false);
}
fn clear(doc: &mut Doc, pos: &Pos, level: usize, after: bool) {
    if let Some(p) = doc.para_mut(&pos.path) {
        let len = p.text().len();
        let range = if after { pos.at.min(len)..len } else { 0..pos.at.min(len) };
        p.content.replace(range, Content::default());
    }
    // from the inside to the outside: the blocks beside the way go, cells become empty
    let mut n = pos.path.len();
    while n > level + 1 {
        let at = pos.path[..n].to_vec();
        let i = at[n - 1];
        if let Some(list) = doc.list_mut(&at) {
            if after { list.truncate(i + 1) } else { list.drain(..i); }
        }
        let table = n.checked_sub(3).map(|t| pos.path[..t].to_vec()).filter(|t| !t.is_empty() && doc.table(t).is_some());
        if let Some(t) = table {
            let (r, c) = (pos.path[n - 3], pos.path[n - 2]);
            if let Some(Block::Table(t)) = doc.block_mut(&t) {
                for (i, row) in t.rows.iter_mut().enumerate().filter(|(i, _)| if after { *i >= r } else { *i <= r }) {
                    for (k, cell) in Rc::make_mut(row).cells.iter_mut().enumerate() {
                        if if after { (i, k) > (r, c) } else { (i, k) < (r, c) } {
                            cell.blocks = vec![para(Para::default())];
                        }
                    }
                }
            }
            n -= 3;
        } else {
            n -= 1;
        }
    }
}

fn first_cluster(text: &str) -> usize {
    text.graphemes(true).next().map_or(0, str::len)
}
fn last_cluster(text: &str) -> usize {
    text.graphemes(true).next_back().map_or(0, str::len)
}
/// Where the next word begins
fn next_word(text: &str, at: usize) -> usize {
    let mut words = text[at..].split_word_bound_indices().skip(1);
    words.find(|(_, w)| !w.trim().is_empty()).map_or(text.len(), |(i, _)| at + i)
}
/// Where the word before a place begins
fn word_start(text: &str, at: usize) -> usize {
    text[..at].split_word_bound_indices().rev().find(|(_, w)| !w.trim().is_empty()).map_or(0, |(i, _)| i)
}
/// The word around a place
pub fn word_at(text: &str, at: usize) -> (usize, usize) {
    let mut found = (at, at);
    for (i, w) in text.split_word_bound_indices() {
        if i > at {
            break;
        }
        if at < i + w.len() || at == text.len() {
            found = (i, i + w.len());
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(text: &str) -> Value {
        if text.is_empty() { json!({"type": "paragraph", "attrs": {}}) } else { json!({"type": "paragraph", "attrs": {}, "content": [{"type": "text", "text": text}]}) }
    }
    fn table(rows: &[&[&str]]) -> Value {
        let columns = rows[0].len();
        json!({"type": "table", "attrs": {"grid": vec![100; columns]}, "content": rows.iter().map(|r| json!({"type": "table_row", "attrs": {}, "content": r.iter().map(|c| json!({"type": "table_cell", "attrs": {"w": 100}, "content": [p(c)]})).collect::<Vec<_>>()})).collect::<Vec<_>>()})
    }
    fn editor(blocks: Vec<Value>) -> Editor {
        Editor::new(Doc::from_json(&json!({"type": "doc", "content": blocks})))
    }
    fn at(path: &[usize], at: usize) -> Pos {
        Pos::new(path.to_vec(), at)
    }

    #[test]
    fn types_and_undoes() {
        let mut e = editor(vec![p("ab")]);
        e.go(at(&[0], 1), false);
        for c in ["x", "y", "中"] {
            e.type_text(c);
        }
        assert_eq!((e.doc.plain().as_str(), e.focus.at), ("axy中b", 6));
        e.delete(false, false);
        assert_eq!(e.doc.plain(), "axyb");
        e.undo();
        assert_eq!(e.doc.plain(), "axy中b");
        e.undo();
        assert_eq!((e.doc.plain().as_str(), e.focus.at), ("ab", 1));
        e.redo();
        e.redo();
        assert_eq!(e.doc.plain(), "axyb");
        assert!(!e.can_redo());
    }

    #[test]
    fn splits_and_joins() {
        let mut e = editor(vec![p("one two")]);
        e.go(at(&[0], 3), false);
        e.split(&|p, _| p.attrs.clone());
        assert_eq!((e.doc.plain().as_str(), &e.focus), ("one\n two", &at(&[1], 0)));
        e.delete(false, false);
        assert_eq!((e.doc.plain().as_str(), &e.focus), ("one two", &at(&[0], 3)));
        e.split(&|p, _| p.attrs.clone());
        e.go(at(&[0], 3), false);
        e.delete(true, false);
        assert_eq!(e.doc.plain(), "one two");
    }

    #[test]
    fn deletes_over_paragraphs_and_tables() {
        let blocks = || vec![p("first"), p("gone"), table(&[&["a", "b"], &["c", "d"]]), p("last")];
        let mut e = editor(blocks());
        e.select(at(&[0], 2), at(&[3], 1));
        e.delete_selection();
        assert_eq!((e.doc.plain().as_str(), &e.focus), ("fiast", &at(&[0], 2)));
        // into a table: its cells stay
        let mut e = editor(blocks());
        e.select(at(&[0], 2), at(&[2, 1, 0, 0], 0));
        e.delete_selection();
        assert_eq!(e.doc.plain(), "fi\n\n\nc\nd\nlast");
        // out of a table
        let mut e = editor(blocks());
        e.select(at(&[3], 2), at(&[2, 0, 1, 0], 0));
        e.delete_selection();
        assert_eq!(e.doc.plain(), "first\ngone\na\n\n\n\nst");
        // cells
        let mut e = editor(blocks());
        e.select(at(&[2, 0, 1, 0], 0), at(&[2, 1, 1, 0], 1));
        assert_eq!(e.cells().unwrap().columns, (1, 1));
        e.delete(false, false);
        assert_eq!(e.doc.plain(), "first\ngone\na\n\nc\n\nlast");
        assert_eq!(e.focus, at(&[2, 0, 1, 0], 0));
        // at the start of a cell nothing happens
        e.delete(false, false);
        assert_eq!(e.doc.plain(), "first\ngone\na\n\nc\n\nlast");
    }

    #[test]
    fn keeps_the_ends_of_sections() {
        let mut end = p("end of one");
        end["attrs"] = json!({"sect": {"w": 1}, "ppr": "<w:pPr><w:jc w:val=\"x\"/><w:sectPr><w:pgSz/></w:sectPr></w:pPr>"});
        let mut e = editor(vec![p("a"), end, p("two")]);
        e.go(at(&[1], 3), false);
        e.split(&|p, _| p.attrs.clone());
        let (first, second) = (e.doc.para(&[1]).unwrap().clone(), e.doc.para(&[2]).unwrap().clone());
        assert_eq!((first.attr("sect"), first.attrs["ppr"].as_str().unwrap()), (None, "<w:pPr><w:jc w:val=\"x\"/></w:pPr>"));
        assert!(second.attr("sect").is_some() && second.attrs["ppr"].as_str().unwrap().contains("<w:sectPr><w:pgSz/></w:sectPr></w:pPr>"));
        e.delete(false, false);
        assert!(e.doc.para(&[1]).unwrap().attr("sect").is_some());
        // the paragraph with the end goes into the next one: the section is gone
        e.go(at(&[1], 10), false);
        e.delete(true, false);
        assert_eq!((e.doc.plain().as_str(), e.doc.para(&[1]).unwrap().attr("sect")), ("a\nend of onetwo", None));
        // an empty paragraph before it
        e.undo();
        e.go(at(&[0], 1), false);
        e.delete(true, false);
        assert!(e.doc.para(&[0]).unwrap().attr("sect").is_some());
    }

    #[test]
    fn marks_what_is_selected() {
        let mut e = editor(vec![p("one"), p("two")]);
        e.select(at(&[0], 1), at(&[1], 2));
        e.set_mark(Kind::Bold, Some(json!({"on": true})));
        assert!(e.mark(Kind::Bold).is_some());
        assert_eq!(e.doc.para(&[1]).unwrap().content.runs.len(), 2);
        e.go(at(&[1], 3), false);
        assert!(e.mark(Kind::Bold).is_none());
        e.set_mark(Kind::Italic, Some(json!({"on": true})));
        assert!(e.mark(Kind::Italic).is_some());
        e.type_text("x");
        assert!(find(&e.doc.para(&[1]).unwrap().content.runs[2].marks, Kind::Italic).is_some());
        e.type_text("y");
        assert_eq!(e.doc.para(&[1]).unwrap().content.runs.len(), 3);
    }

    #[test]
    fn copies_and_pastes() {
        let mut e = editor(vec![p("one two"), p("three"), p("")]);
        e.select(at(&[0], 4), at(&[1], 2));
        let f = e.fragment();
        assert!(f.open_start && f.open_end);
        e.go(at(&[1], 5), false);
        e.paste(f);
        assert_eq!((e.doc.plain().as_str(), &e.focus), ("one two\nthreetwo\nth\n", &at(&[2], 2)));
        e.undo();
        e.select(at(&[0], 0), at(&[1], 5));
        let f = e.fragment();
        assert!(!f.open_start);
        e.go(at(&[2], 0), false);
        e.paste(f);
        assert_eq!(e.doc.plain(), "one two\nthree\none two\nthree");
        e.select(at(&[0], 1), at(&[0], 3));
        let f = e.fragment();
        e.go(at(&[1], 0), false);
        e.paste(f);
        assert_eq!(e.doc.para(&[1]).unwrap().text(), "nethree");
    }

    #[test]
    fn changes_tables() {
        let mut e = editor(vec![table(&[&["a", "b"], &["c", "d"]]), p("")]);
        e.go(at(&[0, 0, 1, 0], 1), false);
        e.add_column(true);
        assert_eq!((e.doc.plain().as_str(), e.focus.clone()), ("a\nb\n\nc\nd\n\n", at(&[0, 0, 2, 0], 0)));
        assert_eq!(e.doc.table(&[0]).unwrap().grid().iter().sum::<f64>().round(), 201.0);
        e.type_text("x");
        assert!(e.next_cell(true));
        assert_eq!(e.focus.path, [0, 1, 0, 0]);
        e.add_row(true);
        assert_eq!(e.doc.table(&[0]).unwrap().rows.len(), 3);
        e.delete_rows();
        e.go(at(&[0, 1, 2, 0], 0), false);
        assert!(e.next_cell(true));
        assert_eq!((e.doc.table(&[0]).unwrap().rows.len(), e.focus.path.clone()), (3, vec![0, 2, 0, 0]));
        e.delete_columns();
        assert_eq!(e.doc.plain(), "b\nx\nd\n\n\n\n");
        e.delete_table();
        assert_eq!(e.doc.plain(), "");
        // one in an empty line, one in the middle of a line
        let one = || Table { attrs: Attrs::new(), rows: vec![Rc::new(Row { attrs: Attrs::new(), cells: vec![Cell { attrs: Attrs::new(), blocks: vec![para(Para::default())] }] })] };
        e.insert_table(one());
        assert_eq!((e.doc.blocks.len(), e.focus.path.clone()), (2, vec![0, 0, 0, 0]));
        e.go(at(&[1], 0), false);
        e.type_text("leftright");
        e.go(at(&[1], 4), false);
        e.insert_table(one());
        assert_eq!((e.doc.blocks.len(), e.doc.plain().as_str()), (4, "\nleft\n\nright"));
    }

    #[test]
    fn composes() {
        let mut e = editor(vec![p("ab")]);
        e.go(at(&[0], 1), false);
        e.compose("n", false);
        e.compose("ni", false);
        assert_eq!((e.doc.plain().as_str(), e.composing), ("anib", 2));
        e.compose("你", true);
        assert_eq!((e.doc.plain().as_str(), e.composing), ("a你b", 0));
        e.undo();
        assert_eq!(e.doc.plain(), "ab");
        e.compose("x", false);
        e.compose("", false);
        assert_eq!((e.doc.plain().as_str(), e.composing), ("ab", 0));
    }

    #[test]
    fn something_else_while_composing() {
        let mut e = editor(vec![p("ab"), p("你好")]);
        e.go(at(&[0], 2), false);
        e.compose("ni", false);
        e.go(at(&[1], 3), false);
        assert_eq!((e.composing, std::mem::take(&mut e.interrupted)), (0, true));
        e.compose("ha", false);
        assert_eq!(e.doc.plain(), "abni\n你ha好");
        e.undo();
        e.compose("", false);
        assert_eq!((e.doc.plain().as_str(), e.interrupted), ("abni\n你好", true), "{}", e.doc.plain());
    }

    #[test]
    fn moves_by_words() {
        let e = editor(vec![p("one  two, 三四"), p("next")]);
        let to = |a: usize, forward: bool| e.beside(&at(&[0], a), forward, true).at;
        assert_eq!((to(0, true), to(5, true), to(8, false), to(5, false)), (5, 8, 5, 0));
        assert_eq!(e.beside(&at(&[0], 16), true, true), at(&[1], 0));
        assert_eq!(e.beside(&at(&[1], 0), false, false), at(&[0], 16));
        assert_eq!((word_at("one two", 5), word_at("one two", 7), word_at("", 0)), ((4, 7), (4, 7), (0, 0)));
    }
}
