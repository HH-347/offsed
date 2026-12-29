//! Typing in a cell: formulas with coloured references, picking cells with the
//! mouse, and help with functions.

use super::grid::{LAST_COLUMN, LAST_ROW, column_name};
use crate::canvas::Ink;
use egui::text::{CCursor, CCursorRange, LayoutJob, TextFormat};
use egui::{Color32, FontId, Id, Ui};
use ironcalc_base::UserModel;
use ironcalc_base::expressions::lexer::util::get_tokens;
use ironcalc_base::expressions::parser::ExpectedTokens;
use ironcalc_base::expressions::token::TokenType;
use ironcalc_base::expressions::utils::quote_name;

pub struct Editing {
    pub sheet: u32,
    pub row: i32,
    pub column: i32,
    pub text: String,
    pub was: String,
    /// It was started by typing: the arrow keys end it
    pub typing: bool,
    /// In the bar above the cells, not in the cell
    pub in_bar: bool,
    /// The reference that is being picked: where it is in the text, and from which
    /// cell to which one it goes
    pub pick: Option<Pick>,
    /// Where the cursor has to go, in characters
    pub cursor: Option<usize>,
    pub focus: bool,
    pub help: Option<Help>,
    /// The list of functions was closed for this text
    pub quiet: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pick {
    pub from: usize,
    pub to: usize,
    pub sheet: u32,
    pub anchor: (i32, i32),
    pub focus: (i32, i32),
}

pub enum Help {
    /// Functions that start like this, and which of them is chosen
    List { start: usize, names: Vec<&'static Function>, chosen: usize },
    /// The function whose arguments are being typed
    Arguments { function: &'static Function, at: usize },
}

pub struct Function {
    pub name: &'static str,
    pub arguments: Vec<&'static str>,
    english: &'static str,
    chinese: &'static str,
}

impl Function {
    pub fn about(&self) -> &'static str {
        if crate::i18n::chinese() && !self.chinese.is_empty() { self.chinese } else { self.english }
    }
}

pub fn functions() -> &'static [Function] {
    static TEXT: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    static LIST: std::sync::OnceLock<Vec<Function>> = std::sync::OnceLock::new();
    LIST.get_or_init(|| {
        let line = |l: &'static str| {
            let mut parts = l.split('|');
            Some(Function {
                name: parts.next()?,
                arguments: parts.next()?.split(',').filter(|a| !a.is_empty()).collect(),
                english: parts.next()?,
                chinese: parts.next()?,
            })
        };
        TEXT.get_or_init(|| crate::tools::packed!("functions.txt")).lines().filter_map(line).collect()
    })
}

/// Colours for the references of a formula, in the text and around the cells
const COLORS: [u32; 7] = [0x2e6be6, 0xc4362b, 0x8a3fc0, 0x1f8a4c, 0xb8650a, 0xc22d86, 0x0b7f93];

/// A reference in a formula: where it is in the text, in characters, and its cells
#[derive(Clone, Debug, PartialEq)]
pub struct Reference {
    pub from: usize,
    pub to: usize,
    pub sheet: Option<String>,
    pub range: [i32; 4],
    pub color: Ink,
}

pub fn is_formula(text: &str) -> bool {
    text.starts_with('=')
}

pub fn references(text: &str) -> Vec<Reference> {
    let Some(body) = text.strip_prefix('=') else { return Vec::new() };
    let mut found: Vec<Reference> = Vec::new();
    for t in get_tokens(body) {
        let (sheet, range) = match t.token {
            TokenType::Reference { sheet, row, column, .. } => (sheet, [row, column, row, column]),
            TokenType::Range { sheet, left, right } => {
                let (r1, r2) = (left.row.min(right.row), left.row.max(right.row));
                let (c1, c2) = (left.column.min(right.column), left.column.max(right.column));
                (sheet, [r1, c1, r2, c2])
            }
            _ => continue,
        };
        // the same cells have the same colour
        let color = match found.iter().find(|r| r.sheet == sheet && r.range == range) {
            Some(r) => r.color,
            None => {
                let mut different: Vec<Ink> = Vec::new();
                for r in &found {
                    if !different.contains(&r.color) {
                        different.push(r.color);
                    }
                }
                Ink::rgb(COLORS[different.len() % COLORS.len()])
            }
        };
        found.push(Reference { from: t.start as usize + 1, to: t.end as usize + 1, sheet, range, color });
    }
    found
}

