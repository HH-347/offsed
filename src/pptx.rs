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
    next_new: usize,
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
    bu_font: Option<String>,
    spc_bef: Option<f64>,
    spc_aft: Option<f64>,
    ln: Option<f64>,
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

    fn fill(&self, sp_pr: Option<&El>) -> Option<Value> {
        let sp_pr = sp_pr?;
        for c in sp_pr.elements() {
            match c.name.as_str() {
                "a:noFill" => return Some(json!("none")),
                "a:solidFill" => return self.color(c).map(Value::from),
                "a:gradFill" => {
                    let gs = c.child("a:gsLst")?.elements().next()?;
                    return self.color(gs).map(Value::from);
                }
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
        if let Some(f) = rpr.child("a:solidFill").and_then(|f| self.color(f)) {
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
                "a:lnSpc" => {
                    if let Some(v) = c
                        .child("a:spcPct")
                        .and_then(|e| e.attr("val"))
                        .and_then(|v| v.parse::<f64>().ok())
                    {
                        l.ln = Some(v / 100000.0);
                    }
                }
                "a:spcBef" => l.spc_bef = spacing(c).or(l.spc_bef),
                "a:spcAft" => l.spc_aft = spacing(c).or(l.spc_aft),
                "a:buNone" => l.bu = Some(None),
                "a:buChar" => l.bu = Some(c.attr("char").map(str::to_string)),
                "a:buAutoNum" => l.bu = Some(Some("#".into())),
                "a:buFont" => l.bu_font = c.attr("typeface").map(str::to_string),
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

fn spacing(e: &El) -> Option<f64> {
    if let Some(v) = e
        .child("a:spcPts")
        .and_then(|e| e.attr("val"))
        .and_then(|v| v.parse::<f64>().ok())
    {
        return Some(v / 100.0);
    }
    // a percentage of the line: about 1.2 × 18pt for body text
    e.child("a:spcPct")
        .and_then(|e| e.attr("val"))
        .and_then(|v| v.parse::<f64>().ok())
        .map(|v| v / 100000.0 * 18.0)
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
            "a:tint" => {
                r += (255.0 - r) * (1.0 - v);
                g += (255.0 - g) * (1.0 - v);
                b += (255.0 - b) * (1.0 - v);
            }
            "a:shade" => {
                r *= v;
                g *= v;
                b *= v;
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
        let mut doc = PptDoc {
            pkg,
            pres,
            pres_rels,
            slides: Vec::new(),
            parts: HashMap::new(),
            themes: HashMap::new(),
            media: Vec::new(),
            next_new: 1,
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
            "theme": {"major": th.major, "minor": th.minor, "majorEa": th.major_ea, "minorEa": th.minor_ea},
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
            if let Some(v) = self.shape(e, ctx, &src, false) {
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
        let layout = self.parts.get(&s.layout);
        let master = self.master_of(&s.layout);
        let dir = s
            .part
            .as_deref()
            .map(dir_of)
            .unwrap_or_else(|| "ppt/slides".into());
        let src = Src {
            dir: &dir,
            rels: &s.rels,
            layout,
            master,
        };
        let mut shapes = Vec::new();
        if let Some(tree) = s.doc.root.child("p:cSld").and_then(|c| c.child("p:spTree")) {
            for e in tree.elements().filter(|e| is_shape(&e.name)) {
                if let Some(v) = self.shape(e, &ctx, &src, true) {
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
    fn shape(&self, e: &El, ctx: &Ctx, src: &Src, own: bool) -> Option<Value> {
        let e = if e.name == "mc:AlternateContent" {
            let pick = e.child("mc:Fallback").or_else(|| e.child("mc:Choice"))?;
            let inner = pick.elements().find(|c| is_shape(&c.name))?;
            let mut v = self.shape(inner, ctx, src, false)?;
            if own {
                v["id"] = json!(cnv_id(inner).unwrap_or_default());
                v["locked"] = json!(true);
            }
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
            "id": cnv_id(e).unwrap_or_default(),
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
                let fill = ctx.fill(spr).or_else(|| {
                    let r = style?.child("a:fillRef")?;
                    (r.attr("idx").unwrap_or("0") != "0")
                        .then(|| ctx.color(r).map(Value::from))
                        .flatten()
                });
                v["fill"] = fill.unwrap_or(Value::Null);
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
                let sx = if ch.w > 0 {
                    off.w as f64 / ch.w as f64
                } else {
                    1.0
                };
                let sy = if ch.h > 0 {
                    off.h as f64 / ch.h as f64
                } else {
                    1.0
                };
                for c in e.elements().filter(|c| is_shape(&c.name)) {
                    if let Some(mut k) = self.shape(
                        c,
                        ctx,
                        &Src {
                            layout: None,
                            master: None,
                            ..*src
                        },
                        false,
                    ) {
                        // into the group's own frame, relative to its corner
                        let f = |k: &Value, n: &str| k[n].as_i64().unwrap_or(0) as f64;
                        k["x"] = json!(((f(&k, "x") - ch.x as f64) * sx).round() as i64);
                        k["y"] = json!(((f(&k, "y") - ch.y as f64) * sy).round() as i64);
                        k["w"] = json!((f(&k, "w") * sx).round() as i64);
                        k["h"] = json!((f(&k, "h") * sy).round() as i64);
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

        let mut paras = Vec::new();
        let mut counters = [0usize; 9];
        for p in tb.elements().filter(|e| e.name == "a:p") {
            paras.push(self.paragraph(p, &levels, ctx, scale, ln_reduce, &mut counters));
        }
        if paras.is_empty() {
            paras.push(json!({"type": "paragraph", "attrs": {"css": level_css(&levels[0], scale, ln_reduce, true)}}));
        }
        json!({
            "anchor": anchor,
            "inset": inset,
            "wrap": wrap,
            "vert": vert,
            "doc": {"type": "doc", "content": paras},
        })
    }

    /// The text styles of the slide's master (or, out of context, of any master).
    fn master_styles_for<'a>(&'a self, _shape: &El, master: Option<&'a PartDoc>) -> Option<&'a El> {
        master
            .or_else(|| self.parts.values().find(|p| p.part.contains("slideMaster")))
            .and_then(|m| m.doc.root.child("p:txStyles"))
    }

    fn paragraph(
        &self,
        p: &El,
        levels: &Levels,
        ctx: &Ctx,
        scale: f64,
        ln_reduce: f64,
        counters: &mut [usize; 9],
    ) -> Value {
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
                "a:br" => content.push(json!({"type": "hard_break"})),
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
        // bullets: none on empty lines; numbers count paragraphs at the same level
        let bullet = match &l.bu {
            Some(Some(c)) if !content.is_empty() => {
                if c == "#" {
                    counters[lvl] += 1;
                    for n in counters.iter_mut().skip(lvl + 1) {
                        *n = 0;
                    }
                    Some(format!("{}.", counters[lvl]))
                } else {
                    Some(bullet_char(c, l.bu_font.as_deref()))
                }
            }
            _ => None,
        };
        if bullet.is_none() {
            counters[lvl] = 0;
        }
        // the paragraph's own alignment; the inherited one is part of its look (css)
        let align = ppr.and_then(|p| p.attr("algn")).map(|a| match a {
            "ctr" => "center",
            "r" => "right",
            "just" | "dist" | "justLow" | "thaiDist" => "both",
            _ => "left",
        });
        let mut attrs = json!({
            "css": level_css(&l, scale, ln_reduce, content.is_empty()),
            "lvl": lvl,
            "align": align,
        });
        if let Some(b) = bullet {
            attrs["bullet"] = json!(b);
        }
        if let Some(ppr) = ppr {
            attrs["ppr"] = json!(ppr.to_xml());
        }
        if let Some(e) = end {
            attrs["end"] = json!(e.to_xml());
        }
        let mut v = json!({"type": "paragraph", "attrs": attrs});
        if !content.is_empty() {
            v["content"] = json!(content);
        }
        v
    }

    fn table(&self, tbl: &El, ctx: &Ctx) -> Value {
        let cols: Vec<i64> = tbl
            .child("a:tblGrid")
            .map(|g| {
                g.elements()
                    .filter_map(|c| c.attr("w").and_then(|v| v.parse().ok()))
                    .collect()
            })
            .unwrap_or_default();
        let mut rows = Vec::new();
        for tr in tbl.elements().filter(|e| e.name == "a:tr") {
            let mut cells = Vec::new();
            for tc in tr.elements().filter(|e| e.name == "a:tc") {
                if tc.attr("hMerge") == Some("1") || tc.attr("vMerge") == Some("1") {
                    cells.push(json!({"skip": true}));
                    continue;
                }
                let text: Vec<String> = tc
                    .child("a:txBody")
                    .map(|t| {
                        t.elements()
                            .filter(|e| e.name == "a:p")
                            .map(|p| p.visible_text())
                            .collect()
                    })
                    .unwrap_or_default();
                let fill = tc.child("a:tcPr").and_then(|p| ctx.fill(Some(p)));
                cells.push(json!({
                    "text": text.join("\n"),
                    "fill": fill,
                    "span": tc.attr("gridSpan").and_then(|v| v.parse::<i64>().ok()).unwrap_or(1),
                    "rows": tc.attr("rowSpan").and_then(|v| v.parse::<i64>().ok()).unwrap_or(1),
                }));
            }
            rows.push(json!({"h": tr.attr("h").and_then(|v| v.parse::<i64>().ok()).unwrap_or(0), "cells": cells}));
        }
        json!({"cols": cols, "rows": rows})
    }

    /// The bytes and type of a picture, by the key the model gives it.
    pub fn media(&self, key: &str) -> Option<(Vec<u8>, &'static str)> {
        let ext = key.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        if let Some(m) = self.media.iter().find(|m| m.part == key) {
            return Some((m.data.clone(), mime_of(&m.ext)));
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
        // the notes belong to the original slide
        rels.list.retain(|r| !r.typ.ends_with("/notesSlide"));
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

fn cnv_id(e: &El) -> Option<String> {
    let nv = e.elements().find(|c| c.name.starts_with("p:nv"))?;
    nv.child("p:cNvPr")?.attr("id").map(str::to_string)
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

fn line_of(sp_pr: Option<&El>, style: Option<&El>, ctx: &Ctx) -> Value {
    let ln = sp_pr.and_then(|s| s.child("a:ln"));
    if let Some(ln) = ln {
        if ln.child("a:noFill").is_some() {
            return Value::Null;
        }
        let w = ln
            .attr("w")
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(12700);
        if let Some(c) = ln.child("a:solidFill").and_then(|f| ctx.color(f)) {
            return json!({"color": c, "w": w});
        }
        if let Some(c) = style
            .and_then(|s| s.child("a:lnRef"))
            .filter(|r| r.attr("idx") != Some("0"))
            .and_then(|r| ctx.color(r))
        {
            return json!({"color": c, "w": w});
        }
        return Value::Null;
    }
    match style
        .and_then(|s| s.child("a:lnRef"))
        .filter(|r| r.attr("idx") != Some("0"))
    {
        Some(r) => ctx
            .color(r)
            .map(|c| json!({"color": c, "w": 12700}))
            .unwrap_or(Value::Null),
        None => Value::Null,
    }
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

fn level_css(l: &Lvl, scale: f64, ln_reduce: f64, empty: bool) -> String {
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
    }
    if let Some(b) = l.spc_bef {
        css.push(format!("padding-top:{}pt", round2(b * scale)));
    }
    if let Some(a) = l.spc_aft {
        css.push(format!("padding-bottom:{}pt", round2(a * scale)));
    }
    let ln = l.ln.unwrap_or(1.0) - ln_reduce;
    css.push(format!("line-height:{}", round2(ln.max(0.5) * 1.2)));
    if empty {
        css.push("min-height:1em".into());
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
    if let Some(c) = rpr.child("a:solidFill").and_then(|f| ctx.color(f)) {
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
    /// A shape with an `id` from the file keeps its XML; `moved` and `text` change it.
    /// Shapes the list leaves out are deleted; ones with `new` are added.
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
        let mut used_media: BTreeSet<String> = BTreeSet::new();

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
                r.list.retain(|x| !x.typ.ends_with("/notesSlide"));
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
            let ctx = self.ctx_for(&slide.layout);
            self.apply_shapes(
                &mut doc,
                &mut rels,
                s["shapes"].as_array().map(Vec::as_slice).unwrap_or(&[]),
                &ctx,
                &mut used_media,
            )?;
            if s.get("hidden").and_then(|v| v.as_bool()) == Some(true) {
                doc.root.set_attr("show", "0");
            } else if s.get("hidden").is_some() {
                doc.root.remove_attr("show");
            }
            // pictures added to this slide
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
                changed.insert(part.clone(), bytes);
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

        // the new order
        if let Some(lst) = pres.root.child_mut("p:sldIdLst") {
            lst.children = sld_ids.into_iter().map(Node::El).collect();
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
        changed.insert("ppt/presentation.xml".into(), pres.to_bytes());
        if pres_rels.changed {
            changed.insert(
                rels_path("ppt/presentation.xml"),
                pres_rels.to_bytes_without(&BTreeSet::new()),
            );
        }

        // new pictures that are on a slide
        for m in self.media.iter().filter(|m| used_media.contains(&m.part)) {
            added.push((m.part.clone(), m.data.clone()));
            if add_default(&mut ct, &m.ext, mime_of(&m.ext)) {
                ct_changed = true;
            }
        }
        if ct_changed {
            changed.insert("[Content_Types].xml".into(), ct.to_bytes());
        }
        self.pkg.rebuild(&changed, &added, &removed)
    }

    fn apply_shapes(
        &self,
        doc: &mut xml::Doc,
        rels: &mut Rels,
        shapes: &[Value],
        ctx: &Ctx,
        used_media: &mut BTreeSet<String>,
    ) -> Result<()> {
        let mut max_id = 1i64;
        collect_max_id(&doc.root, &mut max_id);
        let tree = doc
            .root
            .child_mut("p:cSld")
            .and_then(|c| c.child_mut("p:spTree"))
            .ok_or_else(|| anyhow!("slide has no shape tree"))?;
        let old: Vec<Node> = std::mem::take(&mut tree.children);
        let mut head = Vec::new();
        let mut tail = Vec::new();
        let mut by_id: HashMap<String, El> = HashMap::new();
        for n in old {
            match n {
                Node::El(e) if is_shape(&e.name) => {
                    let id = if e.name == "mc:AlternateContent" {
                        e.elements()
                            .flat_map(|c| c.elements())
                            .find(|c| is_shape(&c.name))
                            .and_then(cnv_id)
                    } else {
                        cnv_id(&e)
                    };
                    by_id.insert(id.unwrap_or_default(), e);
                }
                Node::El(e) if e.name == "p:nvGrpSpPr" || e.name == "p:grpSpPr" => {
                    head.push(Node::El(e))
                }
                Node::El(e) => tail.push(Node::El(e)),
                Node::Text(_) => {}
            }
        }
        let mut out = head;
        for s in shapes {
            if s["new"].as_bool() == Some(true) {
                max_id += 1;
                let x = self.new_shape(s, max_id, rels, used_media)?;
                out.push(Node::El(xml::parse_fragment(&x)?));
                continue;
            }
            let id = s["id"].as_str().unwrap_or("");
            let Some(mut e) = by_id.remove(id) else {
                continue;
            };
            if s["moved"].as_bool() == Some(true) {
                set_geom(&mut e, s);
            }
            if let Some(d) = s.get("doc").filter(|_| s["text"].as_bool() == Some(true)) {
                set_text(&mut e, d, ctx)?;
            }
            out.push(Node::El(e));
        }
        out.extend(tail);
        tree.children = out;
        Ok(())
    }

    fn new_shape(
        &self,
        s: &Value,
        id: i64,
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
                let target = relative("ppt/slides", key);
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
    let n = |k: &str| s[k].as_i64().unwrap_or(0).to_string();
    let holder: Option<&mut El> = match e.name.as_str() {
        "p:graphicFrame" => {
            if e.child("p:xfrm").is_none() {
                e.children.push(Node::El(El::new("p:xfrm")));
            }
            e.child_mut("p:xfrm")
        }
        "p:grpSp" => e.child_mut("p:grpSpPr").map(ensure_xfrm),
        "mc:AlternateContent" => None,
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
}

fn ensure_xfrm(p: &mut El) -> &mut El {
    if p.child("a:xfrm").is_none() {
        p.children.insert(0, Node::El(El::new("a:xfrm")));
    }
    p.child_mut("a:xfrm").unwrap()
}

/// Replace a shape's paragraphs, keeping its text frame settings.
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
    if e.child("p:txBody").is_none() {
        e.children.push(Node::El(
            El::new("p:txBody")
                .with_child(El::new("a:bodyPr"))
                .with_child(El::new("a:lstStyle")),
        ));
    }
    let tb = e.child_mut("p:txBody").unwrap();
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
    let orig_align = ppr.attr("algn").map(str::to_string);
    let want = match a["align"].as_str() {
        Some("center") => Some("ctr"),
        Some("right") => Some("r"),
        Some("both") => Some("just"),
        Some("left") => Some("l"),
        _ => None,
    };
    match (want, orig_align.as_deref()) {
        (Some(w), _) => ppr.set_attr("algn", w),
        (None, Some(_)) => ppr.remove_attr("algn"),
        _ => {}
    }
    if !ppr.attrs.is_empty() || !ppr.children.is_empty() {
        out.push_str(&ppr.to_xml());
    }
    for item in p["content"].as_array().map(Vec::as_slice).unwrap_or(&[]) {
        match item["type"].as_str() {
            Some("text") => {
                let marks = item["marks"].as_array().map(Vec::as_slice).unwrap_or(&[]);
                out.push_str("<a:r>");
                out.push_str(&run_rpr(marks, ctx)?);
                out.push_str("<a:t>");
                esc_text(item["text"].as_str().unwrap_or(""), out);
                out.push_str("</a:t></a:r>");
            }
            Some("hard_break") => out.push_str("<a:br/>"),
            Some("tab") => out.push_str("<a:r><a:t>\t</a:t></a:r>"),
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
    if let Some(e) = a["end"].as_str().filter(|s| !s.is_empty())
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
fn run_rpr(marks: &[Value], ctx: &Ctx) -> Result<String> {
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
    let have = rpr.child("a:solidFill").and_then(|f| ctx.color(f));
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
    Ok(rpr.to_xml())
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
        shapes[0]["text"] = json!(true);
        shapes[0]["doc"] = json!({"type": "doc", "content": [{"type": "paragraph", "attrs": {"align": "center"}, "content": [
            {"type": "text", "text": "你好 offsed", "marks": [{"type": "bold", "attrs": {"on": true}}, {"type": "color", "attrs": {"map": {"w:val": "C00000"}}}]}
        ]}]});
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
}
