//! Where the cells are on the screen, and how they are painted.

use crate::app::Cx;
use crate::canvas::{Canvas, Ink};
use crate::text::{Laid, Lines, Look, TextEngine, font_stack};
use egui::{Pos2, Rect, pos2, vec2};
use ironcalc_base::cf_types::{CfDataBar, ExtendedStyle, Icon};
use ironcalc_base::types::{BorderItem, BorderStyle, Color, HorizontalAlignment, MergedCell, Style, VerticalAlignment};
use ironcalc_base::{CellsBlock, UserModel};
use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

pub const LAST_ROW: i32 = 1_048_576;
pub const LAST_COLUMN: i32 = 16_384;

/// Pixels between the edge of a cell and its text
const PAD: f32 = 2.5;

/// Sizes of rows and columns in a sheet, at 100%
#[derive(Clone, Debug, Default)]
pub struct Sizes {
    pub default_width: f32,
    pub default_height: f32,
    /// Rows without a height of their own that are higher than others, because of what
    /// is in them
    pub high: Rc<HashMap<i32, f32>>,
}

impl Sizes {
    /// The engine's size of a column as Excel shows it, in pixels
    pub fn width(&self, engine: f64) -> f32 {
        if engine == ironcalc_base::DEFAULT_COLUMN_WIDTH {
            return self.default_width;
        }
        (engine / ironcalc_base::COLUMN_WIDTH_FACTOR * 7.0 + 0.5).floor() as f32
    }
    pub fn height(&self, engine: f64) -> f32 {
        if engine == ironcalc_base::DEFAULT_ROW_HEIGHT {
            return self.default_height;
        }
        (engine / ironcalc_base::ROW_HEIGHT_FACTOR * 4.0 / 3.0).round() as f32
    }
    /// And back. (What the engine takes for "no size of its own" is avoided.)
    pub fn engine_width(&self, pixels: f32) -> f64 {
        let w = f64::from(pixels) / 7.0 * ironcalc_base::COLUMN_WIDTH_FACTOR;
        if w == ironcalc_base::DEFAULT_COLUMN_WIDTH { w + 0.001 } else { w }
    }
    pub fn engine_height(&self, pixels: f32) -> f64 {
        let h = f64::from(pixels) * 0.75 * ironcalc_base::ROW_HEIGHT_FACTOR;
        if h == ironcalc_base::DEFAULT_ROW_HEIGHT { h + 0.001 } else { h }
    }
}

/// How far a sheet is scrolled: the first row and column after the frozen ones, and
/// how much of them is out of sight
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Scroll {
    pub row: i32,
    pub dy: f32,
    pub column: i32,
    pub dx: f32,
}

impl Default for Scroll {
    fn default() -> Self {
        Scroll { row: 1, dy: 0.0, column: 1, dx: 0.0 }
    }
}

/// A row or a column that is seen
#[derive(Clone, Copy, Debug)]
pub struct Line {
    pub index: i32,
    pub at: f32,
    pub size: f32,
}

/// What is seen of a sheet, in points of the screen
#[derive(Clone, Debug)]
pub struct View {
    pub sheet: u32,
    pub zoom: f32,
    /// All of it, with the names of rows and columns
    pub area: Rect,
    /// The cells
    pub cells: Rect,
    pub rows: Vec<Line>,
    pub columns: Vec<Line>,
    pub frozen_rows: i32,
    pub frozen_columns: i32,
    /// Where the part that scrolls begins
    pub split: Pos2,
}

pub fn row_height(m: &UserModel, sizes: &Sizes, sheet: u32, row: i32) -> f32 {
    let own = m.get_row_height(sheet, row).unwrap_or(0.0);
    if own == ironcalc_base::DEFAULT_ROW_HEIGHT {
        if let Some(high) = sizes.high.get(&row) {
            return *high;
        }
    }
    sizes.height(own)
}

pub fn column_width(m: &UserModel, sizes: &Sizes, sheet: u32, column: i32) -> f32 {
    sizes.width(m.get_column_width(sheet, column).unwrap_or(0.0))
}

impl View {
    pub fn new(m: &UserModel, sizes: &Sizes, sheet: u32, area: Rect, zoom: f32, scroll: &mut Scroll) -> View {
        let frozen_rows = m.get_frozen_rows_count(sheet).unwrap_or(0);
        let frozen_columns = m.get_frozen_columns_count(sheet).unwrap_or(0);
        if scroll.row <= frozen_rows {
            (scroll.row, scroll.dy) = (frozen_rows + 1, 0.0);
        }
        if scroll.column <= frozen_columns {
            (scroll.column, scroll.dx) = (frozen_columns + 1, 0.0);
        }
        let k = zoom.clamp(0.8, 1.3);
        let digits = (scroll.row + 60).ilog10().max(2) + 1;
        let head = vec2((digits as f32 * 7.5 + 13.0) * k, 21.0 * k).round();
        let cells = Rect::from_min_max(area.min + head, area.max.max(area.min + head));
        let run = |start: f32, end: f32, frozen: i32, first: i32, offset: f32, last: i32, size: &dyn Fn(i32) -> f32| {
            let mut lines = Vec::new();
            let mut at = start;
            for index in 1..=frozen {
                let s = size(index) * zoom;
                if s > 0.0 && at < end {
                    lines.push(Line { index, at, size: s });
                }
                at += s;
            }
            let split = at;
            at -= offset * zoom;
            let mut index = first;
            while at < end && index <= last {
                let s = size(index) * zoom;
                if s > 0.0 {
                    lines.push(Line { index, at, size: s });
                    at += s;
                }
                index += 1;
            }
            (lines, split.min(end))
        };
        let (rows, y) = run(cells.min.y, cells.max.y, frozen_rows, scroll.row, scroll.dy, LAST_ROW, &|r| row_height(m, sizes, sheet, r));
        let (columns, x) = run(cells.min.x, cells.max.x, frozen_columns, scroll.column, scroll.dx, LAST_COLUMN, &|c| column_width(m, sizes, sheet, c));
        View { sheet, zoom, area, cells, rows, columns, frozen_rows, frozen_columns, split: pos2(x, y) }
    }

