//! Pages: where the text goes over to the next one, the paper it lies on, headers,
//! footers and notes, and which place in the text is where.
//!
//! The text is laid out in one piece first, from top to bottom ("the flow"). Then it is
//! cut: every page shows a part of the flow, from one height to another.

use super::boxes::*;
use super::look::*;
use crate::rich::doc::*;
use crate::rich::numbers::number;
use crate::text::TextEngine;
use egui::{Pos2, Rect, pos2, vec2};
use serde_json::Value;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// From one sheet to the next, on the screen
pub const BETWEEN: f32 = 12.0;
/// The line above footnotes, with its space
pub const RULE: f32 = 11.25;

/// The paper of a section, in points
#[derive(Clone, Debug, PartialEq)]
pub struct Paper {
    pub w: f32,
    pub h: f32,
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
    pub header: f32,
    pub footer: f32,
    pub grid: f32,
    /// The first page has other headers and footers
    pub first: bool,
    pub start: Option<i64>,
    pub numbers: String,
    /// The section goes on without a new page
    pub goes_on: bool,
    refs: HashMap<String, String>,
}

impl Paper {
    pub fn parse(v: &Value) -> Paper {
        let n = |k: &str| v[k].as_f64().unwrap_or(0.0) as f32 / 20.0;
        let mut refs = HashMap::new();
        for kind in ["header", "footer"] {
            for (which, name) in v["refs"][kind].as_object().into_iter().flatten() {
                refs.insert(format!("{kind}:{which}"), name.as_str().unwrap_or("").to_string());
            }
        }
        Paper {
            w: n("w").max(36.0),
            h: n("h").max(36.0),
            left: n("left") + n("gutter"),
            right: n("right"),
            top: n("top"),
            bottom: n("bottom"),
            header: n("header"),
            footer: n("footer"),
            grid: n("grid"),
            first: v["first"] == true,
            start: v["start"].as_i64(),
            numbers: v["numbers"].as_str().unwrap_or("decimal").into(),
            goes_on: v["kind"] == "continuous",
            refs,
        }
    }
    /// How wide the text is
    pub fn wide(&self) -> f32 {
        (self.w - self.left - self.right).max(30.0)
    }
    /// The part a header or footer is in; `None` where this page has none
    pub fn part(&self, kind: &str, first: bool, even: bool) -> Option<String> {
        let which = if self.first && first { "first" } else if even { "even" } else { "default" };
        let named = self.refs.get(&format!("{kind}:{which}")).filter(|n| !n.is_empty()).cloned();
        named.or_else(|| (which == "default").then(|| format!("new:{kind}")))
    }
}

/// A block of the text in the flow
pub struct Item {
    pub path: Path,
    pub block: BlockBox,
    pub top: f32,
    pub section: usize,
    /// The space above it that is its own
    above: f32,
    flow: Flow,
}

impl Item {
    pub fn bottom(&self) -> f32 {
        self.top + self.block.height()
    }
}

/// A note at the bottom of a page or at the end
#[derive(Clone, Debug)]
pub struct NoteAt {
    pub key: String,
    /// From the top of the text of the page
    pub y: f32,
    pub height: f32,
}

pub struct Page {
    pub section: usize,
    /// The first one of its section
    pub first: bool,
    pub number: i64,
    pub w: f32,
    pub h: f32,
    pub left: f32,
    pub wide: f32,
    /// With what a header or footer needs that is higher than the margin
    pub top: f32,
    pub bottom: f32,
    pub header: Option<String>,
    pub footer: Option<String>,
    /// The part of the flow it shows
    pub from: f32,
    pub to: f32,
    room: f32,
    /// So much at the top is for the heading rows of a table, again
    pub head: f32,
    pub heads: Option<(usize, usize)>,
    /// The first block on it
    start: usize,
    pub foot: Vec<NoteAt>,
    pub end: Vec<NoteAt>,
    /// Where it is on the desk
    pub x: f32,
    pub y: f32,
    /// How high it is drawn: higher than its paper when something on it cannot be split
    pub tall: f32,
    /// It begins in the middle of a row
    pub cut: bool,
}

impl Page {
    /// The name of its header or footer
    pub fn side(&self, kind: &str) -> Option<&String> {
        if kind == "header" { self.header.as_ref() } else { self.footer.as_ref() }
    }
    pub fn rect(&self) -> Rect {
        Rect::from_min_size(pos2(self.x, self.y), vec2(self.w, self.tall))
    }
    /// Something that is no page of its own, such as a header, at this place on the desk
    pub fn plain(at: Pos2, wide: f32, height: f32) -> Page {
        Page {
            section: 0,
            first: true,
            number: 1,
            w: wide,
            h: height,
            left: 0.0,
            wide,
            top: 0.0,
            bottom: 0.0,
            header: None,
            footer: None,
            from: 0.0,
            to: height,
            room: height,
            head: 0.0,
            heads: None,
            start: 0,
            foot: Vec::new(),
            end: Vec::new(),
            x: at.x,
            y: at.y,
            tall: height,
            cut: false,
        }
    }
    /// Where the text begins on the desk, for something at this height of the flow
    pub fn origin(&self) -> Pos2 {
        pos2(self.x + self.left, self.y + self.top - self.from)
    }
}

/// Everything the layout of a document depends on
pub struct Source<'a> {
    pub doc: &'a Doc,
    /// The paper of the last section; the others are in the text
    pub paper: &'a Paper,
    pub parts: &'a HashMap<String, Doc>,
    pub even_odd: bool,
    pub notes: &'a Notes,
    pub styles: &'a Styles,
    pub printed: bool,
}

