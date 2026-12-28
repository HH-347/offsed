//! The whole workbook: finds what changed and puts it into the file.

use super::filters::{self, Filter};
use super::refs::{self, Area, Axis, Edit, Order, Shift, What};
use super::scan::{self, Strings};
use super::sheet::{self, Extra, Forced, Moves, Texts, Three};
use super::styles::Styles;
use super::{NS, Px, around, split_prefix, unescape};
use crate::docx::{REL, Rel, Rels, rels_path, resolve};
use crate::ooxml::{Bundle, Package};
use crate::xml::{Doc, El, Node, parse};
use anyhow::{Context, Result, anyhow, bail};
use serde::Serialize;
use serde_json::Value;
use std::collections::{BTreeSet, HashMap, HashSet};

const EMPTY_SHEET: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<worksheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:r=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships\"><sheetData/></worksheet>";
const CT: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.";

fn local(e: &El) -> &str {
    split_prefix(&e.name).1
}

fn child<'a>(e: &'a El, name: &str) -> Option<&'a El> {
    e.elements().find(|c| local(c) == name)
}

fn child_mut<'a>(e: &'a mut El, name: &str) -> Option<&'a mut El> {
    e.children.iter_mut().find_map(|n| match n {
        Node::El(c) if split_prefix(&c.name).1 == name => Some(c),
        _ => None,
    })
}

fn drop_children(e: &mut El, name: &str) {
    e.children
        .retain(|n| !matches!(n, Node::El(c) if split_prefix(&c.name).1 == name));
}

/// Puts `new` where the schema wants it: before the first child that comes later.
fn place(parent: &mut El, new: El, order: &[&str]) {
    let rank = |n: &str| {
        order
            .iter()
            .position(|o| *o == split_prefix(n).1)
            .unwrap_or(order.len())
    };
    let r = rank(&new.name);
    let at = parent
        .children
        .iter()
        .position(|n| matches!(n, Node::El(e) if rank(&e.name) > r))
        .unwrap_or(parent.children.len());
    parent.children.insert(at, Node::El(new));
}

const SHEET_ORDER: [&str; 40] = [
    "sheetPr",
    "dimension",
    "sheetViews",
    "sheetFormatPr",
    "cols",
    "sheetData",
    "sheetCalcPr",
    "sheetProtection",
    "protectedRanges",
    "scenarios",
    "autoFilter",
    "sortState",
    "dataConsolidate",
    "customSheetViews",
    "mergeCells",
    "phoneticPr",
    "conditionalFormatting",
    "dataValidations",
    "hyperlinks",
    "printOptions",
    "pageMargins",
    "pageSetup",
    "headerFooter",
    "rowBreaks",
    "colBreaks",
    "customProperties",
    "cellWatches",
    "ignoredErrors",
    "smartTags",
    "drawing",
    "legacyDrawing",
    "legacyDrawingHF",
    "drawingHF",
    "picture",
    "oleObjects",
    "controls",
    "webPublishItems",
    "tableParts",
    "AlternateContent",
    "extLst",
];
const BOOK_ORDER: [&str; 19] = [
    "fileVersion",
    "fileSharing",
    "workbookPr",
    "AlternateContent",
    "workbookProtection",
    "bookViews",
    "sheets",
    "functionGroups",
    "externalReferences",
    "definedNames",
    "calcPr",
    "oleSize",
    "customWorkbookViews",
    "pivotCaches",
    "smartTagPr",
    "smartTagTypes",
    "webPublishing",
    "fileRecoveryPr",
    "extLst",
];

// ---------------------------------------------------------------- parts

/// A file being changed: parts are read from it, and written only if they change.
struct Parts<'a> {
    pkg: &'a Package,
    lower: HashMap<String, String>,
    new: HashMap<String, Vec<u8>>,
    order: Vec<String>,
    gone: HashSet<String>,
}

impl<'a> Parts<'a> {
    fn of(pkg: &'a Package) -> Parts<'a> {
        Parts {
            pkg,
            lower: pkg
                .names
                .iter()
                .map(|n| (n.to_lowercase().replace('\\', "/"), n.clone()))
                .collect(),
            new: HashMap::new(),
            order: Vec::new(),
            gone: HashSet::new(),
        }
    }

    /// The name as the file spells it (some programs are careless about case).
    fn real(&self, name: &str) -> String {
        self.lower
            .get(&name.to_lowercase())
            .cloned()
            .unwrap_or_else(|| name.to_string())
    }

    fn get(&self, name: &str) -> Option<Vec<u8>> {
        let name = self.real(name);
        if self.gone.contains(&name) {
            return None;
        }
        if let Some(b) = self.new.get(&name) {
            return Some(b.clone());
        }
        self.lower
            .contains_key(&name.to_lowercase().replace('\\', "/"))
            .then(|| self.pkg.read(&name).ok())
            .flatten()
    }

    fn text(&self, name: &str) -> Result<String> {
        let b = self
            .get(name)
            .with_context(|| format!("{name} is missing"))?;
        text_of(b)
    }

    fn doc(&self, name: &str) -> Result<Doc> {
        parse(self.text(name)?.as_bytes())
    }

    /// A sheet. Early versions of offsed wrote nothing at all for a new one that was never
    /// looked at again.
    fn sheet(&self, name: &str) -> Result<String> {
        let xml = self.text(name)?;
        Ok(if xml.trim().is_empty() { EMPTY_SHEET.to_string() } else { xml })
    }

    fn put(&mut self, name: &str, data: Vec<u8>) {
        let name = self.real(name);
        self.gone.remove(&name);
        if !self.new.contains_key(&name) && !self.lower.contains_key(&name.to_lowercase()) {
            self.order.push(name.clone());
            self.lower.insert(name.to_lowercase(), name.clone());
        }
        self.new.insert(name, data);
    }

    fn remove(&mut self, name: &str) {
        let name = self.real(name);
        self.new.remove(&name);
        self.order.retain(|n| *n != name);
        self.gone.insert(name);
    }

    fn rels(&self, part: &str) -> Result<Rels> {
        Rels::parse(
            self.get(&rels_path(part))
                .map(text_of)
                .transpose()?
                .map(String::into_bytes),
        )
    }

    fn put_rels(&mut self, part: &str, rels: &Rels) {
        let path = rels_path(part);
        if rels.list.is_empty() {
            self.remove(&path);
        } else {
            self.put(&path, rels.to_bytes_without(&BTreeSet::new()));
        }
    }

    /// A name no part has yet: `xl/charts/chart7.xml`.
    fn fresh(&self, like: &str) -> String {
        let (dir, file) = like.rsplit_once('/').unwrap_or(("", like));
        let (stem, ext) = file.rsplit_once('.').unwrap_or((file, "xml"));
        let stem = stem.trim_end_matches(|c: char| c.is_ascii_digit());
        (1..)
            .map(|n| format!("{dir}/{stem}{n}.{ext}"))
            .find(|n| !self.lower.contains_key(&n.to_lowercase()))
            .unwrap()
    }

    fn finish(self) -> Result<Vec<u8>> {
        let mut changed = HashMap::new();
        let mut added = Vec::new();
        for n in &self.order {
            added.push((n.clone(), self.new[n].clone()));
        }
        for (n, d) in self.new {
            if !self.order.contains(&n) {
                changed.insert(n, d);
            }
        }
        self.pkg.rebuild(&changed, &added, &self.gone)
    }
}

/// Parts are UTF-8, or now and then UTF-16.
fn text_of(b: Vec<u8>) -> Result<String> {
    let wide = |le: bool| {
        let u: Vec<u16> = b[2..]
            .chunks_exact(2)
            .map(|c| {
                if le {
                    u16::from_le_bytes([c[0], c[1]])
                } else {
                    u16::from_be_bytes([c[0], c[1]])
                }
            })
            .collect();
        let s = String::from_utf16_lossy(&u);
        s.replacen("UTF-16", "UTF-8", 1)
            .replacen("utf-16", "UTF-8", 1)
    };
    Ok(match b.as_slice() {
        [0xFF, 0xFE, ..] => wide(true),
        [0xFE, 0xFF, ..] => wide(false),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8(rest.to_vec())?,
        _ => String::from_utf8(b)?,
    })
}

fn dir_of(part: &str) -> &str {
    part.rsplit_once('/').map_or("", |p| p.0)
}

/// `target` as a relation of a part in `dir` writes it.
fn relative(dir: &str, target: &str) -> String {
    let d: Vec<&str> = dir.split('/').filter(|s| !s.is_empty()).collect();
    let t: Vec<&str> = target.split('/').collect();
    let same = d.iter().zip(&t).take_while(|(a, b)| a == b).count();
    let mut out = "../".repeat(d.len() - same);
    out.push_str(&t[same..].join("/"));
    out
}

/// The workbook part.
struct Book {
    path: String,
    doc: Doc,
    rels: Rels,
    sheets: Vec<SheetRef>,
}

#[derive(Clone, Debug)]
struct SheetRef {
    name: String,
    id: String,
    state: String,
    path: String,
    /// an ordinary sheet, not one that is a single chart
    cells: bool,
}

impl Book {
    fn read(parts: &Parts) -> Result<Book> {
        let root = parts.rels("")?;
        let path = root
            .of_type("/officeDocument")
            .map(|r| resolve("", &r.target))
            .unwrap_or("xl/workbook.xml".into());
        let doc = parts.doc(&path)?;
        let rels = parts.rels(&path)?;
        let dir = dir_of(&path).to_string();
        let sheets = child(&doc.root, "sheets")
            .map(|s| {
                s.elements()
                    .filter(|e| local(e) == "sheet")
                    .map(|e| {
                        let rid = e
                            .attrs
                            .iter()
                            .find(|(k, _)| k.ends_with(":id"))
                            .map_or("", |a| &a.1);
                        let rel = rels.get(rid);
                        SheetRef {
                            name: e.attr("name").unwrap_or_default().to_string(),
                            id: e.attr("sheetId").unwrap_or_default().to_string(),
                            state: e.attr("state").unwrap_or("visible").to_string(),
                            path: rel.map(|r| resolve(&dir, &r.target)).unwrap_or_default(),
                            cells: rel.is_some_and(|r| r.typ.ends_with("/worksheet")),
                        }
                    })
                    .collect()
            })
            .unwrap_or_default();
        Ok(Book {
            path,
            doc,
            rels,
            sheets,
        })
    }

