//! Word (.docx) documents as an editable model, and back.
//!
//! `WordDoc::model()` turns `word/document.xml` into a ProseMirror-style JSON
//! document the editor can show. Everything the editor does not understand
//! (fields, comments, tracked changes, text boxes, ...) is carried along as raw
//! XML and written back unchanged, so saving never loses content.
//! `WordDoc::save()` takes the edited JSON and builds a new .docx: only the
//! parts that changed are rewritten, every other part is copied byte-for-byte.

use crate::ooxml::{Kind, Package};
use crate::xml::{self, El, Node, esc_attr, esc_text};
use anyhow::{Context, Result, bail};
use serde_json::{Map, Value, json};
use std::collections::{BTreeSet, HashMap};

pub const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const WP_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const A_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const PIC_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";
pub(crate) const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";
pub(crate) const PKG_REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const CT_NUMBERING: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml";
const CT_STYLES: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml";

// ---------------------------------------------------------------- relationships

#[derive(Debug, Clone)]
pub(crate) struct Rel {
    pub(crate) id: String,
    pub(crate) typ: String,
    pub(crate) target: String,
    pub(crate) external: bool,
}

#[derive(Debug, Clone)]
pub(crate) struct Rels {
    pub(crate) list: Vec<Rel>,
    pub(crate) changed: bool,
}

impl Rels {
    pub(crate) fn parse(bytes: Option<Vec<u8>>) -> Result<Rels> {
        let mut list = Vec::new();
        if let Some(b) = bytes {
            let d = xml::parse(&b)?;
            for e in d
                .root
                .elements()
                .filter(|e| e.name.ends_with("Relationship"))
            {
                list.push(Rel {
                    id: e.attr("Id").unwrap_or_default().to_string(),
                    typ: e.attr("Type").unwrap_or_default().to_string(),
                    target: e.attr("Target").unwrap_or_default().to_string(),
                    external: e.attr("TargetMode") == Some("External"),
                });
            }
        }
        Ok(Rels {
            list,
            changed: false,
        })
    }

    pub(crate) fn get(&self, id: &str) -> Option<&Rel> {
        self.list.iter().find(|r| r.id == id)
    }

    pub(crate) fn of_type(&self, suffix: &str) -> Option<&Rel> {
        self.list.iter().find(|r| r.typ.ends_with(suffix))
    }

    pub(crate) fn next_id(&self) -> String {
        let mut n = self.list.len() + 1;
        loop {
            let id = format!("rId{n}");
            if self.get(&id).is_none() {
                return id;
            }
            n += 1;
        }
    }

    pub(crate) fn add(&mut self, typ: &str, target: &str, external: bool) -> String {
        let full = format!("{REL}{typ}");
        if let Some(r) = self
            .list
            .iter()
            .find(|r| r.typ == full && r.target == target && r.external == external)
        {
            return r.id.clone();
        }
        let id = self.next_id();
        self.list.push(Rel {
            id: id.clone(),
            typ: format!("{REL}{typ}"),
            target: target.to_string(),
            external,
        });
        self.changed = true;
        id
    }

    pub(crate) fn to_bytes_without(&self, skip: &BTreeSet<&str>) -> Vec<u8> {
        let mut s = String::from(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<Relationships xmlns=\"",
        );
        s.push_str(PKG_REL_NS);
        s.push_str("\">");
        for r in self.list.iter().filter(|r| !skip.contains(r.id.as_str())) {
            s.push_str("<Relationship Id=\"");
            esc_attr(&r.id, &mut s);
            s.push_str("\" Type=\"");
            esc_attr(&r.typ, &mut s);
            s.push_str("\" Target=\"");
            esc_attr(&r.target, &mut s);
            s.push('"');
            if r.external {
                s.push_str(" TargetMode=\"External\"");
            }
            s.push_str("/>");
        }
        s.push_str("</Relationships>");
        s.into_bytes()
    }
}

/// Join a relationship target to the folder of the part that owns it.
pub(crate) fn resolve(dir: &str, target: &str) -> String {
    if let Some(t) = target.strip_prefix('/') {
        return t.to_string();
    }
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for seg in target.split('/') {
        match seg {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            s => parts.push(s),
        }
    }
    parts.join("/")
}

pub(crate) fn rels_path(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
        None => format!("_rels/{part}.rels"),
    }
}

// ---------------------------------------------------------------- the document

struct NewMedia {
    rid: String,
    part: String,
    data: Vec<u8>,
    ext: String,
}

#[derive(Debug, Clone, Default)]
struct ThemeFonts {
    major_latin: String,
    minor_latin: String,
    major_ea: String,
    minor_ea: String,
}

#[derive(Debug, Clone, Default)]
struct ListIds {
    bullet: String,
    decimal: String,
    make_bullet: bool,
    make_decimal: bool,
    next_abstract: i64,
    /// highest list id in use
    max_num: i64,
    /// lists started with `new_list`: (id, bulleted)
    restarts: Vec<(String, bool)>,
}

pub struct WordDoc {
    pkg: Package,
    part: String,
    dir: String,
    doc: xml::Doc,
    rels: Rels,
    styles_part: String,
    styles: Option<xml::Doc>,
    numbering_part: String,
    numbering: Option<xml::Doc>,
    theme: ThemeFonts,
    lists: ListIds,
    media: Vec<NewMedia>,
    next_media: usize,
}

fn val(e: Option<&El>) -> Option<String> {
    e.and_then(|e| e.attr("w:val")).map(str::to_string)
}

fn on(e: &El) -> bool {
    !matches!(e.attr("w:val"), Some("0" | "false" | "off" | "none"))
}

fn attrs_map(e: &El) -> Value {
    let mut m = Map::new();
    for (k, v) in &e.attrs {
        m.insert(k.clone(), Value::String(v.clone()));
    }
    Value::Object(m)
}

fn map_attrs(v: &Value) -> Vec<(String, String)> {
    v.as_object()
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect()
        })
        .unwrap_or_default()
}

fn short(s: &str) -> String {
    let t: String = s.chars().take(80).collect();
    if s.chars().count() > 80 {
        format!("{t}…")
    } else {
        t
    }
}

impl WordDoc {
    pub fn open(data: Vec<u8>) -> Result<WordDoc> {
        let pkg = Package::from_bytes(data)?;
        if pkg.kind != Kind::Word {
            bail!("not a Word document");
        }
        let root_rels = Rels::parse(pkg.read("_rels/.rels").ok())?;
        let part = root_rels
            .of_type("/officeDocument")
            .map(|r| resolve("", &r.target))
            .unwrap_or_else(|| "word/document.xml".to_string());
        let dir = part
            .rsplit_once('/')
            .map(|(d, _)| format!("{d}/"))
            .unwrap_or_default();
        let doc = xml::parse(&pkg.read(&part)?).context("could not read the document")?;
        if doc.root.attr("xmlns:w") != Some(W_NS) {
            bail!("this Word file uses an unusual XML layout that the editor cannot open");
        }
        let rels = Rels::parse(pkg.read(&rels_path(&part)).ok())?;
        let find_part = |suffix: &str, default: &str| -> String {
            rels.of_type(suffix)
                .map(|r| resolve(&dir, &r.target))
                .unwrap_or_else(|| format!("{dir}{default}"))
        };
        let styles_part = find_part("/styles", "styles.xml");
        let numbering_part = find_part("/numbering", "numbering.xml");
        let styles = pkg
            .read(&styles_part)
            .ok()
            .and_then(|b| xml::parse(&b).ok());
        let numbering = pkg
            .read(&numbering_part)
            .ok()
            .and_then(|b| xml::parse(&b).ok());
        let theme = rels
            .of_type("/theme")
            .and_then(|r| pkg.read(&resolve(&dir, &r.target)).ok())
            .and_then(|b| xml::parse(&b).ok())
            .map(|d| theme_fonts(&d.root))
            .unwrap_or_default();
        let mut w = WordDoc {
            pkg,
            part,
            dir,
            doc,
            rels,
            styles_part,
            styles,
            numbering_part,
            numbering,
            theme,
            lists: ListIds::default(),
            media: Vec::new(),
            next_media: 1,
        };
        w.lists = w.find_list_ids();
        Ok(w)
    }

    /// A new, empty document.
    pub fn blank() -> Result<WordDoc> {
        WordDoc::open(blank_docx()?)
    }

    fn body(&self) -> Option<&El> {
        self.doc.root.child("w:body")
    }

    // ------------------------------------------------------------ reading

    /// The editor model as JSON: the document plus what the editor needs to show it.
    pub fn model(&self) -> Result<Value> {
        let mut blocks = Vec::new();
        let mut sect = None;
        if let Some(body) = self.body() {
            let els: Vec<&El> = body.elements().collect();
            for (i, el) in els.iter().enumerate() {
                if el.name == "w:sectPr" && i == els.len() - 1 {
                    sect = Some(*el);
                    continue;
                }
                self.block(el, &mut blocks);
            }
        }
        if blocks.is_empty() {
            blocks.push(json!({"type": "paragraph", "attrs": para_attrs(None)}));
        }
        Ok(json!({
            "doc": {"type": "doc", "content": blocks},
            "page": page_of(sect),
            "header": self.header_footer(sect, "w:headerReference"),
            "footer": self.header_footer(sect, "w:footerReference"),
            "styles": self.styles_model(),
            "numbering": self.numbering_model(),
            "lists": {"bullet": self.lists.bullet, "decimal": self.lists.decimal},
            "fonts": self.fonts_used(),
            "theme": {
                "majorLatin": self.theme.major_latin, "minorLatin": self.theme.minor_latin,
                "majorEa": self.theme.major_ea, "minorEa": self.theme.minor_ea,
            },
        }))
    }

    fn block(&self, el: &El, out: &mut Vec<Value>) {
        match el.name.as_str() {
            "w:p" => out.push(self.paragraph(el)),
            "w:tbl" => match self.table(el) {
                Some(t) => out.push(t),
                None => out.push(raw_block(el)),
            },
            _ => out.push(raw_block(el)),
        }
    }

