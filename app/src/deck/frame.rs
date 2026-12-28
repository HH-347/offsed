//! Text on a slide: how its paragraphs look, and where they are in their box.

use super::model::{Anchor, Direction, Shape, Text, What};
use crate::canvas::Ink;
use crate::rich::cache::LineCache;
use crate::rich::doc::*;
use crate::rich::keys::Places;
use crate::rich::lines::*;
use crate::rich::numbers::slide_number;
use crate::text::{TextEngine, font_stack};
use egui::{Pos2, Rect, Vec2, pos2, vec2};
use std::rc::Rc;
use vello_cpu::kurbo::{Affine, Point};

/// Knows how text on a slide looks: by its marks and what the slide master says
pub struct SlideDress {
    pub link: Ink,
}

/// The value of an attribute in the first tag of a piece of XML
fn attribute<'x>(xml: &'x str, name: &str) -> Option<&'x str> {
    let tag = &xml[..xml.find('>')?];
    let at = tag.find(&format!(" {name}=\""))? + name.len() + 3;
    Some(&tag[at..at + tag[at..].find('"')?])
}

impl Dress for SlideDress {
    fn look(&self, para: &Para, marks: &Marks) -> Look {
        let nothing = serde_json::Value::Null;
        let l = para.attr("look").unwrap_or(&nothing);
        let scale = l["scale"].as_f64().unwrap_or(1.0);
        let (latin, east) = (l["latin"].as_str().unwrap_or(""), l["ea"].as_str().unwrap_or(""));
        let mut look = Look::new(latin, l["size"].as_f64().unwrap_or(18.0) as f32);
        if !east.is_empty() {
            look.east = font_stack(east).into();
        }
        look.bold = l["b"] == true;
        look.italic = l["i"] == true;
        look.under = if l["u"] == true { Under::Single } else { Under::None };
        look.color = l["color"].as_str().and_then(Ink::parse).unwrap_or(Ink::BLACK);
        for m in marks.iter() {
            let on = m.attrs["on"] != false;
            match m.kind {
                Kind::Bold => look.bold = on,
                Kind::Italic => look.italic = on,
                Kind::Strike => look.strike = u8::from(on),
                Kind::Underline => {
                    look.under = match m.attrs["val"].as_str().unwrap_or("single") {
                        "none" => Under::None,
                        "double" => Under::Double,
                        "dotted" => Under::Dotted,
                        "dash" => Under::Dashed,
                        "wave" => Under::Wave,
                        _ => Under::Single,
                    }
                }
                Kind::Size => look.size = (m.attrs["pt"].as_f64().unwrap_or(18.0) * scale) as f32,
                Kind::Color => look.color = m.attrs["map"]["w:val"].as_str().and_then(Ink::parse).unwrap_or(look.color),
                Kind::Font => {
                    let map = &m.attrs["map"];
                    if let Some(f) = map["w:ascii"].as_str().or(map["w:hAnsi"].as_str()) {
                        look.font = font_stack(f).into();
                    }
                    if let Some(f) = map["w:eastAsia"].as_str() {
                        look.east = font_stack(f).into();
                    }
                }
                Kind::Sup => (look.rise, look.small) = (look.size * 0.33, true),
                Kind::Sub => (look.rise, look.small) = (-look.size * 0.14, true),
                Kind::Other => {
                    let xml = m.attrs["xml"].as_str().unwrap_or("");
                    if attribute(xml, "strike") == Some("dblStrike") {
                        look.strike = 2;
                    }
                    match attribute(xml, "cap") {
                        Some("all") => look.caps = Caps::All,
                        Some("small") => look.caps = Caps::Small,
                        _ => {}
                    }
                    if let Some(gap) = attribute(xml, "spc").and_then(|v| v.parse::<f32>().ok()) {
                        look.spacing = gap / 100.0;
                    }
                    if let Some((_, h)) = xml.split_once("<a:highlight>") {
                        look.back = attribute(h, "val").and_then(Ink::parse).unwrap_or(Ink::NONE);
                    }
                    if xml.contains("<a:hlinkClick") {
                        look.color = self.link;
                        look.under = Under::Single;
                    }
                }
                _ => {}
            }
        }
        look
    }
    fn atom(&self, para: &Para, atom: &Atom, marks: &Marks) -> Shown {
        Shown::Text(atom.text("label").into(), self.look(para, marks))
    }
}

fn number(para: &Para, key: &str) -> f32 {
    para.attr("look").and_then(|l| l[key].as_f64()).unwrap_or(0.0) as f32
}

