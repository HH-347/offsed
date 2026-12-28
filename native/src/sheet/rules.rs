//! Filters and sorting. The engine keeps the rule of a filter as text (JSON of
//! [`Rule`]) and moves and undoes filters; which rows to hide is worked out here.

use super::grid::{LAST_COLUMN, LAST_ROW};
use ironcalc_base::expressions::types::Area;
use ironcalc_base::filters::{Filter, FilterColumn};
use ironcalc_base::{CellContent, ContentKind, UserModel};
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Op {
    Equal,
    NotEqual,
    GreaterThan,
    GreaterThanOrEqual,
    LessThan,
    LessThanOrEqual,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Condition {
    pub op: Op,
    /// A number, or a text in which * and ? are wildcards
    pub value: String,
}

/// What a filter lets through
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    /// The texts that are shown
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blanks: Option<bool>,
    /// Dates that are shown: a year, or a year and a month, or a day
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dates: Option<Vec<Vec<i32>>>,
    /// Or conditions; `and` if both have to be met
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conditions: Option<Vec<Condition>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub and: Option<bool>,
    /// A kind of rule that is kept, but not understood
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub other: Option<String>,
    /// The column's number in the file, as long as the rule is the file's own
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<u32>,
}

/// The year, month and day of a date in a cell
pub fn day_of(serial: f64) -> [i32; 3] {
    // day 60 is the 29th of February 1900, which was not
    let days = serial.floor() as i64 + i64::from(serial < 60.0);
    // from days since 1970 to a date, after Howard Hinnant
    let z = days - 25_569 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    [year as i32, month as i32, (doy - (153 * mp + 2) / 5 + 1) as i32]
}

/// Does a text look like a pattern in which * is anything and ? any character?
pub fn like(pattern: &str, text: &str) -> bool {
    fn at(p: &[char], t: &[char]) -> bool {
        match p.first() {
            None => t.is_empty(),
            Some('*') => (0..=t.len()).any(|i| at(&p[1..], &t[i..])),
            Some('?') => !t.is_empty() && at(&p[1..], &t[1..]),
            // ~ makes the wildcard after it an ordinary character
            Some('~') if p.len() > 1 => t.first() == Some(&p[1]) && at(&p[2..], &t[1..]),
            Some(c) => t.first() == Some(c) && at(&p[1..], &t[1..]),
        }
    }
    let chars = |s: &str| s.to_lowercase().chars().collect::<Vec<_>>();
    at(&chars(pattern), &chars(text))
}

fn is_number(cell: &CellContent) -> bool {
    matches!(cell.kind, ContentKind::Number | ContentKind::Date)
}

fn meets(c: &Condition, cell: &CellContent) -> bool {
    if let Ok(wanted) = c.value.trim().parse::<f64>() {
        let number = is_number(cell);
        return match c.op {
            Op::Equal => if number { cell.number == wanted } else { cell.text == c.value },
            Op::NotEqual => if number { cell.number != wanted } else { cell.text != c.value },
            Op::GreaterThan => number && cell.number > wanted,
            Op::GreaterThanOrEqual => number && cell.number >= wanted,
            Op::LessThan => number && cell.number < wanted,
            Op::LessThanOrEqual => number && cell.number <= wanted,
        };
    }
    if matches!(c.op, Op::Equal | Op::NotEqual) {
        return like(&c.value, &cell.text) == (c.op == Op::Equal);
    }
    if cell.kind != ContentKind::Text {
        return false;
    }
    let order = compare_text(&cell.text, &c.value, false);
    match c.op {
        Op::GreaterThan => order.is_gt(),
        Op::GreaterThanOrEqual => order.is_ge(),
        Op::LessThan => order.is_lt(),
        _ => order.is_le(),
    }
}

impl Rule {
    pub fn read(column: &FilterColumn) -> Rule {
        serde_json::from_str(&column.rule).unwrap_or_else(|_| Rule { other: Some(String::new()), ..Rule::default() })
    }

    /// Is a cell let through? Not for rules that are not understood
    pub fn passes(&self, cell: &CellContent) -> bool {
        if let Some(conditions) = &self.conditions {
            return if self.and == Some(true) { conditions.iter().all(|c| meets(c, cell)) } else { conditions.iter().any(|c| meets(c, cell)) };
        }
        if cell.kind == ContentKind::Empty || cell.text.is_empty() {
            return self.blanks == Some(true);
        }
        if let (ContentKind::Date, Some(dates)) = (cell.kind, &self.dates) {
            let day = day_of(cell.number);
            if dates.iter().any(|d| d.iter().zip(day).all(|(a, b)| *a == b)) {
                return true;
            }
        }
        let text = cell.text.to_lowercase();
        self.values.as_ref().is_some_and(|v| v.iter().any(|v| v.to_lowercase() == text))
    }

