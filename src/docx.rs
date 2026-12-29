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
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet, HashMap};

pub mod controls;
mod section;

pub const W_NS: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const R_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const WP_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing";
const A_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const PIC_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/picture";
pub(crate) const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";
pub(crate) const PKG_REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const CT_NUMBERING: &str =
    "application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml";
const CT: &str = "application/vnd.openxmlformats-officedocument.wordprocessingml.";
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
        self.add_full(&format!("{REL}{typ}"), target, external)
    }

    /// The same with the whole name of the type
    pub(crate) fn add_full(&mut self, typ: &str, target: &str, external: bool) -> String {
        if let Some(r) = self
            .list
            .iter()
            .find(|r| r.typ == typ && r.target == target && r.external == external)
        {
            return r.id.clone();
        }
        let id = self.next_id();
        self.list.push(Rel {
            id: id.clone(),
            typ: typ.to_string(),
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

/// A header or a footer: a part of its own, with its own pictures and links.
struct Side {
    name: String,
    doc: xml::Doc,
    rels: Rels,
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
    sides: Vec<Side>,
    /// headers for left and right pages; how far apart tabs are
    even_odd: bool,
    tab_stop: i64,
    /// spaces after and before are added up (else the larger one counts)
    add_spaces: bool,
    /// The line grid of a page counts in tables, too (`w:adjustLineHeightInTable`)
    grid_in_tables: bool,
    /// The colour of the paper, where the document shows it
    background: Option<String>,
    /// the version of Word whose layout it asks for (15: 2013 and later)
    compat: i64,
    /// How foot- and endnotes are numbered in all of the document.
    notes: Value,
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
        let mut doc = xml::parse(&pkg.read(&part)?).context("could not read the document")?;
        hoist(&mut doc.root);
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
        let settings = rels
            .of_type("/settings")
            .and_then(|r| pkg.read(&resolve(&dir, &r.target)).ok())
            .and_then(|b| xml::parse(&b).ok());
        let set = |k: &str| settings.as_ref().and_then(|s| s.root.child(k));
        let even_odd = set("w:evenAndOddHeaders").is_some_and(on);
        let tab_stop = val(set("w:defaultTabStop"))
            .and_then(|v| v.parse().ok())
            .filter(|v| *v > 0)
            .unwrap_or(720);
        let add_spaces = set("w:compat")
            .and_then(|c| c.child("w:doNotUseHTMLParagraphAutoSpacing"))
            .is_some_and(on);
        let background = Some(&doc.root)
            .filter(|_| set("w:displayBackgroundShape").is_some_and(on))
            .and_then(|d| d.child("w:background"))
            .and_then(|b| b.attr("w:color"))
            .filter(|c| *c != "auto")
            .map(str::to_string);
        let grid_in_tables = set("w:compat")
            .and_then(|c| c.child("w:adjustLineHeightInTable"))
            .is_some_and(on);
        let compat = set("w:compat")
            .into_iter()
            .flat_map(|c| c.elements())
            .find(|e| e.attr("w:name") == Some("compatibilityMode"))
            .and_then(|e| val(Some(e)))
            .and_then(|v| v.parse().ok())
            .unwrap_or(12);
        let notes = json!({"foot": set("w:footnotePr").map(note_numbers), "end": set("w:endnotePr").map(note_numbers)});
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
            sides: Vec::new(),
            even_odd,
            tab_stop,
            add_spaces,
            grid_in_tables,
            background,
            compat,
            notes,
        };
        w.lists = w.find_list_ids();
        w.sides = w.read_sides();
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

    /// The sections in their order: a paragraph's `w:sectPr` ends one, the last one is
    /// at the end of the body.
    fn sections(&self) -> Vec<&El> {
        self.body()
            .into_iter()
            .flat_map(|b| b.elements())
            .filter_map(|e| match e.name.as_str() {
                "w:sectPr" => Some(e),
                _ => e.child("w:pPr").and_then(|p| p.child("w:sectPr")),
            })
            .collect()
    }

    fn read_sides(&self) -> Vec<Side> {
        let mut refs = section::Refs::default();
        let mut names = BTreeSet::new();
        for s in self.sections() {
            section::references(Some(s), &self.rels, &self.dir, &mut refs);
            names.extend(refs.parts().cloned());
        }
        let mut out = Vec::new();
        for name in names {
            let doc = self.pkg.read(&name).ok().and_then(|b| xml::parse(&b).ok());
            let rels = Rels::parse(self.pkg.read(&rels_path(&name)).ok()).ok();
            if let (Some(mut doc), Some(rels)) = (doc, rels) {
                hoist(&mut doc.root);
                out.push(Side { name, doc, rels });
            }
        }
        out
    }

    /// The editor model as JSON: the document plus what the editor needs to show it.
    /// Foot- or endnotes: the part they are in, and its relationships.
    fn note_part(&self, kind: &str) -> Option<(String, xml::Doc, Rels)> {
        let r = self.rels.of_type(&format!("/{kind}notes"))?;
        let name = resolve(&self.dir, &r.target);
        let mut doc = xml::parse(&self.pkg.read(&name).ok()?).ok()?;
        hoist(&mut doc.root);
        let rels = Rels::parse(self.pkg.read(&rels_path(&name)).ok()).ok()?;
        Some((name, doc, rels))
    }

    /// The texts of the foot- or endnotes by their id, and how they are numbered.
    fn note_texts(&self, kind: &str) -> Value {
        let mut texts = Map::new();
        if let Some((name, doc, rels)) = self.note_part(kind) {
            let reader = Reader::new(&rels, &name);
            for n in doc
                .root
                .elements()
                .filter(|n| n.attr("w:type").is_none_or(|t| t == "normal"))
            {
                let mut blocks = Vec::new();
                for e in n.elements() {
                    reader.block(e, &mut blocks);
                }
                if let Some(id) = n.attr("w:id").filter(|_| !blocks.is_empty()) {
                    texts.insert(id.to_string(), json!({"type": "doc", "content": blocks}));
                }
            }
        }
        // a section can have its own numbering; that of the last one counts here
        let own = self
            .body()
            .and_then(|b| b.child("w:sectPr"))
            .and_then(|s| s.child(&format!("w:{kind}notePr")))
            .map(note_numbers);
        let mut v = own.unwrap_or_else(|| self.notes[kind].clone());
        if v.is_null() {
            v = json!({});
        }
        v["texts"] = Value::Object(texts);
        v
    }

    pub fn model(&self) -> Result<Value> {
        let reader = Reader::new(&self.rels, "");
        let mut blocks = Vec::new();
        let mut refs = section::Refs::default();
        let page = |sect: Option<&El>, refs: &mut section::Refs| {
            section::references(sect, &self.rels, &self.dir, refs);
            let mut v = section::page_of(sect);
            v["refs"] = refs.json();
            v
        };
        let mut last = None;
        if let Some(body) = self.body() {
            let els: Vec<&El> = body.elements().collect();
            for (i, el) in els.iter().enumerate() {
                if el.name == "w:sectPr" && i == els.len() - 1 {
                    last = Some(*el);
                    continue;
                }
                let at = blocks.len();
                reader.block(el, &mut blocks);
                if let Some(sect) = el.child("w:pPr").and_then(|p| p.child("w:sectPr"))
                    && let Some(b) = blocks.get_mut(at)
                {
                    b["attrs"]["sect"] = page(Some(sect), &mut refs);
                }
            }
        }
        if blocks.is_empty() {
            blocks.push(json!({"type": "paragraph", "attrs": para_attrs(None)}));
        }
        let mut sides = Map::new();
        for s in &self.sides {
            let reader = Reader::new(&s.rels, &s.name);
            let mut blocks = Vec::new();
            for e in s.doc.root.elements() {
                reader.block(e, &mut blocks);
            }
            if blocks.is_empty() {
                blocks.push(json!({"type": "paragraph", "attrs": para_attrs(None)}));
            }
            sides.insert(s.name.clone(), json!({"type": "doc", "content": blocks}));
        }
        Ok(json!({
            "doc": {"type": "doc", "content": blocks},
            "page": page(last, &mut refs),
            "parts": sides,
            "notes": {"foot": self.note_texts("foot"), "end": self.note_texts("end")},
            "evenOdd": self.even_odd,
            "tab": self.tab_stop,
            "addSpaces": self.add_spaces,
            "gridInTables": self.grid_in_tables,
            "background": self.background,
            "compat": self.compat,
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
                    "w:strike" => p.strike = Some(on(c)),
                    "w:vertAlign" => p.vert = c.attr("w:val").map(str::to_string),
                    "w:smallCaps" => p.small = Some(on(c)),
                    "w:vanish" => p.vanish = Some(on(c)),
                    "w:spacing" => p.gap = c.attr("w:val").and_then(|v| v.parse().ok()),
                    "w:kern" => p.kern = c.attr("w:val").and_then(|v| v.parse().ok()),
                    "w14:ligatures" => p.liga = c.attr("w14:val").map(|v| v != "none"),
                    "w:u" => p.under = c.attr("w:val").map(str::to_string),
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
            p.flow.extend(flow_of(ppr));
            for t in tabs_of(ppr) {
                p.tabs.retain(|o| o["pos"] != t["pos"]);
                if t["kind"] != "clear" {
                    p.tabs.push(t);
                }
            }
            p.frame = frame_of(ppr).or(p.frame.take());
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
                        // "automatic", as web pages have it: 14 points
                        let auto = |k: &str| matches!(c.attr(k), Some("1" | "true" | "on"));
                        if auto("w:beforeAutospacing") {
                            p.before = Some(280);
                        }
                        if auto("w:afterAutospacing") {
                            p.after = Some(280);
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
                        if let Some(v) = n("w:right").or_else(|| n("w:end")) {
                            p.right = Some(v);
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
        // how characters look by themselves (Strong, a hint in a form, ...)
        let mut chars = Map::new();
        if let Some(st) = &self.styles {
            for s in st
                .root
                .elements()
                .filter(|s| s.name == "w:style" && s.attr("w:type") == Some("character"))
            {
                let id = s.attr("w:styleId").unwrap_or_default();
                let mut p = StyleProps::default();
                self.style_chain(&st.root, id, &mut Vec::new(), &mut p);
                chars.insert(id.to_string(), p.to_json());
            }
        }
        let mut tables = Map::new();
        if let Some(st) = &self.styles {
            for s in st
                .root
                .elements()
                .filter(|s| s.name == "w:style" && s.attr("w:type") == Some("table"))
            {
                let id = s.attr("w:styleId").unwrap_or_default();
                let mut t = Map::new();
                self.table_style(&st.root, id, &mut Vec::new(), &mut t);
                tables.insert(id.to_string(), Value::Object(t));
            }
        }
        // the one new tables get
        tables.entry(TABLE_GRID).or_insert_with(|| {
            let mut t = Map::new();
            if let Ok(s) = xml::parse_fragment(TABLE_GRID_STYLE) {
                self.table_parts(&s, &mut t);
            }
            Value::Object(t)
        });
        json!({"defaults": base.to_json(), "default": default_id, "list": list, "chars": chars, "tables": tables})
    }

    /// A table style with what it is based on: its lines, margins and indent, and for
    /// the whole table and each part of it (`firstRow`, `band1Horz`, ...) the look of
    /// the cells and of the text in them.
    fn table_style(
        &self,
        styles: &El,
        id: &str,
        seen: &mut Vec<String>,
        t: &mut Map<String, Value>,
    ) {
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
            self.table_style(styles, &b, seen, t);
        }
        self.table_parts(s, t);
    }

    fn table_parts(&self, s: &El, t: &mut Map<String, Value>) {
        if let Some(pr) = s.child("w:tblPr") {
            let v = table_view(pr);
            for k in ["pad", "ind"] {
                if !v[k].is_null() {
                    t.insert(k.into(), v[k].clone());
                }
            }
            merge_lines(t, "lines", lines_of(pr.child("w:tblBorders")));
        }
        let whole = std::iter::once(("whole", s));
        let parts = s
            .elements()
            .filter(|e| e.name == "w:tblStylePr")
            .filter_map(|e| Some((e.attr("w:type")?, e)));
        let mut all = t
            .get("parts")
            .and_then(|p| p.as_object().cloned())
            .unwrap_or_default();
        for (name, e) in whole.chain(parts) {
            let mut p = StyleProps::default();
            self.style_props(e.child("w:pPr"), e.child("w:rPr"), &mut p);
            let cell = e.child("w:tcPr");
            let mut o = all
                .get(name)
                .and_then(|p| p.as_object().cloned())
                .unwrap_or_default();
            for (k, v) in p.to_json().as_object().into_iter().flatten() {
                let empty = v.as_array().is_some_and(Vec::is_empty)
                    || v.as_object().is_some_and(Map::is_empty);
                if !v.is_null() && !empty {
                    o.insert(k.clone(), v.clone());
                }
            }
            merge_lines(
                &mut o,
                "lines",
                cell.and_then(|c| lines_of(c.child("w:tcBorders"))),
            );
            if let Some(f) = cell
                .and_then(|c| c.child("w:shd"))
                .and_then(|s| s.attr("w:fill"))
                .filter(|c| is_hex(c))
            {
                o.insert("fill".into(), json!(f));
            }
            if !o.is_empty() {
                all.insert(name.to_string(), Value::Object(o));
            }
        }
        if !all.is_empty() {
            t.insert("parts".into(), Value::Object(all));
        }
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
    /// `rid` is its relationship id, with `part#` before it in a header or footer.
    pub fn media(&self, rid: &str) -> Option<(Vec<u8>, String)> {
        let part = self.pictures().remove(rid)?;
        if let Some(m) = self.media.iter().find(|m| m.part == part) {
            return Some((m.data.clone(), mime_of(&m.ext).to_string()));
        }
        let data = self.pkg.read(&part).ok()?;
        let ext = part.rsplit('.').next().unwrap_or("").to_lowercase();
        Some((data, mime_of(&ext).to_string()))
    }

    /// The part every picture is in, by the id image nodes have.
    fn pictures(&self) -> HashMap<String, String> {
        let mut m = HashMap::new();
        let main = [("", &self.rels)];
        let sides = self.sides.iter().map(|s| (s.name.as_str(), &s.rels));
        for (key, rels) in main.into_iter().chain(sides) {
            let dir = if key.is_empty() {
                &self.dir
            } else {
                dir_of(key)
            };
            for r in rels
                .list
                .iter()
                .filter(|r| !r.external && r.typ.ends_with("/image"))
            {
                m.insert(picture_key(key, &r.id), resolve(dir, &r.target));
            }
        }
        m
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

    /// Build the .docx for an edited model. `doc` is the editor's document JSON, with
    /// `page` when the page of the last section changed, and `parts` with the headers
    /// and footers that did (`new:header` and `new:footer` for ones there were not).
    pub fn save(&mut self, doc: &Value) -> Result<Vec<u8>> {
        let mut changed: HashMap<String, Vec<u8>> = HashMap::new();
        let mut added: Vec<(String, Vec<u8>)> = Vec::new();
        let mut used = Used::default();
        let pictures = self.pictures();

        // (one added for an earlier save, which is not there any more)
        let (names, dir) = (&self.pkg.names, &self.dir);
        self.rels.list.retain(|r| {
            r.external
                || !(r.typ.ends_with("/header") || r.typ.ends_with("/footer"))
                || names.contains(&resolve(dir, &r.target))
        });

        // headers and footers
        let mut new_sides: Vec<(&str, String)> = Vec::new(); // kind, relationship id
        for (name, d) in doc["parts"].as_object().into_iter().flatten() {
            let kind = name.strip_prefix("new:");
            let (part, mut root, decl, mut rels) = match kind {
                Some(kind) => {
                    let file = (1..)
                        .map(|n| format!("{kind}{n}.xml"))
                        .find(|f| !self.pkg.names.contains(&format!("{}{f}", self.dir)))
                        .unwrap_or_default();
                    let tag = if kind == "header" { "w:hdr" } else { "w:ftr" };
                    let root = El::new(tag).with_attr("xmlns:w", W_NS);
                    let part = format!("{}{file}", self.dir);
                    let id = self.rels.add(kind, &file, false);
                    self.add_override(
                        &mut changed,
                        &format!("/{part}"),
                        &format!("{CT}{kind}+xml"),
                    )?;
                    new_sides.push((if kind == "header" { "header" } else { "footer" }, id));
                    let decl = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>";
                    (part, root, Some(decl.to_string()), Rels::parse(None)?)
                }
                None => {
                    let Some(s) = self.sides.iter().find(|s| s.name == *name) else {
                        continue;
                    };
                    (
                        name.clone(),
                        s.doc.root.clone(),
                        s.doc.decl.clone(),
                        s.rels.clone(),
                    )
                }
            };
            let mut w = Writer::new(&part, &mut rels, &pictures, &mut used);
            let body = w.blocks(d)?;
            declare(&mut root);
            root.children.clear();
            let mut out = decl.map(|d| d + "\r\n").unwrap_or_default();
            write_root(&root, &body, &mut out);
            let rp = rels_path(&part);
            if rels.changed {
                let bytes = rels.to_bytes_without(&BTreeSet::new());
                if self.pkg.names.contains(&rp) {
                    changed.insert(rp, bytes);
                } else {
                    added.push((rp, bytes));
                }
            }
            if kind.is_some() {
                added.push((part, out.into_bytes()));
            } else {
                changed.insert(part, out.into_bytes());
            }
        }

        let part = self.part.clone();
        let mut w = Writer::new(&part, &mut self.rels, &pictures, &mut used);
        w.key = "";
        let body = w.blocks(doc)?;
        let used_rids = std::mem::take(&mut w.used_rids);
        let used_media = std::mem::take(&mut used.media);
        let (used_styles, used_nums) = (used.styles, used.nums);

        // document.xml: same root (namespaces) and final section, new body
        let mut root = self.doc.root.clone();
        declare(&mut root);
        let mut body = body;
        let mut last = root
            .child("w:body")
            .and_then(|b| b.elements().last())
            .filter(|e| e.name == "w:sectPr")
            .cloned();
        if doc["page"].is_object() {
            section::apply(
                last.get_or_insert_with(|| El::new("w:sectPr")),
                &doc["page"],
            );
        }
        if !new_sides.is_empty() {
            // the first section has it, the others take it over from there
            let reference = |kind: &str, id: &str| {
                El::new(&format!("w:{kind}Reference"))
                    .with_attr("w:type", "default")
                    .with_attr("r:id", id)
            };
            let first = body.find("<w:sectPr").and_then(|a| {
                let z = a + body[a..].find("</w:sectPr>")? + "</w:sectPr>".len();
                Some((a, z))
            });
            if let Some((a, z)) = first {
                let mut s = xml::parse_fragment(&body[a..z])?;
                for (kind, id) in &new_sides {
                    section::insert(&mut s, reference(kind, id));
                }
                body.replace_range(a..z, &s.to_xml());
            } else {
                let s = last.get_or_insert_with(|| El::new("w:sectPr"));
                for (kind, id) in &new_sides {
                    section::insert(s, reference(kind, id));
                }
            }
        }
        if let Some(l) = &last {
            l.write(&mut body);
        }
        let mut out = String::with_capacity(body.len() + 4096);
        if let Some(d) = &self.doc.decl {
            out.push_str(d);
            out.push_str("\r\n");
        }
        write_root_with_body(&root, &body, &mut out);
        changed.insert(self.part.clone(), out.into_bytes());

        // styles the toolbar used that the file did not have yet
        let missing: Vec<&str> = BUILTIN_STYLES
            .iter()
            .map(|(id, _)| *id)
            .chain([TABLE_GRID])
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
            .filter(|m| used_media.contains(&m.part))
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
            .filter(|m| !used_rids.contains(&m.rid))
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

/// The namespaces that pictures and links the editor writes need.
fn declare(root: &mut El) {
    for (p, ns) in [("r", R_NS), ("wp", WP_NS), ("a", A_NS), ("pic", PIC_NS)] {
        let key = format!("xmlns:{p}");
        if root.attr(&key).is_none() {
            root.set_attr(&key, ns);
        }
    }
}

fn open_tag(e: &El, out: &mut String) {
    out.push('<');
    out.push_str(&e.name);
    for (k, v) in &e.attrs {
        out.push(' ');
        out.push_str(k);
        out.push_str("=\"");
        esc_attr(v, out);
        out.push('"');
    }
    out.push('>');
}

/// An element with `inner` in place of its content.
fn write_root(root: &El, inner: &str, out: &mut String) {
    open_tag(root, out);
    out.push_str(inner);
    out.push_str("</");
    out.push_str(&root.name);
    out.push('>');
}

fn write_root_with_body(root: &El, body: &str, out: &mut String) {
    open_tag(root, out);
    let mut wrote_body = false;
    for n in &root.children {
        match n {
            // (some files have more than one; only the first counts)
            Node::El(e) if e.name == "w:body" && !wrote_body => {
                wrote_body = true;
                write_root(e, body, out);
            }
            Node::El(e) => e.write(out),
            Node::Text(t) => esc_text(t, out),
        }
    }
    if !wrote_body {
        write_root(&El::new("w:body"), body, out);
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
        "flow": ppr.map(flow_of).filter(|f| !f.is_empty()),
        "tabs": ppr.map(tabs_of).filter(|t| !t.is_empty()),
        "box": ppr.and_then(frame_of),
    })
}

/// How a paragraph goes with page breaks, where that is not as usual: `next` keeps it
/// with the one after it, `lines` keeps it whole, `break` starts a page, `widow`
/// (false) lets one line stand alone; `snap` (false) takes it off the line grid.
fn flow_of(ppr: &El) -> Map<String, Value> {
    [
        ("w:keepNext", "next"),
        ("w:keepLines", "lines"),
        ("w:pageBreakBefore", "break"),
        ("w:widowControl", "widow"),
        ("w:snapToGrid", "snap"),
    ]
    .iter()
    .filter_map(|(name, k)| ppr.child(name).map(|e| (k.to_string(), json!(on(e)))))
    .collect()
}

/// Tab stops: where, which way text stands at them, and what fills the space.
fn tabs_of(ppr: &El) -> Vec<Value> {
    ppr.child("w:tabs")
        .into_iter()
        .flat_map(|t| t.elements())
        .filter_map(|t| {
            Some(json!({
                "pos": t.attr("w:pos")?.parse::<i64>().ok()?,
                "kind": t.attr("w:val").unwrap_or("left"),
                "fill": t.attr("w:leader").filter(|l| *l != "none"),
            }))
        })
        .collect()
}

/// How wide a table is, where it stands and what its lines are, from `w:tblPr`.
fn table_view(pr: &El) -> Value {
    let width = |e: Option<&El>| -> (Option<i64>, Option<f64>) {
        let (Some(e), k) = (e, "w:w") else {
            return (None, None);
        };
        let v = e.attr(k).unwrap_or("");
        let n = v
            .trim_end_matches('%')
            .parse::<f64>()
            .ok()
            .filter(|n| *n > 0.0);
        match e.attr("w:type") {
            Some("pct") if v.ends_with('%') => (None, n),
            Some("pct") => (None, n.map(|n| n / 50.0)),
            Some("dxa") | None => (n.map(|n| n as i64), None),
            _ => (None, None),
        }
    };
    let (w, pct) = width(pr.child("w:tblW"));
    let ind = pr
        .child("w:tblInd")
        .filter(|e| e.attr("w:type") != Some("pct"))
        .and_then(|e| e.attr("w:w"))
        .and_then(|v| v.parse::<i64>().ok());
    // which parts of the style are on: as attributes, or as bits in older files
    let look = pr.child("w:tblLook");
    let bits = look
        .and_then(|l| l.attr("w:val"))
        .and_then(|v| i64::from_str_radix(v, 16).ok())
        .unwrap_or(0x04A0);
    let part = |k: &str, bit: i64| match look.and_then(|l| l.attr(k)) {
        Some(v) => matches!(v, "1" | "true" | "on"),
        None => bits & bit != 0,
    };
    json!({
        "style": val(pr.child("w:tblStyle")),
        "fixed": pr.child("w:tblLayout").and_then(|l| l.attr("w:type")) == Some("fixed"),
        "w": w, "pct": pct, "ind": ind, "align": val(pr.child("w:jc")),
        "lines": lines_of(pr.child("w:tblBorders")),
        "pad": padding_of(pr.child("w:tblCellMar")),
        "firstRow": part("w:firstRow", 0x20), "lastRow": part("w:lastRow", 0x40),
        "firstCol": part("w:firstColumn", 0x80), "lastCol": part("w:lastColumn", 0x100),
        "bands": !part("w:noHBand", 0x200), "colBands": !part("w:noVBand", 0x400),
    })
}

/// The lines of a table by side (with `insideH` and `insideV`), as CSS.
fn lines_of(e: Option<&El>) -> Option<Value> {
    let mut m = Map::new();
    for l in e?.elements() {
        let side = match l.name.as_str() {
            "w:start" => "left",
            "w:end" => "right",
            n => n.trim_start_matches("w:"),
        };
        if matches!(
            side,
            "top" | "left" | "bottom" | "right" | "insideH" | "insideV"
        ) {
            m.insert(side.to_string(), json!(line_css(l)));
        }
    }
    (!m.is_empty()).then_some(Value::Object(m))
}

/// Space between the lines and the text of cells: top, right, bottom, left.
fn padding_of(e: Option<&El>) -> Option<Value> {
    let e = e?;
    let n = |a: &str, b: &str| {
        e.child(a)
            .or_else(|| e.child(b))
            .and_then(|s| s.attr("w:w"))
            .and_then(|v| v.parse::<i64>().ok())
    };
    Some(json!([
        n("w:top", "w:top"),
        n("w:right", "w:end"),
        n("w:bottom", "w:bottom"),
        n("w:left", "w:start")
    ]))
}

/// Lines of a style over those of the one it is based on.
fn merge_lines(o: &mut Map<String, Value>, k: &str, new: Option<Value>) {
    if let Some(Value::Object(new)) = new {
        let mut all = o
            .get(k)
            .and_then(|l| l.as_object().cloned())
            .unwrap_or_default();
        all.extend(new);
        o.insert(k.to_string(), Value::Object(all));
    }
}

/// One line, as the value of a CSS border.
fn line_css(e: &El) -> String {
    let kind = e.attr("w:val").unwrap_or("nil");
    if matches!(kind, "nil" | "none") {
        return "none".into();
    }
    let style = match kind {
        "double" | "triple" => "double",
        k if k.contains("dot") || k.contains("Dot") => "dotted",
        k if k.contains("dash") || k.contains("Dash") => "dashed",
        _ => "solid",
    };
    let size = e
        .attr("w:sz")
        .and_then(|v| v.parse::<f64>().ok())
        .unwrap_or(4.0);
    let wide = (size / 8.0).clamp(0.25, 12.0) * if style == "double" { 3.0 } else { 1.0 };
    let color = e.attr("w:color").filter(|c| is_hex(c)).unwrap_or("000000");
    format!("{wide}pt {style} #{color}")
}

fn is_hex(c: &str) -> bool {
    c.len() == 6 && c.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The lines around something and its shading, as CSS.
fn frame_of(pr: &El) -> Option<String> {
    let mut css = String::new();
    let lines = ["w:pBdr", "w:tcBorders"].iter().find_map(|k| pr.child(k));
    for side in ["top", "right", "bottom", "left"] {
        let Some(e) = lines.and_then(|l| {
            l.child(&format!("w:{side}")).or_else(|| match side {
                "left" => l.child("w:start"),
                "right" => l.child("w:end"),
                _ => None,
            })
        }) else {
            continue;
        };
        let line = line_css(e);
        css.push_str(&format!("border-{side}:{line};"));
        if line == "none" {
            continue;
        }
        if pr.name == "w:pPr" {
            let space = e.attr("w:space").and_then(|v| v.parse::<f64>().ok());
            css.push_str(&format!(
                "padding-{side}:{}pt;",
                space.unwrap_or(0.0).clamp(0.0, 31.0)
            ));
        }
    }
    if let Some(fill) = pr
        .child("w:shd")
        .and_then(|s| s.attr("w:fill"))
        .filter(|c| is_hex(c))
    {
        css.push_str(&format!("background:#{fill};"));
    }
    if pr.name == "w:tcPr" {
        match val(pr.child("w:vAlign")).as_deref() {
            Some("center") => css.push_str("vertical-align:middle;"),
            Some("bottom") => css.push_str("vertical-align:bottom;"),
            _ => {}
        }
        if let Some(p) = padding_of(pr.child("w:tcMar")) {
            for (i, side) in ["top", "right", "bottom", "left"].iter().enumerate() {
                if let Some(n) = p[i].as_f64() {
                    css.push_str(&format!("padding-{side}:{}pt;", n / 20.0));
                }
            }
        }
    }
    (!css.is_empty()).then_some(css)
}

fn dir_of(part: &str) -> &str {
    part.rsplit_once('/').map_or("", |(d, _)| d)
}

/// How image nodes name a picture: ids only mean something in their own part.
fn picture_key(part: &str, rid: &str) -> String {
    if part.is_empty() {
        rid.to_string()
    } else {
        format!("{part}#{rid}")
    }
}

/// Reads one part of the file: the document itself, or a header or footer.
struct Reader<'a> {
    rels: &'a Rels,
    key: &'a str,
    /// numbers the controls around rows and cells
    next: Cell<i64>,
}

/// The numbering of notes: `fmt`, the first number, and where it begins again.
fn note_numbers(pr: &El) -> Value {
    let v = |k: &str| val(pr.child(k));
    json!({"fmt": v("w:numFmt"), "start": v("w:numStart").and_then(|n| n.parse::<i64>().ok()), "restart": v("w:numRestart")})
}

/// The marks that say what an inline piece is in: a link, a tracked insertion.
type Around = Vec<Value>;

impl<'a> Reader<'a> {
    fn new(rels: &'a Rels, key: &'a str) -> Reader<'a> {
        Reader {
            rels,
            key,
            next: Cell::new(1),
        }
    }

    fn block(&self, el: &El, out: &mut Vec<Value>) {
        match el.name.as_str() {
            "w:p" => out.push(self.paragraph(el)),
            "w:tbl" => out.push(self.table(el).unwrap_or_else(|| raw_block(el))),
            "w:sdt" => out.push(self.holder(el).unwrap_or_else(|| raw_block(el))),
            _ => out.push(raw_block(el)),
        }
    }

    /// A control around paragraphs or tables.
    fn holder(&self, el: &El) -> Option<Value> {
        let content = el.child("w:sdtContent")?;
        // one with a single line to fill in is shown like one within a line
        if let Some(p) = self.lifted(el, content, "block") {
            return Some(p);
        }
        let mut blocks = Vec::new();
        for c in content.elements() {
            self.block(c, &mut blocks);
        }
        if blocks.is_empty() {
            return None;
        }
        let pr = el.child("w:sdtPr");
        let hint = pr
            .and_then(|p| p.child("w:showingPlcHdr"))
            .filter(|e| on(e))
            .map(|_| content.visible_text());
        Some(json!({"type": "sdt", "attrs": {
            "shell": shell_of(el), "title": val(pr.and_then(|p| p.child("w:alias"))),
            "hint": hint,
        }, "content": blocks}))
    }

    /// A control around one paragraph with nothing but its text in it, as a paragraph
    /// with a control in it; `up` says where the control really is.
    fn lifted(&self, el: &El, content: &El, up: &str) -> Option<Value> {
        let mut els = content.elements();
        let (Some(p), None) = (els.next(), els.next()) else {
            return None;
        };
        let pr = el.child("w:sdtPr")?;
        let fill = [
            "w:text",
            "w:date",
            "w:dropDownList",
            "w:comboBox",
            "w14:checkbox",
        ];
        if p.name != "w:p" || !fill.iter().any(|k| pr.child(k).is_some()) {
            return None;
        }
        let mut inner = el.clone();
        let runs: Vec<Node> = p
            .elements()
            .filter(|c| !matches!(c.name.as_str(), "w:pPr" | "w:proofErr"))
            .map(|c| Node::El(c.clone()))
            .collect();
        inner.child_mut("w:sdtContent")?.children = runs;
        let mut c = control(&[&inner], &Vec::new())?;
        c["attrs"]["up"] = json!(up);
        Some(json!({"type": "paragraph", "attrs": para_attrs(p.child("w:pPr")), "content": [c]}))
    }

    fn paragraph(&self, p: &El) -> Value {
        let mut content = Vec::new();
        let els: Vec<&El> = p.elements().collect();
        self.inline(&els, &Vec::new(), &mut content);
        let ppr = p.child("w:pPr");
        let mut node = json!({"type": "paragraph", "attrs": para_attrs(ppr)});
        if !content.is_empty() {
            node["content"] = Value::Array(content);
        } else if let Some(mark) = ppr.and_then(|p| p.child("w:rPr")) {
            // what is typed on an empty line looks like the mark at its end
            let mut mark = mark.clone();
            for k in ["w:ins", "w:del", "w:moveFrom", "w:moveTo", "w:rPrChange"] {
                mark.remove_children(k);
            }
            let marks = rpr_marks(Some(&mark));
            if !marks.is_empty() {
                node["attrs"]["typed"] = json!(marks);
            }
        }
        // the number of a list looks like the mark at the end of its line
        if node.get("content").is_some()
            && let Some(mark) = ppr.and_then(|p| p.child("w:rPr"))
            && (ppr.is_some_and(|p| p.child("w:numPr").is_some() || p.child("w:pStyle").is_some()))
        {
            let marks = rpr_marks(Some(mark));
            if !marks.is_empty() {
                node["attrs"]["mark"] = json!(marks);
            }
        }
        node
    }

    fn inline(&self, els: &[&El], around: &Around, out: &mut Vec<Value>) {
        let mut i = 0;
        while i < els.len() {
            let c = els[i];
            if let Some(n) = field_length(&els[i..])
                && let Some(v) = field(&els[i..i + n], around)
            {
                out.push(v);
                i += n;
                continue;
            }
            i += 1;
            let kids = || c.elements().collect::<Vec<&El>>();
            match c.name.as_str() {
                "w:pPr" | "w:proofErr" | "w:smartTagPr" | "w:customXmlPr" => {}
                "w:r" => self.run(c, around, out),
                // names Word gave to words, long out of use
                "w:smartTag" | "w:customXml" => self.inline(&kids(), around, out),
                "w:hyperlink" => {
                    let mut a = around.clone();
                    a.push(link_mark(c, self.rels));
                    self.inline(&kids(), &a, out);
                }
                "w:ins" | "w:moveTo" if around.iter().all(|m| m["type"] != "change") => {
                    let mut a = around.clone();
                    a.push(
                        json!({"type": "change", "attrs": {"tag": c.name, "map": attrs_map(c)}}),
                    );
                    self.inline(&kids(), &a, out);
                }
                "w:sdt" => out.push(control(&[c], around).unwrap_or_else(|| raw_inline(c, around))),
                _ => out.push(raw_inline(c, around)),
            }
        }
    }

    fn run(&self, r: &El, around: &Around, out: &mut Vec<Value>) {
        if !run_ok(r) {
            out.push(raw_inline(r, around));
            return;
        }
        let mut marks = rpr_marks(r.child("w:rPr"));
        marks.extend(around.iter().cloned());
        let with_marks = |v: Value| -> Value { marked(v, &marks) };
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
                            "rid": picture_key(self.key, &rid), "cx": cx, "cy": cy, "alt": alt, "xml": c.to_xml(),
                        }})));
                    }
                }
                _ => {}
            }
        }
    }

    /// The rows of a table or the cells of a row, through the controls they may be
    /// in, each with those controls and with the marks (bookmarks and the like)
    /// before it. None if there is something else.
    fn members<'e>(
        &self,
        els: impl Iterator<Item = &'e El>,
        name: &str,
        around: &mut Vec<Value>,
        before: &mut String,
        out: &mut Vec<(&'e El, Value)>,
    ) -> Option<()> {
        for c in els {
            if c.name == name {
                let mut extra = json!({});
                if !around.is_empty() {
                    extra["wrap"] = json!(around);
                }
                if !before.is_empty() {
                    extra["pre"] = json!(std::mem::take(before));
                }
                out.push((c, extra));
            } else if c.name == "w:sdt" {
                let content = c.child("w:sdtContent")?;
                let n = self.next.get();
                self.next.set(n + 1);
                around.push(json!({"id": n, "shell": shell_of(c)}));
                let was = out.len();
                self.members(content.elements(), name, around, before, out)?;
                around.pop();
                if out.len() == was {
                    return None;
                }
            } else if raw_kind(&c.name) == "marker" {
                c.write(before);
            } else if c.name != "w:proofErr" {
                return None;
            }
        }
        Some(())
    }

    fn table(&self, t: &El) -> Option<Value> {
        let mut grid = Vec::new();
        let mut tblpr = String::new();
        let mut rest = Vec::new();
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
                _ => rest.push(c),
            }
        }
        let (mut trs, mut after) = (Vec::new(), String::new());
        self.members(
            rest.into_iter(),
            "w:tr",
            &mut Vec::new(),
            &mut after,
            &mut trs,
        )?;
        let mut rows = Vec::new();
        for (tr, extra) in trs {
            rows.push(self.row(tr, extra)?);
        }
        finish(&mut rows, after)?;
        // rows that end before the others have a cell there that is not in the file
        let long = |r: &Value| -> i64 {
            let cells = r["content"].as_array().into_iter().flatten();
            cells.filter_map(|c| c["attrs"]["colspan"].as_i64()).sum()
        };
        let most = rows.iter().map(long).max().unwrap_or(0);
        for r in &mut rows {
            let n = most - long(r);
            if n > 0
                && let Some(cells) = r["content"].as_array_mut()
            {
                cells.push(no_cell("short", n));
            }
        }
        let view = t.child("w:tblPr").map(table_view);
        Some(
            json!({"type": "table", "attrs": {"tblpr": tblpr, "grid": grid, "view": view}, "content": rows}),
        )
    }

    fn row(&self, tr: &El, mut attrs: Value) -> Option<Value> {
        let mut trpr = String::new();
        let mut rest = Vec::new();
        for c in tr.elements() {
            match c.name.as_str() {
                "w:trPr" | "w:tblPrEx" => c.write(&mut trpr),
                _ => rest.push(c),
            }
        }
        let (mut tcs, mut after) = (Vec::new(), String::new());
        self.members(
            rest.into_iter(),
            "w:tc",
            &mut Vec::new(),
            &mut after,
            &mut tcs,
        )?;
        let mut cells = Vec::new();
        for (tc, extra) in tcs {
            cells.push(self.cell(tc, extra));
        }
        finish(&mut cells, after)?;
        attrs["trpr"] = json!(trpr);
        let gap = |k: &str| {
            val(tr.child("w:trPr").and_then(|p| p.child(k)))
                .and_then(|v| v.parse::<i64>().ok())
                .filter(|n| (1..64).contains(n))
        };
        if let Some(n) = gap("w:gridBefore") {
            cells.insert(0, no_cell("before", n));
        }
        if let Some(n) = gap("w:gridAfter") {
            cells.push(no_cell("after", n));
        }
        if let Some(e) = tr.child("w:tblPrEx") {
            attrs["look"] = json!({
                "lines": lines_of(e.child("w:tblBorders")), "pad": padding_of(e.child("w:tblCellMar")),
            });
        }
        Some(json!({"type": "table_row", "attrs": attrs, "content": cells}))
    }

    fn cell(&self, c: &El, mut attrs: Value) -> Value {
        let tcpr = c.child("w:tcPr");
        let vmerge = tcpr.and_then(|p| p.child("w:vMerge")).map(|m| {
            if m.attr("w:val") == Some("restart") {
                "restart"
            } else {
                "continue"
            }
        });
        attrs["tcpr"] = json!(tcpr.map(|p| p.to_xml()).unwrap_or_default());
        attrs["colspan"] = json!(
            tcpr.and_then(|p| val(p.child("w:gridSpan")))
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(1)
        );
        attrs["vmerge"] = json!(vmerge);
        attrs["box"] = json!(tcpr.and_then(frame_of));
        attrs["w"] = json!(
            tcpr.and_then(|p| p.child("w:tcW"))
                .and_then(|w| w.attr("w:w"))
                .and_then(|w| w.parse::<i64>().ok())
        );
        // a control around the cell, with one line to fill in
        let mut blocks = Vec::new();
        if let Some(w) = attrs["wrap"].as_array_mut()
            && let Some(shell) = w.last().and_then(|w| w["shell"].as_str())
            && let Ok(e) = xml::parse_fragment(shell)
        {
            let mut inner = El::new("w:sdtContent");
            inner.children = c
                .elements()
                .filter(|e| e.name != "w:tcPr")
                .map(|e| Node::El(e.clone()))
                .collect();
            if let Some(p) = self.lifted(&e, &inner, "cell") {
                w.pop();
                blocks.push(p);
            }
        }
        if blocks.is_empty() {
            for b in c.elements().filter(|b| b.name != "w:tcPr") {
                self.block(b, &mut blocks);
            }
        }
        if blocks.is_empty() {
            blocks.push(json!({"type": "paragraph", "attrs": para_attrs(None)}));
        }
        json!({"type": "table_cell", "attrs": attrs, "content": blocks})
    }
}

