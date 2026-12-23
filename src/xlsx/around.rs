//! What is on a sheet besides its cells: rules, links, pictures, comments.
//! When rows, columns or sheets change, the references in them move along.

use super::refs::{self, Axis, Edit};
use super::sheet::Moves;
use super::split_prefix;
use crate::xml::{El, Node};

fn local(e: &El) -> &str {
    split_prefix(&e.name).1
}

/// The formulas of a rule are written for the first cell of its range. That can be
/// another one after the edits, because the first was deleted or moved away: how far
/// from it that one was before.
fn new_first_cell(ranges: &str, edits: &[Edit]) -> Option<(i64, i64)> {
    let first = |list: &str| {
        let a = refs::Area::parse(list.split_whitespace().next()?)?;
        Some((a.r1.n, a.c1.n))
    };
    let was = first(ranges)?;
    let now = first(&refs::adjust_ranges(ranges, edits))?;
    let row = refs::unmap(Axis::Row, now.0, edits)?;
    let col = refs::unmap(Axis::Col, now.1, edits)?;
    let by = (row as i64 - was.0 as i64, col as i64 - was.1 as i64);
    (by != (0, 0)).then_some(by)
}

/// Writes the formulas of a rule for another cell.
fn for_cell(e: &mut El, dr: i64, dc: i64) {
    for c in &mut e.children {
        let Node::El(c) = c else { continue };
        match local(c) {
            "formula" | "formula1" | "formula2" | "f" if c.elements().next().is_none() => {
                c.children = vec![Node::Text(refs::translate(&c.text(), dr, dc))];
            }
            "cfvo" if c.attr("type") == Some("formula") => {
                if let Some(v) = c.attr("val").map(|v| refs::translate(v, dr, dc)) {
                    c.set_attr("val", &v);
                }
                for_cell(c, dr, dc);
            }
            _ => for_cell(c, dr, dc),
        }
    }
}

/// Moves every reference in an element and what is in it. False if what it is
/// about is gone (all its cells were deleted).
pub fn move_refs(e: &mut El, mv: &Moves) -> bool {
    let name = local(e).to_string();
    let edits = mv.edits;
    let list = |e: &mut El, k: &str| -> bool {
        let Some(v) = e.attr(k).map(str::to_string) else {
            return true;
        };
        let n = refs::adjust_ranges(&v, edits);
        if n.is_empty() && !v.trim().is_empty() {
            return false;
        }
        if n != v {
            e.set_attr(k, &n);
        }
        true
    };
    let formula = |e: &mut El, k: &str| {
        if let Some(n) = e.attr(k).and_then(|v| mv.formula(v)) {
            e.set_attr(k, &n);
        }
    };
    if !edits.is_empty() {
        let ranges = match e.attr("sqref") {
            Some(v) => Some(v.to_string()),
            None => e.elements().find(|c| local(c) == "sqref").map(El::text),
        };
        if let Some((dr, dc)) = ranges.and_then(|r| new_first_cell(&r, edits)) {
            for_cell(e, dr, dc);
        }
        match name.as_str() {
            "selection" | "sheetView" | "pane" | "customSheetView" => {
                for k in ["activeCell", "topLeftCell"] {
                    if !list(e, k) {
                        e.remove_attr(k);
                    }
                }
                if !list(e, "sqref") {
                    e.set_attr("sqref", "A1");
                    e.remove_attr("activeCell");
                    e.remove_attr("activeCellId");
                }
            }
            "autoFilter" => {
                let old = e.attr("ref").and_then(refs::Area::parse);
                if !list(e, "ref") {
                    return false;
                }
                if let (Some(o), Some(n)) = (old, e.attr("ref").and_then(refs::Area::parse)) {
                    move_filter_columns(e, o.c1.n, n.c1.n, edits);
                }
            }
            "rowBreaks" | "colBreaks" => {
                let axis = if name == "rowBreaks" {
                    Axis::Row
                } else {
                    Axis::Col
                };
                e.children.retain_mut(|c| {
                    let Node::El(c) = c else { return true };
                    let Some(n) = c.attr("id").and_then(|v| v.parse::<u32>().ok()) else {
                        return true;
                    };
                    // the break comes after row (or column) `id`
                    match refs::map(axis, n + 1, edits) {
                        Some(m) if m > 1 => {
                            c.set_attr("id", &(m - 1).to_string());
                            true
                        }
                        _ => false,
                    }
                });
                let left = e.elements().count().to_string();
                for k in ["count", "manualBreakCount"] {
                    if e.attr(k).is_some() {
                        e.set_attr(k, &left);
                    }
                }
                return left != "0";
            }
            "from" | "to" => move_corner(e, edits),
            "cellWatch" | "inputCells" => {
                if !list(e, "r") {
                    return false;
                }
            }
            _ => {
                if !list(e, "sqref") || !list(e, "ref") {
                    return false;
                }
            }
        }
    }
    // a link follows what it points at (and stays as it is if that is gone)
    if let Some(n) = e.attr("location").and_then(|v| mv.formula(v))
        && !n.contains("#REF!")
    {
        e.set_attr("location", &n);
    }
    for k in [
        "linkedCell",
        "listFillRange",
        "textlink",
        "fmlaLink",
        "fmlaRange",
        "fmlaGroup",
        "fmlaTxbx",
    ] {
        formula(e, k);
    }
    if name == "cfvo" && e.attr("type") == Some("formula") {
        formula(e, "val");
    }
    match name.as_str() {
        // (in extensions the formula is in an element of its own within it)
        "formula" | "formula1" | "formula2" | "f" if e.elements().next().is_none() => {
            if let Some(n) = mv.formula(&e.text()) {
                e.children = vec![Node::Text(n)];
            }
        }
        "sqref" => {
            let old = e.text();
            let n = refs::adjust_ranges(&old, edits);
            if n.is_empty() && !old.trim().is_empty() {
                return false;
            }
            e.children = vec![Node::Text(n)];
        }
        _ => {}
    }
    // an entry whose range is gone goes; so does a list left empty
    let had = e.elements().count();
    let mut gone = false;
    e.children.retain_mut(|c| match c {
        Node::El(c) => {
            let keep = move_refs(c, mv);
            gone |= !keep && local(c) == "sqref";
            keep
        }
        _ => true,
    });
    if gone {
        return false;
    }
    let left = e.elements().count();
    if left != had {
        if e.attr("count").is_some() {
            e.set_attr("count", &left.to_string());
        }
        if e.attr("manualBreakCount").is_some() {
            e.set_attr("manualBreakCount", &left.to_string());
        }
        if left == 0
            && !matches!(
                name.as_str(),
                "worksheet" | "sheetView" | "customSheetView" | "controlPr"
            )
        {
            return false;
        }
    }
    true
}

