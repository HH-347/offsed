//! offsed: read, find-and-replace and mail-merge Word, PowerPoint and Excel
//! files while keeping their formatting. Used by the `offsed` command-line
//! tool and by the web app (compiled to WebAssembly).

pub mod docx;
pub mod ooxml;
pub mod pptx;
pub mod text;
pub mod xlsx;
pub mod xml;

use anyhow::{Context, Result, bail};
use regex::{Regex, RegexBuilder};
use std::collections::{BTreeSet, HashMap};
#[cfg(feature = "tables")]
use std::io::Cursor;
use std::sync::LazyLock;

pub use ooxml::{Bundle, Kind, Package};
pub use text::Hit;

/// A piece of visible text and where it is, e.g. `slide3` or `Sheet1!B2`.
#[derive(Debug, Clone, PartialEq)]
pub struct TextItem {
    pub at: String,
    pub text: String,
}

/// `{{ column }}` placeholders used by mail merge.
pub static PLACEHOLDER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\{\{\s*([^{}]+?)\s*\}\}").unwrap());

/// Build the find function for a search-and-replace.
/// With `regex`, `replace` may use `$1` / `${name}` for capture groups.
pub fn replace_finder(
    find: &str,
    replace: &str,
    regex: bool,
    ignore_case: bool,
) -> Result<impl Fn(&str) -> Vec<Hit> + use<>> {
    if find.is_empty() {
        bail!("the text to find is empty");
    }
    let pat = if regex {
        find.to_string()
    } else {
        regex::escape(find)
    };
    let re = RegexBuilder::new(&pat)
        .case_insensitive(ignore_case)
        .build()
        .context("invalid pattern")?;
    let replace = replace.to_string();
    Ok(move |s: &str| -> Vec<Hit> {
        re.captures_iter(s)
            .map(|c| {
                let m = c.get(0).unwrap();
                let mut out = String::new();
                if regex {
                    c.expand(&replace, &mut out);
                } else {
                    out.push_str(&replace);
                }
                (m.start(), m.end(), out)
            })
            .collect()
    })
}

/// Build the find function that fills `{{column}}` placeholders from one row.
/// Placeholders without a matching column are left as they are.
pub fn fill_finder(row: &HashMap<String, String>) -> impl Fn(&str) -> Vec<Hit> + '_ {
    move |s: &str| -> Vec<Hit> {
        PLACEHOLDER
            .captures_iter(s)
            .filter_map(|c| {
                let m = c.get(0).unwrap();
                row.get(&c[1]).map(|v| (m.start(), m.end(), v.clone()))
            })
            .collect()
    }
}

/// Apply `finder` to every text part. Returns the changed parts and the number of replacements.
pub fn edit(
    pkg: &Package,
    masters: bool,
    finder: &dyn Fn(&str) -> Vec<Hit>,
) -> Result<(HashMap<String, Vec<u8>>, usize)> {
    let mut changed = HashMap::new();
    let mut count = 0;
    for part in pkg.text_parts(masters) {
        let xml = pkg.read(&part)?;
        let (new, n) = text::rewrite(&xml, finder).with_context(|| format!("in {part}"))?;
        count += n;
        if let Some(new) = new {
            changed.insert(part, new);
        }
    }
    Ok((changed, count))
}

/// Like [`edit`], but returns the whole new file (the original bytes if nothing matched).
pub fn edit_to_bytes(
    pkg: &Package,
    masters: bool,
    finder: &dyn Fn(&str) -> Vec<Hit>,
) -> Result<(Vec<u8>, usize)> {
    let (changed, count) = edit(pkg, masters, finder)?;
    Ok((pkg.to_bytes(&changed)?, count))
}

/// The paragraphs exactly as `replace` and `fill` see them (one item per paragraph,
/// table cell, shape line or Excel string), labelled by part, e.g. `slide2`.
pub fn paragraphs(pkg: &Package, masters: bool) -> Result<Vec<TextItem>> {
    let mut out = Vec::new();
    for part in pkg.text_parts(masters) {
        let xml = pkg.read(&part)?;
        let at = part_label(&part);
        for g in text::scan(&xml).with_context(|| format!("in {part}"))? {
            let t = text::joined(&g);
            if !t.trim().is_empty() {
                out.push(TextItem {
                    at: at.clone(),
                    text: t,
                });
            }
        }
    }
    Ok(out)
}