/// The texts of foot- and endnotes, and how they are numbered
#[derive(Default)]
pub struct Notes {
    pub texts: HashMap<String, Doc>,
    foot: Count,
    end: Count,
}

#[derive(Default)]
struct Count {
    way: String,
    start: u32,
    each_page: bool,
}

impl Notes {
    pub fn parse(v: &Value) -> Notes {
        let mut texts = HashMap::new();
        for kind in ["foot", "end"] {
            for (id, t) in v[kind]["texts"].as_object().into_iter().flatten() {
                texts.insert(format!("{kind}:{id}"), Doc::from_json(t));
            }
        }
        let count = |k: &str, way: &str| Count { way: v[k]["fmt"].as_str().unwrap_or(way).into(), start: v[k]["start"].as_u64().unwrap_or(1) as u32, each_page: v[k]["restart"] == "eachPage" };
        Notes { texts, foot: count("foot", "decimal"), end: count("end", "lowerRoman") }
    }
    fn count(&self, foot: bool) -> &Count {
        if foot { &self.foot } else { &self.end }
    }
    /// The text of a note by how it is referred to (`foot:3`, or `foot:3:own` for one
    /// with a mark of its own)
    pub fn text(&self, key: &str) -> Option<&Doc> {
        self.texts.get(key.strip_suffix(":own").unwrap_or(key))
    }
    /// The numbers of all notes, in the order of the text
    fn numbers(&self, doc: &Doc) -> NoteNumbers {
        let mut out = NoteNumbers::new();
        if self.texts.is_empty() {
            return out;
        }
        let (mut foot, mut end) = (0, 0);
        doc.each_para(&mut |_, _, p| {
            for a in p.content.atoms.iter().filter(|a| a.kind == "raw" && a.text("kind") == "note") {
                let key = a.text("instr");
                if key == "self" || key.ends_with(":own") {
                    continue;
                }
                let is_foot = key.starts_with("foot");
                let n = if is_foot { &mut foot } else { &mut end };
                let c = self.count(is_foot);
                out.insert(key.into(), number(c.start + *n, &c.way));
                *n += 1;
            }
            true
        });
        out
    }
}

#[derive(Default)]
pub struct Layout {
    pub items: Vec<Item>,
    pub pages: Vec<Page>,
    pub numbers: Vec<Option<Rc<Numbered>>>,
    pub notes: NoteNumbers,
    pub papers: Vec<Paper>,
    pub width: f32,
    pub height: f32,
    /// Is all of the text in it? A long one is laid out bit by bit.
    pub complete: bool,
}

/// Lays out a document, for as long as there is time.
pub fn lay_out(src: &Source, engine: &mut TextEngine, boxes: &mut Boxes, time: Duration) -> Layout {
    let began = Instant::now();
    boxes.next_turn();
    let numbers = numbered(src.doc, src.styles);
    let mut notes = src.notes.numbers(src.doc);
    // the sections, by the number of their last block
    let mut papers = Vec::new();
    let mut ends = Vec::new();
    for (i, b) in src.doc.blocks.iter().enumerate() {
        if let Some(s) = b.para().and_then(|p| p.attr("sect")) {
            papers.push(Paper::parse(s));
            ends.push(i);
        }
    }
    papers.push(src.paper.clone());
    ends.push(usize::MAX);

    let mut layout = Layout::default();
    for round in 0..2 {
        let mut set = Setter { engine: &mut *engine, boxes: &mut *boxes, styles: src.styles, numbers: &numbers, notes: &notes, page: None, note: None, grid: 0.0, printed: src.printed };
        let (items, complete) = flow(src.doc, &papers, &ends, &mut set, src.styles.add_spaces, began, time);
        let mut pages = Paging::new(&items, &papers, src, &mut set).run();
        place(&mut pages, &papers);
        let width = papers.iter().map(|p| p.w).fold(0.0, f32::max);
        let height = pages.last().map_or(0.0, |p| p.y + p.tall);
        // where notes begin anew on every page, their numbers are only known now
        let mut again = false;
        if src.notes.foot.each_page && round == 0 {
            for p in &pages {
                for (i, n) in p.foot.iter().filter(|n| !n.key.ends_with(":own")).enumerate() {
                    let text = number(src.notes.foot.start + i as u32, &src.notes.foot.way);
                    again |= notes.insert(n.key.clone(), text.clone()) != Some(text);
                }
            }
        }
        layout = Layout { items, pages, numbers: Vec::new(), notes: NoteNumbers::new(), papers: Vec::new(), width, height, complete };
        if !again {
            break;
        }
    }
    layout.numbers = numbers;
    layout.notes = notes;
    layout.papers = papers;
    layout
}