fn move_filter_columns(e: &mut El, was: u32, now: u32, edits: &[Edit]) {
    e.children.retain_mut(|c| {
        let Node::El(c) = c else { return true };
        if local(c) != "filterColumn" {
            return true;
        }
        let Some(n) = c.attr("colId").and_then(|v| v.parse::<u32>().ok()) else {
            return true;
        };
        match refs::map(Axis::Col, was + n, edits) {
            Some(m) if m >= now => {
                c.set_attr("colId", &(m - now).to_string());
                true
            }
            _ => false,
        }
    });
}

fn number(e: &El, name: &str) -> Option<u32> {
    e.elements()
        .find(|c| local(c) == name)?
        .text()
        .trim()
        .parse()
        .ok()
}

fn set_number(e: &mut El, name: &str, v: u32) {
    for c in &mut e.children {
        if let Node::El(c) = c
            && local(c) == name
        {
            c.children = vec![Node::Text(v.to_string())];
        }
    }
}

/// A corner of a picture or chart: the (zero-based) cell it is in, and how far into it.
fn move_corner(e: &mut El, edits: &[Edit]) {
    for (axis, k, off) in [(Axis::Row, "row", "rowOff"), (Axis::Col, "col", "colOff")] {
        let Some(mut n) = number(e, k).map(|n| n + 1) else {
            continue;
        };
        for ed in edits {
            n = match ed.map(axis, n) {
                Some(m) => m,
                None => {
                    // its cell is gone: the start of what took its place
                    set_number(e, off, 0);
                    match *ed {
                        Edit::Delete { at, .. } => at,
                        _ => n,
                    }
                }
            };
        }
        set_number(e, k, n - 1);
    }
}