    fn paragraph(&self, p: &El) -> Value {
        let mut content = Vec::new();
        for c in p.elements() {
            match c.name.as_str() {
                "w:pPr" | "w:proofErr" => {}
                "w:r" => self.run(c, None, &mut content),
                "w:hyperlink" => {
                    let ok = c.elements().all(|r| r.name == "w:r" && self.run_ok(r));
                    if ok {
                        let link = link_mark(c, &self.rels);
                        for r in c.elements() {
                            self.run(r, Some(&link), &mut content);
                        }
                    } else {
                        content.push(raw_inline(c));
                    }
                }
                _ => content.push(raw_inline(c)),
            }
        }
        let mut node = json!({"type": "paragraph", "attrs": para_attrs(p.child("w:pPr"))});
        if !content.is_empty() {
            node["content"] = Value::Array(content);
        }
        node
    }

    /// Can every child of this run be edited?
    fn run_ok(&self, r: &El) -> bool {
        r.elements().all(|c| match c.name.as_str() {
            "w:rPr"
            | "w:t"
            | "w:tab"
            | "w:cr"
            | "w:lastRenderedPageBreak"
            | "w:noBreakHyphen"
            | "w:softHyphen" => true,
            "w:br" => matches!(c.attr("w:type"), None | Some("page") | Some("textWrapping")),
            "w:drawing" => picture(c).is_some(),
            _ => false,
        })
    }

    fn run(&self, r: &El, link: Option<&Value>, out: &mut Vec<Value>) {
        if !self.run_ok(r) {
            out.push(raw_inline(r));
            return;
        }
        let mut marks = rpr_marks(r.child("w:rPr"));
        if let Some(l) = link {
            marks.push(l.clone());
        }
        let with_marks = |mut v: Value| -> Value {
            if !marks.is_empty() {
                v["marks"] = Value::Array(marks.clone());
            }
            v
        };
        for c in r.elements() {
            match c.name.as_str() {
                "w:t" => {
                    let t = c.text();
                    if !t.is_empty() {
                        out.push(with_marks(json!({"type": "text", "text": t})));
                    }
                }
                "w:noBreakHyphen" => {
                    out.push(with_marks(json!({"type": "text", "text": "\u{2011}"})))
                }
                "w:softHyphen" => out.push(with_marks(json!({"type": "text", "text": "\u{00AD}"}))),
                "w:tab" => out.push(with_marks(json!({"type": "tab"}))),
                "w:cr" => out.push(with_marks(json!({"type": "hard_break"}))),
                "w:br" => {
                    if c.attr("w:type") == Some("page") {
                        out.push(json!({"type": "page_break"}));
                    } else {
                        out.push(with_marks(json!({"type": "hard_break"})));
                    }
                }
                "w:drawing" => {
                    if let Some((rid, cx, cy, alt)) = picture(c) {
                        out.push(with_marks(json!({"type": "image", "attrs": {
                            "rid": rid, "cx": cx, "cy": cy, "alt": alt, "xml": c.to_xml(),
                        }})));
                    }
                }
                _ => {}
            }
        }
    }

    fn table(&self, t: &El) -> Option<Value> {
        let mut rows = Vec::new();
        let mut grid = Vec::new();
        let mut tblpr = String::new();
        for c in t.elements() {
            match c.name.as_str() {
                "w:tblPr" => tblpr = c.to_xml(),
                "w:tblGrid" => {
                    grid = c
                        .elements()
                        .filter(|g| g.name == "w:gridCol")
                        .map(|g| {
                            g.attr("w:w")
                                .and_then(|w| w.parse::<i64>().ok())
                                .unwrap_or(0)
                        })
                        .collect();
                }
                "w:tr" => rows.push(self.row(c)?),
                _ => return None,
            }
        }
        if rows.is_empty() {
            return None;
        }
        Some(json!({"type": "table", "attrs": {"tblpr": tblpr, "grid": grid}, "content": rows}))
    }

    fn row(&self, tr: &El) -> Option<Value> {
        let mut cells = Vec::new();
        let mut trpr = String::new();
        for c in tr.elements() {
            match c.name.as_str() {
                "w:trPr" => trpr = c.to_xml(),
                "w:tc" => {
                    let tcpr = c.child("w:tcPr");
                    let span = tcpr
                        .and_then(|p| val(p.child("w:gridSpan")))
                        .and_then(|v| v.parse::<i64>().ok())
                        .unwrap_or(1);
                    let vmerge = tcpr.and_then(|p| p.child("w:vMerge")).map(|m| {
                        if m.attr("w:val") == Some("restart") {
                            "restart"
                        } else {
                            "continue"
                        }
                    });
                    let width = tcpr
                        .and_then(|p| p.child("w:tcW"))
                        .and_then(|w| w.attr("w:w"))
                        .and_then(|w| w.parse::<i64>().ok());
                    let mut blocks = Vec::new();
                    for b in c.elements().filter(|b| b.name != "w:tcPr") {
                        self.block(b, &mut blocks);
                    }
                    if blocks.is_empty() {
                        blocks.push(json!({"type": "paragraph", "attrs": para_attrs(None)}));
                    }
                    cells.push(json!({"type": "table_cell", "attrs": {
                        "tcpr": tcpr.map(|p| p.to_xml()).unwrap_or_default(),
                        "colspan": span, "vmerge": vmerge, "w": width,
                    }, "content": blocks}));
                }
                _ => return None,
            }
        }
        if cells.is_empty() {
            return None;
        }
        Some(json!({"type": "table_row", "attrs": {"trpr": trpr}, "content": cells}))
    }

