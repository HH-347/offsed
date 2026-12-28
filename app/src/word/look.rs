//! How a Word document looks: its styles, lists and tables, and what paragraphs, text
//! and cells say themselves. The core gives sizes in twentieths of a point, as the file
//! has them; here everything is in points.

use crate::canvas::Ink;
use crate::rich::doc::*;
use crate::rich::format::HIGHLIGHTS;
use crate::rich::lines::*;
use crate::rich::numbers::number;
use crate::text::font_stack;
use egui::vec2;
use serde_json::Value;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Drawn {
    Solid,
    Double,
    Dotted,
    Dashed,
}

/// A line of a table or around a paragraph
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Edge {
    pub width: f32,
    pub drawn: Drawn,
    pub color: Ink,
}

/// Whether there is a line: `None` says nothing, `Some(None)` that there is none
pub type Said = Option<Option<Edge>>;

/// As the core writes it: `none` or `0.5pt solid #000000`
fn edge(css: &str) -> Said {
    if css == "none" {
        return Some(None);
    }
    let mut parts = css.split(' ');
    let width = parts.next()?.strip_suffix("pt")?.parse().ok()?;
    let drawn = match parts.next()? {
        "double" => Drawn::Double,
        "dotted" => Drawn::Dotted,
        "dashed" => Drawn::Dashed,
        _ => Drawn::Solid,
    };
    Some(Some(Edge { width, drawn, color: Ink::parse(parts.next()?)? }))
}

/// The lines around something: top, right, bottom, left; and within it: between rows
/// and between columns
pub type Lines6 = [Said; 6];

fn lines_from(v: &Value) -> Lines6 {
    let one = |k: &str| v[k].as_str().and_then(edge);
    [one("top"), one("right"), one("bottom"), one("left"), one("insideH"), one("insideV")]
}
fn over<T: Clone, const N: usize>(under: &mut [Option<T>; N], top: &[Option<T>; N]) {
    for (u, t) in under.iter_mut().zip(top) {
        if t.is_some() {
            *u = t.clone();
        }
    }
}

/// What is around the text of a paragraph or a cell
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    /// Top, right, bottom, left
    pub lines: [Said; 4],
    pub pad: [Option<f32>; 4],
    pub fill: Option<Ink>,
    /// Where text stands in a cell: 0 at the top, 1 in the middle, 2 at the bottom
    pub stands: Option<u8>,
}

impl Frame {
    pub fn parse(css: &str) -> Frame {
        let mut f = Frame::default();
        const SIDES: [&str; 4] = ["top", "right", "bottom", "left"];
        for rule in css.split(';') {
            let Some((k, v)) = rule.split_once(':') else { continue };
            let side = |name: &str| k.strip_prefix(name).and_then(|s| SIDES.iter().position(|x| *x == s));
            if let Some(i) = side("border-") {
                f.lines[i] = edge(v);
            } else if let Some(i) = side("padding-") {
                f.pad[i] = v.strip_suffix("pt").and_then(|v| v.parse().ok());
            } else if k == "background" {
                f.fill = Ink::parse(v);
            } else if k == "vertical-align" {
                f.stands = Some(if v == "middle" { 1 } else { 2 });
            }
        }
        f
    }
    fn over(&mut self, o: &Frame) {
        over(&mut self.lines, &o.lines);
        over(&mut self.pad, &o.pad);
        self.fill = o.fill.or(self.fill);
        self.stands = o.stands.or(self.stands);
    }
    pub fn line(&self, side: usize) -> Option<Edge> {
        self.lines[side].flatten()
    }
    /// How far the text is from the outer edge of its lines
    pub fn room(&self, side: usize) -> f32 {
        self.line(side).map_or(0.0, |l| l.width) + self.pad[side].unwrap_or(0.0)
    }
}

/// How a paragraph goes with page breaks and the line grid
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Flow {
    /// It stays on one page with the next one
    pub next: Option<bool>,
    /// It is not split
    pub whole: Option<bool>,
    /// It starts a page
    pub breaks: Option<bool>,
    /// No line of it alone on a page
    pub widow: Option<bool>,
    pub grid: Option<bool>,
}

impl Flow {
    fn parse(v: &Value) -> Flow {
        let b = |k: &str| v[k].as_bool();
        Flow { next: b("next"), whole: b("lines"), breaks: b("break"), widow: b("widow"), grid: b("snap") }
    }
    fn over(&mut self, o: &Flow) {
        *self = Flow { next: o.next.or(self.next), whole: o.whole.or(self.whole), breaks: o.breaks.or(self.breaks), widow: o.widow.or(self.widow), grid: o.grid.or(self.grid) };
    }
}

/// What a style (or a part of one) says about text and paragraphs
#[derive(Clone, Debug, Default)]
pub struct Props {
    pub ascii: Option<Rc<str>>,
    pub ea: Option<Rc<str>>,
    pub pt: Option<f32>,
    pub bold: Option<bool>,
    pub italic: Option<bool>,
    pub caps: Option<bool>,
    pub strike: Option<bool>,
    pub under: Option<Under>,
    pub color: Option<Ink>,
    /// Raised (1) or lowered (-1)
    pub vert: Option<i8>,
    /// Letters are moved together from this size on
    pub kern: Option<f32>,
    pub joined: Option<bool>,
    pub small: Option<bool>,
    pub gap: Option<f32>,
    pub vanish: Option<bool>,
    pub align: Option<Align>,
    pub left: Option<f32>,
    pub right: Option<f32>,
    /// Of the first line, from `left`
    pub first: Option<f32>,
    pub before: Option<f32>,
    pub after: Option<f32>,
    pub line: Option<Leading>,
    pub num: Option<(Rc<str>, usize)>,
    pub contextual: Option<bool>,
    pub flow: Flow,
    pub tabs: Vec<Tab>,
    pub frame: Frame,
}

const TWIP: f32 = 1.0 / 20.0;

