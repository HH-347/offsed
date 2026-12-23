//! Filters: the buttons on the names of the columns, and what was chosen there.
//!
//! The engine only knows that rows are hidden. The page shows the buttons and
//! works out the rows; here the filters of a file are read for it, and written
//! when a person changed them.

use super::refs::{Area, cell_name};
use super::{Px, split_prefix};
use crate::xml::{El, Node};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// A filter, as the engine keeps it for the page. `row1` has the names of the
/// columns.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Filter {
    /// the number the file gives the sheet
    pub sheet_id: u32,
    /// the table it belongs to; none if it is the sheet's own
    #[serde(default)]
    pub table: Option<String>,
    pub row1: u32,
    pub column1: u32,
    pub row2: u32,
    pub column2: u32,
    pub columns: Vec<Column>,
    /// the buttons are there
    pub shown: bool,
    /// nobody changed it since the file was opened
    pub from_file: bool,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Column {
    pub column: u32,
    /// what lets a row through, as JSON (see `rule`)
    pub rule: String,
}

fn local(e: &El) -> &str {
    split_prefix(&e.name).1
}

fn on(e: &El, k: &str) -> bool {
    matches!(e.attr(k), Some("1" | "true"))
}

fn column_id(e: &El) -> Option<u32> {
    e.attr("colId")?.parse().ok()
}

/// What a `<filterColumn>` lets through:
/// `values`, `blanks` and `dates` (year, month, day) for a list,
/// `conditions` (and `and`) for one or two conditions, or `other` for a kind the
/// page does not know. `file` is the column's number in the file.
fn rule(e: &El) -> Option<Value> {
    let what = e.elements().find(|c| local(c) != "extLst")?;
    let mut r = match local(what) {
        "filters" => {
            let mut values = Vec::new();
            let mut dates: Vec<Vec<u32>> = Vec::new();
            for f in what.elements() {
                match local(f) {
                    "filter" => values.push(f.attr("val").unwrap_or_default().to_string()),
                    "dateGroupItem" => dates.push(
                        ["year", "month", "day"]
                            .iter()
                            .map_while(|k| f.attr(k)?.parse().ok())
                            .collect(),
                    ),
                    _ => {}
                }
            }
            json!({"values": values, "blanks": on(what, "blank"), "dates": dates})
        }
        "customFilters" => {
            let conditions: Vec<Value> = what
                .elements()
                .filter(|c| local(c) == "customFilter")
                .map(|c| {
                    json!({
                        "op": c.attr("operator").unwrap_or("equal"),
                        "value": c.attr("val").unwrap_or_default(),
                    })
                })
                .collect();
            json!({"conditions": conditions, "and": on(what, "and")})
        }
        other => json!({"other": other}),
    };
    r["file"] = json!(column_id(e)?);
    Some(r)
}

/// The columns an `<autoFilter>` has something chosen in.
fn columns(e: &El, first: u32) -> Vec<Column> {
    e.elements()
        .filter(|c| local(c) == "filterColumn")
        .filter_map(|c| {
            Some(Column {
                column: first + column_id(c)?,
                rule: rule(c)?.to_string(),
            })
        })
        .collect()
}

fn find<'a>(root: &'a El, name: &str) -> Option<&'a El> {
    root.elements().find(|c| local(c) == name)
}

/// The filter of a sheet.
pub fn of_sheet(root: &El, sheet_id: u32) -> Option<Filter> {
    let e = find(root, "autoFilter")?;
    let a = Area::parse(e.attr("ref")?)?;
    Some(Filter {
        sheet_id,
        table: None,
        row1: a.r1.n,
        column1: a.c1.n,
        row2: a.r2.n,
        column2: a.c2.n,
        columns: columns(e, a.c1.n),
        shown: true,
        from_file: true,
    })
}

/// A table with names of columns, and its filter if it has one.
pub fn of_table(root: &El, sheet_id: u32) -> Option<Filter> {
    let count = |k: &str, d: u32| root.attr(k).and_then(|v| v.parse().ok()).unwrap_or(d);
    let a = Area::parse(root.attr("ref")?)?;
    if count("headerRowCount", 1) == 0 {
        return None;
    }
    let e = find(root, "autoFilter");
    Some(Filter {
        sheet_id,
        table: Some(root.attr("displayName").or(root.attr("name"))?.to_string()),
        row1: a.r1.n,
        column1: a.c1.n,
        row2: a
            .r2
            .n
            .saturating_sub(count("totalsRowCount", 0))
            .max(a.r1.n),
        column2: a.c2.n,
        columns: e.map(|e| columns(e, a.c1.n)).unwrap_or_default(),
        shown: e.is_some(),
        from_file: true,
    })
}