fn setting(para: &Para, text: &Text) -> Setting {
    let look = para.attr("look");
    let align = para.attr("align").and_then(|a| a.as_str()).or_else(|| look?["align"].as_str());
    let leading = match (look.and_then(|l| l["exactly"].as_f64()), look.and_then(|l| l["line"].as_f64())) {
        (Some(p), _) => Leading::Exactly(p as f32),
        (_, Some(n)) => Leading::Times(n as f32),
        _ => Leading::Times(1.0),
    };
    Setting {
        align: match align {
            Some("center") => Align::Center,
            Some("right") => Align::Right,
            Some("both") => Align::Justify,
            _ => Align::Left,
        },
        left: number(para, "left"),
        first: number(para, "first"),
        leading,
        every_tab: 72.0,
        wrap: text.wrap,
        upright: text.direction == Direction::Upright,
        east_extra: false,
        ..Setting::default()
    }
}

/// How the paragraphs of a text are set, with their bullets and numbers
fn settings(text: &Text, doc: &Doc, dress: &dyn Dress) -> Vec<Setting> {
    let mut seen: Vec<Option<(String, u32)>> = Vec::new(); // the last number of each level
    doc.blocks
        .iter()
        .map(|b| {
            let nothing = Para::default();
            let p = b.para().unwrap_or(&nothing);
            let mut set = setting(p, text);
            let level = p.attr("lvl").and_then(|v| v.as_u64()).unwrap_or(0) as usize;
            let empty = p.content.is_empty();
            let mark = match (p.attr("auto"), p.attr("bullet").and_then(|b| b.as_str())) {
                (Some(auto), _) => {
                    let way = auto["type"].as_str().unwrap_or("arabicPeriod");
                    let last = seen.get(level).and_then(|s| s.as_ref()).filter(|s| s.0 == way).map(|s| s.1);
                    let n = last.map_or(auto["start"].as_u64().unwrap_or(1).max(1) as u32, |n| n + 1);
                    // empty lines are not counted
                    if !empty {
                        seen.resize(level + 1, None);
                        seen[level] = Some((way.to_string(), n));
                    }
                    Some(slide_number(n, way))
                }
                (None, bullet) => {
                    seen.truncate(level);
                    bullet.map(str::to_string)
                }
            };
            if let Some(mark) = mark.filter(|_| !empty) {
                let first = p.content.runs.first().map_or_else(no_marks, |r| r.marks.clone());
                let mut look = Look { under: Under::None, strike: 0, back: Ink::NONE, rise: 0.0, small: false, ..dress.look(p, &first) };
                let own = |k: &str| p.attr("look").map(|l| &l[k]);
                if let Some(c) = own("bulletColor").and_then(|c| c.as_str()).and_then(Ink::parse) {
                    look.color = c;
                }
                look.size *= own("bulletSize").and_then(|z| z.as_f64()).unwrap_or(1.0) as f32;
                // the mark stands in the space before the text
                let gap = if set.first < 0.0 { MarkerGap::Wide(-set.first) } else { MarkerGap::Wide(look.size * 1.1) };
                set.marker = Some(Marker { text: mark, look, gap });
            }
            set
        })
        .collect()
}

/// A text that is laid out, in a system of its own: lines run to the right from zero.
pub struct Frame {
    pub paras: Vec<(f32, Rc<Lines>)>,
    /// Where the text begins, and how high it is
    pub top: f32,
    pub height: f32,
    /// From there to the box it is in
    pub to_box: Affine,
}

pub fn lay_out(engine: &mut TextEngine, cache: &mut LineCache, text: &Text, doc: &Doc, area: Vec2, dress: &dyn Dress) -> Frame {
    let [l, t, r, b] = text.inset;
    let (w, h) = ((area.x - l - r).max(1.0), (area.y - t - b).max(1.0));
    let (x, y) = (f64::from(l), f64::from(t));
    let (size, to_box) = match text.direction {
        Direction::Across => (vec2(w, h), Affine::translate((x, y))),
        Direction::Down | Direction::Upright => (vec2(h, w), Affine::new([0.0, 1.0, -1.0, 0.0, x + f64::from(w), y])),
        Direction::Up => (vec2(h, w), Affine::new([0.0, -1.0, 1.0, 0.0, x, y + f64::from(h)])),
    };
    let mut at = 0.0;
    let mut paras = Vec::new();
    let mut after = 0.0;
    for (i, (block, set)) in doc.blocks.iter().zip(settings(text, doc, dress)).enumerate() {
        let gap = |side: &str| {
            let p = block.para()?;
            let line = dress.look(p, &no_marks()).size * 1.2;
            Some(number(p, side) + number(p, &format!("{side}Lines")) * line)
        };
        if i > 0 {
            at += after + gap("before").unwrap_or(0.0);
        }
        let lines = cache.lay(engine, block, &set, size.x, 0, dress);
        let height = lines.height;
        paras.push((at, lines));
        at += height;
        after = gap("after").unwrap_or(0.0);
    }
    let top = match text.anchor {
        Anchor::Top => 0.0,
        Anchor::Middle => (size.y - at) / 2.0,
        Anchor::Bottom => size.y - at,
    };
    Frame { paras, top, height: at, to_box }
}

