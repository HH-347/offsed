//! The styles part of the opened file, to which a save adds the formatting
//! that is new. What the engine does not know about a style (rotation, indent,
//! locked cells, double underlines...) stays as it is in the file.

use super::{Px, split_prefix};
use crate::xml::{Doc, El, Node, parse};
use anyhow::{Result, bail};
use std::collections::HashMap;

/// The styles part the engine writes: the same shape each time, no prefix.
pub struct Written {
    pub xfs: Vec<El>,
    pub style_xfs: Vec<El>,
    pub names: Vec<El>,
    pub dxfs: Vec<El>,
    fonts: Vec<El>,
    fills: Vec<El>,
    borders: Vec<El>,
    formats: HashMap<u32, String>,
}

fn list(root: &El, name: &str) -> Vec<El> {
    root.child(name)
        .map(|e| e.elements().cloned().collect())
        .unwrap_or_default()
}

fn num(e: &El, name: &str) -> usize {
    e.attr(name).and_then(|v| v.parse().ok()).unwrap_or(0)
}

impl Written {
    pub fn read(part: &[u8]) -> Result<Written> {
        let root = parse(part)?.root;
        let formats = list(&root, "numFmts")
            .iter()
            .map(|e| {
                (
                    num(e, "numFmtId") as u32,
                    e.attr("formatCode").unwrap_or_default().to_string(),
                )
            })
            .collect();
        Ok(Written {
            xfs: list(&root, "cellXfs"),
            style_xfs: list(&root, "cellStyleXfs"),
            names: list(&root, "cellStyles"),
            dxfs: list(&root, "dxfs"),
            fonts: list(&root, "fonts"),
            fills: list(&root, "fills"),
            borders: list(&root, "borders"),
            formats,
        })
    }

    fn look<'a>(&'a self, xf: &'a El) -> Look<'a> {
        static NONE: std::sync::LazyLock<El> = std::sync::LazyLock::new(El::default);
        let id = num(xf, "numFmtId") as u32;
        Look {
            font: self.fonts.get(num(xf, "fontId")).unwrap_or(&NONE),
            fill: self.fills.get(num(xf, "fillId")).unwrap_or(&NONE),
            border: self.borders.get(num(xf, "borderId")).unwrap_or(&NONE),
            format: match self.formats.get(&id) {
                Some(code) => Format::Code(code),
                None => Format::Builtin(id),
            },
            align: xf.child("alignment"),
            quote: xf.attr("quotePrefix") == Some("1"),
            named: xf.attr("xfId").map(|_| num(xf, "xfId")),
        }
    }

    /// Whether style `n` looks the same in both.
    fn same(&self, other: &Written, n: usize) -> bool {
        match (self.xfs.get(n), other.xfs.get(n)) {
            (Some(a), Some(b)) => self.look(a) == other.look(b),
            _ => false,
        }
    }
}

#[derive(PartialEq, Clone, Copy)]
enum Format<'a> {
    Builtin(u32),
    Code(&'a str),
}

/// A style with everything its numbers point at.
#[derive(PartialEq)]
struct Look<'a> {
    font: &'a El,
    fill: &'a El,
    border: &'a El,
    format: Format<'a>,
    align: Option<&'a El>,
    quote: bool,
    named: Option<usize>,
}

const FONT_ORDER: [&str; 15] = [
    "b",
    "i",
    "strike",
    "condense",
    "extend",
    "outline",
    "shadow",
    "u",
    "vertAlign",
    "sz",
    "color",
    "name",
    "family",
    "charset",
    "scheme",
];
const DXF_ORDER: [&str; 7] = [
    "font",
    "numFmt",
    "fill",
    "alignment",
    "border",
    "protection",
    "extLst",
];
const SHEET_ORDER: [&str; 11] = [
    "numFmts",
    "fonts",
    "fills",
    "borders",
    "cellStyleXfs",
    "cellXfs",
    "cellStyles",
    "dxfs",
    "tableStyles",
    "colors",
    "extLst",
];