/// The blocks of the text below each other, with what is in controls
fn flow(doc: &Doc, papers: &[Paper], ends: &[usize], set: &mut Setter, add: bool, began: Instant, time: Duration) -> (Vec<Item>, bool) {
    let mut items: Vec<Item> = Vec::new();
    let mut next = 0;
    let mut y = 0.0;
    let mut above: Option<Rc<ParaBox>> = None;
    let mut section = 0;
    let done = set.boxes.work;
    let paper = &papers[0];
    set.grid = paper.grid;
    let mut at = 0;
    let n = doc.blocks.len();
    while at < n {
        while at > ends[section] {
            section += 1;
            set.grid = papers[section].grid;
        }
        // blocks that belong together because of the lines around them are made together
        let mut upto = at + 1;
        let framed = |b: &Block| b.para().is_some_and(|p| p.attr("box").is_some());
        while upto < n && framed(&doc.blocks[upto - 1]) && framed(&doc.blocks[upto]) && upto <= ends[section] {
            upto += 1;
        }
        let first = next;
        let width = papers[section].wide();
        let some: Blocks = doc.blocks[at..upto].to_vec();
        let mut made: Vec<BlockBox> = some.iter().map(|b| set.block(b, &mut next, width, None, (false, false))).collect();
        if made.len() > 1 {
            set.join(&some, &mut made, first, width, None);
        }
        for (k, b) in made.into_iter().enumerate() {
            let mut add_item = |path: Path, b: &BlockBox| {
                let (own, rules) = match b {
                    BlockBox::Nothing | BlockBox::Stack(_) => return,
                    BlockBox::Para(p) => {
                        y += match &above {
                            Some(a) => space_between(&a.look, &p.look, add),
                            None => p.look.before,
                        };
                        above = Some(p.clone());
                        (p.look.before, p.look.flow)
                    }
                    _ => {
                        y += above.take().map_or(0.0, |a| a.look.after);
                        (0.0, Flow::default())
                    }
                };
                items.push(Item { path, block: b.clone(), top: y, section, above: own, flow: rules });
                y += b.height();
            };
            flatten(&b, &mut vec![at + k], &mut add_item);
        }
        at = upto;
        if set.boxes.work > done + 8 && began.elapsed() > time && at < n {
            return (items, false);
        }
    }
    (items, true)
}
fn flatten(b: &BlockBox, path: &mut Path, add: &mut dyn FnMut(Path, &BlockBox)) {
    match b {
        BlockBox::Stack(s) => {
            for (i, (_, b)) in s.parts.iter().enumerate() {
                path.push(i);
                flatten(b, path, add);
                path.pop();
            }
        }
        _ => add(path.clone(), b),
    }
}

fn flatten_at(b: &BlockBox, path: &mut Path, y: f32, add: &mut dyn FnMut(Path, &BlockBox, f32)) {
    match b {
        BlockBox::Stack(s) => {
            for (i, (dy, b)) in s.parts.iter().enumerate() {
                path.push(i);
                flatten_at(b, path, y + dy, add);
                path.pop();
            }
        }
        BlockBox::Nothing => {}
        _ => add(path.clone(), b, y),
    }
}

/// All lines of text in a part of a table, from top to bottom of each
fn lines_in(t: &TableBox, rows: Range<usize>) -> Vec<(f32, f32)> {
    let (from, to) = (t.rows[rows.start].y, t.rows[rows.end - 1].y + t.rows[rows.end - 1].height);
    let mut out = Vec::new();
    for c in t.cells.iter().filter(|c| c.area.min.y < to - 0.01 && c.area.max.y > from + 0.01) {
        for (y, b) in &c.stack.parts {
            b.each(&mut Vec::new(), c.text + vec2(0.0, *y), &mut |_, at, p| {
                out.extend((0..p.lines.lines.len()).map(|i| p.line(i)).map(|(a, b)| (at.y + a, at.y + b)));
            });
        }
    }
    out
}

/// Where a row can be cut at or above `y` without going through a line of text
fn cut_row(lines: &[(f32, f32)], y: f32) -> Option<f32> {
    let mut cut = y;
    while let Some(l) = lines.iter().find(|l| l.0 < cut - 0.5 && l.1 > cut + 0.5) {
        cut = l.0;
    }
    // something has to be left on each side of it
    (lines.iter().any(|l| l.1 <= cut + 0.5) && lines.iter().any(|l| l.0 >= cut - 0.5)).then_some(cut)
}

struct Paging<'a, 's, 'e> {
    items: &'a [Item],
    papers: &'a [Paper],
    src: &'a Source<'a>,
    set: &'s mut Setter<'e>,
    /// Footnotes: at which height of the flow they are referred to, and how high they are
    foot: Vec<(f32, NoteAt)>,
    end: Vec<NoteAt>,
    pages: Vec<Page>,
    /// The height of headers and footers by name and width
    sides: HashMap<(String, u32), f32>,
}

impl<'a, 's, 'e> Paging<'a, 's, 'e> {
    fn new(items: &'a [Item], papers: &'a [Paper], src: &'a Source<'a>, set: &'s mut Setter<'e>) -> Self {
        let mut p = Paging { items, papers, src, set, foot: Vec::new(), end: Vec::new(), pages: Vec::new(), sides: HashMap::new() };
        if !src.notes.texts.is_empty() {
            for it in items {
                for (y, key) in it.block.notes() {
                    let Some(text) = src.notes.text(&key) else { continue };
                    let height = p.stack(text, papers[it.section].wide(), None).height;
                    let note = NoteAt { key: key.clone(), y: 0.0, height };
                    if key.starts_with("foot") { p.foot.push((it.top + y, note)) } else { p.end.push(note) }
                }
            }
            p.foot.sort_by(|a, b| a.0.total_cmp(&b.0));
        }
        p
    }

    fn stack(&mut self, doc: &Doc, width: f32, page: Option<(&str, &str)>) -> Stack {
        let numbers = numbered(doc, self.src.styles);
        let mut set = Setter { engine: &mut *self.set.engine, boxes: &mut *self.set.boxes, numbers: &numbers, page, note: Some("1"), grid: 0.0, ..*self.set };
        set.stack(&doc.blocks, &mut 0, width, None, false)
    }

