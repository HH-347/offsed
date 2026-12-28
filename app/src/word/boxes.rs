//! Blocks of a document laid out: how high they are, where their lines stand, and which
//! place in the text is at a point. Every block has a system of its own, in points, with
//! zero at the left edge of the column it is in.

use super::look::*;
use crate::canvas::Ink;
use crate::rich::doc::*;
use crate::rich::lines::{Align, Lines, Look, Setting};
use crate::text::{FALLBACK, TextEngine};
use egui::{Pos2, Rect, pos2, vec2};
use serde_json::Value;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;

/// A paragraph
pub struct ParaBox {
    pub look: ParaLook,
    pub lines: Rc<Lines>,
    /// Where its lines begin, under the line around it
    pub text_y: f32,
    pub height: f32,
    pub width: f32,
    /// Is it in one frame with the one above, and the one below?
    pub joined: (bool, bool),
    /// The notes it refers to, and how far down
    pub notes: Vec<(f32, String)>,
}

impl ParaBox {
    /// Top and bottom of a line in the box
    pub fn line(&self, i: usize) -> (f32, f32) {
        let l = &self.lines.lines[i];
        (self.text_y + l.top, self.text_y + l.bottom())
    }
}

/// Blocks below each other
pub struct Stack {
    pub parts: Vec<(f32, BlockBox)>,
    pub height: f32,
}

pub struct CellBox {
    pub row: usize,
    pub cell: usize,
    /// Within the table; with all the rows it goes over
    pub area: Rect,
    /// Where its text begins
    pub text: Pos2,
    pub stack: Rc<Stack>,
    pub fill: Option<Ink>,
    pub gap: bool,
    /// Its text is cut off at the bottom: the row has a height of its own
    pub cut: bool,
}

pub struct RowBox {
    pub y: f32,
    pub height: f32,
    pub rules: RowRules,
}

pub struct TableBox {
    pub rows: Vec<RowBox>,
    pub cells: Vec<CellBox>,
    /// Lines, each from one point to another
    pub edges: Vec<(Pos2, Pos2, Edge)>,
    pub height: f32,
    pub lined: bool,
    pub notes: Vec<(f32, String)>,
    /// Where its columns are
    pub columns: Vec<f32>,
}

/// Something that is only shown
pub struct LabelBox {
    pub lines: Rc<Lines>,
    pub height: f32,
    pub width: f32,
}

#[derive(Clone)]
pub enum BlockBox {
    Para(Rc<ParaBox>),
    Table(Rc<TableBox>),
    /// A control and what is in it
    Stack(Rc<Stack>),
    Label(Rc<LabelBox>),
    Nothing,
}

impl BlockBox {
    pub fn height(&self) -> f32 {
        match self {
            BlockBox::Para(p) => p.height,
            BlockBox::Table(t) => t.height,
            BlockBox::Stack(s) => s.height,
            BlockBox::Label(l) => l.height,
            BlockBox::Nothing => 0.0,
        }
    }
    pub fn notes(&self) -> Vec<(f32, String)> {
        match self {
            BlockBox::Para(p) => p.notes.clone(),
            BlockBox::Table(t) => t.notes.clone(),
            BlockBox::Stack(s) => s.notes(),
            _ => Vec::new(),
        }
    }
    /// Goes through all paragraphs in it, in the order of the text.
    pub fn each<'a>(&'a self, path: &mut Path, at: Pos2, visit: &mut dyn FnMut(&Path, Pos2, &'a Rc<ParaBox>)) {
        match self {
            BlockBox::Para(p) => visit(path, at, p),
            BlockBox::Table(t) => {
                for c in &t.cells {
                    path.extend([c.row, c.cell]);
                    c.stack.each(path, at + c.text.to_vec2(), visit);
                    path.truncate(path.len() - 2);
                }
            }
            BlockBox::Stack(s) => s.each(path, at, visit),
            _ => {}
        }
    }
    /// The paragraph at the end of a way that begins in this block
    pub fn find(&self, way: &[usize]) -> Option<(Pos2, &Rc<ParaBox>)> {
        match self {
            BlockBox::Para(p) if way.is_empty() => Some((Pos2::ZERO, p)),
            BlockBox::Table(t) => {
                let (r, c) = (*way.first()?, *way.get(1)?);
                let cell = t.cell(r, c)?;
                let (at, p) = cell.stack.find(&way[2..])?;
                Some((at + cell.text.to_vec2(), p))
            }
            BlockBox::Stack(s) => s.find(way),
            _ => None,
        }
    }
    /// The place in the text that is closest to a point
    pub fn hit(&self, p: Pos2, path: &mut Path) -> Option<(usize, bool)> {
        match self {
            BlockBox::Para(b) => Some(b.lines.hit(pos2(p.x, p.y - b.text_y))),
            BlockBox::Table(t) => {
                let c = t.cell_at(p)?;
                path.extend([c.row, c.cell]);
                c.stack.hit(p - c.text.to_vec2(), path)
            }
            BlockBox::Stack(s) => s.hit(p, path),
            _ => None,
        }
    }
}