/// All visible text, for reading. Excel cells come with their address (`Sheet1!B2`)
/// and show numbers and dates too; everything else is labelled by part.
#[cfg(feature = "tables")]
pub fn dump(pkg: &Package, masters: bool) -> Result<Vec<TextItem>> {
    let mut out = Vec::new();
    if pkg.kind == Kind::Excel {
        for (sheet, range) in excel_ranges(pkg.bytes())? {
            let (r0, c0) = range.start().unwrap_or((0, 0));
            for (r, c, v) in range.cells() {
                let s = cell_text(v);
                if !s.is_empty() {
                    let at = format!("{sheet}!{}{}", col_name(c0 + c as u32), r0 as usize + r + 1);
                    out.push(TextItem { at, text: s });
                }
            }
        }
    }
    for item in paragraphs(pkg, masters)? {
        // Excel cells were listed above; only shapes and charts remain.
        if pkg.kind == Kind::Excel && (item.at == "sharedStrings" || item.at.starts_with("sheet")) {
            continue;
        }
        out.push(item);
    }
    Ok(out)
}

/// Placeholder names found in a template, e.g. `name` for `{{name}}`.
pub fn placeholders(pkg: &Package, masters: bool) -> Result<BTreeSet<String>> {
    let mut found = BTreeSet::new();
    for item in paragraphs(pkg, masters)? {
        for c in PLACEHOLDER.captures_iter(&item.text) {
            found.insert(c[1].to_string());
        }
    }
    Ok(found)
}

/// Replace every match in `text` with its replacement.
pub fn apply(text: &str, hits: &[Hit]) -> String {
    let mut out = String::with_capacity(text.len());
    let mut cur = 0;
    for (s, e, rep) in hits {
        out.push_str(&text[cur..*s]);
        out.push_str(rep);
        cur = *e;
    }
    out.push_str(&text[cur..]);
    out
}

/// A table of mail-merge data: column names and rows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Table {
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

impl Table {
    /// Row `i` as column -> value, plus `_n` (the row number, starting at 1).
    pub fn row_map(&self, i: usize) -> HashMap<String, String> {
        let mut m: HashMap<String, String> = self
            .headers
            .iter()
            .cloned()
            .zip(self.rows[i].iter().cloned())
            .collect();
        for h in &self.headers {
            m.entry(h.clone()).or_default();
        }
        m.insert("_n".into(), (i + 1).to_string());
        m
    }
}

/// Read mail-merge data from CSV, tab-separated text (as copied from Excel)
/// or an Excel workbook (first sheet). The first row holds the column names.
#[cfg(feature = "tables")]
pub fn read_table(data: &[u8]) -> Result<Table> {
    if ooxml::is_zip(data) {
        let ranges = excel_ranges(data).context("could not read the workbook")?;
        let Some((_, range)) = ranges.into_iter().next() else {
            bail!("the workbook has no sheets");
        };
        let mut rows: Vec<Vec<String>> = range
            .rows()
            .map(|r| r.iter().map(cell_text).collect())
            .filter(|r: &Vec<String>| r.iter().any(|v| !v.trim().is_empty()))
            .collect();
        if rows.is_empty() {
            bail!("the first sheet is empty");
        }
        let headers = rows
            .remove(0)
            .into_iter()
            .map(|h| h.trim().to_string())
            .collect();
        return Ok(Table { headers, rows });
    }
    let text = std::str::from_utf8(data)
        .context("the table is not UTF-8 text; if it came from Excel, save it as \"CSV UTF-8\"")?;
    parse_table(text)
}

/// Parse CSV or tab-separated text. The delimiter is detected from the first line.
pub fn parse_table(text: &str) -> Result<Table> {
    let text = text.trim_start_matches('\u{feff}');
    let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
    let delim = if first.contains('\t') {
        b'\t'
    } else if first.matches(';').count() > first.matches(',').count() {
        b';'
    } else {
        b','
    };
    let mut rdr = csv::ReaderBuilder::new()
        .delimiter(delim)
        .flexible(true)
        .has_headers(false)
        .from_reader(text.as_bytes());
    let mut rows: Vec<Vec<String>> = Vec::new();
    for rec in rdr.records() {
        let rec = rec.context("could not read the table")?;
        let row: Vec<String> = rec.iter().map(str::to_string).collect();
        if row.iter().any(|v| !v.trim().is_empty()) {
            rows.push(row);
        }
    }
    if rows.is_empty() {
        bail!("the table is empty");
    }
    let headers = rows
        .remove(0)
        .into_iter()
        .map(|h| h.trim().to_string())
        .collect();
    Ok(Table { headers, rows })
}