pub fn align_from(name: &str) -> Option<Align> {
    Some(match name {
        "left" | "start" => Align::Left,
        "center" => Align::Center,
        "right" | "end" => Align::Right,
        "both" => Align::Justify,
        "distribute" | "thaiDistribute" => Align::Distribute,
        _ => return None,
    })
}
fn under_from(name: &str) -> Under {
    match name {
        "none" => Under::None,
        "double" | "wavyDouble" => Under::Double,
        "thick" => Under::Thick,
        n if n.contains("ot") && !n.contains("ash") => Under::Dotted,
        n if n.contains("ash") => Under::Dashed,
        n if n.starts_with("wav") => Under::Wave,
        _ => Under::Single,
    }
}
fn leading(v: f32, rule: &str) -> Leading {
    match rule {
        "exact" => Leading::Exactly(v * TWIP),
        "atLeast" => Leading::AtLeast(v * TWIP),
        _ => Leading::Times(v / 240.0),
    }
}
/// Tab stops; those that take one away have no kind
fn tabs_from(v: &Value) -> Vec<(f32, Option<Tab>)> {
    let one = |t: &Value| {
        let at = t["pos"].as_f64()? as f32 * TWIP;
        let kind = match t["kind"].as_str()? {
            "clear" => return Some((at, None)),
            "center" => TabKind::Center,
            "right" | "end" => TabKind::Right,
            "decimal" => TabKind::Decimal,
            _ => TabKind::Left,
        };
        let fill = match t["fill"].as_str() {
            Some("dot" | "middleDot") => Filled::Dots,
            Some("hyphen") => Filled::Dashes,
            Some("underscore" | "heavy") => Filled::Line,
            _ => Filled::No,
        };
        Some((at, Some(Tab { at, kind, fill })))
    };
    v.as_array().into_iter().flatten().filter_map(one).collect()
}
fn add_tabs(tabs: &mut Vec<Tab>, more: &[(f32, Option<Tab>)]) {
    for (at, t) in more {
        tabs.retain(|o| (o.at - at).abs() > 0.02);
        tabs.extend(*t);
    }
    tabs.sort_by(|a, b| a.at.total_cmp(&b.at));
}

impl Props {
    fn parse(v: &Value) -> Props {
        let n = |k: &str| v[k].as_f64().map(|x| x as f32 * TWIP);
        let b = |k: &str| v[k].as_bool();
        let s = |k: &str| v[k].as_str().filter(|s| !s.is_empty());
        let mut tabs = Vec::new();
        add_tabs(&mut tabs, &tabs_from(&v["tabs"]));
        Props {
            ascii: s("ascii").map(Rc::from),
            ea: s("ea").map(Rc::from),
            pt: v["pt"].as_f64().map(|x| x as f32),
            bold: b("bold"),
            italic: b("italic"),
            caps: b("caps"),
            strike: b("strike"),
            under: s("under").map(under_from),
            color: s("color").and_then(Ink::parse),
            vert: s("vert").map(|v| match v {
                "superscript" => 1,
                "subscript" => -1,
                _ => 0,
            }),
            kern: v["kern"].as_f64().map(|k| k as f32 / 2.0),
            joined: b("liga"),
            small: b("small"),
            gap: n("gap"),
            vanish: b("vanish"),
            align: s("align").and_then(align_from),
            left: n("left"),
            right: n("right"),
            first: n("first"),
            before: n("before"),
            after: n("after"),
            line: v["line"]["v"].as_f64().map(|x| leading(x as f32, v["line"]["rule"].as_str().unwrap_or("auto"))),
            num: v["num"]["id"].as_str().map(|id| (id.into(), v["num"]["lvl"].as_u64().unwrap_or(0) as usize)),
            contextual: b("contextual"),
            flow: Flow::parse(&v["flow"]),
            tabs,
            frame: v["box"].as_str().map(Frame::parse).unwrap_or_default(),
        }
    }
    /// The text part of something that lies over this
    fn text_over(&mut self, o: &Props) {
        macro_rules! take { ($($f:ident),*) => { $(if o.$f.is_some() { self.$f = o.$f.clone(); })* } }
        take!(ascii, ea, pt, bold, italic, caps, strike, under, color, vert, kern, joined, small, gap, vanish);
    }
    pub fn over(&mut self, o: &Props) {
        self.text_over(o);
        macro_rules! take { ($($f:ident),*) => { $(if o.$f.is_some() { self.$f = o.$f.clone(); })* } }
        take!(align, left, right, first, before, after, line, num, contextual);
        self.flow.over(&o.flow);
        add_tabs(&mut self.tabs, &o.tabs.iter().map(|t| (t.at, Some(*t))).collect::<Vec<_>>());
        self.frame.over(&o.frame);
    }
}

#[derive(Clone, Debug)]
pub struct Style {
    pub id: String,
    pub name: String,
    pub props: Props,
    pub hidden: bool,
    /// It is not in the file yet
    pub missing: bool,
}

/// A level of a list
#[derive(Clone, Debug)]
pub struct Level {
    pub way: String,
    pub text: String,
    pub start: u32,
    pub left: f32,
    pub hanging: f32,
    marks: Marks,
    gap: MarkerGap,
}

#[derive(Clone, Debug, Default)]
struct TablePart {
    props: Props,
    lines: Lines6,
    fill: Option<Ink>,
}

#[derive(Clone, Debug, Default)]
struct TableStyle {
    lines: Lines6,
    pad: [Option<f32>; 4],
    ind: Option<f32>,
    parts: HashMap<String, TablePart>,
}

fn pad_from(v: &Value) -> [Option<f32>; 4] {
    [0, 1, 2, 3].map(|i| v[i].as_f64().map(|x| x as f32 * TWIP))
}

#[derive(Clone, Debug, Default)]
struct ThemeFonts {
    major: Rc<str>,
    minor: Rc<str>,
    major_ea: Rc<str>,
    minor_ea: Rc<str>,
}

impl ThemeFonts {
    fn get(&self, name: &str) -> Option<&Rc<str>> {
        let f = match name {
            "majorHAnsi" | "majorAscii" => &self.major,
            "minorHAnsi" | "minorAscii" => &self.minor,
            "majorEastAsia" => &self.major_ea,
            "minorEastAsia" => &self.minor_ea,
            _ => return None,
        };
        (!f.is_empty()).then_some(f)
    }
}

/// Everything about looks that is not in the text
#[derive(Clone)]
pub struct Styles {
    pub defaults: Props,
    pub default: String,
    pub list: Vec<Style>,
    /// Where each one is in the list
    index: HashMap<String, usize>,
    chars: HashMap<String, Props>,
    tables: HashMap<String, TableStyle>,
    theme: ThemeFonts,
    pub lists: HashMap<Rc<str>, Vec<Level>>,
    pub bullet: Rc<str>,
    pub decimal: Rc<str>,
    /// Fonts named in the file
    pub fonts: Vec<String>,
    /// Between tab stops nobody set
    pub tab: f32,
    /// The spaces of two paragraphs are added up, not the larger one taken
    pub add_spaces: bool,
    /// The line grid of the page counts in tables, too
    pub grid_in_tables: bool,
    /// The colour of the paper on the screen
    pub background: Option<Ink>,
    pub compat: i64,
}