impl Frame {
    fn para(&self, pos: &Pos) -> Option<(f32, &Rc<Lines>)> {
        self.paras.get(*pos.path.first()?).map(|(y, l)| (self.top + y, l))
    }
    /// The place closest to a point
    pub fn hit(&self, p: Pos2) -> Option<(Pos, bool)> {
        let i = self.paras.iter().rposition(|(y, _)| p.y >= self.top + y).unwrap_or(0);
        let (y, lines) = self.paras.get(i)?;
        let (at, end) = lines.hit(pos2(p.x, p.y - self.top - y));
        Some((Pos::new(vec![i], at), end))
    }
    pub fn caret(&self, pos: &Pos, at_line_end: bool) -> Option<Rect> {
        let (y, lines) = self.para(pos)?;
        Some(lines.caret(pos.at, at_line_end).translate(vec2(0.0, y)))
    }
    /// What is selected, as boxes
    pub fn areas(&self, from: &Pos, to: &Pos) -> Vec<Rect> {
        let mut out = Vec::new();
        let (Some(&a), Some(&b)) = (from.path.first(), to.path.first()) else { return out };
        for i in a..=b.min(self.paras.len().saturating_sub(1)) {
            let (y, lines) = &self.paras[i];
            let y = vec2(0.0, self.top + y);
            let start = if i == a { from.at } else { 0 };
            let whole = lines.ends_of(lines.lines.len().saturating_sub(1)).1;
            let end = if i == b { to.at } else { whole };
            out.extend(lines.areas(start..end).into_iter().map(|(_, r)| r.translate(y)));
            if i < b {
                // the end of the paragraph is selected, too
                let last = &lines.lines[lines.lines.len() - 1];
                let x = lines.caret(whole, true).min.x;
                out.push(Rect::from_min_size(pos2(x, last.top), vec2(4.0, last.height)).translate(y));
            }
        }
        out
    }
}

/// A text of a shape and where its box is on the slide
pub struct Spot {
    pub path: String,
    pub to_slide: Affine,
    pub size: Vec2,
}

/// From a shape's own system, in which its corner is zero, to the one it is in
pub fn place(s: &Shape) -> Affine {
    let size = s.size();
    let (w, h) = (f64::from(size.x) / 2.0, f64::from(size.y) / 2.0);
    let at = Affine::translate((s.x / super::model::EMU, s.y / super::model::EMU));
    if s.turn == 0.0 { at } else { at * Affine::rotate_about(s.turn.to_radians(), Point::new(w, h)) }
}
pub fn flip(size: Vec2, across: bool, over: bool) -> Affine {
    let (w, h) = (f64::from(size.x), f64::from(size.y));
    let k = |on: bool| if on { -1.0 } else { 1.0 };
    Affine::new([k(across), 0.0, 0.0, k(over), if across { w } else { 0.0 }, if over { h } else { 0.0 }])
}
/// Text is not mirrored along with its shape, but stands on its head in one that does.
pub fn text_place(s: &Shape, mirrored: bool) -> Affine {
    let size = s.size();
    let half = Point::new(f64::from(size.x) / 2.0, f64::from(size.y) / 2.0);
    let turned = if s.flip_v { Affine::rotate_about(std::f64::consts::PI, half) } else { Affine::IDENTITY };
    if mirrored { flip(size, true, false) * turned } else { turned }
}

/// How high the rows of a table are: as the file says, or as their text needs
pub fn row_heights(engine: &mut TextEngine, cache: &mut LineCache, table: &super::model::Table, dress: &dyn Dress) -> Vec<f32> {
    let e = super::model::EMU;
    let mut heights: Vec<f32> = table.rows.iter().map(|r| (r.height / e) as f32).collect();
    for tall in [false, true] {
        for (r, row) in table.rows.iter().enumerate() {
            for (c, cell) in row.cells.iter().enumerate() {
                let Some(cell) = cell.as_ref().filter(|x| (x.down > 1) == tall) else { continue };
                let w = table.columns.iter().skip(c).take(cell.across).sum::<f64>() / e;
                if cell.text.direction != Direction::Across {
                    continue;
                }
                let need = lay_out(engine, cache, &cell.text, &cell.text.doc, vec2(w as f32, 0.0), dress).height + cell.text.inset[1] + cell.text.inset[3];
                let last = (r + cell.down - 1).min(heights.len() - 1);
                let have: f32 = heights[r..=last].iter().sum();
                if need > have {
                    heights[last] += need - have;
                }
            }
        }
    }
    heights
}