    fn header_footer(&self, sect: Option<&El>, kind: &str) -> String {
        let Some(sect) = sect else {
            return String::new();
        };
        let Some(r) = sect
            .elements()
            .filter(|e| e.name == kind)
            .find(|e| e.attr("w:type").unwrap_or("default") == "default")
            .and_then(|e| e.attr("r:id"))
            .and_then(|id| self.rels.get(id))
        else {
            return String::new();
        };
        let Ok(b) = self.pkg.read(&resolve(&self.dir, &r.target)) else {
            return String::new();
        };
        let Ok(d) = xml::parse(&b) else {
            return String::new();
        };
        d.root
            .elements()
            .filter(|p| p.name == "w:p")
            .map(|p| p.visible_text())
            .filter(|t| !t.trim().is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn fonts_used(&self) -> Vec<String> {
        let mut set = BTreeSet::new();
        let ft = self
            .rels
            .of_type("/fontTable")
            .and_then(|r| self.pkg.read(&resolve(&self.dir, &r.target)).ok())
            .and_then(|b| xml::parse(&b).ok());
        if let Some(ft) = ft {
            for f in ft.root.elements().filter(|e| e.name == "w:font") {
                if let Some(n) = f.attr("w:name") {
                    set.insert(n.to_string());
                }
            }
        }
        set.into_iter().collect()
    }

    // ------------------------------------------------------------ styles

    fn theme_font(&self, name: &str) -> Option<String> {
        let f = match name {
            "majorHAnsi" | "majorAscii" | "majorBidi" => &self.theme.major_latin,
            "minorHAnsi" | "minorAscii" | "minorBidi" => &self.theme.minor_latin,
            "majorEastAsia" => &self.theme.major_ea,
            "minorEastAsia" => &self.theme.minor_ea,
            _ => return None,
        };
        (!f.is_empty()).then(|| f.clone())
    }

    /// Latin and East Asian font names from a `w:rFonts`, resolving theme fonts.
    fn fonts_of(&self, rf: &El) -> (Option<String>, Option<String>) {
        let pick = |direct: &str, theme: &str| -> Option<String> {
            rf.attr(direct)
                .map(str::to_string)
                .or_else(|| rf.attr(theme).and_then(|t| self.theme_font(t)))
        };
        (
            pick("w:ascii", "w:asciiTheme"),
            pick("w:eastAsia", "w:eastAsiaTheme"),
        )
    }

    fn style_props(&self, ppr: Option<&El>, rpr: Option<&El>, p: &mut StyleProps) {
        if let Some(rpr) = rpr {
            for c in rpr.elements() {
                match c.name.as_str() {
                    "w:b" => p.bold = Some(on(c)),
                    "w:i" => p.italic = Some(on(c)),
                    "w:caps" => p.caps = Some(on(c)),
                    "w:sz" => p.size = c.attr("w:val").and_then(|v| v.parse().ok()),
                    "w:color" => {
                        if let Some(v) = c.attr("w:val").filter(|v| *v != "auto") {
                            p.color = Some(v.to_string());
                        }
                    }
                    "w:rFonts" => {
                        let (a, e) = self.fonts_of(c);
                        if a.is_some() {
                            p.ascii = a;
                        }
                        if e.is_some() {
                            p.ea = e;
                        }
                    }
                    _ => {}
                }
            }
        }
        if let Some(ppr) = ppr {
            for c in ppr.elements() {
                match c.name.as_str() {
                    "w:jc" => p.align = c.attr("w:val").map(str::to_string),
                    "w:contextualSpacing" => p.contextual = Some(on(c)),
                    "w:numPr" => {
                        if let Some(id) = val(c.child("w:numId")) {
                            let lvl = val(c.child("w:ilvl"))
                                .and_then(|v| v.parse().ok())
                                .unwrap_or(0);
                            p.num = Some((id, lvl));
                        }
                    }
                    "w:spacing" => {
                        let n = |k: &str| c.attr(k).and_then(|v| v.parse::<i64>().ok());
                        if let Some(v) = n("w:before") {
                            p.before = Some(v);
                        }
                        if let Some(v) = n("w:after") {
                            p.after = Some(v);
                        }
                        if let Some(v) = n("w:line") {
                            p.line = Some((v, c.attr("w:lineRule").unwrap_or("auto").to_string()));
                        }
                    }
                    "w:ind" => {
                        let n = |k: &str| c.attr(k).and_then(|v| v.parse::<i64>().ok());
                        if let Some(v) = n("w:left").or_else(|| n("w:start")) {
                            p.left = Some(v);
                        }
                        if let Some(v) = n("w:firstLine") {
                            p.first = Some(v);
                        }
                        if let Some(v) = n("w:hanging") {
                            p.first = Some(-v);
                        }
                    }
                    _ => {}
                }
            }
        }
    }

    fn style_chain(&self, styles: &El, id: &str, seen: &mut Vec<String>, p: &mut StyleProps) {
        if seen.iter().any(|s| s == id) || seen.len() > 20 {
            return;
        }
        seen.push(id.to_string());
        let Some(s) = styles
            .elements()
            .find(|s| s.name == "w:style" && s.attr("w:styleId") == Some(id))
        else {
            return;
        };
        if let Some(b) = val(s.child("w:basedOn")) {
            self.style_chain(styles, &b, seen, p);
        }
        self.style_props(s.child("w:pPr"), s.child("w:rPr"), p);
    }

    fn styles_model(&self) -> Value {
        let mut base = StyleProps {
            size: Some(20),
            ..Default::default()
        };
        if base.ascii.is_none() && !self.theme.minor_latin.is_empty() {
            base.ascii = Some(self.theme.minor_latin.clone());
        }
        if !self.theme.minor_ea.is_empty() {
            base.ea = Some(self.theme.minor_ea.clone());
        }
        let mut list = Vec::new();
        let mut default_id = String::new();
        let mut names = BTreeSet::new();
        if let Some(st) = &self.styles {
            let root = &st.root;
            if let Some(dd) = root.child("w:docDefaults") {
                let rpr = dd.child("w:rPrDefault").and_then(|r| r.child("w:rPr"));
                let ppr = dd.child("w:pPrDefault").and_then(|r| r.child("w:pPr"));
                self.style_props(ppr, rpr, &mut base);
            }
            for s in root
                .elements()
                .filter(|s| s.name == "w:style" && s.attr("w:type") == Some("paragraph"))
            {
                let id = s.attr("w:styleId").unwrap_or_default().to_string();
                let name = val(s.child("w:name")).unwrap_or_else(|| id.clone());
                if s.attr("w:default") == Some("1") && default_id.is_empty() {
                    default_id = id.clone();
                }
                let mut p = StyleProps::default();
                self.style_chain(root, &id, &mut Vec::new(), &mut p);
                names.insert(name.to_lowercase());
                let hidden =
                    s.child("w:semiHidden").is_some() && s.child("w:unhideWhenUsed").is_none();
                list.push(json!({"id": id, "name": name, "props": p.to_json(), "hidden": hidden}));
            }
        }
        // Built-in styles the toolbar offers even when the file does not define them yet.
        for (id, name) in BUILTIN_STYLES {
            if !names.contains(&name.to_lowercase()) {
                list.push(
                    json!({"id": id, "name": name, "props": builtin_props(id), "missing": true}),
                );
            }
        }
        json!({"defaults": base.to_json(), "default": default_id, "list": list})
    }

    // ------------------------------------------------------------ numbering

    fn numbering_model(&self) -> Value {
        let mut nums = Map::new();
        let mut abstracts: HashMap<String, Vec<Value>> = HashMap::new();
        let empty = xml::Doc {
            decl: None,
            root: El::new("w:numbering"),
        };
        let n = self.numbering.as_ref().unwrap_or(&empty);
        for a in n.root.elements().filter(|e| e.name == "w:abstractNum") {
            let id = a.attr("w:abstractNumId").unwrap_or_default().to_string();
            let mut levels = Vec::new();
            for l in a.elements().filter(|e| e.name == "w:lvl") {
                levels.push(level_json(l));
            }
            abstracts.insert(id, levels);
        }
        for num in n.root.elements().filter(|e| e.name == "w:num") {
            let id = num.attr("w:numId").unwrap_or_default().to_string();
            let Some(abs) = val(num.child("w:abstractNumId")) else {
                continue;
            };
            let mut levels = abstracts.get(&abs).cloned().unwrap_or_default();
            for o in num.elements().filter(|e| e.name == "w:lvlOverride") {
                let i: usize = o.attr("w:ilvl").and_then(|v| v.parse().ok()).unwrap_or(0);
                if let Some(l) = o.child("w:lvl")
                    && i < levels.len()
                {
                    levels[i] = level_json(l);
                }
                if let Some(s) = val(o.child("w:startOverride")).and_then(|v| v.parse::<i64>().ok())
                    && let Some(l) = levels.get_mut(i)
                {
                    l["start"] = json!(s);
                }
            }
            nums.insert(id, json!({"levels": levels}));
        }
        if self.lists.make_bullet {
            nums.insert(
                self.lists.bullet.clone(),
                json!({"levels": default_levels(true)}),
            );
        }
        if self.lists.make_decimal {
            nums.insert(
                self.lists.decimal.clone(),
                json!({"levels": default_levels(false)}),
            );
        }
        Value::Object(nums)
    }

    fn find_list_ids(&self) -> ListIds {
        let mut ids = ListIds::default();
        let mut max_num = 0i64;
        let mut max_abs = -1i64;
        if let Some(n) = &self.numbering {
            let mut fmt0: HashMap<String, String> = HashMap::new();
            for a in n.root.elements().filter(|e| e.name == "w:abstractNum") {
                let id = a.attr("w:abstractNumId").unwrap_or_default().to_string();
                max_abs = max_abs.max(id.parse().unwrap_or(0));
                if let Some(l0) = a
                    .elements()
                    .find(|l| l.name == "w:lvl" && l.attr("w:ilvl") == Some("0"))
                {
                    fmt0.insert(id, val(l0.child("w:numFmt")).unwrap_or_default());
                }
            }
            for num in n.root.elements().filter(|e| e.name == "w:num") {
                let id = num.attr("w:numId").unwrap_or_default().to_string();
                max_num = max_num.max(id.parse().unwrap_or(0));
                let f = val(num.child("w:abstractNumId"))
                    .and_then(|a| fmt0.get(&a).cloned())
                    .unwrap_or_default();
                if f == "bullet" && ids.bullet.is_empty() {
                    ids.bullet = id.clone();
                }
                if f == "decimal" && ids.decimal.is_empty() {
                    ids.decimal = id.clone();
                }
            }
        }
        ids.next_abstract = max_abs + 1;
        if ids.bullet.is_empty() {
            max_num += 1;
            ids.bullet = max_num.to_string();
            ids.make_bullet = true;
        }
        if ids.decimal.is_empty() {
            max_num += 1;
            ids.decimal = max_num.to_string();
            ids.make_decimal = true;
        }
        ids.max_num = max_num;
        ids
    }

    /// A new list that starts again at 1 (Word: "Restart at 1"); returns the id for paragraphs.
    /// It looks like the document's own bulleted or numbered list.
    pub fn new_list(&mut self, bullet: bool) -> String {
        self.lists.max_num += 1;
        let id = self.lists.max_num.to_string();
        self.lists.restarts.push((id.clone(), bullet));
        id
    }

    /// The abstract list definition behind a list id, in the file as opened.
    fn abstract_of(&self, num_id: &str) -> Option<String> {
        let n = self.numbering.as_ref()?;
        n.root
            .elements()
            .find(|e| e.name == "w:num" && e.attr("w:numId") == Some(num_id))
            .and_then(|e| val(e.child("w:abstractNumId")))
    }

    // ------------------------------------------------------------ media

    /// The bytes of an image in the document (or one added since opening), and its type.
    pub fn media(&self, rid: &str) -> Option<(Vec<u8>, String)> {
        let rel = self.rels.get(rid)?;
        let part = resolve(&self.dir, &rel.target);
        if let Some(m) = self.media.iter().find(|m| m.part == part) {
            return Some((m.data.clone(), mime_of(&m.ext).to_string()));
        }
        let data = self.pkg.read(&part).ok()?;
        let ext = part.rsplit('.').next().unwrap_or("").to_lowercase();
        Some((data, mime_of(&ext).to_string()))
    }

    /// Add a picture; returns its relationship id for an `image` node.
    pub fn add_image(&mut self, data: Vec<u8>, ext: &str) -> String {
        let ext = match ext.to_lowercase().as_str() {
            "jpeg" => "jpg".to_string(),
            e => e.to_string(),
        };
        let name = loop {
            let n = format!("media/offsed{}.{ext}", self.next_media);
            self.next_media += 1;
            if !self
                .pkg
                .names
                .iter()
                .any(|x| *x == format!("{}{n}", self.dir))
            {
                break n;
            }
        };
        let rid = self.rels.add("image", &name, false);
        self.media.push(NewMedia {
            rid: rid.clone(),
            part: format!("{}{name}", self.dir),
            data,
            ext,
        });
        rid
    }

    // ------------------------------------------------------------ writing

    /// Build the .docx for an edited model (`doc` is the editor's document JSON).
    pub fn save(&mut self, doc: &Value) -> Result<Vec<u8>> {
        let mut used_styles = BTreeSet::new();
        let mut used_nums = BTreeSet::new();
        let mut used_media = BTreeSet::new();
        let mut body = String::with_capacity(64 * 1024);
        let blocks = doc["content"].as_array().cloned().unwrap_or_default();
        let mut w = Writer {
            rels: &mut self.rels,
            used_styles: &mut used_styles,
            used_nums: &mut used_nums,
            used_media: &mut used_media,
            pic_id: 1000,
        };
        for b in &blocks {
            w.block(b, &mut body)?;
        }
        if blocks.is_empty() {
            body.push_str("<w:p/>");
        }

        // document.xml: same root (namespaces) and final section, new body
        let mut root = self.doc.root.clone();
        for (p, ns) in [("r", R_NS), ("wp", WP_NS), ("a", A_NS), ("pic", PIC_NS)] {
            let key = format!("xmlns:{p}");
            if root.attr(&key).is_none() {
                root.set_attr(&key, ns);
            }
        }
        let mut out = String::with_capacity(body.len() + 4096);
        if let Some(d) = &self.doc.decl {
            out.push_str(d);
            out.push_str("\r\n");
        }
        write_root_with_body(&root, &body, &mut out);

        let mut changed: HashMap<String, Vec<u8>> = HashMap::new();
        let mut added: Vec<(String, Vec<u8>)> = Vec::new();
        changed.insert(self.part.clone(), out.into_bytes());

        // styles the toolbar used that the file did not have yet
        let missing: Vec<&str> = BUILTIN_STYLES
            .iter()
            .map(|(id, _)| *id)
            .filter(|id| used_styles.contains(*id) && !self.has_style(id))
            .collect();
        if !missing.is_empty() {
            let mut st = match &self.styles {
                Some(s) => s.clone(),
                None => xml::parse(BLANK_STYLES.as_bytes())?,
            };
            for id in &missing {
                st.root
                    .children
                    .push(Node::El(xml::parse_fragment(builtin_style_xml(id))?));
            }
            let bytes = st.to_bytes();
            if self.styles.is_some() {
                changed.insert(self.styles_part.clone(), bytes);
            } else {
                self.rels.add("styles", "styles.xml", false);
                added.push((format!("{}styles.xml", self.dir), bytes));
                self.add_override(&mut changed, "/word/styles.xml", CT_STYLES)?;
            }
        }

        // list definitions the toolbar used that the file did not have yet
        let restarts: Vec<(String, bool)> = self
            .lists
            .restarts
            .iter()
            .filter(|(id, _)| used_nums.contains(id))
            .cloned()
            .collect();
        let need_b = self.lists.make_bullet
            && (used_nums.contains(&self.lists.bullet) || restarts.iter().any(|(_, b)| *b));
        let need_d = self.lists.make_decimal
            && (used_nums.contains(&self.lists.decimal) || restarts.iter().any(|(_, b)| !*b));
        if need_b || need_d || !restarts.is_empty() {
            let mut nd = match &self.numbering {
                Some(n) => n.clone(),
                None => xml::parse(BLANK_NUMBERING.as_bytes())?,
            };
            // abstractNum elements must come before num elements
            let mut abs_at = nd
                .root
                .children
                .iter()
                .position(|n| matches!(n, Node::El(e) if e.name == "w:num"))
                .unwrap_or(nd.root.children.len());
            let mut next_abs = self.lists.next_abstract;
            let mut abs_b = self.abstract_of(&self.lists.bullet);
            let mut abs_d = self.abstract_of(&self.lists.decimal);
            for (need, bullet, num) in [
                (need_b, true, self.lists.bullet.clone()),
                (need_d, false, self.lists.decimal.clone()),
            ] {
                if !need {
                    continue;
                }
                let abs = xml::parse_fragment(&abstract_num_xml(next_abs, bullet))?;
                nd.root.children.insert(abs_at, Node::El(abs));
                abs_at += 1;
                let n = xml::parse_fragment(&format!(
                    "<w:num w:numId=\"{num}\"><w:abstractNumId w:val=\"{next_abs}\"/></w:num>"
                ))?;
                nd.root.children.push(Node::El(n));
                if bullet {
                    abs_b = Some(next_abs.to_string());
                } else {
                    abs_d = Some(next_abs.to_string());
                }
                next_abs += 1;
            }
            // lists that start again at 1 share the look of the document's own list
            for (num, bullet) in &restarts {
                let Some(abs) = (if *bullet { &abs_b } else { &abs_d }) else {
                    continue;
                };
                let n = xml::parse_fragment(&format!(
                    "<w:num w:numId=\"{num}\"><w:abstractNumId w:val=\"{abs}\"/><w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"1\"/></w:lvlOverride></w:num>"
                ))?;
                nd.root.children.push(Node::El(n));
            }
            let bytes = nd.to_bytes();
            if self.numbering.is_some() {
                changed.insert(self.numbering_part.clone(), bytes);
            } else {
                self.rels.add("numbering", "numbering.xml", false);
                added.push((format!("{}numbering.xml", self.dir), bytes));
                self.add_override(&mut changed, "/word/numbering.xml", CT_NUMBERING)?;
            }
        }

        // new pictures that are still in the document (one deleted again is left out)
        let used: Vec<&NewMedia> = self
            .media
            .iter()
            .filter(|m| used_media.contains(&m.rid))
            .collect();
        let exts: BTreeSet<String> = used.iter().map(|m| m.ext.clone()).collect();
        for ext in exts {
            self.add_default(&mut changed, &ext, mime_of(&ext))?;
        }
        for m in &used {
            if !self.pkg.names.contains(&m.part) {
                added.push((m.part.clone(), m.data.clone()));
            }
        }
        // and no relationship may point at a picture that is not in the file
        let dropped: BTreeSet<&str> = self
            .media
            .iter()
            .filter(|m| !used_media.contains(&m.rid))
            .map(|m| m.rid.as_str())
            .collect();

        if self.rels.changed {
            let rp = rels_path(&self.part);
            let bytes = self.rels.to_bytes_without(&dropped);
            if self.pkg.names.contains(&rp) {
                changed.insert(rp, bytes);
            } else {
                added.push((rp, bytes));
            }
        }
        self.pkg.to_bytes_with(&changed, &added)
    }

    fn has_style(&self, id: &str) -> bool {
        let name = BUILTIN_STYLES
            .iter()
            .find(|(i, _)| *i == id)
            .map(|(_, n)| *n)
            .unwrap_or(id);
        self.styles.as_ref().is_some_and(|s| {
            s.root.elements().any(|e| {
                e.name == "w:style"
                    && (e.attr("w:styleId") == Some(id)
                        || val(e.child("w:name")).is_some_and(|n| n.eq_ignore_ascii_case(name)))
            })
        })
    }

    fn content_types(&self, changed: &HashMap<String, Vec<u8>>) -> Result<xml::Doc> {
        let bytes = match changed.get("[Content_Types].xml") {
            Some(b) => b.clone(),
            None => self.pkg.read("[Content_Types].xml")?,
        };
        xml::parse(&bytes)
    }

    fn add_override(
        &self,
        changed: &mut HashMap<String, Vec<u8>>,
        part: &str,
        ct: &str,
    ) -> Result<()> {
        let mut d = self.content_types(changed)?;
        if !d.root.elements().any(|e| e.attr("PartName") == Some(part)) {
            d.root.children.push(Node::El(
                El::new("Override")
                    .with_attr("PartName", part)
                    .with_attr("ContentType", ct),
            ));
            changed.insert("[Content_Types].xml".into(), d.to_bytes());
        }
        Ok(())
    }

    fn add_default(
        &self,
        changed: &mut HashMap<String, Vec<u8>>,
        ext: &str,
        ct: &str,
    ) -> Result<()> {
        let mut d = self.content_types(changed)?;
        let has = d.root.elements().any(|e| {
            e.name == "Default"
                && e.attr("Extension")
                    .is_some_and(|x| x.eq_ignore_ascii_case(ext))
        });
        if !has {
            d.root.children.insert(
                0,
                Node::El(
                    El::new("Default")
                        .with_attr("Extension", ext)
                        .with_attr("ContentType", ct),
                ),
            );
            changed.insert("[Content_Types].xml".into(), d.to_bytes());
        }
        Ok(())
    }
}

fn write_root_with_body(root: &El, body: &str, out: &mut String) {
    out.push('<');
    out.push_str(&root.name);
    for (k, v) in &root.attrs {
        out.push(' ');
        out.push_str(k);
        out.push_str("=\"");
        esc_attr(v, out);
        out.push('"');
    }
    out.push('>');
    let mut wrote_body = false;
    for n in &root.children {
        match n {
            Node::El(e) if e.name == "w:body" => {
                wrote_body = true;
                out.push_str("<w:body>");
                out.push_str(body);
                if let Some(Node::El(s)) = e
                    .children
                    .iter()
                    .rev()
                    .find(|n| matches!(n, Node::El(_)))
                    .filter(|n| matches!(n, Node::El(s) if s.name == "w:sectPr"))
                {
                    s.write(out);
                }
                out.push_str("</w:body>");
            }
            Node::El(e) => e.write(out),
            Node::Text(t) => esc_text(t, out),
        }
    }
    if !wrote_body {
        out.push_str("<w:body>");
        out.push_str(body);
        out.push_str("</w:body>");
    }
    out.push_str("</");
    out.push_str(&root.name);
    out.push('>');
}

// ---------------------------------------------------------------- model pieces

fn para_attrs(ppr: Option<&El>) -> Value {
    let g = |n: &str| ppr.and_then(|p| p.child(n));
    let num = g("w:numPr").and_then(|n| {
        let id = val(n.child("w:numId"))?;
        let lvl: i64 = val(n.child("w:ilvl"))
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        Some(json!({"id": id, "lvl": lvl}))
    });
    json!({
        "ppr": ppr.map(|p| p.to_xml()).unwrap_or_default(),
        "style": val(g("w:pStyle")),
        "align": val(g("w:jc")),
        "num": num,
        "ind": g("w:ind").map(attrs_map),
        "spacing": g("w:spacing").map(attrs_map),
    })
}

fn raw_block(el: &El) -> Value {
    json!({"type": "raw_block", "attrs": {
        "xml": el.to_xml(), "label": short(&el.visible_text()), "kind": raw_kind(&el.name),
    }})
}

fn raw_inline(el: &El) -> Value {
    json!({"type": "raw", "attrs": {
        "xml": el.to_xml(), "label": short(&el.visible_text()), "kind": raw_kind(&el.name),
    }})
}

fn raw_kind(name: &str) -> &'static str {
    match name {
        "w:bookmarkStart"
        | "w:bookmarkEnd"
        | "w:commentRangeStart"
        | "w:commentRangeEnd"
        | "w:permStart"
        | "w:permEnd" => "marker",
        "w:ins" | "w:del" | "w:moveFrom" | "w:moveTo" => "change",
        "w:fldSimple" => "field",
        "m:oMath" | "m:oMathPara" => "math",
        "w:sdt" => "control",
        "w:tbl" => "table",
        _ => "other",
    }
}

fn link_mark(h: &El, rels: &Rels) -> Value {
    let rid = h.attr("r:id").unwrap_or_default();
    let href = rels.get(rid).map(|r| r.target.clone()).unwrap_or_default();
    json!({"type": "link", "attrs": {
        "href": href, "rid": rid, "anchor": h.attr("w:anchor"), "map": attrs_map(h),
    }})
}

/// A picture in a `w:drawing`: (relationship id, width, height in EMU, alt text).
fn picture(d: &El) -> Option<(String, i64, i64, String)> {
    let holder = d.child("wp:inline").or_else(|| d.child("wp:anchor"))?;
    let gd = holder.child("a:graphic")?.child("a:graphicData")?;
    let pic = gd.child("pic:pic")?;
    let rid = pic.find("a:blip")?.attr("r:embed")?.to_string();
    let ext = holder.child("wp:extent")?;
    let n = |k: &str| ext.attr(k).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
    let alt = holder
        .child("wp:docPr")
        .and_then(|p| p.attr("descr").or_else(|| p.attr("name")))
        .unwrap_or_default()
        .to_string();
    Some((rid, n("cx"), n("cy"), alt))
}

/// Run formatting as editor marks. Anything not modelled goes into an `rprx` mark.
fn rpr_marks(rpr: Option<&El>) -> Vec<Value> {
    let mut marks = Vec::new();
    let mut extra = String::new();
    let Some(rpr) = rpr else { return marks };
    for c in rpr.elements() {
        match c.name.as_str() {
            "w:b" => marks.push(json!({"type": "bold", "attrs": {"on": on(c)}})),
            "w:i" => marks.push(json!({"type": "italic", "attrs": {"on": on(c)}})),
            "w:strike" => marks.push(json!({"type": "strike", "attrs": {"on": on(c)}})),
            "w:u" => marks.push(
                json!({"type": "underline", "attrs": {"val": c.attr("w:val").unwrap_or("single")}}),
            ),
            "w:color" => marks.push(json!({"type": "color", "attrs": {"map": attrs_map(c)}})),
            "w:highlight" => marks.push(
                json!({"type": "highlight", "attrs": {"val": c.attr("w:val").unwrap_or("none")}}),
            ),
            "w:sz" => {
                let half: f64 = c.attr("w:val").and_then(|v| v.parse().ok()).unwrap_or(22.0);
                marks.push(json!({"type": "size", "attrs": {"pt": half / 2.0}}));
            }
            "w:rFonts" => marks.push(json!({"type": "font", "attrs": {"map": attrs_map(c)}})),
            "w:vertAlign" => match c.attr("w:val") {
                Some("superscript") => marks.push(json!({"type": "sup"})),
                Some("subscript") => marks.push(json!({"type": "sub"})),
                _ => c.write(&mut extra),
            },
            _ => c.write(&mut extra),
        }
    }
    if !extra.is_empty() {
        marks.push(json!({"type": "rprx", "attrs": {"xml": extra}}));
    }
    marks
}

fn page_of(sect: Option<&El>) -> Value {
    let n = |e: Option<&El>, k: &str, d: i64| {
        e.and_then(|e| e.attr(k))
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(d)
    };
    let sz = sect.and_then(|s| s.child("w:pgSz"));
    let mar = sect.and_then(|s| s.child("w:pgMar"));
    json!({
        "w": n(sz, "w:w", 11906), "h": n(sz, "w:h", 16838),
        "top": n(mar, "w:top", 1440), "bottom": n(mar, "w:bottom", 1440),
        "left": n(mar, "w:left", 1440), "right": n(mar, "w:right", 1440),
    })
}

fn level_json(l: &El) -> Value {
    let ind = l.child("w:pPr").and_then(|p| p.child("w:ind"));
    let n = |k: &str| {
        ind.and_then(|i| i.attr(k))
            .and_then(|v| v.parse::<i64>().ok())
    };
    let mut text = val(l.child("w:lvlText")).unwrap_or_default();
    // Symbol-font bullets live in the private use area; show a normal bullet instead.
    if text.chars().any(|c| ('\u{F000}'..='\u{F0FF}').contains(&c)) {
        text = "•".to_string();
    }
    json!({
        "fmt": val(l.child("w:numFmt")).unwrap_or_else(|| "decimal".into()),
        "text": text,
        "start": val(l.child("w:start")).and_then(|v| v.parse::<i64>().ok()).unwrap_or(1),
        "left": n("w:left").or_else(|| n("w:start")).unwrap_or(0),
        "hanging": n("w:hanging").unwrap_or(0),
    })
}

fn default_levels(bullet: bool) -> Vec<Value> {
    (0..9)
        .map(|i| {
            let (fmt, text) = if bullet {
                ("bullet", ["•", "◦", "▪"][i % 3].to_string())
            } else {
                (["decimal", "lowerLetter", "lowerRoman"][i % 3], format!("%{}.", i + 1))
            };
            json!({"fmt": fmt, "text": text, "start": 1, "left": 420 * (i as i64 + 1), "hanging": 420})
        })
        .collect()
}

fn abstract_num_xml(id: i64, bullet: bool) -> String {
    let mut s = format!(
        "<w:abstractNum w:abstractNumId=\"{id}\"><w:multiLevelType w:val=\"hybridMultilevel\"/>"
    );
    for l in default_levels(bullet).iter().enumerate() {
        let (i, l) = l;
        let fmt = l["fmt"].as_str().unwrap_or("decimal");
        let mut text = String::new();
        esc_attr(l["text"].as_str().unwrap_or(""), &mut text);
        let left = l["left"].as_i64().unwrap_or(420);
        let font = if bullet {
            "<w:rPr><w:rFonts w:ascii=\"Arial\" w:hAnsi=\"Arial\" w:hint=\"default\"/></w:rPr>"
        } else {
            ""
        };
        s.push_str(&format!(
            "<w:lvl w:ilvl=\"{i}\"><w:start w:val=\"1\"/><w:numFmt w:val=\"{fmt}\"/><w:lvlText w:val=\"{text}\"/><w:lvlJc w:val=\"left\"/><w:pPr><w:ind w:left=\"{left}\" w:hanging=\"420\"/></w:pPr>{font}</w:lvl>"
        ));
    }
    s.push_str("</w:abstractNum>");
    s
}

fn theme_fonts(root: &El) -> ThemeFonts {
    let mut t = ThemeFonts::default();
    let Some(fs) = root.find("a:fontScheme") else {
        return t;
    };
    let pick = |f: Option<&El>| -> (String, String) {
        let Some(f) = f else {
            return Default::default();
        };
        let latin = f
            .child("a:latin")
            .and_then(|l| l.attr("typeface"))
            .unwrap_or_default()
            .to_string();
        let mut ea = f
            .child("a:ea")
            .and_then(|l| l.attr("typeface"))
            .unwrap_or_default()
            .to_string();
        if ea.is_empty() {
            ea = f
                .elements()
                .find(|e| e.name == "a:font" && e.attr("script") == Some("Hans"))
                .and_then(|e| e.attr("typeface"))
                .unwrap_or_default()
                .to_string();
        }
        (latin, ea)
    };
    (t.major_latin, t.major_ea) = pick(fs.child("a:majorFont"));
    (t.minor_latin, t.minor_ea) = pick(fs.child("a:minorFont"));
    t
}

pub(crate) fn mime_of(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "emf" => "image/x-emf",
        "wmf" => "image/x-wmf",
        "tif" | "tiff" => "image/tiff",
        _ => "application/octet-stream",
    }
}