impl Styles {
    pub fn parse(m: &Value) -> Styles {
        let s = &m["styles"];
        let list: Vec<Style> = s["list"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|s| Style { id: s["id"].as_str().unwrap_or("").into(), name: s["name"].as_str().unwrap_or("").into(), props: Props::parse(&s["props"]), hidden: s["hidden"] == true, missing: s["missing"] == true })
            .collect();
        let part = |v: &Value| TablePart { props: Props::parse(v), lines: lines_from(&v["lines"]), fill: v["fill"].as_str().and_then(Ink::parse) };
        let tables = s["tables"].as_object().into_iter().flatten().map(|(id, t)| {
            let parts = t["parts"].as_object().into_iter().flatten().map(|(k, v)| (k.clone(), part(v))).collect();
            (id.clone(), TableStyle { lines: lines_from(&t["lines"]), pad: pad_from(&t["pad"]), ind: t["ind"].as_f64().map(|x| x as f32 * TWIP), parts })
        });
        let font = |k: &str| Rc::from(m["theme"][k].as_str().unwrap_or(""));
        let theme = ThemeFonts { major: font("majorLatin"), minor: font("minorLatin"), major_ea: font("majorEa"), minor_ea: font("minorEa") };
        let mut fonts: Vec<String> = m["fonts"].as_array().into_iter().flatten().filter_map(|f| f.as_str().map(str::to_string)).collect();
        for f in [&theme.minor, &theme.major, &theme.minor_ea, &theme.major_ea] {
            if !f.is_empty() && !fonts.iter().any(|x| **x == **f) {
                fonts.push(f.to_string());
            }
        }
        // (symbols are no fonts to write with)
        fonts.retain(|f| f != "Symbol" && !f.starts_with("Wingdings") && f != "Webdings");
        Styles {
            defaults: Props::parse(&s["defaults"]),
            default: s["default"].as_str().unwrap_or("").into(),
            index: list.iter().enumerate().rev().map(|(i, s)| (s.id.clone(), i)).collect(),
            list,
            chars: s["chars"].as_object().into_iter().flatten().map(|(k, v)| (k.clone(), Props::parse(v))).collect(),
            tables: tables.collect(),
            theme,
            lists: m["numbering"].as_object().into_iter().flatten().map(|(id, n)| (Rc::from(id.as_str()), levels(&n["levels"]))).collect(),
            bullet: m["lists"]["bullet"].as_str().unwrap_or("").into(),
            decimal: m["lists"]["decimal"].as_str().unwrap_or("").into(),
            fonts,
            tab: (m["tab"].as_f64().unwrap_or(720.0) as f32 * TWIP).max(1.0),
            add_spaces: m["addSpaces"] == true,
            grid_in_tables: m["gridInTables"] == true,
            background: m["background"].as_str().and_then(Ink::parse),
            compat: m["compat"].as_i64().unwrap_or(15),
        }
    }

    pub fn style(&self, id: Option<&str>) -> Option<&Style> {
        let id = id.filter(|i| !i.is_empty()).unwrap_or(&self.default);
        self.list.get(*self.index.get(id)?)
    }
    fn of(&self, p: &Para) -> Option<&Style> {
        self.style(p.attr("style").and_then(Value::as_str))
    }
    /// A list that begins again, like one there is
    pub fn add_list(&mut self, id: &str, bullet: bool) {
        let like = if bullet { &self.bullet } else { &self.decimal };
        let levels = self.lists.get(like).cloned().unwrap_or_default().into_iter().map(|l| Level { start: 1, ..l }).collect();
        self.lists.insert(id.into(), levels);
    }

    /// The list a paragraph belongs to: its own, or that of its style
    pub fn list_of(&self, p: &Para) -> Option<(Rc<str>, usize)> {
        if let Some(n) = p.attr("num") {
            let id = n["id"].as_str().unwrap_or("0");
            return (id != "0").then(|| (id.into(), n["lvl"].as_u64().unwrap_or(0) as usize));
        }
        self.of(p)?.props.num.clone().filter(|n| &*n.0 != "0")
    }
    /// The style of a paragraph makes it a part of a list
    pub fn has_list(&self, p: &Para) -> bool {
        self.of(p).is_some_and(|s| s.props.num.is_some())
    }
    pub fn is_bullet(&self, id: &str) -> bool {
        self.lists.get(id).and_then(|l| l.first()).is_some_and(|l| l.way == "bullet")
    }
}

fn levels(v: &Value) -> Vec<Level> {
    let one = |l: &Value| Level {
        way: l["fmt"].as_str().unwrap_or("decimal").into(),
        text: l["text"].as_str().unwrap_or("").into(),
        start: l["start"].as_u64().unwrap_or(1) as u32,
        left: l["left"].as_f64().unwrap_or(0.0) as f32 * TWIP,
        hanging: l["hanging"].as_f64().unwrap_or(0.0) as f32 * TWIP,
        marks: marks_from(l.get("marks")),
        gap: match l["gap"].as_str() {
            Some("space") => MarkerGap::Space,
            Some("nothing") => MarkerGap::None,
            _ => MarkerGap::Tab,
        },
    };
    v.as_array().into_iter().flatten().map(one).collect()
}

// ---------------------------------------------------------------- numbers of lists

/// What stands before a paragraph in a list
#[derive(Clone, Debug, PartialEq)]
pub struct Numbered {
    pub text: String,
    list: Rc<str>,
    level: usize,
}

