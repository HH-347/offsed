//! A sheet on paper: which cells go on which page, with the rows that are repeated, and
//! the header and footer of the file.

use super::Workbook;
use super::grid::{Blocks, Line, Painter, Texts, View, column_width, row_height};
use crate::canvas::{Canvas, Ink};
use crate::i18n::{fill, t};
use crate::icons::Icons;
use crate::paper::PAPERS;
use crate::text::{FALLBACK, Look, TextEngine};
use crate::tools::chooser;
use egui::{Rect, Ui, Vec2, pos2, vec2};
use std::rc::Rc;

/// Pixels of the screen in points of the paper
const POINT: f32 = 0.75;

pub struct Setup {
    /// The name of the file, for headers
    file: String,
    sheet: u32,
    name: String,
    /// First row and column, last row and column
    areas: Vec<[i32; 4]>,
    /// Rows that are on top of every page
    top: (i32, i32),
    repeat: bool,
    landscape: bool,
    paper: usize,
    /// Shrunk to be one page wide
    fit: bool,
    scale: f32,
    /// Left, right, top, bottom, in points
    margins: [f32; 4],
    centered: bool,
    grid_lines: bool,
    header: String,
    footer: String,
    drawings: bool,
    pages: Vec<SheetPage>,
    /// What the pages were worked out for: paper, landscape, shrunk, repeated
    pages_of: Option<(usize, bool, bool, bool)>,
}

/// (pages below and beside each other share their columns and rows)
struct SheetPage {
    rows: Rc<[Line]>,
    columns: Rc<[Line]>,
    zoom: f32,
}

/// `Sheet!$A$1:$G$24,Sheet!$A$30:$G$40` as areas
fn areas_of(formula: &str) -> Vec<[i32; 4]> {
    // (the name of a sheet can have commas in it: what counts is after the last "!")
    let mut out = Vec::new();
    for part in formula.split(',') {
        let part = part.rsplit('!').next().unwrap_or(part);
        let (a, b) = part.split_once(':').unwrap_or((part, part));
        if let (Some(a), Some(b)) = (super::grid::parse_cell(a), super::grid::parse_cell(b)) {
            out.push([a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)]);
        }
    }
    out
}
/// `Sheet!$1:$2` as rows
fn rows_of(formula: &str) -> Option<(i32, i32)> {
    formula.split(',').find_map(|part| {
        let part = part.rsplit('!').next()?.replace('$', "");
        let (a, b) = part.split_once(':')?;
        Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
    })
}

/// Excel's codes for headers and footers: what is on the left, in the middle and on the
/// right. `&P` is the page, `&A` the sheet, and so on.
fn margin_text(code: &str, page: usize, pages: usize, sheet: &str, file: &str) -> [String; 3] {
    let mut out: [String; 3] = Default::default();
    let mut at = 1;
    let mut chars = code.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '&' {
            out[at].push(c);
            continue;
        }
        let Some(c) = chars.next() else { break };
        match c.to_ascii_uppercase() {
            'L' => at = 0,
            'C' => at = 1,
            'R' => at = 2,
            'P' => out[at] += &page.to_string(),
            'N' => out[at] += &pages.to_string(),
            'D' => out[at] += &crate::word::Day::today().shown(),
            'T' => {
                let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64) + crate::host::offset();
                out[at] += &format!("{}:{:02}", s.rem_euclid(86400) / 3600, s.rem_euclid(3600) / 60);
            }
            'F' => out[at] += file,
            'A' => out[at] += sheet,
            '&' => out[at].push('&'),
            // the font, the size and the colour are left out
            '"' => while chars.next().is_some_and(|c| c != '"') {},
            'K' => {
                chars.nth(5);
            }
            '0'..='9' => while chars.next_if(char::is_ascii_digit).is_some() {},
            _ => {}
        }
    }
    out
}

