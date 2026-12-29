//! PowerPoint files (.pptx) for the editor: each slide's shapes, pictures and
//! text as a model the page can show and change, and the changes written back
//! into the original slide XML. Everything the editor does not change (effects,
//! animations, notes, charts) is kept as it was.
//!
//! Text uses the same paragraph and mark model as the Word editor, so the same
//! formatting commands work on slides.

use std::collections::{BTreeSet, HashMap, HashSet};

use anyhow::{Context, Result, anyhow, bail};
use serde_json::{Map, Value, json};

use crate::docx::{Rels, mime_of, rels_path, resolve};
use crate::ooxml::{Kind, Package};
use crate::xml::{self, El, Node, esc_attr, esc_text};

mod pieces;
use pieces::Adding;
pub use pieces::Piece;

const CT_SLIDE: &str = "application/vnd.openxmlformats-officedocument.presentationml.slide+xml";
const P_NS: &str = "http://schemas.openxmlformats.org/presentationml/2006/main";
const A_NS: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const R_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const EMU_PT: f64 = 12700.0;

/// A blank 16:9 presentation with one title slide (made from python-pptx's
/// default template, MIT licence).
static BLANK: &[u8] = include_bytes!("blank.pptx");

struct PartDoc {
    part: String,
    dir: String,
    doc: xml::Doc,
    rels: Rels,
}

impl PartDoc {
    fn load(pkg: &Package, part: &str) -> Result<PartDoc> {
        let doc = xml::parse(&pkg.read(part)?).with_context(|| format!("reading {part}"))?;
        let rels = Rels::parse(pkg.read(&rels_path(part)).ok())?;
        Ok(PartDoc {
            part: part.to_string(),
            dir: dir_of(part),
            doc,
            rels,
        })
    }

    /// The part a relationship of a given type points to.
    fn target(&self, typ: &str) -> Option<String> {
        self.rels
            .of_type(typ)
            .map(|r| resolve(&self.dir, &r.target))
    }

    fn sp_tree(&self) -> Option<&El> {
        self.doc.root.child("p:cSld")?.child("p:spTree")
    }
}

/// Notes and comments belong to one slide.
fn stays_on_a_copy(r: &crate::docx::Rel) -> bool {
    !r.typ.ends_with("/notesSlide") && !r.typ.ends_with("/comments")
}

fn dir_of(part: &str) -> String {
    part.rsplit_once('/')
        .map(|(d, _)| d.to_string())
        .unwrap_or_default()
}

struct Slide {
    key: String,
    /// where the slide lives in the file (none yet for a slide added in this session)
    part: Option<String>,
    doc: xml::Doc,
    rels: Rels,
    layout: String,
}

struct NewMedia {
    part: String,
    ext: String,
    typ: String,
    data: Vec<u8>,
}

#[derive(Default, Clone)]
struct Theme {
    colors: HashMap<String, String>,
    major: String,
    minor: String,
    major_ea: String,
    minor_ea: String,
}

pub struct PptDoc {
    pkg: Package,
    pres: xml::Doc,
    pres_rels: Rels,
    slides: Vec<Slide>,
    parts: HashMap<String, PartDoc>,
    themes: HashMap<String, Theme>,
    media: Vec<NewMedia>,
    /// Shapes that were copied and put on a slide again
    pieces: Vec<Piece>,
    next_new: usize,
    table_styles: Option<xml::Doc>,
    /// Tells the files apart that are open
    number: u64,
}

// ---------------------------------------------------------------- text levels

/// Text formatting at one outline level, gathered from the master, the layout
/// and the shape itself.
#[derive(Clone, Default, Debug)]
struct Lvl {
    sz: Option<f64>,
    b: Option<bool>,
    i: Option<bool>,
    u: Option<bool>,
    color: Option<String>,
    latin: Option<String>,
    ea: Option<String>,
    algn: Option<String>,
    mar_l: Option<i64>,
    indent: Option<i64>,
    /// Some(None): no bullet; Some(Some(c)): this bullet ("#" numbers the paragraphs)
    bu: Option<Option<String>>,
    /// how they are numbered (arabicPeriod, alphaLcParenR, ...), and from where
    num: String,
    start: i64,
    bu_font: Option<String>,
    /// its own colour, and its size against the text
    bu_color: Option<String>,
    bu_size: Option<f64>,
    spc_bef: Option<Gap>,
    spc_aft: Option<Gap>,
    ln: Option<f64>,
    /// lines this many points apart, whatever the font says
    ln_pts: Option<f64>,
}

/// Space between paragraphs: points, or a share of the line.
#[derive(Clone, Copy, Debug)]
enum Gap {
    Points(f64),
    Lines(f64),
}

type Levels = Vec<Lvl>;

fn new_levels() -> Levels {
    vec![Lvl::default(); 9]
}

/// Colours are worked out against the theme and the master's colour map.
struct Ctx<'a> {
    theme: &'a Theme,
    map: HashMap<String, String>,
}

impl Ctx<'_> {
    fn scheme(&self, name: &str) -> Option<String> {
        let mapped = self.map.get(name).map(String::as_str).unwrap_or(name);
        self.theme.colors.get(mapped).cloned()
    }

    fn font(&self, face: &str) -> Option<String> {
        let f = match face {
            "+mj-lt" => &self.theme.major,
            "+mn-lt" => &self.theme.minor,
            "+mj-ea" => &self.theme.major_ea,
            "+mn-ea" => &self.theme.minor_ea,
            "+mj-cs" | "+mn-cs" => return None,
            f => f,
        };
        (!f.is_empty()).then(|| f.to_string())
    }

    /// The colour inside a fill or colour element (a:solidFill, a:fgClr, ...).
    fn color(&self, holder: &El) -> Option<String> {
        for c in holder.elements() {
            let base = match c.name.as_str() {
                "a:srgbClr" => c.attr("val").map(hex6),
                "a:schemeClr" => c.attr("val").and_then(|v| self.scheme(v)),
                "a:sysClr" => c.attr("lastClr").map(hex6).or_else(|| match c.attr("val") {
                    Some("window") => Some("FFFFFF".into()),
                    _ => Some("000000".into()),
                }),
                "a:prstClr" => c.attr("val").map(preset_color).map(str::to_string),
                "a:scrgbClr" => {
                    let p =
                        |k| c.attr(k).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0) / 100000.0;
                    let g = |x: f64| (x.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8;
                    Some(format!(
                        "{:02X}{:02X}{:02X}",
                        g(p("r")),
                        g(p("g")),
                        g(p("b"))
                    ))
                }
                _ => continue,
            }?;
            return Some(modify(&base, c));
        }
        None
    }

    /// A colour with how much of what is under it shows through: 6 or 8 digits.
    fn paint(&self, holder: &El) -> Option<String> {
        let c = self.color(holder)?;
        let alpha = holder
            .elements()
            .find_map(|e| e.child("a:alpha"))
            .and_then(|a| a.attr("val"))
            .and_then(|v| v.parse::<f64>().ok())
            .map(|v| (v / 100000.0).clamp(0.0, 1.0));
        Some(match alpha {
            Some(a) if a < 1.0 => format!("{c}{:02X}", (a * 255.0).round() as u8),
            _ => c,
        })
    }

    /// A gradient, as CSS.
    fn gradient(&self, g: &El) -> Option<String> {
        let n = |e: &El, k| e.attr(k).and_then(|v| v.parse::<f64>().ok());
        let mut stops: Vec<(f64, String)> = g
            .child("a:gsLst")?
            .elements()
            .filter_map(|s| Some((n(s, "pos")? / 1000.0, self.paint(s)?)))
            .collect();
        stops.sort_by(|a, b| a.0.total_cmp(&b.0));
        if stops.len() < 2 {
            return stops.pop().map(|s| s.1);
        }
        let list: Vec<String> = stops
            .iter()
            .map(|(at, c)| format!("#{c} {}%", round2(*at)))
            .collect();
        let list = list.join(",");
        Some(if g.child("a:path").is_some() {
            format!("radial-gradient({list})")
        } else {
            // 0 is from left to right here, from bottom to top in CSS
            let ang = g.child("a:lin").and_then(|l| n(l, "ang")).unwrap_or(0.0) / 60000.0;
            format!("linear-gradient({}deg,{list})", round2(ang + 90.0))
        })
    }

    fn fill(&self, sp_pr: Option<&El>) -> Option<Value> {
        let sp_pr = sp_pr?;
        for c in sp_pr.elements() {
            match c.name.as_str() {
                "a:noFill" => return Some(json!("none")),
                "a:solidFill" => return self.paint(c).map(Value::from),
                "a:gradFill" => return self.gradient(c).map(Value::from),
                "a:pattFill" => {
                    return c
                        .child("a:fgClr")
                        .and_then(|f| self.color(f))
                        .map(Value::from);
                }
                _ => {}
            }
        }
        None
    }

    /// The colour of text: of a gradient, its first one.
    fn text_color(&self, rpr: &El) -> Option<String> {
        rpr.elements().find_map(|c| match c.name.as_str() {
            "a:solidFill" => self.color(c),
            "a:gradFill" => self.color(c.child("a:gsLst")?.elements().next()?),
            "a:pattFill" => self.color(c.child("a:fgClr")?),
            _ => None,
        })
    }

    fn apply_rpr(&self, l: &mut Lvl, rpr: &El) {
        if let Some(sz) = rpr.attr("sz").and_then(|v| v.parse::<f64>().ok()) {
            l.sz = Some(sz / 100.0);
        }
        if let Some(b) = rpr.attr("b") {
            l.b = Some(b == "1" || b == "true");
        }
        if let Some(i) = rpr.attr("i") {
            l.i = Some(i == "1" || i == "true");
        }
        if let Some(u) = rpr.attr("u") {
            l.u = Some(u != "none");
        }
        if let Some(f) = self.text_color(rpr) {
            l.color = Some(f);
        }
        if let Some(f) = rpr
            .child("a:latin")
            .and_then(|e| e.attr("typeface"))
            .and_then(|f| self.font(f))
        {
            l.latin = Some(f);
        }
        if let Some(f) = rpr
            .child("a:ea")
            .and_then(|e| e.attr("typeface"))
            .and_then(|f| self.font(f))
        {
            l.ea = Some(f);
        }
    }

    fn apply_ppr(&self, l: &mut Lvl, p: &El) {
        if let Some(a) = p.attr("algn") {
            l.algn = Some(a.to_string());
        }
        if let Some(v) = p.attr("marL").and_then(|v| v.parse().ok()) {
            l.mar_l = Some(v);
        }
        if let Some(v) = p.attr("indent").and_then(|v| v.parse().ok()) {
            l.indent = Some(v);
        }
        for c in p.elements() {
            match c.name.as_str() {
                "a:lnSpc" => match spacing(c) {
                    Some(Gap::Lines(v)) => (l.ln, l.ln_pts) = (Some(v), None),
                    Some(Gap::Points(v)) => l.ln_pts = Some(v),
                    None => {}
                },
                "a:spcBef" => l.spc_bef = spacing(c).or(l.spc_bef),
                "a:spcAft" => l.spc_aft = spacing(c).or(l.spc_aft),
                "a:buNone" => l.bu = Some(None),
                "a:buChar" => l.bu = Some(c.attr("char").map(str::to_string)),
                "a:buAutoNum" => {
                    l.bu = Some(Some("#".into()));
                    l.num = c.attr("type").unwrap_or("arabicPeriod").to_string();
                    l.start = c.attr("startAt").and_then(|v| v.parse().ok()).unwrap_or(1);
                }
                "a:buFont" => l.bu_font = c.attr("typeface").map(str::to_string),
                "a:buClr" => l.bu_color = self.color(c),
                "a:buClrTx" => l.bu_color = None,
                "a:buSzPct" => {
                    l.bu_size = c
                        .attr("val")
                        .and_then(|v| v.trim_end_matches('%').parse::<f64>().ok())
                        .map(|v| if v > 400.0 { v / 100000.0 } else { v / 100.0 });
                }
                "a:buSzTx" | "a:buSzPts" => l.bu_size = None,
                "a:defRPr" => self.apply_rpr(l, c),
                _ => {}
            }
        }
    }

    /// A list style (a:lstStyle, p:titleStyle, ...): a:defPPr, then a:lvl1pPr to a:lvl9pPr.
    fn apply_list(&self, levels: &mut Levels, list: Option<&El>) {
        let Some(list) = list else { return };
        if let Some(d) = list.child("a:defPPr") {
            for l in levels.iter_mut() {
                self.apply_ppr(l, d);
            }
        }
        for (n, l) in levels.iter_mut().enumerate() {
            if let Some(p) = list.child(&format!("a:lvl{}pPr", n + 1)) {
                self.apply_ppr(l, p);
            }
        }
    }
}

fn spacing(e: &El) -> Option<Gap> {
    let n = |k| {
        e.child(k)
            .and_then(|e| e.attr("val"))
            .and_then(|v| v.parse::<f64>().ok())
    };
    n("a:spcPts")
        .map(|v| Gap::Points(v / 100.0))
        .or_else(|| n("a:spcPct").map(|v| Gap::Lines(v / 100000.0)))
}

fn preset_color(name: &str) -> &'static str {
    match name {
        "white" => "FFFFFF",
        "red" => "FF0000",
        "green" => "008000",
        "blue" => "0000FF",
        "yellow" => "FFFF00",
        "gray" | "grey" => "808080",
        "orange" => "FFA500",
        _ => "000000",
    }
}

/// A colour as six hex digits; anything else in the file becomes black.
/// (Colours and font names end up in the page's CSS.)
fn hex6(v: &str) -> String {
    if v.len() == 6 && v.bytes().all(|b| b.is_ascii_hexdigit()) {
        v.to_uppercase()
    } else {
        "000000".into()
    }
}

fn hex_rgb(h: &str) -> (f64, f64, f64) {
    let v = u32::from_str_radix(h.get(..6).unwrap_or("000000"), 16).unwrap_or(0);
    (
        ((v >> 16) & 255) as f64,
        ((v >> 8) & 255) as f64,
        (v & 255) as f64,
    )
}

fn rgb_hex(r: f64, g: f64, b: f64) -> String {
    let c = |x: f64| x.round().clamp(0.0, 255.0) as u8;
    format!("{:02X}{:02X}{:02X}", c(r), c(g), c(b))
}

fn to_hsl(r: f64, g: f64, b: f64) -> (f64, f64, f64) {
    let (r, g, b) = (r / 255.0, g / 255.0, b / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let l = (max + min) / 2.0;
    if max == min {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 {
        d / (2.0 - max - min)
    } else {
        d / (max + min)
    };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h / 6.0, s, l)
}

fn from_hsl(h: f64, s: f64, l: f64) -> (f64, f64, f64) {
    if s == 0.0 {
        return (l * 255.0, l * 255.0, l * 255.0);
    }
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let f = |mut t: f64| {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            p + (q - p) * 6.0 * t
        } else if t < 0.5 {
            q
        } else if t < 2.0 / 3.0 {
            p + (q - p) * (2.0 / 3.0 - t) * 6.0
        } else {
            p
        }
    };
    (
        f(h + 1.0 / 3.0) * 255.0,
        f(h) * 255.0,
        f(h - 1.0 / 3.0) * 255.0,
    )
}