/// The marks of all paragraphs of a text, in their order
pub fn numbered(doc: &Doc, styles: &Styles) -> Vec<Option<Rc<Numbered>>> {
    let mut counts: HashMap<Rc<str>, [Option<u32>; 9]> = HashMap::new();
    let mut out = Vec::new();
    doc.each_para(&mut |_, _, p| {
        out.push(styles.list_of(p).and_then(|(id, level)| {
            let levels = styles.lists.get(&id).filter(|l| !l.is_empty())?;
            let level = level.min(levels.len() - 1).min(8);
            let c = counts.entry(id.clone()).or_default();
            let l = &levels[level];
            c[level] = Some(c[level].map_or(l.start, |n| n + 1));
            c[level + 1..].fill(None);
            let text = if l.way == "bullet" {
                if l.text.is_empty() { "•".to_string() } else { l.text.clone() }
            } else {
                let pattern = if l.text.is_empty() { format!("%{}.", level + 1) } else { l.text.clone() };
                let mut text = String::new();
                let mut chars = pattern.chars().peekable();
                while let Some(ch) = chars.next() {
                    match chars.peek().and_then(|n| n.to_digit(10)).filter(|n| ch == '%' && (1..=9).contains(n)) {
                        Some(n) => {
                            chars.next();
                            let i = n as usize - 1;
                            let of = levels.get(i);
                            let v = c[i].or(of.map(|l| l.start)).unwrap_or(1);
                            text += &number(v, of.map_or("decimal", |l| &l.way));
                        }
                        None => text.push(ch),
                    }
                }
                text
            };
            (!text.is_empty()).then(|| Rc::new(Numbered { text, list: id, level }))
        }));
        true
    });
    out
}

// ---------------------------------------------------------------- text

/// What the numbers of notes are, by `foot:3` or `end:1`
pub type NoteNumbers = HashMap<String, String>;

/// Knows how text looks, in one place of a document
pub struct WordDress<'a> {
    pub styles: &'a Styles,
    /// What a table around it says
    pub around: Option<&'a Props>,
    pub notes: Option<&'a NoteNumbers>,
    /// The number of the page and of all pages, in headers and footers
    pub page: Option<(&'a str, &'a str)>,
    /// The number of the note this is the text of
    pub note: Option<&'a str>,
    /// For paper: nothing is marked
    pub printed: bool,
}

/// The value of an attribute of the first element with this name in a piece of XML
fn xml_value<'x>(xml: &'x str, element: &str, attribute: &str) -> Option<&'x str> {
    let mut rest = xml;
    loop {
        let at = rest.find(&format!("<{element}"))?;
        let tag = &rest[at + 1 + element.len()..];
        if tag.starts_with([' ', '/', '>']) {
            let tag = &tag[..tag.find('>')?];
            let v = &tag[tag.find(&format!(" {attribute}=\""))? + attribute.len() + 3..];
            return Some(&v[..v.find('"')?]);
        }
        rest = tag;
    }
}
fn xml_on(xml: &str, element: &str) -> bool {
    let has = xml.contains(&format!("<{element}/>")) || xml.contains(&format!("<{element} "));
    has && !matches!(xml_value(xml, element, "w:val"), Some("0" | "false" | "off" | "none"))
}

pub const LINK: Ink = Ink::rgb(0x0563c1);
const CHANGED: Ink = Ink::rgb(0xa0362b);

impl WordDress<'_> {
    /// What the style of a paragraph and everything under it says
    pub fn props(&self, p: &Para) -> Props {
        let mut props = self.styles.defaults.clone();
        if let Some(a) = self.around {
            props.over(a);
        }
        if let Some(s) = self.styles.of(p) {
            props.over(&s.props);
        }
        props
    }
    fn font(&self, map: &Value, direct: [&str; 2], theme: [&str; 2]) -> Option<Rc<str>> {
        let own = direct.iter().find_map(|k| map[k].as_str()).map(Rc::from);
        own.or_else(|| theme.iter().find_map(|k| self.styles.theme.get(map[k].as_str()?)).cloned())
    }

    fn text(&self, mut props: Props, marks: &[Mark]) -> Look {
        // the style of characters lies under what is said directly
        let other = find(marks, Kind::Other).and_then(|m| m.attrs["xml"].as_str()).unwrap_or("");
        let style = xml_value(other, "w:rStyle", "w:val");
        if let Some(s) = style.and_then(|s| self.styles.chars.get(s)) {
            props.text_over(s);
        }
        let mut look = Look::new("", props.pt.unwrap_or(11.0));
        let (mut ascii, mut east) = (props.ascii.clone(), props.ea.clone());
        look.bold = props.bold == Some(true);
        look.italic = props.italic == Some(true);
        look.caps = if props.caps == Some(true) { Caps::All } else if props.small == Some(true) { Caps::Small } else { Caps::None };
        look.spacing = props.gap.unwrap_or(0.0);
        look.strike = u8::from(props.strike == Some(true));
        look.under = props.under.unwrap_or(Under::None);
        look.color = props.color.unwrap_or(Ink::BLACK);
        let mut raised = props.vert.unwrap_or(0);
        let mut kern = props.kern.unwrap_or(0.0);
        let mut hidden = props.vanish == Some(true);
        look.joined = props.joined == Some(true);
        for m in marks {
            let on = m.attrs["on"] != false;
            match m.kind {
                Kind::Bold => look.bold = on,
                Kind::Italic => look.italic = on,
                Kind::Strike => look.strike = u8::from(on),
                Kind::Underline => look.under = under_from(m.attrs["val"].as_str().unwrap_or("single")),
                Kind::Size => look.size = m.attrs["pt"].as_f64().unwrap_or(11.0) as f32,
                // ("auto" is black, or white on something dark)
                Kind::Color => look.color = m.attrs["map"]["w:val"].as_str().and_then(Ink::parse).unwrap_or(Ink::BLACK),
                Kind::Font => {
                    let map = &m.attrs["map"];
                    ascii = self.font(map, ["w:ascii", "w:hAnsi"], ["w:asciiTheme", "w:hAnsiTheme"]).or(ascii);
                    east = self.font(map, ["w:eastAsia", "w:eastAsia"], ["w:eastAsiaTheme", "w:eastAsiaTheme"]).or(east);
                }
                Kind::Highlight => {
                    let name = m.attrs["val"].as_str().unwrap_or("");
                    look.back = HIGHLIGHTS.iter().find(|h| h.0 == name).map_or(Ink::NONE, |h| Ink::rgb(h.1));
                }
                Kind::Sup => raised = 1,
                Kind::Sub => raised = -1,
                Kind::Link => (look.color, look.under) = (LINK, Under::Single),
                Kind::Change => (look.color, look.under) = (CHANGED, Under::Single),
                Kind::Other => {}
            }
        }
        if style == Some("Hyperlink") && look.color == Ink::BLACK {
            (look.color, look.under) = (LINK, Under::Single);
        }
        if !other.is_empty() {
            if xml_on(other, "w:caps") {
                look.caps = Caps::All;
            } else if xml_on(other, "w:smallCaps") {
                look.caps = Caps::Small;
            }
            if xml_on(other, "w:dstrike") {
                look.strike = 2;
            }
            if other.contains("<w:vanish") {
                hidden = xml_on(other, "w:vanish");
            }
            if let Some(k) = xml_value(other, "w:kern", "w:val").and_then(|v| v.parse::<f32>().ok()) {
                kern = k / 2.0;
            }
            if let Some(l) = xml_value(other, "w14:ligatures", "w14:val") {
                look.joined = l != "none";
            }
            if let Some(gap) = xml_value(other, "w:spacing", "w:val").and_then(|v| v.parse::<f32>().ok()) {
                look.spacing = gap * TWIP;
            }
            if let Some(fill) = xml_value(other, "w:shd", "w:fill").and_then(Ink::parse).filter(|_| look.back.is_none()) {
                look.back = fill;
            }
        }
        look.rise = match raised {
            1 => look.size * 0.33,
            -1 => -look.size * 0.14,
            _ => xml_value(other, "w:position", "w:val").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0) / 2.0,
        };
        look.small = raised != 0;
        if hidden {
            // it is there on the screen, to be changed, but not on paper
            (look.color, look.under) = (look.color.alpha(115), Under::Dotted);
            look.hidden = self.printed;
        }
        look.kern = kern > 0.0 && look.size >= kern;
        look.font = font_stack(ascii.as_deref().unwrap_or("")).into();
        look.east = font_stack(east.as_deref().or(ascii.as_deref()).unwrap_or("")).into();
        look
    }

    /// How the mark of a list looks
    fn mark(&self, p: &Para, n: &Numbered) -> Option<(Look, MarkerGap)> {
        let l = self.styles.lists.get(&n.list)?.get(n.level)?;
        // the look of the end of the paragraph, and what the list says over it
        let mut marks: Vec<Mark> = marks_from(p.attr("mark").or(p.attr("typed"))).to_vec();
        for m in l.marks.iter() {
            marks.retain(|o| o.kind != m.kind);
            marks.push(m.clone());
        }
        let look = self.text(self.props(p), &marks);
        Some((Look { under: Under::None, back: Ink::NONE, rise: 0.0, small: false, ..look }, l.gap))
    }
}