    pub fn row_at(&self, y: f32) -> Option<&Line> {
        find(&self.rows, y, self.frozen_rows, self.split.y)
    }
    pub fn column_at(&self, x: f32) -> Option<&Line> {
        find(&self.columns, x, self.frozen_columns, self.split.x)
    }
    /// The cell at a place; outside of the cells, the closest one
    pub fn cell_at(&self, p: Pos2) -> (i32, i32) {
        fn near(lines: &[Line], v: f32) -> Option<&Line> {
            if lines.last().is_some_and(|l| v >= l.at) { lines.last() } else { lines.first() }
        }
        let row = self.row_at(p.y).or_else(|| near(&self.rows, p.y)).map_or(1, |l| l.index);
        let column = self.column_at(p.x).or_else(|| near(&self.columns, p.x)).map_or(1, |l| l.index);
        (row, column)
    }

    /// Where some rows are, and whether any of them is seen. What is out of sight is
    /// guessed from its size.
    fn span(lines: &[Line], first: i32, last: i32, size: &dyn Fn(i32) -> f32) -> Option<(f32, f32)> {
        let from = lines.iter().find(|l| (first..=last).contains(&l.index))?;
        let to = lines.iter().rev().find(|l| (first..=last).contains(&l.index))?;
        let before: f32 = (first.max(from.index - 400)..from.index).map(size).sum();
        let after: f32 = (to.index + 1..=last.min(to.index + 400)).map(size).sum();
        Some((from.at - before, to.at + to.size + after))
    }

    /// The box around some cells, in the four parts of the window it can be in: each
    /// with the part of the window it belongs to
    pub fn boxes(&self, m: &UserModel, sizes: &Sizes, range: [i32; 4]) -> Vec<(Rect, Rect)> {
        let [r1, c1, r2, c2] = range;
        let mut found = Vec::new();
        for pane in self.panes() {
            let rows: Vec<Line> = self.rows.iter().copied().filter(|l| (l.index <= self.frozen_rows) == pane.top).collect();
            let columns: Vec<Line> = self.columns.iter().copied().filter(|l| (l.index <= self.frozen_columns) == pane.left).collect();
            let y = Self::span(&rows, r1, r2, &|r| row_height(m, sizes, self.sheet, r) * self.zoom);
            let x = Self::span(&columns, c1, c2, &|c| column_width(m, sizes, self.sheet, c) * self.zoom);
            if let (Some((x0, x1)), Some((y0, y1))) = (x, y) {
                found.push((Rect::from_min_max(pos2(x0, y0), pos2(x1, y1)), pane.clip));
            }
        }
        found
    }

    pub fn panes(&self) -> impl Iterator<Item = Pane> + '_ {
        [(true, true), (true, false), (false, true), (false, false)].into_iter().filter_map(|(top, left)| {
            let (y0, y1) = if top { (self.cells.min.y, self.split.y) } else { (self.split.y, self.cells.max.y) };
            let (x0, x1) = if left { (self.cells.min.x, self.split.x) } else { (self.split.x, self.cells.max.x) };
            let clip = Rect::from_min_max(pos2(x0, y0), pos2(x1, y1));
            (clip.width() > 0.0 && clip.height() > 0.0).then_some(Pane { top, left, clip })
        })
    }
}

fn find(lines: &[Line], v: f32, frozen: i32, split: f32) -> Option<&Line> {
    lines.iter().find(|l| v >= l.at && v < l.at + l.size && ((l.index <= frozen) == (v < split)))
}

/// One of the parts of a window with frozen rows or columns
pub struct Pane {
    pub top: bool,
    pub left: bool,
    pub clip: Rect,
}

// ---------------------------------------------------------------- texts

/// Texts that are ready to be painted; most of them are the same in the next picture.
#[derive(Default)]
pub struct Texts {
    known: HashMap<u64, (Rc<Laid>, u32)>,
    now: u32,
}

impl Texts {
    pub fn next_picture(&mut self) {
        self.now += 1;
        if self.known.len() > 4000 {
            let now = self.now;
            self.known.retain(|_, (_, used)| *used + 2 >= now);
        }
    }
    pub fn get(&mut self, engine: &mut TextEngine, text: &str, look: &Look, lines: Lines) -> Rc<Laid> {
        let mut h = std::hash::DefaultHasher::new();
        (text, &look.font, look.size.to_bits(), look.bold, look.italic, look.underline, look.strike, look.color, lines.width.map(f32::to_bits), lines.align as u8).hash(&mut h);
        let now = self.now;
        let known = self.known.entry(h.finish()).or_insert_with(|| (Rc::new(engine.lay(text, &[(text.len(), look.clone())], &[], lines)), now));
        known.1 = now;
        known.0.clone()
    }
}

pub fn ink(m: &UserModel, color: &Color) -> Option<Ink> {
    match color {
        Color::None => None,
        c => Ink::parse(&m.resolve_color(c)),
    }
}

pub fn cell_look(m: &UserModel, style: &Style, zoom: f32) -> Look {
    let f = &style.font;
    Look {
        bold: f.b,
        italic: f.i,
        underline: f.u,
        strike: f.strike,
        ..Look::new(&font_stack(&f.name), f.sz as f32 * 4.0 / 3.0 * zoom, ink(m, &f.color).unwrap_or(Ink::BLACK))
    }
}

/// What one cell shows
#[derive(Clone)]
struct Shown {
    text: Rc<Laid>,
    /// The cell, or the merged cells
    cell: Rect,
    /// Where the text can be seen: over empty neighbours, too
    room: Rect,
    at: Pos2,
}

/// The numbers the engine gives the kinds of values
pub const NUMBER: i32 = 1;
pub const TEXT: i32 = 2;

