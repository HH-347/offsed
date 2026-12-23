//! One sheet: puts what the person changed into the sheet as it is in the file.

use super::refs::{self, Axis, Edit, Order, Shift};
use super::scan::{self, Cell, Content, Data, Strings, attr, attrs};
use super::styles::Styles;
use super::{Px, unescape};
use crate::xml::{El, Node, esc_text};
use std::collections::{BTreeMap, HashMap, HashSet};

/// The changes that matter to one sheet.
pub struct Moves<'a> {
    /// to its own rows and columns
    pub edits: &'a [Edit],
    /// and its rows that were sorted
    pub orders: &'a [Order],
    /// to all sheets, in order
    pub shifts: &'a [Shift],
    /// which of `shifts` are its own
    pub own: &'a HashSet<usize>,
}

impl Moves<'_> {
    pub fn none(&self) -> bool {
        self.edits.is_empty() && self.shifts.is_empty()
    }

    pub fn formula(&self, f: &str) -> Option<String> {
        refs::adjust(f, self.shifts, &|n| self.own.contains(&n))
    }

    /// The same for text with entities.
    fn escaped(&self, f: &str) -> Option<String> {
        if self.shifts.is_empty() {
            return None;
        }
        self.formula(&unescape(f)).map(|s| esc(&s))
    }
}

pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    esc_text(s, &mut o);
    o
}

/// The shared strings of the file, to which a save adds new ones.
pub struct Texts<'a> {
    /// the file's own; `None` if it has no such part
    pub file: Option<Strings<'a>>,
    /// what the engine writes now: its first entries are the file's
    pub engine: Strings<'a>,
    known: usize,
    added: Vec<&'a str>,
    map: HashMap<usize, usize>,
    /// entries that cells stopped using
    pub freed: HashSet<usize>,
}

impl<'a> Texts<'a> {
    pub fn new(file: Option<Strings<'a>>, engine: Strings<'a>) -> Texts<'a> {
        Texts {
            known: file.as_ref().map_or(0, |f| f.items.len()),
            file,
            engine,
            added: Vec::new(),
            map: HashMap::new(),
            freed: HashSet::new(),
        }
    }

    /// The entry in the file for the engine's string `n`, as plain text.
    fn plain(&mut self, n: usize) -> usize {
        if n < self.known && !self.file.as_ref().unwrap().items[n].1 {
            return n;
        }
        if let Some(i) = self.map.get(&n) {
            return *i;
        }
        let i = self.known + self.added.len();
        self.added.push(self.engine.text(n).unwrap_or_default());
        self.map.insert(n, i);
        i
    }

    pub fn text(&self, n: usize) -> String {
        unescape(self.engine.text(n).unwrap_or_default())
    }

    /// The part with the new strings in it, and without the text of strings
    /// that are in `unused`: nobody expects what they deleted in the file.
    pub fn into_xml(self, unused: &HashSet<usize>) -> Option<String> {
        if self.added.is_empty() && unused.is_empty() {
            return None;
        }
        let px = self.file.as_ref().map_or(Px::default(), |f| f.px.clone());
        let (si, t) = (px.name("si"), px.name("t"));
        let mut out = String::new();
        let mut open = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<sst xmlns=\"{}\">",
            super::NS
        );
        let mut close = "</sst>".to_string();
        if let Some(f) = &self.file {
            // the counts are optional, and would be wrong
            let kept: String = attrs(f.attrs)
                .filter(|(k, _)| !matches!(*k, "count" | "uniqueCount"))
                .map(|(k, v)| format!(" {k}=\"{v}\""))
                .collect();
            open = format!("{}<{}{kept}>", &f.xml[..f.open.start], px.name("sst"));
            close = match f.items.last() {
                Some(l) => f.xml[l.0.end..].to_string(),
                None => format!("</{}>", px.name("sst")),
            };
            for (n, (r, _)) in f.items.iter().enumerate() {
                if unused.contains(&n) {
                    out.push_str(&format!("<{si}><{t}/></{si}>"));
                } else {
                    out.push_str(&f.xml[r.clone()]);
                }
            }
        }
        for s in &self.added {
            out.push_str(&format!(
                "<{si}><{t} xml:space=\"preserve\">{s}</{t}></{si}>"
            ));
        }
        Some(format!("{open}{out}{close}"))
    }
}