/// Puts a child where the schema wants it (before the first one that comes later).
fn insert_ordered(parent: &mut El, child: El, order: &[&str]) {
    let rank = |n: &str| {
        let n = split_prefix(n).1;
        order.iter().position(|o| *o == n).unwrap_or(order.len())
    };
    let r = rank(&child.name);
    let at = parent
        .children
        .iter()
        .position(|n| matches!(n, Node::El(e) if rank(&e.name) > r))
        .unwrap_or(parent.children.len());
    parent.children.insert(at, Node::El(child));
}

/// Gives an element written by the engine the prefix the file uses.
fn with_prefix(e: &El, px: &Px) -> El {
    let mut e = e.clone();
    fn go(e: &mut El, px: &Px) {
        e.name = px.name(&e.name);
        for c in &mut e.children {
            if let Node::El(c) = c {
                go(c, px);
            }
        }
    }
    if !px.is_empty() {
        go(&mut e, px);
    }
    e
}

/// One of the lists in the styles part, with a quick way to find an entry again.
struct List {
    items: Vec<El>,
    index: HashMap<String, usize>,
}

impl List {
    fn new(items: Vec<El>) -> List {
        let mut index = HashMap::new();
        for (i, e) in items.iter().enumerate() {
            index.entry(e.to_xml()).or_insert(i);
        }
        List { items, index }
    }

    fn intern(&mut self, e: El) -> usize {
        let key = e.to_xml();
        if let Some(i) = self.index.get(&key) {
            return *i;
        }
        self.items.push(e);
        self.index.insert(key, self.items.len() - 1);
        self.items.len() - 1
    }
}

pub struct Styles {
    doc: Doc,
    px: Px,
    fonts: List,
    fills: List,
    borders: List,
    xfs: List,
    style_xfs: List,
    names: Vec<El>,
    dxfs: Vec<El>,
    formats: Vec<El>,
    before: Written,
    after: Written,
    /// the engine numbers the file's own styles the same way the file does
    aligned: bool,
    /// and none of them changed since
    kept: bool,
    named: HashMap<usize, usize>,
    cache: HashMap<(usize, usize, usize), usize>,
    dxf_cache: HashMap<usize, usize>,
    /// how long each list is in the file, and when saving began
    sizes: [usize; 8],
    start: [usize; 8],
}

impl Styles {
    pub fn new(part: &[u8], before: &[u8], after: &[u8]) -> Result<Styles> {
        let doc = parse(part)?;
        let px = Px::of(&doc.root.name);
        let get = |n: &str| list(&doc.root, &px.name(n));
        let before = Written::read(before)?;
        let after = Written::read(after)?;
        let xfs = get("cellXfs");
        let aligned = xfs.len() == before.xfs.len();
        let kept = after.xfs.len() >= before.xfs.len()
            && (0..before.xfs.len()).all(|n| before.same(&after, n));
        let mut s = Styles {
            fonts: List::new(get("fonts")),
            fills: List::new(get("fills")),
            borders: List::new(get("borders")),
            xfs: List::new(xfs),
            style_xfs: List::new(get("cellStyleXfs")),
            names: get("cellStyles"),
            dxfs: get("dxfs"),
            formats: get("numFmts"),
            doc,
            px,
            before,
            after,
            aligned,
            kept,
            named: HashMap::new(),
            cache: HashMap::new(),
            dxf_cache: HashMap::new(),
            sizes: [0; 8],
            start: [0; 8],
        };
        s.sizes = s.lens();
        if s.xfs.items.is_empty() {
            // the engine makes up the one style every workbook needs
            if s.before.xfs.len() != 1 {
                bail!("the workbook has no cell styles");
            }
            if s.fonts.items.is_empty() {
                let font = ["sz=11", "name=Calibri", "family=2"].iter().fold(
                    El::new(&s.px.name("font")),
                    |f, kv| {
                        let (k, v) = kv.split_once('=').unwrap();
                        f.with_child(El::new(&s.px.name(k)).with_attr("val", v))
                    },
                );
                s.fonts.intern(font);
            }
            for kind in ["none", "gray125"] {
                if s.fills.items.len() < 2 {
                    let f = El::new(&s.px.name("fill")).with_child(
                        El::new(&s.px.name("patternFill")).with_attr("patternType", kind),
                    );
                    s.fills.intern(f);
                }
            }
            s.borders
                .items
                .is_empty()
                .then(|| s.borders.intern(El::new(&s.px.name("border"))));
            s.xfs.intern(
                El::new(&s.px.name("xf"))
                    .with_attr("numFmtId", "0")
                    .with_attr("fontId", "0")
                    .with_attr("fillId", "0")
                    .with_attr("borderId", "0"),
            );
            s.aligned = true;
        }
        // (what was just made up only goes into the file along with something new)
        s.start = s.lens();
        s.update_named()?;
        Ok(s)
    }

