//! Excel files: the cells, and everything that can be done with them.

pub mod bars;
pub mod csv;
mod edit;
pub mod file;
pub mod grid;
mod print;
pub mod rules;

use crate::app::{Built, Cx, Document, Tools};
use crate::canvas::Ink;
use crate::host::{Clip, Kind};
use crate::i18n::{fill, t};
use crate::theme::{self, SELECT};
use crate::tools::{Find, FindBar};
use edit::{Editing, Help};
use egui::{CursorIcon, Event, FontId, Key, Modifiers, Pos2, Rect, Sense, Ui, Vec2, pos2, vec2};
use file::Origin;
use grid::{Blocks, LAST_COLUMN, LAST_ROW, Painter, Scroll, Sizes, Texts, View, column_width, row_height};
use ironcalc_base::expressions::types::Area;
use ironcalc_base::types::{MergedCell, Style};
use ironcalc_base::worksheet::NavigationDirection;
use ironcalc_base::{ClipboardData, ContentKind, SearchOptions, Summary, UserModel};
use std::collections::HashMap;

/// Cells that were copied here, with everything they have
struct Copied {
    text: String,
    sheet: u32,
    range: (i32, i32, i32, i32),
    data: ClipboardData,
    cut: bool,
}

enum Drag {
    Cells,
    Columns { from: i32 },
    Rows { from: i32 },
    Column { column: i32, start: f32, size: f32 },
    Row { row: i32, start: f32, size: f32 },
    /// The little square at the corner of the selection: down or right to there
    Fill { area: [i32; 4], to: Option<(bool, i32)> },
    Reference,
}

enum Dialog {
    DeleteSheet(u32),
    /// Merge cells although so many of them lose what is in them
    Merge(usize),
    Link { url: String, label: String, had: bool },
    Format(String),
    Problem(String),
}

enum Todo {
    Paste { values: bool },
}

/// The open menu of a filter
struct FilterMenu {
    column: i32,
    choices: Vec<rules::Choice>,
    search: String,
    /// The rule cannot be shown as a list of texts
    other: bool,
    fresh: bool,
}

/// What the engine finds wrong, in words for people
fn explain(problem: &str) -> String {
    let known = [
        ("a filter hides rows", t().filter_in_the_way),
        ("merged cell", t().merged_in_the_way),
        ("array formula", t().part_of_array),
        ("not enough room", t().no_room),
        ("would delete cells at the end", t().no_room),
        ("Sheet already exists", t().sheet_exists),
        ("Invalid name for a sheet", t().bad_sheet_name),
    ];
    known.iter().find(|(words, _)| problem.contains(words)).map_or(problem, |(_, said)| said).to_string()
}

pub struct Workbook {
    pub m: UserModel<'static>,
    origin: Origin,
    changed: bool,
    version: u64,
    scrolls: HashMap<u32, Scroll>,
    zoom: f32,
    texts: Texts,
    blocks: Blocks,
    heights: grid::Heights,
    /// The part of a sheet that is used: of which version, and of which sheet
    area: std::cell::Cell<(u64, u32, (i32, i32))>,
    view: Option<View>,
    editing: Option<Editing>,
    /// An input method has begun a word, and with it to edit a cell
    composing: bool,
    drag: Option<Drag>,
    /// Where the button was pressed, until the pointer has moved from there
    pressed_at: Option<Pos2>,
    copied: Option<Copied>,
    /// Around what was copied, until something else is done
    marked: Option<(u32, [i32; 4])>,
    to_clipboard: Option<Clip>,
    /// Formats to put on the next cells that are selected; for more than once?
    painter: Option<(Vec<Vec<Style>>, bool)>,
    find: Option<FindBar>,
    found: Vec<(i32, i32)>,
    filter: Option<FilterMenu>,
    dialog: Option<Dialog>,
    todo: Option<Todo>,
    /// The column in which Tab was pressed first: Enter goes back to it
    tab_from: Option<i32>,
    text_color: Ink,
    fill_color: Ink,
    renaming: Option<(u32, String, bool)>,
    stats: Option<((u64, u32, [i32; 4]), Option<Summary>)>,
    /// The cell has to be seen in the next picture
    reveal: bool,
    show_tab: bool,
    /// A link that was clicked
    follow: Option<ironcalc_base::types::Link>,
    /// How it is about to be printed
    printing: Option<print::Setup>,
    /// Sheets of which was said that there is something on them that is not shown
    told: Vec<u32>,
    /// Cells that just got new contents: their columns and rows still have to become large
    /// enough. And how many changes there were before that
    unsettled: (Vec<Area>, usize),
    /// The heights that rows got that way, by the id of the sheet: nobody chose them
    own_heights: HashMap<(u32, i32), f64>,
}

impl Workbook {
    pub fn blank() -> anyhow::Result<Workbook> {
        Ok(Workbook::new(Origin::blank("Workbook")?))
    }
    pub fn open(bytes: Vec<u8>, name: &str) -> anyhow::Result<Workbook> {
        let title = name.rsplit_once('.').map_or(name, |(n, _)| n);
        let ending = crate::host::ending(name);
        // (a recovered CSV is a workbook inside)
        let text = (ending == "csv" || ending == "tsv") && !bytes.starts_with(b"PK");
        Ok(Workbook::new(if text { Origin::csv(&bytes, title)? } else { Origin::open(bytes, title)? }))
    }