/// The three versions of a sheet's cells.
pub struct Three<'a> {
    pub file: &'a Data<'a>,
    pub px: &'a Px,
    pub before: &'a Data<'a>,
    pub after: &'a Data<'a>,
}

/// Text to put into cells whatever the person did (the header cells of tables
/// must hold the names of the columns).
pub type Forced = BTreeMap<(u32, u32), String>;

/// What else to take care of.
pub struct Extra<'a> {
    pub forced: &'a Forced,
    /// `table1[`: formulas that name these tables no longer work
    pub stale: &'a [String],
    /// the mark for array formulas that grow by themselves
    pub dynamic: Option<&'a str>,
    /// the sheets there are, in lower case, if some were deleted
    pub sheets: Option<&'a HashSet<String>>,
}

impl Extra<'_> {
    /// A formula from the engine (with entities) that is fit for the file: it
    /// leaves references to deleted sheets as they were.
    fn clean(&self, f: &str) -> String {
        self.sheets
            .filter(|_| f.contains('!'))
            .and_then(|s| {
                // (a sheet of another file: [1]Sheet1)
                let known = |n: &str| n.starts_with('[') || s.contains(&n.to_lowercase());
                refs::drop_unknown_sheets(&unescape(f), &known)
            })
            .map_or_else(|| f.to_string(), |f| esc(&f))
    }
}

const PLAIN: Px = Px::EMPTY;

fn has_shared(s: &str) -> bool {
    s.contains("\"shared\"") || s.contains("'shared'")
}

struct Attrs<'a>(Vec<(&'a str, std::borrow::Cow<'a, str>)>);

impl<'a> Attrs<'a> {
    fn of(s: &'a str) -> Attrs<'a> {
        Attrs(attrs(s).map(|(k, v)| (k, v.into())).collect())
    }
    fn set(&mut self, k: &'a str, v: String) {
        match self.0.iter_mut().find(|(n, _)| *n == k) {
            Some(a) => a.1 = v.into(),
            None => self.0.push((k, v.into())),
        }
    }
    fn drop(&mut self, k: &str) {
        self.0.retain(|(n, _)| *n != k);
    }
    fn write(&self, out: &mut String) {
        for (k, v) in &self.0 {
            out.push(' ');
            out.push_str(k);
            out.push_str("=\"");
            // (values are taken over with their entities)
            out.push_str(v);
            out.push('"');
        }
    }
}

/// Error values Excel has always known; it refuses files with others.
fn known_error(v: &str) -> bool {
    matches!(
        v,
        "#NULL!" | "#DIV/0!" | "#VALUE!" | "#REF!" | "#NAME?" | "#NUM!" | "#N/A" | "#GETTING_DATA"
    )
}

struct Master<'a> {
    row: u32,
    col: u32,
    text: &'a str,
}

/// What happened to a formula cell since the file was opened.
#[derive(PartialEq, Clone, Copy)]
enum Formula {
    None,
    Same,
    Changed,
}

pub struct Merged {
    pub body: String,
    /// the cells that are used: first row, first column, last row, last column
    pub used: Option<(u32, u32, u32, u32)>,
    /// formulas were added, removed or moved
    pub formulas: bool,
    /// the mark for growing array formulas was used
    pub dynamic: bool,
}