impl Setup {
    /// What is printed, and how, as the file has it
    pub fn of(book: &Workbook, file: &str) -> Option<Setup> {
        let (m, sheet) = (&book.m, book.sheet());
        let props = m.get_worksheets_properties().into_iter().nth(sheet as usize)?;
        let page = book.origin.info.pages.iter().find(|p| p.sheet_id == props.sheet_id).cloned().unwrap_or_default();
        let named = |n: &str| m.get_defined_name_list().into_iter().find(|d| d.scope == Some(sheet) && d.name.eq_ignore_ascii_case(n)).map(|d| d.formula).unwrap_or_default();
        let (last_row, last_column) = m.get_used_area(sheet).ok()?;
        let mut areas: Vec<[i32; 4]> = areas_of(&named("_xlnm.Print_Area")).into_iter().map(|[a, b, c, d]| [a, b, c.min(last_row.max(a)), d.min(last_column.max(b))]).collect();
        if areas.is_empty() && last_row > 0 && last_column > 0 {
            areas.push([1, 1, last_row, last_column]);
        }
        let titles = rows_of(&named("_xlnm.Print_Titles"));
        let sizes = &book.sizes();
        let wide = |a: &[i32; 4]| (a[1]..=a[3]).map(|c| column_width(m, sizes, sheet, c)).sum::<f32>() * POINT;
        let inch = page.margins.unwrap_or([0.7, 0.7, 0.75, 0.75]);
        let margins = inch.map(|v| (v as f32 * 72.0).clamp(0.0, 170.0));
        let usual = if crate::host::region().inches { 1 } else { 9 };
        let number = page.paper.filter(|p| PAPERS.iter().any(|x| x.0 == *p)).unwrap_or(usual);
        let first = areas.first().map_or(1, |a| a[0]);
        Some(Setup {
            file: file.into(),
            sheet,
            name: props.name,
            top: titles.unwrap_or((first, first)),
            repeat: titles.is_some() || m.get_frozen_rows_count(sheet).unwrap_or(0) > 0,
            landscape: page.landscape.unwrap_or_else(|| areas.iter().any(|a| wide(a) > (595.3 - 100.8) * 1.6)),
            paper: PAPERS.iter().position(|p| p.0 == number).unwrap_or(0),
            fit: page.fit_width.is_some_and(|n| n > 0) || page.scale.is_none_or(|s| s == 100),
            scale: page.scale.unwrap_or(100).clamp(10, 400) as f32 / 100.0,
            margins,
            centered: page.centered,
            grid_lines: page.grid_lines,
            header: page.header,
            footer: page.footer,
            drawings: page.drawings,
            areas,
            pages: Vec::new(),
            pages_of: None,
        })
    }
    pub fn is_empty(&self) -> bool {
        self.areas.is_empty()
    }
    fn chosen(&self) -> (usize, bool, bool, bool) {
        (self.paper, self.landscape, self.fit, self.repeat)
    }

    fn paper(&self) -> Vec2 {
        let (_, _, w, h) = PAPERS[self.paper];
        if self.landscape { vec2(h, w) } else { vec2(w, h) }
    }
    /// The part of a page for cells
    fn room(&self) -> Vec2 {
        let [left, right, top, bottom] = self.margins;
        (self.paper() - vec2(left + right, top + bottom)).max(vec2(72.0, 72.0))
    }