    fn new((mut m, origin): (UserModel<'static>, Origin)) -> Workbook {
        m.take_changes();
        let mut book = Workbook {
            m,
            origin,
            changed: false,
            version: 1,
            scrolls: HashMap::new(),
            zoom: 1.0,
            texts: Texts::default(),
            blocks: Blocks::default(),
            heights: grid::Heights::default(),
            area: Default::default(),
            view: None,
            editing: None,
            composing: false,
            drag: None,
            pressed_at: None,
            copied: None,
            marked: None,
            to_clipboard: None,
            painter: None,
            find: None,
            found: Vec::new(),
            filter: None,
            dialog: None,
            todo: None,
            tab_from: None,
            text_color: Ink::rgb(0xc00000),
            fill_color: Ink::rgb(0xffff00),
            renaming: None,
            stats: None,
            reveal: false,
            show_tab: true,
            follow: None,
            printing: None,
            told: Vec::new(),
            unsettled: Default::default(),
            own_heights: HashMap::new(),
        };
        book.look_as_saved();
        book
    }

    /// Every sheet starts where it was when the file was saved.
    fn look_as_saved(&mut self) {
        let active = self.m.get_selected_sheet();
        let sheets = self.m.get_worksheets_properties();
        for page in &self.origin.info.pages {
            let Some(i) = sheets.iter().position(|s| s.sheet_id == page.sheet_id) else { continue };
            if self.m.set_selected_sheet(i as u32).is_err() {
                continue;
            }
            if let Some((row, column)) = page.selected.as_deref().and_then(grid::parse_cell) {
                let _ = self.m.set_selected_cell(row, column);
            }
            if let Some((row, column)) = page.top_left.as_deref().and_then(grid::parse_cell) {
                self.scrolls.insert(page.sheet_id, Scroll { row, column, dx: 0.0, dy: 0.0 });
            }
            if i as u32 == active {
                self.zoom = page.zoom.map_or(1.0, |z| (z as f32 / 100.0).clamp(0.4, 3.0));
            }
        }
        let _ = self.m.set_selected_sheet(active);
    }

    fn sheet(&self) -> u32 {
        self.m.get_selected_sheet()
    }
    fn sheet_id(&self) -> u32 {
        self.m.get_worksheets_properties().get(self.sheet() as usize).map_or(0, |s| s.sheet_id)
    }
    fn sizes(&self) -> Sizes {
        let id = self.sheet_id();
        let page = self.origin.info.pages.iter().find(|p| p.sheet_id == id);
        Sizes {
            default_width: page.and_then(|p| p.default_width).map_or(64.0, |w| (w * 7.0 + 0.5).floor() as f32),
            default_height: page.and_then(|p| p.default_height).map_or(20.0, |h| (h * 4.0 / 3.0).round() as f32),
            high: self.heights.high(self.version, id),
        }
    }
    /// Finds out how high rows are that have no height of their own.
    fn look_at_rows(&mut self, rows: (i32, i32), text: &mut crate::text::TextEngine) {
        let (sheet, id, rows) = (self.sheet(), self.sheet_id(), (rows.0.max(1), rows.1));
        if self.heights.knows(self.version, id, rows) {
            return;
        }
        let (sizes, merged, used) = (self.sizes(), self.merged(), self.used(sheet));
        self.heights.look(&self.m, self.version, sheet, id, used, &sizes, &merged, rows, &mut self.texts, text);
    }
    /// The selected cells: first row and column, last row and column
    fn range(&self) -> [i32; 4] {
        let [r1, c1, r2, c2] = self.m.get_selected_view().range;
        [r1.min(r2), c1.min(c2), r1.max(r2), c1.max(c2)]
    }
    /// What is selected, to be changed. Whole columns and rows are as they are; but one that
    /// only goes on to the last row (or column) ends some way behind what is used, as each
    /// of its cells would have to be kept.
    fn area(&self) -> Area {
        let [r1, c1, mut r2, mut c2] = self.range();
        let (rows, columns) = self.used(self.sheet());
        if c1 > 1 && c2 == LAST_COLUMN && !(r1 == 1 && r2 == LAST_ROW) {
            c2 = (columns.max(c1) + 100).min(LAST_COLUMN);
        }
        if r1 > 1 && r2 == LAST_ROW {
            r2 = (rows.max(r1) + 1000).min(LAST_ROW);
        }
        Area { sheet: self.sheet(), row: r1, column: c1, width: c2 - c1 + 1, height: r2 - r1 + 1 }
    }
    fn merged(&self) -> Vec<MergedCell> {
        self.m.get_merged_cells(self.sheet()).unwrap_or_default()
    }

    /// The last row and column of a sheet with something in them. (Finding that out takes
    /// a while if there is much.)
    fn used(&self, sheet: u32) -> (i32, i32) {
        let (version, of, area) = self.area.get();
        if (version, of) == (self.version, sheet) {
            return area;
        }
        let area = self.m.get_used_area(sheet).unwrap_or((0, 0));
        self.area.set((self.version, sheet, area));
        area
    }

    /// Of whole columns and rows the part that is used: nobody wants a million cells filled.
    fn used_of(&self, [r1, c1, r2, c2]: [i32; 4]) -> [i32; 4] {
        let (rows, columns) = self.used(self.sheet());
        [r1, c1, if r2 == LAST_ROW { rows.max(r1) } else { r2 }, if c2 == LAST_COLUMN { columns.max(c1) } else { c2 }]
    }

    /// Notices what the engine has changed.
    fn poll(&mut self) {
        if self.m.take_changes() {
            self.changed = true;
            self.version += 1;
        }
    }

    /// Does something with the engine; what goes wrong is told.
    fn act(&mut self, act: impl FnOnce(&mut Workbook) -> Result<(), String>) {
        if let Err(problem) = self.finish_editing() {
            self.dialog = Some(Dialog::Problem(fill(t().bad_cell, &[&explain(&problem)])));
            return;
        }
        // (it is undone in one go, whatever it consists of)
        let before = self.m.count_changes();
        if let Err(problem) = act(self) {
            self.dialog = Some(Dialog::Problem(explain(&problem)));
        }
        self.m.join_changes(before);
        self.poll();
    }
    fn restyle(&mut self, path: &str, value: &str) {
        let before = self.m.count_changes();
        self.act(|b| b.m.update_range_style(&b.area(), path, value));
        if path == "num_fmt" || path == "alignment.wrap_text" || (path.starts_with("font.") && path != "font.color") {
            self.settle(self.area(), before);
        }
    }
    /// The rows from `first` to `last` without those that a filter hides
    fn shown_rows(&self, first: i32, last: i32) -> Vec<i32> {
        let hidden = self.m.get_filtered_rows(self.sheet(), first, last).unwrap_or_default();
        (first..=last).filter(|r| hidden.binary_search(r).is_err()).collect()
    }

    // ------------------------------------------------------------ typing

    fn start_editing(&mut self, text: Option<&str>, in_bar: bool) {
        let (sheet, row, column) = self.m.get_selected_cell();
        // cells that show a part of a merged cell belong to its first one
        if let Some(x) = self.merged().iter().find(|x| (x.row..x.row + x.height).contains(&row) && (x.column..x.column + x.width).contains(&column)) {
            if (x.row, x.column) != (row, column) {
                let _ = self.m.set_selected_cell(x.row, x.column);
            }
        }
        let _ = sheet;
        self.marked = None;
        self.reveal = true;
        self.editing = Some(Editing::new(&self.m, text, in_bar));
    }

    /// Puts what is being typed into its cell.
    fn finish_editing(&mut self) -> Result<(), String> {
        let Some(e) = &self.editing else { return Ok(()) };
        let sheet = e.sheet;
        if e.text != e.was {
            let before = self.m.count_changes();
            self.m.set_user_input(e.sheet, e.row, e.column, &e.text)?;
            let area = Area { sheet: e.sheet, row: e.row, column: e.column, width: 1, height: 1 };
            self.settle(area, before);
        }
        self.editing = None;
        if sheet != self.sheet() {
            let _ = self.m.set_selected_sheet(sheet);
        }
        self.poll();
        Ok(())
    }
    /// The same after Enter, Tab or an arrow key, and goes on to the next cell
    fn finish_and(&mut self, go: Key, shift: bool) {
        match self.finish_editing() {
            Ok(()) => self.go(go, shift),
            Err(problem) => self.dialog = Some(Dialog::Problem(fill(t().bad_cell, &[&explain(&problem)]))),
        }
    }

    /// Enter, Tab and arrows, when nothing is typed (any more)
    fn go(&mut self, key: Key, shift: bool) {
        let v = self.m.get_selected_view();
        let several = v.range[0] != v.range[2] || v.range[1] != v.range[3];
        let merged = self.merged().iter().any(|x| [x.row, x.column, x.row + x.height - 1, x.column + x.width - 1] == v.range);
        if several && !merged && matches!(key, Key::Enter | Key::Tab) {
            self.go_within(key, shift);
            return;
        }
        let tab_from = self.tab_from;
        let _ = match (key, shift) {
            (Key::Enter, false) => {
                if let Some(column) = tab_from {
                    let _ = self.m.set_selected_cell(v.row, column);
                }
                self.m.on_arrow_down()
            }
            (Key::Enter, true) | (Key::ArrowUp, _) => self.m.on_arrow_up(),
            (Key::ArrowDown, _) => self.m.on_arrow_down(),
            (Key::Tab, true) | (Key::ArrowLeft, _) => self.m.on_arrow_left(),
            _ => self.m.on_arrow_right(),
        };
        self.tab_from = (key == Key::Tab).then(|| tab_from.unwrap_or(v.column));
        self.reveal = true;
    }

    /// Enter and Tab stay in cells that were selected before, one after the other.
    fn go_within(&mut self, key: Key, shift: bool) {
        let v = self.m.get_selected_view();
        let [r1, c1, r2, c2] = self.range();
        let (rows, columns) = (i64::from(r2 - r1 + 1), i64::from(c2 - c1 + 1));
        let (r, c) = (i64::from(v.row - r1), i64::from(v.column - c1));
        let by = if shift { -1 } else { 1 };
        let (r, c) = if key == Key::Tab {
            let n = (r * columns + c + by).rem_euclid(rows * columns);
            (n / columns, n % columns)
        } else {
            let n = (c * rows + r + by).rem_euclid(rows * columns);
            (n % rows, n / rows)
        };
        let (r, c) = (r1 + r as i32, c1 + c as i32);
        // The engine selects from one cell to another one: from the new cell to the
        // corner opposite of it would lose the others, so the box is set around it.
        if self.m.set_selected_cell(r, c).is_ok() {
            let _ = self.m.set_selected_range(r1, c1, r2, c2);
        }
        self.reveal = true;
    }

    // ------------------------------------------------------------ keys

    fn keys(&mut self, ui: &mut Ui) {
        for event in ui.input(|i| i.events.clone()) {
            if self.editing.is_some() {
                break; // the rest is for the field
            }
            match event {
                Event::Text(text) if !text.is_empty() && !text.chars().any(char::is_control) => self.start_editing(Some(""), false),
                Event::Ime(egui::ImeEvent::Preedit { text, .. }) if !text.is_empty() => {
                    self.start_editing(Some(""), false);
                    self.composing = true;
                }
                Event::Ime(egui::ImeEvent::Commit(text)) if !text.is_empty() => self.start_editing(Some(""), false),
                Event::Copy => self.copy(false),
                Event::Cut => self.copy(true),
                Event::Paste(_) | Event::PasteImage(_) => self.todo = Some(Todo::Paste { values: false }),
                Event::Key { key, pressed: true, modifiers, .. } => self.key(key, modifiers),
                _ => {}
            }
        }
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        let (ctrl, shift, alt) = (modifiers.command, modifiers.shift, modifiers.alt);
        let direction = match key {
            Key::ArrowUp => Some((NavigationDirection::Up, "ArrowUp")),
            Key::ArrowDown => Some((NavigationDirection::Down, "ArrowDown")),
            Key::ArrowLeft => Some((NavigationDirection::Left, "ArrowLeft")),
            Key::ArrowRight => Some((NavigationDirection::Right, "ArrowRight")),
            _ => None,
        };
        if let Some((direction, name)) = direction {
            if alt {
                return;
            }
            let _ = match (ctrl, shift) {
                (true, true) => self.m.on_expand_selected_range_to_edge(direction),
                (true, false) => self.m.on_navigate_to_edge_in_direction(direction),
                (false, true) => self.m.on_expand_selected_range(name),
                (false, false) => {
                    self.go(key, false);
                    Ok(())
                }
            };
            self.tab_from = None;
            self.reveal = true;
            return;
        }
        let v = self.m.get_selected_view();
        match (key, ctrl, shift, alt) {
            (Key::Enter | Key::Tab, false, _, false) => self.go(key, shift),
            (Key::F2, false, false, false) => self.start_editing(None, false),
            (Key::Backspace, false, false, false) => self.start_editing(Some(""), false),
            (Key::Delete, false, false, false) => self.act(|b| b.m.range_clear_contents(&b.area())),
            (Key::Escape, ..) => {
                self.marked = None;
                self.painter = None;
            }
            (Key::Home, false, _, false) => {
                let _ = if shift { self.m.on_area_selecting(v.row, 1) } else { self.m.set_selected_cell(v.row, 1) };
                self.reveal = true;
            }
            (Key::Home | Key::End, true, _, false) => {
                let _ = self.m.on_navigate_to_sheet_corner(key == Key::End, shift);
                self.reveal = true;
            }
            (Key::PageUp | Key::PageDown, true, _, _) => self.next_sheet(if key == Key::PageUp { -1 } else { 1 }),
            (Key::PageUp | Key::PageDown, false, _, false) => {
                let rows = self.view.as_ref().map_or(20, |v| v.rows.iter().filter(|l| l.index > v.frozen_rows).count() as i32 - 1).max(1);
                let by = if key == Key::PageUp { -rows } else { rows };
                let [r1, _, r2, _] = v.range;
                let from = if shift { if r1 == v.row { r2 } else { r1 } } else { v.row };
                let row = (from + by).clamp(1, LAST_ROW);
                let _ = if shift { self.m.on_area_selecting(row, v.column) } else { self.m.set_selected_cell(row, v.column) };
                let id = self.sheet_id();
                let scroll = self.scrolls.entry(id).or_default();
                scroll.row = (scroll.row + by).clamp(1, LAST_ROW);
                self.reveal = true;
            }
            (Key::Z, true, false, false) => self.undo(),
            (Key::Y, true, false, false) | (Key::Z, true, true, false) => self.redo(),
            (Key::B, true, false, false) => self.toggle("font.b", |s| s.font.b),
            (Key::I, true, false, false) => self.toggle("font.i", |s| s.font.i),
            (Key::U, true, false, false) => self.toggle("font.u", |s| s.font.u),
            (Key::Num5, true, false, false) => self.toggle("font.strike", |s| s.font.strike),
            (Key::A, true, false, false) => self.select_all(),
            (Key::Space, true, false, false) => {
                let _ = self.m.set_selected_range(1, v.range[1], LAST_ROW, v.range[3]);
            }
            (Key::Space, false, true, false) => {
                let _ = self.m.set_selected_range(v.range[0], 1, v.range[2], LAST_COLUMN);
            }
            (Key::D, true, false, false) => self.fill_from_edge(true),
            (Key::R, true, false, false) => self.fill_from_edge(false),
            (Key::K, true, false, false) => self.open_link_dialog(),
            (Key::L, true, true, false) => self.toggle_filter(),
            (Key::Semicolon, true, _, false) => self.type_now(shift),
            (Key::Equals, false, false, true) => self.sum(),
            (Key::Num9, true, false, false) => self.act(|b| b.m.set_rows_hidden(b.sheet(), v.range[0], v.range[2], true)),
            (Key::Num0, true, false, false) => self.act(|b| b.m.set_columns_hidden(b.sheet(), v.range[1], v.range[3], true)),
            (Key::Plus | Key::Equals, true, _, false) => self.insert(None),
            (Key::Minus, true, false, false) => self.delete(None),
            _ => {}
        }
    }

    fn undo(&mut self) {
        self.act(|b| b.m.undo());
        self.reveal = true;
    }
    fn redo(&mut self) {
        self.act(|b| b.m.redo());
        self.reveal = true;
    }

    fn toggle(&mut self, path: &str, is_on: impl Fn(&Style) -> bool) {
        let (sheet, row, column) = self.m.get_selected_cell();
        let on = self.m.get_cell_style(sheet, row, column).is_ok_and(|s| is_on(&s));
        self.restyle(path, if on { "false" } else { "true" });
    }

    /// The table around the cell first, then all cells
    fn select_all(&mut self) {
        let range = self.range();
        if let Some(a) = rules::table_around(&self.m) {
            let around = [a.row, a.column, a.row + a.height - 1, a.column + a.width - 1];
            if (a.width > 1 || a.height > 1) && around != range {
                let v = self.m.get_selected_view();
                let _ = self.m.set_selected_cell(v.row, v.column);
                let _ = self.m.set_selected_range(around[0], around[1], around[2], around[3]);
                return;
            }
        }
        let _ = self.m.set_selected_range(1, 1, LAST_ROW, LAST_COLUMN);
    }

    fn next_sheet(&mut self, by: i32) {
        let sheets = self.m.get_worksheets_properties();
        let seen: Vec<usize> = (0..sheets.len()).filter(|i| sheets[*i].state == "visible").collect();
        let Some(at) = seen.iter().position(|i| *i as u32 == self.sheet()) else { return };
        if let Some(next) = at.checked_add_signed(by as isize).and_then(|i| seen.get(i)) {
            self.show_sheet(*next as u32);
        }
    }
    fn show_sheet(&mut self, sheet: u32) {
        // (a formula can refer to cells on other sheets)
        if !self.editing.as_ref().is_some_and(|e| edit::is_formula(&e.text)) {
            if let Err(problem) = self.finish_editing() {
                self.dialog = Some(Dialog::Problem(fill(t().bad_cell, &[&explain(&problem)])));
                return;
            }
        }
        let _ = self.m.set_selected_sheet(sheet);
        self.show_tab = true;
        self.search_again();
    }

    /// Copies the first row or column of the selection into the others.
    fn fill_from_edge(&mut self, down: bool) {
        let all = self.range();
        let [r1, c1, r2, c2] = self.used_of(all);
        let rows = self.shown_rows(r1, r2);
        let (Some(&top), Some(&second)) = (rows.first(), rows.get(1).or(rows.first())) else { return };
        if if down { top == second } else { c1 == c2 } {
            return;
        }
        let edge = if down { [top, c1, top, c2] } else { [r1, c1, r2, c1] };
        let before = self.m.count_changes();
        self.act(|b| {
            b.m.set_selected_cell(edge[0], edge[1])?;
            b.m.set_selected_range(edge[0], edge[1], edge[2], edge[3])?;
            let own = b.m.copy_to_clipboard()?;
            b.tile(own.sheet, own.range, &own.data, if down { [second, c1, r2, c2] } else { [r1, c1 + 1, r2, c2] })?;
            b.m.set_selected_cell(r1, c1)?;
            b.m.set_selected_range(r1, c1, all[2], all[3])
        });
        self.settle(Area { sheet: self.sheet(), row: r1, column: c1, width: c2 - c1 + 1, height: r2 - r1 + 1 }, before);
    }

    /// Pastes as often as it takes to fill an area.
    fn tile(&mut self, sheet: u32, from: (i32, i32, i32, i32), data: &ClipboardData, to: [i32; 4]) -> Result<(), String> {
        let (height, width) = (from.2 - from.0 + 1, from.3 - from.1 + 1);
        self.m.pause_evaluation();
        let mut result = Ok(());
        // (the engine passes over the rows that a filter hides)
        let rows = self.shown_rows(to[0], to[2]);
        'all: for r in rows.into_iter().step_by(height as usize) {
            for c in (to[1]..=to[3]).step_by(width as usize) {
                result = self.m.set_selected_cell(r, c).and_then(|()| self.m.paste_from_clipboard(sheet, from, data, false));
                if result.is_err() {
                    break 'all;
                }
            }
        }
        self.m.resume_evaluation();
        self.m.evaluate();
        self.m.set_selected_cell(to[0], to[1])?;
        self.m.set_selected_range(to[0], to[1], to[2], to[3])?;
        result
    }