fn to_linear(c: f64) -> f64 {
    let c = c / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn to_srgb(c: f64) -> f64 {
    let c = c.clamp(0.0, 1.0);
    255.0
        * if c <= 0.0031308 {
            c * 12.92
        } else {
            1.055 * c.powf(1.0 / 2.4) - 0.055
        }
}

/// Apply a colour's modifiers (lumMod, lumOff, tint, shade, satMod).
fn modify(base: &str, c: &El) -> String {
    let (mut r, mut g, mut b) = hex_rgb(base);
    for m in c.elements() {
        let v = m
            .attr("val")
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(100000.0)
            / 100000.0;
        match m.name.as_str() {
            "a:lumMod" | "a:lumOff" | "a:satMod" => {
                let (h, mut s, mut l) = to_hsl(r, g, b);
                match m.name.as_str() {
                    "a:lumMod" => l *= v,
                    "a:lumOff" => l += v,
                    _ => s *= v,
                }
                (r, g, b) = from_hsl(h, s.clamp(0.0, 1.0), l.clamp(0.0, 1.0));
            }
            // lighter and darker are mixed in linear light, as Office does
            "a:tint" => {
                for c in [&mut r, &mut g, &mut b] {
                    *c = to_srgb(to_linear(*c) * v + (1.0 - v));
                }
            }
            "a:shade" => {
                for c in [&mut r, &mut g, &mut b] {
                    *c = to_srgb(to_linear(*c) * v);
                }
            }
            _ => {}
        }
    }
    rgb_hex(r, g, b)
}

// ---------------------------------------------------------------- placeholders

#[derive(Clone, Debug)]
struct Ph {
    typ: String,
    idx: Option<String>,
}

fn nv_pr(shape: &El) -> Option<&El> {
    let nv = shape.elements().find(|e| e.name.starts_with("p:nv"))?;
    nv.child("p:nvPr")
}

fn ph_of(shape: &El) -> Option<Ph> {
    let ph = nv_pr(shape)?.child("p:ph")?;
    Some(Ph {
        typ: ph.attr("type").unwrap_or("obj").to_string(),
        idx: ph.attr("idx").map(str::to_string),
    })
}

/// The master's kind of placeholder for a placeholder type.
fn master_kind(t: &str) -> &str {
    match t {
        "title" | "ctrTitle" => "title",
        "dt" | "ftr" | "sldNum" => t,
        _ => "body",
    }
}

fn same_kind(a: &str, b: &str) -> bool {
    a == b || master_kind(a) == master_kind(b) && master_kind(a) == "title"
}

/// The placeholder in a layout or master that a slide's placeholder takes after.
fn find_ph<'a>(tree: &'a El, ph: &Ph, master: bool) -> Option<&'a El> {
    let shapes: Vec<&El> = tree.elements().filter(|e| ph_of(e).is_some()).collect();
    if master {
        let want = master_kind(&ph.typ);
        return shapes
            .into_iter()
            .find(|e| master_kind(&ph_of(e).unwrap().typ) == want);
    }
    if let Some(idx) = &ph.idx
        && let Some(e) = shapes
            .iter()
            .find(|e| ph_of(e).unwrap().idx.as_deref() == Some(idx))
    {
        return Some(e);
    }
    shapes
        .into_iter()
        .find(|e| same_kind(&ph_of(e).unwrap().typ, &ph.typ))
}

fn sp_pr(shape: &El) -> Option<&El> {
    shape.child("p:spPr").or_else(|| shape.child("p:grpSpPr"))
}

fn xfrm_of(shape: &El) -> Option<&El> {
    if shape.name == "p:graphicFrame" {
        return shape.child("p:xfrm");
    }
    sp_pr(shape)?.child("a:xfrm")
}

#[derive(Clone, Copy, Default, Debug)]
struct Geom {
    x: i64,
    y: i64,
    w: i64,
    h: i64,
}

fn geom_of(x: &El) -> Option<Geom> {
    let off = x.child("a:off")?;
    let ext = x.child("a:ext")?;
    let n = |e: &El, k| e.attr(k).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
    Some(Geom {
        x: n(off, "x"),
        y: n(off, "y"),
        w: n(ext, "cx"),
        h: n(ext, "cy"),
    })
}

// ---------------------------------------------------------------- reading