#[derive(Debug, Clone, Default)]
struct StyleProps {
    size: Option<i64>,
    bold: Option<bool>,
    italic: Option<bool>,
    caps: Option<bool>,
    color: Option<String>,
    ascii: Option<String>,
    ea: Option<String>,
    align: Option<String>,
    before: Option<i64>,
    after: Option<i64>,
    line: Option<(i64, String)>,
    left: Option<i64>,
    first: Option<i64>,
    num: Option<(String, i64)>,
    /// no space between paragraphs of this same style
    contextual: Option<bool>,
}

impl StyleProps {
    fn to_json(&self) -> Value {
        json!({
            "pt": self.size.map(|s| s as f64 / 2.0),
            "bold": self.bold, "italic": self.italic, "caps": self.caps, "color": self.color,
            "ascii": self.ascii, "ea": self.ea, "align": self.align,
            "before": self.before, "after": self.after,
            "line": self.line.as_ref().map(|(v, r)| json!({"v": v, "rule": r})),
            "left": self.left, "first": self.first,
            "num": self.num.as_ref().map(|(id, lvl)| json!({"id": id, "lvl": lvl})),
            "contextual": self.contextual,
        })
    }
}

const BUILTIN_STYLES: [(&str, &str); 5] = [
    ("Title", "Title"),
    ("Heading1", "heading 1"),
    ("Heading2", "heading 2"),
    ("Heading3", "heading 3"),
    ("ListParagraph", "List Paragraph"),
];