    /// The rule that lets exactly these through
    pub fn of(chosen: &[&Choice]) -> Rule {
        let mut rule = Rule { values: Some(Vec::new()), blanks: Some(false), ..Rule::default() };
        for c in chosen {
            if c.text.is_empty() {
                rule.blanks = Some(true);
            } else if c.cell.kind == ContentKind::Date {
                rule.dates.get_or_insert_default().push(day_of(c.cell.number).to_vec());
            } else {
                rule.values.get_or_insert_default().push(c.text.clone());
            }
        }
        rule
    }
}

fn contents(m: &UserModel, sheet: u32, f: &Filter, column: i32) -> Vec<CellContent> {
    if f.row2 > f.row1 { m.get_column_contents(sheet, column, f.row1 + 1, f.row2).unwrap_or_default() } else { Vec::new() }
}

/// For every row under the names of the columns: do the rules let it through?
fn passing(m: &UserModel, sheet: u32, f: &Filter, columns: &[FilterColumn]) -> Vec<bool> {
    let mut pass = vec![true; (f.row2 - f.row1).max(0) as usize];
    for column in columns {
        let rule = Rule::read(column);
        if rule.other.is_some() {
            continue;
        }
        for (i, cell) in contents(m, sheet, f, column.column).iter().enumerate() {
            pass[i] &= rule.passes(cell);
        }
    }
    pass
}

/// The rows a filter is to hide once `columns` are its rules
pub fn rows_to_hide(m: &UserModel, sheet: u32, f: &Filter, columns: &[FilterColumn]) -> Vec<i32> {
    let pass = passing(m, sheet, f, columns);
    // A rule that is not understood hides what is hidden although the others would
    // let it through.
    let other = columns.iter().any(|c| Rule::read(c).other.is_some());
    let before = other.then(|| passing(m, sheet, f, &f.columns));
    let row = |i: usize| f.row1 + 1 + i as i32;
    let hidden = |i: usize| m.get_row_height(sheet, row(i)).is_ok_and(|h| h == 0.0);
    (0..pass.len()).filter(|i| !pass[*i] || before.as_ref().is_some_and(|b| b[*i]) && hidden(*i)).map(row).collect()
}

/// One of the texts of a column, to choose in a filter
#[derive(Clone, Debug)]
pub struct Choice {
    /// What the cells show; empty for the blank ones
    pub text: String,
    pub count: usize,
    pub cell: CellContent,
    pub on: bool,
}

/// What there is to choose from in a column: the texts of the rows the other columns show
pub fn choices(m: &UserModel, sheet: u32, f: &Filter, column: i32) -> Vec<Choice> {
    let others: Vec<FilterColumn> = f.columns.iter().filter(|c| c.column != column).cloned().collect();
    let own = f.columns.iter().find(|c| c.column == column).map(Rule::read);
    let pass = passing(m, sheet, f, &others);
    let mut places: HashMap<String, usize> = HashMap::new();
    let mut list: Vec<Choice> = Vec::new();
    for (cell, _) in contents(m, sheet, f, column).into_iter().zip(pass).filter(|(_, p)| *p) {
        let text = if cell.kind == ContentKind::Empty { String::new() } else { cell.text.clone() };
        let place = *places.entry(text.to_lowercase()).or_insert_with(|| {
            let on = own.as_ref().is_none_or(|r| r.other.is_some() || r.passes(&cell));
            list.push(Choice { text, count: 0, cell, on });
            list.len() - 1
        });
        list[place].count += 1;
    }
    let cells: Vec<&CellContent> = list.iter().map(|c| &c.cell).collect();
    order_of(&cells, false).into_iter().map(|i| list[i].clone()).collect()
}

/// Changes the rule of a column, or takes it away
pub fn set_rule(m: &mut UserModel, sheet: u32, f: &Filter, column: i32, rule: Option<Rule>) -> Result<(), String> {
    let mut columns: Vec<FilterColumn> = f.columns.iter().filter(|c| c.column != column).cloned().collect();
    if let Some(rule) = rule {
        columns.push(FilterColumn { column, rule: serde_json::to_string(&rule).map_err(|e| e.to_string())? });
    }
    let hidden = rows_to_hide(m, sheet, f, &columns);
    m.set_filter(sheet, f.table.clone(), Some(Filter { columns, from_file: false, ..f.clone() }), &hidden)
}