impl PptDoc {
    pub fn open(bytes: Vec<u8>) -> Result<PptDoc> {
        let pkg = Package::from_bytes(bytes)?;
        if pkg.kind != Kind::PowerPoint {
            bail!("not a PowerPoint file");
        }
        let pres_part = "ppt/presentation.xml";
        let pres = xml::parse(&pkg.read(pres_part)?)?;
        let pres_rels = Rels::parse(pkg.read(&rels_path(pres_part)).ok())?;
        let table_styles = pres_rels
            .of_type("/tableStyles")
            .and_then(|r| pkg.read(&resolve("ppt", &r.target)).ok())
            .and_then(|b| xml::parse(&b).ok());
        static NUMBER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let mut doc = PptDoc {
            pkg,
            pres,
            pres_rels,
            slides: Vec::new(),
            parts: HashMap::new(),
            themes: HashMap::new(),
            media: Vec::new(),
            pieces: Vec::new(),
            next_new: 1,
            table_styles,
            number: NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        };
        // masters and their layouts, so that new slides can use any layout
        let masters: Vec<String> = doc
            .pres
            .root
            .child("p:sldMasterIdLst")
            .map(|l| {
                l.elements()
                    .filter_map(|e| e.attr("r:id"))
                    .filter_map(|id| doc.pres_rels.get(id))
                    .map(|r| resolve("ppt", &r.target))
                    .collect()
            })
            .unwrap_or_default();
        for m in masters {
            doc.load_master(&m)?;
        }
        let ids: Vec<String> = doc
            .pres
            .root
            .child("p:sldIdLst")
            .map(|l| {
                l.elements()
                    .filter_map(|e| e.attr("r:id").map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        for id in ids {
            let Some(rel) = doc.pres_rels.get(&id) else {
                continue;
            };
            let part = resolve("ppt", &rel.target);
            let pd = PartDoc::load(&doc.pkg, &part)?;
            let layout = pd.target("/slideLayout").unwrap_or_default();
            if !layout.is_empty() && !doc.parts.contains_key(&layout) {
                let l = PartDoc::load(&doc.pkg, &layout)?;
                if let Some(m) = l.target("/slideMaster") {
                    doc.load_master(&m)?;
                }
                doc.parts.insert(layout.clone(), l);
            }
            doc.slides.push(Slide {
                key: part.clone(),
                part: Some(part),
                doc: pd.doc,
                rels: pd.rels,
                layout,
            });
        }
        Ok(doc)
    }

    pub fn blank() -> Result<PptDoc> {
        PptDoc::open(BLANK.to_vec())
    }

    fn load_master(&mut self, part: &str) -> Result<()> {
        if self.parts.contains_key(part) {
            return Ok(());
        }
        let m = PartDoc::load(&self.pkg, part)?;
        if let Some(t) = m.target("/theme")
            && !self.themes.contains_key(&t)
        {
            let th = xml::parse(&self.pkg.read(&t)?)?;
            self.themes.insert(t, read_theme(&th.root));
        }
        let layouts: Vec<String> = m
            .rels
            .list
            .iter()
            .filter(|r| r.typ.ends_with("/slideLayout"))
            .map(|r| resolve(&m.dir, &r.target))
            .collect();
        self.parts.insert(part.to_string(), m);
        for l in layouts {
            if !self.parts.contains_key(&l)
                && let Ok(pd) = PartDoc::load(&self.pkg, &l)
            {
                self.parts.insert(l, pd);
            }
        }
        Ok(())
    }

    fn master_of(&self, layout: &str) -> Option<&PartDoc> {
        let l = self.parts.get(layout)?;
        self.parts.get(&l.target("/slideMaster")?)
    }

    fn ctx_for(&self, layout: &str) -> Ctx<'_> {
        static EMPTY: std::sync::OnceLock<Theme> = std::sync::OnceLock::new();
        let master = self.master_of(layout);
        let theme = master
            .and_then(|m| m.target("/theme"))
            .and_then(|t| self.themes.get(&t))
            .unwrap_or_else(|| EMPTY.get_or_init(Theme::default));
        let mut map = HashMap::new();
        if let Some(cm) = master.and_then(|m| m.doc.root.child("p:clrMap")) {
            for (k, v) in &cm.attrs {
                map.insert(k.clone(), v.clone());
            }
        }
        for (k, v) in [
            ("bg1", "lt1"),
            ("tx1", "dk1"),
            ("bg2", "lt2"),
            ("tx2", "dk2"),
        ] {
            map.entry(k.to_string()).or_insert_with(|| v.to_string());
        }
        Ctx { theme, map }
    }

    fn size(&self) -> (i64, i64) {
        let s = self.pres.root.child("p:sldSz");
        let n = |k, d| {
            s.and_then(|s| s.attr(k))
                .and_then(|v| v.parse().ok())
                .unwrap_or(d)
        };
        (n("cx", 12192000), n("cy", 6858000))
    }

    /// Everything the editor shows, as JSON.
    pub fn model(&self) -> Result<Value> {
        let (cx, cy) = self.size();
        let mut layouts = Vec::new();
        let mut keys: Vec<&String> = self
            .parts
            .keys()
            .filter(|k| k.contains("slideLayout"))
            .collect();
        keys.sort_by_key(|k| part_number(k));
        for k in keys {
            layouts.push(self.layout_model(k));
        }
        let slides: Vec<Value> = self.slides.iter().map(|s| self.slide_model(s)).collect();
        let theme = self
            .master_of(self.slides.first().map(|s| s.layout.as_str()).unwrap_or(""))
            .and_then(|m| m.target("/theme"));
        let th = theme
            .and_then(|t| self.themes.get(&t))
            .cloned()
            .unwrap_or_default();
        Ok(json!({
            "size": {"cx": cx, "cy": cy},
            "theme": {"major": th.major, "minor": th.minor, "majorEa": th.major_ea, "minorEa": th.minor_ea, "link": th.colors.get("hlink")},
            "layouts": layouts,
            "slides": slides,
        }))
    }

    fn layout_model(&self, key: &str) -> Value {
        let l = &self.parts[key];
        let name = l
            .doc
            .root
            .child("p:cSld")
            .and_then(|c| c.attr("name"))
            .unwrap_or("")
            .to_string();
        let ctx = self.ctx_for(key);
        // shapes on the layout and (unless it hides them) the master, under the slide's own
        let mut under = Vec::new();
        let show_master = l.doc.root.attr("showMasterSp") != Some("0");
        let master = self.master_of(key);
        if show_master && let Some(m) = master {
            self.collect_under(m, &ctx, &mut under);
        }
        self.collect_under(l, &ctx, &mut under);
        let bg = self
            .background(&l.doc.root, &l.dir, &l.rels, &ctx)
            .or_else(|| master.and_then(|m| self.background(&m.doc.root, &m.dir, &m.rels, &ctx)))
            .unwrap_or(json!({"color": ctx.scheme("bg1").unwrap_or_else(|| "FFFFFF".into())}));
        json!({"key": key, "name": name, "under": under, "bg": bg})
    }

    fn collect_under(&self, pd: &PartDoc, ctx: &Ctx, out: &mut Vec<Value>) {
        let Some(tree) = pd.sp_tree() else { return };
        for e in tree.elements() {
            if ph_of(e).is_some() || !is_shape(&e.name) {
                continue;
            }
            let src = Src {
                dir: &pd.dir,
                rels: &pd.rels,
                layout: None,
                master: None,
            };
            if let Some(v) = self.shape(e, ctx, &src, false, (1.0, 1.0)) {
                out.push(v);
            }
        }
    }

    fn background(&self, root: &El, dir: &str, rels: &Rels, ctx: &Ctx) -> Option<Value> {
        let bg = root.child("p:cSld")?.child("p:bg")?;
        if let Some(pr) = bg.child("p:bgPr") {
            if let Some(b) = pr.child("a:blipFill")
                && let Some(key) = blip_key(b, dir, rels)
            {
                return Some(json!({"img": key}));
            }
            if let Some(v) = ctx.fill(Some(pr)) {
                return Some(json!({"color": v}));
            }
        }
        if let Some(r) = bg.child("p:bgRef") {
            return ctx.color(r).map(|c| json!({"color": c}));
        }
        None
    }

    fn slide_model(&self, s: &Slide) -> Value {
        let ctx = self.ctx_for(&s.layout);
        let dir = s
            .part
            .as_deref()
            .map(dir_of)
            .unwrap_or_else(|| "ppt/slides".into());
        let src = Src {
            dir: &dir,
            rels: &s.rels,
            layout: self.parts.get(&s.layout),
            master: self.master_of(&s.layout),
        };
        let mut shapes = Vec::new();
        if let Some(tree) = s.doc.root.child("p:cSld").and_then(|c| c.child("p:spTree")) {
            for (nth, e) in tree.elements().filter(|e| is_shape(&e.name)).enumerate() {
                if let Some(mut v) = self.shape(e, &ctx, &src, true, (1.0, 1.0)) {
                    v["n"] = json!(nth);
                    shapes.push(v);
                }
            }
        }
        let bg = self.background(&s.doc.root, &dir, &s.rels, &ctx);
        json!({
            "key": s.key,
            "layout": s.layout,
            "hidden": s.doc.root.attr("show") == Some("0"),
            "bg": bg,
            "shapes": shapes,
        })
    }

    /// One shape as JSON. `own` is true for the slide's own shapes, which can be edited.
    /// `scale` is how large a unit of its place is on the slide, across and down.
    fn shape(&self, e: &El, ctx: &Ctx, src: &Src, own: bool, scale: (f64, f64)) -> Option<Value> {
        let e = if e.name == "mc:AlternateContent" {
            let pick = e.child("mc:Fallback").or_else(|| e.child("mc:Choice"))?;
            let inner = pick.elements().find(|c| is_shape(&c.name))?;
            let mut v = self.shape(inner, ctx, src, false, scale)?;
            v["locked"] = json!(true);
            return Some(v);
        } else {
            e
        };
        let ph = ph_of(e);
        let (lph, mph) = match (&ph, src.layout, src.master) {
            (Some(ph), l, m) => (
                l.and_then(|l| l.sp_tree())
                    .and_then(|t| find_ph(t, ph, false)),
                m.and_then(|m| m.sp_tree())
                    .and_then(|t| find_ph(t, ph, true)),
            ),
            _ => (None, None),
        };
        let g = xfrm_of(e)
            .and_then(geom_of)
            .or_else(|| lph.and_then(xfrm_of).and_then(geom_of))
            .or_else(|| mph.and_then(xfrm_of).and_then(geom_of))?;
        let x = xfrm_of(e)
            .or_else(|| lph.and_then(xfrm_of))
            .or_else(|| mph.and_then(xfrm_of));
        let rot = x
            .and_then(|x| x.attr("rot"))
            .and_then(|v| v.parse::<f64>().ok())
            .unwrap_or(0.0)
            / 60000.0;
        let mut v = json!({
            "name": e.elements().next().and_then(|nv| nv.child("p:cNvPr")).and_then(|c| c.attr("name")).unwrap_or(""),
            "x": g.x, "y": g.y, "w": g.w, "h": g.h,
            "rot": rot,
            "flipH": x.and_then(|x| x.attr("flipH")) == Some("1"),
            "flipV": x.and_then(|x| x.attr("flipV")) == Some("1"),
        });
        if let Some(ph) = &ph {
            v["ph"] = json!(ph.typ);
        }
        match e.name.as_str() {
            "p:sp" | "p:cxnSp" => {
                let spr = sp_pr(e);
                let style = e.child("p:style");
                let geom = spr
                    .and_then(|s| s.child("a:prstGeom"))
                    .and_then(|g| g.attr("prst"))
                    .unwrap_or(if spr.and_then(|s| s.child("a:custGeom")).is_some() {
                        "custom"
                    } else {
                        "rect"
                    });
                v["kind"] = json!(if e.name == "p:cxnSp" { "line" } else { "shape" });
                v["geom"] = json!(geom);
                let adjust: Map<String, Value> = spr
                    .and_then(|s| s.child("a:prstGeom")?.child("a:avLst"))
                    .into_iter()
                    .flat_map(|l| l.elements())
                    .filter_map(|g| {
                        let n = g.attr("fmla")?.strip_prefix("val ")?.trim();
                        Some((g.attr("name")?.to_string(), json!(n.parse::<i64>().ok()?)))
                    })
                    .collect();
                if !adjust.is_empty() {
                    v["adj"] = json!(adjust);
                }
                let fill = ctx.fill(spr).or_else(|| {
                    let r = style?.child("a:fillRef")?;
                    (r.attr("idx").unwrap_or("0") != "0")
                        .then(|| ctx.color(r).map(Value::from))
                        .flatten()
                });
                v["fill"] = fill.unwrap_or(Value::Null);
                if let Some(g) = spr.and_then(|s| s.child("a:custGeom")) {
                    v["paths"] = json!(free_paths(g, x.and_then(geom_of).unwrap_or_default()));
                }
                if let Some(key) = spr
                    .and_then(|s| s.child("a:blipFill"))
                    .and_then(|b| blip_key(b, src.dir, src.rels))
                {
                    v["fillImg"] = json!(key);
                }
                v["line"] = line_of(spr, style, ctx);
                if e.name == "p:sp" {
                    if let Some(tb) = e.child("p:txBody") {
                        v["text"] =
                            self.text_body(tb, e, ph.as_ref(), lph, mph, ctx, style, src.master);
                    } else if own && ph.is_some() {
                        v["text"] = self.text_body(
                            &El::new("p:txBody"),
                            e,
                            ph.as_ref(),
                            lph,
                            mph,
                            ctx,
                            style,
                            src.master,
                        );
                    }
                }
            }
            "p:pic" => {
                v["kind"] = json!("pic");
                let bf = e.child("p:blipFill");
                v["img"] = bf
                    .and_then(|b| blip_key(b, src.dir, src.rels))
                    .map(Value::from)
                    .unwrap_or(Value::Null);
                if let Some(r) = bf.and_then(|b| b.child("a:srcRect")) {
                    let n =
                        |k| r.attr(k).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0) / 100000.0;
                    v["crop"] = json!([n("l"), n("t"), n("r"), n("b")]);
                }
                v["line"] = line_of(sp_pr(e), e.child("p:style"), ctx);
            }
            "p:graphicFrame" => {
                let data = e.child("a:graphic").and_then(|g| g.child("a:graphicData"));
                let uri = data.and_then(|d| d.attr("uri")).unwrap_or("");
                if let Some(tbl) = data.and_then(|d| d.child("a:tbl")) {
                    v["kind"] = json!("table");
                    v["table"] = self.table(tbl, ctx);
                    // its real size: PowerPoint goes by the columns and rows, not the frame
                    let (w, h) = table_size(tbl);
                    if w > 0 && h > 0 {
                        v["w"] = json!(w);
                        v["h"] = json!(h);
                    }
                } else {
                    v["kind"] = json!("other");
                    v["what"] = json!(if uri.contains("chart") {
                        "chart"
                    } else if uri.contains("diagram") {
                        "diagram"
                    } else {
                        "object"
                    });
                }
            }
            "p:grpSp" => {
                v["kind"] = json!("group");
                let mut kids = Vec::new();
                let gx = sp_pr(e).and_then(|s| s.child("a:xfrm"));
                let (off, ch) = match gx {
                    Some(x) => (
                        geom_of(x).unwrap_or(g),
                        Geom {
                            x: x.child("a:chOff")
                                .and_then(|c| c.attr("x"))
                                .and_then(|v| v.parse().ok())
                                .unwrap_or(g.x),
                            y: x.child("a:chOff")
                                .and_then(|c| c.attr("y"))
                                .and_then(|v| v.parse().ok())
                                .unwrap_or(g.y),
                            w: x.child("a:chExt")
                                .and_then(|c| c.attr("cx"))
                                .and_then(|v| v.parse().ok())
                                .unwrap_or(g.w),
                            h: x.child("a:chExt")
                                .and_then(|c| c.attr("cy"))
                                .and_then(|v| v.parse().ok())
                                .unwrap_or(g.h),
                        },
                    ),
                    None => (g, g),
                };
                let part = |of: i64, all: i64| if all > 0 { of as f64 / all as f64 } else { 1.0 };
                let sx = scale.0 * part(off.w, ch.w);
                let sy = scale.1 * part(off.h, ch.h);
                for (nth, c) in e.elements().filter(|c| is_shape(&c.name)).enumerate() {
                    if let Some(mut k) = self.shape(
                        c,
                        ctx,
                        &Src {
                            layout: None,
                            master: None,
                            ..*src
                        },
                        false,
                        (sx, sy),
                    ) {
                        // into the group's own frame, relative to its corner
                        let f = |k: &Value, n: &str| k[n].as_i64().unwrap_or(0) as f64;
                        k["x"] = json!(((f(&k, "x") - ch.x as f64) * sx).round() as i64);
                        k["y"] = json!(((f(&k, "y") - ch.y as f64) * sy).round() as i64);
                        k["w"] = json!((f(&k, "w") * sx).round() as i64);
                        k["h"] = json!((f(&k, "h") * sy).round() as i64);
                        k["n"] = json!(nth);
                        kids.push(k);
                    }
                }
                v["children"] = json!(kids);
            }
            _ => return None,
        }
        Some(v)
    }

    #[allow(clippy::too_many_arguments)]
    fn text_body(
        &self,
        tb: &El,
        shape: &El,
        ph: Option<&Ph>,
        lph: Option<&El>,
        mph: Option<&El>,
        ctx: &Ctx,
        style: Option<&El>,
        master: Option<&PartDoc>,
    ) -> Value {
        // the outline levels: presentation defaults, master text styles, master and
        // layout placeholders, then the shape's own list style
        let mut levels = new_levels();
        ctx.apply_list(&mut levels, self.pres.root.child("p:defaultTextStyle"));
        if let Some(ph) = ph {
            let styles = self.master_styles_for(shape, master);
            let which = match master_kind(&ph.typ) {
                "title" => "p:titleStyle",
                "body" => "p:bodyStyle",
                _ => "p:otherStyle",
            };
            ctx.apply_list(&mut levels, styles.and_then(|s| s.child(which)));
            ctx.apply_list(
                &mut levels,
                mph.and_then(|m| m.child("p:txBody"))
                    .and_then(|t| t.child("a:lstStyle")),
            );
            ctx.apply_list(
                &mut levels,
                lph.and_then(|m| m.child("p:txBody"))
                    .and_then(|t| t.child("a:lstStyle")),
            );
        }
        if let Some(c) = style
            .and_then(|s| s.child("a:fontRef"))
            .and_then(|r| ctx.color(r))
        {
            for l in levels.iter_mut() {
                l.color = Some(c.clone());
            }
        }
        ctx.apply_list(&mut levels, tb.child("a:lstStyle"));

        // the text frame: margins, anchoring and shrink-to-fit, inherited the same way
        let mut body = Map::new();
        let mut grows = false; // the shape becomes as high as its text
        for bp in [
            mph.and_then(|m| m.child("p:txBody"))
                .and_then(|t| t.child("a:bodyPr")),
            lph.and_then(|m| m.child("p:txBody"))
                .and_then(|t| t.child("a:bodyPr")),
            tb.child("a:bodyPr"),
        ]
        .into_iter()
        .flatten()
        {
            for (k, v) in &bp.attrs {
                body.insert(k.clone(), json!(v));
            }
            if let Some(n) = bp.child("a:normAutofit") {
                body.insert(
                    "scale".into(),
                    json!(
                        n.attr("fontScale")
                            .and_then(|v| v.parse::<f64>().ok())
                            .unwrap_or(100000.0)
                            / 100000.0
                    ),
                );
                body.insert(
                    "lnReduce".into(),
                    json!(
                        n.attr("lnSpcReduction")
                            .and_then(|v| v.parse::<f64>().ok())
                            .unwrap_or(0.0)
                            / 100000.0
                    ),
                );
            } else if bp.child("a:noAutofit").is_some() || bp.child("a:spAutoFit").is_some() {
                body.remove("scale");
                body.remove("lnReduce");
            }
            if ["a:normAutofit", "a:noAutofit", "a:spAutoFit"]
                .iter()
                .any(|k| bp.child(k).is_some())
            {
                grows = bp.child("a:spAutoFit").is_some();
            }
        }
        let n = |k: &str, d: i64| {
            body.get(k)
                .and_then(|v| v.as_str())
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(d)
        };
        let inset = [
            n("lIns", 91440),
            n("tIns", 45720),
            n("rIns", 91440),
            n("bIns", 45720),
        ];
        let anchor = body
            .get("anchor")
            .and_then(|v| v.as_str())
            .unwrap_or("t")
            .to_string();
        let wrap = body.get("wrap").and_then(|v| v.as_str()) != Some("none");
        let vert = body
            .get("vert")
            .and_then(|v| v.as_str())
            .unwrap_or("horz")
            .to_string();
        let scale = body.get("scale").and_then(|v| v.as_f64()).unwrap_or(1.0);
        let ln_reduce = body.get("lnReduce").and_then(|v| v.as_f64()).unwrap_or(0.0);

        json!({
            "anchor": anchor,
            "inset": inset,
            "wrap": wrap,
            "vert": vert,
            "scale": scale,
            "grows": grows,
            "doc": self.paragraphs(Some(tb), &levels, ctx, scale, ln_reduce),
        })
    }

    /// The paragraphs of a text body, as a document for the editor.
    fn paragraphs(
        &self,
        body: Option<&El>,
        levels: &Levels,
        ctx: &Ctx,
        scale: f64,
        ln_reduce: f64,
    ) -> Value {
        let mut paras: Vec<Value> = body
            .into_iter()
            .flat_map(|b| b.elements())
            .filter(|e| e.name == "a:p")
            .map(|p| self.paragraph(p, levels, ctx, scale, ln_reduce))
            .collect();
        if paras.is_empty() {
            paras
                .push(json!({"type": "paragraph", "attrs": look_of(&levels[0], scale, ln_reduce)}));
        }
        json!({"type": "doc", "content": paras})
    }

    /// The text styles of the slide's master (or, out of context, of any master).
    fn master_styles_for<'a>(&'a self, _shape: &El, master: Option<&'a PartDoc>) -> Option<&'a El> {
        master
            .or_else(|| self.parts.values().find(|p| p.part.contains("slideMaster")))
            .and_then(|m| m.doc.root.child("p:txStyles"))
    }

    fn paragraph(&self, p: &El, levels: &Levels, ctx: &Ctx, scale: f64, ln_reduce: f64) -> Value {
        let ppr = p.child("a:pPr");
        let lvl = ppr
            .and_then(|e| e.attr("lvl"))
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0)
            .min(8);
        let mut l = levels[lvl].clone();
        if let Some(ppr) = ppr {
            ctx.apply_ppr(&mut l, ppr);
        }
        let mut content = Vec::new();
        for c in p.elements() {
            match c.name.as_str() {
                "a:r" => {
                    let text = c.child("a:t").map(|t| t.text()).unwrap_or_default();
                    if text.is_empty() {
                        continue;
                    }
                    let marks = run_marks(c.child("a:rPr"), ctx);
                    let mut t = json!({"type": "text", "text": text});
                    if !marks.is_empty() {
                        t["marks"] = json!(marks);
                    }
                    content.push(t);
                }
                "a:br" => {
                    let marks = run_marks(c.child("a:rPr"), ctx);
                    let mut b = json!({"type": "hard_break"});
                    if !marks.is_empty() {
                        b["marks"] = json!(marks);
                    }
                    content.push(b);
                }
                "a:fld" => {
                    let label = c.child("a:t").map(|t| t.text()).unwrap_or_default();
                    content.push(json!({"type": "raw", "attrs": {"xml": c.to_xml(), "label": label, "kind": "field"}}));
                }
                _ => {}
            }
        }
        // an empty line takes its size from its end mark
        let end = p.child("a:endParaRPr");
        if content.is_empty()
            && let Some(e) = end
        {
            ctx.apply_rpr(&mut l, e);
        }
        // the paragraph's own alignment; the inherited one is part of its look (css)
        let align = ppr.and_then(|p| p.attr("algn")).map(align_of);
        let mut attrs = look_of(&l, scale, ln_reduce);
        attrs["lvl"] = json!(lvl);
        attrs["align"] = json!(align);
        if let Some(ppr) = ppr {
            attrs["ppr"] = json!(ppr.to_xml());
        }
        if let Some(e) = end {
            attrs["end"] = json!(e.to_xml());
            if content.is_empty() {
                // what is typed here looks like this
                attrs["typed"] = json!(run_marks(end, ctx));
            }
        }
        let mut v = json!({"type": "paragraph", "attrs": attrs});
        if !content.is_empty() {
            v["content"] = json!(content);
        }
        v
    }