/// What is behind something that cannot be changed, or is there to be filled in
const FIXED: Ink = Ink::rgb(0xeef1f4);
const FIELD: Ink = Ink::rgb(0xe8f0f7);

impl Dress for WordDress<'_> {
    fn look(&self, para: &Para, marks: &Marks) -> Look {
        self.text(self.props(para), marks)
    }

    fn atom(&self, para: &Para, atom: &Atom, marks: &Marks) -> Shown {
        let look = || self.look(para, marks);
        // something that is a piece of its own, not letters to change
        let fixed = |back: Ink| if self.printed { look() } else { Look { back, ..look() } };
        match atom.kind.as_str() {
            "image" => {
                let n = |k: &str| atom.attrs.get(k).and_then(Value::as_f64).unwrap_or(914400.0) as f32 / 12700.0;
                Shown::Picture { key: atom.text("rid").into(), size: vec2(n("cx").max(1.0), n("cy").max(1.0)), name: atom.text("alt").into() }
            }
            "page_break" => Shown::PageBreak,
            "control" => {
                let mut l = look();
                let locked = atom.attrs.get("info").is_some_and(|i| i["locked"] == true);
                if atom.attrs.get("empty") == Some(&Value::Bool(true)) {
                    l.color = Ink::rgb(0x6b7682);
                }
                l.back = if locked || self.printed { l.back } else { FIELD };
                let label = atom.text("label");
                Shown::Text(if label.trim().is_empty() { "\u{2002}".repeat(5) } else { label.into() }, l)
            }
            _ => {
                let (label, instr) = (atom.text("label"), atom.text("instr"));
                match atom.text("kind") {
                    "marker" => Shown::Nothing,
                    "place" => Shown::Place(match instr {
                        "center" => TabKind::Center,
                        "right" => TabKind::Right,
                        _ => TabKind::Left,
                    }),
                    "note" => {
                        let text = if instr == "self" { self.note } else { self.notes.and_then(|n| n.get(instr)).map(String::as_str) };
                        let l = look();
                        Shown::Text(text.unwrap_or(label).into(), Look { rise: l.size * 0.33, small: true, ..l })
                    }
                    _ if label.is_empty() && instr.is_empty() => Shown::Nothing,
                    "symbol" => Shown::Text(label.into(), look()),
                    "change" => Shown::Text(label.into(), Look { color: CHANGED, strike: 1, under: Under::None, ..look() }),
                    "field" => match (self.page, instr) {
                        (Some((n, _)), "PAGE") => Shown::Text(n.into(), look()),
                        (Some((_, all)), "NUMPAGES" | "SECTIONPAGES") => Shown::Text(all.into(), look()),
                        (Some(_), _) => Shown::Text(label.into(), look()),
                        _ => Shown::Text(label.into(), fixed(FIXED)),
                    },
                    _ if self.printed => Shown::Text(label.into(), look()),
                    _ => Shown::Text(label.into(), Look { color: Ink::rgb(0x5a6672), ..fixed(FIXED) }),
                }
            }
        }
    }
}

// ---------------------------------------------------------------- paragraphs

/// How a paragraph is set and what is around it
#[derive(Clone, Debug, PartialEq)]
pub struct ParaLook {
    pub set: Setting,
    pub before: f32,
    pub after: f32,
    pub flow: Flow,
    pub frame: Frame,
    /// Its style, if there is to be no space to others of the same one
    pub alike: Option<String>,
    /// Its spaces are "automatic", and it is in a list: none to others like that
    pub loose: bool,
}