    /// How high a header or footer is in a page this wide
    fn side(&mut self, name: &str, width: f32) -> f32 {
        let key = (name.to_string(), width.to_bits());
        if let Some(h) = self.sides.get(&key) {
            return *h;
        }
        let src = self.src;
        let h = src.parts.get(name).map_or(0.0, |d| self.stack(d, width, Some(("1", "1"))).height);
        self.sides.insert(key, h);
        h
    }

    /// The margins and the room of a page. Headers that need more than the margin push
    /// the text down.
    fn open(&mut self, from: f32, section: usize, first: bool, start: usize) {
        let p = &self.papers[section];
        let before = self.pages.last().map_or(0, |b| b.number);
        let number = if first { p.start.unwrap_or(before + 1) } else { before + 1 };
        let even = self.src.even_odd && number % 2 == 0;
        let wide = p.wide();
        let part = |kind| p.part(kind, first, even).filter(|n| self.src.parts.contains_key(n));
        let (header, footer) = (part("header"), part("footer"));
        let (mut top, mut bottom) = (p.top, p.bottom);
        if let Some(h) = &header {
            top = top.max(p.header + self.side(h, wide));
        }
        if let Some(f) = &footer {
            bottom = bottom.max(p.footer + self.side(f, wide));
        }
        let room = (p.h - top - bottom).max(45.0);
        self.pages.push(Page { section, first, number, w: p.w, h: p.h, left: p.left, wide, top, bottom, header, footer, from, to: from, room, head: 0.0, heads: None, start, foot: Vec::new(), end: Vec::new(), x: 0.0, y: 0.0, tall: p.h, cut: false });
    }
    fn page(&mut self) -> &mut Page {
        self.pages.last_mut().expect("there is always one")
    }
    /// What the footnotes of the text between two heights take of a page
    fn below(&self, a: f32, b: f32) -> f32 {
        let i = self.foot.partition_point(|n| n.0 < a);
        let sum: f32 = self.foot[i..].iter().take_while(|n| n.0 < b).map(|n| n.1.height).sum();
        if sum > 0.0 { sum + RULE } else { 0.0 }
    }
    fn fits(&mut self, y: f32) -> bool {
        let (from, room, head) = (self.page().from, self.page().room, self.page().head);
        y + self.below(from + head, y) <= from + room + 0.5
    }
    fn inside(&mut self, y: f32) {
        let p = self.page();
        p.to = p.to.max(y);
    }

    /// Moves a block to the next page, with those that must stay with it. Gives the first
    /// one that moves, or nothing if it is the first one on its page.
    fn whole(&mut self, i: usize) -> Option<usize> {
        let start = self.page().start;
        if i <= start {
            return None;
        }
        // what must stay with this one goes along, unless that is all there is on the page
        let mut j = i;
        while j > start && self.items[j - 1].flow.next == Some(true) {
            j -= 1;
        }
        if j <= start {
            j = i;
        }
        let it = &self.items[j];
        let p = self.page();
        p.to = p.to.min(it.top);
        let section = self.page().section;
        self.open(it.top, section, false, j);
        Some(j)
    }

    fn run(mut self) -> Vec<Page> {
        let items = self.items;
        self.open(0.0, items.first().map_or(0, |i| i.section), true, 0);
        let mut forced = vec![false; items.len() + 1];
        let mut i = 0;
        while i < items.len() {
            let it = &items[i];
            let para = if let BlockBox::Para(p) = &it.block { Some(p.clone()) } else { None };
            let below = para.as_ref().map_or(0.0, |p| if p.joined.1 { 0.0 } else { p.look.frame.room(2) });
            let (top, bottom) = (it.top, it.bottom() - below);
            let section = self.page().section;
            // the space above it counts where somebody wanted a new page, but not where a
            // page is just full
            let with_space = top - it.above;
            if it.section != section {
                if !self.papers[it.section].goes_on && i > 0 {
                    self.open(with_space, it.section, true, i);
                } else {
                    self.page().section = it.section;
                }
            } else if (it.flow.breaks == Some(true) || forced[i]) && i > 0 && top > self.page().from + 0.5 {
                self.open(with_space, section, false, i);
            }
            let section = it.section;
            if let Some(p) = &para {
                // a page break somebody put in: what comes after it is on a new page
                for b in &p.lines.breaks {
                    if *b < p.lines.lines.len() {
                        let y = top + p.line(*b).0;
                        if y > self.page().from + 0.5 {
                            self.inside(y);
                            self.open(y, section, false, i);
                        }
                    } else if i + 1 < items.len() {
                        forced[i + 1] = true;
                    } else {
                        self.inside(bottom);
                        self.open(bottom, section, false, i);
                    }
                }
            }
            if self.fits(bottom) {
                self.inside(bottom);
                i += 1;
                continue;
            }

            // it does not fit: the page goes over within it, or before it
            if let BlockBox::Table(t) = &it.block {
                i = self.table(i, t.clone());
                continue;
            }
            let lines: Vec<(f32, f32)> = match &para {
                Some(p) => {
                    let n = p.lines.lines.len();
                    (0..n).map(|k| p.line(k)).enumerate().map(|(k, (a, b))| (if k == 0 { top } else { top + a }, if k + 1 == n { bottom } else { top + b })).collect()
                }
                None => Vec::new(),
            };
            if lines.len() < 2 || it.flow.whole == Some(true) {
                if let Some(j) = self.whole(i) {
                    i = j;
                    continue;
                }
                if lines.len() < 2 {
                    let p = self.page();
                    p.room = p.room.max(bottom - p.from);
                    self.inside(bottom);
                    i += 1;
                    continue;
                }
            }
            // the first line on this page
            let from = self.page().from;
            let mut s = lines.iter().position(|l| l.0 >= from - 0.5).unwrap_or(0);
            let mut moved = None;
            while s < lines.len() {
                let mut n = s; // the first line that does not fit
                while n < lines.len() && self.fits(lines[n].1) {
                    n += 1;
                }
                if n == lines.len() {
                    break;
                }
                let mut k = n;
                if it.flow.widow != Some(false) {
                    // no line of a paragraph alone at the top or at the bottom of a page
                    if lines.len() - n == 1 && n - s >= 2 {
                        k = n - 1;
                    }
                    if s == 0 && k < 2 {
                        k = 0;
                    }
                }
                if k == 0 {
                    moved = self.whole(i);
                    if moved.is_some() {
                        break;
                    }
                    k = n;
                }
                if k == s {
                    // a line that no page is high enough for
                    let from = self.page().from;
                    let notes = self.below(from, lines[s].1);
                    self.page().room = lines[s].1 - from + notes;
                    self.inside(lines[s].1);
                    k = s + 1;
                    if k == lines.len() {
                        break;
                    }
                }
                self.inside(lines[k].0);
                self.open(lines[k].0, section, false, i);
                s = k;
            }
            if let Some(j) = moved {
                i = j;
                continue;
            }
            self.inside(bottom);
            i += 1;
        }
        self.place_notes();
        self.pages
    }