    fn table(&self, tbl: &El, ctx: &Ctx) -> Value {
        let pr = tbl.child("a:tblPr");
        let on = |k| matches!(pr.and_then(|p| p.attr(k)), Some("1") | Some("true"));
        let cols: Vec<i64> = tbl
            .child("a:tblGrid")
            .map(|g| {
                g.elements()
                    .filter_map(|c| c.attr("w").and_then(|v| v.parse().ok()))
                    .collect()
            })
            .unwrap_or_default();
        let trs: Vec<&El> = tbl.elements().filter(|e| e.name == "a:tr").collect();
        // the table's style: written in the table, in the file, or known to PowerPoint
        let id = pr.and_then(|p| p.child("a:tableStyleId")).map(|e| e.text());
        let known = id.as_deref().and_then(known_table_style);
        let style = pr
            .and_then(|p| p.child("a:tableStyle"))
            .or_else(|| {
                let id = id.as_deref()?;
                self.table_styles
                    .as_ref()?
                    .root
                    .elements()
                    .find(|e| e.attr("styleId") == Some(id))
            })
            .or(known.as_ref());
        let parts = TableParts {
            style,
            rows: trs.len(),
            cols: cols.len(),
            first_row: on("firstRow"),
            last_row: on("lastRow"),
            first_col: on("firstCol"),
            last_col: on("lastCol"),
            band_row: on("bandRow"),
            band_col: on("bandCol"),
        };
        let mut rows = Vec::new();
        for (r, tr) in trs.iter().enumerate() {
            let mut cells = Vec::new();
            for (c, tc) in tr.elements().filter(|e| e.name == "a:tc").enumerate() {
                let on = |k| matches!(tc.attr(k), Some("1") | Some("true"));
                if on("hMerge") || on("vMerge") {
                    cells.push(json!({"skip": true}));
                    continue;
                }
                let n = |k| {
                    tc.attr(k)
                        .and_then(|v| v.parse::<usize>().ok())
                        .unwrap_or(1)
                        .max(1)
                };
                let (span, down) = (n("gridSpan"), n("rowSpan"));
                let look = parts.look(r, c, down, span, tc.child("a:tcPr"), ctx);
                cells.push(json!({
                    "text": self.cell_text(tc, &look, ctx),
                    "fill": look.fill,
                    "lines": look.lines.iter().map(|l| l.clone().flatten()).collect::<Vec<_>>(),
                    "span": span,
                    "rows": down,
                }));
            }
            rows.push(json!({"h": tr.attr("h").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0), "cells": cells}));
        }
        json!({"cols": cols, "rows": rows})
    }

    /// A cell's text, like a shape's: `anchor`, `inset`, `doc`.
    fn cell_text(&self, tc: &El, look: &Look, ctx: &Ctx) -> Value {
        let pr = tc.child("a:tcPr");
        let mut levels = new_levels();
        ctx.apply_list(&mut levels, self.pres.root.child("p:defaultTextStyle"));
        for l in levels.iter_mut() {
            l.color = look.color.clone().or(l.color.take());
            l.latin = look.latin.clone().or(l.latin.take());
            l.b = look.bold.or(l.b);
            l.i = look.italic.or(l.i);
        }
        let body = tc.child("a:txBody");
        ctx.apply_list(&mut levels, body.and_then(|b| b.child("a:lstStyle")));
        let n = |k: &str, d: i64| {
            pr.and_then(|p| p.attr(k))
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(d)
        };
        json!({
            "anchor": pr.and_then(|p| p.attr("anchor")).unwrap_or("t"),
            "inset": [n("marL", 91440), n("marT", 45720), n("marR", 91440), n("marB", 45720)],
            "wrap": true,
            "vert": pr.and_then(|p| p.attr("vert")).unwrap_or("horz"),
            "doc": self.paragraphs(body, &levels, ctx, 1.0, 0.0),
        })
    }

    /// The bytes and type of a picture, by the key the model gives it.
    pub fn media(&self, key: &str) -> Option<(Vec<u8>, &'static str)> {
        let ext = key.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        if let Some(m) = self.media.iter().find(|m| m.part == key) {
            return Some((m.data.clone(), mime_of(&ext)));
        }
        Some((self.pkg.read(key).ok()?, mime_of(&ext)))
    }

    /// Keep a new picture for saving; returns its key.
    pub fn add_image(&mut self, data: Vec<u8>, ext: &str) -> String {
        let ext = ext.trim_start_matches('.').to_ascii_lowercase();
        let mut n = 1;
        let part = loop {
            let p = format!("ppt/media/offsed{n}.{ext}");
            if !self.pkg.names.contains(&p) && !self.media.iter().any(|m| m.part == p) {
                break p;
            }
            n += 1;
        };
        self.media.push(NewMedia {
            part: part.clone(),
            typ: mime_of(&ext).into(),
            ext,
            data,
        });
        part
    }

    /// A new slide with the placeholders of a layout; returns its model.
    pub fn new_slide(&mut self, layout: &str) -> Result<Value> {
        let l = self
            .parts
            .get(layout)
            .ok_or_else(|| anyhow!("no such layout"))?;
        let mut sp = String::new();
        let mut id = 2;
        if let Some(tree) = l.sp_tree() {
            for e in tree.elements() {
                let Some(ph) = ph_of(e) else { continue };
                if matches!(ph.typ.as_str(), "dt" | "ftr" | "sldNum") {
                    continue;
                }
                let name = e
                    .elements()
                    .next()
                    .and_then(|nv| nv.child("p:cNvPr"))
                    .and_then(|c| c.attr("name"))
                    .unwrap_or("");
                let mut phx = String::from("<p:ph");
                if ph.typ != "obj" {
                    phx.push_str(&format!(" type=\"{}\"", ph.typ));
                }
                if let Some(i) = &ph.idx {
                    phx.push_str(&format!(" idx=\"{i}\""));
                }
                phx.push_str("/>");
                sp.push_str(&format!(
                    "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr>{phx}</p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/><a:p><a:endParaRPr lang=\"zh-CN\" altLang=\"en-US\"/></a:p></p:txBody></p:sp>",
                    attr_esc(name)
                ));
                id += 1;
            }
        }
        let xml = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\r\n<p:sld xmlns:a=\"{A_NS}\" xmlns:r=\"{R_NS}\" xmlns:p=\"{P_NS}\"><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>{sp}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>"
        );
        let doc = xml::parse(xml.as_bytes())?;
        let mut rels = Rels::parse(None)?;
        rels.add("slideLayout", &relative("ppt/slides", layout), false);
        let key = format!("new:{}", self.next_new);
        self.next_new += 1;
        let slide = Slide {
            key,
            part: None,
            doc,
            rels,
            layout: layout.to_string(),
        };
        let v = self.slide_model(&slide);
        self.slides.push(slide);
        Ok(v)
    }

    /// A copy of a slide, as it was in the file; the page applies its own changes
    /// to the copy when saving. Returns the new slide's key.
    pub fn duplicate_slide(&mut self, key: &str) -> Result<String> {
        let s = self
            .slides
            .iter()
            .find(|s| s.key == key)
            .ok_or_else(|| anyhow!("no such slide"))?;
        let mut rels = s.rels.clone();
        // the notes and comments belong to the original slide
        rels.list.retain(stays_on_a_copy);
        // picture links are relative to the folder, which stays the same
        let copy = Slide {
            key: format!("new:{}", self.next_new),
            part: None,
            doc: s.doc.clone(),
            rels,
            layout: s.layout.clone(),
        };
        self.next_new += 1;
        let k = copy.key.clone();
        self.slides.push(copy);
        Ok(k)
    }
}

impl PptDoc {
    /// The attributes a paragraph has at another level of the outline (0 to 8). `place` says
    /// where it is: on which `slide`, in which of its shapes (`n`), or in which `piece`; at
    /// which `path` in it; and whether it is `empty`.
    pub fn at_level(&self, place: &Value, attrs: &Value, level: usize) -> Option<Value> {
        let key = place["slide"].as_str()?;
        let slide = self.slides.iter().find(|s| s.key == key)?;
        let piece = place["piece"].as_str().and_then(|p| self.piece(p));
        let mut e = if let Some(piece) = piece {
            piece.shape().clone()
        } else if let Some(n) = place["n"].as_u64() {
            let tree = slide.doc.root.child("p:cSld")?.child("p:spTree")?;
            let mut shapes = tree.elements().filter(|e| is_shape(&e.name));
            shapes.nth(n as usize)?.clone()
        } else {
            // a new box
            let place = El::new("a:xfrm")
                .with_child(El::new("a:off"))
                .with_child(El::new("a:ext"));
            El::new("p:sp").with_child(El::new("p:spPr").with_child(place))
        };
        // the paragraph alone in its text
        let own = |k: &str| {
            let xml = attrs[k].as_str().filter(|x| !x.is_empty())?;
            let x = xml::parse_fragment(&format!(
                "<x xmlns:a=\"{A_NS}\" xmlns:r=\"{R_NS}\">{xml}</x>"
            ));
            let mut e = x.ok()?.elements().next()?.clone();
            strip_ns(&mut e);
            Some(e)
        };
        let mut ppr = own("ppr").unwrap_or_else(|| El::new("a:pPr"));
        for k in ["marL", "indent", "lvl"] {
            ppr.remove_attr(k);
        }
        if level > 0 {
            ppr.set_attr("lvl", &level.min(8).to_string());
        }
        align(&mut ppr, &attrs["align"]);
        let mut p = El::new("a:p");
        if !ppr.attrs.is_empty() || !ppr.children.is_empty() {
            p = p.with_child(ppr);
        }
        if place["empty"].as_bool() != Some(true) {
            let mut t = El::new("a:t");
            t.children.push(Node::Text("x".into()));
            p = p.with_child(El::new("a:r").with_child(t));
        }
        if let Some(end) = own("end") {
            p = p.with_child(end);
        }
        let path = place["path"].as_str().unwrap_or("");
        let holder = inner(&mut e, path)?;
        let name = if holder.name == "a:tc" {
            "a:txBody"
        } else {
            "p:txBody"
        };
        if holder.child(name).is_none() {
            holder.children.push(Node::El(El::new(name)));
        }
        let body = holder.child_mut(name)?;
        body.remove_children("a:p");
        body.children.push(Node::El(p));
        // how it looks there
        let ctx = self.ctx_for(&slide.layout);
        let own = piece.is_none();
        let src = Src {
            dir: "",
            rels: &slide.rels,
            layout: self.parts.get(&slide.layout).filter(|_| own),
            master: self.master_of(&slide.layout).filter(|_| own),
        };
        let mut v = &self.shape(&e, &ctx, &src, true, (1.0, 1.0))?;
        for step in path.split('/').filter(|s| !s.is_empty()) {
            v = if let Some(n) = step.strip_prefix('g') {
                let n: u64 = n.parse().ok()?;
                let mut kids = v["children"].as_array()?.iter();
                kids.find(|k| k["n"].as_u64() == Some(n))?
            } else {
                let (r, c) = step.strip_prefix('c')?.split_once(',')?;
                &v["table"]["rows"][r.parse::<usize>().ok()?]["cells"][c.parse::<usize>().ok()?]
            };
        }
        let mut new = v["text"]["doc"]["content"][0]["attrs"].clone();
        if !new.is_object() {
            return None;
        }
        if !attrs["typed"].is_null() {
            new["typed"] = attrs["typed"].clone();
        }
        Some(new)
    }
}

struct Src<'a> {
    dir: &'a str,
    rels: &'a Rels,
    layout: Option<&'a PartDoc>,
    master: Option<&'a PartDoc>,
}

impl Clone for Src<'_> {
    fn clone(&self) -> Self {
        *self
    }
}
impl Copy for Src<'_> {}

fn is_shape(name: &str) -> bool {
    matches!(
        name,
        "p:sp" | "p:pic" | "p:graphicFrame" | "p:grpSp" | "p:cxnSp" | "mc:AlternateContent"
    )
}

fn part_number(p: &str) -> (usize, String) {
    let digits: String = p.chars().filter(|c| c.is_ascii_digit()).collect();
    (digits.parse().unwrap_or(0), p.to_string())
}

fn blip_key(b: &El, dir: &str, rels: &Rels) -> Option<String> {
    let id = b.child("a:blip")?.attr("r:embed")?;
    let r = rels.get(id)?;
    (!r.external).then(|| resolve(dir, &r.target))
}

/// The outlines of a shape drawn by hand, as SVG paths.
fn free_paths(geom: &El, size: Geom) -> Vec<Value> {
    let n = |e: &El, k: &str| e.attr(k).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
    let mut out = Vec::new();
    for p in geom
        .child("a:pathLst")
        .into_iter()
        .flat_map(|l| l.elements())
    {
        let mut d = String::new();
        let mut at = (0.0, 0.0);
        for c in p.elements() {
            let pts: Vec<(f64, f64)> = c.elements().map(|p| (n(p, "x"), n(p, "y"))).collect();
            let letter = match c.name.as_str() {
                "a:moveTo" => "M",
                "a:lnTo" => "L",
                "a:cubicBezTo" => "C",
                "a:quadBezTo" => "Q",
                "a:close" => "Z",
                "a:arcTo" => {
                    let (rx, ry) = (n(c, "wR"), n(c, "hR"));
                    let from = n(c, "stAng") / 60000.0;
                    let turn = (n(c, "swAng") / 60000.0).clamp(-359.99, 359.99);
                    let on = |deg: f64| {
                        let r = deg.to_radians();
                        (rx * r.cos(), ry * r.sin())
                    };
                    let (a, b) = (on(from), on(from + turn));
                    at = (at.0 + b.0 - a.0, at.1 + b.1 - a.1);
                    d.push_str(&format!(
                        "A{rx},{ry} 0 {} {} {},{}",
                        u8::from(turn.abs() > 180.0),
                        u8::from(turn > 0.0),
                        round2(at.0),
                        round2(at.1)
                    ));
                    continue;
                }
                _ => continue,
            };
            d.push_str(letter);
            let list: Vec<String> = pts.iter().map(|(x, y)| format!("{x},{y}")).collect();
            d.push_str(&list.join(" "));
            at = pts.last().copied().unwrap_or(at);
        }
        let off = |k: &str, no: &str| p.attr(k) == Some(no);
        let or = |v: f64, d: i64| if v > 0.0 { v } else { d as f64 };
        out.push(json!({
            "w": or(n(p, "w"), size.w), "h": or(n(p, "h"), size.h), "d": d,
            "fill": !off("fill", "none"), "line": !off("stroke", "0") && !off("stroke", "false"),
        }));
    }
    out
}

fn line_of(sp_pr: Option<&El>, style: Option<&El>, ctx: &Ctx) -> Value {
    let ln = sp_pr.and_then(|s| s.child("a:ln"));
    if ln.is_some_and(|l| l.child("a:noFill").is_some()) {
        return Value::Null;
    }
    let of_style = || {
        let r = style?.child("a:lnRef")?;
        (r.attr("idx") != Some("0")).then(|| ctx.color(r)).flatten()
    };
    let own = ln
        .and_then(|l| l.child("a:solidFill"))
        .and_then(|f| ctx.color(f));
    let Some(color) = own.or_else(of_style) else {
        return Value::Null;
    };
    let w = ln
        .and_then(|l| l.attr("w"))
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(12700);
    let mut v = json!({"color": color, "w": w});
    for (k, name) in [("head", "a:headEnd"), ("tail", "a:tailEnd")] {
        let end = ln.and_then(|l| l.child(name)).and_then(|e| e.attr("type"));
        if let Some(t) = end.filter(|t| *t != "none") {
            v[k] = json!(t);
        }
    }
    if let Some(d) = ln
        .and_then(|l| l.child("a:prstDash"))
        .and_then(|d| d.attr("val"))
        .filter(|d| *d != "solid")
    {
        v["dash"] = json!(d);
    }
    v
}

/// How one cell of a table is drawn.
#[derive(Default)]
struct Look {
    fill: Option<Value>,
    /// left, top, right, bottom; `Some(None)` is a line that is switched off
    lines: [Option<Option<Value>>; 4],
    color: Option<String>,
    latin: Option<String>,
    bold: Option<bool>,
    italic: Option<bool>,
}