// ---------------------------------------------------------------- sorting

fn is_han(c: char) -> bool {
    matches!(c, '\u{2e80}'..='\u{2fdf}' | '\u{3005}' | '\u{3007}' | '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{3ffff}')
}

/// Compares text the way Excel does: without regard to case, and Chinese by its sound
#[cfg(windows)]
fn compare_text(a: &str, b: &str, chinese: bool) -> Ordering {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CompareStringEx(locale: *const u16, flags: u32, a: *const u16, a_len: i32, b: *const u16, b_len: i32, version: *const u8, reserved: *const u8, handle: isize) -> i32;
    }
    const IGNORE_CASE: u32 = 1;
    let wide = |s: &str| s.encode_utf16().collect::<Vec<u16>>();
    let name = wide("zh-CN\0");
    let (x, y) = (wide(a), wide(b));
    let locale = if chinese { name.as_ptr() } else { std::ptr::null() };
    match unsafe { CompareStringEx(locale, IGNORE_CASE, x.as_ptr(), x.len() as i32, y.as_ptr(), y.len() as i32, std::ptr::null(), std::ptr::null(), 0) } {
        1 => Ordering::Less,
        3 => Ordering::Greater,
        _ => Ordering::Equal,
    }
}
#[cfg(not(windows))]
fn compare_text(a: &str, b: &str, _chinese: bool) -> Ordering {
    // The common characters of GBK are in the order of their sounds.
    let key = |s: &str| super::csv::encode(&s.to_lowercase(), super::csv::Encoding::Gbk, false);
    key(a).cmp(&key(b))
}

/// The order of cells: the place of the one that comes first, and so on
pub fn order_of(cells: &[&CellContent], descending: bool) -> Vec<usize> {
    let han = |s: &str| s.chars().any(is_han);
    let chinese = cells.iter().any(|c| c.kind == ContentKind::Text && han(&c.text));
    let texts = |a: &str, b: &str| {
        let first = |s: &str| s.chars().next().is_some_and(is_han);
        first(a).cmp(&first(b)).then_with(|| compare_text(a, b, chinese))
    };
    // numbers, then text, then FALSE and TRUE, then errors; blank cells last in both directions
    let rank = |c: &CellContent| match c.kind {
        ContentKind::Number | ContentKind::Date => 0,
        ContentKind::Text => 1,
        ContentKind::Boolean => 2,
        ContentKind::Error => 3,
        ContentKind::Empty => 4,
    };
    let compare = |a: &CellContent, b: &CellContent| {
        if a.kind == ContentKind::Empty || b.kind == ContentKind::Empty {
            return (a.kind == ContentKind::Empty).cmp(&(b.kind == ContentKind::Empty));
        }
        let order = rank(a).cmp(&rank(b)).then_with(|| if a.kind == ContentKind::Text { texts(&a.text, &b.text) } else { a.number.total_cmp(&b.number) });
        if descending { order.reverse() } else { order }
    };
    let mut order: Vec<usize> = (0..cells.len()).collect();
    order.sort_by(|a, b| compare(cells[*a], cells[*b]));
    order
}

/// Sorts the rows of an area. Hidden rows stay where they are, as in Excel.
pub fn sort(m: &mut UserModel, area: &Area, column: i32, descending: bool) -> Result<(), String> {
    if area.height < 2 {
        return Ok(());
    }
    let cells = m.get_column_contents(area.sheet, column, area.row, area.row + area.height - 1)?;
    let seen: Vec<usize> = (0..cells.len()).filter(|i| m.get_row_height(area.sheet, area.row + *i as i32).is_ok_and(|h| h > 0.0)).collect();
    let mut order: Vec<i32> = (0..cells.len() as i32).collect();
    let sorted = order_of(&seen.iter().map(|i| &cells[*i]).collect::<Vec<_>>(), descending);
    for (to, from) in sorted.into_iter().enumerate() {
        order[seen[to]] = seen[from] as i32;
    }
    m.reorder_rows(area, &order)
}