fn builtin_props(id: &str) -> Value {
    match id {
        "Title" => json!({"pt": 26, "bold": false, "before": 0, "after": 120}),
        "Heading1" => {
            json!({"pt": 16, "bold": true, "before": 240, "after": 120, "color": "2F5496"})
        }
        "Heading2" => {
            json!({"pt": 13, "bold": true, "before": 200, "after": 80, "color": "2F5496"})
        }
        "Heading3" => {
            json!({"pt": 12, "bold": true, "before": 160, "after": 60, "color": "1F3763"})
        }
        _ => json!({"left": 720}),
    }
}

fn builtin_style_xml(id: &str) -> &'static str {
    match id {
        "Title" => {
            r#"<w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:spacing w:after="120"/><w:contextualSpacing/></w:pPr><w:rPr><w:kern w:val="28"/><w:sz w:val="52"/><w:szCs w:val="52"/></w:rPr></w:style>"#
        }
        "Heading1" => {
            r#"<w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="240" w:after="120"/><w:outlineLvl w:val="0"/></w:pPr><w:rPr><w:b/><w:bCs/><w:color w:val="2F5496"/><w:sz w:val="32"/><w:szCs w:val="32"/></w:rPr></w:style>"#
        }
        "Heading2" => {
            r#"<w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="200" w:after="80"/><w:outlineLvl w:val="1"/></w:pPr><w:rPr><w:b/><w:bCs/><w:color w:val="2F5496"/><w:sz w:val="26"/><w:szCs w:val="26"/></w:rPr></w:style>"#
        }
        "Heading3" => {
            r#"<w:style w:type="paragraph" w:styleId="Heading3"><w:name w:val="heading 3"/><w:basedOn w:val="Normal"/><w:next w:val="Normal"/><w:qFormat/><w:pPr><w:keepNext/><w:keepLines/><w:spacing w:before="160" w:after="60"/><w:outlineLvl w:val="2"/></w:pPr><w:rPr><w:b/><w:bCs/><w:color w:val="1F3763"/><w:sz w:val="24"/><w:szCs w:val="24"/></w:rPr></w:style>"#
        }
        _ => {
            r#"<w:style w:type="paragraph" w:styleId="ListParagraph"><w:name w:val="List Paragraph"/><w:basedOn w:val="Normal"/><w:qFormat/><w:pPr><w:ind w:left="720"/><w:contextualSpacing/></w:pPr></w:style>"#
        }
    }
}