/// A table's style and the parts of it that are switched on.
struct TableParts<'a> {
    style: Option<&'a El>,
    rows: usize,
    cols: usize,
    first_row: bool,
    last_row: bool,
    first_col: bool,
    last_col: bool,
    band_row: bool,
    band_col: bool,
}

impl TableParts<'_> {
    /// The cell at row `r` and column `c`, `down` rows high and `span` columns wide:
    /// the style's parts one on top of the other, then the cell's own settings.
    fn look(
        &self,
        r: usize,
        c: usize,
        down: usize,
        span: usize,
        own: Option<&El>,
        ctx: &Ctx,
    ) -> Look {
        let mut look = Look::default();
        let (r9, c9) = (self.rows.saturating_sub(1), self.cols.saturating_sub(1));
        let (to_r, to_c) = ((r + down - 1).min(r9), (c + span - 1).min(c9));
        // each part with the area it covers: top, left, bottom, right
        let mut parts = vec![("a:wholeTbl", [0, 0, r9, c9])];
        let last_row = self.last_row && to_r == r9;
        let last_col = self.last_col && to_c == c9;
        if self.band_col && !(self.first_col && c == 0) && !last_col {
            let n = c - usize::from(self.first_col);
            let name = if n.is_multiple_of(2) {
                "a:band1V"
            } else {
                "a:band2V"
            };
            parts.push((name, [0, c, r9, to_c]));
        }
        if self.band_row && !(self.first_row && r == 0) && !last_row {
            let n = r - usize::from(self.first_row);
            let name = if n.is_multiple_of(2) {
                "a:band1H"
            } else {
                "a:band2H"
            };
            parts.push((name, [r, 0, to_r, c9]));
        }
        if last_col {
            parts.push(("a:lastCol", [0, c, r9, c9]));
        }
        if self.first_col && c == 0 {
            parts.push(("a:firstCol", [0, 0, r9, to_c]));
        }
        if last_row {
            parts.push(("a:lastRow", [r, 0, r9, c9]));
        }
        if self.first_row && r == 0 {
            parts.push(("a:firstRow", [0, 0, to_r, c9]));
        }
        for (name, [top, left, bottom, right]) in parts {
            let Some(part) = self.style.and_then(|s| s.child(name)) else {
                continue;
            };
            if let Some(t) = part.child("a:tcTxStyle") {
                let on = |k| match t.attr(k) {
                    Some("on") => Some(true),
                    Some("off") => Some(false),
                    _ => None,
                };
                look.bold = on("b").or(look.bold);
                look.italic = on("i").or(look.italic);
                look.color = ctx.color(t).or(look.color);
                let font = t.child("a:fontRef").and_then(|f| match f.attr("idx") {
                    Some("major") => ctx.font("+mj-lt"),
                    Some("minor") => ctx.font("+mn-lt"),
                    _ => None,
                });
                look.latin = font.or(look.latin);
            }
            let Some(st) = part.child("a:tcStyle") else {
                continue;
            };
            let fill = ctx
                .fill(st.child("a:fill"))
                .or_else(|| ctx.color(st.child("a:fillRef")?).map(Value::from));
            look.fill = fill.or(look.fill);
            if let Some(b) = st.child("a:tcBdr") {
                let sides = [
                    if c == left { "a:left" } else { "a:insideV" },
                    if r == top { "a:top" } else { "a:insideH" },
                    if to_c == right {
                        "a:right"
                    } else {
                        "a:insideV"
                    },
                    if to_r == bottom {
                        "a:bottom"
                    } else {
                        "a:insideH"
                    },
                ];
                for (slot, side) in look.lines.iter_mut().zip(sides) {
                    let Some(side) = b.child(side) else { continue };
                    let line = side.child("a:ln").and_then(|l| edge(l, ctx)).or_else(|| {
                        let l = side.child("a:lnRef")?;
                        Some(if l.attr("idx") == Some("0") {
                            None
                        } else {
                            ctx.color(l).map(|c| json!({"color": c, "w": 9525}))
                        })
                    });
                    if line.is_some() {
                        *slot = line;
                    }
                }
            }
        }
        if let Some(own) = own {
            look.fill = ctx.fill(Some(own)).or(look.fill);
            for (slot, side) in look
                .lines
                .iter_mut()
                .zip(["a:lnL", "a:lnT", "a:lnR", "a:lnB"])
            {
                if let Some(line) = own.child(side).and_then(|l| edge(l, ctx)) {
                    *slot = Some(line);
                }
            }
        }
        look
    }
}

/// A line's colour and width; `Some(None)` when it is switched off.
fn edge(ln: &El, ctx: &Ctx) -> Option<Option<Value>> {
    if ln.child("a:noFill").is_some() || ln.attr("w") == Some("0") {
        return Some(None);
    }
    let w = ln
        .attr("w")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(12700);
    let c = ln.child("a:solidFill").and_then(|f| ctx.color(f))?;
    Some(Some(json!({"color": c, "w": w})))
}

/// The table styles most used, for files that name one without describing it
/// (python-pptx writes such files; PowerPoint knows its own styles by number).
fn known_table_style(id: &str) -> Option<El> {
    let color = match id {
        "{073A0DAA-6AF3-43AB-8588-CEC1D06C72B9}" => "dk1",
        "{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}" => "accent1",
        "{21E4AEA4-8DFA-4A89-87EB-49C32662AFE0}" => "accent2",
        "{F5AB1C69-6EDB-4FF4-983F-18BD219EF322}" => "accent3",
        "{00A15C55-8517-42AA-B614-E9B94910E393}" => "accent4",
        "{7DF18680-E054-41AD-8BC1-D1AEF772440D}" => "accent5",
        "{93296810-A885-4BE3-A3E7-6D5BEEA58F35}" => "accent6",
        "{5940675A-B579-460E-94D1-54222C63F5DA}" => "",
        _ => return None,
    };
    let line = |side: &str, w: u32, c: &str| {
        format!(
            "<a:{side}><a:ln w=\"{w}\"><a:solidFill><a:schemeClr val=\"{c}\"/></a:solidFill></a:ln></a:{side}>"
        )
    };
    let grid = |c: &str| -> String {
        ["left", "right", "top", "bottom", "insideH", "insideV"]
            .iter()
            .map(|s| line(s, 12700, c))
            .collect()
    };
    let part = |name: &str, text: &str, lines: &str, fill: &str| {
        format!(
            "<a:{name}>{text}<a:tcStyle><a:tcBdr>{lines}</a:tcBdr>{fill}</a:tcStyle></a:{name}>"
        )
    };
    let xml = if color.is_empty() {
        part("wholeTbl", "", &grid("tx1"), "")
    } else {
        let fill = |tint: &str| {
            format!(
                "<a:fill><a:solidFill><a:schemeClr val=\"{color}\">{tint}</a:schemeClr></a:solidFill></a:fill>"
            )
        };
        let text =
            |b: &str, c: &str| format!("<a:tcTxStyle{b}><a:schemeClr val=\"{c}\"/></a:tcTxStyle>");
        let strong = text(" b=\"on\"", "lt1");
        let band = fill("<a:tint val=\"40000\"/>");
        [
            part(
                "wholeTbl",
                &text("", "dk1"),
                &grid("lt1"),
                &fill("<a:tint val=\"20000\"/>"),
            ),
            part("band1H", "", "", &band),
            part("band1V", "", "", &band),
            part("lastCol", &strong, "", &fill("")),
            part("firstCol", &strong, "", &fill("")),
            part("lastRow", &strong, &line("top", 38100, "lt1"), &fill("")),
            part(
                "firstRow",
                &strong,
                &line("bottom", 38100, "lt1"),
                &fill(""),
            ),
        ]
        .concat()
    };
    xml::parse_fragment(&format!(
        "<a:tblStyle xmlns:a=\"{A_NS}\">{xml}</a:tblStyle>"
    ))
    .ok()
}

/// How wide and high a table is, by its columns and rows.
fn table_size(tbl: &El) -> (i64, i64) {
    let sum = |list: Vec<&El>, k: &str| {
        list.iter()
            .filter_map(|e| e.attr(k).and_then(|v| v.parse::<i64>().ok()))
            .sum()
    };
    let cols = tbl
        .child("a:tblGrid")
        .map(|g| g.elements().filter(|e| e.name == "a:gridCol").collect())
        .unwrap_or_default();
    (
        sum(cols, "w"),
        sum(tbl.elements().filter(|e| e.name == "a:tr").collect(), "h"),
    )
}

/// Bullet characters drawn from symbol fonts, as their Unicode look-alikes.
fn bullet_char(c: &str, font: Option<&str>) -> String {
    let sym = font.is_some_and(|f| f.starts_with("Wingdings") || f == "Symbol");
    if !sym {
        return c.to_string();
    }
    match c {
        "§" | "n" => "■",
        "Ø" => "➢",
        "ü" => "✓",
        "q" => "❑",
        "v" => "❖",
        "l" => "●",
        "Ÿ" => "•",
        "o" => "○",
        _ => "•",
    }
    .to_string()
}

/// What a paragraph looks like: as CSS for the page and in numbers for the program,
/// and its bullet or numbering.
fn look_of(l: &Lvl, scale: f64, ln_reduce: f64) -> Value {
    let mut v =
        json!({"css": level_css(l, scale, ln_reduce), "look": level_look(l, scale, ln_reduce)});
    match &l.bu {
        // the page counts them
        Some(Some(c)) if c == "#" => v["auto"] = json!({"type": l.num, "start": l.start}),
        Some(Some(c)) => v["bullet"] = json!(bullet_char(c, l.bu_font.as_deref())),
        _ => {}
    }
    v
}

/// The look of a level in points: what is not said is left out.
fn level_look(l: &Lvl, scale: f64, ln_reduce: f64) -> Value {
    let mut v = Map::new();
    let mut set = |k: &str, x: Option<Value>| {
        if let Some(x) = x {
            v.insert(k.into(), x);
        }
    };
    set("size", Some(json!(round2(l.sz.unwrap_or(18.0) * scale))));
    set("scale", (scale != 1.0).then(|| json!(scale)));
    for (k, on) in [("b", l.b), ("i", l.i), ("u", l.u)] {
        set(k, (on == Some(true)).then(|| json!(true)));
    }
    set("color", l.color.as_ref().map(|c| json!(c)));
    set("latin", l.latin.as_ref().map(|f| json!(f)));
    set("ea", l.ea.as_ref().map(|f| json!(f)));
    set("align", l.algn.as_deref().map(|a| json!(align_of(a))));
    let points = |v: i64| json!(round2(v as f64 / EMU_PT));
    set("left", l.mar_l.map(points));
    set("first", l.indent.map(points));
    for (k, gap) in [("before", l.spc_bef), ("after", l.spc_aft)] {
        match gap {
            Some(Gap::Points(p)) => set(k, Some(json!(round2(p * scale)))),
            Some(Gap::Lines(n)) => set(&format!("{k}Lines"), Some(json!(n))),
            None => {}
        }
    }
    match l.ln_pts {
        Some(p) => set("exactly", Some(json!(p))),
        None => set(
            "line",
            Some(json!(round2((l.ln.unwrap_or(1.0) - ln_reduce).max(0.5)))),
        ),
    }
    set("bulletColor", l.bu_color.as_ref().map(|c| json!(c)));
    set("bulletSize", l.bu_size.map(|z| json!(z)));
    Value::Object(v)
}

/// How a paragraph is aligned, in the editor's words.
fn align_of(a: &str) -> &'static str {
    match a {
        "ctr" => "center",
        "r" => "right",
        "just" | "dist" | "justLow" | "thaiDist" => "both",
        _ => "left",
    }
}

fn level_css(l: &Lvl, scale: f64, ln_reduce: f64) -> String {
    let mut css = Vec::new();
    let sz = l.sz.unwrap_or(18.0) * scale;
    css.push(format!("font-size:{}pt", round2(sz)));
    if l.b == Some(true) {
        css.push("font-weight:700".into());
    }
    if l.i == Some(true) {
        css.push("font-style:italic".into());
    }
    if l.u == Some(true) {
        css.push("text-decoration:underline".into());
    }
    css.push(format!("color:#{}", l.color.as_deref().unwrap_or("000000")));
    let fam: Vec<String> = [l.latin.as_deref(), l.ea.as_deref()]
        .into_iter()
        .flatten()
        .map(css_font)
        .collect();
    if !fam.is_empty() {
        css.push(format!("font-family:{},var(--doc-fallback)", fam.join(",")));
    }
    if let Some(a) = l.algn.as_deref() {
        let a = match a {
            "ctr" => "center",
            "r" => "right",
            "just" | "dist" | "justLow" | "thaiDist" => "justify",
            _ => "left",
        };
        css.push(format!("text-align:{a}"));
    }
    if let Some(m) = l.mar_l {
        css.push(format!("margin-left:{}pt", round2(m as f64 / EMU_PT)));
    }
    if let Some(i) = l.indent {
        css.push(format!("text-indent:{}pt", round2(i as f64 / EMU_PT)));
        if i < 0 {
            // the bullet stands in the space before the text
            css.push(format!("--ind:{}pt", round2(-i as f64 / EMU_PT)));
        }
    }
    for (side, gap) in [("top", l.spc_bef), ("bottom", l.spc_aft)] {
        match gap {
            Some(Gap::Points(v)) => css.push(format!("padding-{side}:{}pt", round2(v * scale))),
            Some(Gap::Lines(v)) => css.push(format!("padding-{side}:{}em", round2(v * 1.2))),
            None => {}
        }
    }
    let ln = l.ln.unwrap_or(1.0) - ln_reduce;
    // single spacing is what the font itself says
    css.push(if let Some(p) = l.ln_pts {
        format!("line-height:{}pt", round2(p))
    } else if (ln - 1.0).abs() < 0.001 {
        "line-height:normal".into()
    } else {
        format!("line-height:{}", round2(ln.max(0.5) * 1.2))
    });
    if let Some(c) = &l.bu_color {
        css.push(format!("--bu:#{c}"));
    }
    if let Some(z) = l.bu_size {
        css.push(format!("--bs:{}", round2(z)));
    }
    css.join(";")
}

/// A font name as a CSS string. Nothing in it may end the string: a crafted
/// file could otherwise make the page load something from the internet.
fn css_font(f: &str) -> String {
    let clean: String = f
        .chars()
        .filter(|c| !matches!(c, '"' | '\\') && !c.is_control())
        .collect();
    format!("\"{clean}\"")
}

fn round2(v: f64) -> f64 {
    (v * 100.0).round() / 100.0
}

fn attr_esc(s: &str) -> String {
    let mut o = String::new();
    esc_attr(s, &mut o);
    o
}