/// How the text of a cell is aligned, if it does not say so itself
pub fn side_of(style: &Style, kind: i32) -> parley::Alignment {
    match style.alignment.as_ref().map(|a| &a.horizontal) {
        Some(HorizontalAlignment::Left | HorizontalAlignment::Fill) => parley::Alignment::Left,
        Some(HorizontalAlignment::Right) => parley::Alignment::Right,
        Some(HorizontalAlignment::Center | HorizontalAlignment::CenterContinuous | HorizontalAlignment::Distributed) => parley::Alignment::Center,
        Some(HorizontalAlignment::Justify) => parley::Alignment::Justify,
        _ => match kind {
            NUMBER => parley::Alignment::Right,
            TEXT => parley::Alignment::Left,
            _ => parley::Alignment::Center,
        },
    }
}

/// A number that has to be shorter: with fewer decimals if it has no format of its own,
/// otherwise a row of `#`, since part of a number would look like another number
pub fn shorter_number(text: &str, general: bool, fits: &mut dyn FnMut(&str) -> bool) -> String {
    // (zeros at the end of the decimals say nothing)
    let plain = |s: &str| {
        let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.') } else { s };
        if s == "-0" { "0".to_string() } else { s.to_string() }
    };
    if let (true, Ok(value)) = (general, text.parse::<f64>()) {
        if let Some(point) = text.find('.').filter(|_| !text.contains('E')) {
            for decimals in (0..text.len() - point - 1).rev() {
                let s = plain(&format!("{value:.decimals$}"));
                if fits(&s) {
                    return s;
                }
            }
        }
        for decimals in (0..6).rev() {
            let s = format!("{value:.decimals$E}");
            let (digits, power) = s.split_once('E').unwrap_or((&s, "0"));
            // 1E5 is written 1E+05
            let (sign, power) = power.strip_prefix('-').map_or(('+', power), |p| ('-', p));
            let s = format!("{}E{sign}{power:0>2}", plain(digits));
            if fits(&s) {
                return s;
            }
        }
    }
    let mut marks = String::from("#");
    while marks.len() < 200 {
        marks.push('#');
        if !fits(&marks) {
            marks.pop();
            break;
        }
    }
    marks
}

/// Goes down the rows of a sheet with the merged cells that reach into each of them. (There
/// can be tens of thousands: too many to look through for every cell.)
pub struct MergedRows<'a> {
    list: Vec<&'a MergedCell>,
    next: usize,
    here: Vec<&'a MergedCell>,
}

impl<'a> MergedRows<'a> {
    pub fn new(merged: &'a [MergedCell]) -> Self {
        let mut list: Vec<_> = merged.iter().collect();
        list.sort_by_key(|x| x.row);
        MergedRows { list, next: 0, here: Vec::new() }
    }
    /// The one a cell belongs to. The rows have to be asked for from top to bottom.
    pub fn at(&mut self, row: i32, column: i32) -> Option<&'a MergedCell> {
        while let Some(x) = self.list.get(self.next).filter(|x| x.row <= row) {
            self.here.push(x);
            self.next += 1;
        }
        self.here.retain(|x| row < x.row + x.height);
        self.here.iter().find(|x| (x.column..x.column + x.width).contains(&column)).copied()
    }
}

/// How high rows without a height of their own have to be. They are looked at when they
/// come near.
#[derive(Default)]
pub struct Heights {
    version: u64,
    /// The number the file gives the sheet
    sheet: u32,
    known: HashSet<i32>,
    /// The last row and column with something in them
    used: (i32, i32),
    high: Rc<HashMap<i32, f32>>,
}

impl Heights {
    pub fn high(&self, version: u64, sheet: u32) -> Rc<HashMap<i32, f32>> {
        if (self.version, self.sheet) == (version, sheet) { self.high.clone() } else { Rc::default() }
    }

    /// Were these rows looked at already?
    pub fn knows(&self, version: u64, sheet: u32, rows: (i32, i32)) -> bool {
        (self.version, self.sheet) == (version, sheet) && (rows.0..=rows.1.min(self.used.0)).all(|r| self.known.contains(&r))
    }

    /// Looks at those of these rows that are new.
    #[allow(clippy::too_many_arguments)]
    pub fn look(&mut self, m: &UserModel, version: u64, sheet: u32, id: u32, used: (i32, i32), sizes: &Sizes, merged: &[MergedCell], rows: (i32, i32), texts: &mut Texts, engine: &mut TextEngine) {
        if (self.version, self.sheet) != (version, id) {
            *self = Heights { version, sheet: id, used, ..Heights::default() };
        }
        let (last_row, last_column) = self.used;
        let new = |r: &i32| !self.known.contains(r);
        let (Some(first), Some(last)) = ((rows.0..=rows.1.min(last_row)).find(new), (rows.0..=rows.1.min(last_row)).rev().find(new)) else { return };
        self.known.extend(first..=last);
        // only texts on several lines or in a large font need more room
        let line = |s: &Style| s.font.sz as f32 * 4.0 / 3.0 * 1.2;
        let wraps = |s: &Style| s.alignment.as_ref().is_some_and(|a| a.wrap_text);
        let Ok(worksheet) = m.get_model().workbook.worksheet(sheet) else { return };
        let mut merged = MergedRows::new(merged);
        let mut needy: HashMap<i32, Option<Style>> = HashMap::new();
        for row in worksheet.sheet_data.rows_between(first, last) {
            for (column, cell) in worksheet.sheet_data.cells_in_row_between(row, 1, last_column.clamp(1, 200)) {
                let style = needy.entry(cell.get_style()).or_insert_with(|| m.get_cell_style(sheet, row, column).ok().filter(|s| wraps(s) || line(s) > sizes.default_height));
                let Some(style) = style else { continue };
                if m.get_row_height(sheet, row).unwrap_or(0.0) != ironcalc_base::DEFAULT_ROW_HEIGHT {
                    break;
                }
                let text = m.get_formatted_cell_value(sheet, row, column).unwrap_or_default();
                if text.is_empty() || merged.at(row, column).is_some() {
                    continue;
                }
                let width = column_width(m, sizes, sheet, column) - 2.0 * PAD;
                let lines = Lines { width: wraps(style).then_some(width.max(4.0)), ..Lines::default() };
                let laid = texts.get(engine, &text, &cell_look(m, style, 1.0), lines);
                let height = (laid.size().y + 1.0).ceil().min(546.0);
                if height > sizes.default_height.max(self.high.get(&row).copied().unwrap_or(0.0)) {
                    Rc::make_mut(&mut self.high).insert(row, height);
                }
            }
        }
    }
}