// ---------------------------------------------------------------- writer

struct Writer<'a> {
    rels: &'a mut Rels,
    used_styles: &'a mut BTreeSet<String>,
    used_nums: &'a mut BTreeSet<String>,
    used_media: &'a mut BTreeSet<String>,
    pic_id: i64,
}

/// Schema order of run properties (Word is strict about it).
const RPR_ORDER: &[&str] = &[
    "w:rStyle",
    "w:rFonts",
    "w:b",
    "w:bCs",
    "w:i",
    "w:iCs",
    "w:caps",
    "w:smallCaps",
    "w:strike",
    "w:dstrike",
    "w:outline",
    "w:shadow",
    "w:emboss",
    "w:imprint",
    "w:noProof",
    "w:snapToGrid",
    "w:vanish",
    "w:webHidden",
    "w:color",
    "w:spacing",
    "w:w",
    "w:kern",
    "w:position",
    "w:sz",
    "w:szCs",
    "w:highlight",
    "w:u",
    "w:effect",
    "w:bdr",
    "w:shd",
    "w:fitText",
    "w:vertAlign",
    "w:rtl",
    "w:cs",
    "w:em",
    "w:lang",
    "w:eastAsianLayout",
    "w:specVanish",
    "w:oMath",
];

/// Schema order of paragraph properties.
const PPR_ORDER: &[&str] = &[
    "w:pStyle",
    "w:keepNext",
    "w:keepLines",
    "w:pageBreakBefore",
    "w:framePr",
    "w:widowControl",
    "w:numPr",
    "w:suppressLineNumbers",
    "w:pBdr",
    "w:shd",
    "w:tabs",
    "w:suppressAutoHyphens",
    "w:kinsoku",
    "w:wordWrap",
    "w:overflowPunct",
    "w:topLinePunct",
    "w:autoSpaceDE",
    "w:autoSpaceDN",
    "w:bidi",
    "w:adjustRightInd",
    "w:snapToGrid",
    "w:spacing",
    "w:ind",
    "w:contextualSpacing",
    "w:mirrorIndents",
    "w:suppressOverlap",
    "w:jc",
    "w:textDirection",
    "w:textAlignment",
    "w:textboxTightWrap",
    "w:outlineLvl",
    "w:divId",
    "w:cnfStyle",
    "w:rPr",
    "w:sectPr",
    "w:pPrChange",
];

fn order_of(list: &[&str], name: &str) -> usize {
    list.iter().position(|n| *n == name).unwrap_or(list.len())
}

fn sort_children(el: &mut El, order: &[&str]) {
    let mut kids: Vec<El> = el
        .children
        .drain(..)
        .filter_map(|n| match n {
            Node::El(e) => Some(e),
            _ => None,
        })
        .collect();
    kids.sort_by_key(|e| order_of(order, &e.name));
    el.children = kids.into_iter().map(Node::El).collect();
}

fn mark<'v>(marks: &'v [Value], ty: &str) -> Option<&'v Value> {
    marks.iter().find(|m| m["type"] == ty)
}