pub fn merge(
    t: &Three,
    mv: &Moves,
    styles: &mut Styles,
    texts: &mut Texts,
    extra: &Extra,
) -> Merged {
    let px = t.px;
    let forced = extra.forced;
    let plain = mv.none() && forced.is_empty() && extra.stale.is_empty() && styles.prefix_kept();
    // Shared formulas: one cell holds the text for a group. When that cell
    // changes, or references move, the others get a text of their own.
    let mut masters: HashMap<&str, Master> = HashMap::new();
    let mut broken: HashSet<&str> = HashSet::new();
    for r in &t.file.rows {
        if !has_shared(r.raw) {
            continue;
        }
        for c in t.file.cells_of(Some(r)) {
            let Some(f) = c.content(px).formula else {
                continue;
            };
            if attr(f.attrs, "t") != Some("shared") || attr(f.attrs, "ref").is_none() {
                continue;
            }
            let Some(si) = attr(f.attrs, "si") else {
                continue;
            };
            masters.insert(
                si,
                Master {
                    row: r.n,
                    col: c.col,
                    text: f.text,
                },
            );
            let kept = plain
                && {
                    let b = t.before.cell(r.n, c.col).map(|c| c.content(&PLAIN));
                    let a = t.after.cell(r.n, c.col).map(|c| c.content(&PLAIN));
                    matches!((b, a), (Some(b), Some(a)) if formula_state(&b, &a, mv, extra) == Formula::Same)
                };
            if !kept {
                broken.insert(si);
            }
        }
    }

    // where the rows of the file are now
    let mut rows: Vec<(u32, usize)> = t
        .file
        .rows
        .iter()
        .enumerate()
        .filter_map(|(i, r)| Some((refs::map(Axis::Row, r.n, mv.edits)?, i)))
        .collect();
    rows.sort_unstable();
    let mut all: Vec<u32> = rows.iter().map(|r| r.0).collect();
    all.extend(t.after.rows.iter().map(|r| r.n));
    all.extend(forced.keys().map(|k| k.0));
    all.sort_unstable();
    all.dedup();

    let mut m = Merged {
        body: String::with_capacity(t.file.rows.iter().map(|r| r.raw.len()).sum::<usize>() + 1024),
        used: None,
        formulas: false,
        dynamic: false,
    };
    let touch = |used: &mut Option<(u32, u32, u32, u32)>, r: u32, c: u32| {
        let u = used.get_or_insert((r, c, r, c));
        *u = (u.0.min(r), u.1.min(c), u.2.max(r), u.3.max(c));
    };
    let has_forced = |r: u32| forced.range((r, 0)..=(r, u32::MAX)).next().is_some();
    for n in all {
        let src = refs::unmap(Axis::Row, n, mv.edits);
        let file = rows
            .binary_search_by_key(&n, |r| r.0)
            .ok()
            .map(|i| &t.file.rows[rows[i].1]);
        let before = src.and_then(|s| t.before.row(s));
        let after = t.after.row(n);
        // nothing happened to this row
        if let Some(f) = file {
            let same = match (before, after) {
                (Some(b), Some(a)) => b.raw == a.raw,
                (None, None) => true,
                _ => false,
            };
            if plain && same && (broken.is_empty() || !has_shared(f.raw)) {
                m.body.push_str(f.raw);
                for c in t.file.cells_of(Some(f)) {
                    touch(&mut m.used, n, c.col);
                }
                continue;
            }
        }
        // the row's own attributes
        let mut at = Attrs::of(file.map_or("", |f| f.attrs));
        at.drop("spans");
        at.drop("r");
        at.0.insert(0, ("r", n.to_string().into()));
        let rest = |r: Option<&scan::Row>| {
            r.map(|r| {
                attrs(r.attrs)
                    .filter(|a| a.0 != "r")
                    .map(|(k, v)| (k.to_string(), v.to_string()))
                    .collect::<HashMap<_, _>>()
            })
            .unwrap_or_default()
        };
        let (b, a) = (rest(before), rest(after));
        if b != a && !a.is_empty() {
            let get = |m: &HashMap<String, String>, k: &str, d: &str| {
                m.get(k).map_or(d.to_string(), String::clone)
            };
            if get(&b, "ht", "") != get(&a, "ht", "")
                || get(&b, "customHeight", "0") != get(&a, "customHeight", "0")
            {
                at.set("ht", get(&a, "ht", "15"));
                if get(&a, "customHeight", "0") == "1" {
                    at.set("customHeight", "1".into());
                } else {
                    at.drop("customHeight");
                }
            }
            if get(&b, "hidden", "0") != get(&a, "hidden", "0") {
                if a.contains_key("hidden") {
                    at.set("hidden", "1".into());
                } else {
                    at.drop("hidden");
                    at.drop("collapsed");
                }
            }
            let (bs, as_) = (get(&b, "s", "0"), get(&a, "s", "0"));
            let (bc, ac) = (get(&b, "customFormat", "0"), get(&a, "customFormat", "0"));
            if bs != as_ || bc != ac {
                if ac == "1" {
                    let from = file.map(|f| {
                        (
                            attr(f.attrs, "s").and_then(|v| v.parse().ok()).unwrap_or(0),
                            bs.parse().unwrap_or(0),
                        )
                    });
                    let s = styles.map(from, as_.parse().unwrap_or(0));
                    at.set("s", s.to_string());
                    at.set("customFormat", "1".into());
                } else {
                    at.drop("s");
                    at.drop("customFormat");
                }
            }
        }
        let start = m.body.len();
        m.body.push('<');
        m.body.push_str(&px.name("row"));
        at.write(&mut m.body);
        m.body.push('>');
        let bare = m.body.len();

        // its cells
        let place = |cells: &'_ [Cell]| -> Vec<(u32, usize)> {
            let mut v: Vec<(u32, usize)> = cells
                .iter()
                .enumerate()
                .filter_map(|(i, c)| Some((refs::map(Axis::Col, c.col, mv.edits)?, i)))
                .collect();
            v.sort_unstable();
            v
        };
        let (fc, bc, ac) = (
            t.file.cells_of(file),
            t.before.cells_of(before),
            t.after.cells_of(after),
        );
        let (fp, bp) = (place(fc), place(bc));
        let find =
            |p: &[(u32, usize)], c: u32| p.binary_search_by_key(&c, |x| x.0).ok().map(|i| p[i].1);
        let mut cols: Vec<u32> = fp.iter().map(|c| c.0).collect();
        cols.extend(ac.iter().map(|c| c.col));
        if has_forced(n) {
            cols.extend(forced.range((n, 0)..=(n, u32::MAX)).map(|(k, _)| k.1));
        }
        cols.sort_unstable();
        cols.dedup();
        for col in cols {
            let f = find(&fp, col).map(|i| &fc[i]);
            let b = find(&bp, col).map(|i| &bc[i]);
            let a = ac
                .binary_search_by_key(&col, |c| c.col)
                .ok()
                .map(|i| &ac[i]);
            let len = m.body.len();
            write_cell(
                &mut m,
                (n, col),
                (src, f, b, a),
                forced.get(&(n, col)),
                &Env {
                    px,
                    mv,
                    plain,
                    masters: &masters,
                    broken: &broken,
                    extra,
                },
                styles,
                texts,
            );
            if m.body.len() > len {
                touch(&mut m.used, n, col);
            }
        }
        if m.body.len() == bare {
            if at.0.len() == 1 {
                m.body.truncate(start); // nothing in it, nothing said about it
            } else {
                m.body.truncate(bare - 1);
                m.body.push_str("/>");
            }
        } else {
            m.body.push_str("</");
            m.body.push_str(&px.name("row"));
            m.body.push('>');
        }
    }
    m.formulas |= !mv.none();
    m
}