/// All texts of a shape and where they are. `to` leads from the system the shape is in
/// to the slide.
pub fn spots(engine: &mut TextEngine, cache: &mut LineCache, s: &Shape, to: Affine, mirrored: bool, path: &str, dress: &dyn Dress, out: &mut Vec<Spot>) {
    if s.locked {
        return;
    }
    let here = to * place(s);
    if s.text.is_some() {
        out.push(Spot { path: path.into(), to_slide: here * text_place(s, mirrored), size: s.size() });
    }
    let step = |x: String| if path.is_empty() { x } else { format!("{path}/{x}") };
    match &s.what {
        What::Table(t) => {
            let heights = row_heights(engine, cache, t, dress);
            for (r, c, area) in cells(t, &heights) {
                out.push(Spot { path: step(format!("c{r},{c}")), to_slide: here * Affine::translate((f64::from(area.min.x), f64::from(area.min.y))), size: area.size() });
            }
        }
        What::Group(kids) => {
            let inside = here * flip(s.size(), s.flip_h, s.flip_v);
            for k in kids {
                spots(engine, cache, k, inside, mirrored ^ s.flip_h ^ s.flip_v, &step(format!("g{}", k.number.unwrap_or(0))), dress, out);
            }
        }
        _ => {}
    }
}

/// Where the cells of a table are: row, number and box of each
pub fn cells(t: &super::model::Table, heights: &[f32]) -> Vec<(usize, usize, Rect)> {
    let xs: Vec<f32> = std::iter::once(0.0).chain(t.columns.iter().scan(0.0, |x, w| { *x += w / super::model::EMU; Some(*x as f32) })).collect();
    let ys: Vec<f32> = std::iter::once(0.0).chain(heights.iter().scan(0.0, |y, h| { *y += h; Some(*y) })).collect();
    let mut out = Vec::new();
    for (r, row) in t.rows.iter().enumerate() {
        for (c, cell) in row.cells.iter().enumerate() {
            let Some(cell) = cell else { continue };
            let end = |list: &[f32], i: usize| list.get(i).or(list.last()).copied().unwrap_or(0.0);
            out.push((r, c, Rect::from_min_max(pos2(end(&xs, c), end(&ys, r)), pos2(end(&xs, c + cell.across), end(&ys, r + cell.down)))));
        }
    }
    out
}

/// The text that is being changed, for the keyboard
pub struct Spotted<'a> {
    pub engine: &'a mut TextEngine,
    pub cache: &'a mut LineCache,
    pub text: Text,
    pub size: Vec2,
    pub dress: &'a dyn Dress,
}

impl Spotted<'_> {
    pub fn frame(&mut self, doc: &Doc) -> Frame {
        lay_out(self.engine, self.cache, &self.text, doc, self.size, self.dress)
    }
}

impl Places for Spotted<'_> {
    fn caret(&mut self, doc: &Doc, at: &Pos, at_line_end: bool) -> Option<Rect> {
        self.frame(doc).caret(at, at_line_end)
    }
    fn beside_line(&mut self, doc: &Doc, at: &Pos, at_line_end: bool, x: f32, down: bool) -> Option<(Pos, bool)> {
        let frame = self.frame(doc);
        let i = *at.path.first()?;
        let (_, lines) = frame.paras.get(i)?;
        let line = lines.line_at(at.at, at_line_end);
        let (i, line) = match (down, line) {
            (true, l) if l + 1 < lines.lines.len() => (i, l + 1),
            (true, _) => (i + 1, 0),
            (false, 0) => {
                let i = i.checked_sub(1)?;
                (i, frame.paras.get(i)?.1.lines.len().saturating_sub(1))
            }
            (false, l) => (i, l - 1),
        };
        let (at, end) = frame.paras.get(i)?.1.hit_line(line, x);
        Some((Pos::new(vec![i], at), end))
    }
    fn line_ends(&mut self, doc: &Doc, at: &Pos, at_line_end: bool) -> Option<(Pos, Pos)> {
        let frame = self.frame(doc);
        let (_, lines) = frame.para(at)?;
        let (a, b) = lines.ends_of(lines.line_at(at.at, at_line_end));
        Some((Pos::new(at.path.clone(), a), Pos::new(at.path.clone(), b)))
    }
    fn hit(&mut self, doc: &Doc, p: Pos2) -> Option<(Pos, bool)> {
        self.frame(doc).hit(p)
    }
    fn page(&self) -> f32 {
        self.size.y
    }
}