/// The cells that are seen, as the engine gives them; asked for again only if
/// something has changed
#[derive(Default)]
pub struct Blocks {
    known: HashMap<(u32, i32, i32, i32, i32), Rc<CellsBlock>>,
    version: u64,
}

impl Blocks {
    pub fn get(&mut self, m: &UserModel, version: u64, sheet: u32, rows: (i32, i32), columns: (i32, i32)) -> Option<Rc<CellsBlock>> {
        if self.version != version || self.known.len() > 200 {
            self.known.clear();
            self.version = version;
        }
        let key = (sheet, rows.0, columns.0, rows.1 - rows.0 + 1, columns.1 - columns.0 + 1);
        if let Some(b) = self.known.get(&key) {
            return Some(b.clone());
        }
        let block = Rc::new(m.get_cells_block(sheet, rows.0, columns.0, key.4, key.3).ok()?);
        self.known.insert(key, block.clone());
        Some(block)
    }
}

/// Everything needed to paint cells
pub struct Painter<'a> {
    pub m: &'a UserModel<'static>,
    pub sizes: &'a Sizes,
    pub merged: &'a [MergedCell],
    pub texts: &'a mut Texts,
    pub blocks: &'a mut Blocks,
    pub version: u64,
    pub grid_lines: bool,
    /// The cell that is being typed in: its text is not painted
    pub without: Option<(i32, i32)>,
}

const GRID: Ink = Ink::rgb(0xd8dee4);