    /// Works out which rows and columns are on which page.
    fn pages(&mut self, book: &Workbook) {
        self.pages_of = Some(self.chosen());
        let (m, sheet, sizes, room) = (&book.m, self.sheet, &book.sizes(), self.room());
        self.pages.clear();
        for [r1, c1, r2, c2] in self.areas.clone() {
            let widths: Vec<(i32, f32)> = (c1..=c2).map(|c| (c, column_width(m, sizes, sheet, c) * POINT)).filter(|c| c.1 > 0.0).collect();
            let total: f32 = widths.iter().map(|c| c.1).sum();
            if total <= 0.0 {
                continue;
            }
            // (smaller than that nobody can read it: then it is several pages wide after all)
            let zoom = if self.fit { (room.x / total).clamp(0.1, 1.0) } else { self.scale };
            let heights: Vec<(i32, f32)> = (r1..=r2).map(|r| (r, row_height(m, sizes, sheet, r) * POINT * zoom)).filter(|r| r.1 > 0.0).collect();
            let repeated: Vec<(i32, f32)> = if self.repeat && self.top.0 <= r2 { (self.top.0..=self.top.1.min(self.top.0 + 40)).map(|r| (r, row_height(m, sizes, sheet, r) * POINT * zoom)).filter(|r| r.1 > 0.0).collect() } else { Vec::new() };
            let head: f32 = repeated.iter().map(|r| r.1).sum();
            // (heading rows that would fill the page are not repeated)
            let (repeated, head) = if head < room.y * 0.6 { (repeated, head) } else { (Vec::new(), 0.0) };

            // columns that do not fit go on pages of their own
            let mut across: Vec<Vec<(i32, f32)>> = vec![Vec::new()];
            let mut x = 0.0;
            for (c, w) in widths {
                let w = w * zoom;
                if x > 0.0 && x + w > room.x + 0.5 {
                    across.push(Vec::new());
                    x = 0.0;
                }
                x += w;
                across.last_mut().expect("there is one").push((c, w));
            }
            let mut down: Vec<Vec<(i32, f32)>> = vec![Vec::new()];
            let mut y = 0.0;
            for (r, h) in heights {
                if y > 0.0 && y + h > room.y + 0.5 {
                    // (on a page that begins with the heading rows themselves they are there already)
                    down.push(if r > self.top.1 { repeated.clone() } else { Vec::new() });
                    y = if r > self.top.1 { head } else { 0.0 };
                }
                y += h;
                down.last_mut().expect("there is one").push((r, h));
            }
            let lines = |list: &[(i32, f32)], from: f32| {
                let mut at = from;
                list.iter()
                    .map(|(index, size)| {
                        let line = Line { index: *index, at, size: *size };
                        at += size;
                        line
                    })
                    .collect::<Rc<[Line]>>()
            };
            // first all that is below each other, as Excel does
            let down: Vec<_> = down.iter().map(|rows| lines(rows, self.margins[2])).collect();
            for columns in &across {
                let wide: f32 = columns.iter().map(|c| c.1).sum();
                let left = self.margins[0] + if self.centered { ((room.x - wide) / 2.0).max(0.0) } else { 0.0 };
                let columns = lines(columns, left);
                self.pages.extend(down.iter().map(|rows| SheetPage { rows: rows.clone(), columns: columns.clone(), zoom: zoom * POINT }));
            }
        }
    }

    pub fn options(&mut self, book: &Workbook, ui: &mut Ui, icons: &mut Icons) {
        let theme = crate::theme::Theme::of(ui.ctx());
        let half = (ui.available_width() - 16.0) / 2.0;
        let label = |ui: &mut Ui, text: &str| ui.label(egui::RichText::new(text).color(theme.mute));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            ui.vertical(|ui| {
                label(ui, t().paper);
                let names: Vec<String> = PAPERS.iter().map(|p| p.1.to_string()).collect();
                if let Some(i) = chooser(ui, icons, "print paper", t().paper, half, &names[self.paper], &names) {
                    self.paper = i;
                }
            });
            ui.vertical(|ui| {
                label(ui, t().orientation);
                let ways = [t().portrait.to_string(), t().landscape.to_string()];
                if let Some(i) = chooser(ui, icons, "print way", t().orientation, half, &ways[usize::from(self.landscape)], &ways) {
                    self.landscape = i == 1;
                }
            });
        });
        ui.add_space(10.0);
        ui.checkbox(&mut self.fit, t().fit_width);
        let rows = if self.top.0 == self.top.1 { self.top.0.to_string() } else { format!("{}–{}", self.top.0, self.top.1) };
        ui.checkbox(&mut self.repeat, fill(t().repeat_top, &[&rows]));
        if self.pages_of != Some(self.chosen()) {
            self.pages(book);
        }
        ui.add_space(4.0);
        ui.label(egui::RichText::new(fill(t().pages, &[&self.pages.len()])).color(theme.mute));
        if self.drawings {
            ui.add_space(4.0);
            ui.label(egui::RichText::new(t().no_charts).color(theme.mute));
        }
    }
}