impl Stack {
    fn each<'a>(&'a self, path: &mut Path, at: Pos2, visit: &mut dyn FnMut(&Path, Pos2, &'a Rc<ParaBox>)) {
        for (i, (y, b)) in self.parts.iter().enumerate() {
            path.push(i);
            b.each(path, at + vec2(0.0, *y), visit);
            path.pop();
        }
    }
    pub fn find(&self, way: &[usize]) -> Option<(Pos2, &Rc<ParaBox>)> {
        let (y, b) = self.parts.get(*way.first()?)?;
        let (at, p) = b.find(&way[1..])?;
        Some((at + vec2(0.0, *y), p))
    }
    pub fn hit(&self, p: Pos2, path: &mut Path) -> Option<(usize, bool)> {
        let text = |b: &BlockBox| !matches!(b, BlockBox::Nothing | BlockBox::Label(_));
        let below = self.parts.iter().rposition(|(y, b)| text(b) && *y <= p.y);
        let i = below.or_else(|| self.parts.iter().position(|(_, b)| text(b)))?;
        path.push(i);
        self.parts[i].1.hit(p - vec2(0.0, self.parts[i].0), path)
    }
    fn notes(&self) -> Vec<(f32, String)> {
        self.parts.iter().flat_map(|(y, b)| b.notes().into_iter().map(move |(n, k)| (n + y, k))).collect()
    }
}

impl TableBox {
    pub fn cell(&self, row: usize, cell: usize) -> Option<&CellBox> {
        let i = self.cells.binary_search_by_key(&(row, cell), |c| (c.row, c.cell)).ok()?;
        self.cells.get(i)
    }
    /// The cell at a point, or the closest one
    pub fn cell_at(&self, p: Pos2) -> Option<&CellBox> {
        let far = |c: &CellBox| {
            let d = c.area.distance_to_pos(p);
            // (rows first: next to a short row the cursor stays in it)
            let dy = (c.area.min.y - p.y).max(p.y - c.area.max.y).max(0.0);
            (dy, d)
        };
        self.cells.iter().min_by(|a, b| far(a).partial_cmp(&far(b)).unwrap_or(std::cmp::Ordering::Equal))
    }
    pub fn heads(&self) -> usize {
        self.rows.iter().take_while(|r| r.rules.heading).count()
    }
}

struct Kept<K, V> {
    /// (kept, so that nothing else gets its address)
    of: Rc<K>,
    key: u64,
    value: V,
    turn: u64,
}

/// A row by itself: what is in its cells
struct RowInside {
    cells: Vec<(CellLook, Rc<Stack>)>,
    paras: usize,
}

/// What is laid out already
#[derive(Default)]
pub struct Boxes {
    blocks: HashMap<*const Block, Vec<Kept<Block, BlockBox>>>,
    rows: HashMap<*const Row, Vec<Kept<Row, Rc<RowInside>>>>,
    turn: u64,
    /// How much was laid out since somebody looked
    pub work: usize,
}

impl Boxes {
    pub fn next_turn(&mut self) {
        self.turn += 1;
        if self.turn % 50 == 0 {
            let old = self.turn - 50;
            self.blocks.retain(|_, l| {
                l.retain(|k| k.turn >= old && Rc::strong_count(&k.of) > 1);
                !l.is_empty()
            });
            self.rows.retain(|_, l| {
                l.retain(|k| k.turn >= old && Rc::strong_count(&k.of) > 1);
                !l.is_empty()
            });
        }
    }
}


fn hash(v: &impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

/// How many paragraphs are in a block, for the numbers of lists
fn count(block: &Block) -> usize {
    match block {
        Block::Para(_) => 1,
        Block::Table(t) => t.rows.iter().map(|r| count_row(r)).sum(),
        Block::Control { blocks, .. } => blocks.iter().map(|b| count(b)).sum(),
        Block::Raw { .. } => 0,
    }
}
fn count_row(r: &Row) -> usize {
    r.cells.iter().flat_map(|c| &c.blocks).map(|b| count(b)).sum()
}

/// What a table around a text says about it, and a number for that
type Around<'a> = Option<(&'a Props, u64)>;