    /// Ctrl+; types the date, with Shift the time.
    fn type_now(&mut self, time: bool) {
        let (sheet, row, column) = self.m.get_selected_cell();
        // the engine knows what time it is where the person is
        let formula = if time { "=TEXT(NOW(),\"h:mm\")" } else { "=TEXT(TODAY(),\"yyyy-mm-dd\")" };
        let before = self.m.count_changes();
        self.act(|b| {
            let was = b.m.get_cell_content_to_edit(sheet, row, column)?;
            b.m.set_user_input(sheet, row, column, formula)?;
            let now = b.m.get_formatted_cell_value(sheet, row, column)?;
            b.m.undo()?;
            let _ = was;
            b.m.set_user_input(sheet, row, column, &now)
        });
        self.settle(Area { sheet, row, column, width: 1, height: 1 }, before);
    }

    /// Writes a sum of the numbers above or to the left.
    fn sum(&mut self) {
        let (sheet, row, column) = self.m.get_selected_cell();
        let number = |r: i32, c: i32| self.m.get_column_contents(sheet, c, r, r).is_ok_and(|v| v.first().is_some_and(|c| c.kind == ContentKind::Number));
        let mut top = row;
        while top > 1 && number(top - 1, column) {
            top -= 1;
        }
        let mut left = column;
        while left > 1 && number(row, left - 1) {
            left -= 1;
        }
        let of = if top < row { edit::name_of([top, column, row - 1, column]) } else if left < column { edit::name_of([row, left, row, column - 1]) } else { String::new() };
        self.start_editing(Some(&format!("=SUM({of})")), false);
        if let Some(e) = &mut self.editing {
            e.cursor = Some(e.text.chars().count() - 1);
            e.typing = false;
        }
    }

    // ------------------------------------------------------------ rows and columns

    /// Inserts as many rows or columns as are selected; `rows` if it is not clear which.
    fn insert(&mut self, rows: Option<bool>) {
        let [r1, c1, r2, c2] = self.range();
        let rows = rows.unwrap_or(!(r1 == 1 && r2 == LAST_ROW));
        self.act(|b| {
            let sheet = b.sheet();
            // (as many as can be seen, without those that a filter hides)
            let hidden = b.m.get_filtered_rows(sheet, r1, r2)?.len() as i32;
            if rows { b.m.insert_rows(sheet, r1, (r2 - r1 + 1 - hidden).max(1)) } else { b.m.insert_columns(sheet, c1, c2 - c1 + 1) }
        });
    }
    fn delete(&mut self, rows: Option<bool>) {
        let [r1, c1, r2, c2] = self.range();
        let rows = rows.unwrap_or(!(r1 == 1 && r2 == LAST_ROW));
        self.act(|b| {
            let sheet = b.sheet();
            if rows { b.m.delete_rows(sheet, r1, r2 - r1 + 1) } else { b.m.delete_columns(sheet, c1, c2 - c1 + 1) }
        });
    }

    /// Makes columns as wide as what is in them.
    fn fit_columns(&mut self, first: i32, last: i32, text: &mut crate::text::TextEngine) {
        let (sheet, sizes) = (self.sheet(), &self.sizes());
        let (rows, columns) = self.used(sheet);
        let mut merged = self.merged();
        merged.retain(|x| x.width > 1);
        merged.sort_by_key(|x| x.row);
        let mut widths = Vec::new();
        for c in first..=last.min(columns) {
            let mut widest = 0.0f32;
            let mut merged = grid::MergedRows::new(&merged);
            let Ok(cells) = self.m.cells_in(&Area { sheet, row: 1, column: c, width: 1, height: rows }) else { continue };
            let shown = |(row, _)| self.m.get_formatted_cell_value(sheet, row, c).ok().filter(|text| !text.is_empty()).map(|text| (row, text));
            for (row, shown) in cells.into_iter().filter_map(shown).take(20_000) {
                if merged.at(row, c).is_some() {
                    continue;
                }
                let Ok(style) = self.m.get_cell_style(sheet, row, c) else { continue };
                if style.alignment.as_ref().is_some_and(|a| a.wrap_text) {
                    continue;
                }
                let look = grid::cell_look(&self.m, &style, 1.0);
                let laid = self.texts.get(text, &shown, &look, crate::text::Lines::default());
                widest = widest.max(laid.layout.full_width());
            }
            if widest > 0.0 {
                widths.push((c, (widest + 8.0).ceil().min(1790.0)));
            }
        }
        self.act(|b| widths.iter().try_for_each(|(c, w)| b.m.set_columns_width(sheet, *c, *c, sizes.engine_width(*w))));
    }

    /// Remembers that the columns and rows of these cells may have to become larger, if
    /// anything was changed since there were `before` changes: the texts can only be measured
    /// while a picture is drawn.
    fn settle(&mut self, area: Area, before: usize) {
        let now = self.m.count_changes();
        if now > before {
            self.unsettled.0.push(area);
            self.unsettled.1 = now - 1;
        }
    }

    /// Columns and rows whose size nobody chose become large enough for what was just put in
    /// them.
    fn settle_sizes(&mut self, text: &mut crate::text::TextEngine) {
        let (areas, before) = std::mem::take(&mut self.unsettled);
        let sheet = self.sheet();
        for area in areas.iter().filter(|a| a.sheet == sheet) {
            self.widen_columns(area, text);
            self.raise_rows(area, text);
        }
        if !areas.is_empty() {
            self.m.join_changes(before);
            self.poll();
        }
    }

    /// A date that is a row of `#`, or half a telephone number, helps nobody.
    fn widen_columns(&mut self, area: &Area, text: &mut crate::text::TextEngine) {
        let (sheet, sizes) = (area.sheet, self.sizes());
        let mut widths: HashMap<i32, f32> = HashMap::new();
        for (row, column, shown) in self.m.get_numbers_to_fit(area).unwrap_or_default() {
            let Ok(style) = self.m.get_cell_style(sheet, row, column) else { continue };
            let look = grid::cell_look(&self.m, &style, 1.0);
            let wide = self.texts.get(text, &shown, &look, crate::text::Lines::default()).layout.full_width();
            let widest = widths.entry(column).or_default();
            *widest = widest.max((wide + 8.0).ceil().min(400.0));
        }
        for (column, width) in widths {
            if width > column_width(&self.m, &sizes, sheet, column) {
                let _ = self.m.widen_column(sheet, column, sizes.engine_width(width));
            }
        }
    }

    /// Rows without a height are as high as what is in them anyway. But files often say how
    /// high they were when they were saved, which is not enough for one more line.
    fn raise_rows(&mut self, area: &Area, text: &mut crate::text::TextEngine) {
        let (sheet, id, sizes) = (area.sheet, self.sheet_id(), self.sizes());
        let Ok(worksheet) = self.m.get_model().workbook.worksheet(sheet) else { return };
        let own = |r: i32| self.own_heights.get(&(id, r)).is_some_and(|h| self.m.get_row_height(sheet, r).as_ref() == Ok(h));
        let of_the_file = |r: &ironcalc_base::types::Row| !r.hidden && (!r.custom_height || own(r.r));
        let rows: Vec<i32> = worksheet.rows.iter().filter(|r| (area.row..area.row + area.height).contains(&r.r) && of_the_file(r)).map(|r| r.r).take(2000).collect();
        for (row, height) in self.heights_needed(sheet, &rows, text) {
            if height > grid::row_height(&self.m, &sizes, sheet, row) + 1.0 && self.m.set_rows_height(sheet, row, row, sizes.engine_height(height)).is_ok() {
                self.own_heights.insert((id, row), self.m.get_row_height(sheet, row).unwrap_or_default());
            }
        }
    }