impl Painter<'_> {
    pub fn paint(&mut self, view: &View, cx: &mut Cx) {
        for pane in view.panes() {
            let rows: Vec<Line> = view.rows.iter().copied().filter(|l| (l.index <= view.frozen_rows) == pane.top).collect();
            let columns: Vec<Line> = view.columns.iter().copied().filter(|l| (l.index <= view.frozen_columns) == pane.left).collect();
            cx.canvas.clip(pane.clip, |canvas| {
                canvas.fill(pane.clip, Ink::WHITE);
                self.cells(view, &rows, &columns, pane.clip, canvas, cx.text);
            });
        }
        // where the frozen part ends
        let line = Ink::rgb(0x8f9aa5);
        if view.frozen_rows > 0 {
            cx.canvas.line(pos2(view.cells.min.x, view.split.y), pos2(view.cells.max.x, view.split.y), 1.0, line);
        }
        if view.frozen_columns > 0 {
            cx.canvas.line(pos2(view.split.x, view.cells.min.y), pos2(view.split.x, view.cells.max.y), 1.0, line);
        }
    }

    /// Paints these rows and columns, wherever they are.
    pub fn cells(&mut self, view: &View, rows: &[Line], columns: &[Line], clip: Rect, canvas: &mut Canvas, engine: &mut TextEngine) {
        let (Some(first_column), Some(last_column)) = (columns.first(), columns.last()) else { return };
        let (Some(first_row), Some(last_row)) = (rows.first(), rows.last()) else { return };
        let zoom = view.zoom;
        let mut place = HashMap::new();
        for (i, c) in columns.iter().enumerate() {
            place.insert(c.index, i);
        }
        // merged cells that are seen
        let (sheet, sizes, m) = (view.sheet, self.sizes, self.m);
        let mut merges: Vec<(MergedCell, Rect)> = Vec::new();
        let mut merge_of: HashMap<(i32, i32), usize> = HashMap::new();
        for x in self.merged {
            let (r2, c2) = (x.row + x.height - 1, x.column + x.width - 1);
            if x.row > last_row.index || r2 < first_row.index || x.column > last_column.index || c2 < first_column.index {
                continue;
            }
            let y = View::span(rows, x.row, r2, &|r| row_height(m, sizes, sheet, r) * zoom);
            let w = View::span(columns, x.column, c2, &|c| column_width(m, sizes, sheet, c) * zoom);
            let (Some((y0, y1)), Some((x0, x1))) = (y, w) else { continue };
            for r in rows.iter().filter(|l| (x.row..=r2).contains(&l.index)) {
                for c in columns.iter().filter(|l| (x.column..=c2).contains(&l.index)) {
                    merge_of.insert((r.index, c.index), merges.len());
                }
            }
            merges.push((x.clone(), Rect::from_min_max(pos2(x0, y0), pos2(x1, y1))));
        }

        // Rows that follow each other are fetched in one go; hidden ones (a filter can
        // hide thousands) are left out.
        let mut runs: Vec<&[Line]> = Vec::new();
        let mut from = 0;
        for i in 1..=rows.len() {
            if i == rows.len() || rows[i].index != rows[i - 1].index + 1 {
                runs.push(&rows[from..i]);
                from = i;
            }
        }
        // (a text can come from cells left and right of what is seen)
        let mut blocks = Vec::new();
        for run in runs {
            let span = (first_column.index, last_column.index);
            if let Some(b) = self.blocks.get(self.m, self.version, sheet, (run[0].index, run[run.len() - 1].index), span) {
                blocks.push((run, b));
            }
        }

        // colours behind cells
        let mut filled: HashSet<(i32, i32)> = HashSet::new();
        for (run, block) in &blocks {
            for f in &block.fills {
                let Some(color) = Ink::parse(&f.color) else { continue };
                let line = &run[(f.row - block.row) as usize];
                let seen: Vec<&Line> = (f.column..f.column + f.width).filter_map(|c| place.get(&c).map(|i| &columns[*i])).collect();
                let (Some(a), Some(b)) = (seen.first(), seen.last()) else { continue };
                canvas.fill(Rect::from_min_max(pos2(a.at, line.at), pos2(b.at + b.size, line.at + line.size)), color);
                filled.extend((f.column..f.column + f.width).map(|c| (f.row, c)));
            }
        }
        for (x, r) in &merges {
            let style = self.m.get_extended_cell_style(sheet, x.row, x.column).ok();
            let color = style.and_then(|s| ink(self.m, &s.style.fill.color));
            canvas.fill(*r, color.unwrap_or(Ink::WHITE));
            for row in x.row..x.row + x.height.min(500) {
                for column in x.column..x.column + x.width.min(200) {
                    if color.is_some() { filled.insert((row, column)) } else { filled.remove(&(row, column)) };
                }
            }
        }

        // what the cells say
        let mut shown = Vec::new();
        let mut covered: HashSet<(i32, i32)> = HashSet::new(); // edges with text over them: right of a cell
        let mut done: HashSet<usize> = HashSet::new();
        for (run, block) in &blocks {
            let full: HashSet<(i32, i32)> = block.texts.iter().map(|t| (t.row, t.column)).collect();
            let style = |row: i32, column: i32| {
                let i = (row - block.row) * block.width + column - block.column;
                block.style_indices.get(i as usize).map(|s| &block.styles[*s as usize])
            };
            for t in &block.texts {
                if self.without == Some((t.row, t.column)) || merge_of.contains_key(&(t.row, t.column)) {
                    continue;
                }
                let (Some(c), line) = (place.get(&t.column), &run[(t.row - block.row) as usize]) else { continue };
                let Some(style) = style(t.row, t.column) else { continue };
                let cell = Rect::from_min_size(pos2(columns[*c].at, line.at), vec2(columns[*c].size, line.size));
                let free = |column: i32| !full.contains(&(t.row, column)) && !merge_of.contains_key(&(t.row, column));
                shown.extend(self.text(engine, view, style, &t.text, t.color.as_deref(), t.cell_type, cell, Some((*c, columns, &free, &mut covered, t.row))));
            }
            // texts that reach in from the left and the right
            for line in *run {
                let beyond = [
                    self.m.get_last_non_empty_in_row_before_column(sheet, line.index, first_column.index).ok().flatten(),
                    self.m.get_first_non_empty_in_row_after_column(sheet, line.index, last_column.index).ok().flatten(),
                ];
                for (i, column) in beyond.into_iter().enumerate() {
                    let Some(column) = column else { continue };
                    let near = if i == 0 { first_column.index - column } else { column - last_column.index };
                    if near > 60 || column <= view.frozen_columns && first_column.index > view.frozen_columns {
                        continue;
                    }
                    let kind = self.m.get_cell_type(sheet, line.index, column).map_or(TEXT, |t| t as i32);
                    if kind == NUMBER || self.merged.iter().any(|x| x.row <= line.index && line.index < x.row + x.height && x.column <= column && column < x.column + x.width) {
                        continue;
                    }
                    let (Ok(value), Ok(style)) = (self.m.get_formatted_cell(sheet, line.index, column), self.m.get_extended_cell_style(sheet, line.index, column)) else { continue };
                    if value.text.is_empty() || style.style.alignment.as_ref().is_some_and(|a| a.wrap_text) {
                        continue;
                    }
                    let width = column_width(self.m, self.sizes, sheet, column) * zoom;
                    let gap: f32 = if i == 0 { (column + 1..first_column.index).map(|c| column_width(self.m, self.sizes, sheet, c) * zoom).sum() } else { (last_column.index + 1..column).map(|c| column_width(self.m, self.sizes, sheet, c) * zoom).sum() };
                    let x = if i == 0 { first_column.at - gap - width } else { last_column.at + last_column.size + gap };
                    let cell = Rect::from_min_size(pos2(x, line.at), vec2(width, line.size));
                    let free = |c: i32| !full.contains(&(line.index, c)) && !merge_of.contains_key(&(line.index, c));
                    let at = if i == 0 { usize::MAX } else { columns.len() };
                    shown.extend(self.text(engine, view, &style, &value.text, value.color.as_deref(), kind, cell, Some((at, columns, &free, &mut covered, line.index))));
                }
            }
        }
        for (key, i) in &merge_of {
            if !done.insert(*i) {
                continue;
            }
            let (x, cell) = &merges[*i];
            if self.without == Some((x.row, x.column)) || !place.contains_key(&key.1) {
                continue;
            }
            let (Ok(value), Ok(style)) = (self.m.get_formatted_cell(sheet, x.row, x.column), self.m.get_extended_cell_style(sheet, x.row, x.column)) else { continue };
            let kind = self.m.get_cell_type(sheet, x.row, x.column).map_or(TEXT, |t| t as i32);
            if !value.text.is_empty() {
                shown.extend(self.text(engine, view, &style, &value.text, value.color.as_deref(), kind, *cell, None));
            }
        }

        if self.grid_lines {
            self.lines(rows, columns, &merge_of, &filled, &covered, canvas);
        }
        // pictures of conditional formats
        for (run, block) in &blocks {
            for (i, s) in block.style_indices.iter().enumerate() {
                let style = &block.styles[*s as usize];
                if style.data_bar.is_none() && style.icon.is_none() && style.rating.is_none() {
                    continue;
                }
                let (row, column) = (i as i32 / block.width, block.column + i as i32 % block.width);
                let (Some(c), line) = (place.get(&column), &run[row as usize]) else { continue };
                let cell = Rect::from_min_size(pos2(columns[*c].at, line.at), vec2(columns[*c].size, line.size));
                decorate(canvas, self.m, style, cell, zoom);
            }
        }
        for (run, block) in &blocks {
            self.borders(run, block, columns, &place, &merge_of, zoom, canvas);
        }
        for s in shown {
            let inside = s.room.expand(0.5).contains_rect(Rect::from_min_size(s.at, s.text.size()));
            if inside || s.room.contains_rect(clip) {
                s.text.draw(canvas, s.at);
            } else {
                canvas.clip(s.room.intersect(s.cell.union(s.room)), |canvas| s.text.draw(canvas, s.at));
            }
        }
    }

    /// Works out how a text stands in its cell, and how far it reaches over others.
    #[allow(clippy::type_complexity, clippy::too_many_arguments)]
    fn text(
        &mut self,
        engine: &mut TextEngine,
        view: &View,
        style: &ExtendedStyle,
        text: &str,
        color: Option<&str>,
        kind: i32,
        cell: Rect,
        around: Option<(usize, &[Line], &dyn Fn(i32) -> bool, &mut HashSet<(i32, i32)>, i32)>,
    ) -> Option<Shown> {
        let hidden = style.icon.as_ref().is_some_and(|i| !i.show_value) || style.data_bar.as_ref().is_some_and(|i| !i.show_value) || style.rating.as_ref().is_some_and(|i| !i.show_value);
        if hidden {
            return None;
        }
        let zoom = view.zoom;
        let mut look = cell_look(self.m, &style.style, zoom);
        if let Some(c) = color.and_then(Ink::parse) {
            look.color = c;
        }
        let alignment = style.style.alignment.as_ref();
        let wrap = alignment.is_some_and(|a| a.wrap_text || matches!(a.horizontal, HorizontalAlignment::Justify | HorizontalAlignment::Distributed));
        let side = side_of(&style.style, kind);
        let mut cell = cell;
        let mark = if style.icon.is_some() { 1.0 } else { style.rating.as_ref().map_or(0.0, |r| r.count as f32) };
        cell.min.x += mark * style.style.font.sz as f32 * 1.6 * zoom;
        let pad = PAD * zoom;
        let width = cell.width() - 2.0 * pad;
        let lines = Lines { width: wrap.then_some(width.max(1.0)), align: if wrap { side } else { parley::Alignment::Start }, ..Lines::default() };
        let line;
        let mut words = text;
        if !wrap && words.contains(['\n', '\r']) {
            line = words.replace(['\n', '\r'], "");
            words = &line;
        }
        let mut laid = self.texts.get(engine, words, &look, lines);
        if kind == NUMBER && !wrap && laid.layout.full_width() > cell.width() - 1.0 {
            let texts = &mut *self.texts;
            let short = shorter_number(words, style.style.num_fmt.eq_ignore_ascii_case("general"), &mut |s| texts.get(engine, s, &look, lines).layout.full_width() <= cell.width() - 1.0);
            laid = self.texts.get(engine, &short, &look, lines);
        }
        let size = laid.size();
        let y = match alignment.map(|a| &a.vertical) {
            Some(VerticalAlignment::Top | VerticalAlignment::Justify) => cell.min.y,
            Some(VerticalAlignment::Center | VerticalAlignment::Distributed) => cell.center().y - size.y / 2.0,
            _ => cell.max.y - size.y,
        };
        // text that is higher than its cell starts at the top
        let y = if size.y > cell.height() && wrap { cell.min.y } else { y };
        let x = if wrap {
            cell.min.x + pad
        } else {
            match side {
                parley::Alignment::Right => cell.max.x - pad - size.x,
                parley::Alignment::Center => cell.center().x - size.x / 2.0,
                _ => cell.min.x + pad,
            }
        };
        let mut room = cell;
        if let (Some((place, columns, free, covered, row)), false, true) = (around, wrap, kind != NUMBER) {
            // to the right
            let mut i = if place == usize::MAX { 0 } else { place + 1 };
            let mut reached = place;
            while x + size.x > room.max.x && i < columns.len() && free(columns[i].index) {
                if reached != usize::MAX {
                    covered.insert((row, columns[reached].index));
                }
                room.max.x = columns[i].at + columns[i].size;
                reached = i;
                i += 1;
            }
            // to the left
            let mut i = if place == usize::MAX { 0 } else { place };
            while x < room.min.x && i > 0 && free(columns[i - 1].index) {
                covered.insert((row, columns[i - 1].index));
                room.min.x = columns[i - 1].at;
                i -= 1;
            }
        }
        Some(Shown { text: laid, cell, room, at: pos2(x, y) })
    }

    fn lines(&self, rows: &[Line], columns: &[Line], merge_of: &HashMap<(i32, i32), usize>, filled: &HashSet<(i32, i32)>, covered: &HashSet<(i32, i32)>, canvas: &mut Canvas) {
        let hidden = |a: (i32, i32), b: (i32, i32)| {
            let same = merge_of.get(&a).is_some_and(|x| merge_of.get(&b) == Some(x));
            same || filled.contains(&a) || filled.contains(&b)
        };
        let wide = if canvas.is_paper() { 0.5 } else { 1.0 };
        // each line in as few pieces as possible
        for (i, c) in columns.iter().enumerate() {
            let next = columns.get(i + 1).map_or(c.index + 1, |n| n.index);
            let x = c.at + c.size;
            let mut from = None;
            for r in rows {
                if covered.contains(&(r.index, c.index)) || hidden((r.index, c.index), (r.index, next)) {
                    if let Some(y) = from.take() {
                        canvas.line(pos2(x, y), pos2(x, r.at), wide, GRID);
                    }
                } else if from.is_none() {
                    from = Some(r.at);
                }
            }
            if let (Some(y), Some(last)) = (from, rows.last()) {
                canvas.line(pos2(x, y), pos2(x, last.at + last.size), wide, GRID);
            }
        }
        for (i, r) in rows.iter().enumerate() {
            let next = rows.get(i + 1).map_or(r.index + 1, |n| n.index);
            let y = r.at + r.size;
            let mut from = None;
            for c in columns {
                if hidden((r.index, c.index), (next, c.index)) {
                    if let Some(x) = from.take() {
                        canvas.line(pos2(x, y), pos2(c.at, y), wide, GRID);
                    }
                } else if from.is_none() {
                    from = Some(c.at);
                }
            }
            if let (Some(x), Some(last)) = (from, columns.last()) {
                canvas.line(pos2(x, y), pos2(last.at + last.size, y), wide, GRID);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn borders(&self, run: &[Line], block: &CellsBlock, columns: &[Line], place: &HashMap<i32, usize>, merge_of: &HashMap<(i32, i32), usize>, zoom: f32, canvas: &mut Canvas) {
        for (i, s) in block.style_indices.iter().enumerate() {
            let b = &block.styles[*s as usize].style.border;
            if b.left.is_none() && b.right.is_none() && b.top.is_none() && b.bottom.is_none() {
                continue;
            }
            let (row, column) = (i as i32 / block.width, block.column + i as i32 % block.width);
            let (Some(c), line) = (place.get(&column), &run[row as usize]) else { continue };
            let c = &columns[*c];
            let here = merge_of.get(&(line.index, column));
            let inner = |r: i32, c: i32| here.is_some() && merge_of.get(&(r, c)) == here;
            let (x0, y0, x1, y1) = (c.at, line.at, c.at + c.size, line.at + line.size);
            for (item, a, b, r, k) in [
                (&b.left, pos2(x0, y0), pos2(x0, y1), line.index, column - 1),
                (&b.right, pos2(x1, y0), pos2(x1, y1), line.index, column + 1),
                (&b.top, pos2(x0, y0), pos2(x1, y0), line.index - 1, column),
                (&b.bottom, pos2(x0, y1), pos2(x1, y1), line.index + 1, column),
            ] {
                if let Some(item) = item {
                    if !inner(r, k) {
                        border(canvas, item, ink(self.m, &item.color).unwrap_or(Ink::BLACK), a, b, zoom);
                    }
                }
            }
        }
    }
}

pub fn border(canvas: &mut Canvas, item: &BorderItem, color: Ink, a: Pos2, b: Pos2, zoom: f32) {
    let one = if canvas.is_paper() { f64::from(zoom) * 0.9 } else { (f64::from(zoom) * canvas.scale).round().max(1.0) };
    let upright = a.x == b.x;
    let (width, dashes): (f64, &[f32]) = match item.style {
        BorderStyle::Thin => (one, &[]),
        BorderStyle::Medium => (2.0 * one, &[]),
        BorderStyle::Thick => (3.0 * one, &[]),
        BorderStyle::Double => {
            let d = one as f32 / canvas.scale as f32;
            let by = if upright { vec2(d, 0.0) } else { vec2(0.0, d) };
            canvas.line(a - by, b - by, one, color);
            canvas.line(a + by, b + by, one, color);
            return;
        }
        BorderStyle::Dotted => (one, &[1.0, 2.0]),
        BorderStyle::SlantDashDot => (one, &[4.0, 2.0, 1.0, 2.0]),
        BorderStyle::MediumDashed => (2.0 * one, &[4.0, 2.0]),
        BorderStyle::MediumDashDot => (2.0 * one, &[4.0, 2.0, 1.0, 2.0]),
        BorderStyle::MediumDashDotDot => (2.0 * one, &[4.0, 2.0, 1.0, 2.0, 1.0, 2.0]),
    };
    if dashes.is_empty() {
        // (the ends of thick lines meet)
        let over = if width > one { (width / 2.0 / canvas.scale) as f32 } else { 0.0 };
        let by = if upright { vec2(0.0, over) } else { vec2(over, 0.0) };
        canvas.line(a - by, b + by, width, color);
        return;
    }
    let length = if upright { b.y - a.y } else { b.x - a.x };
    let mut at = 0.0;
    for (i, d) in dashes.iter().cycle().enumerate() {
        let d = d * zoom;
        if at >= length {
            break;
        }
        if i % 2 == 0 {
            let end = (at + d).min(length);
            let step = |v: f32| if upright { vec2(0.0, v) } else { vec2(v, 0.0) };
            canvas.line(a + step(at), a + step(end), width, color);
        }
        at += d;
    }
}

/// Bars and icons that a conditional format puts into a cell
fn decorate(canvas: &mut Canvas, m: &UserModel, style: &ExtendedStyle, cell: Rect, zoom: f32) {
    if let Some(bar) = &style.data_bar {
        data_bar(canvas, m, bar, cell);
    }
    let size = style.style.font.sz as f32 * 1.35 * zoom;
    let mut one = |icon: &Icon, color: &Color, i: usize| {
        let x = cell.min.x + 3.0 * zoom + i as f32 * size * 1.15;
        let place = Rect::from_min_size(pos2(x, cell.center().y - size / 2.0), vec2(size, size));
        draw_icon(canvas, icon, ink(m, color).unwrap_or(Ink::rgb(0x5a6672)), place);
    };
    if let Some(i) = &style.icon {
        one(&i.icon, &i.color, 0);
    }
    if let Some(r) = &style.rating {
        for i in 0..r.count as usize {
            one(&r.icon, &r.color, i);
        }
    }
}

fn data_bar(canvas: &mut Canvas, m: &UserModel, bar: &CfDataBar, cell: Rect) {
    let room = cell.shrink(2.0);
    let [value, axis] = [bar.value, bar.axis_position].map(|v| v.clamp(0.0, 1.0) as f32);
    let color = ink(m, if value >= axis { &bar.positive_color } else { &bar.negative_color }).unwrap_or(Ink::rgb(0x638ec6));
    let (a, b) = (value.min(axis), value.max(axis));
    let place = Rect::from_min_max(pos2(room.min.x + room.width() * a, room.min.y), pos2(room.min.x + room.width() * b, room.max.y));
    if place.width() < 0.5 {
        return;
    }
    if bar.is_gradient {
        use vello_cpu::kurbo::Shape;
        use vello_cpu::peniko::{Gradient, color::AlphaColor};
        let to = |c: Ink| AlphaColor::from_rgba8(c.0[0], c.0[1], c.0[2], 255);
        let light = Ink([0, 1, 2, 3].map(|i| if i == 3 { 255 } else { 255 - (255 - color.0[i]) / 6 }));
        let (from, end) = if value >= axis { (place.min.x, place.max.x) } else { (place.max.x, place.min.x) };
        let gradient = Gradient::new_linear((f64::from(from), 0.0), (f64::from(end), 0.0)).with_stops([to(color), to(light)]);
        canvas.fill_path_with(&crate::canvas::rect(place).to_path(0.1), gradient);
    } else {
        canvas.fill(place, color.alpha(170));
    }
}

fn draw_icon(canvas: &mut Canvas, icon: &Icon, color: Ink, place: Rect) {
    use vello_cpu::kurbo::{Affine, BezPath, Cap, Join, Stroke};
    // on a field of 24 by 24
    let (path, fill) = match icon {
        Icon::ArrowUp => ("M12 20V4M5 11l7-7 7 7", false),
        Icon::ArrowDown => ("M12 4v16M5 13l7 7 7-7", false),
        Icon::ArrowRight => ("M4 12h16M13 5l7 7-7 7", false),
        Icon::ArrowAngleUp => ("M6 18L18 6M8 6h10v10", false),
        Icon::ArrowAngleDown => ("M6 6l12 12M8 18h10V8", false),
        Icon::Circle => ("M2 12a10 10 0 1 0 20 0a10 10 0 1 0-20 0z", true),
        Icon::TriangleUp | Icon::TriangleUpFilled => ("M12 4L22 20H2z", true),
        Icon::TriangleDown | Icon::TriangleDownFilled => ("M12 20L2 4h20z", true),
        Icon::FlatRectangle => ("M2 9h20v6H2z", true),
        Icon::Rhombus => ("M12 2l10 10-10 10L2 12z", true),
        Icon::Flag => ("M5 22V3h14l-3 5 3 5H7v9z", true),
        Icon::Check => ("M4 13l5 5L20 6", false),
        Icon::Cross => ("M5 5l14 14M19 5L5 19", false),
        Icon::Exclamation => ("M12 3v11M12 19v1", false),
        Icon::Star => ("M12 2l3.1 6.3 6.900 1-5 4.900 1.200 6.900-6.200-3.300-6.200 3.300 1.200-6.900-5-4.900 6.900-1z", true),
        Icon::Heart => ("M12 21C5 15 2 12 2 8a5 5 0 0 1 10-2 5 5 0 0 1 10 2c0 4-3 7-10 13z", true),
        Icon::ThumbsUp => ("M2 10h4v11H2zM8 21V10l5-8c2 0 3 1.500 2.500 3.500L14.500 9H20c1.500 0 2.300 1.200 2 2.500l-2 8c-.300 1-1 1.500-2 1.500z", true),
        Icon::ThumbsDown => ("M2 3h4v11H2zM8 3v11l5 8c2 0 3-1.500 2.500-3.500L14.500 15H20c1.500 0 2.300-1.200 2-2.500l-2-8C19.700 3.500 19 3 18 3z", true),
    };
    let path = BezPath::from_svg(path).unwrap_or_default();
    let k = f64::from(place.width()) / 24.0;
    let to = Affine::new([k, 0.0, 0.0, k, f64::from(place.min.x), f64::from(place.min.y)]);
    canvas.transformed(to, |canvas| {
        if fill {
            canvas.fill_path(&path, color);
        } else {
            canvas.stroke_path(&path, Stroke::new(3.0).with_caps(Cap::Round).with_join(Join::Round), color);
        }
    });
}

pub fn column_name(mut column: i32) -> String {
    let mut name = String::new();
    while column > 0 {
        let c = (column - 1) % 26;
        name.insert(0, (b'A' + c as u8) as char);
        column = (column - 1) / 26;
    }
    name
}

/// `B7` as row and column
pub fn parse_cell(text: &str) -> Option<(i32, i32)> {
    let text = text.trim().replace('$', "").to_uppercase();
    let split = text.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = text.split_at(split);
    if letters.is_empty() || letters.len() > 3 || !letters.bytes().all(|b| b.is_ascii_uppercase()) {
        return None;
    }
    let column = letters.bytes().fold(0, |n, b| n * 26 + i32::from(b - b'A') + 1);
    let row: i32 = digits.parse().ok()?;
    ((1..=LAST_ROW).contains(&row) && column <= LAST_COLUMN).then_some((row, column))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_cells() {
        assert_eq!((column_name(1), column_name(26), column_name(27), column_name(16_384)), ("A".into(), "Z".into(), "AA".into(), "XFD".into()));
        assert_eq!(parse_cell("$XFD$1048576"), Some((LAST_ROW, LAST_COLUMN)));
        assert_eq!((parse_cell("b7"), parse_cell("7"), parse_cell("XFE1"), parse_cell("A0")), (Some((7, 2)), None, None, None));
    }

    #[test]
    fn numbers_that_do_not_fit() {
        let to = |n: usize| move |s: &str| s.len() <= n;
        assert_eq!(shorter_number("3.14159265", true, &mut to(4)), "3.14");
        assert_eq!(shorter_number("123456789", true, &mut to(7)), "1.2E+08");
        assert_eq!(shorter_number("13800138000", true, &mut to(9)), "1.38E+10");
        assert_eq!(shorter_number("0.000012", true, &mut to(7)), "0.00001");
        assert_eq!(shorter_number("1.2345678E-15", true, &mut to(8)), "1.23E-15");
        assert_eq!(shorter_number("2.99999", true, &mut to(6)), "3");
        assert_eq!(shorter_number("-0.0001", true, &mut to(3)), "0");
        assert_eq!(shorter_number("2026-12-28", false, &mut to(4)), "####");
        assert_eq!(shorter_number("12345.6", true, &mut to(1)), "#");
    }
}