    fn lens(&self) -> [usize; 8] {
        [
            self.formats.len(),
            self.fonts.items.len(),
            self.fills.items.len(),
            self.borders.items.len(),
            self.style_xfs.items.len(),
            self.xfs.items.len(),
            self.names.len(),
            self.dxfs.len(),
        ]
    }

    /// True if every style the file had is still the engine's style of the same number.
    pub fn prefix_kept(&self) -> bool {
        self.kept
    }

    /// True if the engine's style `before` looks like its style `after` now.
    pub fn same(&self, before: usize, after: usize) -> bool {
        if before == after && self.kept {
            return true;
        }
        match (self.before.xfs.get(before), self.after.xfs.get(after)) {
            (Some(b), Some(a)) => self.before.look(b) == self.after.look(a),
            _ => before == after,
        }
    }

    /// True if the engine made this style after the file was opened.
    pub fn is_new(&self, after: usize) -> bool {
        after >= self.before.xfs.len()
    }

    /// The style in the file for a cell that now has the engine's style `after`.
    /// `from` is the style the cell has in the file and in the engine's copy of
    /// it, for a cell whose formatting was changed; `None` for a new cell.
    pub fn map(&mut self, from: Option<(usize, usize)>, after: usize) -> usize {
        if from.is_none() && self.aligned && self.before.same(&self.after, after) {
            return after;
        }
        let (base, before) = from.unwrap_or((0, 0));
        let base = if base < self.xfs.items.len() { base } else { 0 };
        if let Some(n) = self.cache.get(&(base, before, after)) {
            return *n;
        }
        let xf = self.xfs.items[base].clone();
        let n = match (
            self.before.xfs.get(before).cloned(),
            self.after.xfs.get(after).cloned(),
        ) {
            (Some(b), Some(a)) => {
                let xf = self.patch(xf, &b, &a, true);
                self.xfs.intern(xf)
            }
            _ => base,
        };
        self.cache.insert((base, before, after), n);
        n
    }