/// The `<filterColumn>` for a rule of the page.
fn element(rule: &Value, px: &Px) -> El {
    let mut c = El::new(&px.name("filterColumn"));
    let text = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let list = |k: &str| rule[k].as_array().cloned().unwrap_or_default();
    if rule["conditions"].is_array() {
        let mut e = El::new(&px.name("customFilters"));
        if rule["and"] == true {
            e.set_attr("and", "1");
        }
        for f in list("conditions") {
            let mut x = El::new(&px.name("customFilter"));
            if f["op"] != "equal" {
                x.set_attr("operator", &text(&f["op"]));
            }
            x.set_attr("val", &text(&f["value"]));
            e.children.push(Node::El(x));
        }
        c.children.push(Node::El(e));
        return c;
    }
    let mut e = El::new(&px.name("filters"));
    if rule["blanks"] == true {
        e.set_attr("blank", "1");
    }
    for v in list("values") {
        e.children.push(Node::El(
            El::new(&px.name("filter")).with_attr("val", &text(&v)),
        ));
    }
    for d in list("dates") {
        let parts = ["year", "month", "day"];
        let mut x = El::new(&px.name("dateGroupItem"));
        let mut last = "year";
        for (k, n) in parts.iter().zip(d.as_array().into_iter().flatten()) {
            x.set_attr(k, &n.to_string());
            last = k;
        }
        x.set_attr("dateTimeGrouping", last);
        e.children.push(Node::El(x));
    }
    c.children.push(Node::El(e));
    c
}

/// The `<autoFilter>` for a filter the person set. `was` is the one in the file
/// (rules of columns that stayed are taken from it) and `now` the same one after
/// rows and columns moved.
pub fn write(f: &Filter, was: Option<&El>, now: Option<&El>, px: &Px) -> El {
    let area = format!(
        "{}:{}",
        cell_name(f.row1, f.column1),
        cell_name(f.row2.max(f.row1), f.column2)
    );
    let mut e = El::new(&px.name("autoFilter")).with_attr("ref", &area);
    let mut list: Vec<(u32, El)> = Vec::new();
    for c in &f.columns {
        let Ok(rule) = serde_json::from_str::<Value>(&c.rule) else {
            continue;
        };
        let id = c.column.saturating_sub(f.column1);
        let own = rule["file"].as_u64().and_then(|n| {
            was?.elements()
                .find(|x| local(x) == "filterColumn" && column_id(x) == Some(n as u32))
        });
        let mut x = own.cloned().unwrap_or_else(|| element(&rule, px));
        x.attrs.retain(|(k, _)| k != "colId");
        x.attrs.insert(0, ("colId".into(), id.to_string()));
        list.push((id, x));
    }
    // columns whose button is hidden, without a rule
    for x in now.into_iter().flat_map(|n| n.elements()) {
        if local(x) == "filterColumn"
            && let Some(id) = column_id(x)
            && (on(x, "hiddenButton") || matches!(x.attr("showButton"), Some("0" | "false")))
            && list.iter().all(|(n, _)| *n != id)
            && id <= f.column2 - f.column1
        {
            let mut x = x.clone();
            x.children.clear();
            list.push((id, x));
        }
    }
    list.sort_by_key(|(id, _)| *id);
    e.children = list.into_iter().map(|(_, x)| Node::El(x)).collect();
    e
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::parse;

    #[test]
    fn reads_and_writes_filters() {
        let xml = r#"<worksheet><autoFilter ref="B1:E9"><filterColumn colId="0"><filters blank="1"><filter val="a"/><filter val="b&amp;c"/><dateGroupItem year="2026" month="12" dateTimeGrouping="month"/></filters></filterColumn><filterColumn colId="1"><customFilters and="1"><customFilter operator="greaterThan" val="3"/><customFilter operator="lessThan" val="9"/></customFilters></filterColumn><filterColumn colId="2"><top10 val="10"/></filterColumn><filterColumn colId="3" hiddenButton="1"/></autoFilter></worksheet>"#;
        let root = parse(xml.as_bytes()).unwrap().root;
        let mut f = of_sheet(&root, 7).unwrap();
        assert_eq!((f.row1, f.column1, f.row2, f.column2), (1, 2, 9, 5));
        assert_eq!(f.columns.len(), 3);
        let rule = |i: usize| serde_json::from_str::<Value>(&f.columns[i].rule).unwrap();
        assert_eq!(rule(0)["values"], json!(["a", "b&c"]));
        assert_eq!(rule(0)["dates"], json!([[2026, 12]]));
        assert_eq!(rule(1)["conditions"][0]["op"], "greaterThan");
        assert_eq!(rule(2)["other"], "top10");

        // written again it is the same
        let was = find(&root, "autoFilter").unwrap();
        assert_eq!(&write(&f, Some(was), Some(was), &Px::EMPTY), was);

        // a new rule for the first column; the others are kept
        f.columns[0].rule =
            json!({"values": ["x"], "blanks": false, "dates": [[2026, 12, 23]]}).to_string();
        f.columns.remove(1);
        let e = write(&f, Some(was), Some(was), &Px::EMPTY);
        assert_eq!(
            e.to_xml(),
            r#"<autoFilter ref="B1:E9"><filterColumn colId="0"><filters><filter val="x"/><dateGroupItem year="2026" month="12" day="23" dateTimeGrouping="day"/></filters></filterColumn><filterColumn colId="2"><top10 val="10"/></filterColumn><filterColumn colId="3" hiddenButton="1"/></autoFilter>"#
        );
    }

    #[test]
    fn reads_tables() {
        let t = |x: &str| of_table(&parse(x.as_bytes()).unwrap().root, 1);
        let f = t(r#"<table displayName="T1" ref="A3:C9" totalsRowCount="1"><autoFilter ref="A3:C8"/></table>"#).unwrap();
        assert_eq!((f.row1, f.row2, f.shown), (3, 8, true));
        assert!(!t(r#"<table displayName="T1" ref="A3:C9"/>"#).unwrap().shown);
        assert!(t(r#"<table displayName="T1" ref="A3:C9" headerRowCount="0"/>"#).is_none());
    }
}