/// The text of a cell with its references in colour
pub fn job(text: &str, font: FontId, ink: Color32) -> LayoutJob {
    let plain = TextFormat::simple(font.clone(), ink);
    let mut job = LayoutJob::default();
    let chars: Vec<char> = text.chars().collect();
    let mut at = 0;
    for r in references(text) {
        let (from, to) = (r.from.clamp(at, chars.len()), r.to.clamp(at, chars.len()));
        job.append(&chars[at..from].iter().collect::<String>(), 0.0, plain.clone());
        // (a space before a reference belongs to it for the engine, not for people)
        job.append(&chars[from..to].iter().collect::<String>(), 0.0, TextFormat::simple(font.clone(), r.color.egui()));
        at = to;
    }
    job.append(&chars[at..].iter().collect::<String>(), 0.0, plain);
    job
}

pub fn name_of(range: [i32; 4]) -> String {
    let [r1, c1, r2, c2] = range;
    if (r1, c1) == (r2, c2) {
        return format!("{}{r1}", column_name(c1));
    }
    if r1 == 1 && r2 == LAST_ROW {
        return format!("{}:{}", column_name(c1), column_name(c2));
    }
    if c1 == 1 && c2 == LAST_COLUMN {
        return format!("{r1}:{r2}");
    }
    format!("{}{r1}:{}{r2}", column_name(c1), column_name(c2))
}

impl Editing {
    pub fn new(m: &UserModel, text: Option<&str>, in_bar: bool) -> Editing {
        let (sheet, row, column) = m.get_selected_cell();
        let was = m.get_cell_content_to_edit(sheet, row, column).unwrap_or_default();
        let typing = text.is_some();
        let text = text.map_or_else(|| was.clone(), str::to_string);
        let cursor = Some(text.chars().count());
        Editing { sheet, row, column, text, was, typing, in_bar, pick: None, cursor: if in_bar { None } else { cursor }, focus: true, help: None, quiet: String::new() }
    }

    pub fn field(&self) -> Id {
        if self.in_bar { bar_field() } else { cell_field() }
    }

    /// Where the cursor is, in characters
    pub fn caret(&self, ui: &Ui) -> usize {
        let state = egui::TextEdit::load_state(ui.ctx(), self.field());
        state.and_then(|s| s.cursor.char_range()).map_or(self.text.chars().count(), |r| usize::from(r.primary.index)).min(self.text.chars().count())
    }

    /// Can a reference go where the cursor is?
    pub fn wants_reference(&self, caret: usize) -> bool {
        if !is_formula(&self.text) {
            return false;
        }
        let before = self.text.chars().take(caret).collect::<String>();
        before.trim_end().ends_with(['=', '(', ',', ';', '+', '-', '*', '/', '^', '&', '<', '>', ':', '{'])
    }

    /// Puts a reference where the cursor is, or in place of the one picked before.
    pub fn refer(&mut self, m: &UserModel, caret: usize, sheet: u32, anchor: (i32, i32), focus: (i32, i32)) {
        let (from, to) = self.pick.map_or((caret, caret), |p| (p.from, p.to));
        let range = [anchor.0.min(focus.0), anchor.1.min(focus.1), anchor.0.max(focus.0), anchor.1.max(focus.1)];
        let mut name = name_of(range);
        if sheet != self.sheet {
            if let Some(s) = m.get_worksheets_properties().get(sheet as usize) {
                name = format!("{}!{name}", quote_name(&s.name));
            }
        }
        let chars: Vec<char> = self.text.chars().collect();
        let length = name.chars().count();
        self.text = chars[..from].iter().chain(&name.chars().collect::<Vec<_>>()).chain(&chars[to.min(chars.len())..]).collect();
        self.pick = Some(Pick { from, to: from + length, sheet, anchor, focus });
        self.cursor = Some(from + length);
        self.focus = true;
    }