    /// How high these rows have to be for what is in them. (Rows without a height of their own
    /// are that high anyway, and left out.)
    fn heights_needed(&mut self, sheet: u32, rows: &[i32], text: &mut crate::text::TextEngine) -> Vec<(i32, f32)> {
        let sizes = &self.sizes();
        let (last, columns) = self.used(sheet);
        let merged = &self.merged();
        let mut merged = grid::MergedRows::new(merged);
        let mut heights = Vec::new();
        for row in rows.iter().copied().filter(|r| *r <= last) {
            if self.m.get_row_height(sheet, row).is_ok_and(|h| h == ironcalc_base::DEFAULT_ROW_HEIGHT) {
                continue;
            }
            let mut highest = sizes.default_height;
            for column in 1..=columns.min(200) {
                let Ok(value) = self.m.get_formatted_cell_value(sheet, row, column) else { continue };
                if value.is_empty() || merged.at(row, column).is_some() {
                    continue;
                }
                let Ok(style) = self.m.get_cell_style(sheet, row, column) else { continue };
                let wrap = style.alignment.as_ref().is_some_and(|a| a.wrap_text);
                let width = column_width(&self.m, sizes, sheet, column) - 5.0;
                let lines = crate::text::Lines { width: wrap.then_some(width.max(4.0)), ..Default::default() };
                let laid = self.texts.get(text, &value, &grid::cell_look(&self.m, &style, 1.0), lines);
                highest = highest.max((laid.size().y + 1.0).ceil());
            }
            heights.push((row, highest));
        }
        heights
    }

    /// Merges the selected cells. If that drops what is in some of them, the person is asked.
    fn merge(&mut self, sure: bool) {
        let area = self.area();
        let hidden = self.m.get_filtered_rows(area.sheet, area.row, area.row + area.height - 1).unwrap_or_default();
        let lost = self.m.count_lost_by_merging(&area).unwrap_or(0);
        if lost > 0 && !sure && hidden.is_empty() {
            self.dialog = Some(Dialog::Merge(lost));
            return;
        }
        self.act(|b| {
            b.m.clear_for_merging(&area)?;
            b.m.merge_cells_center(&area)
        });
    }

    // ------------------------------------------------------------ clipboard

    fn copy(&mut self, cut: bool) {
        let Ok(c) = self.m.copy_to_clipboard() else { return };
        let (r1, c1, r2, c2) = c.area;
        let html = self.html_of(self.used_of([r1, c1, r2, c2]));
        self.to_clipboard = Some(Clip { text: c.csv.clone(), html, ..Clip::default() });
        self.marked = Some((c.sheet, [r1, c1, r2, c2]));
        self.copied = Some(Copied { text: c.csv, sheet: c.sheet, range: c.range, data: c.data, cut });
    }

    /// The cells as a table, for other programs. They take the text if there is none, as
    /// for very many cells.
    fn html_of(&self, [r1, c1, r2, c2]: [i32; 4]) -> String {
        if i64::from(r2 - r1 + 1) * i64::from(c2 - c1 + 1) > 100_000 {
            return String::new();
        }
        let sheet = self.sheet();
        let escape = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('\n', "<br>");
        let mut html = String::from("<table>");
        for r in self.shown_rows(r1, r2) {
            html.push_str("<tr>");
            for c in c1..=c2 {
                let text = self.m.get_formatted_cell_value(sheet, r, c).unwrap_or_default();
                let mut css = String::new();
                if let Ok(s) = self.m.get_cell_style(sheet, r, c) {
                    if s.font.b {
                        css.push_str("font-weight:bold;");
                    }
                    if s.font.i {
                        css.push_str("font-style:italic;");
                    }
                    if let Some(color) = grid::ink(&self.m, &s.font.color).filter(|c| *c != Ink::BLACK) {
                        css.push_str(&format!("color:#{};", color.hex()));
                    }
                    if let Some(color) = grid::ink(&self.m, &s.fill.color) {
                        css.push_str(&format!("background:#{};", color.hex()));
                    }
                }
                html.push_str(&if css.is_empty() { format!("<td>{}</td>", escape(&text)) } else { format!("<td style=\"{css}\">{}</td>", escape(&text)) });
            }
            html.push_str("</tr>");
        }
        html + "</table>"
    }

    fn paste(&mut self, clip: &Clip, values: bool) {
        let same = |a: &str, b: &str| a.replace("\r\n", "\n").trim_end_matches('\n') == b.replace("\r\n", "\n").trim_end_matches('\n');
        let own = self.copied.take().filter(|c| same(&c.text, &clip.text));
        self.marked = None;
        let before = self.m.count_changes();
        if let Some(own) = own.filter(|_| !values) {
            let (r1, c1, r2, c2) = own.range;
            let (height, width) = (r2 - r1 + 1, c2 - c1 + 1);
            let to = self.used_of(self.range());
            let (rows, columns) = (self.shown_rows(to[0], to[2]).len() as i32, to[3] - to[1] + 1);
            // cells that are selected and that it fits into several times are filled with it
            let several = !own.cut && (rows, columns) != (height, width) && rows > 0 && rows % height == 0 && columns % width == 0 && i64::from(rows) * i64::from(columns) <= 200_000;
            self.act(|b| {
                if several {
                    return b.tile(own.sheet, own.range, &own.data, to);
                }
                // (into the first of the cells that are selected, wherever that began)
                b.m.set_selected_cell(to[0], to[1])?;
                b.m.paste_from_clipboard(own.sheet, own.range, &own.data, own.cut)
            });
            if !own.cut {
                self.copied = Some(own);
            }
        } else if !clip.text.is_empty() {
            let [r1, c1, ..] = self.range();
            let sheet = self.sheet();
            self.act(|b| b.m.paste_csv_string(&Area { sheet, row: r1, column: c1, width: 1, height: 1 }, clip.text.trim_end_matches(['\r', '\n'])));
        }
        self.settle(self.area(), before);
        self.reveal = true;
    }

    // ------------------------------------------------------------ sorting, filters, finding

    fn filter_at(&self, row: i32, column: i32) -> Option<ironcalc_base::filters::Filter> {
        let inside = |f: &ironcalc_base::filters::Filter| (f.row1..=f.row2).contains(&row) && (f.column1..=f.column2).contains(&column);
        self.m.get_filters(self.sheet()).ok()?.into_iter().find(inside)
    }

    fn sort(&mut self, descending: bool) {
        let v = self.m.get_selected_view();
        self.act(|b| {
            let filter = b.filter_at(v.row, v.column);
            let area = match &filter {
                Some(f) => Some(Area { sheet: v.sheet, row: f.row1, column: f.column1, width: f.column2 - f.column1 + 1, height: f.row2 - f.row1 + 1 }),
                None => rules::table_around(&b.m),
            };
            let Some(area) = area else { return Ok(()) };
            let header = filter.is_some() || rules::has_header(&b.m, &area);
            let rows = if header { Area { row: area.row + 1, height: area.height - 1, ..area } } else { area };
            rules::sort(&mut b.m, &rows, v.column, descending)
        });
    }

    fn toggle_filter(&mut self) {
        let v = self.m.get_selected_view();
        self.act(|b| {
            let Some(area) = rules::table_around(&b.m) else { return Ok(()) };
            let all = b.m.get_filters(v.sheet)?;
            let over = |f: &&ironcalc_base::filters::Filter| f.row1 < area.row + area.height && area.row <= f.row2 && f.column1 < area.column + area.width && area.column <= f.column2;
            let known = b.filter_at(v.row, v.column).or_else(|| all.iter().find(|f| if f.table.is_some() { over(f) } else { f.shown }).cloned());
            match known {
                Some(f) if f.table.is_some() => {
                    let shown = !f.shown;
                    b.m.set_filter(v.sheet, f.table.clone(), Some(ironcalc_base::filters::Filter { shown, columns: Vec::new(), from_file: false, ..f }), &[])
                }
                Some(_) => b.m.set_filter(v.sheet, None, None, &[]),
                None if area.height < 2 => Ok(()),
                None => {
                    let filter = ironcalc_base::filters::Filter {
                        sheet_id: b.sheet_id(),
                        table: None,
                        row1: area.row,
                        column1: area.column,
                        row2: area.row + area.height - 1,
                        column2: area.column + area.width - 1,
                        columns: Vec::new(),
                        shown: true,
                        from_file: false,
                    };
                    b.m.set_filter(v.sheet, None, Some(filter), &[])
                }
            }
        });
    }

    fn search(&mut self) {
        let Some(f) = &mut self.find else { return };
        let options = SearchOptions { match_case: f.match_case, whole_cell: false };
        self.found = if f.text.is_empty() { Vec::new() } else { self.m.find_cells(self.m.get_selected_sheet(), &f.text, options).unwrap_or_default() };
        f.count = Some(self.found.len());
    }
    fn search_again(&mut self) {
        if self.find.is_some() {
            self.search();
        }
    }
    fn find_next(&mut self, by: i32) {
        self.search();
        let v = self.m.get_selected_view();
        let here = (v.row, v.column);
        let ahead = if by > 0 { self.found.iter().find(|c| **c > here).or(self.found.first()) } else { self.found.iter().rev().find(|c| **c < here).or(self.found.last()) };
        if let Some((row, column)) = ahead.copied() {
            let _ = self.m.set_selected_cell(row, column);
            self.reveal = true;
        }
    }
    fn find_bar(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let Some(bar) = &mut self.find else { return };
        let frame = egui::Frame::new().fill(cx.theme.chrome).inner_margin(egui::Margin::symmetric(8, 5));
        let act = egui::Panel::top("sheet find").frame(frame).show(ui, |ui| bar.show(ui, cx.icons)).inner;
        let Some(act) = act else { return };
        let (text, with, match_case) = (bar.text.clone(), bar.with.clone(), bar.match_case);
        match act {
            Find::Search => self.search(),
            Find::Next => self.find_next(1),
            Find::Previous => self.find_next(-1),
            Find::Replace => {
                self.search();
                let v = self.m.get_selected_view();
                if self.found.contains(&(v.row, v.column)) {
                    self.act(|b| b.m.replace_in_cells(v.sheet, &[(v.row, v.column)], &text, &with, match_case).map(|_| ()));
                }
                self.find_next(1);
            }
            Find::ReplaceAll => {
                self.search();
                let (sheet, found) = (self.sheet(), self.found.clone());
                let mut count = 0;
                self.act(|b| {
                    count = b.m.replace_in_cells(sheet, &found, &text, &with, match_case)?;
                    Ok(())
                });
                cx.notes.say(fill(t().replaced, &[&count]));
                self.search();
            }
            Find::Close => {
                self.find = None;
                self.found.clear();
            }
        }
    }

    fn open_link_dialog(&mut self) {
        let (sheet, row, column) = self.m.get_selected_cell();
        let link = self.m.get_cell_link(sheet, row, column).ok().flatten();
        let url = match &link {
            Some(ironcalc_base::types::Link::External { target, .. }) => target.clone(),
            Some(ironcalc_base::types::Link::Internal { location, .. }) => format!("#{location}"),
            None => String::new(),
        };
        let label = self.m.get_formatted_cell_value(sheet, row, column).unwrap_or_default();
        self.dialog = Some(Dialog::Link { url, label, had: link.is_some() });
    }

    // ------------------------------------------------------------ the cells