/// Lays out blocks, with everything they depend on
pub struct Setter<'a> {
    pub engine: &'a mut TextEngine,
    pub boxes: &'a mut Boxes,
    pub styles: &'a Styles,
    pub numbers: &'a [Option<Rc<Numbered>>],
    pub notes: &'a NoteNumbers,
    /// The number of this page and of all, in headers and footers
    pub page: Option<(&'a str, &'a str)>,
    /// The number of the note this is the text of
    pub note: Option<&'a str>,
    /// How far apart the lines of the grid are
    pub grid: f32,
    /// For paper: without what is only there on the screen
    pub printed: bool,
}

impl Setter<'_> {
    fn context(&self, width: f32, around: Around) -> u64 {
        hash(&(width.to_bits(), self.page, self.note, self.grid.to_bits(), self.printed, around.map(|a| a.1)))
    }

    /// Lays out a block. `next` is the number of the next paragraph in the whole text.
    pub fn block(&mut self, block: &Rc<Block>, next: &mut usize, width: f32, around: Around, joined: (bool, bool)) -> BlockBox {
        let first = *next;
        *next += count(block);
        match &**block {
            Block::Raw { attrs } if attrs.get("kind").is_some_and(|k| k == "marker") => return BlockBox::Nothing,
            Block::Control { blocks, .. } => {
                let mut n = first;
                return BlockBox::Stack(Rc::new(self.stack(blocks, &mut n, width, around, false)));
            }
            _ => {}
        }
        // the marks of lists in it, and the numbers of notes
        let mut own = DefaultHasher::new();
        for n in self.numbers.get(first..*next).into_iter().flatten().flatten() {
            n.text.hash(&mut own);
        }
        if let Block::Para(p) = &**block {
            for a in p.content.atoms.iter().filter(|a| a.kind == "raw" && a.text("kind") == "note") {
                self.notes.get(a.text("instr")).hash(&mut own);
            }
        } else if !self.notes.is_empty() {
            hash_notes(block, self.notes, &mut own);
        }
        let key = hash(&(self.context(width, around), own.finish(), joined));
        let turn = self.boxes.turn;
        if let Some(k) = self.boxes.blocks.get_mut(&Rc::as_ptr(block)).and_then(|l| l.iter_mut().find(|k| k.key == key)) {
            k.turn = turn;
            return k.value.clone();
        }
        let value = match &**block {
            Block::Para(p) => BlockBox::Para(Rc::new(self.para(p, first, width, around, joined))),
            Block::Table(t) => BlockBox::Table(Rc::new(self.table(t, first, width))),
            Block::Raw { attrs } => BlockBox::Label(Rc::new(self.label(attrs, width))),
            Block::Control { .. } => BlockBox::Nothing,
        };
        self.boxes.work += 1;
        let list = self.boxes.blocks.entry(Rc::as_ptr(block)).or_default();
        // (of a header there is one for every page that is seen)
        if list.len() > 12 {
            list.remove(0);
        }
        list.push(Kept { of: block.clone(), key, value: value.clone(), turn });
        value
    }

    fn para(&mut self, p: &Para, number: usize, width: f32, around: Around, joined: (bool, bool)) -> ParaBox {
        let dress = WordDress { styles: self.styles, around: around.map(|a| a.0), notes: Some(self.notes), page: self.page, note: self.note, printed: self.printed };
        let mark = self.numbers.get(number).and_then(|n| n.as_deref());
        let look = para_look(&dress, p, mark, self.grid);
        let lines = Rc::new(Lines::new(self.engine, p, &look.set, width, &dress));
        let text_y = if joined.0 { 0.0 } else { look.frame.room(0) };
        let below = if joined.1 { 0.0 } else { look.frame.room(2) };
        let mut notes = Vec::new();
        if !p.content.atoms.is_empty() {
            let places = p.text().match_indices(OBJECT).map(|(i, _)| i);
            for (at, a) in places.zip(&p.content.atoms) {
                let instr = a.text("instr");
                if a.kind == "raw" && a.text("kind") == "note" && instr != "self" {
                    let l = &lines.lines[lines.line_at(at, false)];
                    notes.push((text_y + l.top + l.height / 2.0, instr.to_string()));
                }
            }
        }
        ParaBox { text_y, height: text_y + lines.height + below, look, lines, width, joined, notes }
    }

    fn label(&mut self, attrs: &Attrs, width: f32) -> LabelBox {
        let text = attrs.get("label").and_then(Value::as_str).unwrap_or("");
        let p = Para { attrs: Attrs::new(), content: Content::plain(if text.is_empty() { " " } else { text }, &no_marks()) };
        let lines = Rc::new(Lines::new(self.engine, &p, &Setting::default(), width, &Plain));
        LabelBox { height: lines.height, lines, width }
    }

    /// Blocks below each other, as in a cell or a header
    pub fn stack(&mut self, blocks: &Blocks, next: &mut usize, width: f32, around: Around, in_cell: bool) -> Stack {
        let first = *next;
        let mut made: Vec<BlockBox> = blocks.iter().map(|b| self.block(b, next, width, around, (false, false))).collect();
        self.join(blocks, &mut made, first, width, around);
        let mut parts = Vec::with_capacity(made.len());
        let mut y = 0.0;
        let mut above: Option<Rc<ParaBox>> = None;
        let last = made.len().saturating_sub(1);
        for (i, b) in made.into_iter().enumerate() {
            match &b {
                BlockBox::Para(p) => {
                    // the empty line Word needs after a table that ends a cell takes no room
                    let empty = in_cell && i == last && i > 0 && blocks[i].para().is_some_and(|p| p.content.is_empty()) && matches!(*blocks[i - 1], Block::Table(_));
                    if empty {
                        parts.push((y, b));
                        above = None;
                        continue;
                    }
                    y += match &above {
                        Some(a) => space_between(&a.look, &p.look, self.styles.add_spaces),
                        None => p.look.before,
                    };
                    above = Some(p.clone());
                }
                BlockBox::Nothing => {}
                _ => y += above.take().map_or(0.0, |a| a.look.after),
            }
            let h = b.height();
            parts.push((y, b));
            y += h;
        }
        y += above.map_or(0.0, |a| a.look.after);
        Stack { parts, height: y }
    }

    /// Paragraphs with the same lines around them are in one frame.
    pub fn join(&mut self, blocks: &Blocks, made: &mut [BlockBox], first: usize, width: f32, around: Around) {
        let framed = |b: &BlockBox| matches!(b, BlockBox::Para(p) if p.look.frame.lines.iter().any(|l| l.is_some_and(|l| l.is_some())));
        if !made.iter().any(framed) {
            return;
        }
        let same = |a: &BlockBox, b: &BlockBox| match (a, b) {
            (BlockBox::Para(x), BlockBox::Para(y)) => framed(a) && x.look.frame.lines == y.look.frame.lines && x.look.set.left == y.look.set.left && x.look.set.right == y.look.set.right,
            _ => false,
        };
        let joins: Vec<bool> = made.windows(2).map(|w| same(&w[0], &w[1])).collect();
        let mut n = first;
        for (i, b) in blocks.iter().enumerate() {
            let joined = (i > 0 && joins[i - 1], joins.get(i) == Some(&true));
            if joined.0 || joined.1 {
                made[i] = self.block(b, &mut n, width, around, joined);
            } else {
                n += count(b);
            }
        }
    }

    // ------------------------------------------------------------ tables

    fn row(&mut self, t: &Table, r: usize, first: usize, look: &TableLook, columns: &[f32]) -> Rc<RowInside> {
        let row = &t.rows[r];
        let rows = t.rows.len();
        // what it depends on: where it is in the table, its columns, the marks of its lists
        let mut h = DefaultHasher::new();
        (r == 0, r + 1 == rows, r % 2, self.context(0.0, None)).hash(&mut h);
        for x in columns {
            x.to_bits().hash(&mut h);
        }
        t.attrs.get("view").map(|v| Value::to_string(v)).hash(&mut h);
        let paras = count_row(row);
        for n in self.numbers.get(first..first + paras).into_iter().flatten().flatten() {
            n.text.hash(&mut h);
        }
        if !self.notes.is_empty() {
            for b in row.cells.iter().flat_map(|c| &c.blocks) {
                hash_notes(b, self.notes, &mut h);
            }
        }
        let key = h.finish();
        let turn = self.boxes.turn;
        if let Some(k) = self.boxes.rows.get_mut(&Rc::as_ptr(row)).and_then(|l| l.iter_mut().find(|k| k.key == key)) {
            k.turn = turn;
            return k.value.clone();
        }
        let mut next = first;
        let mut cells = Vec::with_capacity(row.cells.len());
        let mut at = 0;
        let grid = self.grid;
        if !self.styles.grid_in_tables {
            self.grid = 0.0;
        }
        for (c, cell) in row.cells.iter().enumerate() {
            let look = look.cell(t, r, c, rows);
            let end = |i: usize| columns.get(i).or(columns.last()).copied().unwrap_or(0.0);
            let wide = end(at + cell.columns()) - end(at);
            at += cell.columns();
            let inside = (wide - look.pad[1] - look.pad[3]).max(4.0);
            let around = hash(&format!("{:?}", look.props));
            let stack = if cell.is_continued() {
                next += cell.blocks.iter().map(|b| count(b)).sum::<usize>();
                Stack { parts: Vec::new(), height: 0.0 }
            } else {
                self.stack(&cell.blocks, &mut next, inside, Some((&look.props, around)), true)
            };
            cells.push((look, Rc::new(stack)));
        }
        self.grid = grid;
        let value = Rc::new(RowInside { cells, paras });
        self.boxes.work += 1;
        let list = self.boxes.rows.entry(Rc::as_ptr(row)).or_default();
        if list.len() > 6 {
            list.remove(0);
        }
        list.push(Kept { of: row.clone(), key, value: value.clone(), turn });
        value
    }

    /// Where the columns of a table are, from its left edge
    fn columns(&mut self, t: &Table, look: &TableLook, first: usize, width: f32) -> Vec<f32> {
        let n = t.columns().max(1);
        let mut wide: Vec<f32> = t.grid().into_iter().take(n).map(|w| w as f32 / 20.0).collect();
        if wide.len() < n || wide.iter().sum::<f32>() <= 0.0 {
            // the file does not say: from the cells, or all the same
            wide = vec![0.0; n];
            for row in &t.rows {
                let mut at = 0;
                for c in &row.cells {
                    let w = c.attrs.get("w").and_then(Value::as_f64).unwrap_or(0.0) as f32 / 20.0;
                    if c.columns() == 1 && at < n {
                        wide[at] = wide[at].max(w);
                    }
                    at += c.columns();
                }
            }
            let known: f32 = wide.iter().sum();
            let open = wide.iter().filter(|w| **w <= 0.0).count();
            if open > 0 {
                let each = ((width - known) / open as f32).max(width / n as f32 / 4.0);
                wide.iter_mut().filter(|w| **w <= 0.0).for_each(|w| *w = each);
            }
        }
        if let Some(share) = look.share {
            let k = width * share / wide.iter().sum::<f32>().max(1.0);
            wide.iter_mut().for_each(|w| *w *= k);
        }
        let edges = |wide: &[f32]| -> Vec<f32> { std::iter::once(0.0).chain(wide.iter().scan(0.0, |x, w| { *x += w; Some(*x) })).collect() };
        if look.fixed {
            return edges(&wide);
        }
        // a column makes room for its longest word, and the others give it
        let mut least = vec![0.0f32; n];
        let columns = edges(&wide);
        let mut next = first;
        for r in 0..t.rows.len() {
            let row = self.row(t, r, next, look, &columns);
            next += row.paras;
            let mut at = 0;
            for (c, (cell, stack)) in t.rows[r].cells.iter().zip(&row.cells) {
                if c.columns() == 1 && at < n {
                    let need = stack.least_width() + cell.pad[1] + cell.pad[3];
                    least[at] = least[at].max(need);
                }
                at += c.columns();
            }
        }
        if wide.iter().zip(&least).all(|(w, l)| w + 0.1 >= *l) {
            return columns;
        }
        let total = wide.iter().sum::<f32>().max(least.iter().sum::<f32>().min(width));
        let (need, free): (f32, f32) = wide.iter().zip(&least).fold((0.0, 0.0), |(a, b), (w, l)| if l > w { (a + l - w, b) } else { (a, b + w - l) });
        let more = total - wide.iter().sum::<f32>();
        // what is missing comes from those that have more than they need
        let give = ((need - more) / free.max(0.001)).clamp(0.0, 1.0);
        let grow = ((free * give + more) / need.max(0.001)).clamp(0.0, 1.0);
        for (w, l) in wide.iter_mut().zip(&least) {
            *w = if *l > *w { *w + (l - *w) * grow } else { *w - (*w - l) * give };
        }
        edges(&wide)
    }

    fn table(&mut self, t: &Table, first: usize, width: f32) -> TableBox {
        let look = TableLook::new(self.styles, t);
        let columns = self.columns(t, &look, first, width);
        let total = columns.last().copied().unwrap_or(0.0);
        let left = match look.align {
            Align::Center => (width - total) / 2.0,
            Align::Right => width - total,
            _ => look.ind,
        };
        let mut next = first;
        let inside: Vec<Rc<RowInside>> = (0..t.rows.len())
            .map(|r| {
                let row = self.row(t, r, next, &look, &columns);
                next += row.paras;
                row
            })
            .collect();
        // the first column of every cell
        let starts: Vec<Vec<usize>> = t.rows.iter().map(|r| r.cells.iter().scan(0, |at, c| { let a = *at; *at += c.columns(); Some(a) }).collect()).collect();
        // over how many rows a cell goes
        let down = |r: usize, c: usize| {
            let at = starts[r][c];
            1 + (r + 1..t.rows.len()).take_while(|k| starts[*k].iter().position(|s| *s == at).is_some_and(|i| t.rows[*k].cells[i].is_continued())).count()
        };
        let grid = edge_grid(t, &inside, &starts, columns.len() - 1);
        let thick = |r: usize, slot: usize| grid.across[r][slot].map_or(0.0, |e| e.width);

        let rules: Vec<RowRules> = t.rows.iter().map(|r| RowRules::of(r)).collect();
        let mut heights: Vec<f32> = rules.iter().map(|r| r.least).collect();
        for tall in [false, true] {
            for (r, row) in inside.iter().enumerate() {
                for (c, (l, stack)) in row.cells.iter().enumerate() {
                    let cell = &t.rows[r].cells[c];
                    if cell.is_continued() || cell.is_gap() && t.rows[r].cells.len() > 1 {
                        continue;
                    }
                    let n = down(r, c);
                    if (n > 1) != tall {
                        continue;
                    }
                    let last = r + n - 1;
                    let lines = (thick(r, starts[r][c]) + thick(last + 1, starts[r][c])) / 2.0;
                    let need = stack.height + l.pad[0] + l.pad[2] + lines;
                    let have: f32 = heights[r..=last].iter().sum();
                    if need > have && !rules[last].exactly {
                        heights[last] += need - have;
                    }
                }
            }
        }
        let ys: Vec<f32> = std::iter::once(0.0).chain(heights.iter().scan(0.0, |y, h| { *y += h; Some(*y) })).collect();
        let mut cells = Vec::new();
        let mut notes = Vec::new();
        for (r, row) in inside.iter().enumerate() {
            for (c, (l, stack)) in row.cells.iter().enumerate() {
                let cell = &t.rows[r].cells[c];
                if cell.is_continued() {
                    continue;
                }
                let last = r + down(r, c) - 1;
                let (a, b) = (starts[r][c], (starts[r][c] + cell.columns()).min(columns.len() - 1));
                let area = Rect::from_min_max(pos2(left + columns[a], ys[r]), pos2(left + columns[b], ys[last + 1]));
                let above = l.pad[0] + thick(r, a) / 2.0;
                let free = area.height() - above - l.pad[2] - thick(last + 1, a) / 2.0 - stack.height;
                let shift = match l.stands {
                    1 => free / 2.0,
                    2 => free,
                    _ => 0.0,
                };
                let text = pos2(area.min.x + l.pad[3], area.min.y + above + shift.max(0.0));
                notes.extend(stack.notes().into_iter().map(|(y, k)| (y + text.y, k)));
                cells.push(CellBox { row: r, cell: c, area, text, stack: stack.clone(), fill: l.fill, gap: cell.is_gap(), cut: free < -0.5 });
            }
        }
        notes.sort_by(|a, b| a.0.total_cmp(&b.0));
        let edges = grid.lines(&columns, &ys, left);
        let rows = rules.into_iter().enumerate().map(|(r, rules)| RowBox { y: ys[r], height: heights[r], rules }).collect();
        TableBox { rows, cells, edges, height: ys.last().copied().unwrap_or(0.0), lined: look.lined, notes, columns: columns.iter().map(|x| x + left).collect() }
    }

}

