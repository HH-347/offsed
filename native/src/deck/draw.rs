//! Painting a slide. Everything is in points of the slide.

use super::frame::{self, Frame, SlideDress};
use super::model::*;
use super::shapes;
use crate::canvas::{Canvas, Ink, Picture, Pictures};
use crate::i18n::t;
use crate::rich::cache::LineCache;
use crate::rich::doc::{Doc, Pos};
use crate::rich::lines::Dress;
use crate::text::{self, Look, TextEngine};
use egui::{Pos2, Rect, Vec2, pos2, vec2};
use vello_cpu::kurbo::{Affine, BezPath, Cap, Join, Point, Shape as _, Stroke};
use vello_cpu::peniko::{ColorStop, Gradient};

/// A text that somebody is changing: it is shown as it is now, with the cursor
pub struct Editing<'a> {
    pub shape: usize,
    pub path: &'a str,
    pub doc: &'a Doc,
    pub from: Pos,
    pub to: Pos,
    /// Where the cursor is, if it is to be seen just now
    pub caret: Option<(Pos, bool)>,
    /// What the input method is not sure of yet
    pub composing: Option<(Pos, Pos)>,
}

pub struct Stage<'a, 'c> {
    pub canvas: &'a mut Canvas<'c>,
    pub engine: &'a mut TextEngine,
    pub cache: &'a mut LineCache,
    pub pictures: &'a mut Pictures,
    pub file: &'a offsed::pptx::PptDoc,
    pub common: &'a Common,
    /// Shows where something can be put in: hints in empty boxes, lines of tables
    pub guides: bool,
    pub editing: Option<&'a Editing<'a>>,
}