    fn cells(&mut self, ui: &mut Ui, cx: &mut Cx, keys: bool) {
        let bar = 13.0;
        let whole = ui.available_rect_before_wrap();
        let area = Rect::from_min_max(whole.min, whole.max - vec2(bar, bar));
        ui.painter().rect_filled(Rect::from_min_max(area.max, whole.max), 0, cx.theme.chrome);
        let id = egui::Id::unique("cells");
        let response = ui.interact(area, id, Sense::click_and_drag());

        // the keyboard is for the cells unless a field has it
        let free = ui.memory(|m| m.focused()).is_none_or(|f| f == id);
        if keys && self.editing.is_none() && self.renaming.is_none() && free {
            ui.memory_mut(|m| {
                m.request_focus(id);
                let filter = egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true };
                m.set_focus_lock_filter(id, filter);
            });
            if !egui::Popup::is_any_open(ui.ctx()) {
                self.keys(ui);
            }
        }

        let sheet = self.sheet();
        let sheet_id = self.sheet_id();
        let mut scroll = self.scrolls.get(&sheet_id).copied().unwrap_or_default();
        let near = self.m.get_selected_view().row;
        self.look_at_rows((scroll.row - 60, scroll.row + 120), cx.text);
        self.look_at_rows((near - 60, near + 60), cx.text);
        self.look_at_rows((1, self.m.get_frozen_rows_count(sheet).unwrap_or(0)), cx.text);
        let sizes = &self.sizes();
        self.wheel(ui, &response, sizes, &mut scroll);
        let mut view = View::new(&self.m, sizes, sheet, area, self.zoom, &mut scroll);
        if std::mem::take(&mut self.reveal) && self.reveal_cell(&view, sizes, &mut scroll) {
            view = View::new(&self.m, sizes, sheet, area, self.zoom, &mut scroll);
        }
        self.pointer(ui, cx, &response, &view, sizes, &mut scroll);
        self.settle_sizes(cx.text);
        // (what the pointer did can have changed the sheet)
        view = View::new(&self.m, sizes, sheet, area, self.zoom, &mut scroll);