impl Stack {
    fn least_width(&self) -> f32 {
        let wide = |b: &BlockBox| match b {
            BlockBox::Para(p) => p.lines.least_width() + p.look.set.left.max(0.0) + p.look.set.right.max(0.0),
            BlockBox::Table(t) => t.columns.last().copied().unwrap_or(0.0),
            BlockBox::Stack(s) => s.least_width(),
            _ => 0.0,
        };
        self.parts.iter().map(|(_, b)| wide(b)).fold(0.0, f32::max)
    }
}

fn hash_notes(block: &Block, notes: &NoteNumbers, h: &mut DefaultHasher) {
    match block {
        Block::Para(p) => p.content.atoms.iter().filter(|a| a.kind == "raw" && a.text("kind") == "note").for_each(|a| notes.get(a.text("instr")).hash(h)),
        Block::Table(t) => t.rows.iter().flat_map(|r| &r.cells).flat_map(|c| &c.blocks).for_each(|b| hash_notes(b, notes, h)),
        Block::Control { blocks, .. } => blocks.iter().for_each(|b| hash_notes(b, notes, h)),
        Block::Raw { .. } => {}
    }
}

/// The lines of a table on the grid of its rows and columns
struct EdgeGrid {
    /// Above row `r` (and below the last one), for each column
    across: Vec<Vec<Option<Edge>>>,
    /// In row `r`, before column `c` (and after the last one)
    down: Vec<Vec<Option<Edge>>>,
}