/// `grid` is how high the lines of the section's grid are.
pub fn para_look(dress: &WordDress, p: &Para, mark: Option<&Numbered>, grid: f32) -> ParaLook {
    let styles = dress.styles;
    let props = dress.props(p);
    let (mut left, mut first) = (props.left.unwrap_or(0.0), props.first.unwrap_or(0.0));
    let ind = p.attr("ind");
    let n = |v: Option<&Value>, k: &str| -> Option<f32> {
        let v = &v?[k];
        v.as_str().and_then(|s| s.parse::<f32>().ok()).or(v.as_f64().map(|x| x as f32))
    };
    let twips = |k: &str| n(ind, k).map(|v| v * TWIP);
    let own_left = twips("w:left").or(twips("w:start"));
    let level = mark.and_then(|m| styles.lists.get(&m.list)?.get(m.level));
    if let Some(l) = level {
        // a style that has its own place in the list knows better
        let styled = p.attr("num").is_none() && styles.of(p).is_some_and(|s| s.props.left.is_some());
        if !styled {
            (left, first) = (l.left, -l.hanging);
        }
    }
    left = own_left.unwrap_or(left);
    if let Some(c) = n(ind, "w:firstLineChars").filter(|c| *c != 0.0) {
        first = c / 100.0 * dress.look(p, &no_marks()).size;
    } else if let Some(f) = twips("w:firstLine") {
        first = f;
    }
    if let Some(h) = twips("w:hanging") {
        first = -h;
    }
    let right = twips("w:right").or(twips("w:end")).or(props.right).unwrap_or(0.0);

    let sp = p.attr("spacing");
    let auto = |k: &str| sp.is_some_and(|s| matches!(s[k].as_str(), Some("1" | "true" | "on")));
    let space = |k: &str, a: &str, styled: Option<f32>| if auto(a) { 14.0 } else { n(sp, k).map(|v| v * TWIP).or(styled).unwrap_or(0.0) };
    let line = n(sp, "w:line").map(|v| leading(v, sp.and_then(|s| s["w:lineRule"].as_str()).unwrap_or("auto")));
    let mut flow = props.flow;
    if let Some(f) = p.attr("flow") {
        flow.over(&Flow::parse(f));
    }
    let mut tabs = props.tabs.clone();
    if let Some(t) = p.attr("tabs") {
        add_tabs(&mut tabs, &tabs_from(t));
    }
    let mut frame = props.frame.clone();
    if let Some(b) = p.attr("box").and_then(Value::as_str) {
        frame.over(&Frame::parse(b));
    }
    let marker = mark.and_then(|m| dress.mark(p, m).map(|(look, gap)| Marker { text: m.text.clone(), look, gap }));
    let align = p.attr("align").and_then(Value::as_str).and_then(align_from).or(props.align);
    let alike = (props.contextual == Some(true) || p.attr("ppr").and_then(Value::as_str).is_some_and(|x| xml_on(x, "w:contextualSpacing"))).then(|| styles.of(p).map(|s| s.id.clone()).unwrap_or_default());
    ParaLook {
        set: Setting {
            align: align.unwrap_or_default(),
            left,
            right,
            first,
            leading: line.or(props.line).unwrap_or(Leading::Times(1.0)),
            grid: (grid > 0.0 && flow.grid != Some(false)).then_some(grid),
            tabs,
            every_tab: styles.tab,
            marker,
            ..Setting::default()
        },
        before: space("w:before", "w:beforeAutospacing", props.before),
        after: space("w:after", "w:afterAutospacing", props.after),
        flow,
        frame,
        alike,
        loose: mark.is_some() && (auto("w:beforeAutospacing") || auto("w:afterAutospacing")),
    }
}

/// The space between two paragraphs that follow each other
pub fn space_between(above: &ParaLook, below: &ParaLook, add: bool) -> f32 {
    let alike = |a: &ParaLook, b: &ParaLook| a.alike.is_some() && a.alike == b.alike;
    let loose = above.loose && below.loose;
    let after = if alike(above, below) || loose { 0.0 } else { above.after };
    let before = if alike(below, above) || loose { 0.0 } else { below.before };
    if add { after + before } else { after.max(before) }
}

// ---------------------------------------------------------------- tables

/// How a table is set, from its own properties and its style
pub struct TableLook<'a> {
    style: Option<&'a TableStyle>,
    lines: Lines6,
    pad: [Option<f32>; 4],
    view: Value,
    pub fixed: bool,
    /// Of the width of the text around it
    pub share: Option<f32>,
    pub ind: f32,
    pub align: Align,
    /// It has lines on paper; others are only hinted at on the screen
    pub lined: bool,
}

/// How one cell looks
#[derive(Clone, Debug)]
pub struct CellLook {
    /// What the style of the table says about its text
    pub props: Props,
    pub fill: Option<Ink>,
    /// Top, right, bottom, left
    pub lines: [Option<Edge>; 4],
    /// Which of those the cell says itself: they count more than those of its neighbours
    pub own: [bool; 4],
    pub pad: [f32; 4],
    pub stands: u8,
}