/// Moves the pictures, charts and shapes in a drawing.
pub fn move_drawing(root: &mut El, mv: &Moves) {
    for a in &mut root.children {
        let Node::El(a) = a else { continue };
        let kind = local(a).to_string();
        if kind.ends_with("Anchor") && !mv.edits.is_empty() {
            let how = a.attr("editAs").unwrap_or("twoCell").to_string();
            let rigid = how == "oneCell" || mv.edits.iter().any(|e| matches!(e, Edit::Move { .. }));
            let size = |a: &El, k: &str| {
                let f = a
                    .elements()
                    .find(|c| local(c) == "from")
                    .and_then(|c| number(c, k))?;
                let t = a
                    .elements()
                    .find(|c| local(c) == "to")
                    .and_then(|c| number(c, k))?;
                Some(t.saturating_sub(f))
            };
            let (h, w) = (size(a, "row"), size(a, "col"));
            if how != "absolute" {
                for c in &mut a.children {
                    if let Node::El(c) = c
                        && matches!(local(c), "from" | "to")
                    {
                        move_corner(c, mv.edits);
                    }
                }
                if rigid {
                    // it keeps its size
                    let from = a.elements().find(|c| local(c) == "from").cloned();
                    if let Some(f) = from {
                        for (k, d) in [("row", h), ("col", w)] {
                            if let (Some(n), Some(d)) = (number(&f, k), d) {
                                for c in &mut a.children {
                                    if let Node::El(c) = c
                                        && local(c) == "to"
                                    {
                                        set_number(c, k, n + d);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        formulas_in(a, mv);
    }
}

/// Moves the references in the formulas of a chart, a drawing or a control.
pub fn formulas_in(e: &mut El, mv: &Moves) {
    for k in [
        "textlink",
        "fmlaLink",
        "fmlaRange",
        "fmlaGroup",
        "fmlaTxbx",
        "linkedCell",
        "listFillRange",
    ] {
        if let Some(n) = e.attr(k).and_then(|v| mv.formula(v)) {
            e.set_attr(k, &n);
        }
    }
    if local(e) == "f" && e.elements().next().is_none() {
        if let Some(n) = mv.formula(&e.text()) {
            e.children = vec![Node::Text(n)];
        }
        return;
    }
    for c in &mut e.children {
        if let Node::El(c) = c {
            formulas_in(c, mv);
        }
    }
}

/// Moves comments (and threaded comments) with their cells.
pub fn move_comments(e: &mut El, mv: &Moves) {
    e.children.retain_mut(|c| {
        let Node::El(c) = c else { return true };
        if matches!(local(c), "comment" | "threadedComment") {
            let Some((r, k)) = c.attr("ref").and_then(refs::parse_cell) else {
                return true;
            };
            return match refs::map_cell(r, k, mv.edits, mv.orders) {
                Some((r, k)) => {
                    c.set_attr("ref", &refs::cell_name(r, k));
                    true
                }
                None => false,
            };
        }
        move_comments(c, mv);
        true
    });
}

/// The boxes the comments are shown in, in Excel's old drawing format. That is
/// not always proper XML, so it is changed as text.
pub fn move_vml(vml: &str, mv: &Moves) -> String {
    let mut out = String::with_capacity(vml.len());
    let mut rest = vml;
    while let Some(a) = rest.find("<v:shape ") {
        let Some(z) = rest[a..].find("</v:shape>").map(|p| a + p + 10) else {
            break;
        };
        out.push_str(&rest[..a]);
        let shape = &rest[a..z];
        rest = &rest[z..];
        let get = |tag: &str| -> Option<(usize, usize, String)> {
            let open = format!("<x:{tag}>");
            let s = shape.find(&open)? + open.len();
            let e = s + shape[s..].find('<')?;
            Some((s, e, shape[s..e].trim().to_string()))
        };
        let mut changes: Vec<(usize, usize, String)> = Vec::new();
        let note = shape.contains("ObjectType=\"Note\"");
        let cell = get("Row")
            .zip(get("Column"))
            .and_then(|(r, c)| Some((r.2.parse::<u32>().ok()?, c.2.parse::<u32>().ok()?, r, c)));
        let mut shift = (0i64, 0i64);
        if let Some((r, c, rs, cs)) = cell.filter(|_| note) {
            match refs::map_cell(r + 1, c + 1, mv.edits, mv.orders) {
                Some((r2, c2)) => {
                    shift = (r2 as i64 - 1 - r as i64, c2 as i64 - 1 - c as i64);
                    changes.push((rs.0, rs.1, (r2 - 1).to_string()));
                    changes.push((cs.0, cs.1, (c2 - 1).to_string()));
                }
                None => continue, // its cell is gone
            }
        }
        if let Some((s, e, v)) = get("Anchor") {
            // left column, offset, top row, offset, right column, offset, bottom row, offset
            let mut n: Vec<i64> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            if n.len() == 8 {
                if note {
                    for (i, d) in [(0, shift.1), (2, shift.0), (4, shift.1), (6, shift.0)] {
                        n[i] = (n[i] + d).max(0);
                    }
                } else {
                    for (i, axis) in [
                        (0, Axis::Col),
                        (2, Axis::Row),
                        (4, Axis::Col),
                        (6, Axis::Row),
                    ] {
                        if let Some(m) = refs::map(axis, n[i] as u32 + 1, mv.edits) {
                            n[i] = m as i64 - 1;
                        }
                    }
                }
                let t: Vec<String> = n.iter().map(i64::to_string).collect();
                changes.push((s, e, t.join(", ")));
            }
        }
        changes.sort_by_key(|c| c.0);
        let mut at = 0;
        for (s, e, t) in changes {
            out.push_str(&shape[at..s]);
            out.push_str(&t);
            at = e;
        }
        out.push_str(&shape[at..]);
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::parse_fragment;
    use std::collections::HashSet;

    fn go(xml: &str, edits: &[Edit]) -> (bool, String) {
        let mut e = parse_fragment(xml).unwrap();
        let shifts: Vec<refs::Shift> = edits
            .iter()
            .map(|e| refs::Shift {
                sheet: "Data".into(),
                what: refs::What::Edit(*e),
            })
            .collect();
        let own: HashSet<usize> = (0..edits.len()).collect();
        let keep = move_refs(
            &mut e,
            &Moves {
                edits,
                orders: &[],
                shifts: &shifts,
                own: &own,
            },
        );
        (keep, e.to_xml())
    }

    /// Only edits to the sheet's own rows and columns.
    fn just(edits: &[Edit]) -> Moves<'_> {
        static NONE: std::sync::LazyLock<HashSet<usize>> = std::sync::LazyLock::new(HashSet::new);
        Moves {
            edits,
            orders: &[],
            shifts: &[],
            own: &NONE,
        }
    }

    const INS: Edit = Edit::Insert {
        axis: Axis::Row,
        at: 3,
        count: 2,
    };
    const DEL: Edit = Edit::Delete {
        axis: Axis::Row,
        at: 3,
        count: 2,
    };

    #[test]
    fn rules_move_and_go() {
        let v = r#"<worksheet><dataValidations count="2"><dataValidation type="list" sqref="B2:B10"><formula1>$H$3:$H$9</formula1></dataValidation><dataValidation sqref="C3"/></dataValidations></worksheet>"#;
        assert_eq!(
            go(v, &[INS]).1,
            r#"<worksheet><dataValidations count="2"><dataValidation type="list" sqref="B2:B12"><formula1>$H$5:$H$11</formula1></dataValidation><dataValidation sqref="C5"/></dataValidations></worksheet>"#
        );
        assert_eq!(
            go(v, &[DEL]).1,
            r#"<worksheet><dataValidations count="1"><dataValidation type="list" sqref="B2:B8"><formula1>$H$3:$H$7</formula1></dataValidation></dataValidations></worksheet>"#
        );
        let s = r#"<ext><x14:sparklineGroups><x14:sparklineGroup><x14:sparklines><x14:sparkline><xm:f>Data!A3:C3</xm:f><xm:sqref>D3</xm:sqref></x14:sparkline></x14:sparklines></x14:sparklineGroup></x14:sparklineGroups></ext>"#;
        assert!(
            go(s, &[INS])
                .1
                .contains("<xm:f>Data!A5:C5</xm:f><xm:sqref>D5</xm:sqref>")
        );
        assert!(!go(s, &[DEL]).0);
    }

    #[test]
    fn rules_stay_right_when_their_first_cell_goes() {
        let del = |axis, at, count| Edit::Delete { axis, at, count };
        let v = r#"<conditionalFormatting sqref="A2:G21"><cfRule type="expression"><formula>AND($G2="Bob",C2&gt;$C$9)</formula></cfRule><cfRule type="dataBar"><dataBar><cfvo type="formula" val="B2"/></dataBar></cfRule></conditionalFormatting>"#;
        let (_, x) = go(v, &[del(Axis::Row, 2, 1)]);
        assert_eq!(x, v.replace("G21", "G20").replace("$C$9", "$C$8"));
        // the first column, and rows above
        let (_, x) = go(v, &[del(Axis::Col, 1, 1), del(Axis::Row, 1, 2)]);
        assert!(
            x.contains(
                r#"sqref="A1:F19"><cfRule type="expression"><formula>AND($F1="Bob",C1&gt;$B$7)"#
            ),
            "{x}"
        );
        // the first row is moved down
        let mv = Edit::Move {
            axis: Axis::Row,
            at: 2,
            count: 1,
            delta: 3,
        };
        let (_, x) = go(v, &[mv]);
        assert!(
            x.contains(
                r#"sqref="A2:G21"><cfRule type="expression"><formula>AND($G2="Bob",C2&gt;$C$9)"#
            ),
            "{x}"
        );
        let v = r#"<x14:dataValidation><x14:formula1><xm:f>Data!B2&gt;0</xm:f></x14:formula1><xm:sqref>C2:C9</xm:sqref></x14:dataValidation>"#;
        let (_, x) = go(v, &[del(Axis::Row, 2, 2)]);
        assert!(
            x.contains("<xm:f>Data!B2&gt;0</xm:f></x14:formula1><xm:sqref>C2:C7</xm:sqref>"),
            "{x}"
        );
    }

    #[test]
    fn filters_and_breaks() {
        let col = Edit::Delete {
            axis: Axis::Col,
            at: 1,
            count: 1,
        };
        let f = r#"<autoFilter ref="B1:E9"><filterColumn colId="2"/></autoFilter>"#;
        assert_eq!(
            go(f, &[col]).1,
            r#"<autoFilter ref="A1:D9"><filterColumn colId="2"/></autoFilter>"#
        );
        let col = Edit::Insert {
            axis: Axis::Col,
            at: 3,
            count: 1,
        };
        assert_eq!(
            go(f, &[col]).1,
            r#"<autoFilter ref="B1:F9"><filterColumn colId="3"/></autoFilter>"#
        );
        let b = r#"<rowBreaks count="1" manualBreakCount="1"><brk id="10" max="16383" man="1"/></rowBreaks>"#;
        assert!(go(b, &[INS]).1.contains(r#"id="12""#));
    }

    #[test]
    fn pictures_and_comments() {
        let edits = [INS];
        let own = HashSet::new();
        let mv = Moves {
            edits: &edits,
            orders: &[],
            shifts: &[],
            own: &own,
        };
        let a = |how: &str| {
            let mut d = parse_fragment(&format!(r#"<xdr:wsDr><xdr:twoCellAnchor{how}><xdr:from><xdr:col>1</xdr:col><xdr:colOff>5</xdr:colOff><xdr:row>1</xdr:row><xdr:rowOff>7</xdr:rowOff></xdr:from><xdr:to><xdr:col>4</xdr:col><xdr:colOff>0</xdr:colOff><xdr:row>9</xdr:row><xdr:rowOff>0</xdr:rowOff></xdr:to></xdr:twoCellAnchor></xdr:wsDr>"#)).unwrap();
            move_drawing(&mut d, &mv);
            let rows: Vec<String> = ["from", "to"]
                .iter()
                .map(|k| {
                    d.find(&format!("xdr:{k}"))
                        .unwrap()
                        .child("xdr:row")
                        .unwrap()
                        .text()
                })
                .collect();
            rows.join("-")
        };
        assert_eq!(a(""), "1-11");
        assert_eq!(a(" editAs=\"oneCell\""), "1-9");
        assert_eq!(a(" editAs=\"absolute\""), "1-9");
        let vml = r#"<xml><v:shape id="a"><x:ClientData ObjectType="Note"><x:Anchor>
    2, 15, 3, 2, 4, 31, 7, 1</x:Anchor><x:Row>3</x:Row><x:Column>1</x:Column></x:ClientData></v:shape></xml>"#;
        let m = move_vml(vml, &just(&edits));
        assert!(
            m.contains("<x:Row>5</x:Row><x:Column>1</x:Column>")
                && m.contains("2, 15, 5, 2, 4, 31, 9, 1")
        );
        assert_eq!(move_vml(vml, &just(&[DEL])), "<xml></xml>");
        let mut c = parse_fragment(r#"<comments><commentList><comment ref="B4"/><comment ref="B9"/></commentList></comments>"#).unwrap();
        move_comments(&mut c, &just(&[DEL]));
        assert_eq!(
            c.to_xml(),
            r#"<comments><commentList><comment ref="B7"/></commentList></comments>"#
        );
    }
}