fn formula_state(b: &Content, a: &Content, mv: &Moves, extra: &Extra) -> Formula {
    match (b.formula, a.formula) {
        (None, None) => Formula::None,
        (Some(x), Some(y)) => {
            let same = x.text == y.text && mv.none() || {
                let (x, y) = (unescape(x.text), unescape(&extra.clean(y.text)));
                let moved = mv.formula(&x).unwrap_or(x);
                moved == y || refs::normal(&moved) == refs::normal(&y)
            };
            // (the engine may turn a formula it reads again into an array of one cell)
            let kind = attr(x.attrs, "t") == attr(y.attrs, "t")
                || attr(x.attrs, "t").is_none()
                    && attr(y.attrs, "ref")
                        .and_then(refs::Area::parse)
                        .is_some_and(|r| r.r1.n == r.r2.n && r.c1.n == r.c2.n);
            if same && kind {
                Formula::Same
            } else {
                Formula::Changed
            }
        }
        _ => Formula::Changed,
    }
}

struct Env<'e, 'a> {
    px: &'e Px,
    mv: &'e Moves<'e>,
    plain: bool,
    masters: &'e HashMap<&'a str, Master<'a>>,
    broken: &'e HashSet<&'a str>,
    extra: &'e Extra<'e>,
}

type Versions<'v, 'a> = (
    Option<u32>,
    Option<&'v Cell<'a>>,
    Option<&'v Cell<'a>>,
    Option<&'v Cell<'a>>,
);