        // painting
        self.texts.next_picture();
        let merged = self.merged();
        let without = self.editing.as_ref().filter(|e| e.sheet == sheet).map(|e| (e.row, e.column));
        let grid_lines = self.m.get_show_grid_lines(sheet).unwrap_or(true);
        Painter { m: &self.m, sizes, merged: &merged, texts: &mut self.texts, blocks: &mut self.blocks, version: self.version, grid_lines, without }.paint(&view, cx);
        self.paint_selection(&view, sizes, cx);
        self.paint_heads(&view, cx);
        self.filter_buttons(ui, cx, &view);
        self.scrollbars(ui, &view, whole, &mut scroll);
        self.cell_editor(ui, cx, &view, sizes);
        self.scrolls.insert(sheet_id, scroll);
        if keys && self.editing.is_none() {
            // so that input methods can be used to start typing, and know where
            let v = self.m.get_selected_view();
            if let Some((rect, _)) = view.boxes(&self.m, sizes, [v.row, v.column, v.row, v.column]).last() {
                let place = Rect::from_min_size(rect.min, vec2(1.0, rect.height()));
                if ui.memory(|m| m.has_focus(id)) {
                    ui.output_mut(|o| o.ime = Some(egui::output::IMEOutput { purpose: egui::IMEPurpose::Normal, rect: *rect, cursor_rect: place, should_interrupt_composition: false }));
                }
            }
        }
        self.context_menu(&response, cx);
        self.view = Some(view);
    }

    fn wheel(&mut self, ui: &Ui, response: &egui::Response, sizes: &Sizes, scroll: &mut Scroll) {
        if !response.contains_pointer() {
            return;
        }
        let zoom = ui.input(|i| i.zoom_delta());
        if zoom != 1.0 {
            self.zoom = (self.zoom * zoom).clamp(0.4, 3.0);
            return;
        }
        let by = ui.input(|i| i.smooth_scroll_delta());
        if by != Vec2::ZERO {
            self.scroll_by(sizes, scroll, -by / self.zoom);
        }
    }

    /// Scrolls by so many points of the sheet at 100%.
    fn scroll_by(&self, sizes: &Sizes, scroll: &mut Scroll, by: Vec2) {
        let sheet = self.sheet();
        let run = |at: &mut i32, offset: &mut f32, mut by: f32, first: i32, last: i32, size: &dyn Fn(i32) -> f32| {
            while by > 0.0 {
                let left = size(*at) - *offset;
                if by < left {
                    *offset += by;
                    break;
                }
                if *at >= last {
                    *offset = 0.0;
                    break;
                }
                by -= left;
                *at += 1;
                *offset = 0.0;
            }
            while by < 0.0 {
                if -by <= *offset {
                    *offset += by;
                    break;
                }
                by += *offset;
                *offset = 0.0;
                if *at <= first {
                    break;
                }
                *at -= 1;
                *offset = size(*at);
            }
        };
        let rows = self.m.get_frozen_rows_count(sheet).unwrap_or(0) + 1;
        let columns = self.m.get_frozen_columns_count(sheet).unwrap_or(0) + 1;
        run(&mut scroll.row, &mut scroll.dy, by.y, rows, LAST_ROW, &|r| row_height(&self.m, sizes, sheet, r));
        run(&mut scroll.column, &mut scroll.dx, by.x, columns, LAST_COLUMN, &|c| column_width(&self.m, sizes, sheet, c));
    }

    /// Scrolls so that the cell that moves is seen. Tells whether that was necessary.
    fn reveal_cell(&self, view: &View, sizes: &Sizes, scroll: &mut Scroll) -> bool {
        let v = self.m.get_selected_view();
        let [r1, c1, r2, c2] = v.range;
        // of several cells, the corner that moves
        let row = if r1 == r2 || (r1 == 1 && r2 == LAST_ROW) { v.row } else if v.row == r1 { r2 } else { r1 };
        let column = if c1 == c2 || (c1 == 1 && c2 == LAST_COLUMN) { v.column } else if v.column == c1 { c2 } else { c1 };
        let before = *scroll;
        let one = |at: &mut i32, offset: &mut f32, wanted: i32, frozen: i32, room: f32, size: &dyn Fn(i32) -> f32| {
            if wanted <= frozen {
                return;
            }
            if wanted < *at || (wanted == *at && *offset > 0.0) {
                (*at, *offset) = (wanted, 0.0);
                return;
            }
            // how much there is from the first one that is seen to the end of this one
            let mut used = -*offset;
            for i in *at..=wanted {
                used += size(i);
                if used > room + 1e4 {
                    break;
                }
            }
            if used <= room || wanted == *at {
                return;
            }
            // the last one that is seen is this one
            let mut first = wanted;
            let mut left = room - size(wanted);
            while first > frozen + 1 && left >= size(first - 1) {
                first -= 1;
                left -= size(first);
            }
            (*at, *offset) = (first, 0.0);
        };
        let sheet = view.sheet;
        let room = (view.cells.max - view.split) / self.zoom;
        one(&mut scroll.row, &mut scroll.dy, row, view.frozen_rows, room.y, &|r| row_height(&self.m, sizes, sheet, r));
        one(&mut scroll.column, &mut scroll.dx, column, view.frozen_columns, room.x, &|c| column_width(&self.m, sizes, sheet, c));
        before != *scroll
    }

    fn scrollbars(&mut self, ui: &mut Ui, view: &View, whole: Rect, scroll: &mut Scroll) {
        let (rows, columns) = self.used(view.sheet);
        let bar = 13.0;
        let one = |ui: &mut Ui, name: &str, track: Rect, at: &mut i32, offset: &mut f32, frozen: i32, used: i32, seen: usize, last: i32| {
            let seen = seen.max(1) as i32;
            let all = (used.max(*at + seen) + 20).min(last) - frozen;
            let start = (*at - frozen - 1) as f32 / all as f32;
            if let Some(new) = crate::tools::scrollbar(ui, name, track, start, seen as f32 / all as f32) {
                if (new - start).abs() > 1e-6 {
                    (*at, *offset) = ((new * all as f32).round() as i32 + frozen + 1, 0.0);
                }
            }
        };
        let down = Rect::from_min_max(pos2(whole.max.x - bar, view.split.y), pos2(whole.max.x, whole.max.y - bar));
        let across = Rect::from_min_max(pos2(view.split.x, whole.max.y - bar), pos2(whole.max.x - bar, whole.max.y));
        let seen = |lines: &[grid::Line], frozen: i32| lines.iter().filter(|l| l.index > frozen).count().saturating_sub(1);
        one(ui, "rows", down, &mut scroll.row, &mut scroll.dy, view.frozen_rows, rows, seen(&view.rows, view.frozen_rows), LAST_ROW);
        one(ui, "columns", across, &mut scroll.column, &mut scroll.dx, view.frozen_columns, columns, seen(&view.columns, view.frozen_columns), LAST_COLUMN);
    }

    // ------------------------------------------------------------ the pointer

    /// The little square at the corner of the selection
    fn handle(&self, view: &View, sizes: &Sizes) -> Option<Rect> {
        let range = self.range();
        if range[2] == LAST_ROW || range[3] == LAST_COLUMN {
            return None;
        }
        let (rect, clip) = view.boxes(&self.m, sizes, range).into_iter().last()?;
        clip.expand(3.0).contains(rect.max).then(|| Rect::from_center_size(rect.max, Vec2::splat(7.0)))
    }

    fn pointer(&mut self, ui: &mut Ui, cx: &mut Cx, response: &egui::Response, view: &View, sizes: &Sizes, scroll: &mut Scroll) {
        let Some(p) = response.interact_pointer_pos().or(response.hover_pos()) else {
            if self.drag.is_some() && !ui.input(|i| i.pointer.any_down()) {
                self.drag = None;
            }
            return;
        };
        let heads = p.y < view.cells.min.y;
        let sides = p.x < view.cells.min.x;
        // the edge of a row or column head, to change its size
        let edge = |lines: &[grid::Line], v: f32| lines.iter().rev().find(|l| (l.at + l.size - v).abs() < 4.0).map(|l| (l.index, l.size));
        let column_edge = (heads && !sides).then(|| edge(&view.columns, p.x)).flatten();
        let row_edge = (sides && !heads).then(|| edge(&view.rows, p.y)).flatten();
        let handle = self.handle(view, sizes).filter(|_| self.editing.is_none());
        let on_handle = handle.is_some_and(|h| h.expand(2.0).contains(p));
        let icon = match &self.drag {
            Some(Drag::Column { .. }) => CursorIcon::ResizeColumn,
            Some(Drag::Row { .. }) => CursorIcon::ResizeRow,
            Some(Drag::Fill { .. }) => CursorIcon::Crosshair,
            _ if column_edge.is_some() => CursorIcon::ResizeColumn,
            _ if row_edge.is_some() => CursorIcon::ResizeRow,
            _ if on_handle => CursorIcon::Crosshair,
            _ if self.painter.is_some() => CursorIcon::Copy,
            _ if heads || sides => CursorIcon::Default,
            _ => CursorIcon::Cell,
        };
        ui.ctx().set_cursor_icon(icon);
        let (pressed, shift) = ui.input(|i| (i.pointer.primary_pressed(), i.modifiers.shift));

        if response.is_pointer_button_down_on() && pressed {
            ui.memory_mut(|m| if self.editing.is_none() { m.stop_text_input() });
            if response.double_clicked() || ui.input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary)) {
                // (handled when the button is let go)
            }
            self.press(ui, view, p, heads, sides, column_edge, row_edge, on_handle, shift);
            self.pressed_at = Some(p);
        }
        if response.secondary_clicked() {
            self.press_menu(view, p, heads, sides);
        }
        if response.double_clicked() {
            self.drag = None;
            if let Some((column, _)) = column_edge {
                let [_, c1, r2, c2] = self.range();
                let (first, last) = if r2 == LAST_ROW && (c1..=c2).contains(&column) { (c1, c2) } else { (column, column) };
                self.fit_columns(first, last, cx.text);
            } else if let Some((row, _)) = row_edge {
                let [r1, _, r2, c2] = self.range();
                if !(c2 == LAST_COLUMN && (r1..=r2).contains(&row)) {
                    let _ = self.m.set_selected_cell(row, 1);
                    let _ = self.m.set_selected_range(row, 1, row, LAST_COLUMN);
                }
                self.fit_rows(cx.text);
            } else if on_handle {
                self.fill_down();
            } else if !heads && !sides && self.editing.is_none() {
                self.start_editing(None, false);
            }
            return;
        }
        if self.drag.is_none() {
            return;
        }
        // near or beyond the edge while selecting: scroll
        if matches!(self.drag, Some(Drag::Cells | Drag::Columns { .. } | Drag::Rows { .. } | Drag::Fill { .. } | Drag::Reference)) && !pressed {
            let over = |v: f32, a: f32, b: f32| if v < a { v - a } else { (v - b).max(0.0) };
            let mut by = vec2(over(p.x, view.split.x.min(view.cells.max.x - 40.0), view.cells.max.x), over(p.y, view.split.y.min(view.cells.max.y - 40.0), view.cells.max.y));
            // (over frozen cells only what is out of sight counts)
            if view.frozen_columns > 0 && p.x > view.cells.min.x && by.x < 0.0 {
                by.x = 0.0;
            }
            if view.frozen_rows > 0 && p.y > view.cells.min.y && by.y < 0.0 {
                by.y = 0.0;
            }
            if matches!(self.drag, Some(Drag::Columns { .. })) {
                by.y = 0.0;
            }
            if matches!(self.drag, Some(Drag::Rows { .. })) {
                by.x = 0.0;
            }
            if by != Vec2::ZERO {
                let step = |v: f32| (v * 0.4).clamp(-60.0, 60.0);
                self.scroll_by(sizes, scroll, vec2(step(by.x), step(by.y)));
                ui.ctx().request_repaint();
            }
        }
        let (row, column) = view.cell_at(p);
        // (a click selects one cell, also if the cells have moved since the button was pressed)
        if self.pressed_at.is_some_and(|at| at.distance(p) > 3.0) {
            self.pressed_at = None;
        }
        let still = self.pressed_at.is_some();
        match self.drag.take() {
            Some(drag @ (Drag::Cells | Drag::Columns { .. } | Drag::Rows { .. } | Drag::Reference)) if still => self.drag = Some(drag),
            Some(Drag::Cells) => {
                let _ = self.m.on_area_selecting(row, column);
                self.drag = Some(Drag::Cells);
            }
            Some(Drag::Columns { from }) => {
                let _ = self.m.set_selected_range(1, from.min(column), LAST_ROW, from.max(column));
                self.drag = Some(Drag::Columns { from });
            }
            Some(Drag::Rows { from }) => {
                let _ = self.m.set_selected_range(from.min(row), 1, from.max(row), LAST_COLUMN);
                self.drag = Some(Drag::Rows { from });
            }
            Some(Drag::Column { column, start, size }) => {
                let width = ((size + p.x - start) / view.zoom).max(0.0).round();
                if !ui.input(|i| i.pointer.primary_down()) {
                    if (p.x - start).abs() >= 1.0 {
                        let [_, c1, r2, c2] = self.range();
                        let (first, last) = if r2 == LAST_ROW && (c1..=c2).contains(&column) { (c1, c2) } else { (column, column) };
                        self.act(|b| if width < 1.0 { b.m.set_columns_hidden(b.sheet(), first, last, true) } else { b.m.set_columns_width(b.sheet(), first, last, sizes.engine_width(width)) });
                    }
                } else {
                    let x = (start - size).max(view.cells.min.x) + (size + p.x - start).max(0.0);
                    ui.painter().vline(x, view.area.y_range(), egui::Stroke::new(1.0, cx.theme.accent));
                    self.drag = Some(Drag::Column { column, start, size });
                }
            }
            Some(Drag::Row { row, start, size }) => {
                let height = ((size + p.y - start) / view.zoom).max(0.0).round();
                if !ui.input(|i| i.pointer.primary_down()) {
                    if (p.y - start).abs() >= 1.0 {
                        let [r1, _, r2, c2] = self.range();
                        let (first, last) = if c2 == LAST_COLUMN && (r1..=r2).contains(&row) { (r1, r2) } else { (row, row) };
                        self.act(|b| if height < 1.0 { b.m.set_rows_hidden(b.sheet(), first, last, true) } else { b.m.set_rows_height(b.sheet(), first, last, sizes.engine_height(height)) });
                    }
                } else {
                    let y = (start - size).max(view.cells.min.y) + (size + p.y - start).max(0.0);
                    ui.painter().hline(view.area.x_range(), y, egui::Stroke::new(1.0, cx.theme.accent));
                    self.drag = Some(Drag::Row { row, start, size });
                }
            }
            Some(Drag::Fill { area, to }) => {
                let [r1, c1, r2, c2] = area;
                // (the pointer begins at the corner of four cells; a click moves nothing)
                let moved = to.is_some() || ui.input(|i| i.pointer.is_decidedly_dragging());
                let (row, column) = if moved { view.cell_at(p - vec2(4.0, 4.0)) } else { (r2, c2) };
                let (down, right) = ((row - r2).max(r1 - row).max(0), (column - c2).max(c1 - column).max(0));
                let to = if down == 0 && right == 0 { None } else if down >= right { Some((true, row)) } else { Some((false, column)) };
                self.drag = Some(Drag::Fill { area, to });
            }
            Some(Drag::Reference) => {
                let sheet = self.sheet();
                if let Some(e) = &mut self.editing {
                    if let Some(p) = e.pick.filter(|p| p.focus != (row, column)) {
                        e.refer(&self.m, p.to, sheet, p.anchor, (row, column));
                    }
                }
                self.drag = Some(Drag::Reference);
            }
            None => {}
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.release();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn press(&mut self, ui: &Ui, view: &View, p: Pos2, heads: bool, sides: bool, column_edge: Option<(i32, f32)>, row_edge: Option<(i32, f32)>, on_handle: bool, shift: bool) {
        let (row, column) = view.cell_at(p);
        // while a formula is typed, a click picks cells for it
        if let Some(e) = &mut self.editing {
            if edit::is_formula(&e.text) && !heads && !sides {
                let caret = e.caret(ui);
                let again = e.pick.is_some_and(|p| p.to == caret);
                if again || e.wants_reference(caret) {
                    if !again {
                        e.pick = None;
                    }
                    let anchor = e.pick.filter(|_| shift).map_or((row, column), |p| p.anchor);
                    e.refer(&self.m, caret, view.sheet, anchor, (row, column));
                    self.drag = Some(Drag::Reference);
                    return;
                }
            }
            if let Err(problem) = self.finish_editing() {
                self.dialog = Some(Dialog::Problem(fill(t().bad_cell, &[&explain(&problem)])));
                return;
            }
            if self.sheet() != view.sheet {
                return;
            }
        }
        self.tab_from = None;
        if let Some((column, size)) = column_edge {
            self.drag = Some(Drag::Column { column, start: p.x, size });
        } else if let Some((row, size)) = row_edge {
            self.drag = Some(Drag::Row { row, start: p.y, size });
        } else if heads && sides {
            let _ = self.m.set_selected_range(1, 1, LAST_ROW, LAST_COLUMN);
        } else if heads {
            let v = self.m.get_selected_view();
            let from = if shift { v.column } else { column };
            if !shift {
                let _ = self.m.set_selected_cell(view.rows.first().map_or(1, |l| l.index), column);
            }
            let _ = self.m.set_selected_range(1, from.min(column), LAST_ROW, from.max(column));
            self.drag = Some(Drag::Columns { from });
        } else if sides {
            let v = self.m.get_selected_view();
            let from = if shift { v.row } else { row };
            if !shift {
                let _ = self.m.set_selected_cell(row, view.columns.first().map_or(1, |l| l.index));
            }
            let _ = self.m.set_selected_range(from.min(row), 1, from.max(row), LAST_COLUMN);
            self.drag = Some(Drag::Rows { from });
        } else if on_handle {
            self.drag = Some(Drag::Fill { area: self.range(), to: None });
        } else if shift {
            let _ = self.m.on_area_selecting(row, column);
            self.drag = Some(Drag::Cells);
        } else {
            let _ = self.m.set_selected_cell(row, column);
            self.drag = Some(Drag::Cells);
        }
    }

    /// The right button selects a cell, unless it is among the selected ones.
    fn press_menu(&mut self, view: &View, p: Pos2, heads: bool, sides: bool) {
        if self.finish_editing().is_err() {
            return;
        }
        let (row, column) = view.cell_at(p);
        let [r1, c1, r2, c2] = self.range();
        if heads && !(r2 == LAST_ROW && (c1..=c2).contains(&column)) {
            let _ = self.m.set_selected_cell(1, column);
            let _ = self.m.set_selected_range(1, column, LAST_ROW, column);
        } else if sides && !(c2 == LAST_COLUMN && (r1..=r2).contains(&row)) {
            let _ = self.m.set_selected_cell(row, 1);
            let _ = self.m.set_selected_range(row, 1, row, LAST_COLUMN);
        } else if !heads && !sides && !((r1..=r2).contains(&row) && (c1..=c2).contains(&column)) {
            let _ = self.m.set_selected_cell(row, column);
        }
    }

    fn release(&mut self) {
        match self.drag.take() {
            Some(Drag::Fill { area, to: Some((down, to)) }) => {
                let [r1, c1, r2, c2] = area;
                let before = self.m.count_changes();
                self.act(|b| {
                    let area = Area { sheet: b.sheet(), row: r1, column: c1, width: c2 - c1 + 1, height: r2 - r1 + 1 };
                    if down { b.m.auto_fill_rows(&area, to) } else { b.m.auto_fill_columns(&area, to) }
                });
                let _ = if down { self.m.set_selected_range(r1.min(to), c1, r2.max(to), c2) } else { self.m.set_selected_range(r1, c1.min(to), r2, c2.max(to)) };
                self.settle(self.area(), before);
            }
            Some(Drag::Cells) => {
                if let Some((styles, keep)) = self.painter.take() {
                    self.act(|b| b.m.on_paste_styles(&styles));
                    if keep {
                        self.painter = Some((styles, keep));
                    }
                }
            }
            _ => {}
        }
    }

    /// Fills down as far as the column next to the selection goes.
    fn fill_down(&mut self) {
        let [r1, c1, r2, c2] = self.range();
        let sheet = self.sheet();
        let filled = |r: i32, c: i32| (1..=LAST_COLUMN).contains(&c) && self.m.get_formatted_cell_value(sheet, r, c).is_ok_and(|t| !t.is_empty());
        let mut to = r2;
        for beside in [c1 - 1, c2 + 1] {
            let mut r = r2;
            while r < LAST_ROW && filled(r + 1, beside) {
                r += 1;
            }
            if r > r2 {
                to = r;
                break;
            }
        }
        if to > r2 {
            let before = self.m.count_changes();
            self.act(|b| b.m.auto_fill_rows(&Area { sheet, row: r1, column: c1, width: c2 - c1 + 1, height: r2 - r1 + 1 }, to));
            let _ = self.m.set_selected_range(r1, c1, to, c2);
            self.settle(self.area(), before);
        }
    }

    // ------------------------------------------------------------ painting

    fn paint_selection(&mut self, view: &View, sizes: &Sizes, cx: &mut Cx) {
        let scale = cx.canvas.scale;
        let two = (2.0 * scale).round().max(1.0);
        let sheet = view.sheet;
        // references of the formula that is being typed
        if let Some(e) = &self.editing {
            let name = self.m.get_worksheets_properties().get(sheet as usize).map(|s| s.name.clone()).unwrap_or_default();
            for r in edit::references(&e.text) {
                let here = match &r.sheet {
                    None => e.sheet == sheet,
                    Some(s) => s.eq_ignore_ascii_case(&name),
                };
                if here {
                    for (rect, clip) in view.boxes(&self.m, sizes, r.range) {
                        cx.canvas.clip(clip, |c| {
                            c.fill(rect, r.color.alpha(24));
                            c.frame(rect, two, r.color);
                        });
                    }
                }
            }
            return;
        }
        for (row, column) in self.found.iter().take(2000) {
            if view.rows.iter().any(|l| l.index == *row) {
                for (rect, clip) in view.boxes(&self.m, sizes, [*row, *column, *row, *column]) {
                    cx.canvas.clip(clip, |c| c.fill(rect, Ink([255, 190, 0, 70])));
                }
            }
        }
        if let Some((on, range)) = self.marked.filter(|(s, _)| *s == sheet) {
            let _ = on;
            for (rect, clip) in view.boxes(&self.m, sizes, range) {
                cx.canvas.clip(clip, |c| dashes(c, rect, SELECT));
            }
        }
        let v = self.m.get_selected_view();
        let range = self.range();
        let active = self.merged().into_iter().find(|x| (x.row..x.row + x.height).contains(&v.row) && (x.column..x.column + x.width).contains(&v.column));
        let active = active.map_or([v.row, v.column, v.row, v.column], |x| [x.row, x.column, x.row + x.height - 1, x.column + x.width - 1]);
        let light = SELECT.alpha(28);
        let to = match &self.drag {
            Some(Drag::Fill { to: Some((down, to)), .. }) => {
                let [r1, c1, r2, c2] = range;
                Some(if *down { [r1.min(*to), c1, r2.max(*to), c2] } else { [r1, c1.min(*to), r2, c2.max(*to)] })
            }
            _ => None,
        };
        for (rect, clip) in view.boxes(&self.m, sizes, range) {
            let hole = view.boxes(&self.m, sizes, active).into_iter().find(|(_, c)| *c == clip).map(|(r, _)| r);
            cx.canvas.clip(clip, |c| {
                if range != active {
                    // everything but the cell that typing goes into
                    let hole = hole.unwrap_or(Rect::from_min_size(rect.max, Vec2::ZERO));
                    c.fill(Rect::from_min_max(rect.min, pos2(rect.max.x, hole.min.y)), light);
                    c.fill(Rect::from_min_max(pos2(rect.min.x, hole.max.y), rect.max), light);
                    c.fill(Rect::from_min_max(pos2(rect.min.x, hole.min.y), pos2(hole.min.x, hole.max.y)), light);
                    c.fill(Rect::from_min_max(pos2(hole.max.x, hole.min.y), pos2(rect.max.x, hole.max.y)), light);
                }
                let grown = Rect::from_min_max(rect.min - Vec2::splat(1.0 / scale as f32), rect.max + Vec2::splat(1.0 / scale as f32));
                c.frame(grown, two, SELECT);
            });
        }
        if let Some(to) = to {
            for (rect, clip) in view.boxes(&self.m, sizes, to) {
                cx.canvas.clip(clip, |c| dashes(c, rect, SELECT));
            }
        }
        if let Some(h) = self.handle(view, sizes) {
            cx.canvas.clip(view.cells.expand(3.0), |c| {
                c.fill(h, Ink::WHITE);
                c.fill(h.shrink(1.0), SELECT);
            });
        }
    }

    /// The names of rows and columns
    fn paint_heads(&mut self, view: &View, cx: &mut Cx) {
        let theme = cx.theme;
        let (chrome, rule) = (Ink::from(theme.chrome), Ink::from(theme.rule));
        let k = view.zoom.clamp(0.8, 1.3);
        let look = crate::text::Look::new(crate::text::FALLBACK, 12.0 * k, theme.mute.into());
        let marked = crate::text::Look { color: theme.ink.into(), bold: true, ..look.clone() };
        let [r1, c1, r2, c2] = self.range();
        let top = Rect::from_min_max(view.area.min, pos2(view.area.max.x, view.cells.min.y));
        let side = Rect::from_min_max(view.area.min, pos2(view.cells.min.x, view.area.max.y));
        cx.canvas.fill(top, chrome);
        cx.canvas.fill(side, chrome);
        let accent = Ink::from(theme.accent);
        let texts = &mut self.texts;
        let engine = &mut *cx.text;
        for (lines, across, first, last, split, frozen) in [(&view.columns, true, c1, c2, view.split.x, view.frozen_columns), (&view.rows, false, r1, r2, view.split.y, view.frozen_rows)] {
            let mut before = None;
            for l in lines {
                let place = if across {
                    Rect::from_min_max(pos2(l.at, top.min.y), pos2(l.at + l.size, top.max.y))
                } else {
                    Rect::from_min_max(pos2(side.min.x, l.at), pos2(side.max.x, l.at + l.size))
                };
                let from = if l.index <= frozen { if across { view.cells.min.x } else { view.cells.min.y } } else { split };
                let clip = if across { Rect::from_min_max(pos2(from, top.min.y), top.max) } else { Rect::from_min_max(pos2(side.min.x, from), side.max) };
                let on = (first..=last).contains(&l.index);
                let name = if across { grid::column_name(l.index) } else { l.index.to_string() };
                let laid = texts.get(engine, &name, if on { &marked } else { &look }, crate::text::Lines::default());
                let hidden_before = before.is_some_and(|b| b + 1 != l.index) || (before.is_none() && l.index > 1 && l.index <= frozen);
                before = Some(l.index);
                cx.canvas.clip(clip, |c| {
                    if on {
                        c.fill(place, theme.on.into());
                    }
                    laid.draw(c, place.center() - laid.size() / 2.0);
                    if across {
                        c.line(pos2(place.max.x, place.min.y), pos2(place.max.x, place.max.y), 1.0, rule);
                    } else {
                        c.line(pos2(place.min.x, place.max.y), pos2(place.max.x, place.max.y), 1.0, rule);
                    }
                    if hidden_before {
                        // there is something hidden here
                        let w = (3.0 * c.scale).round();
                        if across { c.line(place.left_top(), place.left_bottom(), w, theme.mute.into()) } else { c.line(place.left_top(), place.right_top(), w, theme.mute.into()) }
                    }
                });
            }
        }
        cx.canvas.fill(Rect::from_min_max(view.area.min, view.cells.min), chrome);
        cx.canvas.line(pos2(view.area.min.x, view.cells.min.y), pos2(view.area.max.x, view.cells.min.y), 1.0, Ink::from(theme.rule));
        cx.canvas.line(pos2(view.cells.min.x, view.area.min.y), pos2(view.cells.min.x, view.area.max.y), 1.0, Ink::from(theme.rule));
        let _ = accent;
    }

    // ------------------------------------------------------------ the field in the cell

    fn cell_editor(&mut self, ui: &mut Ui, cx: &mut Cx, view: &View, sizes: &Sizes) {
        let Some(e) = &self.editing else { return };
        if e.sheet != view.sheet {
            return;
        }
        let merged = self.merged().into_iter().find(|x| (x.row, x.column) == (e.row, e.column));
        let range = merged.map_or([e.row, e.column, e.row, e.column], |x| [x.row, x.column, x.row + x.height - 1, x.column + x.width - 1]);
        let Some((cell, clip)) = view.boxes(&self.m, sizes, range).into_iter().last() else { return };
        let style = self.m.get_cell_style(e.sheet, e.row, e.column).unwrap_or_default();
        let size = (style.font.sz as f32 * 4.0 / 3.0 * view.zoom).clamp(8.0, 60.0);
        let font = FontId::new(size, if style.font.b { theme::bold() } else { egui::FontFamily::Proportional });
        let room = (clip.max.x - cell.min.x).max(cell.width());
        let text = e.text.clone();
        let laid = ui.painter().layout(text, font.clone(), egui::Color32::BLACK, room - 8.0);
        let width = (laid.size().x + size + 8.0).clamp(cell.width() + 2.0, room.max(cell.width() + 2.0));
        let height = (laid.size().y + 4.0).max(cell.height() + 2.0);
        let place = Rect::from_min_size(cell.min - Vec2::splat(1.0), vec2(width, height));
        ui.painter().rect(place, 0, egui::Color32::WHITE, egui::Stroke::new(2.0, SELECT.egui()), egui::StrokeKind::Outside);
        self.field(ui, place, font, false);
        self.help_popup(ui, cx, place);
    }

    /// The field of the cell that is being typed in, in the cell or in the bar
    fn field(&mut self, ui: &mut Ui, place: Rect, font: FontId, in_bar: bool) {
        let Some(e) = &mut self.editing else { return };
        let id = if in_bar { edit::bar_field() } else { edit::cell_field() };
        let active = e.in_bar == in_bar;
        let mut action = None;
        if active {
            if e.focus || e.cursor.is_some() {
                e.place_cursor(ui);
            }
            if ui.memory(|m| m.has_focus(id)) {
                action = editor_keys(ui, e, &self.m);
            }
        }
        let ink = if in_bar { ui.visuals().text_color() } else { egui::Color32::BLACK };
        let mut colored = |ui: &Ui, text: &dyn egui::TextBuffer, width: f32| {
            let mut job = edit::job(text.as_str(), font.clone(), ink);
            job.wrap.max_width = width;
            ui.painter().layout_job(job)
        };
        let before = e.text.clone();
        let field = egui::TextEdit::multiline(&mut e.text)
            .id(id)
            .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(if in_bar { 6 } else { 3 }, if in_bar { 6 } else { 1 })))
            .desired_width(place.width())
            .desired_rows(1)
            .return_key(Some(egui::KeyboardShortcut::new(Modifiers::ALT, Key::Enter)))
            .lock_focus(true)
            // (more does not fit into a cell of Excel)
            .char_limit(32_767)
            .layouter(&mut colored);
        let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(place).id_salt(("field", in_bar)));
        if !in_bar {
            inside.visuals_mut().text_cursor.stroke.color = egui::Color32::BLACK;
        }
        inside.set_clip_rect(place.intersect(ui.clip_rect()));
        let r = inside.add(field);
        // (Escape is for us, too: it would only take the keyboard away)
        ui.memory_mut(|m| m.set_focus_lock_filter(id, egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true }));
        if r.gained_focus() && !active {
            e.in_bar = in_bar;
            e.typing = false;
        }
        if r.changed() && e.text != before {
            e.pick = None;
            let caret = e.caret(ui);
            e.update_help(&mut self.m, caret);
        }
        match action {
            Some(EditorAct::Finish(key, shift)) => self.finish_and(key, shift),
            Some(EditorAct::Cancel) => {
                let sheet = e.sheet;
                self.editing = None;
                let _ = self.m.set_selected_sheet(sheet);
            }
            Some(EditorAct::Help) => {
                let caret = e.caret(ui);
                e.update_help(&mut self.m, caret);
            }
            None => {}
        }
        // the field keeps the keyboard until something else is clicked
        if let Some(e) = &mut self.editing {
            if ui.memory(|m| m.focused()).is_none() && active {
                e.focus = true;
                ui.ctx().request_repaint();
            }
        }
    }

    fn help_popup(&mut self, ui: &mut Ui, cx: &mut Cx, below: Rect) {
        let Some(e) = &mut self.editing else { return };
        let Some(help) = &e.help else { return };
        let theme = cx.theme;
        let mut accept = None;
        egui::Area::new(egui::Id::unique("function help")).order(egui::Order::Foreground).fixed_pos(below.left_bottom() + vec2(0.0, 4.0)).constrain(true).show(ui.ctx(), |ui| {
            egui::Frame::popup(&ui.ctx().global_style()).show(ui, |ui| match help {
                Help::List { names, chosen, .. } => {
                    ui.spacing_mut().item_spacing = vec2(0.0, 1.0);
                    ui.set_width(300.0);
                    let first = chosen.saturating_sub(5).min(names.len().saturating_sub(8));
                    for (i, f) in names.iter().enumerate().skip(first).take(8) {
                        if crate::tools::menu_item(ui, f.name, i == *chosen).clicked() {
                            accept = Some(i);
                        }
                    }
                    if let Some(f) = names.get(*chosen) {
                        crate::tools::menu_line(ui);
                        ui.add(egui::Label::new(egui::RichText::new(f.about()).size(12.0).color(theme.mute)).wrap());
                    }
                }
                Help::Arguments { function, at } => {
                    ui.set_max_width(440.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        ui.label(egui::RichText::new(format!("{}(", function.name)).family(theme::bold()));
                        let last = function.arguments.len().saturating_sub(1);
                        for (i, a) in function.arguments.iter().enumerate() {
                            let here = i == *at || (*at > last && i == last);
                            let text = egui::RichText::new(*a);
                            ui.label(if here { text.family(theme::bold()).color(theme.accent) } else { text });
                            if i < last {
                                ui.label(", ");
                            }
                        }
                        ui.label(")");
                    });
                    ui.label(egui::RichText::new(function.about()).size(12.0).color(theme.mute));
                }
            });
        });
        if let Some(i) = accept {
            let caret = e.caret(ui);
            e.accept(caret, Some(i));
        }
    }
}