fn read_theme(root: &El) -> Theme {
    let mut t = Theme::default();
    let el = root.child("a:themeElements");
    if let Some(cs) = el.and_then(|e| e.child("a:clrScheme")) {
        for c in cs.elements() {
            let name = c.name.trim_start_matches("a:").to_string();
            let v = c
                .child("a:srgbClr")
                .and_then(|x| x.attr("val"))
                .or_else(|| c.child("a:sysClr").and_then(|x| x.attr("lastClr")))
                .unwrap_or("000000");
            t.colors.insert(name, hex6(v));
        }
    }
    if let Some(fs) = el.and_then(|e| e.child("a:fontScheme")) {
        let face = |f: Option<&El>, k: &str| {
            f.and_then(|f| f.child(k))
                .and_then(|x| x.attr("typeface"))
                .unwrap_or("")
                .to_string()
        };
        let major = fs.child("a:majorFont");
        let minor = fs.child("a:minorFont");
        t.major = face(major, "a:latin");
        t.minor = face(minor, "a:latin");
        t.major_ea = face(major, "a:ea");
        t.minor_ea = face(minor, "a:ea");
        // a Chinese font when the theme names none for East Asian text
        let hans = |f: Option<&El>| {
            f.and_then(|f| {
                f.elements()
                    .find(|e| e.name == "a:font" && e.attr("script") == Some("Hans"))
            })
            .and_then(|e| e.attr("typeface"))
            .map(str::to_string)
        };
        if t.major_ea.is_empty() {
            t.major_ea = hans(major).unwrap_or_default();
        }
        if t.minor_ea.is_empty() {
            t.minor_ea = hans(minor).unwrap_or_default();
        }
    }
    t
}

/// A run's formatting as editor marks; the original a:rPr travels along so that
/// saving keeps what the editor does not show (links, spacing, language).
fn run_marks(rpr: Option<&El>, ctx: &Ctx) -> Vec<Value> {
    let Some(rpr) = rpr else { return Vec::new() };
    let mut marks = Vec::new();
    let flag = |k| rpr.attr(k).map(|v| v == "1" || v == "true");
    if let Some(b) = flag("b") {
        marks.push(json!({"type": "bold", "attrs": {"on": b}}));
    }
    if let Some(i) = flag("i") {
        marks.push(json!({"type": "italic", "attrs": {"on": i}}));
    }
    if let Some(u) = rpr.attr("u") {
        let val = match u {
            "none" => "none",
            "dbl" => "double",
            "dotted" | "dottedHeavy" => "dotted",
            "dash" | "dashHeavy" | "dashLong" => "dash",
            "wavy" | "wavyHeavy" | "wavyDbl" => "wave",
            _ => "single",
        };
        marks.push(json!({"type": "underline", "attrs": {"val": val}}));
    }
    if matches!(rpr.attr("strike"), Some("sngStrike") | Some("dblStrike")) {
        marks.push(json!({"type": "strike", "attrs": {"on": true}}));
    }
    if let Some(sz) = rpr.attr("sz").and_then(|v| v.parse::<f64>().ok()) {
        marks.push(json!({"type": "size", "attrs": {"pt": sz / 100.0}}));
    }
    if let Some(c) = ctx.text_color(rpr) {
        marks.push(json!({"type": "color", "attrs": {"map": {"w:val": c}}}));
    }
    let latin = rpr
        .child("a:latin")
        .and_then(|e| e.attr("typeface"))
        .and_then(|f| ctx.font(f));
    let ea = rpr
        .child("a:ea")
        .and_then(|e| e.attr("typeface"))
        .and_then(|f| ctx.font(f));
    if latin.is_some() || ea.is_some() {
        let mut m = Map::new();
        if let Some(l) = latin {
            m.insert("w:ascii".into(), json!(l));
            m.insert("w:hAnsi".into(), json!(l));
        }
        if let Some(e) = ea {
            m.insert("w:eastAsia".into(), json!(e));
        }
        marks.push(json!({"type": "font", "attrs": {"map": m}}));
    }
    match rpr.attr("baseline").and_then(|v| v.parse::<i64>().ok()) {
        Some(b) if b > 0 => marks.push(json!({"type": "sup"})),
        Some(b) if b < 0 => marks.push(json!({"type": "sub"})),
        _ => {}
    }
    marks.push(json!({"type": "rprx", "attrs": {"xml": rpr.to_xml()}}));
    marks
}

/// A path from one folder to a part, as relationship targets write it.
fn relative(from_dir: &str, part: &str) -> String {
    let from: Vec<&str> = from_dir.split('/').filter(|s| !s.is_empty()).collect();
    let to: Vec<&str> = part.split('/').collect();
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut out: Vec<String> = vec!["..".to_string(); from.len() - common];
    out.extend(to[common..].iter().map(|s| s.to_string()));
    out.join("/")
}

// ---------------------------------------------------------------- writing

const RPR_ORDER: &[&str] = &[
    "a:ln",
    "a:noFill",
    "a:solidFill",
    "a:gradFill",
    "a:blipFill",
    "a:pattFill",
    "a:grpFill",
    "a:effectLst",
    "a:effectDag",
    "a:highlight",
    "a:uLnTx",
    "a:uLn",
    "a:uFillTx",
    "a:uFill",
    "a:latin",
    "a:ea",
    "a:cs",
    "a:sym",
    "a:hlinkClick",
    "a:hlinkMouseOver",
    "a:rtl",
    "a:extLst",
];
const FILLS: &[&str] = &[
    "a:noFill",
    "a:solidFill",
    "a:gradFill",
    "a:blipFill",
    "a:pattFill",
    "a:grpFill",
];

fn order(name: &str) -> usize {
    RPR_ORDER
        .iter()
        .position(|n| *n == name)
        .unwrap_or(RPR_ORDER.len())
}

fn mark<'v>(marks: &'v [Value], ty: &str) -> Option<&'v Value> {
    marks.iter().find(|m| m["type"] == ty)
}

impl PptDoc {
    /// Build the .pptx. `edit` lists the slides in their new order, each with all of
    /// its shapes in z-order: `{"slides": [{"key", "copyOf"?, "shapes": [...]}]}`.
    /// A shape from the file (`n`, counted from the back) keeps its XML; `moved` changes
    /// its place, and `texts` (`[{"path", "doc"}]`, see `inner`) its text and that of its
    /// cells and parts.
    /// Shapes the list leaves out are deleted; ones with `new` are added, and so are those
    /// with a `piece` (see [`PptDoc::add_piece`]), which can be moved and changed like others.
    pub fn save(&mut self, edit: &Value) -> Result<Vec<u8>> {
        let list = edit["slides"]
            .as_array()
            .ok_or_else(|| anyhow!("no slides"))?;
        let mut changed: HashMap<String, Vec<u8>> = HashMap::new();
        let mut added: Vec<(String, Vec<u8>)> = Vec::new();
        let mut removed: HashSet<String> = HashSet::new();
        let mut ct = xml::parse(&self.pkg.read("[Content_Types].xml")?)?;
        let mut ct_changed = false;
        let mut pres = self.pres.clone();
        let mut pres_rels = self.pres_rels.clone();
        let mut adding = Adding::default();

        // part names for slides added in this session
        let mut next_part = self
            .pkg
            .names
            .iter()
            .filter(|n| n.starts_with("ppt/slides/slide") && n.ends_with(".xml"))
            .map(|n| part_number(n).0)
            .max()
            .unwrap_or(0)
            + 1;

        let mut sld_ids: Vec<El> = Vec::new();
        let old_ids: HashMap<String, El> = pres
            .root
            .child("p:sldIdLst")
            .map(|l| {
                l.elements()
                    .filter_map(|e| {
                        let rid = e.attr("r:id")?;
                        let rel = self.pres_rels.get(rid)?;
                        Some((resolve("ppt", &rel.target), e.clone()))
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut next_sld_id = old_ids
            .values()
            .filter_map(|e| e.attr("id").and_then(|v| v.parse::<i64>().ok()))
            .max()
            .unwrap_or(255)
            + 1;
        let mut kept: HashSet<String> = HashSet::new();
        let keys: HashSet<&str> = list.iter().filter_map(|s| s["key"].as_str()).collect();
        let gone: HashSet<String> = self
            .slides
            .iter()
            .filter(|s| !keys.contains(s.key.as_str()))
            .filter_map(|s| s.part.clone())
            .collect();

        for s in list {
            let key = s["key"].as_str().unwrap_or("");
            let base_key = s["copyOf"].as_str().unwrap_or(key);
            let slide = self
                .slides
                .iter()
                .find(|x| x.key == key)
                .or_else(|| self.slides.iter().find(|x| x.key == base_key))
                .ok_or_else(|| anyhow!("unknown slide {key}"))?;
            let is_copy = s["copyOf"].is_string() || slide.part.is_none() || slide.key != key;
            let (mut doc, mut rels) = if s["copyOf"].is_string() {
                let mut r = slide.rels.clone();
                r.list.retain(stays_on_a_copy);
                (slide.doc.clone(), r)
            } else {
                (slide.doc.clone(), slide.rels.clone())
            };
            let part = if is_copy {
                let p = format!("ppt/slides/slide{next_part}.xml");
                next_part += 1;
                p
            } else {
                slide.part.clone().unwrap()
            };
            let dir = dir_of(&part);
            if is_copy {
                self.own_parts(&mut rels, &dir, &mut adding);
            }
            let ctx = self.ctx_for(&slide.layout);
            self.apply_shapes(
                &mut doc,
                &mut rels,
                slide,
                s["shapes"].as_array().map(Vec::as_slice).unwrap_or(&[]),
                &ctx,
                &mut adding,
            )?;
            Self::cut_links(&mut doc.root, &mut rels, &dir, &gone);
            let hidden = doc.root.attr("show") == Some("0");
            match s["hidden"].as_bool() {
                Some(true) if !hidden => doc.root.set_attr("show", "0"),
                Some(false) if hidden => doc.root.remove_attr("show"),
                _ => {}
            }
            let bytes = doc.to_bytes();
            let rel_bytes = rels.to_bytes_without(&BTreeSet::new());
            if is_copy {
                added.push((part.clone(), bytes));
                added.push((rels_path(&part), rel_bytes));
                add_override(&mut ct, &format!("/{part}"), CT_SLIDE);
                ct_changed = true;
                let rid = pres_rels.add("slide", &relative("ppt", &part), false);
                sld_ids.push(
                    El::new("p:sldId")
                        .with_attr("id", &next_sld_id.to_string())
                        .with_attr("r:id", &rid),
                );
                next_sld_id += 1;
            } else {
                if doc.root != slide.doc.root {
                    changed.insert(part.clone(), bytes);
                }
                if rels.changed {
                    changed.insert(rels_path(&part), rel_bytes);
                }
                kept.insert(part.clone());
                sld_ids.push(
                    old_ids
                        .get(&part)
                        .cloned()
                        .ok_or_else(|| anyhow!("slide {part} not listed"))?,
                );
            }
        }

        // slides left out are deleted, with their notes
        for s in &self.slides {
            let Some(part) = &s.part else { continue };
            if kept.contains(part) {
                continue;
            }
            removed.insert(part.clone());
            removed.insert(rels_path(part));
            remove_override(&mut ct, &format!("/{part}"));
            if let Some(n) = s.rels.of_type("/notesSlide") {
                let np = resolve(&dir_of(part), &n.target);
                removed.insert(np.clone());
                removed.insert(rels_path(&np));
                remove_override(&mut ct, &format!("/{np}"));
            }
            ct_changed = true;
            if let Some(old) = old_ids.get(part)
                && let Some(rid) = old.attr("r:id")
            {
                pres_rels.list.retain(|r| r.id != rid);
                pres_rels.changed = true;
            }
        }

        self.forget_in_view(&gone, &mut changed)?;

        // the new order
        let order: Vec<(String, String)> = sld_ids
            .iter()
            .filter_map(|e| Some((e.attr("id")?.into(), e.attr("r:id")?.into())))
            .collect();
        if let Some(lst) = pres.root.child_mut("p:sldIdLst") {
            if !lst.elements().eq(sld_ids.iter()) {
                lst.children = sld_ids.into_iter().map(Node::El).collect();
            }
        } else if !sld_ids.is_empty() {
            let lst = El {
                name: "p:sldIdLst".into(),
                attrs: vec![],
                children: sld_ids.into_iter().map(Node::El).collect(),
            };
            // right after the master list
            let at = pres
                .root
                .children
                .iter()
                .position(|n| matches!(n, Node::El(e) if e.name == "p:sldMasterIdLst"))
                .map(|i| i + 1)
                .unwrap_or(0);
            pres.root.children.insert(at, Node::El(lst));
        }
        if pres.root != self.pres.root {
            Self::update_lists(&mut pres.root, &order);
            changed.insert("ppt/presentation.xml".into(), pres.to_bytes());
        }
        if pres_rels.changed {
            changed.insert(
                rels_path("ppt/presentation.xml"),
                pres_rels.to_bytes_without(&BTreeSet::new()),
            );
        }

        // new pictures that are on a slide, and charts of copied ones
        for m in &self.media {
            if adding.media.contains(&m.part) {
                added.push((m.part.clone(), m.data.clone()));
                ct_changed |= add_default(&mut ct, &m.ext, &m.typ);
            }
        }
        for (part, typ) in &adding.types {
            add_override(&mut ct, &format!("/{part}"), typ);
            ct_changed = true;
        }
        added.append(&mut adding.parts);
        if ct_changed {
            changed.insert("[Content_Types].xml".into(), ct.to_bytes());
        }
        self.pkg.rebuild(&changed, &added, &removed)
    }

    fn apply_shapes(
        &self,
        doc: &mut xml::Doc,
        rels: &mut Rels,
        slide: &Slide,
        shapes: &[Value],
        ctx: &Ctx,
        adding: &mut Adding,
    ) -> Result<()> {
        let dir = slide.part.as_deref().map_or("ppt/slides".into(), dir_of);
        let mut max_id = 1i64;
        collect_max_id(&doc.root, &mut max_id);
        let tree = doc
            .root
            .child_mut("p:cSld")
            .and_then(|c| c.child_mut("p:spTree"))
            .ok_or_else(|| anyhow!("slide has no shape tree"))?;
        let count = tree.elements().filter(|e| is_shape(&e.name)).count();
        let as_it_was = |(i, s): (usize, &Value)| {
            s["n"].as_u64() == Some(i as u64)
                && s["moved"].as_bool() != Some(true)
                && s["texts"].as_array().is_none_or(Vec::is_empty)
        };
        if shapes.len() == count && shapes.iter().enumerate().all(as_it_was) {
            return Ok(());
        }
        let mut head = Vec::new();
        let mut tail = Vec::new();
        let mut old: Vec<Option<El>> = Vec::new();
        for n in std::mem::take(&mut tree.children) {
            match n {
                Node::El(e) if is_shape(&e.name) => old.push(Some(e)),
                Node::El(e) if e.name == "p:nvGrpSpPr" || e.name == "p:grpSpPr" => {
                    head.push(Node::El(e))
                }
                Node::El(e) => tail.push(Node::El(e)),
                Node::Text(_) => {}
            }
        }
        let mut out: Vec<(Option<usize>, El)> = Vec::new(); // with its place in the file
        for s in shapes {
            if s["new"].as_bool() == Some(true) {
                max_id += 1;
                let x = self.new_shape(s, max_id, &dir, rels, &mut adding.media)?;
                out.push((None, xml::parse_fragment(&x)?));
                continue;
            }
            let piece = s["piece"].as_str().and_then(|key| self.piece(key));
            let mut n = s["n"].as_u64().map(|n| n as usize);
            let e = if let Some(p) = piece {
                n = None;
                Some(self.place(p, &dir, &mut max_id, rels, adding))
            } else {
                n.and_then(|n| old.get_mut(n)?.take())
            };
            let Some(mut e) = e else { continue };
            if s["moved"].as_bool() == Some(true) {
                set_geom(&mut e, s);
            }
            for t in s["texts"].as_array().map(Vec::as_slice).unwrap_or(&[]) {
                let path = t["path"].as_str().unwrap_or("");
                let holder = inner(&mut e, path)
                    .ok_or_else(|| anyhow!("no text at \"{path}\" in this shape"))?;
                set_text(holder, &t["doc"], ctx)?;
            }
            out.push((n, e));
        }
        // Shapes the page was never shown stay where they were: after the one before them.
        let src = Src {
            dir: &dir,
            rels: &slide.rels,
            layout: self.parts.get(&slide.layout),
            master: self.master_of(&slide.layout),
        };
        for (n, e) in old.into_iter().enumerate() {
            let Some(e) = e else { continue };
            if self.shape(&e, ctx, &src, true, (1.0, 1.0)).is_some() {
                continue; // deleted
            }
            let before = |(at, _): &(Option<usize>, El)| at.is_some_and(|a| a < n);
            let at = out.iter().rposition(before).map_or(0, |i| i + 1);
            out.insert(at, (Some(n), e));
        }
        tree.children = head;
        tree.children
            .extend(out.into_iter().map(|(_, e)| Node::El(e)));
        tree.children.extend(tail);
        Ok(())
    }

    fn new_shape(
        &self,
        s: &Value,
        id: i64,
        dir: &str,
        rels: &mut Rels,
        used_media: &mut BTreeSet<String>,
    ) -> Result<String> {
        let n = |k: &str| s[k].as_i64().unwrap_or(0);
        let xfrm = format!(
            "<a:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>",
            n("x"),
            n("y"),
            n("w"),
            n("h")
        );
        match s["kind"].as_str() {
            Some("pic") => {
                let key = s["img"]
                    .as_str()
                    .ok_or_else(|| anyhow!("picture without an image"))?;
                let target = relative(dir, key);
                let rid = rels.add("image", &target, false);
                used_media.insert(key.to_string());
                Ok(format!(
                    "<p:pic xmlns:p=\"{P_NS}\" xmlns:a=\"{A_NS}\" xmlns:r=\"{R_NS}\"><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"Picture {id}\"/><p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed=\"{rid}\"/><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>{xfrm}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>"
                ))
            }
            _ => {
                let mut body = String::new();
                let empty = Ctx {
                    theme: &Theme::default(),
                    map: HashMap::new(),
                };
                for p in s["doc"]["content"]
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or(&[])
                {
                    write_para(p, &empty, &mut body)?;
                }
                if body.is_empty() {
                    body.push_str("<a:p><a:endParaRPr lang=\"zh-CN\" altLang=\"en-US\"/></a:p>");
                }
                Ok(format!(
                    "<p:sp xmlns:p=\"{P_NS}\" xmlns:a=\"{A_NS}\"><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"TextBox {id}\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr><p:spPr>{xfrm}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/></p:spPr><p:txBody><a:bodyPr wrap=\"square\" rtlCol=\"0\"><a:spAutoFit/></a:bodyPr><a:lstStyle/>{body}</p:txBody></p:sp>"
                ))
            }
        }
    }
}

fn collect_max_id(e: &El, max: &mut i64) {
    if e.name == "p:cNvPr"
        && let Some(v) = e.attr("id").and_then(|v| v.parse::<i64>().ok())
    {
        *max = (*max).max(v);
    }
    for c in e.elements() {
        collect_max_id(c, max);
    }
}

fn set_geom(e: &mut El, s: &Value) {
    if e.name == "mc:AlternateContent" {
        // the same shape in several ways
        for n in e.children.iter_mut() {
            let Node::El(way) = n else { continue };
            for n in way.children.iter_mut() {
                if let Node::El(e) = n
                    && is_shape(&e.name)
                {
                    set_geom(e, s);
                }
            }
        }
        return;
    }
    let n = |k: &str| s[k].as_i64().unwrap_or(0).to_string();
    let holder: Option<&mut El> = match e.name.as_str() {
        "p:graphicFrame" => {
            if e.child("p:xfrm").is_none() {
                e.children.push(Node::El(El::new("p:xfrm")));
            }
            e.child_mut("p:xfrm")
        }
        "p:grpSp" => e.child_mut("p:grpSpPr").map(ensure_xfrm),
        _ => {
            if e.child("p:spPr").is_none() {
                return;
            }
            e.child_mut("p:spPr").map(ensure_xfrm)
        }
    };
    let Some(x) = holder else { return };
    let set = |x: &mut El, name: &str, a: (&str, String), b: (&str, String)| {
        if x.child(name).is_none() {
            x.children.insert(
                if name == "a:off" {
                    0
                } else {
                    x.children.len().min(1)
                },
                Node::El(El::new(name)),
            );
        }
        let c = x.child_mut(name).unwrap();
        c.set_attr(a.0, &a.1);
        c.set_attr(b.0, &b.1);
    };
    set(x, "a:off", ("x", n("x")), ("y", n("y")));
    set(x, "a:ext", ("cx", n("w")), ("cy", n("h")));
    // a table is as large as its columns and rows
    let (w, h) = (s["w"].as_i64().unwrap_or(0), s["h"].as_i64().unwrap_or(0));
    if let Some(tbl) = e
        .child_mut("a:graphic")
        .and_then(|g| g.child_mut("a:graphicData"))
        .and_then(|d| d.child_mut("a:tbl"))
    {
        let (tw, th) = table_size(tbl);
        for c in tbl.children.iter_mut() {
            let Node::El(c) = c else { continue };
            if c.name == "a:tr" {
                stretch(c, "h", h, th);
            } else if c.name == "a:tblGrid" {
                for g in c.children.iter_mut() {
                    if let Node::El(g) = g {
                        stretch(g, "w", w, tw);
                    }
                }
            }
        }
    }
}

/// Make one column or row larger or smaller along with its table.
fn stretch(e: &mut El, k: &str, to: i64, from: i64) {
    if to > 0
        && from > 0
        && to != from
        && let Some(v) = e.attr(k).and_then(|v| v.parse::<f64>().ok())
    {
        let v = (v * to as f64 / from as f64).round() as i64;
        e.set_attr(k, &v.to_string());
    }
}

/// The part of a shape that holds a text. `g2` is the third shape of a group, `c1,3`
/// the fourth cell in the second row of a table; `g2/c1,3` is a cell in a group.
fn inner<'a>(e: &'a mut El, path: &str) -> Option<&'a mut El> {
    let mut at = e;
    for step in path.split('/').filter(|s| !s.is_empty()) {
        if let Some(n) = step.strip_prefix('g') {
            let n: usize = n.parse().ok()?;
            at = at
                .children
                .iter_mut()
                .filter_map(|n| match n {
                    Node::El(e) if is_shape(&e.name) => Some(e),
                    _ => None,
                })
                .nth(n)?;
        } else {
            let (r, c) = step.strip_prefix('c')?.split_once(',')?;
            let tbl = at
                .child_mut("a:graphic")?
                .child_mut("a:graphicData")?
                .child_mut("a:tbl")?;
            at = nth_mut(
                nth_mut(tbl, "a:tr", r.parse().ok()?)?,
                "a:tc",
                c.parse().ok()?,
            )?;
        }
    }
    Some(at)
}

fn nth_mut<'a>(e: &'a mut El, name: &str, n: usize) -> Option<&'a mut El> {
    e.children
        .iter_mut()
        .filter_map(|c| match c {
            Node::El(c) if c.name == name => Some(c),
            _ => None,
        })
        .nth(n)
}