/// A place in a row without a cell. It takes the place of one in the editor, so that
/// the cells of a column stay in line, and becomes one when something is typed in it.
fn no_cell(place: &str, columns: i64) -> Value {
    json!({"type": "table_cell", "attrs": {"skip": place, "colspan": columns},
        "content": [{"type": "paragraph", "attrs": para_attrs(None)}]})
}

fn is_no_cell(c: &Value) -> bool {
    let empty =
        |b: &Value| b["type"] == "paragraph" && b["content"].as_array().is_none_or(Vec::is_empty);
    c["attrs"]["skip"].is_string()
        && c["content"]
            .as_array()
            .is_none_or(|b| b.len() < 2 && b.iter().all(empty))
}

/// The text of a run, with Word's own elements for hyphens that only show at the end
/// of a line, and for those a line does not end at.
fn run_text(text: &str, out: &mut String) {
    for piece in text.split_inclusive(['\u{ad}', '\u{2011}']) {
        let (plain, hyphen) = match piece.strip_suffix('\u{ad}') {
            Some(t) => (t, "<w:softHyphen/>"),
            None => match piece.strip_suffix('\u{2011}') {
                Some(t) => (t, "<w:noBreakHyphen/>"),
                None => (piece, ""),
            },
        };
        if !plain.is_empty() {
            out.push_str("<w:t xml:space=\"preserve\">");
            esc_text(plain, out);
            out.push_str("</w:t>");
        }
        out.push_str(hyphen);
    }
}