fn write_cell(
    m: &mut Merged,
    (row, col): (u32, u32),
    (src, file, before, after): Versions,
    forced: Option<&String>,
    env: &Env,
    styles: &mut Styles,
    texts: &mut Texts,
) {
    let px = env.px;
    let c = px.name("c");
    // the engine left it out when it read the file
    if after.is_none() && before.is_none() && forced.is_none() && env.plain {
        if let Some(f) = file {
            m.body.push_str(f.raw);
        }
        return;
    }
    let same_raw = matches!((before, after), (Some(b), Some(a)) if b.raw == a.raw);
    if env.plain
        && same_raw
        && let Some(f) = file
        && (env.broken.is_empty() || !has_shared(f.inner))
    {
        m.body.push_str(f.raw);
        return;
    }
    let (fv, bv, av) = (
        file.map(|c| c.content(px)),
        before.map(|c| c.content(&PLAIN)),
        after.map(|c| c.content(&PLAIN)),
    );
    let at = refs::cell_name(row, col);
    let Some(a) = av.or(if before.is_none() { fv } else { None }) else {
        // cleared, content and formatting
        if let Some(b) = bv {
            forget(texts, &b);
            m.formulas |= b.formula.is_some();
        }
        if let Some(text) = forced {
            m.body.push_str(&format!(
                "<{c} r=\"{at}\" t=\"inlineStr\"><{is}><{t}>{}</{t}></{is}></{c}>",
                esc(text),
                is = px.name("is"),
                t = px.name("t")
            ));
        }
        return;
    };
    let ours = av.is_none(); // unknown to the engine: only move it
    let b = if ours { fv.as_ref() } else { bv.as_ref() };
    let formula = b.map_or(
        if a.formula.is_some() {
            Formula::Changed
        } else {
            Formula::None
        },
        |b| {
            if ours {
                if a.formula.is_some() {
                    Formula::Same
                } else {
                    Formula::None
                }
            } else {
                formula_state(b, &a, env.mv, env.extra)
            }
        },
    );
    let value_same = ours || b.is_some_and(|b| b.typ == a.typ && b.value == a.value);
    let content_same = formula != Formula::Changed && value_same;
    let style_same = ours || b.is_some_and(|b| styles.same(b.style, a.style));

    // the style
    let style = if let Some(f) = fv.as_ref().filter(|_| style_same) {
        f.style
    } else {
        let from = match (&fv, b) {
            // Formatting changed on what was there. A style of the file that comes
            // with new content was copied from another cell: it is taken whole.
            (Some(f), Some(b)) if content_same || styles.is_new(a.style) => {
                Some((f.style, b.style))
            }
            _ => None,
        };
        styles.map(from, a.style)
    };
    let mut attrs = Attrs::of(
        file.filter(|_| content_same || formula == Formula::Same)
            .map_or("", |f| f.attrs),
    );
    attrs.drop("r");
    attrs.0.insert(0, ("r", at.clone().into()));
    if style == 0 {
        attrs.drop("s");
    } else {
        attrs.set("s", style.to_string());
    }

    if let Some(text) = forced {
        attrs.drop("cm");
        attrs.drop("vm");
        attrs.set("t", "inlineStr".into());
        if let Some(b) = b {
            forget(texts, b);
        }
        open(m, &c, &attrs);
        m.body.push_str(&format!(
            "<{is}><{t} xml:space=\"preserve\">{}</{t}></{is}></{c}>",
            esc(text),
            is = px.name("is"),
            t = px.name("t")
        ));
        return;
    }

    // unchanged content, taken from the file
    if content_same && let (Some(f), Some(fv)) = (file, &fv) {
        match fv.formula {
            None => {
                open_or_empty(m, &c, &attrs, f.inner);
            }
            Some(fx) => {
                let text = kept_formula(m, env, fx, (src.unwrap_or(row), f.col), a.formula);
                let start = f.inner.find(&format!("<{}", px.name("f"))).unwrap_or(0);
                let rest = after_formula(&f.inner[start..], px);
                open(m, &c, &attrs);
                m.body.push_str(&text);
                m.body.push_str(rest);
                close(m, &c);
            }
        }
        return;
    }
    if let Some(b) = b
        && formula != Formula::Same
    {
        forget(texts, b);
        m.formulas |= b.formula.is_some() || a.formula.is_some();
    }

    // the value, from the engine
    attrs.drop("t");
    attrs.drop("vm");
    let mut value = a.value.map(str::to_string);
    let mut typ = a.typ;
    match typ {
        "s" => {
            let n = texts.plain(value.as_deref().and_then(|v| v.parse().ok()).unwrap_or(0));
            value = Some(n.to_string());
        }
        "e" if !value.as_deref().is_some_and(known_error) => {
            // Excel works it out itself
            value = None;
            typ = "";
        }
        _ => {}
    }
    if a.formula.is_none() || formula == Formula::Changed {
        attrs.drop("cm");
    }
    if !typ.is_empty() && value.is_some() {
        attrs.set("t", typ.to_string());
    }
    let fx = match (a.formula, formula, fv.and_then(|f| f.formula)) {
        (None, ..) => String::new(),
        (Some(af), Formula::Same, Some(ff)) => {
            let f = file.unwrap();
            kept_formula(m, env, ff, (src.unwrap_or(row), f.col), Some(af))
        }
        (Some(af), ..) => {
            m.formulas = true;
            let name = px.name("f");
            match (attr(af.attrs, "t"), attr(af.attrs, "ref")) {
                (Some("array"), Some(r)) => {
                    if a.dynamic
                        && let Some(d) = env.extra.dynamic
                    {
                        attrs.set("cm", d.to_string());
                        m.dynamic = true;
                    }
                    format!(
                        "<{name} t=\"array\" ref=\"{r}\">{}</{name}>",
                        env.extra.clean(af.text)
                    )
                }
                _ => format!("<{name}>{}</{name}>", env.extra.clean(af.text)),
            }
        }
    };
    let mut inner = fx;
    if let Some(v) = value {
        let name = px.name("v");
        inner.push_str(&format!("<{name}>{v}</{name}>"));
    }
    open_or_empty(m, &c, &attrs, &inner);
}