    /// Cuts a table that does not fit. Gives the block to go on with.
    fn table(&mut self, i: usize, t: Rc<TableBox>) -> usize {
        let top = self.items[i].top;
        let section = self.items[i].section;
        let heads = t.heads().min(t.rows.len().saturating_sub(1));
        let high: f32 = t.rows[..heads].iter().map(|r| r.height).sum();
        let mut k = 0;
        while k < t.rows.len() {
            let r = &t.rows[k];
            let (a, b) = (top + r.y, top + r.y + r.height);
            if self.fits(b) {
                self.inside(b);
                k += 1;
                continue;
            }
            let again = if k >= heads { heads } else { 0 };
            let head = if again > 0 { high } else { 0.0 };
            let (from, room, was) = (self.page().from, self.page().room, self.page().head);
            let cut = if r.rules.whole {
                None
            } else {
                let end = from + room;
                let lines: Vec<(f32, f32)> = lines_in(&t, k..k + 1).into_iter().map(|(x, y)| (top + x, top + y)).filter(|l| l.1 > a && l.0 < b).collect();
                cut_row(&lines, end - self.below(from + was, end))
            };
            let next = |s: &mut Self, y: f32, cut: bool| {
                s.open(y - head, section, false, i);
                let p = s.page();
                (p.head, p.cut) = (head, cut);
                p.heads = (again > 0).then_some((i, again));
            };
            if let Some(cut) = cut.filter(|c| *c > from + 0.5 && *c > from + was + 0.5) {
                self.inside(cut);
                next(self, cut, true); // the rest of the row
            } else if a > from + was + 0.5 {
                if k == 0 {
                    if let Some(j) = self.whole(i) {
                        return j;
                    }
                }
                next(self, a, false);
            } else {
                // a row that no page is high enough for
                self.page().room = b - from;
                self.inside(b);
            }
        }
        i + 1
    }

    /// Which notes stand on which page. Endnotes come after the text, on more pages if
    /// there is no room.
    fn place_notes(&mut self) {
        let last = self.pages.len() - 1;
        for (i, p) in self.pages.iter_mut().enumerate() {
            let a = self.foot.partition_point(|n| n.0 < p.from + p.head);
            let b = if i == last { self.foot.len() } else { self.foot.partition_point(|n| n.0 < p.to) };
            p.foot = self.foot[a..b.max(a)].iter().map(|n| n.1.clone()).collect();
            let high: f32 = p.foot.iter().map(|n| n.height).sum();
            // they stand at the bottom of the text
            let mut y = p.h.max(p.top + p.room + p.bottom) - p.bottom - p.top - high;
            for n in &mut p.foot {
                n.y = y;
                y += n.height;
            }
        }
        let p = self.page();
        let mut y = p.to - p.from + RULE;
        for n in std::mem::take(&mut self.end) {
            let p = self.page();
            let taken: f32 = if p.foot.is_empty() { 0.0 } else { p.foot.iter().map(|n| n.height).sum::<f32>() + RULE };
            if y + n.height > p.room - taken && y > RULE {
                let (to, section, start) = (p.to, p.section, p.start);
                self.open(to, section, false, start);
                y = 0.0;
            }
            self.page().end.push(NoteAt { y, ..n.clone() });
            y += n.height;
        }
    }
}

/// Lays the sheets below each other, narrower ones in the middle.
fn place(pages: &mut [Page], papers: &[Paper]) {
    let width = papers.iter().map(|p| p.w).fold(0.0, f32::max);
    let mut y = 0.0;
    for p in pages {
        p.x = (width - p.w) / 2.0;
        p.y = y;
        p.tall = p.h.max(p.top + p.room + p.bottom);
        y += p.tall + BETWEEN;
    }
}

// ---------------------------------------------------------------- places in the text

impl Layout {
    /// Blocks that are laid out already, such as those of a header, at a place on the desk
    pub fn of_stack(stack: &Stack, at: Pos2, wide: f32) -> Layout {
        let mut items = Vec::new();
        for (i, (y, b)) in stack.parts.iter().enumerate() {
            flatten_at(b, &mut vec![i], *y, &mut |path, b, y| items.push(Item { path, block: b.clone(), top: y, section: 0, above: 0.0, flow: Flow::default() }));
        }
        Layout { items, pages: vec![Page::plain(at, wide, stack.height.max(1.0))], width: wide, height: stack.height, complete: true, ..Layout::default() }
    }