/// Fill `{{column}}` placeholders in a file-name pattern from one row.
pub fn fill_text(pattern: &str, row: &HashMap<String, String>) -> String {
    PLACEHOLDER
        .replace_all(pattern, |c: &regex::Captures| {
            row.get(&c[1]).cloned().unwrap_or_else(|| c[0].to_string())
        })
        .into_owned()
}

/// Make a string safe to use as a file name on Windows, macOS and Linux.
pub fn safe_name(s: &str) -> String {
    let s: String = s
        .chars()
        .map(|c| {
            if "<>:\"/\\|?*".contains(c) || c.is_control() {
                '_'
            } else {
                c
            }
        })
        .collect();
    let s = s.trim().trim_end_matches('.').to_string();
    if s.is_empty() { "untitled".into() } else { s }
}

/// A short label for a part, e.g. `ppt/slides/slide3.xml` -> `slide3`.
pub fn part_label(part: &str) -> String {
    part.trim_end_matches(".xml")
        .rsplit('/')
        .next()
        .unwrap_or(part)
        .to_string()
}

#[cfg(feature = "tables")]
fn col_name(mut c: u32) -> String {
    let mut s = Vec::new();
    loop {
        s.push(b'A' + (c % 26) as u8);
        if c < 26 {
            break;
        }
        c = c / 26 - 1;
    }
    s.reverse();
    String::from_utf8(s).unwrap()
}

#[cfg(feature = "tables")]
fn cell_text(v: &calamine::Data) -> String {
    match v {
        calamine::Data::DateTime(dt) if dt.is_datetime() => {
            let (y, mo, d, h, mi, s, _) = dt.to_ymd_hms_milli();
            if (h, mi, s) == (0, 0, 0) {
                format!("{y:04}-{mo:02}-{d:02}")
            } else {
                format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02}")
            }
        }
        other => other.to_string(),
    }
}

/// Every sheet of a workbook with its used cell range.
#[cfg(feature = "tables")]
fn excel_ranges(data: &[u8]) -> Result<Vec<(String, calamine::Range<calamine::Data>)>> {
    use calamine::Reader;
    let mut wb = calamine::open_workbook_auto_from_rs(Cursor::new(data.to_vec()))?;
    let mut out = Vec::new();
    for sheet in wb.sheet_names() {
        let range = wb.worksheet_range(&sheet)?;
        out.push((sheet, range));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_from_csv_tsv_and_semicolons() {
        let t = parse_table("\u{feff}name,date\nAlice,1 May\n\n\"Tan, Bob\",2 May\n").unwrap();
        assert_eq!(t.headers, vec!["name", "date"]);
        assert_eq!(
            t.rows,
            vec![vec!["Alice", "1 May"], vec!["Tan, Bob", "2 May"]]
        );
        let t = parse_table("姓名\t桌号\n陈小明\t5\n").unwrap();
        assert_eq!(t.headers, vec!["姓名", "桌号"]);
        assert_eq!(t.row_map(0)["桌号"], "5");
        assert_eq!(t.row_map(0)["_n"], "1");
        let t = parse_table("a;b\n1;2\n").unwrap();
        assert_eq!(t.rows[0], vec!["1", "2"]);
    }

    #[test]
    fn short_rows_get_empty_values() {
        let t = parse_table("name,table\nAlice\n").unwrap();
        assert_eq!(t.row_map(0)["table"], "");
    }

    #[test]
    fn names_and_patterns() {
        let row: HashMap<String, String> = [("name".to_string(), "Bob / Jr".to_string())].into();
        assert_eq!(
            safe_name(&fill_text("{{ name }} invite", &row)),
            "Bob _ Jr invite"
        );
        assert_eq!(fill_text("{{missing}}", &row), "{{missing}}");
        assert_eq!(safe_name("  ..  "), "untitled");
        assert_eq!(col_name(0), "A");
        assert_eq!(col_name(27), "AB");
    }

    #[test]
    fn finders() {
        let f = replace_finder("acme", "Globex", false, true).unwrap();
        assert_eq!(
            apply("ACME and acme", &f("ACME and acme")),
            "Globex and Globex"
        );
        let f = replace_finder(r"(\d{4})-(\d\d)", "$2/$1", true, false).unwrap();
        assert_eq!(apply("on 2027-03", &f("on 2027-03")), "on 03/2027");
        assert!(replace_finder("", "x", false, false).is_err());
        assert!(replace_finder("(", "x", true, false).is_err());
    }
}