enum EditorAct {
    Finish(Key, bool),
    Cancel,
    /// The cursor has moved: other help
    Help,
}

/// Keys that mean something else than in other fields; they are taken away from it.
fn editor_keys(ui: &Ui, e: &mut Editing, m: &UserModel) -> Option<EditorAct> {
    let caret = e.caret(ui);
    let take = |modifiers: Modifiers, key: Key| crate::tools::take_key(ui, modifiers, key);
    if let Some(Help::List { names, chosen, .. }) = &mut e.help {
        if take(Modifiers::NONE, Key::ArrowDown) {
            *chosen = (*chosen + 1).min(names.len() - 1);
            return None;
        }
        if take(Modifiers::NONE, Key::ArrowUp) {
            *chosen = chosen.saturating_sub(1);
            return None;
        }
        if take(Modifiers::NONE, Key::Tab) {
            e.accept(caret, None);
            e.place_cursor(ui);
            return Some(EditorAct::Help);
        }
        if take(Modifiers::NONE, Key::Escape) {
            e.help = None;
            e.quiet = e.text.clone();
            return None;
        }
    }
    for shift in [false, true] {
        let modifiers = if shift { Modifiers::SHIFT } else { Modifiers::NONE };
        for key in [Key::Enter, Key::Tab] {
            if take(modifiers, key) {
                return Some(EditorAct::Finish(key, shift));
            }
        }
    }
    if take(Modifiers::NONE, Key::Escape) {
        return Some(EditorAct::Cancel);
    }
    if take(Modifiers::NONE, Key::F2) {
        e.typing = !e.typing;
    }
    if take(Modifiers::NONE, Key::F4) && edit::is_formula(&e.text) {
        let range = egui::TextEdit::load_state(ui.ctx(), e.field()).and_then(|s| s.cursor.char_range()).map_or((caret, caret), |r| {
            let r = r.as_sorted_char_range();
            (usize::from(r.start), usize::from(r.end))
        });
        e.cycle(m, range.0, range.1);
        e.pick = None;
        e.place_cursor(ui);
    }
    if e.typing {
        for (key, by) in [(Key::ArrowUp, (-1, 0)), (Key::ArrowDown, (1, 0)), (Key::ArrowLeft, (0, -1)), (Key::ArrowRight, (0, 1))] {
            for shift in [false, true] {
                if !take(if shift { Modifiers::SHIFT } else { Modifiers::NONE }, key) {
                    continue;
                }
                // in a formula the arrows pick a cell, if one can go there
                let again = e.pick.filter(|p| p.to == caret);
                if again.is_some() || e.wants_reference(caret) {
                    let sheet = m.get_selected_sheet();
                    let from = again.map_or((e.row, e.column), |p| p.focus);
                    let to = ((from.0 + by.0).clamp(1, LAST_ROW), (from.1 + by.1).clamp(1, LAST_COLUMN));
                    let anchor = again.filter(|_| shift).map_or(to, |p| p.anchor);
                    if again.is_none() {
                        e.pick = None;
                    }
                    e.refer(m, caret, sheet, anchor, to);
                    e.place_cursor(ui);
                    return None;
                }
                return Some(EditorAct::Finish(key, false));
            }
        }
    }
    let moved = [Key::ArrowLeft, Key::ArrowRight, Key::Home, Key::End].iter().any(|k| ui.input(|i| i.key_pressed(*k)));
    moved.then_some(EditorAct::Help)
}