fn edge_grid(t: &Table, inside: &[Rc<RowInside>], starts: &[Vec<usize>], columns: usize) -> EdgeGrid {
    let rows = t.rows.len();
    // the cell at every place of the grid
    let cell_at = |r: usize, slot: usize| starts[r].iter().rposition(|s| *s <= slot).filter(|c| slot < starts[r][*c] + t.rows[r].cells[*c].columns());
    let mut across = vec![vec![None; columns]; rows + 1];
    let mut down = vec![vec![None; columns + 1]; rows];
    let side = |r: usize, c: Option<usize>, s: usize| c.map_or((None, false), |c| (inside[r].cells[c].0.lines[s], inside[r].cells[c].0.own[s]));
    for r in 0..=rows {
        for slot in 0..columns {
            let above = (r > 0).then(|| cell_at(r - 1, slot)).flatten();
            let below = (r < rows).then(|| cell_at(r, slot)).flatten();
            // none within a cell that goes over several rows
            if r < rows && below.is_some_and(|c| t.rows[r].cells[c].is_continued()) {
                continue;
            }
            let a = if r > 0 { side(r - 1, above, 2) } else { (None, false) };
            let b = if r < rows { side(r, below, 0) } else { (None, false) };
            across[r][slot] = stronger(a, b);
        }
    }
    for r in 0..rows {
        for slot in 0..=columns {
            let before = slot.checked_sub(1).and_then(|s| cell_at(r, s));
            let after = (slot < columns).then(|| cell_at(r, slot)).flatten();
            if before.is_some() && before == after {
                continue;
            }
            down[r][slot] = stronger(side(r, before, 1), side(r, after, 3));
        }
    }
    EdgeGrid { across, down }
}