/// Row properties with this many columns left out before or after the cells.
fn with_gap(trpr: &str, name: &str, columns: i64) -> Result<String> {
    let mut w = xml::parse_fragment(&format!("<x>{trpr}</x>"))?;
    let was = val(w.child("w:trPr").and_then(|p| p.child(name)))
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);
    if was == columns {
        return Ok(trpr.to_string());
    }
    if w.child("w:trPr").is_none() {
        // (after the exceptions from the table's properties)
        w.children.push(Node::El(El::new("w:trPr")));
    }
    let p = w.child_mut("w:trPr").unwrap();
    p.remove_children(name);
    // its width is that of the columns
    p.remove_children(if name == "w:gridBefore" {
        "w:wBefore"
    } else {
        "w:wAfter"
    });
    if columns > 0 {
        p.children.insert(
            0,
            Node::El(El::new(name).with_attr("w:val", &columns.to_string())),
        );
    }
    Ok(w.elements().map(El::to_xml).collect())
}

/// What came after the last row or cell goes with it. None if there are none.
fn finish(items: &mut [Value], after: String) -> Option<()> {
    let last = items.last_mut()?;
    if !after.is_empty() {
        last["attrs"]["post"] = json!(after);
    }
    Some(())
}

/// All of a control but what is in it.
fn shell_of(sdt: &El) -> String {
    let mut e = sdt.clone();
    if let Some(c) = e.child_mut("w:sdtContent") {
        c.children.clear();
    }
    e.to_xml()
}