impl Writer<'_> {
    fn block(&mut self, b: &Value, out: &mut String) -> Result<()> {
        match b["type"].as_str().unwrap_or("") {
            "paragraph" => self.paragraph(b, out),
            "table" => self.table(b, out),
            "raw_block" => {
                out.push_str(b["attrs"]["xml"].as_str().unwrap_or(""));
                Ok(())
            }
            other => bail!("unknown block {other}"),
        }
    }

    fn ppr(&mut self, a: &Value) -> Result<String> {
        let mut el = match a["ppr"].as_str().filter(|s| !s.is_empty()) {
            Some(x) => xml::parse_fragment(x)?,
            None => El::new("w:pPr"),
        };
        el.remove_children("w:pStyle");
        if let Some(s) = a["style"].as_str().filter(|s| !s.is_empty()) {
            self.used_styles.insert(s.to_string());
            el.children
                .push(Node::El(El::new("w:pStyle").with_attr("w:val", s)));
        }
        el.remove_children("w:jc");
        if let Some(s) = a["align"].as_str().filter(|s| !s.is_empty()) {
            el.children
                .push(Node::El(El::new("w:jc").with_attr("w:val", s)));
        }
        el.remove_children("w:numPr");
        if let Some(n) = a["num"].as_object() {
            let id = n
                .get("id")
                .and_then(|v| v.as_str())
                .unwrap_or("0")
                .to_string();
            let lvl = n.get("lvl").and_then(|v| v.as_i64()).unwrap_or(0);
            self.used_nums.insert(id.clone());
            el.children.push(Node::El(
                El::new("w:numPr")
                    .with_child(El::new("w:ilvl").with_attr("w:val", &lvl.to_string()))
                    .with_child(El::new("w:numId").with_attr("w:val", &id)),
            ));
        }
        for (key, name) in [("ind", "w:ind"), ("spacing", "w:spacing")] {
            el.remove_children(name);
            let attrs = map_attrs(&a[key]);
            if !attrs.is_empty() {
                let mut e = El::new(name);
                e.attrs = attrs;
                el.children.push(Node::El(e));
            }
        }
        sort_children(&mut el, PPR_ORDER);
        Ok(if el.children.is_empty() {
            String::new()
        } else {
            el.to_xml()
        })
    }

    fn paragraph(&mut self, p: &Value, out: &mut String) -> Result<()> {
        out.push_str("<w:p>");
        let ppr = self.ppr(&p["attrs"])?;
        out.push_str(&ppr);
        let content = p["content"].as_array().cloned().unwrap_or_default();
        self.inline(&content, out)?;
        out.push_str("</w:p>");
        Ok(())
    }

    fn inline(&mut self, items: &[Value], out: &mut String) -> Result<()> {
        let link_of = |v: &Value| -> Option<Value> {
            v["marks"].as_array().and_then(|m| mark(m, "link").cloned())
        };
        let mut i = 0;
        while i < items.len() {
            let link = link_of(&items[i]);
            let mut j = i + 1;
            while j < items.len() && link_of(&items[j]) == link {
                j += 1;
            }
            match link {
                Some(l) => {
                    let mut el = El::new("w:hyperlink");
                    el.attrs = map_attrs(&l["attrs"]["map"]);
                    let href = l["attrs"]["href"].as_str().unwrap_or("");
                    let anchor = l["attrs"]["anchor"].as_str().unwrap_or("");
                    let old = l["attrs"]["rid"].as_str().unwrap_or("");
                    el.remove_attr("r:id");
                    el.remove_attr("w:anchor");
                    if !anchor.is_empty() {
                        el.set_attr("w:anchor", anchor);
                    } else if !href.is_empty() {
                        let rid = match self.rels.get(old) {
                            Some(r) if r.target == href => old.to_string(),
                            _ => self.rels.add("hyperlink", href, true),
                        };
                        el.set_attr("r:id", &rid);
                    }
                    if el.attr("w:history").is_none() {
                        el.set_attr("w:history", "1");
                    }
                    let mut tag = el.to_xml();
                    tag.truncate(tag.len() - 2); // "<w:hyperlink .../>" -> open tag
                    out.push_str(&tag);
                    out.push('>');
                    self.runs(&items[i..j], out)?;
                    out.push_str("</w:hyperlink>");
                }
                None => self.runs(&items[i..j], out)?,
            }
            i = j;
        }
        Ok(())
    }

    fn rpr(&self, marks: &[Value]) -> Result<String> {
        let mut kids: Vec<El> = Vec::new();
        if let Some(x) = mark(marks, "rprx").and_then(|m| m["attrs"]["xml"].as_str()) {
            let wrapped = format!("<w:rPr>{x}</w:rPr>");
            kids.extend(xml::parse_fragment(&wrapped)?.elements().cloned());
        }
        let toggle = |name: &str, m: &Value| -> El {
            let mut e = El::new(name);
            if m["attrs"]["on"] == false {
                e.set_attr("w:val", "0");
            }
            e
        };
        for m in marks {
            let a = &m["attrs"];
            let el = match m["type"].as_str().unwrap_or("") {
                "bold" => toggle("w:b", m),
                "italic" => toggle("w:i", m),
                "strike" => toggle("w:strike", m),
                "underline" => {
                    El::new("w:u").with_attr("w:val", a["val"].as_str().unwrap_or("single"))
                }
                "highlight" => {
                    El::new("w:highlight").with_attr("w:val", a["val"].as_str().unwrap_or("yellow"))
                }
                "color" => {
                    let mut e = El::new("w:color");
                    e.attrs = map_attrs(&a["map"]);
                    e
                }
                "font" => {
                    let mut e = El::new("w:rFonts");
                    e.attrs = map_attrs(&a["map"]);
                    e
                }
                "size" => {
                    let half = (a["pt"].as_f64().unwrap_or(11.0) * 2.0).round() as i64;
                    kids.retain(|k| k.name != "w:szCs");
                    kids.push(El::new("w:szCs").with_attr("w:val", &half.to_string()));
                    El::new("w:sz").with_attr("w:val", &half.to_string())
                }
                "sup" => El::new("w:vertAlign").with_attr("w:val", "superscript"),
                "sub" => El::new("w:vertAlign").with_attr("w:val", "subscript"),
                _ => continue,
            };
            kids.retain(|k| k.name != el.name);
            kids.push(el);
        }
        if kids.is_empty() {
            return Ok(String::new());
        }
        let mut el = El::new("w:rPr");
        el.children = kids.into_iter().map(Node::El).collect();
        sort_children(&mut el, RPR_ORDER);
        Ok(el.to_xml())
    }

    fn runs(&mut self, items: &[Value], out: &mut String) -> Result<()> {
        let marks_of = |v: &Value| -> Vec<Value> {
            v["marks"]
                .as_array()
                .map(|m| m.iter().filter(|m| m["type"] != "link").cloned().collect())
                .unwrap_or_default()
        };
        let mut k = 0;
        while k < items.len() {
            let it = &items[k];
            match it["type"].as_str().unwrap_or("") {
                "raw" => {
                    out.push_str(it["attrs"]["xml"].as_str().unwrap_or(""));
                    k += 1;
                }
                "image" => {
                    let rpr = self.rpr(&marks_of(it))?;
                    out.push_str("<w:r>");
                    out.push_str(&rpr);
                    out.push_str(&self.drawing(&it["attrs"])?);
                    out.push_str("</w:r>");
                    k += 1;
                }
                "page_break" => {
                    out.push_str("<w:r><w:br w:type=\"page\"/></w:r>");
                    k += 1;
                }
                _ => {
                    let marks = marks_of(it);
                    let mut j = k;
                    let mut body = String::new();
                    while j < items.len() {
                        let t = items[j]["type"].as_str().unwrap_or("");
                        if !matches!(t, "text" | "tab" | "hard_break")
                            || marks_of(&items[j]) != marks
                        {
                            break;
                        }
                        match t {
                            "text" => {
                                // tabs and new lines pasted as text become real tabs and breaks
                                let text = items[j]["text"].as_str().unwrap_or("");
                                for (n, piece) in text.split('\t').enumerate() {
                                    if n > 0 {
                                        body.push_str("<w:tab/>");
                                    }
                                    for (m, line) in piece.split('\n').enumerate() {
                                        if m > 0 {
                                            body.push_str("<w:br/>");
                                        }
                                        if !line.is_empty() {
                                            body.push_str("<w:t xml:space=\"preserve\">");
                                            esc_text(line, &mut body);
                                            body.push_str("</w:t>");
                                        }
                                    }
                                }
                            }
                            "tab" => body.push_str("<w:tab/>"),
                            _ => body.push_str("<w:br/>"),
                        }
                        j += 1;
                    }
                    if j == k {
                        // an unknown inline node: skip it rather than loop forever
                        j = k + 1;
                    }
                    if !body.is_empty() {
                        out.push_str("<w:r>");
                        out.push_str(&self.rpr(&marks)?);
                        out.push_str(&body);
                        out.push_str("</w:r>");
                    }
                    k = j;
                }
            }
        }
        Ok(())
    }

    fn drawing(&mut self, a: &Value) -> Result<String> {
        let cx = a["cx"].as_i64().unwrap_or(914400);
        let cy = a["cy"].as_i64().unwrap_or(914400);
        let rid = a["rid"].as_str().unwrap_or("");
        if !rid.is_empty() {
            self.used_media.insert(rid.to_string());
        }
        self.pic_id += 1;
        let id = self.pic_id;
        if let Some(x) = a["xml"].as_str().filter(|s| !s.is_empty()) {
            // keep the original drawing; only update its size if it was resized,
            // and give it its own id (a picture pasted twice must not share one)
            let mut d = xml::parse_fragment(x)?;
            for holder in ["wp:inline", "wp:anchor"] {
                if let Some(h) = d.child_mut(holder) {
                    if let Some(e) = h.child_mut("wp:extent") {
                        e.set_attr("cx", &cx.to_string());
                        e.set_attr("cy", &cy.to_string());
                    }
                    if let Some(e) = h.child_mut("wp:docPr") {
                        e.set_attr("id", &id.to_string());
                    }
                }
            }
            set_xfrm_ext(&mut d, cx, cy);
            return Ok(d.to_xml());
        }
        let mut alt = String::new();
        esc_attr(a["alt"].as_str().unwrap_or("Picture"), &mut alt);
        Ok(format!(
            "<w:drawing><wp:inline distT=\"0\" distB=\"0\" distL=\"0\" distR=\"0\"><wp:extent cx=\"{cx}\" cy=\"{cy}\"/><wp:docPr id=\"{id}\" name=\"Picture {id}\" descr=\"{alt}\"/><wp:cNvGraphicFramePr><a:graphicFrameLocks noChangeAspect=\"1\"/></wp:cNvGraphicFramePr><a:graphic><a:graphicData uri=\"{PIC_NS}\"><pic:pic><pic:nvPicPr><pic:cNvPr id=\"{id}\" name=\"Picture {id}\"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip r:embed=\"{rid}\"/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{cx}\" cy=\"{cy}\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing>"
        ))
    }

    fn table(&mut self, t: &Value, out: &mut String) -> Result<()> {
        let a = &t["attrs"];
        let rows = t["content"].as_array().cloned().unwrap_or_default();
        let cols = rows
            .first()
            .and_then(|r| r["content"].as_array())
            .map(|cells| {
                cells
                    .iter()
                    .map(|c| c["attrs"]["colspan"].as_i64().unwrap_or(1))
                    .sum::<i64>()
            })
            .unwrap_or(1)
            .max(1);
        out.push_str("<w:tbl>");
        match a["tblpr"].as_str().filter(|s| !s.is_empty()) {
            Some(x) => out.push_str(x),
            None => out.push_str("<w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/><w:tblBorders><w:top w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/><w:left w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/><w:bottom w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/><w:right w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/><w:insideH w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/><w:insideV w:val=\"single\" w:sz=\"4\" w:space=\"0\" w:color=\"auto\"/></w:tblBorders><w:tblLook w:val=\"04A0\" w:firstRow=\"1\" w:lastRow=\"0\" w:firstColumn=\"1\" w:lastColumn=\"0\" w:noHBand=\"0\" w:noVBand=\"1\"/></w:tblPr>"),
        }
        let mut grid: Vec<i64> = a["grid"]
            .as_array()
            .map(|g| g.iter().filter_map(|v| v.as_i64()).collect())
            .unwrap_or_default();
        if grid.len() as i64 != cols {
            let total: i64 = if grid.is_empty() {
                9000
            } else {
                grid.iter().sum::<i64>().max(1000)
            };
            grid = vec![total / cols; cols as usize];
        }
        out.push_str("<w:tblGrid>");
        for g in &grid {
            out.push_str(&format!("<w:gridCol w:w=\"{g}\"/>"));
        }
        out.push_str("</w:tblGrid>");
        for r in &rows {
            out.push_str("<w:tr>");
            out.push_str(r["attrs"]["trpr"].as_str().unwrap_or(""));
            let mut col = 0usize;
            for c in r["content"].as_array().cloned().unwrap_or_default() {
                let ca = &c["attrs"];
                let span = ca["colspan"].as_i64().unwrap_or(1).max(1);
                let width: i64 = grid.iter().skip(col).take(span as usize).sum();
                col += span as usize;
                let mut tcpr = match ca["tcpr"].as_str().filter(|s| !s.is_empty()) {
                    Some(x) => xml::parse_fragment(x)?,
                    None => El::new("w:tcPr"),
                };
                if tcpr.child("w:tcW").is_none() {
                    tcpr.children.insert(
                        0,
                        Node::El(
                            El::new("w:tcW")
                                .with_attr("w:w", &width.to_string())
                                .with_attr("w:type", "dxa"),
                        ),
                    );
                }
                tcpr.remove_children("w:gridSpan");
                if span > 1 {
                    let pos = tcpr
                        .children
                        .iter()
                        .position(|n| matches!(n, Node::El(e) if e.name == "w:tcW"))
                        .map(|p| p + 1)
                        .unwrap_or(0);
                    tcpr.children.insert(
                        pos,
                        Node::El(El::new("w:gridSpan").with_attr("w:val", &span.to_string())),
                    );
                }
                out.push_str("<w:tc>");
                out.push_str(&tcpr.to_xml());
                let blocks = c["content"].as_array().cloned().unwrap_or_default();
                for b in &blocks {
                    self.block(b, out)?;
                }
                if blocks
                    .last()
                    .map(|b| b["type"] != "paragraph")
                    .unwrap_or(true)
                {
                    out.push_str("<w:p/>");
                }
                out.push_str("</w:tc>");
            }
            out.push_str("</w:tr>");
        }
        out.push_str("</w:tbl>");
        Ok(())
    }
}

fn set_xfrm_ext(el: &mut El, cx: i64, cy: i64) {
    for n in el.children.iter_mut() {
        if let Node::El(e) = n {
            if e.name == "pic:spPr" {
                if let Some(x) = e.child_mut("a:xfrm")
                    && let Some(ext) = x.child_mut("a:ext")
                {
                    ext.set_attr("cx", &cx.to_string());
                    ext.set_attr("cy", &cy.to_string());
                }
            } else {
                set_xfrm_ext(e, cx, cy);
            }
        }
    }
}

// ---------------------------------------------------------------- a blank document