    /// The block with a paragraph, where the paragraph is in it, and its box
    pub fn find(&self, path: &Path) -> Option<(usize, Pos2, &Rc<ParaBox>)> {
        let i = self.items.partition_point(|it| it.path <= *path).checked_sub(1)?;
        let it = &self.items[i];
        let way = path.strip_prefix(it.path.as_slice())?;
        let (at, p) = it.block.find(way)?;
        Some((i, at, p))
    }
    /// The page that shows this height of the flow
    pub fn page_at(&self, y: f32) -> usize {
        self.pages.partition_point(|p| p.from + p.head <= y + 0.01).saturating_sub(1)
    }
    /// Where the cursor stands on the desk, and on which page
    pub fn caret(&self, pos: &Pos, at_line_end: bool) -> Option<(usize, Rect)> {
        let (i, at, p) = self.find(&pos.path)?;
        let c = p.lines.caret(pos.at, at_line_end);
        let y = self.items[i].top + at.y + p.text_y;
        let page = self.page_at(y + c.center().y);
        let o = self.pages.get(page)?.origin();
        Some((page, c.translate(vec2(o.x + at.x, o.y + y))))
    }
    /// The page at a height of the desk, or the closest one
    pub fn page_near(&self, y: f32) -> usize {
        self.pages.partition_point(|p| p.y + p.tall + BETWEEN / 2.0 < y).min(self.pages.len().saturating_sub(1))
    }
    /// The place in the text that is closest to a point on the desk
    pub fn hit(&self, p: Pos2) -> Option<(Pos, bool)> {
        let page = self.pages.get(self.page_near(p.y))?;
        let o = page.origin();
        let low = page.from + page.head;
        let y = (p.y - o.y).clamp(low + 0.1, (page.to - 0.1).max(low + 0.1));
        self.hit_flow(pos2(p.x - o.x, y))
    }
    fn hit_flow(&self, p: Pos2) -> Option<(Pos, bool)> {
        let text = |it: &Item| !matches!(it.block, BlockBox::Label(_) | BlockBox::Nothing);
        let mut i = self.items.partition_point(|it| it.top <= p.y).saturating_sub(1);
        if !self.items.get(i).is_some_and(text) {
            i = self.items[..i].iter().rposition(text).or_else(|| self.items.iter().position(text))?;
        } else if p.y > self.items[i].bottom() {
            // between two: the closer one
            if let Some(next) = self.items.get(i + 1).filter(|n| text(n) && n.top - p.y < p.y - self.items[i].bottom()) {
                let _ = next;
                i += 1;
            }
        }
        let it = &self.items[i];
        let mut path = it.path.clone();
        let (at, end) = it.block.hit(p - vec2(0.0, it.top), &mut path)?;
        Some((Pos::new(path, at), end))
    }

    /// The place on the next line below or above, as far right as `x` on the desk
    pub fn beside_line(&self, pos: &Pos, at_line_end: bool, x: f32, down: bool) -> Option<(Pos, bool)> {
        let (i, at, p) = self.find(&pos.path)?;
        let line = p.lines.line_at(pos.at, at_line_end);
        let (top, bottom) = p.line(line);
        let page = &self.pages[self.page_at(self.items[i].top + at.y + (top + bottom) / 2.0)];
        let x = x - page.origin().x;
        let here = (at.y + top, at.y + bottom);
        let mut k = i;
        let mut limit = Some(here);
        loop {
            if let Some(found) = next_line(&self.items[k], x, limit, down) {
                return Some(found);
            }
            limit = None;
            k = if down { k + 1 } else { k.checked_sub(1)? };
            if k >= self.items.len() {
                return None;
            }
        }
    }
    /// The first and the last place of a line
    pub fn line_ends(&self, pos: &Pos, at_line_end: bool) -> Option<(Pos, Pos)> {
        let (_, _, p) = self.find(&pos.path)?;
        let (a, b) = p.lines.ends_of(p.lines.line_at(pos.at, at_line_end));
        Some((Pos::new(pos.path.clone(), a), Pos::new(pos.path.clone(), b)))
    }

    /// The blocks that a page shows
    pub fn on_page(&self, page: &Page) -> Range<usize> {
        let a = self.items.partition_point(|it| it.bottom() <= page.from + page.head + 0.01);
        // (a line without height, such as an empty one after a table, belongs to what is above)
        let b = self.items.partition_point(|it| it.top < page.to - 0.01);
        a.min(b)..b
    }
}