/// What to write before and after the content of a control.
fn halves(shell: &mut El) -> Result<(String, String)> {
    const HERE: &str = "<here/>";
    shell
        .child_mut("w:sdtContent")
        .context("a control without content")?
        .children = vec![Node::El(El::new("here"))];
    let x = shell.to_xml();
    let (a, b) = x.split_once(HERE).context("a control without content")?;
    Ok((a.to_string(), b.to_string()))
}

/// Declare at the root what elements further down declare for themselves: what is in
/// them can end up in elements that are written anew.
fn hoist(root: &mut El) {
    fn walk(e: &El, out: &mut Vec<(String, String)>) {
        for c in e.elements() {
            for (k, v) in &c.attrs {
                if k.starts_with("xmlns:") && !out.iter().any(|(o, _)| o == k) {
                    out.push((k.clone(), v.clone()));
                }
            }
            walk(c, out);
        }
    }
    let mut found = Vec::new();
    walk(root, &mut found);
    for (k, v) in found {
        if root.attr(&k).is_none() {
            root.set_attr(&k, &v);
        }
    }
}

fn marked(mut v: Value, marks: &[Value]) -> Value {
    if !marks.is_empty() {
        v["marks"] = json!(marks);
    }
    v
}

/// Can every child of this run be edited?
fn run_ok(r: &El) -> bool {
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

/// How many of these pieces are one field, from the run that begins it to the one
/// that ends it.
fn field_length(els: &[&El]) -> Option<usize> {
    let first = els.first().filter(|e| e.name == "w:r")?;
    let begin = first.elements().find(|e| e.name != "w:rPr")?;
    if begin.name != "w:fldChar" || begin.attr("w:fldCharType") != Some("begin") {
        return None;
    }
    let mut depth = 0;
    for (n, r) in els.iter().enumerate() {
        if matches!(
            r.name.as_str(),
            "w:proofErr" | "w:bookmarkStart" | "w:bookmarkEnd"
        ) {
            continue;
        }
        if r.name != "w:r" {
            return None;
        }
        let kids: Vec<&El> = r.elements().collect();
        for (k, c) in kids.iter().enumerate() {
            match (c.name.as_str(), c.attr("w:fldCharType")) {
                ("w:fldChar", Some("begin")) => depth += 1,
                ("w:fldChar", Some("end")) => {
                    depth -= 1;
                    if depth == 0 {
                        return (k + 1 == kids.len()).then_some(n + 1);
                    }
                }
                _ => {}
            }
        }
    }
    None
}

/// Fields that are one piece: form fields and page numbers. The text of others (a
/// table of contents, a reference) stays text.
fn field(els: &[&El], around: &Around) -> Option<Value> {
    let instr: String = els
        .iter()
        .flat_map(|r| r.elements())
        .take_while(|c| c.attr("w:fldCharType") != Some("separate"))
        .filter(|c| c.name == "w:instrText")
        .map(|c| c.text())
        .collect();
    let name = instr.split_whitespace().next()?.to_uppercase();
    match name.as_str() {
        "FORMTEXT" | "FORMCHECKBOX" | "FORMDROPDOWN" => control(els, around),
        "PAGE" | "NUMPAGES" | "SECTIONPAGES" => {
            let xml: String = els.iter().map(|e| e.to_xml()).collect();
            let label: String = els.iter().map(|e| e.visible_text()).collect();
            let v = json!({"type": "raw", "attrs": {"xml": xml, "label": label, "kind": "field", "instr": name}});
            Some(marked(v, &look_of(els, around)))
        }
        _ => None,
    }
}

/// The formatting of a piece made of several runs: that of the first one that has any.
fn look_of(els: &[&El], around: &Around) -> Vec<Value> {
    fn first(e: &El) -> Option<&El> {
        e.elements().find_map(|c| {
            if c.name == "w:rPr" {
                Some(c)
            } else if c.name == "w:sdtPr" {
                None
            } else {
                first(c)
            }
        })
    }
    let mut marks = rpr_marks(els.iter().find_map(|e| first(e)));
    marks.extend(around.iter().cloned());
    marks
}

fn control(els: &[&El], around: &Around) -> Option<Value> {
    let mut a = controls::read(els)?;
    let mut info = a.as_object_mut()?.clone();
    let take = |info: &mut Map<String, Value>, k: &str| info.remove(k).unwrap_or(Value::Null);
    let v = json!({"type": "control", "attrs": {
        "xml": take(&mut info, "xml"), "kind": take(&mut info, "kind"), "label": take(&mut info, "label"),
        "empty": take(&mut info, "empty"), "info": info,
    }});
    Some(marked(v, &look_of(els, around)))
}

/// What a character of a symbol font looks like, for the ones forms and lists use.
pub(crate) fn symbol(e: &El) -> &'static str {
    let code = e
        .attr("w:char")
        .and_then(|c| u32::from_str_radix(c, 16).ok())
        .unwrap_or(0);
    symbol_in(e.attr("w:font").unwrap_or_default(), code & 0xff).unwrap_or("▯")
}

