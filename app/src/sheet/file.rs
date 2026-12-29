//! Workbooks from files and back. The engine works on the cells. It does not know
//! charts, pictures, drop-down lists and much else, so the file as it was opened is
//! kept, and saving puts only what changed into it (`src/xlsx` in the core).

use super::csv;
use crate::app::Built;
use anyhow::{Context, Result, anyhow};
use ironcalc_base::expressions::types::Area;
use ironcalc_base::types::DateSystem;
use ironcalc_base::{Model, UserModel};
use offsed::xlsx::Info;
use serde_json::json;

/// What is needed to write a CSV file again
struct TextFile {
    encoding: csv::Encoding,
    mark: bool,
    sep: char,
    newline: &'static str,
    rows: Vec<Vec<String>>,
    /// What the cells showed when it was opened
    shown: Vec<Vec<String>>,
}

/// The file of a workbook as it was opened
pub struct Origin {
    pub bytes: Vec<u8>,
    pub info: Info,
    title: String,
    text: Option<TextFile>,
    /// What the engine makes of the file without any change, and its sheets
    before: Option<(Vec<u8>, serde_json::Value)>,
}

fn problem(e: impl std::fmt::Display) -> anyhow::Error {
    anyhow!("{e}")
}

/// Makes a model with the time zone and the way to write dates of this computer.
fn with_region<T>(make: impl Fn(&str, &str) -> std::result::Result<T, String>) -> Result<T> {
    // (the engine calls the two ways to write a date after countries)
    let locale = if crate::host::region().day_first { "en-GB" } else { "en" };
    // (without its feature `full` the engine knows two time zones: UTC, and this one)
    make(locale, "local").map_err(problem)
}

fn read(bytes: &[u8], title: &str, info: &Info) -> Result<UserModel<'static>> {
    let bytes = offsed::xlsx::for_engine(bytes)?;
    let mut model: Model<'static> = with_region(|locale, zone| ironcalc::import::load_from_xlsx_bytes(&bytes, title, locale, zone, "en").map_err(|e| e.to_string()))?;
    // files written by other programs may not hold the results of their formulas
    if !model.is_evaluated() {
        model.evaluate();
    }
    let mut m = UserModel::from_model(model);
    m.leave_row_heights();
    m.load_filters(serde_json::from_value(serde_json::to_value(&info.filters)?)?);
    Ok(m)
}

fn to_xlsx(m: &UserModel) -> Result<Vec<u8>> {
    let out = std::io::Cursor::new(Vec::new());
    Ok(ironcalc::export::save_xlsx_to_writer(m.get_model(), out).map_err(problem)?.into_inner())
}

/// A workbook with nothing in it
fn empty(title: &str) -> Result<UserModel<'static>> {
    // (the engine wants a name that lives as long as the program)
    let title: &'static str = Box::leak(title.to_string().into_boxed_str());
    let mut model = with_region(|locale, zone| {
        let locale: &'static str = if locale == "en" { "en" } else { "en-GB" };
        let zone: &'static str = Box::leak(zone.to_string().into_boxed_str());
        Model::new_empty(title, locale, zone, "en")
    })?;
    // the font Excel starts with
    if let Some(font) = model.workbook.styles.fonts.first_mut() {
        font.name = if crate::i18n::chinese() { "等线" } else { "Calibri" }.into();
        font.sz = 11;
        font.scheme = ironcalc_base::types::FontScheme::None;
    }
    let mut m = UserModel::from_model(model);
    m.leave_row_heights();
    // by itself it has a way of its own to count days before March 1900
    m.set_date_system(DateSystem::Excel1900);
    Ok(m)
}

/// What the cells of a sheet show, row by row, each up to its last value, and how many
/// columns the sheet has
fn values(m: &UserModel, sheet: u32) -> Result<(Vec<Vec<String>>, usize)> {
    let (last, width) = m.get_used_area(sheet).map_err(problem)?;
    let mut rows = vec![Vec::new(); last as usize];
    for (r, c) in m.cells_in(&Area { sheet, row: 1, column: 1, width, height: last }).map_err(problem)? {
        let text = m.get_formatted_cell_value(sheet, r, c).map_err(problem)?;
        if !text.is_empty() {
            let row: &mut Vec<String> = &mut rows[r as usize - 1];
            row.resize(c as usize - 1, String::new());
            row.push(text);
        }
    }
    Ok((rows, width as usize))
}

impl Origin {
    pub fn open(bytes: Vec<u8>, title: &str) -> Result<(UserModel<'static>, Origin)> {
        let info = offsed::xlsx::info(&bytes)?;
        let mut m = read(&bytes, title, &info)?;
        let _ = m.set_selected_sheet(info.active as u32);
        Ok((m, Origin { bytes, info, title: title.into(), text: None, before: None }))
    }