/// The line of a block below or above `limit` that is the closest one, in the column
/// where `x` is
fn next_line(it: &Item, x: f32, limit: Option<(f32, f32)>, down: bool) -> Option<(Pos, bool)> {
    let mut best: Option<(f32, Path, usize, Pos2, Rc<ParaBox>)> = None;
    let mut look = |path: &Path, at: Pos2, p: &Rc<ParaBox>| {
        for l in 0..p.lines.lines.len() {
            let (a, b) = p.line(l);
            let (a, b) = (a + at.y, b + at.y);
            let ok = match limit {
                Some((top, bottom)) => if down { a >= bottom - 0.6 } else { b <= top + 0.6 },
                None => true,
            };
            let far = if down { a } else { -b };
            // (in a row of a table the cell at this place is the one; see below)
            if ok && best.as_ref().is_none_or(|o| far < o.0 - 0.01) {
                best = Some((far, path.clone(), l, at, p.clone()));
            }
        }
    };
    let mut path = it.path.clone();
    match &it.block {
        BlockBox::Table(t) => {
            for c in &t.cells {
                // a cell where x is, or the first or last one of a row if it is next to it
                let first = c.area.min.x <= t.columns[0] + 0.01;
                let last = c.area.max.x >= t.columns.last().copied().unwrap_or(0.0) - 0.01;
                if (x >= c.area.min.x || first) && (x < c.area.max.x || last) && !c.stack.parts.is_empty() {
                    path.extend([c.row, c.cell]);
                    for (i, (y, b)) in c.stack.parts.iter().enumerate() {
                        path.push(i);
                        b.each(&mut path, c.text + vec2(0.0, *y), &mut look);
                        path.pop();
                    }
                    path.truncate(path.len() - 2);
                }
            }
        }
        b => b.each(&mut path, Pos2::ZERO, &mut look),
    }
    let (_, path, line, at, p) = best?;
    let (at, end) = p.lines.hit_line(line, x - at.x);
    Some((Pos::new(path, at), end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    pub fn styles() -> Styles {
        Styles::parse(&json!({"tab": 720, "compat": 15, "styles": {"defaults": {"pt": 10, "ascii": "Liberation Sans", "line": {"v": 400, "rule": "exact"}}, "default": "", "list": [{"id": "next", "props": {"flow": {"next": true}}}]}}))
    }
    /// A page with room for 10 lines of 20 points
    fn paper() -> Paper {
        Paper::parse(&json!({"w": 6000, "h": 6000, "top": 1000, "bottom": 1000, "left": 1000, "right": 1000, "header": 500, "footer": 500}))
    }
    fn p(text: &str) -> Value {
        json!({"type": "paragraph", "attrs": {}, "content": [{"type": "text", "text": text}]})
    }
    fn styled(style: &str) -> Value {
        json!({"type": "paragraph", "attrs": {"style": style}, "content": [{"type": "text", "text": "x"}]})
    }
    fn lay_with(blocks: Vec<Value>, parts: &HashMap<String, Doc>, notes: &Notes) -> (Doc, Layout) {
        let doc = Doc::from_json(&json!({"content": blocks}));
        let (styles, paper) = (styles(), paper());
        let src = Source { doc: &doc, paper: &paper, parts, even_odd: false, notes, styles: &styles, printed: false };
        let l = lay_out(&src, &mut TextEngine::default(), &mut Boxes::default(), Duration::from_secs(9));
        (doc, l)
    }
    fn lay(blocks: Vec<Value>) -> Layout {
        lay_with(blocks, &HashMap::new(), &Notes::default()).1
    }
    fn parts(l: &Layout) -> Vec<(i32, i32)> {
        l.pages.iter().map(|p| (p.from.round() as i32, p.to.round() as i32)).collect()
    }

    #[test]
    fn lines_go_over() {
        let l = lay((0..23).map(|_| p("x")).collect());
        assert_eq!(parts(&l), [(0, 200), (200, 400), (400, 460)]);
        assert_eq!(l.pages.iter().map(|p| p.number).collect::<Vec<_>>(), [1, 2, 3]);
        // a paragraph over two pages leaves no line alone
        let long = |n: usize| p(&vec!["line"; n].join("\n").replace('\n', &" long".repeat(12)));
        let _ = long;
        let mut blocks: Vec<Value> = (0..9).map(|_| p("x")).collect();
        let lines = |n: usize| {
            let mut c = Vec::new();
            for i in 0..n {
                if i > 0 {
                    c.push(json!({"type": "hard_break"}));
                }
                c.push(json!({"type": "text", "text": "x"}));
            }
            json!({"type": "paragraph", "attrs": {}, "content": c})
        };
        blocks.push(lines(4));
        // only one line would fit: all of it moves
        assert_eq!(parts(&lay(blocks.clone())), [(0, 180), (180, 260)]);
        blocks.remove(0);
        assert_eq!(parts(&lay(blocks.clone())), [(0, 200), (200, 240)]);
        *blocks.last_mut().unwrap() = lines(3);
        // two would fit, but one would be alone on the next page
        assert_eq!(parts(&lay(blocks)), [(0, 160), (160, 220)]);
    }

    #[test]
    fn pages_somebody_wants() {
        let br = json!({"type": "paragraph", "attrs": {}, "content": [{"type": "text", "text": "a"}, {"type": "page_break"}, {"type": "text", "text": "b"}]});
        assert_eq!(parts(&lay(vec![p("x"), br, p("y")])), [(0, 40), (40, 80)]);
        let end = json!({"type": "paragraph", "attrs": {}, "content": [{"type": "page_break"}]});
        assert_eq!(parts(&lay(vec![p("x"), end.clone(), p("y")])), [(0, 40), (40, 60)]);
        assert_eq!(parts(&lay(vec![p("x"), end])).len(), 2);
        let before = json!({"type": "paragraph", "attrs": {"flow": {"break": true}, "spacing": {"w:before": "200"}}});
        // (the space above it counts there)
        assert_eq!(parts(&lay(vec![p("x"), before])), [(0, 20), (20, 50)]);
        // a section with another paper
        let mut last = p("x");
        last["attrs"]["sect"] = json!({"w": 8000, "h": 4000, "top": 1000, "bottom": 1000, "left": 1000, "right": 1000, "start": 5});
        let l = lay(vec![last, p("y")]);
        assert_eq!((l.pages.len(), l.pages[0].w, l.pages[0].number, l.pages[1].w, l.pages[1].x), (2, 400.0, 5, 300.0, 50.0));
    }

    #[test]
    fn headings_stay_with_what_follows() {
        let mut blocks: Vec<Value> = (0..8).map(|_| p("x")).collect();
        blocks.extend([styled("next"), styled("next")]);
        blocks.push(p("y"));
        assert_eq!(parts(&lay(blocks)), [(0, 160), (160, 220)]);
    }

    fn table(rows: usize, tall: usize, head: bool) -> Value {
        let row = |i: usize| {
            let text: Vec<Value> = (0..tall).map(|_| p("x")).collect();
            json!({"type": "table_row", "attrs": {"trpr": if head && i == 0 { "<w:trPr><w:tblHeader/></w:trPr>" } else { "" }}, "content": [{"type": "table_cell", "attrs": {}, "content": text}, {"type": "table_cell", "attrs": {}, "content": [p("y")]}]})
        };
        json!({"type": "table", "attrs": {"grid": [2000, 2000], "tblpr": "x"}, "content": (0..rows).map(row).collect::<Vec<_>>()})
    }

    #[test]
    fn tables_go_over() {
        assert_eq!(parts(&lay(vec![p("x"), table(12, 1, false)])), [(0, 200), (200, 260)]);
        // the heading row again, on every page
        let l = lay(vec![p("x"), table(24, 1, true)]);
        assert_eq!(l.pages.iter().map(|p| (p.from + p.head).round() as i32).collect::<Vec<_>>(), [0, 200, 380]);
        assert_eq!((l.pages[1].head, l.pages[1].heads), (20.0, Some((1, 1))));
        // rows higher than what is left are cut between their lines
        let l = lay(vec![table(3, 7, false)]);
        assert_eq!(parts(&l), [(0, 200), (200, 400), (400, 420)]);
        assert!(l.pages[1].cut);
    }

    #[test]
    fn notes_take_room() {
        let mark = |n: u32| json!({"type": "raw", "attrs": {"kind": "note", "instr": format!("foot:{n}"), "xml": ""}});
        let notes = Notes::parse(&json!({"foot": {"texts": {"1": {"content": [p("one")]}, "2": {"content": [p("two")]}}}, "end": {}}));
        let mut blocks: Vec<Value> = (0..12).map(|_| p("x")).collect();
        blocks[1]["content"] = json!([{"type": "text", "text": "a"}, mark(1)]);
        blocks[11]["content"] = json!([mark(2)]);
        let (_, l) = lay_with(blocks, &HashMap::new(), &notes);
        // the first page has room for eight lines and the note with its line
        assert_eq!(parts(&l), [(0, 160), (160, 240)]);
        assert_eq!((l.pages[0].foot.len(), l.pages[0].foot[0].y, l.notes["foot:2"].as_str()), (1, 180.0, "2"));
    }

    #[test]
    fn a_high_header_pushes_the_text() {
        let part = Doc::from_json(&json!({"content": [p("1"), p("2"), p("3")]}));
        let mut paper = json!({"w": 6000, "h": 6000, "top": 1000, "bottom": 1000, "left": 1000, "right": 1000, "header": 500, "footer": 500});
        paper["refs"] = json!({"header": {"default": "h.xml"}});
        let doc = Doc::from_json(&json!({"content": [p("x")]}));
        let parts = HashMap::from([("h.xml".to_string(), part)]);
        let (styles, paper) = (styles(), Paper::parse(&paper));
        let src = Source { doc: &doc, paper: &paper, parts: &parts, even_odd: false, notes: &Notes::default(), styles: &styles, printed: false };
        let l = lay_out(&src, &mut TextEngine::default(), &mut Boxes::default(), Duration::from_secs(9));
        assert_eq!((l.pages[0].top, l.pages[0].header.as_deref()), (85.0, Some("h.xml")));
    }

    #[test]
    fn finds_places() {
        let mut blocks: Vec<Value> = (0..12).map(|i| p(&format!("line {i}"))).collect();
        blocks.insert(5, table(2, 1, false));
        let l = lay(blocks);
        // on the second page
        let at = Pos::new(vec![12], 3);
        let (page, c) = l.caret(&at, false).unwrap();
        assert_eq!(page, 1);
        assert_eq!(l.hit(c.center() + vec2(0.5, 0.0)), Some((at.clone(), false)));
        // up from there to the last line of the first page, and on into the table
        let (up, _) = l.beside_line(&at, false, c.min.x, false).unwrap();
        assert_eq!(up.path, [11]);
        let below = Pos::new(vec![6], 6);
        let x = l.caret(&below, false).unwrap().1.min.x;
        let (cell, _) = l.beside_line(&below, false, x, false).unwrap();
        assert_eq!(cell.path, [5, 1, 0, 0]);
        let (cell, _) = l.beside_line(&below, false, x + 100.0, false).unwrap();
        assert_eq!(cell.path, [5, 1, 1, 0]);
        let (next, _) = l.beside_line(&cell, false, x + 100.0, true).unwrap();
        assert_eq!(next.path, [6]);
        assert_eq!(l.beside_line(&Pos::new(vec![0], 0), false, 50.0, false), None);
        // next to the paper: the line at that height
        let first = l.caret(&Pos::new(vec![2], 0), false).unwrap().1;
        assert_eq!(l.hit(pos2(-100.0, first.center().y)), Some((Pos::new(vec![2], 0), false)));
        assert_eq!(l.hit(pos2(0.0, 99999.0)).unwrap().0.path, [12]);
    }
}