fn ensure_xfrm(p: &mut El) -> &mut El {
    if p.child("a:xfrm").is_none() {
        p.children.insert(0, Node::El(El::new("a:xfrm")));
    }
    p.child_mut("a:xfrm").unwrap()
}

/// Replace the paragraphs of a shape or a table cell, keeping its text frame settings.
fn set_text(e: &mut El, d: &Value, ctx: &Ctx) -> Result<()> {
    let mut paras = String::new();
    for p in d["content"].as_array().map(Vec::as_slice).unwrap_or(&[]) {
        write_para(p, ctx, &mut paras)?;
    }
    if paras.is_empty() {
        paras.push_str("<a:p><a:endParaRPr lang=\"zh-CN\" altLang=\"en-US\"/></a:p>");
    }
    let wrapped = format!("<x xmlns:a=\"{A_NS}\" xmlns:r=\"{R_NS}\">{paras}</x>");
    let parsed = xml::parse_fragment(&wrapped)?;
    let cell = e.name == "a:tc";
    let name = if cell { "a:txBody" } else { "p:txBody" };
    if e.child(name).is_none() {
        let body = El::new(name)
            .with_child(El::new("a:bodyPr"))
            .with_child(El::new("a:lstStyle"));
        // first in a cell, last in a shape (but for its extensions)
        let at = if cell {
            0
        } else {
            e.children
                .iter()
                .position(|n| matches!(n, Node::El(c) if c.name == "p:extLst"))
                .unwrap_or(e.children.len())
        };
        e.children.insert(at, Node::El(body));
    }
    let tb = e.child_mut(name).unwrap();
    tb.children
        .retain(|n| !matches!(n, Node::El(c) if c.name == "a:p"));
    // drop the namespace declarations of the wrapper from the new paragraphs
    for n in parsed.children {
        if let Node::El(mut p) = n {
            strip_ns(&mut p);
            tb.children.push(Node::El(p));
        }
    }
    Ok(())
}

fn strip_ns(e: &mut El) {
    e.attrs.retain(|(k, _)| !k.starts_with("xmlns"));
}

/// Aligns a paragraph as the editor says.
fn align(ppr: &mut El, to: &Value) {
    match to.as_str() {
        Some("center") => ppr.set_attr("algn", "ctr"),
        Some("right") => ppr.set_attr("algn", "r"),
        Some("both") => ppr.set_attr("algn", "just"),
        Some("left") => ppr.set_attr("algn", "l"),
        _ => ppr.remove_attr("algn"),
    }
}