fn symbol_in(font: &str, code: u32) -> Option<&'static str> {
    Some(match (font, code) {
        ("Wingdings", 0x6F | 0x71 | 0xA8) | ("Wingdings 2", 0x2A | 0x30 | 0xA3) => "☐",
        ("Wingdings", 0xFE | 0x52) | ("Wingdings 2", 0x52) => "☑",
        ("Wingdings", 0xFD | 0x78 | 0x53) | ("Wingdings 2", 0x51 | 0x53) => "☒",
        ("Wingdings", 0xFC) | ("Wingdings 2", 0x50) => "✓",
        ("Wingdings", 0xFB) | ("Wingdings 2", 0x4F) => "✗",
        ("Wingdings", 0xE0) => "→",
        ("Wingdings", 0xDF) => "←",
        ("Wingdings", 0xE8) => "➔",
        ("Wingdings", 0x6C) => "●",
        ("Wingdings", 0x6E) => "■",
        ("Wingdings", 0xA7) => "▪",
        ("Wingdings", 0x75) => "◆",
        ("Wingdings", 0x76) => "❖",
        ("Wingdings", 0xD8) => "➢",
        ("Wingdings", 0x4A) => "☺",
        ("Wingdings", 0x4C) => "☹",
        ("Wingdings", 0x28) => "☎",
        ("Wingdings", 0x2A) => "✉",
        ("Symbol", 0xB7) => "•",
        ("Symbol", 0xB0) => "°",
        ("Symbol", 0xB1) => "±",
        ("Symbol", 0xB4) => "×",
        ("Symbol", 0xB8) => "÷",
        ("Symbol", 0xA3) => "≤",
        ("Symbol", 0xB3) => "≥",
        ("Symbol", 0xB9) => "≠",
        ("Symbol", 0xBB) => "≈",
        ("Symbol", 0xAE) => "→",
        ("Symbol", 0x61) => "α",
        ("Symbol", 0x62) => "β",
        ("Symbol", 0x67) => "γ",
        ("Symbol", 0x64) => "δ",
        ("Symbol", 0x6D) => "μ",
        ("Symbol", 0x70) => "π",
        ("Symbol", 0x73) => "σ",
        ("Symbol", 0x57) => "Ω",
        ("Symbol", 0xD4) => "™",
        _ => return None,
    })
}

fn raw_block(el: &El) -> Value {
    json!({"type": "raw_block", "attrs": {
        "xml": el.to_xml(), "label": short(&el.visible_text()), "kind": raw_kind(&el.name),
    }})
}

fn raw_inline(el: &El, around: &Around) -> Value {
    let mut kind = raw_kind(&el.name);
    let mut instr = None;
    let mut label = short(&el.visible_text());
    if kind == "change" {
        // what was deleted, all of it
        label = said(el);
    } else if el.name == "w:fldSimple" {
        let i = el.attr("w:instr").unwrap_or_default();
        instr = i.split_whitespace().next().map(str::to_uppercase);
        label = el.visible_text();
    } else if el.name == "w:r" && el.child("w:sym").is_some() {
        kind = "symbol";
        label = said(el);
    } else if let Some((r, k)) = [
        ("w:footnoteReference", "foot"),
        ("w:endnoteReference", "end"),
    ]
    .iter()
    .find_map(|(n, k)| Some((el.child(n)?, k)))
    {
        // the number of a note; `own` if there is another mark in its place
        kind = "note";
        let own = if r.attr("w:customMarkFollows").is_some_and(|v| v != "0") {
            ":own"
        } else {
            ""
        };
        instr = Some(format!("{k}:{}{own}", r.attr("w:id").unwrap_or_default()));
        label = said(el);
    } else if el.child("w:footnoteRef").is_some() || el.child("w:endnoteRef").is_some() {
        kind = "note";
        instr = Some("self".to_string());
    } else if let Some(t) = el.child("w:ptab") {
        // a tab to the left, the middle or the right of the page
        kind = "place";
        instr = t.attr("w:alignment").map(str::to_string);
    } else if !label.is_empty() && el.find("w:txbxContent").is_some() {
        // the texts of several boxes do not run together
        label.push(' ');
    }
    let v = json!({"type": "raw", "attrs": {
        "xml": el.to_xml(), "label": label, "kind": kind, "instr": instr,
    }});
    let look = if matches!(kind, "field" | "symbol" | "note") {
        look_of(&[el], around)
    } else {
        around.clone()
    };
    marked(v, &look)
}

/// All the text in an element, deleted text and symbols too.
fn said(e: &El) -> String {
    let mut s = String::new();
    for c in e.elements() {
        match c.name.as_str() {
            "w:t" | "w:delText" | "m:t" => s.push_str(&c.text()),
            "w:tab" => s.push('\t'),
            "w:br" | "w:cr" => s.push(' '),
            "w:sym" => s.push_str(symbol(c)),
            "w:instrText" | "w:delInstrText" => {}
            _ => s.push_str(&said(c)),
        }
    }
    s
}