impl<'c> Stage<'_, 'c> {
    fn within<R>(&mut self, place: Affine, draw: impl FnOnce(&mut Stage<'_, 'c>) -> R) -> R {
        let Stage { canvas, engine, cache, pictures, file, common, guides, editing } = self;
        canvas.transformed(place, |canvas| draw(&mut Stage { canvas, engine, cache, pictures, file, common, guides: *guides, editing: *editing }))
    }
    fn dress(&self) -> SlideDress {
        SlideDress { link: self.common.link }
    }

    pub fn slide(&mut self, slide: &Slide) {
        let size = self.common.size();
        let area = Rect::from_min_size(Pos2::ZERO, size);
        self.canvas.fill(area, Ink::WHITE);
        let layout = self.common.layout(&slide.layout);
        let back = slide.back.as_ref().or(layout.map(|l| &l.back));
        let picture = back.and_then(|b| b.picture.as_deref()).and_then(|k| self.pictures.get(k, &|k| Some(self.file.media(k)?.0))).cloned();
        if let Some(p) = picture {
            // it fills the slide, and what sticks out is cut off
            let (a, b) = (size.x / size.y, p.width as f32 / p.height.max(1) as f32);
            let part = if b > a { vec2(a / b, 1.0) } else { vec2(1.0, b / a) };
            self.canvas.image_part(area, &p, Rect::from_center_size(pos2(0.5, 0.5), part));
        } else if let Some(f) = back.and_then(|b| b.fill.as_ref()) {
            if let Fill::Solid(c) = f { self.canvas.fill(area, *c) } else { self.fill(&crate::canvas::rect(area).to_path(0.1), size, f) }
        }
        let common = self.common;
        let editing = self.editing.take();
        let guides = std::mem::replace(&mut self.guides, false);
        for s in layout.map(|l| &common.layout(&l.key).unwrap_or(l).under).into_iter().flatten() {
            self.shape(s, false, "");
        }
        self.guides = guides;
        for (i, s) in slide.shapes.iter().enumerate() {
            self.editing = editing.filter(|e| e.shape == i);
            self.shape(s, false, "");
        }
    }

    fn fill(&mut self, path: &BezPath, size: Vec2, fill: &Fill) {
        match fill {
            Fill::Solid(c) => self.canvas.fill_path(path, *c),
            Fill::Gradient { angle, stops } => {
                let list: Vec<ColorStop> = stops.iter().map(|(at, c)| ColorStop::from((*at, c.color()))).collect();
                let (w, h) = (f64::from(size.x), f64::from(size.y));
                let middle = Point::new(w / 2.0, h / 2.0);
                let gradient = match angle {
                    Some(a) => {
                        // as in CSS: 0 goes up, 90 to the right, and the corners get the last colours
                        let (sin, cos) = a.to_radians().sin_cos();
                        let half = (w * sin.abs() + h * cos.abs()) / 2.0;
                        let way = vello_cpu::kurbo::Vec2::new(sin * half, -cos * half);
                        Gradient::new_linear(middle - way, middle + way)
                    }
                    None => Gradient::new_radial(middle, (w.hypot(h) / 2.0) as f32),
                };
                self.canvas.fill_path_with(path, gradient.with_stops(list.as_slice()));
            }
        }
    }

    fn picture_in(&mut self, key: &str, area: Rect, part: Rect) -> bool {
        let Some(p) = self.pictures.get(key, &|k| Some(self.file.media(k)?.0)).cloned() else { return false };
        self.canvas.image_part(area, &p, part);
        true
    }

    /// `mirrored`: the group it is in is flipped, so that its text has to be flipped back
    fn shape(&mut self, s: &Shape, mirrored: bool, path: &str) {
        let size = s.size();
        let area = Rect::from_min_size(Pos2::ZERO, size);
        self.within(frame::place(s), |st| {
            st.within(frame::flip(size, s.flip_h, s.flip_v), |st| match &s.what {
                What::Shape | What::Line => st.outline(s, size),
                What::Picture { key, crop } => {
                    let part = Rect::from_min_max(pos2(crop[0], crop[1]), pos2(1.0 - crop[2], 1.0 - crop[3]));
                    let shown = key.as_ref().is_some_and(|k| st.picture_in(k, area, part));
                    if !shown {
                        st.instead(area, if crate::i18n::chinese() { "图片" } else { "Picture" });
                    }
                    if let Some(l) = &s.line {
                        st.canvas.stroke_path(&crate::canvas::rect(area).to_path(0.1), stroke(l), l.color);
                    }
                }
                What::Other(what) => {
                    let label = match what.as_str() {
                        "chart" => t().obj_chart,
                        "diagram" => t().obj_diagram,
                        _ => t().obj_object,
                    };
                    st.instead(area, label);
                }
                What::Group(kids) => {
                    for k in kids {
                        let step = format!("g{}", k.number.unwrap_or(0));
                        st.shape(k, mirrored ^ s.flip_h ^ s.flip_v, &if path.is_empty() { step } else { format!("{path}/{step}") });
                    }
                }
                What::Table(_) => {}
            });
            if let What::Table(table) = &s.what {
                st.table(table, path);
            }
            if let Some(text) = &s.text {
                let hint = s.placeholder.as_ref().filter(|_| st.guides && !s.locked).map(|p| if matches!(p.as_str(), "title" | "ctrTitle") { t().add_title } else { t().add_text });
                st.within(frame::text_place(s, mirrored), |st| st.text(text, size, path, hint));
            }
        });
    }

    fn outline(&mut self, s: &Shape, size: Vec2) {
        let (w, h) = (f64::from(size.x), f64::from(size.y));
        if s.is_line() || s.geometry.contains("onnector") {
            let line = s.line.clone().unwrap_or(Line { color: Ink::BLACK, width: 0.75, dash: String::new(), head: None, tail: None });
            for (p, ..) in shapes::outline(if s.geometry == "rect" { "line" } else { &s.geometry }, &s.adjust, w, h) {
                self.line(&p, &line);
            }
            return;
        }
        if !s.free.is_empty() {
            for f in s.free.iter() {
                let p = Affine::scale_non_uniform(w / f.width, h / f.height) * &f.path;
                if let Some(fill) = s.fill.as_ref().filter(|_| f.fill) {
                    self.fill(&p, size, fill);
                }
                if let Some(l) = s.line.as_ref().filter(|_| f.line) {
                    self.line(&p, l);
                }
            }
            return;
        }
        for (i, (p, fill, line)) in shapes::outline(&s.geometry, &s.adjust, w, h).iter().enumerate() {
            if let Some(shade) = fill {
                let picture = s.filled_with.as_ref().and_then(|k| self.pictures.get(k, &|k| Some(self.file.media(k)?.0))).cloned();
                if let Some(picture) = picture.filter(|_| i == 0) {
                    let whole = Rect::from_min_size(Pos2::ZERO, vec2(1.0, 1.0));
                    self.canvas.clip_path(p, |c| c.image_part(Rect::from_min_size(Pos2::ZERO, size), &picture, whole));
                } else if let Some(f) = s.fill.as_ref().map(|f| if *shade == 0.0 { f.clone() } else { f.shaded(*shade) }) {
                    if let (Fill::Solid(c), "rect") = (&f, s.geometry.as_str()) {
                        // (with sharp edges)
                        self.canvas.fill(Rect::from_min_size(Pos2::ZERO, size), *c);
                    } else {
                        self.fill(p, size, &f);
                    }
                }
            }
            if let Some(l) = s.line.as_ref().filter(|_| *line) {
                self.canvas.stroke_path(p, stroke(l), l.color);
            }
        }
    }

    /// A line with what is at its ends
    fn line(&mut self, path: &BezPath, l: &Line) {
        self.canvas.stroke_path(path, stroke(l), l.color);
        let segments: Vec<vello_cpu::kurbo::PathSeg> = path.segments().collect();
        let (Some(first), Some(last)) = (segments.first(), segments.last()) else { return };
        use vello_cpu::kurbo::ParamCurve;
        // (from a bit further inside, as curves end in the direction of their handles)
        let ends = [(&l.head, first.eval(0.0), first.eval(0.02)), (&l.tail, last.eval(1.0), last.eval(0.98))];
        for (kind, tip, inside) in ends {
            let Some(kind) = kind else { continue };
            let d = tip - inside;
            if d.hypot() == 0.0 {
                continue;
            }
            let k = f64::from(l.width) * if l.width < 1.5 { 6.0 } else { 3.5 } / 10.0;
            // drawn from left to right in a box of 10 by 10 with the tip at 9,5
            let round = kind == "oval" || kind == "diamond";
            let place = Affine::translate(tip.to_vec2()) * Affine::rotate(d.atan2()) * Affine::scale(k) * Affine::translate((if round { -5.0 } else { -9.0 }, -5.0));
            let mut p = BezPath::new();
            match kind.as_str() {
                "oval" => p = vello_cpu::kurbo::Circle::new((5.0, 5.0), 5.0).to_path(0.05),
                "diamond" => p.extend(poly(&[(0.0, 5.0), (5.0, 0.0), (10.0, 5.0), (5.0, 10.0)])),
                "stealth" => p.extend(poly(&[(0.0, 0.0), (10.0, 5.0), (0.0, 10.0), (3.0, 5.0)])),
                "arrow" => {
                    p.move_to((1.0, 1.0));
                    p.line_to((9.0, 5.0));
                    p.line_to((1.0, 9.0));
                    self.canvas.stroke_path(&(place * p), Stroke::new(f64::from(l.width)), l.color);
                    continue;
                }
                _ => p.extend(poly(&[(0.0, 0.0), (10.0, 5.0), (0.0, 10.0)])),
            }
            self.canvas.fill_path(&(place * p), l.color);
        }
    }

    /// Stands for something that cannot be shown
    fn instead(&mut self, area: Rect, label: &str) {
        self.canvas.fill(area, Ink::rgb(0xf2f4f6));
        let line = Stroke::new(0.75).with_dashes(0.0, [3.0, 3.0]);
        self.canvas.stroke_path(&crate::canvas::rect(area).to_path(0.1), line, Ink::rgb(0xb8c2cc));
        let look = Look::new(text::FALLBACK, 11.0, Ink::rgb(0x6b7682));
        let words = self.engine.lay(label, &[(label.len(), look)], &[], text::Lines { width: Some((area.width() - 8.0).max(10.0)), align: parley::Alignment::Center, ..Default::default() });
        words.draw(self.canvas, area.min + vec2(4.0, (area.height() - words.size().y) / 2.0));
    }

    fn text(&mut self, text: &Text, size: Vec2, path: &str, hint: Option<&str>) {
        let dress = self.dress();
        let editing = self.editing.filter(|e| e.path == path);
        let doc = editing.map_or(&text.doc, |e| e.doc);
        let frame = frame::lay_out(self.engine, self.cache, text, doc, size, &dress);
        if let Some(e) = editing {
            self.canvas.transformed(frame.to_box, |c| {
                for r in frame.areas(&e.from, &e.to) {
                    c.fill(r, Ink::rgb(0x0b6b8a).alpha(60));
                }
            });
        }
        paint(self.canvas, &frame);
        if let Some(e) = editing {
            self.canvas.transformed(frame.to_box, |c| {
                if let Some((a, b)) = &e.composing {
                    for r in frame.areas(a, b) {
                        c.fill(Rect::from_min_max(pos2(r.min.x, r.max.y - 1.2), r.max), Ink::rgb(0x0b6b8a));
                    }
                }
                if let Some((at, end)) = &e.caret {
                    if let Some(r) = frame.caret(at, *end) {
                        let wide = (1.5 / c.zoom()) as f32;
                        c.fill(Rect::from_min_size(r.min, vec2(wide, r.height())), Ink::BLACK);
                    }
                }
            });
        } else if let Some(hint) = hint.filter(|_| text.is_empty()) {
            // in place of the text, as large as it would be
            let Some(p) = doc.blocks.first().and_then(|b| b.para()) else { return };
            let look = dress.look(p, &crate::rich::doc::no_marks());
            let words = self.engine.line(hint, &Look::new(&look.font, look.size.min(28.0), Ink::rgb(0x9aa5b0)));
            let Some(c) = frame.caret(&Pos::new(vec![0], 0), false) else { return };
            let align = p.attr("align").or_else(|| p.attr("look").map(|l| &l["align"])).and_then(|a| a.as_str());
            let x = match align {
                Some("center") => c.min.x - words.size().x / 2.0,
                Some("right") => c.min.x - words.size().x,
                _ => c.min.x,
            };
            self.canvas.transformed(frame.to_box, |canvas| words.draw(canvas, pos2(x, c.center().y - words.size().y / 2.0)));
        }
    }

    fn table(&mut self, t: &Table, path: &str) {
        let dress = self.dress();
        let heights = frame::row_heights(self.engine, self.cache, t, &dress);
        let areas = frame::cells(t, &heights);
        let cell = |r: usize, c: usize| t.rows[r].cells[c].as_ref();
        for (r, c, area) in &areas {
            if let Some(f) = cell(*r, *c).and_then(|x| x.fill.as_ref()) {
                if let Fill::Solid(ink) = f {
                    self.canvas.fill(*area, *ink);
                } else {
                    self.within(Affine::translate((f64::from(area.min.x), f64::from(area.min.y))), |st| st.fill(&crate::canvas::rect(Rect::from_min_size(Pos2::ZERO, area.size())).to_path(0.1), area.size(), f));
                }
            }
        }
        for (r, c, area) in &areas {
            let Some(x) = cell(*r, *c) else { continue };
            let sides = [(area.left_top(), area.left_bottom()), (area.left_top(), area.right_top()), (area.right_top(), area.right_bottom()), (area.left_bottom(), area.right_bottom())];
            for ((a, b), line) in sides.into_iter().zip(&x.lines) {
                if let Some(l) = line {
                    // (a hair further, so that corners are closed)
                    let e = (b - a).normalized() * l.width / 2.0;
                    let mut p = BezPath::new();
                    p.move_to(crate::canvas::point(a - e));
                    p.line_to(crate::canvas::point(b + e));
                    self.canvas.stroke_path(&p, Stroke::new(f64::from(l.width)).with_caps(Cap::Butt), l.color);
                }
            }
            if self.guides && x.lines.iter().all(Option::is_none) {
                let dots = Stroke::new(0.75).with_dashes(0.0, [1.0, 2.0]);
                self.canvas.stroke_path(&crate::canvas::rect(*area).to_path(0.1), dots, Ink::rgb(0xa9b5bf));
            }
            let step = format!("c{r},{c}");
            let path = if path.is_empty() { step } else { format!("{path}/{step}") };
            self.within(Affine::translate((f64::from(area.min.x), f64::from(area.min.y))), |st| st.text(&x.text, area.size(), &path, None));
        }
    }
}