impl EdgeGrid {
    /// Pieces of the same line that follow each other become one.
    fn lines(&self, columns: &[f32], ys: &[f32], left: f32) -> Vec<(Pos2, Pos2, Edge)> {
        let mut out: Vec<(Pos2, Pos2, Edge)> = Vec::new();
        for (r, row) in self.across.iter().enumerate() {
            let mut open: Option<(f32, f32, Edge)> = None;
            for (slot, e) in row.iter().enumerate() {
                let (a, b) = (left + columns[slot], left + columns[slot + 1]);
                match (&mut open, e) {
                    (Some(o), Some(e)) if o.2 == *e => o.1 = b,
                    (o, e) => {
                        if let Some((x, y, e)) = o.take() {
                            out.push((pos2(x, ys[r]), pos2(y, ys[r]), e));
                        }
                        *o = e.map(|e| (a, b, e));
                    }
                }
            }
            if let Some((x, y, e)) = open {
                out.push((pos2(x, ys[r]), pos2(y, ys[r]), e));
            }
        }
        for slot in 0..columns.len() {
            let x = left + columns[slot];
            let mut open: Option<(f32, f32, Edge)> = None;
            for (r, row) in self.down.iter().enumerate() {
                match (&mut open, &row[slot]) {
                    (Some(o), Some(e)) if o.2 == *e => o.1 = ys[r + 1],
                    (o, e) => {
                        if let Some((a, b, e)) = o.take() {
                            out.push((pos2(x, a), pos2(x, b), e));
                        }
                        *o = e.map(|e| (ys[r], ys[r + 1], e));
                    }
                }
            }
            if let Some((a, b, e)) = open {
                out.push((pos2(x, a), pos2(x, b), e));
            }
        }
        out
    }
}