/// A dashed frame
fn dashes(c: &mut crate::canvas::Canvas, r: Rect, color: Ink) {
    let w = (2.0 * c.scale).round().max(1.0);
    for (a, b) in [(r.left_top(), r.right_top()), (r.left_bottom(), r.right_bottom()), (r.left_top(), r.left_bottom()), (r.right_top(), r.right_bottom())] {
        let along = b - a;
        let length = along.length();
        let step = along / length.max(1.0);
        let mut at = 0.0;
        while at < length.min(6000.0) {
            c.line(a + step * at, a + step * (at + 5.0).min(length), w, color);
            at += 9.0;
        }
    }
}

impl Document for Workbook {
    fn kind(&self) -> Kind {
        Kind::Sheet
    }

    fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        self.poll();
        if let Some(e) = &mut self.editing {
            if e.sheet != self.m.get_selected_sheet() && !e.in_bar {
                // cells of another sheet are picked: its own is not seen, so the bar it is
                let caret = e.caret(ui);
                e.cursor.get_or_insert(caret);
                (e.in_bar, e.focus) = (true, true);
            }
        }
        let id = self.sheet_id();
        if self.origin.info.pages.iter().any(|p| p.sheet_id == id && p.drawings) && !self.told.contains(&id) {
            self.told.push(id);
            cx.notes.say(t().sheet_drawings);
        }
        let keys = cx.keys && self.dialog.is_none();
        self.toolbar(ui, cx);
        self.formula_bar(ui, cx);
        self.find_bar(ui, cx);
        self.tabs(ui, cx);
        self.cells(ui, cx, keys);
        self.dialogs(ui, cx);
        self.poll();
    }

    fn goes_on_composing(&mut self) -> bool {
        std::mem::take(&mut self.composing)
    }

    fn dirty(&self) -> bool {
        self.changed || self.editing.as_ref().is_some_and(|e| e.text != e.was)
    }
    fn version(&self) -> u64 {
        self.version
    }
    fn mark_saved(&mut self) {
        self.poll();
        self.changed = false;
    }
    fn mark_unsaved(&mut self) {
        self.changed = true;
    }
    fn commit(&mut self) -> Result<(), String> {
        self.finish_editing()
    }
    fn build(&mut self, ending: &str) -> anyhow::Result<Built> {
        self.origin.build(&self.m, ending)
    }
    fn prepare_print(&mut self, name: &str, engine: &mut crate::text::TextEngine) -> Result<(), &'static str> {
        self.look_at_rows((1, self.used(self.sheet()).0), engine);
        self.printing = print::Setup::of(self, name).filter(|s| !s.is_empty());
        self.printing.as_ref().map(|_| ()).ok_or(t().nothing_to_print)
    }
    fn print_options(&mut self, ui: &mut Ui, icons: &mut crate::icons::Icons) {
        if let Some(mut setup) = self.printing.take() {
            setup.options(self, ui, icons);
            self.printing = Some(setup);
        }
    }
    fn sheets(&mut self, engine: &mut crate::text::TextEngine) -> Vec<Vec2> {
        self.print_sheets(engine)
    }
    fn paint_sheet(&mut self, number: usize, canvas: &mut crate::canvas::Canvas, engine: &mut crate::text::TextEngine) {
        self.paint_page(number, canvas, engine);
    }
    fn find(&mut self, replace: bool) {
        if self.finish_editing().is_err() {
            return;
        }
        match &mut self.find {
            Some(bar) => bar.focus(replace),
            None => self.find = Some(FindBar::open(String::new(), replace)),
        }
    }
    /// A cell such as `B3`, the head of a column (`B:`) or row (`3:`), or the `handle`
    fn place_of(&mut self, name: &str, _engine: &mut crate::text::TextEngine) -> Option<Rect> {
        let (view, sizes) = (self.view.as_ref()?, &self.sizes());
        if name == "handle" {
            return self.handle(view, sizes);
        }
        if let Some(head) = name.strip_suffix(':') {
            let line = |lines: &[grid::Line], name: &dyn Fn(i32) -> String| lines.iter().find(|l| name(l.index) == head).copied();
            if let Some(l) = line(&view.columns, &grid::column_name) {
                return Some(Rect::from_min_max(pos2(l.at, view.area.min.y), pos2(l.at + l.size, view.cells.min.y)));
            }
            let l = line(&view.rows, &|i| i.to_string())?;
            return Some(Rect::from_min_max(pos2(view.area.min.x, l.at), pos2(view.cells.min.x, l.at + l.size)));
        }
        let (row, column) = grid::parse_cell(name)?;
        view.boxes(&self.m, sizes, [row, column, row, column]).last().map(|b| b.0)
    }
    fn work(&mut self, tools: &mut Tools) -> bool {
        if let Some(clip) = self.to_clipboard.take() {
            tools.host.set_clip(&clip);
        }
        match self.follow.take() {
            Some(ironcalc_base::types::Link::External { target, .. }) => tools.host.open_link(&target),
            Some(ironcalc_base::types::Link::Internal { location, .. }) => self.go_to(&location),
            None => {}
        }
        match self.todo.take() {
            Some(Todo::Paste { values }) => {
                let clip = tools.host.clip();
                self.paste(&clip, values);
                true
            }
            None => false,
        }
    }
}