/// Is the first row the names of the columns? It is if it is all text and what is
/// under it is not, or if it looks different.
pub fn has_header(m: &UserModel, area: &Area) -> bool {
    if area.height < 2 {
        return false;
    }
    let mut different = false;
    for c in area.column..area.column + area.width {
        let Ok(cells) = m.get_column_contents(area.sheet, c, area.row, area.row + 1) else { return false };
        let [first, second] = &cells[..] else { return false };
        if !matches!(first.kind, ContentKind::Text | ContentKind::Empty) {
            return false;
        }
        different |= first.kind == ContentKind::Text && !matches!(second.kind, ContentKind::Text | ContentKind::Empty);
        if let (Ok(a), Ok(b)) = (m.get_cell_style(area.sheet, area.row, c), m.get_cell_style(area.sheet, area.row + 1, c)) {
            different |= a.font.b != b.font.b || a.fill.color != b.fill.color;
        }
    }
    different
}

/// What a button for a whole table works on: the selection, or if only a cell or a
/// column is selected, the filled cells around it
pub fn table_around(m: &UserModel) -> Option<Area> {
    let v = m.get_selected_view();
    let [r1, c1, r2, c2] = v.range;
    let whole = r2 - r1 + 1 >= LAST_ROW || c2 - c1 + 1 >= LAST_COLUMN;
    if !whole && r2 > r1 && c2 > c1 {
        return Some(Area { sheet: v.sheet, row: r1, column: c1, width: c2 - c1 + 1, height: r2 - r1 + 1 });
    }
    if whole {
        // a whole column: its first filled cell shows where the table is
        let (last_row, last_column) = m.get_used_area(v.sheet).ok()?;
        for r in r1..=r2.min(last_row) {
            for c in c1..=c2.min(last_column) {
                if m.get_formatted_cell_value(v.sheet, r, c).is_ok_and(|t| !t.is_empty()) {
                    return m.get_region(v.sheet, r, c).ok();
                }
            }
        }
    }
    m.get_region(v.sheet, v.row, v.column).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cell(kind: ContentKind, number: f64, text: &str) -> CellContent {
        CellContent { kind, number, text: text.into() }
    }
    fn text(s: &str) -> CellContent {
        cell(ContentKind::Text, 0.0, s)
    }

    #[test]
    fn days() {
        assert_eq!(day_of(1.0), [1900, 1, 1]);
        assert_eq!(day_of(59.0), [1900, 2, 28]);
        assert_eq!(day_of(61.0), [1900, 3, 1]);
        assert_eq!(day_of(46_384.75), [2026, 12, 28]);
        assert_eq!(day_of(45_351.0), [2024, 2, 29]);
    }

    #[test]
    fn wildcards() {
        assert!(like("a*", "Apple") && like("?pple", "apple") && like("*", "") && like("50~%*", "50% off") && like("a~*b", "a*b"));
        assert!(!like("a~*b", "axb") && !like("?", "") && !like("ab", "abc"));
    }

    #[test]
    fn rules_let_through() {
        let rule: Rule = serde_json::from_str(r#"{"values":["Tea"],"blanks":true,"dates":[[2026,12]]}"#).unwrap();
        assert!(rule.passes(&text("tea")) && rule.passes(&cell(ContentKind::Empty, 0.0, "")) && rule.passes(&cell(ContentKind::Date, 46_384.0, "28/12/2026")));
        assert!(!rule.passes(&text("coffee")) && !rule.passes(&cell(ContentKind::Date, 46_300.0, "x")));
        let both: Rule = serde_json::from_str(r#"{"conditions":[{"op":"greaterThan","value":"3"},{"op":"lessThanOrEqual","value":"9"}],"and":true}"#).unwrap();
        let n = |v| cell(ContentKind::Number, v, "");
        assert!(both.passes(&n(4.0)) && both.passes(&n(9.0)) && !both.passes(&n(3.0)) && !both.passes(&text("5")));
        assert_eq!(serde_json::to_string(&both).unwrap(), r#"{"conditions":[{"op":"greaterThan","value":"3"},{"op":"lessThanOrEqual","value":"9"}],"and":true}"#);
    }

    #[test]
    fn sorts_like_excel() {
        let cells = [text("b"), cell(ContentKind::Empty, 0.0, ""), text("张"), cell(ContentKind::Number, 10.0, "10"), text("A"), cell(ContentKind::Boolean, 1.0, "TRUE"), cell(ContentKind::Number, 9.0, "9"), text("李")];
        let all: Vec<&CellContent> = cells.iter().collect();
        let show = |o: Vec<usize>| o.into_iter().map(|i| cells[i].text.as_str()).collect::<Vec<_>>().join(" ");
        assert_eq!(show(order_of(&all, false)), "9 10 A b 李 张 TRUE ");
        assert_eq!(show(order_of(&all, true)), "TRUE 张 李 b A 10 9 ");
    }
}