fn write_para(p: &Value, ctx: &Ctx, out: &mut String) -> Result<()> {
    let a = &p["attrs"];
    out.push_str("<a:p>");
    // paragraph settings: the original ones, with the alignment from the editor
    let mut ppr = match a["ppr"].as_str().filter(|s| !s.is_empty()) {
        Some(x) => xml::parse_fragment(&format!("<x xmlns:a=\"{A_NS}\">{x}</x>"))?
            .elements()
            .next()
            .cloned()
            .unwrap_or_else(|| El::new("a:pPr")),
        None => El::new("a:pPr"),
    };
    strip_ns(&mut ppr);
    align(&mut ppr, &a["align"]);
    if !ppr.attrs.is_empty() || !ppr.children.is_empty() {
        out.push_str(&ppr.to_xml());
    }
    let content = p["content"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    for item in content {
        let marks = item["marks"].as_array().map(Vec::as_slice).unwrap_or(&[]);
        match item["type"].as_str() {
            Some(t @ ("text" | "tab")) => {
                out.push_str("<a:r>");
                if !marks.is_empty() {
                    out.push_str(&run_rpr(marks, ctx)?.to_xml());
                }
                out.push_str("<a:t>");
                let text = if t == "tab" {
                    "\t"
                } else {
                    item["text"].as_str().unwrap_or("")
                };
                esc_text(text, out);
                out.push_str("</a:t></a:r>");
            }
            Some("hard_break") if marks.is_empty() => out.push_str("<a:br/>"),
            Some("hard_break") => {
                out.push_str("<a:br>");
                out.push_str(&run_rpr(marks, ctx)?.to_xml());
                out.push_str("</a:br>");
            }
            Some("raw") => {
                if let Some(x) = item["attrs"]["xml"].as_str() {
                    let mut e = xml::parse_fragment(&format!(
                        "<x xmlns:a=\"{A_NS}\" xmlns:r=\"{R_NS}\">{x}</x>"
                    ))?
                    .elements()
                    .next()
                    .cloned()
                    .unwrap_or_default();
                    strip_ns(&mut e);
                    if e.name == "a:fld" {
                        out.push_str(&e.to_xml());
                    }
                }
            }
            _ => {}
        }
    }
    if content.is_empty()
        && let Some(marks) = a["typed"].as_array()
    {
        // an empty line keeps the look it would be typed in
        let mut end = run_rpr(marks, ctx)?;
        end.name = "a:endParaRPr".into();
        out.push_str(&end.to_xml());
    } else if let Some(e) = a["end"].as_str().filter(|s| !s.is_empty())
        && let Ok(f) = xml::parse_fragment(&format!("<x xmlns:a=\"{A_NS}\">{e}</x>"))
        && let Some(mut el) = f.elements().next().cloned()
    {
        strip_ns(&mut el);
        out.push_str(&el.to_xml());
    }
    out.push_str("</a:p>");
    Ok(())
}

/// A run's a:rPr: the original one, changed where the editor's marks differ from it.
fn run_rpr(marks: &[Value], ctx: &Ctx) -> Result<El> {
    let mut rpr = match mark(marks, "rprx").and_then(|m| m["attrs"]["xml"].as_str()) {
        Some(x) => {
            let f =
                xml::parse_fragment(&format!("<x xmlns:a=\"{A_NS}\" xmlns:r=\"{R_NS}\">{x}</x>"))?;
            let mut e = f
                .elements()
                .next()
                .cloned()
                .unwrap_or_else(|| El::new("a:rPr"));
            strip_ns(&mut e);
            // typed on an empty line, whose look is that of its end mark
            e.name = "a:rPr".into();
            e
        }
        None => El::new("a:rPr")
            .with_attr("lang", "zh-CN")
            .with_attr("altLang", "en-US"),
    };
    let flag = |rpr: &mut El, k: &str, m: Option<&Value>| match m {
        Some(m) => rpr.set_attr(
            k,
            if m["attrs"]["on"].as_bool() == Some(false) {
                "0"
            } else {
                "1"
            },
        ),
        None => rpr.remove_attr(k),
    };
    flag(&mut rpr, "b", mark(marks, "bold"));
    flag(&mut rpr, "i", mark(marks, "italic"));
    match mark(marks, "underline").and_then(|m| m["attrs"]["val"].as_str()) {
        Some(v) => rpr.set_attr(
            "u",
            match v {
                "none" => "none",
                "double" => "dbl",
                "dotted" => "dotted",
                "dash" | "dashed" => "dash",
                "wave" => "wavy",
                _ => "sng",
            },
        ),
        None => rpr.remove_attr("u"),
    }
    match mark(marks, "strike") {
        Some(m) if m["attrs"]["on"].as_bool() != Some(false) => {
            if !matches!(rpr.attr("strike"), Some("sngStrike") | Some("dblStrike")) {
                rpr.set_attr("strike", "sngStrike");
            }
        }
        _ => rpr.remove_attr("strike"),
    }
    match mark(marks, "size").and_then(|m| m["attrs"]["pt"].as_f64()) {
        Some(pt) => rpr.set_attr("sz", &((pt * 100.0).round() as i64).to_string()),
        None => rpr.remove_attr("sz"),
    }
    if mark(marks, "sup").is_some() {
        rpr.set_attr("baseline", "30000");
    } else if mark(marks, "sub").is_some() {
        rpr.set_attr("baseline", "-25000");
    } else {
        rpr.remove_attr("baseline");
    }
    // colour: keep the original fill when it already shows this colour
    let want = mark(marks, "color")
        .and_then(|m| m["attrs"]["map"]["w:val"].as_str())
        .map(|s| s.to_uppercase());
    let have = ctx.text_color(&rpr);
    if want != have {
        rpr.children
            .retain(|n| !matches!(n, Node::El(c) if FILLS.contains(&c.name.as_str())));
        if let Some(w) = want {
            rpr.children.push(Node::El(
                El::new("a:solidFill").with_child(El::new("a:srgbClr").with_attr("val", &w)),
            ));
        }
    }
    // fonts
    let fm = mark(marks, "font").map(|m| &m["attrs"]["map"]);
    let latin = fm.and_then(|m| m["w:ascii"].as_str().or(m["w:hAnsi"].as_str()));
    let ea = fm.and_then(|m| m["w:eastAsia"].as_str());
    for (name, want) in [("a:latin", latin), ("a:ea", ea)] {
        let have = rpr
            .child(name)
            .and_then(|e| e.attr("typeface"))
            .and_then(|f| ctx.font(f));
        if want.map(str::to_string) != have {
            rpr.children
                .retain(|n| !matches!(n, Node::El(c) if c.name == name));
            if let Some(w) = want {
                rpr.children
                    .push(Node::El(El::new(name).with_attr("typeface", w)));
            }
        }
    }
    let mut kids: Vec<El> = rpr.elements().cloned().collect();
    kids.sort_by_key(|c| order(&c.name));
    rpr.children = kids.into_iter().map(Node::El).collect();
    Ok(rpr)
}

fn add_override(ct: &mut xml::Doc, part: &str, typ: &str) {
    if !ct.root.elements().any(|e| e.attr("PartName") == Some(part)) {
        ct.root.children.push(Node::El(
            El::new("Override")
                .with_attr("PartName", part)
                .with_attr("ContentType", typ),
        ));
    }
}

fn remove_override(ct: &mut xml::Doc, part: &str) {
    ct.root
        .children
        .retain(|n| !matches!(n, Node::El(e) if e.attr("PartName") == Some(part)));
}

fn add_default(ct: &mut xml::Doc, ext: &str, typ: &str) -> bool {
    if ct.root.elements().any(|e| {
        e.name == "Default"
            && e.attr("Extension")
                .is_some_and(|x| x.eq_ignore_ascii_case(ext))
    }) {
        return false;
    }
    ct.root.children.insert(
        0,
        Node::El(
            El::new("Default")
                .with_attr("Extension", ext)
                .with_attr("ContentType", typ),
        ),
    );
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_from_the_file_ends_a_css_value() {
        assert_eq!(hex6("4472c4"), "4472C4");
        assert_eq!(hex6("red;background:url(http://x)"), "000000");
        assert_eq!(hex6("4472c"), "000000");
        // the light bands of PowerPoint's usual table
        let tint = |v: &str| {
            modify(
                "5B9BD5",
                &El::new("a:schemeClr").with_child(El::new("a:tint").with_attr("val", v)),
            )
        };
        assert_eq!(
            (tint("40000"), tint("20000")),
            ("D2DEEF".into(), "EAEFF7".into())
        );
        assert_eq!(css_font("Arial Black"), "\"Arial Black\"");
        assert_eq!(css_font("x\\"), "\"x\"");
        assert_eq!(css_font("a\";b\n:c"), "\"a;b:c\"");
    }

    fn texts(m: &Value) -> Vec<String> {
        let mut out = Vec::new();
        for s in m["slides"].as_array().unwrap() {
            for sh in s["shapes"].as_array().unwrap() {
                for p in sh["text"]["doc"]["content"]
                    .as_array()
                    .map(Vec::as_slice)
                    .unwrap_or(&[])
                {
                    let t: String = p["content"]
                        .as_array()
                        .map(|c| c.iter().filter_map(|i| i["text"].as_str()).collect())
                        .unwrap_or_default();
                    if !t.is_empty() {
                        out.push(t);
                    }
                }
            }
        }
        out
    }

    #[test]
    fn blank_deck_has_a_title_slide() {
        let d = PptDoc::blank().unwrap();
        let m = d.model().unwrap();
        assert_eq!(m["slides"].as_array().unwrap().len(), 1);
        assert!(m["layouts"].as_array().unwrap().len() >= 5);
        let sh = &m["slides"][0]["shapes"];
        assert!(
            sh.as_array().unwrap().iter().any(|s| s["ph"] == "ctrTitle"),
            "{sh}"
        );
    }

    #[test]
    fn edit_text_move_add_and_reorder() {
        let mut d = PptDoc::blank().unwrap();
        let layouts = d.model().unwrap()["layouts"].clone();
        let content = layouts
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["name"] == "Title and Content")
            .unwrap()["key"]
            .as_str()
            .unwrap()
            .to_string();
        let new = d.new_slide(&content).unwrap();
        let m = d.model().unwrap();
        let first = &m["slides"][0];
        let mut shapes: Vec<Value> = first["shapes"].as_array().unwrap().clone();
        // type a title
        shapes[0]["texts"] = json!([{"path": "", "doc": {"type": "doc", "content": [{"type": "paragraph", "attrs": {"align": "center"}, "content": [
            {"type": "text", "text": "你好 offsed", "marks": [{"type": "bold", "attrs": {"on": true}}, {"type": "color", "attrs": {"map": {"w:val": "C00000"}}}]}
        ]}]}}]);
        shapes[0]["moved"] = json!(true);
        shapes[0]["x"] = json!(100000);
        // a new text box
        shapes.push(json!({"new": true, "kind": "text", "x": 1000, "y": 2000, "w": 3000000, "h": 500000,
            "doc": {"type": "doc", "content": [{"type": "paragraph", "content": [{"type": "text", "text": "新文本框"}]}]}}));
        let edit = json!({"slides": [
            {"key": new["key"], "shapes": new["shapes"]},
            {"key": first["key"], "shapes": shapes},
        ]});
        let bytes = d.save(&edit).unwrap();
        let d2 = PptDoc::open(bytes).unwrap();
        let m2 = d2.model().unwrap();
        assert_eq!(m2["slides"].as_array().unwrap().len(), 2);
        let t = texts(&m2);
        assert!(
            t.contains(&"你好 offsed".to_string()) && t.contains(&"新文本框".to_string()),
            "{t:?}"
        );
        // the edited slide is now second
        let s2 = &m2["slides"][1];
        let title = &s2["shapes"][0];
        assert_eq!(title["x"], 100000);
        assert_eq!(
            title["text"]["doc"]["content"][0]["attrs"]["align"],
            "center"
        );
        let marks = &title["text"]["doc"]["content"][0]["content"][0]["marks"];
        assert!(
            marks
                .as_array()
                .unwrap()
                .iter()
                .any(|m| m["type"] == "color" && m["attrs"]["map"]["w:val"] == "C00000"),
            "{marks}"
        );
    }

    #[test]
    fn deleting_a_slide_removes_its_part() {
        let mut d = PptDoc::blank().unwrap();
        let key = d.duplicate_slide("ppt/slides/slide1.xml").unwrap();
        let m = d.model().unwrap();
        let copy = m["slides"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["key"] == key.as_str())
            .unwrap()
            .clone();
        let bytes = d.save(&json!({"slides": [{"key": key, "copyOf": "ppt/slides/slide1.xml", "shapes": copy["shapes"]}]})).unwrap();
        let d2 = PptDoc::open(bytes).unwrap();
        assert_eq!(d2.slides.len(), 1);
        assert!(!d2.pkg.names.contains(&"ppt/slides/slide1.xml".to_string()));
        assert!(d2.pkg.names.contains(&"ppt/slides/slide2.xml".to_string()));
    }

    fn deck_with(shapes: &str) -> PptDoc {
        let d = PptDoc::blank().unwrap();
        let part = "ppt/slides/slide1.xml";
        let x = String::from_utf8(d.pkg.read(part).unwrap()).unwrap();
        let at = x.find("</p:spTree>").unwrap();
        let x = format!("{}{shapes}{}", &x[..at], &x[at..]);
        let changed = HashMap::from([(part.to_string(), x.into_bytes())]);
        let bytes = d.pkg.rebuild(&changed, &[], &HashSet::new()).unwrap();
        PptDoc::open(bytes).unwrap()
    }
    fn slide_xml(bytes: Vec<u8>) -> String {
        let p = Package::from_bytes(bytes).unwrap();
        String::from_utf8(p.read("ppt/slides/slide1.xml").unwrap()).unwrap()
    }
    fn sp(id: u32, name: &str, text: &str, placed: bool) -> String {
        let x = if placed {
            "<a:xfrm><a:off x=\"1\" y=\"2\"/><a:ext cx=\"3\" cy=\"4\"/></a:xfrm>"
        } else {
            ""
        };
        format!(
            "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{name}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{x}</p:spPr><p:txBody><a:bodyPr/><a:p><a:r><a:t>{text}</a:t></a:r></a:p></p:txBody></p:sp>"
        )
    }

    #[test]
    fn shapes_with_the_same_number_or_no_place_are_kept() {
        let mut d = deck_with(
            &[
                sp(9, "a", "one", true),
                sp(9, "b", "hidden", false),
                sp(9, "c", "two", true),
            ]
            .concat(),
        );
        let m = d.model().unwrap();
        let shapes = m["slides"][0]["shapes"].as_array().unwrap().clone();
        let n = shapes.len();
        // nothing changed: the same slide, byte for byte
        let was = String::from_utf8(d.pkg.read("ppt/slides/slide1.xml").unwrap()).unwrap();
        let same =
            json!({"slides": [{"key": m["slides"][0]["key"], "hidden": false, "shapes": shapes}]});
        assert_eq!(slide_xml(d.save(&same).unwrap()), was);
        // the last one goes, the first gets a new text, the one in between stays
        let mut left = shapes[..n - 1].to_vec();
        left[n - 2]["texts"] = json!([{"path": "", "doc": {"type": "doc", "content": [{"type": "paragraph", "attrs": {}, "content": [{"type": "text", "text": "new"}]}]}}]);
        let x = slide_xml(
            d.save(&json!({"slides": [{"key": m["slides"][0]["key"], "shapes": left}]}))
                .unwrap(),
        );
        let at = |t: &str| x.find(&format!("<a:t>{t}</a:t>"));
        assert!(at("new") < at("hidden") && at("new").is_some(), "{x}");
        assert_eq!((at("one"), at("two")), (None, None));
    }

    #[test]
    fn a_cell_takes_its_look_from_the_table_style() {
        let table = |id: &str| {
            format!("<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"5\" name=\"t\"/><p:cNvGraphicFramePr/><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"9\" cy=\"9\"/></p:xfrm><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblPr firstRow=\"1\" bandRow=\"1\"><a:tableStyleId>{id}</a:tableStyleId></a:tblPr><a:tblGrid><a:gridCol w=\"100\"/><a:gridCol w=\"300\"/></a:tblGrid>{}</a:tbl></a:graphicData></a:graphic></p:graphicFrame>", "<a:tr h=\"50\"><a:tc><a:txBody><a:bodyPr/><a:p/></a:txBody><a:tcPr/></a:tc><a:tc><a:txBody><a:bodyPr/><a:p/></a:txBody><a:tcPr marL=\"0\"><a:lnR w=\"5\"><a:noFill/></a:lnR><a:solidFill><a:srgbClr val=\"ABCDEF\"/></a:solidFill></a:tcPr></a:tc></a:tr>".repeat(3))
        };
        let d = deck_with(&table("{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}"));
        let m = d.model().unwrap();
        let t = m["slides"][0]["shapes"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .clone();
        assert_eq!((t["w"].as_i64(), t["h"].as_i64()), (Some(400), Some(150)));
        let cell = |r: usize, c: usize| &t["table"]["rows"][r]["cells"][c];
        let accent = d.ctx_for(&d.slides[0].layout).scheme("accent1").unwrap();
        assert_eq!(cell(0, 0)["fill"], accent);
        assert_eq!(cell(0, 0)["lines"][3]["w"], 38100);
        let css = cell(0, 0)["text"]["doc"]["content"][0]["attrs"]["css"]
            .as_str()
            .unwrap();
        assert!(
            css.contains("font-weight:700") && css.contains("color:#FFFFFF"),
            "{css}"
        );
        assert_ne!(cell(1, 0)["fill"], cell(2, 0)["fill"]); // bands
        assert_eq!(cell(1, 1)["fill"], "ABCDEF");
        assert_eq!(cell(1, 1)["lines"][2], Value::Null);
        assert_eq!(cell(1, 1)["text"]["inset"][0], 0);
        // a style nobody knows: no lines, no fill
        let d = deck_with(&table("{00000000-0000-0000-0000-000000000000}"));
        let m = d.model().unwrap();
        let t = m["slides"][0]["shapes"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .clone();
        assert_eq!(t["table"]["rows"][0]["cells"][0]["fill"], Value::Null);
    }

    #[test]
    fn groups_in_groups_are_scaled_all_the_way() {
        let group = |off: &str, inside: &str| {
            format!(
                "<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"7\" name=\"g\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm>{off}</a:xfrm></p:grpSpPr>{inside}</p:grpSp>"
            )
        };
        let xy = |k: &str, a: &str, b: &str, v: (i64, i64)| {
            format!("<a:{k} {a}=\"{}\" {b}=\"{}\"/>", v.0, v.1)
        };
        let place = |o, e, co, ce| {
            [
                xy("off", "x", "y", o),
                xy("ext", "cx", "cy", e),
                xy("chOff", "x", "y", co),
                xy("chExt", "cx", "cy", ce),
            ]
            .concat()
        };
        let sq = sp(8, "s", "R", true)
            .replace("x=\"1\" y=\"2\"", "x=\"20\" y=\"10\"")
            .replace("cx=\"3\" cy=\"4\"", "cx=\"10\" cy=\"10\"");
        let inner = group(&place((500, 0), (100, 50), (10, 10), (50, 50)), &sq);
        let outer = group(
            &place((0, 0), (100_000, 10_000), (500, 0), (1000, 100)),
            &inner,
        );
        let m = deck_with(&outer).model().unwrap();
        let g = m["slides"][0]["shapes"]
            .as_array()
            .unwrap()
            .last()
            .unwrap()
            .clone();
        let at = |v: &Value| ["x", "y", "w", "h"].map(|k| v[k].as_i64().unwrap());
        assert_eq!(at(&g["children"][0]), [0, 0, 10_000, 5_000]);
        assert_eq!(
            at(&g["children"][0]["children"][0]),
            [2_000, 0, 2_000, 1_000]
        );
    }
}