    /// Changes in `xf` what differs between two styles of the engine.
    fn patch(&mut self, mut xf: El, b: &El, a: &El, cell: bool) -> El {
        // the lists are borrowed from two places below, so take them out for a moment
        let before = std::mem::replace(&mut self.before, Written::empty());
        let after = std::mem::replace(&mut self.after, Written::empty());
        let (b, a) = (before.look(b), after.look(a));
        let apply = |xf: &mut El, what: &str| {
            if cell || xf.attr(what).is_some() {
                xf.set_attr(what, "1");
            }
        };
        if b.font != a.font {
            let old = self.fonts.items.get(num(&xf, "fontId")).cloned();
            let font = self.patch_font(old, b.font, a.font);
            let id = self.fonts.intern(font);
            xf.set_attr("fontId", &id.to_string());
            apply(&mut xf, "applyFont");
        }
        if b.fill != a.fill {
            let id = self.fills.intern(with_prefix(a.fill, &self.px));
            xf.set_attr("fillId", &id.to_string());
            apply(&mut xf, "applyFill");
        }
        if b.border != a.border {
            let old = self.borders.items.get(num(&xf, "borderId")).cloned();
            let border = self.patch_border(old, b.border, a.border);
            let id = self.borders.intern(border);
            xf.set_attr("borderId", &id.to_string());
            apply(&mut xf, "applyBorder");
        }
        if b.format != a.format {
            let id = self.format_id(a.format);
            xf.set_attr("numFmtId", &id.to_string());
            apply(&mut xf, "applyNumberFormat");
        }
        let get = |l: &Look, k: &str| l.align.and_then(|e| e.attr(k)).map(str::to_string);
        for k in ["horizontal", "vertical", "wrapText"] {
            let (was, is) = (get(&b, k), get(&a, k));
            if was == is {
                continue;
            }
            let name = self.px.name("alignment");
            if xf.child(&name).is_none() {
                xf.children.insert(0, Node::El(El::new(&name)));
            }
            let al = xf.child_mut(&name).unwrap();
            match is {
                Some(v) => al.set_attr(k, &v),
                None => al.remove_attr(k),
            }
            if k == "horizontal" {
                // an indent only means something with the alignment it was made for
                al.remove_attr("indent");
            }
            apply(&mut xf, "applyAlignment");
        }
        if b.quote != a.quote {
            if a.quote {
                xf.set_attr("quotePrefix", "1");
            } else {
                xf.remove_attr("quotePrefix");
            }
        }
        // The engine forgets which named style a cell has when its formatting is
        // changed; the file remembers. ("Normal" is for cells that look normal.)
        let normal = || {
            after.style_xfs.first().is_some_and(|n| {
                let n = after.look(n);
                (n.font, n.fill, n.border, n.format) == (a.font, a.fill, a.border, a.format)
            })
        };
        if cell && b.named != a.named && (a.named.unwrap_or(0) != 0 || normal()) {
            let n = a.named.unwrap_or(0);
            let id = self.named.get(&n).copied().unwrap_or(n);
            if id < self.style_xfs.items.len() {
                xf.set_attr("xfId", &id.to_string());
            }
        }
        self.before = before;
        self.after = after;
        xf
    }

    fn patch_font(&self, old: Option<El>, b: &El, a: &El) -> El {
        let mut font = old.unwrap_or_else(|| El::new(&self.px.name("font")));
        let mut renamed = false;
        for k in [
            "sz", "color", "name", "b", "i", "u", "strike", "family", "scheme",
        ] {
            let (was, is) = (b.child(k), a.child(k));
            if was == is {
                continue;
            }
            renamed |= k == "name";
            font.remove_children(&self.px.name(k));
            if let Some(e) = is {
                insert_ordered(&mut font, with_prefix(e, &self.px), &FONT_ORDER);
            }
        }
        if renamed {
            // these belong to the font it had
            font.remove_children(&self.px.name("charset"));
            if b.child("scheme") == a.child("scheme") {
                font.remove_children(&self.px.name("scheme"));
            }
        }
        font
    }

    fn patch_border(&self, old: Option<El>, b: &El, a: &El) -> El {
        let mut border = old.unwrap_or_else(|| El::new(&self.px.name("border")));
        let order = [
            "start",
            "end",
            "left",
            "right",
            "top",
            "bottom",
            "diagonal",
            "vertical",
            "horizontal",
        ];
        for k in ["left", "right", "top", "bottom", "diagonal"] {
            if b.child(k) == a.child(k) {
                continue;
            }
            border.remove_children(&self.px.name(k));
            match k {
                "left" => border.remove_children(&self.px.name("start")),
                "right" => border.remove_children(&self.px.name("end")),
                _ => {}
            }
            let side = a.child(k).cloned().unwrap_or_else(|| El::new(k));
            insert_ordered(&mut border, with_prefix(&side, &self.px), &order);
        }
        border
    }

    fn format_id(&mut self, f: Format) -> u32 {
        let code = match f {
            Format::Builtin(id) => return id,
            Format::Code(c) => c,
        };
        let mut next = 164;
        for e in &self.formats {
            let id = num(e, "numFmtId") as u32;
            if e.attr("formatCode") == Some(code) {
                return id;
            }
            next = next.max(id + 1);
        }
        self.formats.push(
            El::new(&self.px.name("numFmt"))
                .with_attr("numFmtId", &next.to_string())
                .with_attr("formatCode", code),
        );
        next
    }