fn open(m: &mut Merged, c: &str, at: &Attrs) {
    m.body.push('<');
    m.body.push_str(c);
    at.write(&mut m.body);
    m.body.push('>');
}
fn close(m: &mut Merged, c: &str) {
    m.body.push_str("</");
    m.body.push_str(c);
    m.body.push('>');
}
fn open_or_empty(m: &mut Merged, c: &str, at: &Attrs, inner: &str) {
    if inner.is_empty() {
        m.body.push('<');
        m.body.push_str(c);
        at.write(&mut m.body);
        m.body.push_str("/>");
    } else {
        open(m, c, at);
        m.body.push_str(inner);
        close(m, c);
    }
}

fn forget(texts: &mut Texts, b: &Content) {
    if b.typ == "s"
        && let Some(n) = b.value.and_then(|v| v.parse().ok())
    {
        texts.freed.insert(n);
    }
}

/// What follows `<f>` in a cell.
fn after_formula<'a>(s: &'a str, px: &Px) -> &'a str {
    let close = format!("</{}>", px.name("f"));
    let tag = s.find('>').map_or(s.len(), |p| p + 1);
    if s[..tag].ends_with("/>") {
        return &s[tag..];
    }
    s.find(&close).map_or("", |p| &s[p + close.len()..])
}

/// The `<f>` of a cell whose formula was not changed, with its references moved.
/// `at` is where the cell is in the file; `now` is the formula as the engine has it.
fn kept_formula(
    m: &mut Merged,
    env: &Env,
    f: scan::Formula,
    at: (u32, u32),
    now: Option<scan::Formula>,
) -> String {
    let name = env.px.name("f");
    let mut a = Attrs::of(f.attrs);
    let mut text = f.text.to_string();
    let kind = attr(f.attrs, "t").unwrap_or_default().to_string();
    if kind == "shared" {
        let si = attr(f.attrs, "si").unwrap_or_default();
        if env.broken.contains(si) || !env.masters.contains_key(si) {
            if let Some(ms) = env.masters.get(si)
                && attr(f.attrs, "ref").is_none()
            {
                let (dr, dc) = (at.0 as i64 - ms.row as i64, at.1 as i64 - ms.col as i64);
                text = esc(&refs::translate(&unescape(ms.text), dr, dc));
            }
            for k in ["t", "ref", "si"] {
                a.drop(k);
            }
            m.formulas = true;
        }
    }
    if let Some(t) = env.mv.escaped(&text) {
        text = t;
    }
    if !env.extra.stale.is_empty() && !text.is_empty() {
        let l = text.to_lowercase();
        if let Some(n) = now.filter(|_| env.extra.stale.iter().any(|t| l.contains(t.as_str()))) {
            text = env.extra.clean(n.text);
        }
    }
    if !env.mv.edits.is_empty() && a.0.iter().any(|(k, _)| *k == "ref") {
        let r = refs::adjust_ranges(attr(f.attrs, "ref").unwrap(), env.mv.edits);
        a.set("ref", r);
        for k in ["r1", "r2"] {
            if let Some(v) = attr(f.attrs, k) {
                a.set(k, refs::adjust_ranges(v, env.mv.edits));
            }
        }
    }
    if kind == "array"
        && let Some(r) = now.and_then(|n| attr(n.attrs, "ref"))
    {
        // what the array fills now
        a.set("ref", r.to_string());
    }
    let mut out = format!("<{name}");
    a.write(&mut out);
    if text.is_empty() {
        out.push_str("/>");
    } else {
        out.push('>');
        out.push_str(&text);
        out.push_str(&format!("</{name}>"));
    }
    out
}