fn poly(points: &[(f64, f64)]) -> BezPath {
    let mut p = BezPath::new();
    for (i, at) in points.iter().enumerate() {
        if i == 0 { p.move_to(*at) } else { p.line_to(*at) }
    }
    p.close_path();
    p
}

fn stroke(l: &Line) -> Stroke {
    let w = f64::from(l.width);
    let s = Stroke::new(w).with_join(Join::Miter).with_caps(Cap::Butt);
    let dashes: &[f64] = match l.dash.as_str() {
        "dash" => &[4.0, 3.0],
        "sysDash" => &[3.0, 1.0],
        "lgDash" => &[8.0, 3.0],
        "dot" => &[1.0, 3.0],
        "sysDot" => &[1.0, 1.0],
        "dashDot" => &[4.0, 3.0, 1.0, 3.0],
        "lgDashDot" => &[8.0, 3.0, 1.0, 3.0],
        "lgDashDotDot" => &[8.0, 3.0, 1.0, 3.0, 1.0, 3.0],
        "sysDashDot" => &[3.0, 1.0, 1.0, 1.0],
        "sysDashDotDot" => &[3.0, 1.0, 1.0, 1.0, 1.0, 1.0],
        _ => return s,
    };
    s.with_dashes(0.0, dashes.iter().map(|d| d * w.max(0.75)))
}

fn paint(canvas: &mut Canvas, frame: &Frame) {
    canvas.transformed(frame.to_box, |c| {
        for (y, lines) in &frame.paras {
            lines.draw(c, pos2(0.0, frame.top + y), 0..lines.lines.len(), &mut |_, _, _, _| {});
        }
    });
}

/// A slide as a small picture
pub fn thumbnail(stage: &mut dyn FnMut(&mut Canvas), resources: &mut vello_cpu::Resources, size: Vec2, pixels: u16) -> Picture {
    let height = (f32::from(pixels) * size.y / size.x).round().max(1.0) as u16;
    let mut scene = vello_cpu::RenderContext::new(pixels, height);
    let mut canvas = Canvas::new(&mut scene, resources, f64::from(pixels) / f64::from(size.x));
    stage(&mut canvas);
    scene.flush();
    let mut map = vello_cpu::Pixmap::new(pixels, height);
    scene.render(&mut map, resources);
    Picture::from_pixmap(map)
}