impl<'a> TableLook<'a> {
    pub fn new(styles: &'a Styles, t: &Table) -> TableLook<'a> {
        // a new table is like Word's "Table Grid"
        let new = t.attrs.get("tblpr").and_then(Value::as_str).unwrap_or("").is_empty();
        let nothing = serde_json::json!({"style": if new { Some("TableGrid") } else { None }, "firstRow": true, "firstCol": true, "bands": true});
        let view = t.attrs.get("view").filter(|v| !v.is_null()).cloned().unwrap_or(nothing);
        let style = view["style"].as_str().and_then(|s| styles.tables.get(s));
        let mut lines = style.map(|s| s.lines).unwrap_or_default();
        over(&mut lines, &lines_from(&view["lines"]));
        let mut pad = style.map(|s| s.pad).unwrap_or_default();
        over(&mut pad, &pad_from(&view["pad"]));
        let drawn = |l: &Lines6| l.iter().any(|e| e.is_some_and(|e| e.is_some()));
        let lined = drawn(&lines) || style.is_some_and(|s| s.parts.values().any(|p| drawn(&p.lines)));
        let ind = view["ind"].as_f64().map(|v| v as f32 * TWIP).or(style.and_then(|s| s.ind)).unwrap_or(0.0);
        TableLook {
            style,
            // before Word 2013 the text of the first cell, not its line, stood at the margin
            ind: ind - if styles.compat < 15 { pad[3].unwrap_or(5.4) } else { 0.0 },
            lines,
            pad,
            fixed: view["fixed"] == true,
            share: view["pct"].as_f64().map(|p| p as f32 / 100.0),
            align: view["align"].as_str().and_then(align_from).unwrap_or_default(),
            lined,
            view,
        }
    }

    /// The cell in this row and column. `at` and `across` count columns of the grid.
    #[allow(clippy::too_many_arguments)]
    pub fn cell(&self, t: &Table, row: usize, number: usize, rows: usize) -> CellLook {
        let cells = &t.rows[row].cells;
        let c = &cells[number];
        let on = |k: &str| self.view[k] == true;
        let (first_row, last_row) = (row == 0, row + 1 == rows);
        let (first_col, last_col) = (number == 0, number + 1 == cells.len());
        let mut look = CellLook { props: Props::default(), fill: None, lines: [None; 4], own: [false; 4], pad: [0.0, 5.4, 0.0, 5.4], stands: 0 };
        for (p, own) in look.pad.iter_mut().zip(&self.pad) {
            *p = own.unwrap_or(*p);
        }
        // the lines of the whole table: outside, or between its rows and columns
        let row_look = t.rows[row].attrs.get("look").filter(|v| !v.is_null());
        let mut lines = self.lines;
        if let Some(r) = row_look {
            over(&mut lines, &lines_from(&r["lines"]));
            for (p, own) in look.pad.iter_mut().zip(pad_from(&r["pad"])) {
                *p = own.unwrap_or(*p);
            }
        }
        let [top, right, bottom, left, inner_h, inner_v] = lines;
        let side = |outer: bool, a: Said, b: Said| if outer { a } else { b }.flatten();
        look.lines = [side(first_row, top, inner_h), side(last_col, right, inner_v), side(last_row, bottom, inner_h), side(first_col, left, inner_v)];
        if let Some(style) = self.style {
            // the parts of the style one over the other, as Word has them
            let (fr, fc) = (on("firstRow"), on("firstCol"));
            let mut parts: Vec<(&str, bool)> = vec![("whole", false)];
            if on("colBands") && !(fc && first_col) {
                let odd = (number - usize::from(fc)) % 2 == 0;
                parts.push((if odd { "band1Vert" } else { "band2Vert" }, true));
            }
            if on("bands") && !(fr && first_row) {
                let odd = (row - usize::from(fr)) % 2 == 0;
                parts.push((if odd { "band1Horz" } else { "band2Horz" }, false));
            }
            for (is, name, upright) in [
                (fc && first_col, "firstCol", true),
                (on("lastCol") && last_col, "lastCol", true),
                (fr && first_row, "firstRow", false),
                (on("lastRow") && last_row, "lastRow", false),
                (fr && first_row && on("lastCol") && last_col, "neCell", true),
                (fr && first_row && fc && first_col, "nwCell", true),
                (on("lastRow") && last_row && on("lastCol") && last_col, "seCell", true),
                (on("lastRow") && last_row && fc && first_col, "swCell", true),
            ] {
                if is {
                    parts.push((name, upright));
                }
            }
            for (name, upright) in parts {
                let Some(p) = style.parts.get(name) else { continue };
                look.props.over(&p.props);
                look.fill = p.fill.or(look.fill);
                if name == "whole" {
                    continue;
                }
                let [top, right, bottom, left, inner_h, inner_v] = p.lines;
                let mut set = |side: usize, l: Said| {
                    if let Some(l) = l {
                        look.lines[side] = l;
                    }
                };
                // (within a part that is a column its rows have lines between them, and the
                // other way round)
                set(0, if upright && !first_row { inner_h } else { top });
                set(2, if upright && !last_row { inner_h } else { bottom });
                set(3, if upright || first_col { left } else { inner_v });
                set(1, if upright || last_col { right } else { inner_v });
            }
        }
        let own = c.attrs.get("box").and_then(Value::as_str).map(Frame::parse).unwrap_or_default();
        for (i, l) in own.lines.iter().enumerate() {
            if let Some(l) = l {
                (look.lines[i], look.own[i]) = (*l, true);
            }
            if let Some(p) = own.pad[i] {
                look.pad[i] = p;
            }
        }
        look.fill = own.fill.or(look.fill);
        look.stands = own.stands.unwrap_or(0);
        if c.is_gap() {
            (look.lines, look.fill, look.own) = ([None; 4], None, [false; 4]);
        }
        look
    }
}

/// Which of two lines at the same place is drawn: one a cell says itself, or the wider one
pub fn stronger(a: (Option<Edge>, bool), b: (Option<Edge>, bool)) -> Option<Edge> {
    match (a, b) {
        ((x, true), (_, false)) => x,
        ((_, false), (y, true)) => y,
        ((None, _), (y, _)) => y,
        ((x, _), (None, _)) => x,
        ((Some(x), _), (Some(y), _)) => Some(if y.width > x.width { y } else { x }),
    }
}

/// What a row says about its height and page breaks
#[derive(Clone, Copy, Debug, Default)]
pub struct RowRules {
    pub least: f32,
    pub exactly: bool,
    pub heading: bool,
    /// It is not split
    pub whole: bool,
}

impl RowRules {
    pub fn of(r: &Row) -> RowRules {
        let x = r.attrs.get("trpr").and_then(Value::as_str).unwrap_or("");
        let high = xml_value(x, "w:trHeight", "w:val").and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0) * TWIP;
        RowRules { least: high, exactly: high > 0.0 && xml_value(x, "w:trHeight", "w:hRule") == Some("exact"), heading: xml_on(x, "w:tblHeader"), whole: xml_on(x, "w:cantSplit") }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_lines_and_frames() {
        let f = Frame::parse("border-top:0.5pt solid #FF0000;padding-top:1pt;border-left:none;background:#FFFF00;vertical-align:middle;");
        assert_eq!(f.line(0), Some(Edge { width: 0.5, drawn: Drawn::Solid, color: Ink::rgb(0xff0000) }));
        assert_eq!((f.lines[3], f.lines[1], f.room(0), f.fill, f.stands), (Some(None), None, 1.5, Some(Ink::rgb(0xffff00)), Some(1)));
        assert_eq!(xml_value("<w:spacingx w:val=\"1\"/><w:spacing w:val=\"-20\"/>", "w:spacing", "w:val"), Some("-20"));
        assert!(xml_on("<w:caps/>", "w:caps") && !xml_on("<w:caps w:val=\"0\"/>", "w:caps") && !xml_on("<w:capsx/>", "w:caps"));
    }