    /// Named styles ("Good", "Heading 1") that were added or changed.
    fn update_named(&mut self) -> Result<()> {
        let plain = El::new("xf");
        for n in 0..self.after.style_xfs.len() {
            let a = self.after.style_xfs[n].clone();
            let old = self.before.style_xfs.get(n).cloned();
            if old
                .as_ref()
                .is_some_and(|b| self.before.look(b) == self.after.look(&a))
            {
                continue;
            }
            match old {
                Some(b) if n < self.style_xfs.items.len() => {
                    let xf = self.patch(self.style_xfs.items[n].clone(), &b, &a, false);
                    self.style_xfs.items[n] = xf;
                    (self.sizes[4], self.start[4]) = (usize::MAX, usize::MAX); // changed in place
                }
                _ => {
                    let b = self.before.xfs.first().cloned().unwrap_or(plain.clone());
                    let base = El::new(&self.px.name("xf"))
                        .with_attr("numFmtId", "0")
                        .with_attr("fontId", "0")
                        .with_attr("fillId", "0")
                        .with_attr("borderId", "0");
                    let xf = self.patch(base, &b, &a, false);
                    self.style_xfs.items.push(xf);
                    self.named.insert(n, self.style_xfs.items.len() - 1);
                }
            }
        }
        let had = |n: &str| self.before.names.iter().any(|e| e.attr("name") == Some(n));
        let new: Vec<El> = self
            .after
            .names
            .iter()
            .filter(|e| !had(e.attr("name").unwrap_or_default()))
            .cloned()
            .collect();
        for e in new {
            let name = e.attr("name").unwrap_or_default().to_string();
            let n = num(&e, "xfId");
            let id = self.named.get(&n).copied().unwrap_or(n);
            let mut s = El::new(&self.px.name("cellStyle"))
                .with_attr("name", &name)
                .with_attr("xfId", &id.to_string());
            // (the engine gives styles a person made the number of "Normal")
            if num(&e, "builtinId") != 0 {
                s.set_attr("builtinId", e.attr("builtinId").unwrap());
            }
            self.names.push(s);
        }
        Ok(())
    }

    /// The number, in the file, of a conditional format's look.
    pub fn map_dxf(&mut self, after: usize) -> Option<usize> {
        if let Some(n) = self.dxf_cache.get(&after) {
            return Some(*n);
        }
        let e = self.after.dxfs.get(after)?;
        let known = after < self.sizes[7] && self.before.dxfs.get(after) == Some(e);
        let n = if known {
            after
        } else {
            let mut d = El::new(&self.px.name("dxf"));
            for c in e.elements() {
                insert_ordered(&mut d, with_prefix(c, &self.px), &DXF_ORDER);
            }
            self.dxfs.push(d);
            self.dxfs.len() - 1
        };
        self.dxf_cache.insert(after, n);
        Some(n)
    }

    /// The styles part, if anything was added to it.
    pub fn into_bytes(self) -> Option<Vec<u8>> {
        if self.lens() == self.start {
            return None;
        }
        let mut doc = self.doc;
        let px = self.px;
        let lists = [
            ("numFmts", self.formats),
            ("fonts", self.fonts.items),
            ("fills", self.fills.items),
            ("borders", self.borders.items),
            ("cellStyleXfs", self.style_xfs.items),
            ("cellXfs", self.xfs.items),
            ("cellStyles", self.names),
            ("dxfs", self.dxfs),
        ];
        for ((name, items), was) in lists.into_iter().zip(self.sizes) {
            if items.len() == was {
                continue;
            }
            let full = px.name(name);
            if doc.root.child(&full).is_none() {
                insert_ordered(&mut doc.root, El::new(&full), &SHEET_ORDER);
            }
            let l = doc.root.child_mut(&full).unwrap();
            l.set_attr("count", &items.len().to_string());
            l.children = items.into_iter().map(Node::El).collect();
        }
        Some(doc.to_bytes())
    }
}

impl Written {
    fn empty() -> Written {
        Written {
            xfs: vec![],
            style_xfs: vec![],
            names: vec![],
            dxfs: vec![],
            fonts: vec![],
            fills: vec![],
            borders: vec![],
            formats: HashMap::new(),
        }
    }
}