const BLANK_STYLES: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:docDefaults><w:rPrDefault><w:rPr><w:rFonts w:ascii="Calibri" w:hAnsi="Calibri" w:eastAsia="Microsoft YaHei" w:cs="Calibri"/><w:sz w:val="22"/><w:szCs w:val="22"/><w:lang w:val="en-US" w:eastAsia="zh-CN" w:bidi="ar-SA"/></w:rPr></w:rPrDefault><w:pPrDefault><w:pPr><w:spacing w:after="160" w:line="259" w:lineRule="auto"/></w:pPr></w:pPrDefault></w:docDefaults><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/><w:qFormat/></w:style><w:style w:type="character" w:default="1" w:styleId="DefaultParagraphFont"><w:name w:val="Default Paragraph Font"/><w:uiPriority w:val="1"/><w:semiHidden/><w:unhideWhenUsed/></w:style><w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/><w:uiPriority w:val="99"/><w:semiHidden/><w:unhideWhenUsed/><w:tblPr><w:tblInd w:w="0" w:type="dxa"/><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="108" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="108" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style><w:style w:type="numbering" w:default="1" w:styleId="NoList"><w:name w:val="No List"/><w:uiPriority w:val="99"/><w:semiHidden/><w:unhideWhenUsed/></w:style><w:style w:type="character" w:styleId="Hyperlink"><w:name w:val="Hyperlink"/><w:basedOn w:val="DefaultParagraphFont"/><w:uiPriority w:val="99"/><w:unhideWhenUsed/><w:rPr><w:color w:val="0563C1"/><w:u w:val="single"/></w:rPr></w:style></w:styles>"#;

const BLANK_NUMBERING: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"></w:numbering>"#;

/// The bytes of a new, empty .docx (A4, Calibri / Microsoft YaHei 11 pt).
pub fn blank_docx() -> Result<Vec<u8>> {
    let content_types = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/></Types>"#;
    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
    let doc_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/></Relationships>"#;
    let document = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="{W_NS}" xmlns:r="{R_NS}" xmlns:wp="{WP_NS}" xmlns:a="{A_NS}" xmlns:pic="{PIC_NS}"><w:body><w:p/><w:sectPr><w:pgSz w:w="11906" w:h="16838"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="851" w:footer="992" w:gutter="0"/><w:cols w:space="425"/></w:sectPr></w:body></w:document>"#
    );
    let mut b = crate::ooxml::Bundle::new();
    b.add_deflated("[Content_Types].xml", content_types.as_bytes())?;
    b.add_deflated("_rels/.rels", root_rels.as_bytes())?;
    b.add_deflated("word/document.xml", document.as_bytes())?;
    b.add_deflated("word/_rels/document.xml.rels", doc_rels.as_bytes())?;
    b.add_deflated("word/styles.xml", BLANK_STYLES.as_bytes())?;
    b.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(model: &Value) -> Vec<String> {
        model["doc"]["content"]
            .as_array()
            .unwrap()
            .iter()
            .map(|b| {
                b["content"]
                    .as_array()
                    .map(|c| {
                        c.iter()
                            .filter_map(|i| i["text"].as_str())
                            .collect::<String>()
                    })
                    .unwrap_or_default()
            })
            .collect()
    }

    #[test]
    fn blank_round_trip_with_formatting() {
        let mut d = WordDoc::blank().unwrap();
        let m = d.model().unwrap();
        assert_eq!(m["doc"]["content"].as_array().unwrap().len(), 1);
        let doc = json!({"type": "doc", "content": [
            {"type": "paragraph", "attrs": {"style": "Heading1", "align": "center"}, "content": [
                {"type": "text", "text": "Hello ", "marks": [{"type": "bold", "attrs": {"on": true}}]},
                {"type": "text", "text": "世界", "marks": [{"type": "size", "attrs": {"pt": 10.5}}, {"type": "font", "attrs": {"map": {"w:ascii": "SimSun", "w:hAnsi": "SimSun", "w:eastAsia": "SimSun"}}}]},
            ]},
            {"type": "paragraph", "attrs": {"num": {"id": m["lists"]["bullet"], "lvl": 0}}, "content": [
                {"type": "text", "text": "item", "marks": [{"type": "link", "attrs": {"href": "https://example.com", "rid": "", "map": {}}}]},
            ]},
        ]});
        let bytes = d.save(&doc).unwrap();
        let d2 = WordDoc::open(bytes).unwrap();
        let m2 = d2.model().unwrap();
        assert_eq!(texts(&m2), vec!["Hello 世界", "item"]);
        let p0 = &m2["doc"]["content"][0];
        assert_eq!(p0["attrs"]["style"], "Heading1");
        assert_eq!(p0["attrs"]["align"], "center");
        assert_eq!(p0["content"][1]["marks"][1]["attrs"]["pt"], 10.5);
        let p1 = &m2["doc"]["content"][1];
        assert_eq!(
            p1["content"][0]["marks"][0]["attrs"]["href"],
            "https://example.com"
        );
        // the list and the heading style now exist in the file
        assert!(
            m2["numbering"]
                .as_object()
                .unwrap()
                .contains_key(p1["attrs"]["num"]["id"].as_str().unwrap())
        );
        assert!(
            m2["styles"]["list"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s["id"] == "Heading1" && s["missing"].is_null())
        );
    }

    #[test]
    fn unknown_content_is_kept() {
        let mut d = WordDoc::blank().unwrap();
        let doc = json!({"type": "doc", "content": [
            {"type": "paragraph", "attrs": {}, "content": [
                {"type": "raw", "attrs": {"xml": "<w:bookmarkStart w:id=\"0\" w:name=\"x\"/>"}},
                {"type": "text", "text": "a"},
                {"type": "raw", "attrs": {"xml": "<w:bookmarkEnd w:id=\"0\"/>"}},
            ]},
        ]});
        let bytes = d.save(&doc).unwrap();
        let d2 = WordDoc::open(bytes).unwrap();
        let xml = String::from_utf8(d2.pkg.read("word/document.xml").unwrap()).unwrap();
        assert!(xml.contains("<w:bookmarkStart w:id=\"0\" w:name=\"x\"/><w:r><w:t xml:space=\"preserve\">a</w:t></w:r><w:bookmarkEnd w:id=\"0\"/>"));
    }

    #[test]
    fn saving_twice_keeps_styles_and_drops_deleted_pictures() {
        let mut d = WordDoc::blank().unwrap();
        // a 1x1 PNG
        let png = vec![
            0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, 0x49, 0x48, 0x44, 0x52,
            0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89, 0, 0, 0, 0x0a, 0x49,
            0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0, 1, 0, 0, 5, 0, 1, 0x0d, 0x0a, 0x2d, 0xb4, 0, 0,
            0, 0, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
        ];
        let kept = d.add_image(png.clone(), "png");
        let gone = d.add_image(png, "png");
        let doc = json!({"type": "doc", "content": [
            {"type": "paragraph", "attrs": {"style": "Heading1"}, "content": [
                {"type": "text", "text": "Title"},
                {"type": "image", "attrs": {"rid": kept, "cx": 9525, "cy": 9525}},
                {"type": "image", "attrs": {"rid": kept, "cx": 9525, "cy": 9525}},
            ]},
        ]});
        let first = d.save(&doc).unwrap();
        let second = d.save(&doc).unwrap();
        for bytes in [first, second] {
            let d2 = WordDoc::open(bytes).unwrap();
            let rels =
                String::from_utf8(d2.pkg.read("word/_rels/document.xml.rels").unwrap()).unwrap();
            assert_eq!(rels.matches("relationships/styles\"").count(), 1, "{rels}");
            assert!(rels.contains(&format!("Id=\"{kept}\"")));
            assert!(!rels.contains(&format!("Id=\"{gone}\"")), "{rels}");
            assert_eq!(
                d2.pkg.names.iter().filter(|n| n.contains("media/")).count(),
                1
            );
            // the file's own styles are still there next to the added heading
            let styles = String::from_utf8(d2.pkg.read("word/styles.xml").unwrap()).unwrap();
            assert!(
                styles.contains("w:styleId=\"Heading1\"")
                    && styles.contains("w:styleId=\"Hyperlink\"")
            );
            // each drawing has its own id
            let xml = String::from_utf8(d2.pkg.read("word/document.xml").unwrap()).unwrap();
            let ids: BTreeSet<&str> = xml
                .match_indices("<wp:docPr id=\"")
                .map(|(i, _)| &xml[i + 15..i + 19])
                .collect();
            assert_eq!(ids.len(), 2, "{xml}");
        }
    }

    #[test]
    fn a_new_list_starts_again_at_one() {
        let mut d = WordDoc::blank().unwrap();
        let m = d.model().unwrap();
        let first = m["lists"]["decimal"].as_str().unwrap().to_string();
        let second = d.new_list(false);
        assert_ne!(first, second);
        let para = |id: &str, text: &str| json!({"type": "paragraph", "attrs": {"num": {"id": id, "lvl": 0}}, "content": [{"type": "text", "text": text}]});
        let doc = json!({"type": "doc", "content": [para(&first, "a"), para(&first, "b"), para(&second, "c")]});
        let d2 = WordDoc::open(d.save(&doc).unwrap()).unwrap();
        let xml = String::from_utf8(d2.pkg.read("word/numbering.xml").unwrap()).unwrap();
        assert_eq!(xml.matches("<w:abstractNum ").count(), 1, "{xml}");
        assert!(xml.contains(&format!("<w:num w:numId=\"{second}\"><w:abstractNumId w:val=\"0\"/><w:lvlOverride w:ilvl=\"0\"><w:startOverride w:val=\"1\"/>")), "{xml}");
        let m2 = d2.model().unwrap();
        assert_eq!(
            m2["doc"]["content"][2]["attrs"]["num"]["id"],
            second.as_str()
        );
    }

    #[test]
    fn a_blank_document_knows_its_new_lists() {
        let d = WordDoc::blank().unwrap();
        let m = d.model().unwrap();
        for kind in ["bullet", "decimal"] {
            let id = m["lists"][kind].as_str().unwrap();
            let fmt = &m["numbering"][id]["levels"][0]["fmt"];
            assert_eq!(
                fmt,
                if kind == "bullet" {
                    "bullet"
                } else {
                    "decimal"
                },
                "{m}"
            );
        }
    }
}