/// For labels
struct Plain;
impl crate::rich::lines::Dress for Plain {
    fn look(&self, _: &Para, _: &Marks) -> Look {
        Look { color: Ink::rgb(0x5a6672), font: FALLBACK.into(), east: FALLBACK.into(), ..Look::new("", 10.5) }
    }
    fn atom(&self, _: &Para, _: &Atom, _: &Marks) -> crate::rich::lines::Shown {
        crate::rich::lines::Shown::Nothing
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn styles() -> Styles {
        Styles::parse(&json!({"tab": 720, "compat": 15, "styles": {"defaults": {"pt": 10, "ascii": "Liberation Sans"}, "default": "", "tables": {"TableGrid": {"lines": {"top": "1pt solid #000000", "bottom": "1pt solid #000000", "left": "1pt solid #000000", "right": "1pt solid #000000", "insideH": "1pt solid #000000", "insideV": "1pt solid #000000"}}}}}))
    }
    fn p(text: &str) -> Value {
        json!({"type": "paragraph", "attrs": {}, "content": [{"type": "text", "text": text}]})
    }
    fn cell(attrs: Value, text: &str) -> Value {
        json!({"type": "table_cell", "attrs": attrs, "content": [p(text)]})
    }
    fn table(grid: Value, rows: Vec<Vec<Value>>) -> Doc {
        let rows: Vec<Value> = rows.into_iter().map(|r| json!({"type": "table_row", "attrs": {}, "content": r})).collect();
        Doc::from_json(&json!({"content": [{"type": "table", "attrs": {"grid": grid}, "content": rows}]}))
    }
    fn lay(doc: &Doc, width: f32) -> BlockBox {
        let styles = styles();
        let numbers = numbered(doc, &styles);
        let (mut engine, mut boxes) = (TextEngine::default(), Boxes::default());
        let mut s = Setter { engine: &mut engine, boxes: &mut boxes, styles: &styles, numbers: &numbers, notes: &NoteNumbers::new(), page: None, note: None, grid: 0.0, printed: false };
        let mut n = 0;
        s.block(&doc.blocks[0], &mut n, width, None, (false, false))
    }

    #[test]
    fn tables_have_cells_and_lines() {
        let doc = table(json!([1000, 2000]), vec![vec![cell(json!({}), "a"), cell(json!({}), "b")], vec![cell(json!({"colspan": 2}), "both")]]);
        let BlockBox::Table(t) = lay(&doc, 300.0) else { panic!() };
        assert_eq!((t.rows.len(), t.cells.len(), t.columns.clone()), (2, 3, vec![0.0, 50.0, 150.0]));
        // three lines across; down one on each side and one between the cells of the first row
        assert_eq!(t.edges.len(), 6);
        let row = t.rows[0].height;
        assert!(row > 12.0 && row < 14.0 && (t.height - 2.0 * row).abs() < 0.01, "{row}");
        let block = BlockBox::Table(t);
        let mut path = vec![0];
        assert_eq!(block.hit(pos2(140.0, row * 0.5), &mut path), Some((1, false)));
        assert_eq!(path, [0, 0, 1, 0]);
        let (at, _) = block.find(&[1, 0, 0]).unwrap();
        assert!((at.x - 5.4).abs() < 0.01 && at.y > row);
    }

    #[test]
    fn cells_over_several_rows() {
        let long = "a long text that needs quite a few lines in a narrow column of a table";
        let doc = table(json!([1000, 1000]), vec![vec![cell(json!({"vmerge": "restart"}), long), cell(json!({}), "1")], vec![cell(json!({"vmerge": "continue"}), ""), cell(json!({}), "2")], vec![cell(json!({}), "x"), cell(json!({}), "3")]]);
        let BlockBox::Table(t) = lay(&doc, 300.0) else { panic!() };
        let (a, one) = (t.cell(0, 0).unwrap(), t.rows[0].height);
        assert!(t.cell(1, 0).is_none() && t.cells.len() == 5);
        assert!((a.area.height() - one - t.rows[1].height).abs() < 0.01 && t.rows[1].height > 3.0 * one);
        // no line within it
        let middle = t.rows[1].y;
        assert!(t.edges.iter().any(|(a, b, _)| a.y == middle && b.y == middle && a.x == 50.0));
        assert!(!t.edges.iter().any(|(a, b, _)| a.y == middle && b.y == middle && a.x == 0.0));
    }

    #[test]
    fn a_long_word_gets_its_room() {
        let doc = table(json!([600, 3000]), vec![vec![cell(json!({}), "Donaudampfschifffahrt"), cell(json!({}), "b")]]);
        let BlockBox::Table(t) = lay(&doc, 400.0) else { panic!() };
        assert!(t.columns[1] > 90.0 && (t.columns[2] - 180.0).abs() < 0.1, "{:?}", t.columns);
        assert_eq!(t.cell(0, 0).unwrap().stack.parts.len(), 1);
        assert!(t.rows[0].height < 14.0);
    }

    #[test]
    fn only_what_changes_is_laid_out_again() {
        let styles = styles();
        let rows = (0..30).map(|i| vec![cell(json!({}), &format!("{i}")), cell(json!({}), "x")]).collect();
        let mut doc = table(json!([1000, 1000]), rows);
        let (mut engine, mut boxes) = (TextEngine::default(), Boxes::default());
        let mut go = |doc: &Doc| {
            let numbers = numbered(doc, &styles);
            let mut s = Setter { engine: &mut engine, boxes: &mut boxes, styles: &styles, numbers: &numbers, notes: &NoteNumbers::new(), page: None, note: None, grid: 0.0, printed: false };
            s.boxes.work = 0;
            s.block(&doc.blocks[0], &mut 0, 300.0, None, (false, false));
            s.boxes.work
        };
        assert!(go(&doc) > 60);
        assert_eq!(go(&doc), 0);
        let before = doc.clone();
        doc.para_mut(&[0, 3, 1, 0]).unwrap().content.append(Content::plain("y", &no_marks()));
        // the paragraph, its row, the table
        assert_eq!(go(&doc), 3);
        assert_eq!(go(&before), 0);
    }
}