    fn styles() -> Styles {
        Styles::parse(&json!({
            "tab": 720, "compat": 15, "addSpaces": false, "fonts": ["Symbol", "Calibri"],
            "theme": {"majorLatin": "Cambria", "minorLatin": "Calibri", "majorEa": "", "minorEa": "宋体"},
            "lists": {"bullet": "1", "decimal": "2"},
            "numbering": {
                "1": {"levels": [{"fmt": "bullet", "text": "•", "start": 1, "left": 420, "hanging": 420}]},
                "2": {"levels": [{"fmt": "decimal", "text": "%1.", "start": 1, "left": 420, "hanging": 420}, {"fmt": "lowerLetter", "text": "%1.%2)", "start": 1, "left": 840, "hanging": 420, "marks": [{"type": "bold", "attrs": {"on": true}}]}]},
            },
            "styles": {
                "defaults": {"pt": 10.5, "ascii": "Calibri", "ea": "宋体", "after": 160, "line": {"v": 259, "rule": "auto"}}, "default": "a",
                "list": [{"id": "a", "name": "Normal", "props": {}}, {"id": "h1", "name": "heading 1", "props": {"pt": 16, "bold": true, "before": 240, "color": "2F5496", "contextual": true}}],
                "chars": {"Strong": {"bold": true}},
                "tables": {"T": {"lines": {"top": "1pt solid #000000", "insideH": "0.5pt solid #000000"}, "parts": {"whole": {"after": 0, "line": {"v": 240, "rule": "auto"}}, "firstRow": {"bold": true, "fill": "DDDDDD", "lines": {"bottom": "2pt solid #000000"}}, "band1Horz": {"fill": "EEEEEE"}}}},
            },
        }))
    }
    fn para(attrs: Value) -> Para {
        Doc::from_json(&json!({"content": [{"type": "paragraph", "attrs": attrs, "content": [{"type": "text", "text": "x"}]}]})).para(&[0]).unwrap().clone()
    }

    #[test]
    fn styles_lie_over_each_other() {
        let s = styles();
        let d = WordDress { styles: &s, around: None, notes: None, page: None, note: None, printed: false };
        let look = d.look(&para(json!({"style": "h1"})), &no_marks());
        assert_eq!((look.size, look.bold, look.color), (16.0, true, Ink::rgb(0x2f5496)));
        assert!(look.font.starts_with("'Calibri'") && look.east.starts_with("'宋体'"));
        let marks = marks_from(Some(&json!([{"type": "bold", "attrs": {"on": false}}, {"type": "rprx", "attrs": {"xml": "<w:rStyle w:val=\"Strong\"/><w:spacing w:val=\"20\"/>"}}])));
        let look = d.look(&para(json!({})), &marks);
        assert_eq!((look.bold, look.spacing), (false, 1.0));
        let l = para_look(&d, &para(json!({"ind": {"w:left": "720", "w:firstLineChars": "200", "w:firstLine": "420"}, "spacing": {"w:line": "400", "w:lineRule": "exact"}})), None, 15.6);
        assert_eq!((l.set.left, l.set.first, l.after, l.set.leading, l.set.grid), (36.0, 21.0, 8.0, Leading::Exactly(20.0), Some(15.6)));
        // paragraphs of a style that wants no space between them
        let h = para_look(&d, &para(json!({"style": "h1"})), None, 0.0);
        assert_eq!((space_between(&h, &h, false), space_between(&l, &h, false), space_between(&l, &h, true)), (0.0, 12.0, 20.0));
    }

    #[test]
    fn counts_lists() {
        let s = styles();
        let p = |id: &str, lvl: u32| json!({"type": "paragraph", "attrs": {"num": {"id": id, "lvl": lvl}}});
        let doc = Doc::from_json(&json!({"content": [p("2", 0), p("2", 1), p("2", 1), p("1", 0), p("2", 0), p("2", 1), {"type": "paragraph"}, p("0", 0)]}));
        let texts: Vec<String> = numbered(&doc, &s).iter().map(|n| n.as_ref().map(|n| n.text.clone()).unwrap_or_default()).collect();
        assert_eq!(texts, ["1.", "1.a)", "1.b)", "•", "2.", "2.a)", "", ""]);
        let d = WordDress { styles: &s, around: None, notes: None, page: None, note: None, printed: false };
        let all = numbered(&doc, &s);
        let l = para_look(&d, doc.para(&[1]).unwrap(), all[1].as_deref(), 0.0);
        assert_eq!((l.set.left, l.set.first), (42.0, -21.0));
        assert!(l.set.marker.unwrap().look.bold);
    }

    #[test]
    fn cells_look_as_their_table_wants() {
        let s = styles();
        let cell = json!({"type": "table_cell", "attrs": {}, "content": [{"type": "paragraph"}]});
        let mut own = cell.clone();
        own["attrs"]["box"] = json!("border-top:none;background:#123456;");
        let row = |c: Vec<&Value>| json!({"type": "table_row", "attrs": {}, "content": c});
        let doc = Doc::from_json(&json!({"content": [{"type": "table", "attrs": {"tblpr": "x", "view": {"style": "T", "firstRow": true, "bands": true}}, "content": [row(vec![&cell, &cell]), row(vec![&cell, &own]), row(vec![&cell, &cell])]}]}));
        let t = doc.table(&[0]).unwrap();
        let look = TableLook::new(&s, t);
        let wide = |c: &CellLook| c.lines.map(|l| l.map_or(0.0, |l| l.width));
        let (a, b, c) = (look.cell(t, 0, 0, 3), look.cell(t, 1, 1, 3), look.cell(t, 2, 0, 3));
        assert_eq!((wide(&a), a.fill, a.props.bold), ([1.0, 0.0, 2.0, 0.0], Some(Ink::rgb(0xdddddd)), Some(true)));
        assert_eq!((wide(&b), b.fill, b.own), ([0.0, 0.0, 0.5, 0.0], Some(Ink::rgb(0x123456)), [true, false, false, false]));
        assert_eq!((wide(&c), c.fill), ([0.5, 0.0, 0.0, 0.0], None));
        // the space after paragraphs is that of the table's style
        let d = WordDress { styles: &s, around: Some(&a.props), notes: None, page: None, note: None, printed: false };
        let l = para_look(&d, &para(json!({})), None, 0.0);
        assert_eq!((l.after, l.set.leading), (0.0, Leading::Times(1.0)));
        assert_eq!(RowRules::of(&Row { attrs: json!({"trpr": "<w:trPr><w:trHeight w:val=\"400\" w:hRule=\"exact\"/><w:tblHeader/></w:trPr>"}).as_object().unwrap().clone(), cells: vec![] }).least, 20.0);
    }
}