    /// A new workbook counts as an empty file that was opened: saving is always the same.
    pub fn blank(title: &str) -> Result<(UserModel<'static>, Origin)> {
        Origin::open(to_xlsx(&empty(title)?)?, title)
    }

    /// A CSV file becomes a workbook; what is needed to write it again is kept.
    pub fn csv(bytes: &[u8], title: &str) -> Result<(UserModel<'static>, Origin)> {
        let d = csv::decode(bytes);
        let sep = csv::separator(&d.text);
        let rows = csv::parse(&d.text, sep);
        let mut filled = empty(title)?;
        let typed: Vec<Vec<String>> = rows.iter().map(|r| r.iter().map(|v| csv::typed(v)).collect()).collect();
        let start = Area { sheet: 0, row: 1, column: 1, width: 1, height: 1 };
        filled.paste_csv_string(&start, &csv::write(&typed, '\t', "\n")).map_err(problem)?;
        // columns as wide as what is in them, within reason
        let wide = |s: &str| s.chars().map(|c| if c > '\u{2e80}' { 2 } else { 1 }).sum::<usize>();
        let count = rows.iter().map(Vec::len).max().unwrap_or(0).min(super::grid::LAST_COLUMN as usize);
        for c in 0..count {
            let longest = rows.iter().take(200).filter_map(|r| r.get(c)).map(|v| wide(v)).max().unwrap_or(0);
            let characters = (longest as f64 + 1.7).clamp(8.71, 42.0);
            let _ = filled.set_columns_width(0, c as i32 + 1, c as i32 + 1, characters * ironcalc_base::COLUMN_WIDTH_FACTOR);
        }
        // (opened again, so that Undo does not empty the sheet)
        let (m, mut origin) = Origin::open(to_xlsx(&filled)?, title)?;
        let newline = if d.text.contains("\r\n") { "\r\n" } else { "\n" };
        origin.text = Some(TextFile { encoding: d.encoding, mark: d.mark, sep, newline, rows, shown: values(&m, 0)?.0 });
        Ok((m, origin))
    }

    /// The file as it is now, for a name with this ending
    pub fn build(&mut self, m: &UserModel, ending: &str) -> Result<Built> {
        if ending == "csv" || ending == "tsv" {
            return self.build_text(m, ending);
        }
        let now = to_xlsx(m)?;
        match self.merged(m, &now, ending) {
            Ok(bytes) => Ok(Built { bytes, missing: None }),
            Err(e) => Ok(Built { bytes: offsed::ooxml::retarget(now, ending)?, missing: Some(format!("{e:#}")) }),
        }
    }

    fn merged(&mut self, m: &UserModel, now: &[u8], ending: &str) -> Result<Vec<u8>> {
        if self.before.is_none() {
            let was = read(&self.bytes, &self.title, &self.info)?;
            self.before = Some((to_xlsx(&was)?, serde_json::to_value(was.get_worksheets_properties())?));
        }
        let (before, sheets) = self.before.as_ref().context("no copy")?;
        let after = m.get_worksheets_properties();
        let filters: Vec<_> = (0..after.len()).map(|i| m.get_filters(i as u32).unwrap_or_default()).collect();
        let info = json!({
            "changes": m.get_structural_changes(),
            "before": sheets,
            "after": after,
            "filters": filters,
            "opened": self.info.active,
            "active": m.get_selected_sheet(),
        });
        offsed::xlsx::merge(&self.bytes, before, now, &info.to_string(), ending)
    }

    /// The sheet that is shown as CSV. Rows of the file that nobody touched are
    /// written as they were, with the zeros at the end of "3.10".
    fn build_text(&self, m: &UserModel, ending: &str) -> Result<Built> {
        let own = TextFile { encoding: csv::Encoding::Utf8, mark: true, sep: ',', newline: "\r\n", rows: Vec::new(), shown: Vec::new() };
        let t = self.text.as_ref().unwrap_or(&own);
        let sep = if ending == "tsv" { '\t' } else { t.sep };
        let (rows, width) = values(m, m.get_selected_sheet())?;
        let mut text = String::new();
        for (r, now) in rows.into_iter().enumerate() {
            let (Some(was), Some(file)) = (t.shown.get(r), t.rows.get(r)) else {
                csv::write_row(&mut text, &now, width, sep, t.newline);
                continue;
            };
            if file.len() <= width && now == *was {
                csv::write_row(&mut text, file, 0, sep, t.newline);
                continue;
            }
            let as_in_file = |(c, v): (usize, String)| if was.get(c).map_or(v.is_empty(), |w| *w == v) { file.get(c).cloned().unwrap_or(v) } else { v };
            csv::write_row(&mut text, &now.into_iter().enumerate().map(as_in_file).collect::<Vec<_>>(), width, sep, t.newline);
        }
        Ok(Built { bytes: csv::encode(&text, t.encoding, t.mark), missing: None })
    }
}