fn raw_kind(name: &str) -> &'static str {
    match name {
        "w:bookmarkStart"
        | "w:bookmarkEnd"
        | "w:commentRangeStart"
        | "w:commentRangeEnd"
        | "w:moveFromRangeStart"
        | "w:moveFromRangeEnd"
        | "w:moveToRangeStart"
        | "w:moveToRangeEnd"
        | "w:permStart"
        | "w:permEnd" => "marker",
        "w:del" | "w:moveFrom" => "change",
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

fn level_json(l: &El) -> Value {
    let ind = l.child("w:pPr").and_then(|p| p.child("w:ind"));
    let n = |k: &str| {
        ind.and_then(|i| i.attr(k))
            .and_then(|v| v.parse::<i64>().ok())
    };
    let mut text = val(l.child("w:lvlText")).unwrap_or_default();
    let rpr = l.child("w:rPr");
    let font = rpr
        .and_then(|r| r.child("w:rFonts"))
        .and_then(|f| f.attr("w:ascii").or_else(|| f.attr("w:hAnsi")))
        .unwrap_or_default();
    // Bullets of symbol fonts live in the private use area; show what they look like.
    let private = |c: char| ('\u{F000}'..='\u{F0FF}').contains(&c);
    let symbols = font == "Symbol" || font.starts_with("Wingdings");
    if text.chars().any(private) || symbols && text.chars().count() == 1 {
        let code = text.chars().next().map_or(0, |c| c as u32 & 0xff);
        text = symbol_in(font, code).unwrap_or("•").to_string();
    }
    // its own look, but for the font of a symbol
    let mut marks = rpr_marks(rpr);
    if symbols || font == "Courier New" {
        marks.retain(|m| m["type"] != "font");
    }
    json!({
        "marks": marks, "gap": val(l.child("w:suff")), "align": val(l.child("w:lvlJc")),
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
    right: Option<i64>,
    under: Option<String>,
    strike: Option<bool>,
    vert: Option<String>,
    /// letters are moved together from this size on (in half points; 0: never), and
    /// some are joined
    kern: Option<i64>,
    liga: Option<bool>,
    /// small capitals, and more room between letters
    small: Option<bool>,
    gap: Option<i64>,
    /// hidden text
    vanish: Option<bool>,
    /// how it goes with page breaks (see `flow_of`), its tab stops, lines and shading
    flow: Map<String, Value>,
    tabs: Vec<Value>,
    frame: Option<String>,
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
            "right": self.right, "under": self.under, "strike": self.strike, "vert": self.vert,
            "kern": self.kern, "liga": self.liga, "small": self.small, "gap": self.gap,
            "vanish": self.vanish,
            "flow": self.flow, "tabs": self.tabs, "box": self.frame,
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

const TABLE_GRID: &str = "TableGrid";
const TABLE_GRID_STYLE: &str = r#"<w:style w:type="table" w:styleId="TableGrid"><w:name w:val="Table Grid"/><w:basedOn w:val="TableNormal"/><w:uiPriority w:val="39"/><w:pPr><w:spacing w:after="0" w:line="240" w:lineRule="auto"/></w:pPr><w:tblPr><w:tblBorders><w:top w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:left w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:bottom w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:right w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:insideH w:val="single" w:sz="4" w:space="0" w:color="auto"/><w:insideV w:val="single" w:sz="4" w:space="0" w:color="auto"/></w:tblBorders></w:tblPr></w:style>"#;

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
        TABLE_GRID => TABLE_GRID_STYLE,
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

/// What the text uses, over all parts.
#[derive(Default)]
struct Used {
    styles: BTreeSet<String>,
    nums: BTreeSet<String>,
    /// parts with pictures
    media: BTreeSet<String>,
    pic_id: i64,
}

struct Writer<'a> {
    /// the part that is written, and how pictures in it are named
    dir: &'a str,
    key: &'a str,
    rels: &'a mut Rels,
    pictures: &'a HashMap<String, String>,
    used: &'a mut Used,
    used_rids: BTreeSet<String>,
    /// controls that were written already (a copy must not have the same number)
    wrapped: BTreeSet<i64>,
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

impl<'a> Writer<'a> {
    fn new(
        part: &'a str,
        rels: &'a mut Rels,
        pictures: &'a HashMap<String, String>,
        used: &'a mut Used,
    ) -> Writer<'a> {
        Writer {
            dir: dir_of(part),
            key: part,
            rels,
            pictures,
            used,
            used_rids: BTreeSet::new(),
            wrapped: BTreeSet::new(),
        }
    }

    /// A document's blocks, at least one paragraph.
    fn blocks(&mut self, doc: &Value) -> Result<String> {
        let mut out = String::with_capacity(64 * 1024);
        for b in doc["content"].as_array().into_iter().flatten() {
            self.block(b, &mut out)?;
        }
        if out.is_empty() {
            out.push_str("<w:p/>");
        }
        Ok(out)
    }

    /// Rows or cells, with the controls that are around them.
    fn members(
        &mut self,
        items: &Value,
        out: &mut String,
        each: impl Fn(&mut Self, &Value, &mut String) -> Result<()>,
    ) -> Result<()> {
        let mut open: Vec<(i64, String)> = Vec::new(); // with what ends them
        let none = Vec::new();
        for it in items.as_array().unwrap_or(&none) {
            let a = &it["attrs"];
            let want: Vec<(i64, &str)> = a["wrap"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|w| Some((w["id"].as_i64()?, w["shell"].as_str()?)))
                .collect();
            let same = open
                .iter()
                .zip(&want)
                .take_while(|(o, w)| o.0 == w.0)
                .count();
            while open.len() > same {
                out.push_str(&open.pop().unwrap().1);
            }
            for (id, shell) in &want[same..] {
                let mut e = xml::parse_fragment(shell)?;
                if !self.wrapped.insert(*id)
                    && let Some(p) = e.child_mut("w:sdtPr")
                {
                    p.remove_children("w:id");
                }
                let (start, end) = halves(&mut e)?;
                out.push_str(&start);
                open.push((*id, end));
            }
            out.push_str(a["pre"].as_str().unwrap_or(""));
            each(self, it, out)?;
            if let Some(post) = a["post"].as_str() {
                // what came after the last one came after its controls
                while let Some((_, end)) = open.pop() {
                    out.push_str(&end);
                }
                out.push_str(post);
            }
        }
        while let Some((_, end)) = open.pop() {
            out.push_str(&end);
        }
        Ok(())
    }

    fn holder(&mut self, b: &Value, out: &mut String) -> Result<()> {
        let mut shell = xml::parse_fragment(b["attrs"]["shell"].as_str().unwrap_or(""))?;
        let mut inner = String::new();
        for c in b["content"].as_array().into_iter().flatten() {
            self.block(c, &mut inner)?;
        }
        // the hint "click here to enter text" was typed over
        if let Some(hint) = b["attrs"]["hint"].as_str() {
            let mut now = xml::parse_fragment(&format!("<x>{inner}</x>"))?;
            if now.visible_text() != hint {
                if let Some(p) = shell.child_mut("w:sdtPr") {
                    p.remove_children("w:showingPlcHdr");
                }
                drop_hint_look(&mut now);
                inner = now.elements().map(El::to_xml).collect();
            }
        }
        let (start, end) = halves(&mut shell)?;
        out.push_str(&start);
        out.push_str(&inner);
        out.push_str(&end);
        Ok(())
    }

    fn block(&mut self, b: &Value, out: &mut String) -> Result<()> {
        match b["type"].as_str().unwrap_or("") {
            "paragraph" => match self.lifted(b, "block")? {
                Some(((start, end), p)) => {
                    out.push_str(&start);
                    out.push_str(&p);
                    out.push_str(&end);
                    Ok(())
                }
                None => self.paragraph(b, out),
            },
            "sdt" => self.holder(b, out),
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
            self.used.styles.insert(s.to_string());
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
            self.used.nums.insert(id.clone());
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
        if a["sect"].is_object()
            && let Some(s) = el.child_mut("w:sectPr")
        {
            section::apply(s, &a["sect"]);
        }
        sort_children(&mut el, PPR_ORDER);
        Ok(if el.children.is_empty() {
            String::new()
        } else {
            el.to_xml()
        })
    }

    /// A paragraph that is all one control which belongs around it (see
    /// `Reader::lifted`): what goes before and after it, and the paragraph.
    #[allow(clippy::type_complexity)]
    fn lifted(&mut self, p: &Value, up: &str) -> Result<Option<((String, String), String)>> {
        let c = match p["content"].as_array().map(Vec::as_slice) {
            Some([c]) if c["type"] == "control" && c["attrs"]["up"] == up => c,
            _ => return Ok(None),
        };
        let xml = self.styled(c)?;
        let mut sdt = xml::parse_fragment(&xml)?;
        let Some(content) = sdt.child("w:sdtContent") else {
            return Ok(None);
        };
        let runs: String = content.elements().map(El::to_xml).collect();
        let ppr = self.ppr(&p["attrs"])?;
        Ok(Some((halves(&mut sdt)?, format!("<w:p>{ppr}{runs}</w:p>"))))
    }

    /// The XML of a control or a field, in the look the editor gave it.
    fn styled(&self, it: &Value) -> Result<String> {
        let x = it["attrs"]["xml"].as_str().unwrap_or("");
        let marks = own_marks(it);
        let mut w = xml::parse_fragment(&format!("<x>{x}</x>"))?;
        let was = look_of(&w.elements().collect::<Vec<_>>(), &Vec::new());
        let key = |l: &[Value]| -> BTreeMap<String, Value> {
            l.iter()
                .map(|m| (m["type"].to_string(), json!(m["attrs"].as_object())))
                .collect()
        };
        if key(&marks) == key(&was) {
            return Ok(x.to_string());
        }
        let rpr = self.rpr(&marks)?;
        let new = if rpr.is_empty() {
            None
        } else {
            Some(xml::parse_fragment(&rpr)?)
        };
        restyle(&mut w, new.as_ref());
        Ok(w.elements().map(El::to_xml).collect())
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
                    self.changes(&items[i..j], out)?;
                    out.push_str("</w:hyperlink>");
                }
                None => self.changes(&items[i..j], out)?,
            }
            i = j;
        }
        Ok(())
    }

    /// Text, with tracked insertions around what is in one.
    fn changes(&mut self, items: &[Value], out: &mut String) -> Result<()> {
        let change = |v: &Value| {
            v["marks"]
                .as_array()
                .and_then(|m| mark(m, "change").cloned())
        };
        let mut i = 0;
        while i < items.len() {
            let c = change(&items[i]);
            let mut j = i + 1;
            while j < items.len() && change(&items[j]) == c {
                j += 1;
            }
            match c {
                Some(c) => {
                    let tag = c["attrs"]["tag"]
                        .as_str()
                        .filter(|t| matches!(*t, "w:ins" | "w:moveTo"));
                    let mut e = El::new(tag.unwrap_or("w:ins"));
                    e.attrs = map_attrs(&c["attrs"]["map"]);
                    let mut inner = String::new();
                    self.runs(&items[i..j], &mut inner)?;
                    write_root(&e, &inner, out);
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
        let marks_of = own_marks;
        let mut k = 0;
        while k < items.len() {
            let it = &items[k];
            match it["type"].as_str().unwrap_or("") {
                "raw" if !matches!(it["attrs"]["kind"].as_str(), Some("field" | "symbol")) => {
                    out.push_str(it["attrs"]["xml"].as_str().unwrap_or(""));
                    k += 1;
                }
                "raw" | "control" => {
                    out.push_str(&self.styled(it)?);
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
                                        run_text(line, &mut body);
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

    /// The id this part has for a picture, and whether the picture comes from another
    /// part of the file (then it gets one here).
    fn picture_id(&mut self, given: &str) -> (String, bool) {
        let (key, id) = given.rsplit_once('#').unwrap_or(("", given));
        let Some(part) = self.pictures.get(given) else {
            return (id.to_string(), false);
        };
        self.used.media.insert(part.clone());
        let foreign = key != self.key;
        let rid = if foreign {
            let target = match part.strip_prefix(&format!("{}/", self.dir)) {
                Some(t) => t.to_string(),
                None => format!("/{part}"),
            };
            self.rels.add("image", &target, false)
        } else {
            id.to_string()
        };
        self.used_rids.insert(rid.clone());
        (rid, foreign)
    }

    fn drawing(&mut self, a: &Value) -> Result<String> {
        let cx = a["cx"].as_i64().unwrap_or(914400);
        let cy = a["cy"].as_i64().unwrap_or(914400);
        let (rid, foreign) = self.picture_id(a["rid"].as_str().unwrap_or(""));
        self.used.pic_id += 1;
        let id = 1000 + self.used.pic_id;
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
            if foreign {
                set_picture(&mut d, &rid);
            }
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
            None => {
                // what Word gives a new table
                self.used.styles.insert(TABLE_GRID.to_string());
                out.push_str("<w:tblPr><w:tblStyle w:val=\"TableGrid\"/><w:tblW w:w=\"0\" w:type=\"auto\"/><w:tblLook w:val=\"04A0\" w:firstRow=\"1\" w:lastRow=\"0\" w:firstColumn=\"1\" w:lastColumn=\"0\" w:noHBand=\"0\" w:noVBand=\"1\"/></w:tblPr>");
            }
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
        self.members(&t["content"], out, |w, r, out| w.row(r, &grid, out))?;
        out.push_str("</w:tbl>");
        Ok(())
    }

    fn row(&mut self, r: &Value, grid: &[i64], out: &mut String) -> Result<()> {
        out.push_str("<w:tr>");
        let span = |c: &Value| c["attrs"]["colspan"].as_i64().unwrap_or(1).max(1);
        let mut cells = r["content"].as_array().cloned().unwrap_or_default();
        let mut trpr = r["attrs"]["trpr"].as_str().unwrap_or("").to_string();
        let mut before = 0;
        if cells.iter().any(|c| !is_no_cell(c)) {
            while cells.first().is_some_and(is_no_cell) {
                before += span(&cells.remove(0));
            }
            let mut after = 0;
            while cells.last().is_some_and(is_no_cell) {
                let c = cells.pop().unwrap();
                after += if c["attrs"]["skip"] == "short" {
                    0
                } else {
                    span(&c)
                };
            }
            trpr = with_gap(&trpr, "w:gridBefore", before)?;
            trpr = with_gap(&trpr, "w:gridAfter", after)?;
        }
        out.push_str(&trpr);
        let col = Cell::new(before as usize);
        self.members(&Value::Array(cells), out, |w, c, out| {
            let ca = &c["attrs"];
            let span = ca["colspan"].as_i64().unwrap_or(1).max(1);
            let width: i64 = grid.iter().skip(col.get()).take(span as usize).sum();
            col.set(col.get() + span as usize);
            w.cell(c, span, width, out)
        })?;
        out.push_str("</w:tr>");
        Ok(())
    }

    fn cell(&mut self, c: &Value, span: i64, width: i64, out: &mut String) -> Result<()> {
        let mut tcpr = match c["attrs"]["tcpr"].as_str().filter(|s| !s.is_empty()) {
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
        let blocks = c["content"].as_array().map(Vec::as_slice).unwrap_or(&[]);
        // a control that belongs around the cell
        let head = match blocks {
            [p] if p["type"] == "paragraph" => self.lifted(p, "cell")?,
            _ => None,
        };
        let mut inner = tcpr.to_xml();
        match &head {
            Some((_, p)) => inner.push_str(p),
            None => {
                for b in blocks {
                    self.block(b, &mut inner)?;
                }
                // a cell has at least a paragraph, and does not end with a table
                let table = |b: &Value| {
                    b["type"] == "table"
                        || b["attrs"]["xml"]
                            .as_str()
                            .is_some_and(|x| x.starts_with("<w:tbl"))
                };
                let text = |b: &Value| b["type"] == "paragraph" || b["type"] == "sdt";
                if !blocks.iter().any(text) || blocks.last().is_some_and(table) {
                    inner.push_str("<w:p/>");
                }
            }
        }
        let ((start, end), _) = head.unwrap_or_default();
        out.push_str(&format!("{start}<w:tc>{inner}</w:tc>{end}"));
        Ok(())
    }
}

/// The marks of a piece that are its own formatting, not what it is in.
fn own_marks(v: &Value) -> Vec<Value> {
    v["marks"]
        .as_array()
        .map(|m| {
            m.iter()
                .filter(|m| m["type"] != "link" && m["type"] != "change")
                .cloned()
                .collect()
        })
        .unwrap_or_default()
}

/// Give every run in here this formatting.
fn restyle(e: &mut El, rpr: Option<&El>) {
    if e.name == "w:sdtPr" {
        return;
    }
    if e.name == "w:r" {
        e.remove_children("w:rPr");
        if let Some(p) = rpr {
            e.children.insert(0, Node::El(p.clone()));
        }
        return;
    }
    for c in e.children.iter_mut() {
        if let Node::El(c) = c {
            restyle(c, rpr);
        }
    }
}

/// Take the grey of a hint off what was typed in its place.
fn drop_hint_look(e: &mut El) {
    if e.name == "w:rPr" {
        e.children.retain(
            |n| !matches!(n, Node::El(c) if c.name == "w:rStyle" && c.attr("w:val").is_some_and(|v| v.eq_ignore_ascii_case("PlaceholderText"))),
        );
        return;
    }
    for c in e.children.iter_mut() {
        if let Node::El(c) = c {
            drop_hint_look(c);
        }
    }
}

/// Point a drawing at its picture by another id, without the links and other
/// versions of the picture it had, whose ids are not known here.
fn set_picture(e: &mut El, rid: &str) {
    if e.name == "a:blip" {
        e.attrs.retain(|(k, _)| !k.starts_with("r:"));
        e.set_attr("r:embed", rid);
        e.remove_children("a:extLst");
    }
    e.children.retain(
        |n| !matches!(n, Node::El(c) if matches!(c.name.as_str(), "a:hlinkClick" | "a:hlinkHover")),
    );
    for c in e.children.iter_mut() {
        if let Node::El(c) = c {
            set_picture(c, rid);
        }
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

    /// A blank document with this in its body, and more parts: name, content, and the
    /// kind of relationship to it.
    fn file(body: &str, more: &[(&str, &str, &str)]) -> Vec<u8> {
        let d = WordDoc::blank().unwrap();
        let x = String::from_utf8(d.pkg.read("word/document.xml").unwrap()).unwrap();
        let (a, z) = (x.find("<w:body>").unwrap(), x.find("</w:body>").unwrap());
        let x = format!("{}<w:body>{body}{}", &x[..a], &x[z..]);
        let x = x.replace("<w:document ", "<w:document xmlns:w14=\"w14\" ");
        let mut rels = d.rels.clone();
        let mut added = Vec::new();
        for (name, content, typ) in more {
            rels.add(typ, name, false);
            let root = if *typ == "header" { "w:hdr" } else { "w:ftr" };
            let content = if content.starts_with('<') && matches!(*typ, "header" | "footer") {
                format!("<{root} xmlns:w=\"{W_NS}\" xmlns:r=\"{R_NS}\">{content}</{root}>")
            } else {
                content.to_string()
            };
            added.push((format!("word/{name}"), content.into_bytes()));
        }
        let changed = HashMap::from([
            ("word/document.xml".to_string(), x.into_bytes()),
            (
                "word/_rels/document.xml.rels".to_string(),
                rels.to_bytes_without(&BTreeSet::new()),
            ),
        ]);
        d.pkg.to_bytes_with(&changed, &added).unwrap()
    }
    fn part(bytes: &[u8], name: &str) -> String {
        let p = Package::from_bytes(bytes.to_vec()).unwrap();
        String::from_utf8(p.read(name).unwrap()).unwrap()
    }
    fn p(text: &str) -> String {
        format!("<w:p><w:r><w:t xml:space=\"preserve\">{text}</w:t></w:r></w:p>")
    }

    #[test]
    fn controls_around_rows_cells_and_paragraphs_stay() {
        let sdt = |id: u32, pr: &str, inner: &str| {
            format!(
                "<w:sdt xmlns:q=\"q\"><w:sdtPr><w:id w:val=\"{id}\"/>{pr}</w:sdtPr><w:sdtContent>{inner}</w:sdtContent></w:sdt>"
            )
        };
        let cell = |inner: &str| {
            format!("<w:tc><w:tcPr><w:tcW w:w=\"4500\" w:type=\"dxa\"/></w:tcPr>{inner}</w:tc>")
        };
        let row = |inner: &str| format!("<w:tr>{inner}</w:tr>");
        let hint = "<w:p><w:r><w:rPr><w:rStyle w:val=\"PlaceholderText\"/></w:rPr><w:t xml:space=\"preserve\">Click here</w:t></w:r></w:p>";
        let table = format!(
            "<w:tbl><w:tblPr><w:tblW w:w=\"0\" w:type=\"auto\"/></w:tblPr><w:tblGrid><w:gridCol w:w=\"4500\"/><w:gridCol w:w=\"4500\"/></w:tblGrid><w:bookmarkStart w:id=\"3\" w:name=\"b\"/>{}{}<w:bookmarkEnd w:id=\"3\"/></w:tbl>",
            row(&(cell(&p("Name")) + &sdt(1, "<w:showingPlcHdr/><w:text/>", &cell(hint)))),
            sdt(
                2,
                "",
                &(row(&(cell(&p("a")) + &cell(&p("b")))) + &row(&(cell(&p("c")) + &cell(&p("d")))))
            ),
        );
        let body = [
            table.clone(),
            sdt(4, "<w:showingPlcHdr/>", hint),
            sdt(5, "<w:date/>", &p("today")),
            p("end"),
            "<w:sectPr/>".into(),
        ]
        .concat();
        let bytes = file(&body, &[]);
        let mut d = WordDoc::open(bytes).unwrap();
        let m = d.model().unwrap();
        // the cell to fill in is a control in a paragraph
        let c = &m["doc"]["content"][0]["content"][0]["content"][1]["content"][0]["content"][0];
        assert_eq!(
            (
                c["type"].as_str(),
                c["attrs"]["kind"].as_str(),
                c["attrs"]["empty"].as_bool()
            ),
            (Some("control"), Some("text"), Some(true)),
            "{c}"
        );
        assert_eq!(m["doc"]["content"][1]["type"], "sdt");
        assert_eq!(
            m["doc"]["content"][2]["content"][0]["attrs"]["kind"],
            "date"
        );
        // saved as it is, it is what it was
        let x = part(&d.save(&m["doc"]).unwrap(), "word/document.xml");
        assert!(
            x.contains(
                &format!("<w:body>{body}</w:body>").replace("<w:sectPr/>", "<w:sectPr></w:sectPr>")
            ) || x.contains(&format!("<w:body>{body}</w:body>")),
            "{x}\n{body}"
        );
        // filled in
        let mut j = m["doc"].clone();
        let new =
            controls::set(c["attrs"]["xml"].as_str().unwrap(), &json!({"text": "Tan"})).unwrap();
        let place = &mut j["content"][0]["content"][0]["content"][1]["content"][0]["content"][0];
        let up = place["attrs"]["up"].clone();
        *place = new;
        place["attrs"]["up"] = up;
        j["content"][1]["content"][0]["content"] = json!([{"type": "text", "text": "typed", "marks": [{"type": "rprx", "attrs": {"xml": "<w:rStyle w:val=\"PlaceholderText\"/>"}}]}]);
        // and a row of the repeated part moved out of it, before the first
        let moved = j["content"][0]["content"].as_array_mut().unwrap().remove(1);
        j["content"][0]["content"]
            .as_array_mut()
            .unwrap()
            .insert(0, moved);
        let x = part(&d.save(&j).unwrap(), "word/document.xml");
        assert!(
            x.contains("<w:text/></w:sdtPr><w:sdtContent><w:tc>")
                && x.contains(">Tan</w:t></w:r></w:p></w:tc></w:sdtContent></w:sdt></w:tr>"),
            "{x}"
        );
        assert!(
            !x.contains("showingPlcHdr") && !x.contains("PlaceholderText"),
            "{x}"
        );
        assert_eq!(x.matches("<w:id w:val=\"2\"/>").count(), 1, "{x}");
        assert_eq!(x.matches("<w:sdt ").count(), x.matches("</w:sdt>").count());
        assert_eq!(x.matches("<w:sdt ").count(), 5, "{x}");
        xml::parse(x.as_bytes()).unwrap();
    }

    #[test]
    fn headers_page_setup_and_a_picture_that_moves() {
        let sect =
            |r: &str| format!("<w:sectPr>{r}<w:pgSz w:w=\"11906\" w:h=\"16838\"/></w:sectPr>");
        let body = format!(
            "<w:p><w:pPr>{}</w:pPr></w:p>{}{}",
            sect("<w:headerReference w:type=\"default\" r:id=\"rId2\"/>"),
            p("two"),
            sect("")
        );
        let page = "<w:p><w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText> PAGE </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:t>1</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r></w:p>";
        let mut d = WordDoc::open(file(&body, &[("header1.xml", page, "header")])).unwrap();
        let m = d.model().unwrap();
        // the second section has the header of the first
        assert_eq!(m["page"]["refs"]["header"]["default"], "word/header1.xml");
        assert_eq!(
            m["doc"]["content"][0]["attrs"]["sect"]["refs"]["header"]["default"],
            "word/header1.xml"
        );
        let f = &m["parts"]["word/header1.xml"]["content"][0]["content"][0];
        assert_eq!(
            (f["attrs"]["instr"].as_str(), f["attrs"]["label"].as_str()),
            (Some("PAGE"), Some("1"))
        );
        // landscape from here on, a picture in the header, and a footer
        let rid = d.add_image(vec![1, 2, 3], "png");
        let mut j = m["doc"].clone();
        for page in ["one", "all"] {
            let mut sheet = m["page"].clone();
            (sheet["w"], sheet["h"]) = (json!(16838), json!(11906));
            if page == "one" {
                j["content"][0]["attrs"]["sect"] = sheet;
            } else {
                j["page"] = sheet;
            }
        }
        let mut head = m["parts"]["word/header1.xml"].clone();
        head["content"][0]["content"]
            .as_array_mut()
            .unwrap()
            .push(json!({"type": "image", "attrs": {"rid": rid, "cx": 9525, "cy": 9525}}));
        j["parts"] = json!({"word/header1.xml": head, "new:footer": {"type": "doc", "content": [{"type": "paragraph", "attrs": {}, "content": [{"type": "text", "text": "page"}]}]}});
        for _ in 0..2 {
            let b = d.save(&j).unwrap();
            let x = part(&b, "word/document.xml");
            assert_eq!(x.matches("w:orient=\"landscape\"").count(), 2, "{x}");
            // the first section has the new footer, the second takes it over
            assert_eq!(x.matches("w:footerReference").count(), 1);
            assert!(x.find("w:footerReference") < x.find("two"), "{x}");
            assert!(part(&b, "word/header1.xml").contains("w:instrText> PAGE <"));
            assert!(part(&b, "word/_rels/header1.xml.rels").contains("media/offsed1.png"));
            assert!(!part(&b, "word/_rels/document.xml.rels").contains("media/offsed1.png"));
            assert!(part(&b, "word/footer1.xml").contains(">page</w:t>"));
            assert!(part(&b, "[Content_Types].xml").contains("/word/footer1.xml"));
            let again = WordDoc::open(b).unwrap();
            let m = again.model().unwrap();
            assert_eq!(m["page"]["refs"]["footer"]["default"], "word/footer1.xml");
            let pic = &m["parts"]["word/header1.xml"]["content"][0]["content"][1]["attrs"]["rid"];
            assert_eq!(again.media(pic.as_str().unwrap()).unwrap().0, [1, 2, 3]);
            // the same picture, put in the text
            let mut again = again;
            let mut j = m["doc"].clone();
            j["content"][1]["content"] =
                json!([m["parts"]["word/header1.xml"]["content"][0]["content"][1]]);
            let b = again.save(&j).unwrap();
            let m = WordDoc::open(b).unwrap();
            let rid = m.model().unwrap()["doc"]["content"][1]["content"][0]["attrs"]["rid"].clone();
            assert_eq!(m.media(rid.as_str().unwrap()).unwrap().0, [1, 2, 3]);
        }
    }

    #[test]
    fn rows_that_begin_later_or_end_earlier() {
        let row = |pr: &str, cells: &[(&str, i64)]| {
            let cells: String = cells
                .iter()
                .map(|(t, n)| format!("<w:tc><w:tcPr><w:tcW w:w=\"100\" w:type=\"dxa\"/><w:gridSpan w:val=\"{n}\"/></w:tcPr><w:p><w:r><w:t xml:space=\"preserve\">{t}</w:t></w:r></w:p></w:tc>"))
                .collect();
            format!("<w:tr>{pr}{cells}</w:tr>")
        };
        let gap = "<w:trPr><w:gridBefore w:val=\"1\"/><w:gridAfter w:val=\"2\"/><w:wBefore w:w=\"100\" w:type=\"dxa\"/></w:trPr>";
        let rows = [
            row("", &[("a", 2), ("b", 2)]),
            row(gap, &[("c", 2)]),
            row("", &[("d", 2)]),
        ]
        .concat();
        let body = format!(
            "<w:tbl><w:tblPr/><w:tblGrid>{}</w:tblGrid>{rows}</w:tbl><w:p/>",
            "<w:gridCol w:w=\"100\"/>".repeat(5)
        );
        let mut d = WordDoc::open(file(&body, &[])).unwrap();
        let mut m = d.model().unwrap();
        // every row has as many columns, so that nobody "repairs" the table
        let spans: Vec<Vec<i64>> = m["doc"]["content"][0]["content"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                let cells = r["content"].as_array().unwrap().iter();
                cells
                    .map(|c| c["attrs"]["colspan"].as_i64().unwrap())
                    .collect()
            })
            .collect();
        assert_eq!(spans, [vec![2, 2, 1], vec![1, 2, 2], vec![2, 3]]);
        let x = part(&d.save(&m["doc"]).unwrap(), "word/document.xml");
        assert_eq!(x.matches("<w:tc>").count(), 4, "{x}");
        assert!(x.contains(gap), "{x}");
        assert_eq!(x.matches("w:gridAfter").count(), 1, "{x}");
        // one more column before, and something typed where no cell was
        let cells = &mut m["doc"]["content"][0]["content"];
        cells[1]["content"][0]["attrs"]["colspan"] = json!(2);
        cells[2]["content"][1]["content"][0]["content"] = json!([{"type": "text", "text": "new"}]);
        let x = part(&d.save(&m["doc"]).unwrap(), "word/document.xml");
        assert!(
            x.contains("<w:trPr><w:gridBefore w:val=\"2\"/><w:gridAfter w:val=\"2\"/></w:trPr>"),
            "{x}"
        );
        assert!(
            x.contains(
                "<w:gridSpan w:val=\"3\"/></w:tcPr><w:p><w:r><w:t xml:space=\"preserve\">new"
            ),
            "{x}"
        );
    }

    #[test]
    fn empty_lines_and_old_check_boxes() {
        let body = [
            "<w:p><w:pPr><w:rPr><w:ins w:id=\"1\"/><w:b/><w:sz w:val=\"44\"/></w:rPr></w:pPr></w:p>",
            "<w:p><w:r><w:fldChar w:fldCharType=\"begin\"><w:ffData><w:checkBox><w:default w:val=\"0\"/></w:checkBox></w:ffData></w:fldChar></w:r><w:bookmarkStart w:id=\"1\" w:name=\"Check1\"/><w:r><w:instrText xml:space=\"preserve\"> FORMCHECKBOX </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r><w:bookmarkEnd w:id=\"1\"/><w:r><w:t xml:space=\"preserve\"> yes</w:t></w:r></w:p>",
        ]
        .concat();
        let mut d = WordDoc::open(file(&body, &[])).unwrap();
        let m = d.model().unwrap();
        let ps = &m["doc"]["content"];
        let marks = ps[0]["attrs"]["typed"].as_array().unwrap();
        assert_eq!(marks.len(), 2, "{marks:?}");
        assert_eq!(marks[1]["attrs"]["pt"], 22.0);
        let c = &ps[1]["content"][0];
        assert_eq!(
            (&c["type"], &c["attrs"]["kind"]),
            (&json!("control"), &json!("check"))
        );
        let x = part(&d.save(&m["doc"]).unwrap(), "word/document.xml");
        assert!(x.contains(&body), "{x}");
        let on =
            crate::docx::controls::set(c["attrs"]["xml"].as_str().unwrap(), &json!({"on": true}))
                .unwrap();
        assert_eq!(on["attrs"]["label"], "☒");
        assert!(
            on["attrs"]["xml"]
                .as_str()
                .unwrap()
                .contains("w:bookmarkStart")
        );
    }

    #[test]
    fn text_boxes_in_a_row_do_not_run_together() {
        let shape = |text: &str| {
            let text = format!("<w:txbxContent>{}</w:txbxContent>", p(text));
            format!(
                "<w:r><w:pict><v:shape xmlns:v=\"urn:v\"><v:textbox>{text}</v:textbox></v:shape></w:pict></w:r>"
            )
        };
        let body = format!("<w:p>{}{}</w:p>", shape("one"), shape("two"));
        let mut d = WordDoc::open(file(&body, &[])).unwrap();
        let m = d.model().unwrap();
        let shown = &m["doc"]["content"][0]["content"];
        let label = |i: usize| shown[i]["attrs"]["label"].as_str().unwrap();
        assert_eq!((label(0), label(1)), ("one ", "two "));
        let x = part(&d.save(&m["doc"]).unwrap(), "word/document.xml");
        assert!(x.contains(&body), "{x}");
    }

    #[test]
    fn notes_are_read() {
        let note = |k: &str, id: &str, more: &str, text: &str| {
            format!(
                "<w:{k} w:id=\"{id}\"{more}><w:p><w:r><w:{k}Ref/></w:r><w:r><w:t>{text}</w:t></w:r></w:p></w:{k}>"
            )
        };
        let part = |k: &str, inner: String| format!("<w:{k}s xmlns:w=\"{W_NS}\">{inner}</w:{k}s>");
        let foot = part(
            "footnote",
            note("footnote", "-1", " w:type=\"separator\"", "")
                + &note("footnote", "2", "", "About this"),
        );
        let end = part("endnote", note("endnote", "3", "", "At the end"));
        let body = "<w:p><w:r><w:t xml:space=\"preserve\">text</w:t></w:r><w:r><w:rPr><w:vertAlign w:val=\"superscript\"/></w:rPr><w:footnoteReference w:id=\"2\"/></w:r><w:r><w:endnoteReference w:customMarkFollows=\"1\" w:id=\"3\"/><w:t>*</w:t></w:r></w:p><w:sectPr><w:footnotePr><w:numFmt w:val=\"upperRoman\"/><w:numRestart w:val=\"eachPage\"/></w:footnotePr></w:sectPr>";
        let bytes = file(
            body,
            &[
                ("footnotes.xml", &foot, "footnotes"),
                ("endnotes.xml", &end, "endnotes"),
            ],
        );
        let mut d = WordDoc::open(bytes).unwrap();
        let m = d.model().unwrap();
        let p = &m["doc"]["content"][0]["content"];
        assert_eq!(
            (&p[1]["attrs"]["kind"], &p[1]["attrs"]["instr"]),
            (&json!("note"), &json!("foot:2"))
        );
        assert_eq!(
            (&p[2]["attrs"]["label"], &p[2]["attrs"]["instr"]),
            (&json!("*"), &json!("end:3:own"))
        );
        let foot = &m["notes"]["foot"];
        assert_eq!(
            (&foot["fmt"], &foot["restart"]),
            (&json!("upperRoman"), &json!("eachPage"))
        );
        assert_eq!(foot["texts"].as_object().unwrap().len(), 1);
        assert_eq!(
            foot["texts"]["2"]["content"][0]["content"][1]["text"],
            "About this"
        );
        assert_eq!(
            m["notes"]["end"]["texts"]["3"]["content"][0]["content"][0]["attrs"]["instr"],
            "self"
        );
        let x = super::tests::part(&d.save(&m["doc"]).unwrap(), "word/document.xml");
        assert!(x.contains(body.split("<w:sectPr>").next().unwrap()), "{x}");
    }

    #[test]
    fn hyphens_stay_what_they_are() {
        let body = "<w:p><w:r><w:t xml:space=\"preserve\">a</w:t><w:softHyphen/><w:t xml:space=\"preserve\">b</w:t><w:noBreakHyphen/></w:r></w:p>";
        let mut d = WordDoc::open(file(body, &[])).unwrap();
        let m = d.model().unwrap();
        assert_eq!(texts(&m), ["a\u{ad}b\u{2011}"]);
        let x = part(&d.save(&m["doc"]).unwrap(), "word/document.xml");
        assert!(x.contains(body), "{x}");
    }

    #[test]
    fn links_with_fields_and_tracked_text_can_be_edited() {
        let entry = "<w:hyperlink w:anchor=\"_Toc1\" w:history=\"1\"><w:r><w:t xml:space=\"preserve\">One</w:t></w:r><w:r><w:tab/></w:r><w:r><w:fldChar w:fldCharType=\"begin\"/></w:r><w:r><w:instrText> PAGEREF _Toc1 </w:instrText></w:r><w:r><w:fldChar w:fldCharType=\"separate\"/></w:r><w:r><w:t xml:space=\"preserve\">3</w:t></w:r><w:r><w:fldChar w:fldCharType=\"end\"/></w:r></w:hyperlink>";
        let ins = "<w:ins w:author=\"A\" w:id=\"7\"><w:r><w:rPr><w:b/></w:rPr><w:t xml:space=\"preserve\">new </w:t></w:r></w:ins>";
        let del = format!(
            "<w:del w:id=\"8\"><w:r><w:delText>{}</w:delText></w:r></w:del>",
            "old ".repeat(60)
        );
        let body = format!("<w:p>{entry}</w:p><w:p>{ins}{del}</w:p><w:sectPr/>");
        let mut d = WordDoc::open(file(&body, &[])).unwrap();
        let m = d.model().unwrap();
        let toc = m["doc"]["content"][0]["content"].as_array().unwrap();
        assert_eq!(
            toc.iter()
                .filter_map(|i| i["text"].as_str())
                .collect::<String>(),
            "One3"
        );
        assert!(toc.iter().all(|i| {
            i["marks"]
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["type"] == "link")
        }));
        assert_eq!(m["doc"]["content"][1]["content"][0]["text"], "new ");
        assert_eq!(
            m["doc"]["content"][1]["content"][1]["attrs"]["label"]
                .as_str()
                .unwrap()
                .len(),
            240
        );
        let x = part(&d.save(&m["doc"]).unwrap(), "word/document.xml");
        let entry = entry.replace(
            "w:anchor=\"_Toc1\" w:history=\"1\"><w:r><w:t xml:space=\"preserve\">One</w:t></w:r><w:r><w:tab/>",
            "w:history=\"1\" w:anchor=\"_Toc1\"><w:r><w:t xml:space=\"preserve\">One</w:t><w:tab/>",
        );
        assert!(
            x.contains(&entry) && x.contains(ins) && x.contains(&del),
            "{x}"
        );
    }
}