// ---------------------------------------------------------------- columns

fn cols_by_number(cols: Option<&El>) -> (Vec<&El>, Vec<Option<u32>>) {
    let list: Vec<&El> = cols.map(|c| c.elements().collect()).unwrap_or_default();
    let mut at = vec![None; refs::MAX_COL as usize + 1];
    for (i, c) in list.iter().enumerate() {
        let n = |k: &str| c.attr(k).and_then(|v| v.parse::<usize>().ok()).unwrap_or(0);
        for slot in at.iter_mut().take(n("max") + 1).skip(n("min").max(1)) {
            *slot = Some(i as u32);
        }
    }
    (list, at)
}

type ColAttrs = Vec<(String, String)>;

/// `<cols>` after the changes; `None` if there is nothing to say.
pub fn merge_cols(
    file: Option<&El>,
    before: Option<&El>,
    after: Option<&El>,
    edits: &[Edit],
    px: &Px,
    styles: &mut Styles,
) -> Option<El> {
    let (fl, fa) = cols_by_number(file);
    let (bl, ba) = cols_by_number(before);
    let (al, aa) = cols_by_number(after);
    let mut out: Vec<(u32, u32, ColAttrs)> = Vec::new();
    for c in 1..=refs::MAX_COL {
        let src = refs::unmap(Axis::Col, c, edits);
        let get = |at: &[Option<u32>], n: Option<u32>| n.and_then(|n| *at.get(n as usize)?);
        let f = get(&fa, src).map(|i| fl[i as usize]);
        let b = get(&ba, src).map(|i| bl[i as usize]);
        let a = aa[c as usize].map(|i| al[i as usize]);
        let val = |e: Option<&El>, k: &str| e.and_then(|e| e.attr(k)).map(str::to_string);
        let mut at: ColAttrs = f
            .map(|e| {
                e.attrs
                    .iter()
                    .filter(|(k, _)| k != "min" && k != "max")
                    .cloned()
                    .collect()
            })
            .unwrap_or_default();
        let set = |at: &mut ColAttrs, k: &str, v: Option<String>| {
            at.retain(|(n, _)| n != k);
            if let Some(v) = v {
                at.push((k.to_string(), v));
            }
        };
        match a {
            None if b.is_some() => at.clear(),
            None => {}
            Some(_) => {
                if val(b, "width") != val(a, "width")
                    || val(b, "customWidth") != val(a, "customWidth")
                {
                    set(&mut at, "width", val(a, "width"));
                    set(
                        &mut at,
                        "customWidth",
                        val(a, "customWidth").filter(|v| v == "1"),
                    );
                    set(&mut at, "bestFit", None);
                }
                if val(b, "hidden") != val(a, "hidden") {
                    set(&mut at, "hidden", val(a, "hidden"));
                }
                let num = |v: Option<String>| v.and_then(|v| v.parse().ok()).unwrap_or(0);
                let (bs, as_) = (num(val(b, "style")), num(val(a, "style")));
                if !styles.same(bs, as_) {
                    let from = f.map(|f| {
                        (
                            f.attr("style").and_then(|v| v.parse().ok()).unwrap_or(0),
                            bs,
                        )
                    });
                    let s = styles.map(from, as_);
                    set(&mut at, "style", (s != 0).then(|| s.to_string()));
                }
            }
        }
        if at.is_empty() {
            continue;
        }
        match out.last_mut() {
            Some(l) if l.1 + 1 == c && l.2 == at => l.1 = c,
            _ => out.push((c, c, at)),
        }
    }
    if out.is_empty() {
        return None;
    }
    let mut cols = El::new(&px.name("cols"));
    for (min, max, at) in out {
        let mut e = El::new(&px.name("col"))
            .with_attr("min", &min.to_string())
            .with_attr("max", &max.to_string());
        e.attrs.extend(at);
        // the width is required
        if e.attr("width").is_none() {
            e.set_attr("width", "9.140625");
        }
        cols.children.push(Node::El(e));
    }
    Some(cols)
}