    fn part(&self, kind: &str) -> Option<String> {
        self.rels
            .of_type(kind)
            .map(|r| resolve(dir_of(&self.path), &r.target))
    }
}

// ---------------------------------------------------------------- what happened to the sheets

/// A sheet as it is now, and where it comes from.
#[derive(Clone)]
struct Tab {
    /// among the sheets the engine read
    from: Option<usize>,
    copy: bool,
    edits: Vec<Edit>,
    orders: Vec<Order>,
    own: HashSet<usize>,
    /// (when, old name)
    renamed: Vec<String>,
    first_name: Option<String>,
    key: usize,
}

/// Follows the changes from the first sheets to the present ones.
fn follow(
    changes: &[Value],
    before: &[SheetRef],
    after: &[SheetRef],
) -> Result<(Vec<Tab>, Vec<Shift>)> {
    enum Event {
        Edit(Edit),
        Rename(String),
        Delete,
    }
    let mut tabs: Vec<Tab> = before
        .iter()
        .enumerate()
        .map(|(i, s)| Tab {
            from: Some(i),
            copy: false,
            edits: vec![],
            orders: vec![],
            own: HashSet::new(),
            renamed: vec![],
            first_name: Some(s.name.clone()),
            key: i,
        })
        .collect();
    let mut keys = tabs.len();
    let mut events: Vec<(usize, Event)> = Vec::new();
    let mut names: HashMap<usize, Option<String>> =
        tabs.iter().map(|t| (t.key, t.first_name.clone())).collect();
    let lost = || anyhow!("the changes to the sheets do not add up");
    for c in changes {
        let n = |k: &str| c[k].as_i64().unwrap_or(0);
        let s = n("sheet") as usize;
        let op = c["op"].as_str().unwrap_or_default();
        let (at, count) = (n("at") as u32, n("count") as u32);
        let axis = if op.ends_with("Rows") {
            Axis::Row
        } else {
            Axis::Col
        };
        let edit = match op {
            "insertRows" | "insertColumns" => Some(Edit::Insert { axis, at, count }),
            "deleteRows" | "deleteColumns" => Some(Edit::Delete { axis, at, count }),
            "moveRows" | "moveColumns" => Some(Edit::Move {
                axis,
                at,
                count,
                delta: n("delta"),
            }),
            _ => None,
        };
        if let Some(e) = edit {
            let t = tabs.get_mut(s).ok_or_else(lost)?;
            t.edits.push(e);
            t.own.insert(events.len());
            events.push((t.key, Event::Edit(e)));
            continue;
        }
        match op {
            "newSheet" | "duplicateSheet" => {
                let mut t = match c["source"].as_u64() {
                    Some(src) => tabs.get(src as usize).ok_or_else(lost)?.clone(),
                    None => Tab {
                        from: None,
                        copy: false,
                        edits: vec![],
                        orders: vec![],
                        own: HashSet::new(),
                        renamed: vec![],
                        first_name: None,
                        key: 0,
                    },
                };
                t.copy = t.from.is_some();
                t.key = keys;
                t.renamed.clear();
                t.first_name = None;
                names.insert(keys, None);
                keys += 1;
                if s > tabs.len() {
                    return Err(lost());
                }
                tabs.insert(s, t);
            }
            "reorderRows" => {
                let t = tabs.get_mut(s).ok_or_else(lost)?;
                let from: Vec<usize> = c["order"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|v| Some(v.as_u64()? as usize))
                    .collect();
                let mut to = vec![0; from.len()];
                for (i, f) in from.iter().enumerate() {
                    *to.get_mut(*f).ok_or_else(lost)? = i as u32;
                }
                let first = n("column") as u32;
                t.orders.push(Order {
                    after: t.edits.len(),
                    row: n("row") as u32,
                    cols: (first, first + (n("width") as u32).saturating_sub(1)),
                    to,
                });
            }
            "deleteSheet" => {
                if s >= tabs.len() {
                    return Err(lost());
                }
                let t = tabs.remove(s);
                events.push((t.key, Event::Delete));
            }
            "renameSheet" => {
                let t = tabs.get_mut(s).ok_or_else(lost)?;
                let from = c["from"].as_str().unwrap_or_default().to_string();
                names.entry(t.key).and_modify(|n| {
                    n.get_or_insert(from);
                });
                events.push((
                    t.key,
                    Event::Rename(c["to"].as_str().unwrap_or_default().to_string()),
                ));
            }
            "moveSheet" => {
                let to = n("to") as usize;
                if s >= tabs.len() || to >= tabs.len() {
                    return Err(lost());
                }
                let t = tabs.remove(s);
                tabs.insert(to, t);
            }
            _ => bail!("unknown change {op}"),
        }
    }
    if tabs.len() != after.len() {
        return Err(lost());
    }
    for (t, a) in tabs.iter().zip(after) {
        names.entry(t.key).and_modify(|n| {
            n.get_or_insert(a.name.clone());
        });
    }
    let mut shifts = Vec::new();
    for (key, e) in events {
        let name = names.get_mut(&key).unwrap();
        let sheet = name.clone().unwrap_or_default();
        shifts.push(Shift {
            sheet,
            what: match e {
                Event::Edit(e) => What::Edit(e),
                Event::Rename(to) => {
                    *name = Some(to.clone());
                    What::Rename(to)
                }
                Event::Delete => What::Delete,
            },
        });
    }
    for (t, a) in tabs.iter().zip(after) {
        if names[&t.key].as_deref() != Some(a.name.as_str()) {
            return Err(lost());
        }
    }
    Ok((tabs, shifts))
}

// ---------------------------------------------------------------- saving

/// Puts the changes into the file. `before` and `after` are what the engine
/// writes for the workbook as it was opened and as it is now; `info` has
/// `changes` (its log of row, column and sheet changes), `before` and `after`
/// (its sheet properties, for the tab colours), `opened` and `active` (the sheet
/// shown at first and now).
/// `ext` is the kind of file to make: xlsx, xlsm, xltx or xltm.
pub fn merge(
    original: &[u8],
    before: &[u8],
    after: &[u8],
    info: &str,
    ext: &str,
) -> Result<Vec<u8>> {
    let info: Value = serde_json::from_str(info)?;
    let pkg = Package::from_bytes(original.to_vec())?;
    let (bp, ap) = (
        Package::from_bytes(before.to_vec())?,
        Package::from_bytes(after.to_vec())?,
    );
    let (bp, ap) = (Parts::of(&bp), Parts::of(&ap));
    let mut parts = Parts::of(&pkg);
    let mut book = Book::read(&parts)?;
    let was = book.doc.root.clone();
    let (bb, ab) = (Book::read(&bp)?, Book::read(&ap)?);
    let none = vec![];
    let changes = info["changes"].as_array().unwrap_or(&none);
    let (tabs, shifts) = follow(changes, &bb.sheets, &ab.sheets)?;

    // the engine's sheets in the file
    let origin: Vec<Option<usize>> = bb
        .sheets
        .iter()
        .map(|b| book.sheets.iter().position(|o| o.cells && o.id == b.id))
        .collect();
    if origin.iter().any(Option::is_none) {
        bail!("the sheets of the file do not match");
    }

    let styles_part = book.part("/styles");
    let empty_styles = format!("<styleSheet xmlns=\"{NS}\"/>").into_bytes();
    let mut styles = Styles::new(
        &styles_part
            .as_ref()
            .and_then(|p| parts.get(p))
            .unwrap_or(empty_styles),
        &bp.get("xl/styles.xml").context("no styles")?,
        &ap.get("xl/styles.xml").context("no styles")?,
    )?;
    let strings_part = book.part("/sharedStrings");
    let strings_xml = strings_part.as_ref().map(|p| parts.text(p)).transpose()?;
    let engine_strings = ap.text("xl/sharedStrings.xml")?;
    let mut texts = Texts::new(
        strings_xml.as_deref().and_then(Strings::read),
        Strings::read(&engine_strings).context("no strings")?,
    );
    let mut dynamic = Dynamic::find(&parts, &book);

    let mut paths: Vec<String> = Vec::new();
    let mut content = false; // cells changed, so results may have
    let mut formulas = false;
    let mut stale: Vec<String> = Vec::new(); // tables formulas can no longer name as they did
    let mut todo: Vec<Todo> = Vec::new();
    for (i, t) in tabs.iter().enumerate() {
        let path = t.from.map(|f| book.sheets[origin[f].unwrap()].path.clone());
        let xml = match &path {
            Some(p) => parts.sheet(p)?,
            None => EMPTY_SHEET.to_string(),
        };
        let missing = match &path {
            Some(p) => parts.get(p).is_none_or(|b| b.is_empty()),
            None => true,
        };
        let bxml = match t.from {
            Some(f) => bp.text(&bb.sheets[f].path)?,
            None => EMPTY_SHEET.to_string(),
        };
        let axml = ap.text(&ab.sheets[i].path)?;
        let own_part = if t.copy || path.is_none() {
            let p = parts.fresh(&format!("{}/worksheets/sheet1.xml", dir_of(&book.path)));
            parts.put(&p, Vec::new()); // taken
            p
        } else {
            path.clone().unwrap()
        };
        paths.push(own_part.clone());
        let color = |k: &str, n: Option<usize>| {
            n.map(|n| info[k][n]["color"].clone())
                .unwrap_or(Value::Null)
        };
        let (cb, ca) = (color("before", t.from), color("after", Some(i)));
        let filters: Option<Vec<Filter>> =
            serde_json::from_value(info["filters"][i].clone()).unwrap_or(None);
        let has = |f: &Filter| f.table.is_none() && f.shown;
        let own_filter = filters.iter().flatten().any(has)
            || scan::split(&xml).is_some_and(|s| s.tail.contains("autoFilter"));
        todo.push(Todo {
            part: own_part,
            file: xml,
            before: bxml,
            after: axml,
            links: ap.rels(&ab.sheets[i].path)?,
            links_before: match t.from {
                Some(f) => bp.rels(&bb.sheets[f].path)?,
                None => Rels::parse(None)?,
            },
            color: (cb != ca).then_some(ca),
            source: path.filter(|_| t.copy),
            missing,
            filters,
            own_filter,
        });
    }

    // the sheets formulas can name, if some are gone
    let sheets: Option<HashSet<String>> = shifts
        .iter()
        .any(|s| matches!(s.what, What::Delete))
        .then(|| ab.sheets.iter().map(|s| s.name.to_lowercase()).collect());

    // Tables first: changing one can change how formulas on any sheet name it.
    let mut forced: Vec<Forced> = Vec::new();
    for (t, d) in tabs.iter().zip(&todo) {
        let mv = Moves {
            edits: &t.edits,
            orders: &t.orders,
            shifts: &shifts,
            own: &t.own,
        };
        let mut f = Forced::new();
        if !t.copy && t.from.is_some() {
            tables(&mut parts, d, &mv, &texts, &mut f, &mut stale)?;
        }
        forced.push(f);
    }

    for ((t, d), f) in tabs.iter().zip(&todo).zip(&forced) {
        let mv = Moves {
            edits: &t.edits,
            orders: &t.orders,
            shifts: &shifts,
            own: &t.own,
        };
        let done = one_sheet(
            &mut parts,
            d,
            &mv,
            &mut styles,
            &mut texts,
            f,
            &stale,
            &mut dynamic,
            sheets.as_ref(),
        )?;
        content |= done.0;
        formulas |= done.1;
    }

    // formulas outside the sheets
    if !shifts.is_empty() {
        let own = HashSet::new();
        let mv = Moves {
            edits: &[],
            orders: &[],
            shifts: &shifts,
            own: &own,
        };
        for name in pkg.names.clone() {
            let n = name.to_lowercase();
            if !n.ends_with(".xml") || n.contains("/_rels/") {
                continue;
            }
            if n.contains("/charts/") || n.contains("/ctrlprops/") || n.contains("/drawings/") {
                let Ok(mut d) = parts.doc(&name) else {
                    continue;
                };
                let was = d.root.clone();
                around::formulas_in(&mut d.root, &mv);
                if d.root != was {
                    parts.put(&name, d.to_bytes());
                }
            } else if n.contains("/pivotcache/") && n.contains("definition") {
                pivot_source(&mut parts, &name, &shifts)?;
            }
        }
    }

    workbook(
        &mut parts,
        &mut book,
        &bb,
        &ab,
        &tabs,
        &origin,
        &paths,
        &todo,
        &shifts,
        &stale,
        &info,
        content || !shifts.is_empty(),
    )?;

    if formulas || !shifts.is_empty() {
        drop_part(&mut parts, &mut book, "/calcChain");
    }
    dynamic.finish(&mut parts, &mut book)?;
    // strings that no cell uses any more
    let freed: HashSet<usize> = texts
        .freed
        .iter()
        .copied()
        .filter(|n| *n < texts.file.as_ref().map_or(0, |f| f.items.len()))
        .collect();
    let unused = if freed.is_empty() {
        freed
    } else {
        still_unused(&parts, &paths, &book, freed)?
    };
    if let Some(x) = texts.into_xml(&unused) {
        let p = match &strings_part {
            Some(p) => p.clone(),
            None => add_part(
                &mut parts,
                &mut book,
                "sharedStrings.xml",
                "sharedStrings",
                &format!("{CT}sharedStrings+xml"),
            )?,
        };
        parts.put(&p, x.into_bytes());
    }
    if let Some(b) = styles.into_bytes() {
        let p = match &styles_part {
            Some(p) => p.clone(),
            None => add_part(
                &mut parts,
                &mut book,
                "styles.xml",
                "styles",
                &format!("{CT}styles+xml"),
            )?,
        };
        parts.put(&p, b);
    }
    theme(&mut parts, &book, &bp, &ap)?;
    let path = book.path.clone();
    if book.rels.changed {
        parts.put_rels(&path, &book.rels);
    }
    if book.doc.root != was {
        parts.put(&path, book.doc.to_bytes());
    }
    orphans(&mut parts, &pkg)?;
    crate::ooxml::retarget(parts.finish()?, ext)
}

struct Todo {
    part: String,
    file: String,
    before: String,
    after: String,
    links: Rels,
    links_before: Rels,
    color: Option<Value>,
    /// the part this sheet is a copy of
    source: Option<String>,
    /// there is nothing in the file for it yet
    missing: bool,
    /// its filters, if the page says
    filters: Option<Vec<Filter>>,
    /// whether the sheet itself (not a table on it) has a filter, or had one
    own_filter: bool,
}

fn marker(px: &Px) -> String {
    format!("<{}/>", px.name("sheetData"))
}

/// What is around the cells, as a tree with an empty `<sheetData/>` in it.
fn frame(s: &scan::Sheet) -> Result<Doc> {
    parse(format!("{}{}{}", s.head, marker(&s.px), s.tail).as_bytes())
}

/// Whether some formula names one of the tables that changed.
fn names_table(xml: &str, stale: &[String]) -> bool {
    !stale.is_empty() && {
        let l = xml.to_lowercase();
        stale.iter().any(|t| l.contains(t.as_str()))
    }
}

#[allow(clippy::too_many_arguments)]
fn one_sheet(
    parts: &mut Parts,
    d: &Todo,
    mv: &Moves,
    styles: &mut Styles,
    texts: &mut Texts,
    forced: &Forced,
    stale: &[String],
    dynamic: &mut Dynamic,
    sheets: Option<&HashSet<String>>,
) -> Result<(bool, bool)> {
    let bad = || anyhow!("a sheet could not be read");
    let f = scan::split(&d.file).ok_or_else(bad)?;
    let b = scan::split(&d.before).ok_or_else(bad)?;
    let a = scan::split(&d.after).ok_or_else(bad)?;
    let px = f.px.clone();
    let stale_here = names_table(f.body, stale);
    let cells_same = mv.edits.is_empty()
        && b.body == a.body
        && styles.prefix_kept()
        && forced.is_empty()
        && !stale_here;
    let mut doc = frame(&f)?;
    let was = doc.root.clone();
    let (bf, af) = (frame(&b)?.root, frame(&a)?.root);

    if !mv.none() {
        around::move_refs(&mut doc.root, mv);
    }
    let mut out = (false, false);
    let body = if cells_same {
        f.body.to_string()
    } else {
        let (fd, bd, ad) = (
            scan::data(f.body, &px),
            scan::data(b.body, &Px::EMPTY),
            scan::data(a.body, &Px::EMPTY),
        );
        let t = Three {
            file: &fd,
            px: &px,
            before: &bd,
            after: &ad,
        };
        let extra = Extra {
            forced,
            stale,
            dynamic: dynamic.index.as_deref(),
            sheets,
        };
        let m = sheet::merge(&t, mv, styles, texts, &extra);
        dynamic.used |= m.dynamic;
        out = (true, m.formulas);
        if let Some((r1, c1, r2, c2)) = m.used {
            let r = if (r1, c1) == (r2, c2) {
                refs::cell_name(r1, c1)
            } else {
                format!("{}:{}", refs::cell_name(r1, c1), refs::cell_name(r2, c2))
            };
            if let Some(e) = child_mut(&mut doc.root, "dimension") {
                e.set_attr("ref", &r);
            }
        }
        m.body
    };

    // column widths and styles
    let (bc, ac) = (child(&bf, "cols"), child(&af, "cols"));
    if bc != ac || !mv.edits.is_empty() || !styles.prefix_kept() {
        let cols = sheet::merge_cols(child(&was, "cols"), bc, ac, mv.edits, &px, styles);
        drop_children(&mut doc.root, "cols");
        if let Some(c) = cols {
            place(&mut doc.root, c, &SHEET_ORDER);
        }
    }
    views(&mut doc.root, &bf, &af, &px);
    merged_cells(&mut doc.root, &bf, &af, mv, &px);
    if rules(&bf) != rules(&af) || !mv.edits.is_empty() {
        conditional(&mut doc.root, &was, &bf, &af, mv, styles, &px)?;
    }
    if let Some(c) = &d.color {
        tab_color(&mut doc.root, c, &px);
    }
    let mut rels = parts.rels(d.source.as_deref().unwrap_or(&d.part))?;
    if d.source.is_some() {
        copy_relations(parts, &mut doc.root, &mut rels, d)?;
        rels.changed = true;
    }
    links(
        &mut doc.root,
        &mut rels,
        &bf,
        &af,
        &d.links_before,
        &d.links,
        mv,
        &px,
    );
    if let Some(list) = d.filters.as_ref().filter(|_| d.own_filter) {
        match list.iter().find(|f| f.table.is_none()) {
            Some(f) if f.from_file => {}
            f => auto_filter(
                &mut doc.root,
                &was,
                f.filter(|f| f.shown),
                &SHEET_ORDER,
                &px,
            ),
        }
    }
    if !(mv.edits.is_empty() && mv.orders.is_empty()) && d.source.is_none() {
        move_parts(parts, &d.part, &rels, mv)?;
    }

    if rels.changed {
        parts.put_rels(&d.part, &rels);
    }
    if cells_same && doc.root == was && d.source.is_none() && !d.missing {
        return Ok(out);
    }
    let whole = if doc.root == was {
        format!(
            "{}<{t}>{body}</{t}>{}",
            f.head,
            f.tail,
            t = px.name("sheetData")
        )
    } else {
        let s = String::from_utf8(doc.to_bytes())?;
        let m = marker(&px);
        let at = s.find(&m).ok_or_else(bad)?;
        format!(
            "{}<{t}>{body}</{t}>{}",
            &s[..at],
            &s[at + m.len()..],
            t = px.name("sheetData")
        )
    };
    parts.put(&d.part, whole.into_bytes());
    if parts.get("[Content_Types].xml").is_some() {
        content_type(parts, &d.part, &format!("{CT}worksheet+xml"))?;
    }
    Ok(out)
}

/// Puts a filter into the sheet or table it is for, or takes it out.
fn auto_filter(root: &mut El, was: &El, f: Option<&Filter>, order: &[&str], px: &Px) {
    let new = f.map(|f| filters::write(f, child(was, "autoFilter"), child(root, "autoFilter"), px));
    drop_children(root, "autoFilter");
    drop_children(root, "sortState");
    if let Some(e) = new {
        place(root, e, order);
    }
}

// ---------------------------------------------------------------- around the cells

/// Frozen rows and columns, and grid lines.
fn views(root: &mut El, before: &El, after: &El, px: &Px) {
    let view = |r: &El| {
        child(r, "sheetViews")
            .and_then(|v| v.elements().next().cloned())
            .unwrap_or_default()
    };
    let (b, a) = (view(before), view(after));
    let split = |v: &El| {
        let p = child(v, "pane");
        (
            p.and_then(|p| p.attr("xSplit")).map(str::to_string),
            p.and_then(|p| p.attr("ySplit")).map(str::to_string),
        )
    };
    let pane = split(&b) != split(&a);
    let grid = b.attr("showGridLines") != a.attr("showGridLines");
    if !pane && !grid {
        return;
    }
    if child(root, "sheetViews").is_none() {
        let v = El::new(&px.name("sheetViews"))
            .with_child(El::new(&px.name("sheetView")).with_attr("workbookViewId", "0"));
        place(root, v, &SHEET_ORDER);
    }
    let Some(v) = child_mut(root, "sheetViews").and_then(|v| child_mut(v, "sheetView")) else {
        return;
    };
    if grid {
        match a.attr("showGridLines") {
            Some(g) => v.set_attr("showGridLines", g),
            None => v.remove_attr("showGridLines"),
        }
    }
    if pane {
        drop_children(v, "pane");
        drop_children(v, "selection");
        v.remove_attr("topLeftCell");
        let new = a
            .elements()
            .filter(|c| matches!(local(c), "pane" | "selection"))
            .map(|c| {
                let mut c = c.clone();
                c.name = px.name(&c.name);
                Node::El(c)
            });
        v.children.splice(0..0, new);
    }
}

fn merges(root: &El) -> BTreeSet<String> {
    child(root, "mergeCells")
        .map(|m| {
            m.elements()
                .filter_map(|c| c.attr("ref"))
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn merged_cells(root: &mut El, before: &El, after: &El, mv: &Moves, px: &Px) {
    let (b, a) = (merges(before), merges(after));
    if a == b && mv.edits.is_empty() {
        return;
    }
    drop_children(root, "mergeCells");
    if a.is_empty() {
        return;
    }
    let mut m = El::new(&px.name("mergeCells")).with_attr("count", &a.len().to_string());
    for r in a {
        m.children.push(Node::El(
            El::new(&px.name("mergeCell")).with_attr("ref", &r),
        ));
    }
    place(root, m, &SHEET_ORDER);
}

fn tab_color(root: &mut El, color: &Value, px: &Px) {
    if child(root, "sheetPr").is_none() {
        if color.is_null() {
            return;
        }
        place(root, El::new(&px.name("sheetPr")), &SHEET_ORDER);
    }
    let pr = child_mut(root, "sheetPr").unwrap();
    drop_children(pr, "tabColor");
    let mut c = El::new(&px.name("tabColor"));
    match color {
        Value::String(s) if s.len() == 7 => c.set_attr("rgb", &format!("FF{}", &s[1..])),
        Value::Array(v) if v.len() == 2 => {
            c.set_attr("theme", &v[0].to_string());
            if v[1].as_f64().unwrap_or(0.0) != 0.0 {
                c.set_attr("tint", &v[1].to_string());
            }
        }
        _ => return,
    }
    pr.children.insert(0, Node::El(c));
}

/// The conditional formats of a sheet: (range, rule), in order.
fn rules(root: &El) -> Vec<(String, El)> {
    root.elements()
        .filter(|e| local(e) == "conditionalFormatting")
        .flat_map(|c| {
            let r = c.attr("sqref").unwrap_or_default().to_string();
            c.elements()
                .filter(|e| local(e) == "cfRule")
                .map(move |e| (r.clone(), e.clone()))
        })
        .collect()
}

/// A rule without what says where it comes in the order.
fn bare(r: &(String, El)) -> (String, El) {
    let mut e = r.1.clone();
    e.remove_attr("priority");
    if e.attr("type") == Some("dataBar") {
        drop_children(&mut e, "extLst"); // its number depends on its place
    }
    (r.0.clone(), e)
}

fn conditional(
    root: &mut El,
    was: &El,
    before: &El,
    after: &El,
    mv: &Moves,
    styles: &mut Styles,
    px: &Px,
) -> Result<()> {
    let b = rules(before);
    let a = rules(after);
    // the same rules where they would be now
    let moved: Vec<Option<(String, El)>> = b
        .iter()
        .map(|(r, e)| {
            let r = refs::adjust_ranges(r, mv.edits);
            let mut e = e.clone();
            around::move_refs(&mut e, mv);
            (!r.is_empty()).then_some((r, e))
        })
        .collect();
    if moved.iter().flatten().map(bare).eq(a.iter().map(bare))
        && b.iter()
            .map(|r| r.1.attr("priority"))
            .eq(a.iter().map(|r| r.1.attr("priority")))
    {
        return Ok(()); // nothing but the moving, which is done
    }
    // pair the rules in the file with the engine's (it leaves out some)
    let mut keep: Vec<bool> = Vec::new();
    let mut taken = vec![false; a.len()];
    let mut j = 0;
    for (r, e) in rules(was) {
        let k = (j..b.len()).find(|k| b[*k].0 == r && b[*k].1.attr("type") == e.attr("type"));
        let Some(k) = k else {
            keep.push(true);
            continue;
        };
        j = k + 1;
        let same = moved[k]
            .as_ref()
            .map(bare)
            .and_then(|m| (0..a.len()).find(|n| !taken[*n] && bare(&a[*n]) == m));
        if let Some(n) = same {
            taken[n] = true;
        }
        keep.push(same.is_some());
    }
    // (rules whose cells were deleted are gone from `root` already)
    let mut n = 0;
    let gone: Vec<bool> = rules(was)
        .iter()
        .map(|(r, _)| refs::adjust_ranges(r, mv.edits).is_empty())
        .collect();
    let mut ids: Vec<String> = Vec::new();
    root.children.retain_mut(|c| {
        let Node::El(c) = c else { return true };
        if local(c) != "conditionalFormatting" {
            return true;
        }
        c.children.retain(|e| {
            let Node::El(e) = e else { return true };
            if local(e) != "cfRule" {
                return true;
            }
            while gone.get(n) == Some(&true) {
                n += 1;
            }
            let k = keep.get(n).copied().unwrap_or(true);
            n += 1;
            if !k && let Some(id) = find_local(e, "id") {
                ids.push(id.text());
            }
            k
        });
        c.elements().any(|e| local(e) == "cfRule")
    });
    if !ids.is_empty() {
        drop_extended(root, &ids);
    }
    // new and changed rules, in front of the others where the person put them there
    let new: Vec<&(String, El)> = a
        .iter()
        .zip(&taken)
        .filter(|(_, t)| !**t)
        .map(|(r, _)| r)
        .collect();
    let mut highest = 0;
    for e in root
        .elements()
        .filter(|e| local(e) == "conditionalFormatting")
    {
        for r in e.elements() {
            highest = highest.max(
                r.attr("priority")
                    .and_then(|p| p.parse::<i64>().ok())
                    .unwrap_or(0),
            );
        }
    }
    let first = |r: &El| {
        r.attr("priority")
            .and_then(|p| p.parse::<i64>().ok())
            .unwrap_or(1)
    };
    let old_first = a
        .iter()
        .zip(&taken)
        .filter(|(_, t)| **t)
        .map(|(r, _)| first(&r.1))
        .min();
    let ahead = new
        .iter()
        .filter(|r| old_first.is_none_or(|o| first(&r.1) < o))
        .count() as i64;
    if ahead > 0 {
        for c in &mut root.children {
            let Node::El(c) = c else { continue };
            if local(c) != "conditionalFormatting" {
                continue;
            }
            for r in &mut c.children {
                if let Node::El(r) = r
                    && let Some(p) = r.attr("priority").and_then(|p| p.parse::<i64>().ok())
                {
                    r.set_attr("priority", &(p + ahead).to_string());
                }
            }
        }
        highest += ahead;
    }
    let mut sorted = new.clone();
    sorted.sort_by_key(|r| first(&r.1));
    let mut front = 0;
    for (r, e) in sorted {
        let mut e = with_prefix(e, px);
        let p = if old_first.is_none_or(|o| first(&e) < o) {
            front += 1;
            front
        } else {
            highest += 1;
            highest
        };
        e.set_attr("priority", &p.to_string());
        if let Some(d) = e.attr("dxfId").and_then(|d| d.parse().ok()) {
            match styles.map_dxf(d) {
                Some(d) => e.set_attr("dxfId", &d.to_string()),
                None => e.remove_attr("dxfId"),
            }
        }
        // the newer half of a data bar lives in another place; plain bars do without
        drop_children(&mut e, "extLst");
        let mut c = El::new(&px.name("conditionalFormatting")).with_attr("sqref", r);
        c.children.push(Node::El(e));
        place(root, c, &SHEET_ORDER);
    }
    Ok(())
}

fn find_local<'a>(e: &'a El, name: &str) -> Option<&'a El> {
    e.elements().find_map(|c| {
        if local(c) == name {
            Some(c)
        } else {
            find_local(c, name)
        }
    })
}

/// Drops the newer halves of conditional formats that are gone.
fn drop_extended(e: &mut El, ids: &[String]) {
    e.children.retain_mut(|c| {
        let Node::El(c) = c else { return true };
        if local(c) == "conditionalFormatting" && c.name.contains(':') {
            c.children.retain(|r| !matches!(r, Node::El(r) if local(r) == "cfRule" && r.attr("id").is_some_and(|i| ids.iter().any(|x| x == i))));
            return c.elements().any(|r| local(r) == "cfRule");
        }
        let had = c.elements().next().is_some();
        if matches!(local(c), "extLst" | "ext" | "conditionalFormattings") {
            drop_extended(c, ids);
            return !had || c.elements().next().is_some();
        }
        true
    });
}

fn with_prefix(e: &El, px: &Px) -> El {
    let mut e = e.clone();
    if !px.is_empty() && !e.name.contains(':') {
        e.name = px.name(&e.name);
        e.children = e
            .children
            .iter()
            .map(|c| match c {
                Node::El(c) => Node::El(with_prefix(c, px)),
                t => t.clone(),
            })
            .collect();
    }
    e
}

/// A link: where it goes, and the hint it shows.
#[derive(PartialEq, Clone, Debug)]
struct Link {
    to: String,
    inside: Option<String>,
    tip: Option<String>,
}

fn link_map(root: &El, rels: &Rels) -> Vec<((u32, u32), Link)> {
    child(root, "hyperlinks")
        .map(|h| {
            h.elements()
                .filter_map(|e| {
                    let rid = e
                        .attrs
                        .iter()
                        .find(|(k, _)| k.ends_with(":id"))
                        .map(|a| a.1.as_str());
                    Some((
                        refs::parse_cell(e.attr("ref")?)?,
                        Link {
                            to: rid
                                .and_then(|r| rels.get(r))
                                .map(|r| r.target.clone())
                                .unwrap_or_default(),
                            inside: e.attr("location").map(str::to_string),
                            tip: e.attr("tooltip").map(str::to_string),
                        },
                    ))
                })
                .collect()
        })
        .unwrap_or_default()
}

#[allow(clippy::too_many_arguments)]
fn links(
    root: &mut El,
    rels: &mut Rels,
    before: &El,
    after: &El,
    brels: &Rels,
    arels: &Rels,
    mv: &Moves,
    px: &Px,
) {
    let b: HashMap<(u32, u32), Link> = link_map(before, brels)
        .into_iter()
        .filter_map(|((r, c), mut l)| {
            if let Some(n) = l
                .inside
                .as_ref()
                .filter(|_| l.to.is_empty())
                .and_then(|i| mv.formula(i))
            {
                l.inside = Some(n);
            }
            Some((refs::map_cell(r, c, mv.edits, mv.orders)?, l))
        })
        .collect();
    let a: HashMap<(u32, u32), Link> = link_map(after, arels).into_iter().collect();
    let mut changed: BTreeSet<(u32, u32)> = BTreeSet::new();
    for k in b.keys().chain(a.keys()) {
        // (the engine does not move the target of a link inside the workbook)
        let same = match (b.get(k), a.get(k)) {
            (Some(x), Some(y)) => {
                x == y || (x.to.is_empty() && y.to.is_empty() && x.tip == y.tip && !mv.none())
            }
            _ => false,
        };
        if !same {
            changed.insert(*k);
        }
    }
    if changed.is_empty() {
        return;
    }
    let mut add: BTreeSet<(u32, u32)> = changed
        .iter()
        .filter(|k| a.contains_key(k))
        .copied()
        .collect();
    if let Some(h) = child_mut(root, "hyperlinks") {
        h.children.retain(|e| {
            let Node::El(e) = e else { return true };
            let Some(area) = e.attr("ref").and_then(Area::parse) else {
                return true;
            };
            let hit = changed.iter().any(|(r, c)| {
                (area.r1.n..=area.r2.n).contains(r) && (area.c1.n..=area.c2.n).contains(c)
            });
            if hit {
                // a link over several cells: the others keep theirs, one by one
                add.extend(a.keys().filter(|(r, c)| {
                    (area.r1.n..=area.r2.n).contains(r) && (area.c1.n..=area.c2.n).contains(c)
                }));
            }
            !hit
        });
    }
    if !add.is_empty() {
        if child(root, "hyperlinks").is_none() {
            place(root, El::new(&px.name("hyperlinks")), &SHEET_ORDER);
        }
        let ns = root
            .attrs
            .iter()
            .find(|(k, v)| k.starts_with("xmlns:") && v == REL.trim_end_matches('/'))
            .map(|(k, _)| k[6..].to_string());
        let ns = ns.unwrap_or_else(|| {
            root.set_attr("xmlns:r", REL.trim_end_matches('/'));
            "r".into()
        });
        let h = child_mut(root, "hyperlinks").unwrap();
        for (r, c) in add {
            let l = &a[&(r, c)];
            let mut e = El::new(&px.name("hyperlink")).with_attr("ref", &refs::cell_name(r, c));
            if !l.to.is_empty() {
                let id = rels.add("hyperlink", &l.to, true);
                e.set_attr(&format!("{ns}:id"), &id);
            }
            if let Some(i) = &l.inside {
                e.set_attr("location", i);
            }
            if let Some(t) = &l.tip {
                e.set_attr("tooltip", t);
            }
            h.children.push(Node::El(e));
        }
    }
    if child(root, "hyperlinks").is_some_and(|h| h.elements().next().is_none()) {
        drop_children(root, "hyperlinks");
    }
}

// ---------------------------------------------------------------- parts that belong to a sheet

/// Pictures, charts, comments and pivot tables move with their cells.
fn move_parts(parts: &mut Parts, sheet: &str, rels: &Rels, mv: &Moves) -> Result<()> {
    let dir = dir_of(sheet).to_string();
    for r in rels.list.iter().filter(|r| !r.external) {
        let path = resolve(&dir, &r.target);
        let kind = r.typ.rsplit('/').next().unwrap_or_default();
        match kind {
            "drawing" => {
                let mut d = parts.doc(&path)?;
                let own = HashSet::new();
                around::move_drawing(
                    &mut d.root,
                    &Moves {
                        edits: mv.edits,
                        orders: &[],
                        shifts: &[],
                        own: &own,
                    },
                );
                parts.put(&path, d.to_bytes());
            }
            "comments" | "threadedComment" => {
                let mut d = parts.doc(&path)?;
                around::move_comments(&mut d.root, mv);
                parts.put(&path, d.to_bytes());
            }
            "vmlDrawing" => {
                let v = parts.text(&path)?;
                let n = around::move_vml(&v, mv);
                parts.put(&path, n.into_bytes());
            }
            "pivotTable" => {
                let mut d = parts.doc(&path)?;
                if let Some(l) = child_mut(&mut d.root, "location")
                    && let Some(r) = l
                        .attr("ref")
                        .map(|r| refs::adjust_ranges(r, mv.edits))
                        .filter(|r| !r.is_empty() && !r.contains(' '))
                {
                    l.set_attr("ref", &r);
                    parts.put(&path, d.to_bytes());
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Where a pivot table gets its data.
fn pivot_source(parts: &mut Parts, name: &str, shifts: &[Shift]) -> Result<()> {
    let mut d = parts.doc(name)?;
    let Some(s) =
        child_mut(&mut d.root, "cacheSource").and_then(|c| child_mut(c, "worksheetSource"))
    else {
        return Ok(());
    };
    let (Some(r), Some(sh)) = (
        s.attr("ref").map(str::to_string),
        s.attr("sheet").map(str::to_string),
    ) else {
        return Ok(());
    };
    let mut found = None;
    let f = format!("{}!{r}", refs::quote_sheet(&sh, None));
    let Some(n) = refs::adjust(&f, shifts, &|_| false) else {
        return Ok(());
    };
    refs::rewrite(&n, &mut |x| {
        found = x.sheet.cloned().zip(x.area);
        refs::Put::Keep
    });
    if let Some((sh, a)) = found {
        s.set_attr("ref", &a.text());
        s.set_attr("sheet", &sh.name);
        parts.put(name, d.to_bytes());
    }
    Ok(())
}

/// The text a cell of the engine's sheet holds, and whether it is text at all.
fn cell_text(data: &scan::Data, texts: &Texts, r: u32, c: u32) -> (String, bool) {
    let Some(v) = data.cell(r, c).map(|c| c.content(&Px::EMPTY)) else {
        return (String::new(), false);
    };
    let raw = v.value.unwrap_or_default();
    match v.typ {
        "s" => (
            texts.text(raw.parse().unwrap_or(usize::MAX)),
            v.formula.is_none(),
        ),
        "str" => (unescape(raw), v.formula.is_none()),
        "b" => (if raw == "1" { "TRUE" } else { "FALSE" }.to_string(), false),
        _ => (raw.to_string(), false),
    }
}

/// Column names write line breaks as `_x000a_`.
fn column_name(s: &str, write: bool) -> String {
    if write {
        s.replace("\r\n", "\n").replace('\n', "_x000a_")
    } else {
        s.replace("_x000a_", "\n")
            .replace("_x000A_", "\n")
            .replace("_x000d_", "")
            .replace("_x000D_", "")
    }
}

/// Tables: their range, and the names of their columns, which must be what the
/// header cells say. Puts names into header cells that have to have one.
fn tables(
    parts: &mut Parts,
    d: &Todo,
    mv: &Moves,
    texts: &Texts,
    forced: &mut Forced,
    stale: &mut Vec<String>,
) -> Result<()> {
    let mut rels = parts.rels(&d.part)?;
    let dir = dir_of(&d.part).to_string();
    let list: Vec<Rel> = rels
        .list
        .iter()
        .filter(|r| r.typ.ends_with("/table"))
        .cloned()
        .collect();
    if list.is_empty() {
        return Ok(());
    }
    let (Some(b), Some(a)) = (scan::split(&d.before), scan::split(&d.after)) else {
        return Ok(());
    };
    let chosen: Vec<&Filter> = d
        .filters
        .iter()
        .flatten()
        .filter(|f| f.table.is_some() && !f.from_file)
        .collect();
    if mv.none() && b.body == a.body && chosen.is_empty() {
        return Ok(());
    }
    let (bd, ad) = (
        scan::data(b.body, &Px::EMPTY),
        scan::data(a.body, &Px::EMPTY),
    );
    let mut lost: Vec<String> = Vec::new();
    for r in list {
        let path = resolve(&dir, &r.target);
        let mut doc = parts.doc(&path)?;
        let root = &mut doc.root;
        let was = root.clone();
        let Some(old) = root.attr("ref").and_then(Area::parse) else {
            continue;
        };
        let num =
            |e: &El, k: &str, d: u32| e.attr(k).and_then(|v| v.parse::<u32>().ok()).unwrap_or(d);
        let (header, totals) = (
            num(root, "headerRowCount", 1),
            num(root, "totalsRowCount", 0),
        );
        let names: Vec<String> = [root.attr("displayName"), root.attr("name")]
            .into_iter()
            .flatten()
            .map(|n| format!("{}[", n.to_lowercase()))
            .collect();
        let new = mv.edits.iter().try_fold(old, |a, e| a.edit(e));
        let header_gone = header > 0 && refs::map(Axis::Row, old.r1.n, mv.edits).is_none();
        let totals_gone = totals > 0 && refs::map(Axis::Row, old.r2.n, mv.edits).is_none();
        let totals = if totals_gone { 0 } else { totals };
        let Some(new) = new.filter(|n| !header_gone && n.r2.n - n.r1.n + 1 > header + totals)
        else {
            // what is left is just cells
            stale.extend(names);
            lost.push(r.id.clone());
            parts.remove(&path);
            continue;
        };
        let mut broken = false;
        root.set_attr("ref", &new.text());
        if totals_gone {
            root.remove_attr("totalsRowCount");
            root.set_attr("totalsRowShown", "0");
        }
        if let Some(f) = child_mut(root, "autoFilter")
            && !around::move_refs(
                f,
                &Moves {
                    edits: mv.edits,
                    orders: &[],
                    shifts: &[],
                    own: mv.own,
                },
            )
        {
            drop_children(root, "autoFilter");
        }
        if let Some(s) = child_mut(root, "sortState")
            && !around::move_refs(
                s,
                &Moves {
                    edits: mv.edits,
                    orders: &[],
                    shifts: &[],
                    own: mv.own,
                },
            )
        {
            drop_children(root, "sortState");
        }
        let table = root.attr("displayName").or(root.attr("name"));
        if let Some(f) = chosen.iter().find(|f| f.table.as_deref() == table) {
            let px = Px::of(&root.name);
            let order = ["autoFilter", "sortState", "tableColumns", "tableStyleInfo"];
            auto_filter(root, &was, Some(*f).filter(|f| f.shown), &order, &px);
        }
        let Some(cols) = child_mut(root, "tableColumns") else {
            continue;
        };
        let prefix = split_prefix(&cols.name).0.to_string();
        let had: Vec<El> = cols.elements().cloned().collect();
        let mut next = had.iter().map(|e| num(e, "id", 0)).max().unwrap_or(0) + 1;
        let mut list: Vec<El> = Vec::new();
        for c in new.c1.n..=new.c2.n {
            let src =
                refs::unmap(Axis::Col, c, mv.edits).filter(|s| (old.c1.n..=old.c2.n).contains(s));
            let mut e = match src.and_then(|s| had.get((s - old.c1.n) as usize)) {
                Some(e) => e.clone(),
                None => {
                    broken = true;
                    next += 1;
                    El::new(&format!("{prefix}tableColumn"))
                        .with_attr("id", &(next - 1).to_string())
                        .with_attr("name", "")
                }
            };
            if header > 0 {
                let name = column_name(e.attr("name").unwrap_or_default(), false);
                let (now, is_text) = cell_text(&ad, texts, new.r1.n, c);
                let before = src.map(|s| cell_text(&bd, texts, old.r1.n, s).0);
                if before.as_deref() != Some(now.as_str()) || name.is_empty() {
                    broken |= !name.is_empty();
                    let taken = |n: &str, list: &[El]| {
                        list.iter().any(|e| {
                            e.attr("name").is_some_and(|x| {
                                column_name(x, false).to_lowercase() == n.to_lowercase()
                            })
                        })
                    };
                    let base = if now.trim().is_empty() {
                        "Column".to_string()
                    } else {
                        now.clone()
                    };
                    let mut pick = if now.trim().is_empty() {
                        format!("Column{}", c - new.c1.n + 1)
                    } else {
                        now.clone()
                    };
                    let mut k = 2;
                    while taken(&pick, &list)
                        || (now.trim().is_empty()
                            && had.iter().any(|e| e.attr("name") == Some(&pick)))
                    {
                        pick = format!("{base}{k}");
                        k += 1;
                    }
                    if pick != now || !is_text {
                        forced.insert((new.r1.n, c), pick.clone());
                    }
                    e.set_attr("name", &column_name(&pick, true));
                }
            }
            list.push(e);
        }
        broken |= list.len() != had.len();
        if broken {
            // formulas that name its columns are written out instead
            stale.extend(names.clone());
        }
        for e in &mut list {
            for k in ["calculatedColumnFormula", "totalsRowFormula"] {
                let Some(f) = child_mut(e, k) else { continue };
                let t = f.text();
                if broken && names.iter().any(|n| t.to_lowercase().contains(n.as_str())) {
                    drop_children(e, k);
                    if k == "totalsRowFormula" {
                        e.remove_attr("totalsRowFunction");
                    }
                } else if let Some(n) = mv.formula(&t) {
                    f.children = vec![Node::Text(n)];
                }
            }
        }
        cols.set_attr("count", &list.len().to_string());
        cols.children = list.into_iter().map(Node::El).collect();
        if *root != was {
            parts.put(&path, doc.to_bytes());
        }
    }
    if !lost.is_empty() {
        rels.list.retain(|r| !lost.contains(&r.id));
        parts.put_rels(&d.part, &rels);
    }
    Ok(())
}

/// A copied sheet: what its parts are about is copied too, where that is possible.
fn copy_relations(parts: &mut Parts, root: &mut El, rels: &mut Rels, d: &Todo) -> Result<()> {
    let src = d.source.as_deref().unwrap();
    let (from, to) = (dir_of(src).to_string(), dir_of(&d.part).to_string());
    let mut kept = Vec::new();
    for r in &rels.list {
        let kind = r.typ.rsplit('/').next().unwrap_or_default().to_string();
        if r.external || matches!(kind.as_str(), "hyperlink" | "image") {
            kept.push(r.clone());
            continue;
        }
        // tables, comments and pivot tables need names and numbers of their own
        if kind != "drawing" {
            continue;
        }
        let path = resolve(&from, &r.target);
        let copy = copy_part(parts, &path)?;
        kept.push(Rel {
            target: relative(&to, &copy),
            ..r.clone()
        });
    }
    rels.list = kept;
    let known: Vec<String> = rels.list.iter().map(|r| r.id.clone()).collect();
    root.children.retain(|c| {
        let Node::El(c) = c else { return true };
        let rid = c
            .attrs
            .iter()
            .find(|(k, _)| k.ends_with(":id"))
            .map(|a| a.1.clone());
        match local(c) {
            "tableParts" | "controls" | "oleObjects" | "customSheetViews" | "customProperties"
            | "legacyDrawing" | "legacyDrawingHF" => false,
            "drawing" | "picture" => rid.is_none_or(|r| known.contains(&r)),
            "AlternateContent" => false,
            _ => true,
        }
    });
    if let Some(p) = child_mut(root, "pageSetup") {
        p.attrs.retain(|(k, _)| !k.ends_with(":id")); // the printer's own settings
    }
    if let Some(p) = child_mut(root, "sheetPr") {
        p.remove_attr("codeName");
    }
    Ok(())
}

/// Copies a part and what belongs to it (a drawing with its charts).
fn copy_part(parts: &mut Parts, path: &str) -> Result<String> {
    let new = parts.fresh(path);
    let data = parts
        .get(path)
        .with_context(|| format!("{path} is missing"))?;
    parts.put(&new, data);
    if let Some(ct) = type_of(parts, path)? {
        content_type(parts, &new, &ct)?;
    }
    let mut rels = parts.rels(path)?;
    if rels.list.is_empty() {
        return Ok(new);
    }
    let dir = dir_of(path).to_string();
    for r in &mut rels.list {
        let kind = r.typ.rsplit('/').next().unwrap_or_default();
        if r.external
            || !matches!(
                kind,
                "chart"
                    | "chartEx"
                    | "chartUserShapes"
                    | "chartStyle"
                    | "chartColorStyle"
                    | "package"
                    | "themeOverride"
            )
        {
            continue;
        }
        let copy = copy_part(parts, &resolve(&dir, &r.target))?;
        r.target = relative(&dir, &copy);
    }
    parts.put_rels(&new, &rels);
    Ok(new)
}

// ---------------------------------------------------------------- the workbook part

#[allow(clippy::too_many_arguments)]
fn workbook(
    parts: &mut Parts,
    book: &mut Book,
    bb: &Book,
    ab: &Book,
    tabs: &[Tab],
    origin: &[Option<usize>],
    paths: &[String],
    todo: &[Todo],
    shifts: &[Shift],
    stale: &[String],
    info: &Value,
    content: bool,
) -> Result<()> {
    let px = Px::of(&book.doc.root.name);
    let dir = dir_of(&book.path).to_string();
    // the sheets in their order, each with its place in the file's list
    let old: Vec<El> = child(&book.doc.root, "sheets")
        .map(|s| {
            s.elements()
                .filter(|e| local(e) == "sheet")
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    let ns = old
        .iter()
        .flat_map(|e| &e.attrs)
        .find_map(|(k, _)| k.strip_suffix(":id"))
        .unwrap_or("r")
        .to_string();
    let mut list: Vec<(El, Option<usize>, Option<usize>)> = Vec::new(); // (element, tab, in the file)
    for (i, t) in tabs.iter().enumerate() {
        let a = &ab.sheets[i];
        let o = t.from.filter(|_| !t.copy).and_then(|f| origin[f]);
        let mut e = match o {
            Some(o) => old[o].clone(),
            None => {
                let rid = book
                    .rels
                    .add("worksheet", &relative(&dir, &paths[i]), false);
                El::new(&px.name("sheet"))
                    .with_attr("name", "")
                    .with_attr("sheetId", &a.id)
                    .with_attr(&format!("{ns}:id"), &rid)
            }
        };
        // (as the file writes it, unless it was renamed)
        if o.is_none() || t.from.is_none_or(|f| bb.sheets[f].name != a.name) {
            e.set_attr("name", &a.name);
        }
        let state = o.map_or("visible", |o| book.sheets[o].state.as_str());
        if state != a.state {
            if a.state == "visible" {
                e.remove_attr("state");
            } else {
                e.set_attr("state", &a.state);
            }
        }
        list.push((e, Some(i), o));
    }
    // sheets that are a chart stay after the sheet they came after
    for (o, s) in book.sheets.iter().enumerate().filter(|(_, s)| !s.cells) {
        let _ = s;
        let at = (0..o)
            .rev()
            .find_map(|p| list.iter().position(|l| l.2 == Some(p)))
            .map_or(0, |p| p + 1);
        list.insert(at, (old[o].clone(), None, Some(o)));
    }
    let used: HashSet<&str> = list.iter().filter_map(|l| l.0.attr("sheetId")).collect();
    if used.len() != list.len() {
        bail!("two sheets have the same number");
    }
    let same_list = list.len() == old.len() && list.iter().zip(&old).all(|(l, o)| l.0 == *o);
    let new_index = |o: usize| list.iter().position(|l| l.2 == Some(o));
    if !same_list {
        // sheets that are gone
        for (o, e) in old.iter().enumerate() {
            if new_index(o).is_none()
                && let Some(rid) = e.attr(&format!("{ns}:id"))
            {
                book.rels.list.retain(|r| r.id != rid);
                book.rels.changed = true;
            }
        }
        if let Some(s) = child_mut(&mut book.doc.root, "sheets") {
            s.children = list.iter().map(|l| Node::El(l.0.clone())).collect();
        }
        app_properties(parts)?;
    }

    // the sheet that shows when the file opens: the one that shows now
    let stays = same_list && info["active"] == info["opened"];
    if let Some(active) = info["active"]
        .as_u64()
        .map(|a| a as usize)
        .and_then(|a| list.iter().position(|l| l.1 == Some(a)))
        .filter(|_| !stays)
    {
        let views =
            child_mut(&mut book.doc.root, "bookViews").and_then(|v| child_mut(v, "workbookView"));
        if let Some(v) = views {
            let was: usize = v
                .attr("activeTab")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            if was != active {
                if active == 0 {
                    v.remove_attr("activeTab");
                } else {
                    v.set_attr("activeTab", &active.to_string());
                }
            }
            if v.attr("firstSheet")
                .and_then(|v| v.parse::<usize>().ok())
                .is_some_and(|f| f > active || f >= list.len())
            {
                v.remove_attr("firstSheet");
            }
        }
        for (n, l) in list.iter().enumerate() {
            let path = match (l.1, l.2) {
                (Some(t), _) => paths[t].clone(),
                (_, Some(o)) => book.sheets[o].path.clone(),
                _ => continue,
            };
            let xml = parts.text(&path)?;
            if let Some(x) = select_tab(&xml, n == active) {
                parts.put(&path, x.into_bytes());
            }
        }
    }

    let filtered = |t: usize| -> Option<Vec<Filter>> {
        todo[t].filters.clone().filter(|_| todo[t].own_filter)
    };
    names(
        book, bb, ab, tabs, origin, &list, shifts, stale, &filtered, &px,
    )?;

    // Excel works everything out again when it opens the file
    if content {
        if child(&book.doc.root, "calcPr").is_none() {
            place(&mut book.doc.root, El::new(&px.name("calcPr")), &BOOK_ORDER);
        }
        child_mut(&mut book.doc.root, "calcPr")
            .unwrap()
            .set_attr("fullCalcOnLoad", "1");
    }
    Ok(())
}

/// Only the sheet that shows is selected: with two selected, Excel would change both.
fn select_tab(xml: &str, on: bool) -> Option<String> {
    let a = xml
        .find("sheetView ")
        .filter(|a| xml[..*a].ends_with(['<', ':']))?;
    let z = a + xml[a..].find('>')?;
    let tag = &xml[a..z];
    let is = matches!(
        scan::attr(&tag["sheetView".len()..], "tabSelected"),
        Some("1" | "true")
    );
    if is == on {
        return None;
    }
    let new = if on {
        let base = tag
            .replace(" tabSelected=\"0\"", "")
            .replace(" tabSelected=\"false\"", "");
        base.replacen("sheetView ", "sheetView tabSelected=\"1\" ", 1)
    } else {
        tag.replace(" tabSelected=\"1\"", "")
            .replace(" tabSelected=\"true\"", "")
    };
    Some(format!("{}{new}{}", &xml[..a], &xml[z..]))
}

type Named = (String, Option<usize>, String);

#[allow(clippy::too_many_arguments)]
fn names(
    book: &mut Book,
    bb: &Book,
    ab: &Book,
    tabs: &[Tab],
    origin: &[Option<usize>],
    list: &[(El, Option<usize>, Option<usize>)],
    shifts: &[Shift],
    stale: &[String],
    filtered: &dyn Fn(usize) -> Option<Vec<Filter>>,
    px: &Px,
) -> Result<()> {
    let read = |b: &Book| -> Vec<Named> {
        child(&b.doc.root, "definedNames")
            .map(|d| {
                d.elements()
                    .map(|e| {
                        (
                            e.attr("name").unwrap_or_default().to_string(),
                            e.attr("localSheetId").and_then(|v| v.parse().ok()),
                            e.text(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    };
    let (mut b, mut a) = (read(bb), read(ab));
    let sheet_now = |f: usize| tabs.iter().position(|t| t.from == Some(f) && !t.copy);
    let own =
        |s: Option<usize>| -> HashSet<usize> { s.map(|t| tabs[t].own.clone()).unwrap_or_default() };
    // which of the engine's sheets a sheet of the file is
    let engine_of = |o: usize| origin.iter().position(|x| *x == Some(o));
    // Excel keeps the area of a sheet's filter in a hidden name. The engine leaves
    // it out.
    const FILTER: &str = "_xlnm._FilterDatabase";
    let in_file = child(&book.doc.root, "definedNames");
    for e in in_file.iter().flat_map(|d| d.elements()) {
        if e.attr("name") != Some(FILTER) {
            continue;
        }
        let scope = e.attr("localSheetId").and_then(|v| v.parse::<usize>().ok());
        let Some(t) = scope.and_then(engine_of) else {
            continue;
        };
        let text = e.text();
        if let Some(now) = sheet_now(t) {
            let o = own(Some(now));
            let moved = refs::adjust(&text, shifts, &|i| o.contains(&i));
            let moved = moved.unwrap_or_else(|| text.clone());
            a.push((FILTER.to_string(), Some(now), moved));
        }
        b.push((FILTER.to_string(), Some(t), text));
    }
    for (t, s) in ab.sheets.iter().enumerate() {
        let Some(list) = filtered(t) else { continue };
        let own = list.iter().find(|f| f.table.is_none());
        if own.is_some_and(|f| f.from_file) {
            continue;
        }
        a.retain(|(n, scope, _)| !(n.eq_ignore_ascii_case(FILTER) && *scope == Some(t)));
        if let Some(f) = own.filter(|f| f.shown) {
            let sheet = refs::quote_sheet(&s.name, None);
            let (c1, c2) = (refs::col_name(f.column1), refs::col_name(f.column2));
            let text = format!("{sheet}!${c1}${}:${c2}${}", f.row1, f.row2);
            a.push((FILTER.to_string(), Some(t), text));
        }
    }
    let mut edited: Vec<Named> = Vec::new(); // names the person changed or added
    let mut dropped: Vec<Named> = Vec::new();
    let key = |n: &str| n.to_lowercase();
    let mut left: Vec<Named> = a.clone();
    for (n, s, f) in &b {
        let now = match s {
            Some(f) => match sheet_now(*f) {
                Some(t) => Some(t),
                None => continue, // went with its sheet
            },
            None => None,
        };
        let o = own(now);
        let moved = refs::adjust(f, shifts, &|i| o.contains(&i)).unwrap_or(f.clone());
        match left
            .iter()
            .position(|(n2, s2, _)| key(n) == key(n2) && now == *s2)
        {
            Some(p) => {
                let x = left.remove(p);
                let table = stale
                    .iter()
                    .any(|t| x.2.to_lowercase().contains(t.as_str()));
                if x.0 != *n || (x.2 != *f && x.2 != moved && !table) {
                    edited.push(x);
                }
            }
            None => dropped.push((n.clone(), now, f.clone())),
        }
    }
    let builtin = |n: &str| n.to_lowercase().starts_with("_xlnm.");
    // (a copied sheet brings its names along)
    edited.extend(left.into_iter().filter(|n| !n.0.is_empty()));
    let tab_place = |t: usize| list.iter().position(|l| l.1 == Some(t));
    if child(&book.doc.root, "definedNames").is_none() {
        if edited.is_empty() {
            return Ok(());
        }
        place(
            &mut book.doc.root,
            El::new(&px.name("definedNames")),
            &BOOK_ORDER,
        );
    }
    let d = child_mut(&mut book.doc.root, "definedNames").unwrap();
    let had_names = d.elements().next().is_some();
    d.children.retain_mut(|e| {
        let Node::El(e) = e else { return true };
        let name = e.attr("name").unwrap_or_default().to_string();
        let scope = e.attr("localSheetId").and_then(|v| v.parse::<usize>().ok());
        let mut now = None;
        if let Some(o) = scope {
            let Some(p) = list.iter().position(|l| l.2 == Some(o)) else {
                return false;
            };
            now = engine_of(o).and_then(sheet_now);
            if p != o {
                e.set_attr("localSheetId", &p.to_string());
            }
        }
        let hit = |l: &[Named]| {
            l.iter()
                .position(|(n, s, _)| key(n) == key(&name) && *s == now)
        };
        if hit(&dropped).is_some() {
            return false;
        }
        if let Some(p) = hit(&edited) {
            let x = edited.remove(p);
            e.set_attr("name", &x.0);
            e.children = vec![Node::Text(x.2)];
            return true;
        }
        let o = own(now);
        let text = e.text();
        if let Some(n) = refs::adjust(&text, shifts, &|i| o.contains(&i)) {
            // a print area or filter whose cells are gone goes too
            if builtin(&name) && n.contains("#REF!") {
                return false;
            }
            e.children = vec![Node::Text(n)];
        }
        true
    });
    for (n, s, f) in edited {
        let mut e = El::new(&px.name("definedName")).with_attr("name", &n);
        if let Some(t) = s {
            match tab_place(t) {
                Some(p) => e.set_attr("localSheetId", &p.to_string()),
                None => continue,
            }
        }
        if builtin(&n) && n.to_lowercase().contains("filterdatabase") {
            e.set_attr("hidden", "1");
        }
        e.children = vec![Node::Text(f)];
        d.children.push(Node::El(e));
    }
    if had_names && d.elements().next().is_none() {
        drop_children(&mut book.doc.root, "definedNames");
    }
    Ok(())
}

/// The list of sheets in the file's properties would be wrong; it is optional.
fn app_properties(parts: &mut Parts) -> Result<()> {
    let root = parts.rels("")?;
    if let Some(p) = root
        .of_type("/extended-properties")
        .map(|r| resolve("", &r.target))
        && let Ok(mut d) = parts.doc(&p)
    {
        drop_children(&mut d.root, "TitlesOfParts");
        drop_children(&mut d.root, "HeadingPairs");
        parts.put(&p, d.to_bytes());
    }
    Ok(())
}

// ---------------------------------------------------------------- the package

fn type_of(parts: &Parts, part: &str) -> Result<Option<String>> {
    let d = parts.doc("[Content_Types].xml")?;
    let name = format!("/{part}").to_lowercase();
    Ok(d.root
        .elements()
        .find(|e| {
            local(e) == "Override" && e.attr("PartName").is_some_and(|p| p.to_lowercase() == name)
        })
        .and_then(|e| e.attr("ContentType"))
        .map(str::to_string))
}

fn content_type(parts: &mut Parts, part: &str, typ: &str) -> Result<()> {
    if type_of(parts, part)?.is_some() {
        return Ok(());
    }
    let mut d = parts.doc("[Content_Types].xml")?;
    let name = Px::of(&d.root.name).name("Override");
    d.root.children.push(Node::El(
        El::new(&name)
            .with_attr("PartName", &format!("/{part}"))
            .with_attr("ContentType", typ),
    ));
    parts.put("[Content_Types].xml", d.to_bytes());
    Ok(())
}

/// Adds a part that belongs to the workbook.
fn add_part(
    parts: &mut Parts,
    book: &mut Book,
    file: &str,
    rel: &str,
    typ: &str,
) -> Result<String> {
    let dir = dir_of(&book.path).to_string();
    let path = if dir.is_empty() {
        file.to_string()
    } else {
        format!("{dir}/{file}")
    };
    book.rels.add(rel, file, false);
    content_type(parts, &path, typ)?;
    Ok(path)
}

fn drop_part(parts: &mut Parts, book: &mut Book, kind: &str) {
    if let Some(p) = book.part(kind) {
        parts.remove(&p);
        book.rels.list.retain(|r| !r.typ.ends_with(kind));
        book.rels.changed = true;
    }
}

/// Array formulas that grow and shrink by themselves have a mark, explained in
/// a part of its own.
struct Dynamic {
    index: Option<String>,
    used: bool,
    missing: bool,
}

impl Dynamic {
    fn find(parts: &Parts, book: &Book) -> Dynamic {
        let Some(d) = book.part("/sheetMetadata").and_then(|p| parts.doc(&p).ok()) else {
            return Dynamic {
                index: Some("1".into()),
                used: false,
                missing: true,
            };
        };
        let index = (|| {
            let t = child(&d.root, "metadataTypes")?
                .elements()
                .position(|e| e.attr("name") == Some("XLDAPR"))?
                + 1;
            let c = child(&d.root, "cellMetadata")?;
            let n = c
                .elements()
                .position(|b| b.elements().any(|r| r.attr("t") == Some(&t.to_string())))?
                + 1;
            Some(n.to_string())
        })();
        Dynamic {
            index,
            used: false,
            missing: false,
        }
    }

    fn finish(&self, parts: &mut Parts, book: &mut Book) -> Result<()> {
        if self.used && self.missing {
            let p = add_part(
                parts,
                book,
                "metadata.xml",
                "sheetMetadata",
                &format!("{CT}sheetMetadata+xml"),
            )?;
            parts.put(&p, METADATA.as_bytes().to_vec());
        }
        Ok(())
    }
}

const METADATA: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<metadata xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\" xmlns:xda=\"http://schemas.microsoft.com/office/spreadsheetml/2017/dynamicarray\"><metadataTypes count=\"1\"><metadataType name=\"XLDAPR\" minSupportedVersion=\"120000\" copy=\"1\" pasteAll=\"1\" pasteValues=\"1\" merge=\"1\" splitFirst=\"1\" rowColShift=\"1\" clearFormats=\"1\" clearComments=\"1\" assign=\"1\" coerce=\"1\" cellMeta=\"1\"/></metadataTypes><futureMetadata name=\"XLDAPR\" count=\"1\"><bk><extLst><ext uri=\"{bdbb8cdc-fa1e-496e-a857-3c3f30c029c3}\"><xda:dynamicArrayProperties fDynamic=\"1\" fCollapsed=\"0\"/></ext></extLst></bk></futureMetadata><cellMetadata count=\"1\"><bk><rc t=\"1\" v=\"0\"/></bk></cellMetadata></metadata>";

/// Of the strings some cell stopped using, those that no cell uses now.
fn still_unused(
    parts: &Parts,
    paths: &[String],
    book: &Book,
    mut freed: HashSet<usize>,
) -> Result<HashSet<usize>> {
    let _ = book;
    for p in paths {
        let xml = parts.text(p)?;
        let Some(s) = scan::split(&xml) else { continue };
        for c in &scan::data(s.body, &s.px).cells {
            if scan::attr(c.attrs, "t") == Some("s")
                && let Some(n) = c
                    .content(&s.px)
                    .value
                    .and_then(|v| v.trim().parse::<usize>().ok())
            {
                freed.remove(&n);
            }
        }
        if freed.is_empty() {
            break;
        }
    }
    Ok(freed)
}

/// The colours and fonts of the theme, if the person chose another one.
fn theme(parts: &mut Parts, book: &Book, bp: &Parts, ap: &Parts) -> Result<()> {
    let p = "xl/theme/theme1.xml";
    let (b, a) = (bp.get(p), ap.get(p));
    if a.is_none() || a == b {
        return Ok(());
    }
    let a = parse(&a.unwrap())?.root;
    let Some(path) = book.part("/theme") else {
        return Ok(());
    };
    let mut d = parts.doc(&path)?;
    let Some(new) = child(&a, "themeElements") else {
        return Ok(());
    };
    if let Some(old) = child_mut(&mut d.root, "themeElements") {
        for k in ["clrScheme", "fontScheme"] {
            if let (Some(n), Some(o)) = (child(new, k), child_mut(old, k)) {
                *o = n.clone();
            }
        }
        parts.put(&path, d.to_bytes());
    }
    Ok(())
}

/// Parts nothing refers to any more (of a deleted sheet) are left out.
fn orphans(parts: &mut Parts, pkg: &Package) -> Result<()> {
    let reach = |parts: &Parts| -> HashSet<String> {
        let mut seen = HashSet::new();
        let mut todo = vec![String::new()];
        while let Some(p) = todo.pop() {
            let Ok(r) = parts.rels(&p) else { continue };
            for r in r.list.iter().filter(|r| !r.external) {
                let t = resolve(dir_of(&p), &r.target).to_lowercase();
                if seen.insert(t.clone()) {
                    todo.push(t);
                }
            }
        }
        seen
    };
    let before = reach(&Parts::of(pkg));
    let after = reach(parts);
    let mut gone: Vec<String> = Vec::new();
    for n in &pkg.names {
        let l = n.to_lowercase();
        if before.contains(&l) && !after.contains(&l) {
            gone.push(n.clone());
            let r = parts.real(&rels_path(n));
            if pkg.names.contains(&r) {
                gone.push(r);
            }
        }
    }
    for g in &gone {
        parts.remove(g);
    }
    if !gone.is_empty() || !parts.gone.is_empty() {
        let mut d = parts.doc("[Content_Types].xml")?;
        let missing: HashSet<String> = parts
            .gone
            .iter()
            .map(|g| format!("/{}", g.to_lowercase()))
            .collect();
        d.root.children.retain(|e| !matches!(e, Node::El(e) if e.attr("PartName").is_some_and(|p| missing.contains(&p.to_lowercase()))));
        parts.put("[Content_Types].xml", d.to_bytes());
    }
    Ok(())
}

// ---------------------------------------------------------------- opening

/// What the editor should know about a workbook when it opens.
pub struct Info {
    /// the sheet to show, among those with cells
    pub active: usize,
    /// the filters on the sheets, and where the tables are
    pub filters: Vec<Filter>,
    /// how the sheets are to be printed
    pub pages: Vec<PageSetup>,
}

/// How a sheet is printed. What the file leaves open is not there.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct PageSetup {
    /// the number the file gives the sheet
    pub sheet_id: u32,
    pub landscape: Option<bool>,
    /// the number Windows gives the size of the paper: 9 is A4
    pub paper: Option<u32>,
    /// in percent
    pub scale: Option<u32>,
    /// shrunk to be one page wide (or this many)
    pub fit_width: Option<u32>,
    /// left, right, top, bottom, in inches
    pub margins: Option<[f64; 4]>,
    pub centered: bool,
    pub grid_lines: bool,
    /// in Excel's codes: `&L`, `&C`, `&R` and so on
    pub header: String,
    pub footer: String,
    /// there are charts or pictures on it
    pub drawings: bool,
    /// of columns that say nothing else, in characters
    pub default_width: Option<f64>,
    /// of rows that say nothing else, in points
    pub default_height: Option<f64>,
    /// in percent, on the screen
    pub zoom: Option<u32>,
    /// the first cell that is seen, and the one that was selected
    pub top_left: Option<String>,
    pub selected: Option<String>,
}

fn page_setup(root: &El, sheet_id: u32) -> PageSetup {
    let on = |e: Option<&El>, k: &str| {
        e.and_then(|e| e.attr(k))
            .is_some_and(|v| matches!(v, "1" | "true"))
    };
    let setup = child(root, "pageSetup");
    let number = |k: &str| setup.and_then(|e| e.attr(k)?.parse::<u32>().ok());
    let fit = on(
        child(root, "sheetPr").and_then(|p| child(p, "pageSetUpPr")),
        "fitToPage",
    );
    let options = child(root, "printOptions");
    let line = |k: &str| {
        child(root, "headerFooter")
            .and_then(|h| child(h, k))
            .map(El::text)
            .unwrap_or_default()
    };
    let format = child(root, "sheetFormatPr");
    let size = |k: &str| format.and_then(|f| f.attr(k)?.parse::<f64>().ok());
    let view = child(root, "sheetViews").and_then(|v| child(v, "sheetView"));
    // with frozen rows or columns, the part that scrolls says where it is
    let pane = view.and_then(|v| child(v, "pane"));
    PageSetup {
        sheet_id,
        default_width: size("defaultColWidth"),
        default_height: size("defaultRowHeight"),
        zoom: view.and_then(|v| v.attr("zoomScale")?.parse().ok()),
        top_left: (pane.or(view))
            .and_then(|v| v.attr("topLeftCell"))
            .map(str::to_string),
        selected: view.and_then(|v| {
            let own = |e: &&&El| e.attr("pane") == pane.and_then(|p| p.attr("activePane"));
            let all: Vec<&El> = v.elements().filter(|e| e.name.ends_with("selection")).collect();
            let s = all.iter().find(own).or(all.first())?;
            s.attr("activeCell").map(str::to_string)
        }),
        landscape: match setup.and_then(|e| e.attr("orientation")) {
            Some("landscape") => Some(true),
            Some("portrait") => Some(false),
            _ => None,
        },
        paper: number("paperSize"),
        scale: number("scale").filter(|_| !fit),
        // (nothing said means one page)
        fit_width: fit
            .then(|| number("fitToWidth").unwrap_or(1))
            .filter(|n| *n > 0),
        margins: child(root, "pageMargins").and_then(|m| {
            let get = |k: &str| m.attr(k)?.parse::<f64>().ok();
            Some([get("left")?, get("right")?, get("top")?, get("bottom")?])
        }),
        centered: on(options, "horizontalCentered"),
        grid_lines: on(options, "gridLines"),
        header: line("oddHeader"),
        footer: line("oddFooter"),
        drawings: child(root, "drawing").is_some(),
    }
}

pub fn info(bytes: &[u8]) -> Result<Info> {
    let pkg = Package::from_bytes(bytes.to_vec())?;
    let parts = Parts::of(&pkg);
    let book = Book::read(&parts)?;
    let at: usize = child(&book.doc.root, "bookViews")
        .and_then(|v| child(v, "workbookView"))
        .and_then(|v| v.attr("activeTab"))
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let active = book.sheets.iter().take(at).filter(|s| s.cells).count();
    let cells = book.sheets.iter().filter(|s| s.cells).count();
    let (mut filters, mut pages) = (Vec::new(), Vec::new());
    for s in book.sheets.iter().filter(|s| s.cells) {
        let Ok(id) = s.id.parse() else { continue };
        let xml = parts.sheet(&s.path)?;
        if let Some(f) = scan::split(&xml) {
            let root = frame(&f)?.root;
            filters.extend(filters::of_sheet(&root, id));
            pages.push(page_setup(&root, id));
        }
        let dir = dir_of(&s.path);
        for r in parts.rels(&s.path)?.list {
            if r.typ.ends_with("/table")
                && let Ok(d) = parts.doc(&resolve(dir, &r.target))
            {
                filters.extend(filters::of_table(&d.root, id));
            }
        }
    }
    Ok(Info {
        filters,
        pages,
        active: active.min(cells.saturating_sub(1)),
    })
}

fn is_on(value: Option<&str>) -> bool {
    matches!(value, Some("1" | "true"))
}

/// The workbook as the engine can read it. The engine is picky: it wants every
/// part under the usual name, every cell to say where it is, and so on. The
/// numbers of sheets, styles and strings stay the same, because saving relies
/// on them.
pub fn for_engine(bytes: &[u8]) -> Result<Vec<u8>> {
    let pkg = Package::from_bytes(bytes.to_vec())?;
    let parts = Parts::of(&pkg);
    let book = Book::read(&parts)?;
    let sheets: Vec<(usize, &SheetRef)> = book
        .sheets
        .iter()
        .enumerate()
        .filter(|(_, s)| s.cells)
        .collect();
    if sheets.is_empty() {
        bail!("the workbook has no sheets");
    }
    let mut out = Bundle::new();
    let mut wb = El::new("workbook")
        .with_attr("xmlns", NS)
        .with_attr("xmlns:r", REL.trim_end_matches('/'));
    // dates count from 1904 (old Excel for Mac)
    if child(&book.doc.root, "workbookPr").is_some_and(|p| is_on(p.attr("date1904"))) {
        wb.children
            .push(Node::El(El::new("workbookPr").with_attr("date1904", "1")));
    }
    let mut rels = Rels::parse(None)?;
    let mut list = El::new("sheets");
    for (n, (_, s)) in sheets.iter().enumerate() {
        let id = rels.add(
            "worksheet",
            &format!("worksheets/sheet{}.xml", n + 1),
            false,
        );
        let state = match s.state.as_str() {
            "hidden" => "hidden",
            "veryHidden" => "veryHidden",
            _ => "visible",
        };
        list.children.push(Node::El(
            El::new("sheet")
                .with_attr("name", &s.name)
                .with_attr("sheetId", &s.id)
                .with_attr("state", state)
                .with_attr("r:id", &id),
        ));
    }
    wb.children.push(Node::El(list));
    if let Some(d) = child(&book.doc.root, "definedNames") {
        let mut names = El::new("definedNames");
        for e in d.elements() {
            let mut n =
                El::new("definedName").with_attr("name", e.attr("name").unwrap_or_default());
            if let Some(o) = e.attr("localSheetId").and_then(|v| v.parse::<usize>().ok()) {
                let Some(p) = sheets.iter().position(|(i, _)| *i == o) else {
                    continue;
                };
                n.set_attr("localSheetId", &p.to_string());
            }
            n.children.push(Node::Text(e.text()));
            names.children.push(Node::El(n));
        }
        wb.children.push(Node::El(names));
    }
    // Excel is to work everything out when it opens the file: what it says now may
    // mean nothing. The engine only needs to know this of formulas it cannot do.
    if child(&book.doc.root, "calcPr").is_some_and(|c| is_on(c.attr("fullCalcOnLoad"))) {
        wb.children
            .push(Node::El(El::new("calcPr").with_attr("fullCalcOnLoad", "1")));
    }

    // styles
    let styles = match book.part("/styles").and_then(|p| parts.doc(&p).ok()) {
        Some(d) => plain_styles(&d.root),
        None => plain_styles(&El::new("styleSheet")),
    };
    rels.add("styles", "styles.xml", false);
    out.add(
        "xl/styles.xml",
        &Doc {
            decl: None,
            root: styles,
        }
        .to_bytes(),
    )?;
    if let Some(s) = book
        .part("/sharedStrings")
        .and_then(|p| parts.text(&p).ok())
    {
        rels.add("sharedStrings", "sharedStrings.xml", false);
        out.add("xl/sharedStrings.xml", without_hints(&s).as_bytes())?;
    }
    if let Some(t) = book.part("/theme").and_then(|p| parts.get(&p)) {
        rels.add("theme", "theme/theme1.xml", false);
        out.add("xl/theme/theme1.xml", &t)?;
    }

    let mut tables = 0;
    for (n, (_, s)) in sheets.iter().enumerate() {
        let xml = parts.sheet(&s.path)?;
        let part = format!("xl/worksheets/sheet{}.xml", n + 1);
        out.add(&part, without_filter(plain_sheet(&xml)?).as_bytes())?;
        let mut own = Rels::parse(None)?;
        for r in parts.rels(&s.path)?.list {
            if r.external && r.typ.ends_with("/hyperlink") {
                own.list.push(Rel {
                    typ: format!("{REL}hyperlink"),
                    ..r
                });
            } else if r.typ.ends_with("/table") {
                let Ok(mut d) = parts.doc(&resolve(dir_of(&s.path), &r.target)) else {
                    continue;
                };
                tables += 1;
                if d.root.attr("name").is_none() {
                    let name = d
                        .root
                        .attr("displayName")
                        .map_or(format!("Table{tables}"), str::to_string);
                    d.root.set_attr("name", &name);
                }
                // filters are ours to do
                drop_children(&mut d.root, "autoFilter");
                out.add(&format!("xl/tables/table{tables}.xml"), &d.to_bytes())?;
                own.list.push(Rel {
                    typ: format!("{REL}table"),
                    target: format!("../tables/table{tables}.xml"),
                    ..r
                });
            }
        }
        if !own.list.is_empty() {
            out.add(&rels_path(&part), &own.to_bytes_without(&BTreeSet::new()))?;
        }
    }
    out.add(
        "xl/workbook.xml",
        &Doc {
            decl: None,
            root: wb,
        }
        .to_bytes(),
    )?;
    out.add(
        "xl/_rels/workbook.xml.rels",
        &rels.to_bytes_without(&BTreeSet::new()),
    )?;
    out.finish()
}

/// Styles with every list the engine looks for, and nothing it trips over.
fn plain_styles(root: &El) -> El {
    let mut out = El::new("styleSheet").with_attr("xmlns", NS);
    let needed = [
        ("numFmts", ""),
        (
            "fonts",
            "<font><sz val=\"11\"/><name val=\"Calibri\"/><family val=\"2\"/></font>",
        ),
        ("fills", "<fill><patternFill patternType=\"none\"/></fill>"),
        (
            "borders",
            "<border><left/><right/><top/><bottom/><diagonal/></border>",
        ),
        (
            "cellStyleXfs",
            "<xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/>",
        ),
        (
            "cellXfs",
            "<xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/>",
        ),
        (
            "cellStyles",
            "<cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/>",
        ),
        ("dxfs", ""),
        ("colors", ""),
    ];
    for (name, first) in needed {
        let mut l = El::new(name);
        for e in child(root, name).iter().flat_map(|l| l.elements()) {
            plain_into(e, &mut l.children);
        }
        if l.children.is_empty() && !first.is_empty() {
            l.children
                .push(Node::El(crate::xml::parse_fragment(first).unwrap()));
        }
        if name == "fonts" {
            for f in &mut l.children {
                if let Node::El(f) = f
                    && let Some(z) = child_mut(f, "sz")
                    && let Some(v) = z.attr("val").and_then(|v| v.parse::<f64>().ok())
                {
                    z.set_attr("val", &(v.round().max(1.0) as i64).to_string()); // whole sizes only
                }
            }
        }
        if name == "cellStyles" {
            l.children
                .retain(|e| matches!(e, Node::El(e) if e.attr("name").is_some()));
        }
        out.children.push(Node::El(l));
    }
    out
}

/// Takes over an element without its prefix. Of something written in two ways
/// for old and new programs, the way for old ones.
fn plain_into(e: &El, to: &mut Vec<Node>) {
    match local(e) {
        "extLst" => {}
        "AlternateContent" => {
            let pick = child(e, "Fallback").or_else(|| child(e, "Choice"));
            for c in pick.iter().flat_map(|p| p.elements()) {
                plain_into(c, to);
            }
        }
        name => {
            let mut n = El::new(name);
            n.attrs = e
                .attrs
                .iter()
                .filter(|(k, _)| !k.contains(':'))
                .cloned()
                .collect();
            for c in e.elements() {
                plain_into(c, &mut n.children);
            }
            to.push(Node::El(n));
        }
    }
}

/// Strings without the reading hints of Japanese text, which are not part of it.
fn without_hints(xml: &str) -> String {
    let Some(p) = xml
        .find("rPh")
        .and_then(|p| xml[..p].rfind('<').map(|a| xml[a + 1..p].to_string()))
    else {
        return xml.to_string();
    };
    let (open, close) = (format!("<{p}rPh"), format!("</{p}rPh>"));
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(a) = rest.find(&open) {
        let Some(z) = rest[a..].find(&close) else {
            break;
        };
        out.push_str(&rest[..a]);
        rest = &rest[a + z + close.len()..];
    }
    out.push_str(rest);
    out
}

/// A sheet without its filter: which rows are hidden is in the rows.
fn without_filter(mut xml: String) -> String {
    let Some(name) = xml.rfind("autoFilter") else {
        return xml;
    };
    let is_name = |c: char| c.is_ascii_alphanumeric() || c == ':';
    let end = name + xml[name..].find('>').map_or(0, |e| e + 1);
    let start = |to: usize| {
        xml[..to]
            .trim_end_matches(is_name)
            .trim_end_matches('/')
            .len()
            - 1
    };
    let from = if xml[..name].trim_end_matches(is_name).ends_with('/') {
        // the end of <autoFilter>...</autoFilter>
        xml[..start(name)].rfind("autoFilter").map(start)
    } else {
        Some(start(name))
    };
    if let Some(from) = from.filter(|from| xml[*from..].starts_with('<')) {
        xml.replace_range(from..end, "");
    }
    xml
}

/// A sheet the engine can read.
fn plain_sheet(xml: &str) -> Result<String> {
    let mut xml = std::borrow::Cow::Borrowed(xml);
    if xml.contains("purl.oclc.org") {
        // "strict" files use other names for the same things
        xml = xml
            .replace(
                "http://purl.oclc.org/ooxml/officeDocument/relationships",
                REL.trim_end_matches('/'),
            )
            .replace("http://purl.oclc.org/ooxml/spreadsheetml/main", NS)
            .into();
    }
    let s = scan::split(&xml).ok_or_else(|| anyhow!("a sheet could not be read"))?;
    let (row, c) = (s.px.name("row"), s.px.name("c"));
    let says_where = |tag: &str| {
        let open = format!("<{tag}");
        s.body.match_indices(&open).all(|(i, _)| {
            let after = &s.body[i + open.len()..];
            match after.as_bytes().first() {
                // another element, such as <cols
                Some(b) if b.is_ascii_alphanumeric() || *b == b':' => true,
                _ => {
                    after.starts_with(" r=")
                        || after
                            .find('>')
                            .is_some_and(|e| scan::attr(&after[..e], "r").is_some())
                }
            }
        })
    };
    if says_where(&row)
        && says_where(&c)
        && !s.body.contains("dataTable")
        && !s.body.contains("t=\"d\"")
    {
        return Ok(xml.into_owned());
    }
    let d = scan::data(s.body, &s.px);
    let mut body = String::with_capacity(s.body.len() * 2);
    for r in &d.rows {
        body.push_str(&format!("<{row} r=\"{}\"", r.n));
        for (k, v) in scan::attrs(r.attrs).filter(|a| a.0 != "r") {
            body.push_str(&format!(" {k}=\"{v}\""));
        }
        body.push('>');
        for x in d.cells_of(Some(r)) {
            let v = x.content(&s.px);
            let day = (v.typ == "d").then(|| v.value.and_then(serial)).flatten();
            body.push_str(&format!("<{c} r=\"{}\"", refs::cell_name(r.n, x.col)));
            for (k, v) in
                scan::attrs(x.attrs).filter(|a| a.0 != "r" && !(a.0 == "t" && day.is_some()))
            {
                body.push_str(&format!(" {k}=\"{v}\""));
            }
            body.push('>');
            let table = v
                .formula
                .is_some_and(|f| scan::attr(f.attrs, "t") == Some("dataTable"));
            let tag = s.px.name("v");
            match (day, table) {
                (Some(n), _) => body.push_str(&format!("<{tag}>{n}</{tag}>")),
                // a what-if table: show its results
                (_, true) => {
                    body.push_str(&format!("<{tag}>{}</{tag}>", v.value.unwrap_or_default()))
                }
                _ => body.push_str(x.inner),
            }
            body.push_str(&format!("</{c}>"));
        }
        body.push_str(&format!("</{row}>"));
    }
    let t = s.px.name("sheetData");
    Ok(format!("{}<{t}>{body}</{t}>{}", s.head, s.tail))
}

/// "2024-01-31T12:00:00" as Excel's number for that day and time.
fn serial(s: &str) -> Option<f64> {
    let (date, time) = s
        .trim()
        .trim_end_matches('Z')
        .split_once('T')
        .unwrap_or((s.trim(), ""));
    let mut p = date.split('-').map(|x| x.parse::<i64>().ok());
    let (y, m, d) = (p.next()??, p.next()??, p.next()??);
    // days since 1970-01-01 (Howard Hinnant's method)
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    let mut t = 0.0;
    for (x, unit) in time.split(':').zip([24.0, 1440.0, 86400.0]) {
        t += x.parse::<f64>().ok()? / unit;
    }
    Some(days as f64 + 25569.0 + t)
}

#[cfg(test)]
mod tests {
    use super::without_filter;

    #[test]
    fn filters_are_left_out() {
        for (xml, without) in [
            (
                "<a><sheetData/><autoFilter ref=\"A1:B2\"/><b/></a>",
                "<a><sheetData/><b/></a>",
            ),
            (
                "<a><x:autoFilter ref=\"A1\"><x:filterColumn colId=\"0\"/></x:autoFilter><b/></a>",
                "<a><b/></a>",
            ),
            ("<a><t>autoFilter</t></a>", "<a><t>autoFilter</t></a>"),
            ("<a/>", "<a/>"),
        ] {
            assert_eq!(without_filter(xml.to_string()), without);
        }
    }
}