impl Workbook {
    pub(super) fn print_sheets(&mut self, engine: &mut TextEngine) -> Vec<Vec2> {
        let Some(mut setup) = self.printing.take() else { return Vec::new() };
        let last = setup.areas.iter().map(|a| a[2]).max().unwrap_or(0);
        self.look_at_rows((1, last), engine);
        setup.pages(self);
        let sheets = vec![setup.paper(); setup.pages.len()];
        self.printing = Some(setup);
        sheets
    }

    pub(super) fn paint_page(&mut self, number: usize, canvas: &mut Canvas, engine: &mut TextEngine) {
        let Some(setup) = self.printing.take() else { return };
        let (paper, pages) = (setup.paper(), setup.pages.len());
        if let Some(p) = setup.pages.get(number) {
            let all = Rect::from_min_size(egui::Pos2::ZERO, paper);
            let view = View { sheet: setup.sheet, zoom: p.zoom, area: all, cells: all, rows: Vec::new(), columns: Vec::new(), frozen_rows: 0, frozen_columns: 0, split: egui::Pos2::ZERO };
            let end = |l: &[Line]| l.last().map_or(0.0, |l| l.at + l.size);
            let area = Rect::from_min_max(pos2(p.columns[0].at, p.rows[0].at), pos2(end(&p.columns), end(&p.rows)));
            let merged = self.m.get_merged_cells(setup.sheet).unwrap_or_default();
            let sizes = &self.sizes();
            let (mut texts, mut blocks) = (Texts::default(), Blocks::default());
            // (lines along the edge are half outside)
            let clip = area.expand(1.5);
            canvas.clip(clip, |canvas| {
                Painter { m: &self.m, sizes, merged: &merged, texts: &mut texts, blocks: &mut blocks, version: 0, grid_lines: setup.grid_lines, without: None }.cells(&view, &p.rows, &p.columns, clip, canvas, engine);
            });
            let [left, right, top, bottom] = setup.margins;
            for (code, y) in [(&setup.header, top / 2.0), (&setup.footer, paper.y - bottom / 2.0)] {
                for (i, text) in margin_text(code, number + 1, pages, &setup.name, &setup.file).iter().enumerate() {
                    if text.trim().is_empty() {
                        continue;
                    }
                    let words = engine.line(text.trim(), &Look::new(FALLBACK, 9.0, Ink::BLACK));
                    let size = words.size();
                    let x = match i {
                        0 => left,
                        1 => (paper.x - size.x) / 2.0,
                        _ => paper.x - right - size.x,
                    };
                    words.draw(canvas, pos2(x, y - size.y / 2.0));
                }
            }
        }
        self.printing = Some(setup);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_what_names_say() {
        assert_eq!(areas_of("Sheet1!$A$1:$G$24,Sheet1!$A$30:$G$40"), [[1, 1, 24, 7], [30, 1, 40, 7]]);
        assert_eq!(areas_of("'a,b'!$B$2"), [[2, 2, 2, 2]]);
        assert_eq!((rows_of("Sheet1!$A:$B,Sheet1!$1:$2"), rows_of("Sheet1!$A:$B")), (Some((1, 2)), None));
    }

    #[test]
    fn reads_headers() {
        let all = margin_text("&L&\"Arial,Bold\"&12Report&CPage &P of &N&R&A && &F", 2, 9, "Data", "x.xlsx");
        assert_eq!(all, ["Report", "Page 2 of 9", "Data & x.xlsx"]);
        assert_eq!(margin_text("plain", 1, 1, "", ""), ["", "plain", ""]);
    }
}