    /// `A1`, `$A$1`, `A$1`, `$A1`: the next way to write the reference at the cursor
    pub fn cycle(&mut self, m: &UserModel, from: usize, to: usize) {
        if let Ok((text, _, end)) = m.cycle_reference(&self.text, from, to) {
            self.text = text;
            self.cursor = Some(end.max(0) as usize);
            self.focus = true;
        }
    }

    pub fn update_help(&mut self, m: &mut UserModel, caret: usize) {
        let chosen = match &self.help {
            Some(Help::List { chosen, names, .. }) => names.get(*chosen).map(|f| f.name),
            _ => None,
        };
        self.help = None;
        if !is_formula(&self.text) || caret == 0 || self.quiet == self.text {
            return;
        }
        let Ok(c) = m.formula_completion(self.sheet, self.row, self.column, &self.text, caret) else { return };
        for e in &c.expecting {
            if let ExpectedTokens::Argument(name, at) = e {
                if let Some(function) = functions().iter().find(|f| f.name.eq_ignore_ascii_case(name)) {
                    self.help = Some(Help::Arguments { function, at: (*at as usize).saturating_sub(1) });
                    return;
                }
            }
        }
        for e in &c.expecting {
            if let ExpectedTokens::FunctionName(start) = e {
                let start = start.to_uppercase();
                if start.is_empty() {
                    continue;
                }
                let names: Vec<&'static Function> = functions().iter().filter(|f| f.name.starts_with(&start)).collect();
                if !names.is_empty() {
                    let chosen = chosen.and_then(|c| names.iter().position(|f| f.name == c)).unwrap_or(0);
                    self.help = Some(Help::List { start: c.replace_from + 1, names, chosen });
                    return;
                }
            }
        }
    }

    /// Writes the function that is chosen in the list.
    pub fn accept(&mut self, caret: usize, which: Option<usize>) {
        let Some(Help::List { start, names, chosen }) = self.help.take() else { return };
        let Some(function) = names.get(which.unwrap_or(chosen)) else { return };
        let chars: Vec<char> = self.text.chars().collect();
        let start = start.min(caret);
        let before: String = chars[..start].iter().collect();
        let after: String = chars[caret.min(chars.len())..].iter().collect();
        let open = if after.starts_with('(') { "" } else { "(" };
        self.text = format!("{before}{}{open}{after}", function.name);
        self.cursor = Some(start + function.name.len() + 1);
        self.focus = true;
    }

    /// Moves the cursor where it has to be, before the field is shown.
    pub fn place_cursor(&mut self, ui: &Ui) {
        let id = self.field();
        if std::mem::take(&mut self.focus) {
            ui.memory_mut(|m| m.request_focus(id));
        }
        if let Some(at) = self.cursor.take() {
            let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            state.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(at))));
            state.store(ui.ctx(), id);
        }
    }
}

pub fn cell_field() -> Id {
    Id::unique("sheet cell")
}
pub fn bar_field() -> Id {
    Id::unique("sheet bar")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_references() {
        let r = references("=SUM(A1:B3)+c5*Sheet2!D4-A1:B3");
        let ranges: Vec<_> = r.iter().map(|r| (r.range, r.sheet.clone())).collect();
        assert_eq!(ranges, [([1, 1, 3, 2], None), ([5, 3, 5, 3], None), ([4, 4, 4, 4], Some("Sheet2".into())), ([1, 1, 3, 2], None)]);
        assert_eq!(r[0].color, r[3].color);
        assert_eq!((r[0].from, r[0].to), (5, 10));
        assert!(references("A1").is_empty());
        assert_eq!(job("=A1+1", FontId::proportional(10.0), Color32::BLACK).text, "=A1+1");
    }

    #[test]
    fn names() {
        assert_eq!(name_of([1, 1, 1, 1]), "A1");
        assert_eq!(name_of([2, 2, 4, 3]), "B2:C4");
        assert_eq!(name_of([1, 2, LAST_ROW, 3]), "B:C");
        assert_eq!(name_of([3, 1, 4, LAST_COLUMN]), "3:4");
        assert!(functions().len() > 400 && functions().iter().any(|f| f.name == "XLOOKUP" && f.arguments.len() == 6));
    }
}
