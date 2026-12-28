//! Painting pages. Everything is in points, with zero at a corner of the paper.

use super::boxes::*;
use super::look::*;
use super::pages::*;
use crate::canvas::{Canvas, Ink, Pictures, point};
use crate::i18n::t;
use crate::rich::doc::*;
use crate::rich::numbers::number;
use crate::text::{FALLBACK, Look, TextEngine};
use egui::{Pos2, Rect, Vec2, pos2, vec2};
use offsed::docx::WordDoc;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;
use vello_cpu::kurbo::{BezPath, Stroke};

/// What is selected
#[derive(Clone, Debug, Default)]
pub struct Selected {
    pub text: Option<(Pos, Pos)>,
    /// Cells of the table at this place
    pub cells: Option<(Path, Vec<(usize, usize)>)>,
    /// What an input method is not sure of yet
    pub composing: Option<(Pos, Pos)>,
}

/// Words that were found, and the one that is current
#[derive(Clone, Debug, Default)]
pub struct Hits {
    pub list: Vec<(Path, usize, usize)>,
    pub current: Option<usize>,
}

pub struct Sheet<'a, 'c> {
    pub canvas: &'a mut Canvas<'c>,
    pub engine: &'a mut TextEngine,
    pub boxes: &'a mut Boxes,
    pub pictures: &'a mut Pictures,
    pub file: &'a WordDoc,
    pub styles: &'a Styles,
    pub parts: &'a HashMap<String, Doc>,
    pub texts: &'a Notes,
    pub layout: &'a Layout,
    pub edition: u64,
    /// With the marks that are only for the screen
    pub screen: bool,
    pub selected: &'a Selected,
    pub hits: &'a Hits,
    /// The header or footer somebody is typing in: on which page, and which one
    pub side: Option<(usize, &'static str)>,
}

const SELECT: Ink = Ink::rgb(0x0b6b8a);
const EPS: f32 = 0.02;

/// What is in a header or footer of a page, and where it begins on the paper
#[allow(clippy::too_many_arguments)]
pub fn side_box(engine: &mut TextEngine, boxes: &mut Boxes, styles: &Styles, edition: u64, layout: &Layout, page: usize, kind: &str, doc: &Doc) -> (Pos2, Stack) {
    let p = &layout.pages[page];
    let paper = &layout.papers[p.section];
    let (n, all) = (number(p.number.max(0) as u32, &paper.numbers), layout.pages.len().to_string());
    let numbers = numbered(doc, styles);
    let mut set = Setter { engine, boxes, styles, numbers: &numbers, notes: &layout.notes, page: Some((&n, &all)), note: None, grid: 0.0, edition };
    let stack = set.stack(&doc.blocks, &mut 0, p.wide, None, false);
    let y = if kind == "header" { paper.header } else { p.tall - paper.footer - stack.height };
    (pos2(p.left, y), stack)
}

/// A line as a table draws it
fn draw_edge(canvas: &mut Canvas, a: Pos2, b: Pos2, e: &Edge) {
    let across = a.y == b.y;
    let bar = |canvas: &mut Canvas, off: f32, w: f32| {
        let r = if across { Rect::from_min_max(pos2(a.x, a.y + off - w / 2.0), pos2(b.x, a.y + off + w / 2.0)) } else { Rect::from_min_max(pos2(a.x + off - w / 2.0, a.y), pos2(a.x + off + w / 2.0, b.y)) };
        canvas.fill(r, e.color);
    };
    match e.drawn {
        Drawn::Solid => bar(canvas, 0.0, e.width),
        Drawn::Double => {
            let w = e.width / 3.0;
            bar(canvas, -w, w);
            bar(canvas, w, w);
        }
        Drawn::Dotted | Drawn::Dashed => {
            let w = f64::from(e.width.max(0.5));
            let dashes = if e.drawn == Drawn::Dotted { [w, w * 1.5] } else { [w * 4.0, w * 3.0] };
            dashed(canvas, a, b, w, dashes, e.color);
        }
    }
}
fn dashed(canvas: &mut Canvas, a: Pos2, b: Pos2, width: f64, dashes: [f64; 2], color: Ink) {
    let mut p = BezPath::new();
    p.move_to(point(a));
    p.line_to(point(b));
    canvas.stroke_path(&p, Stroke::new(width).with_dashes(0.0, dashes), color);
}

impl<'c> Sheet<'_, 'c> {
    /// A page, on the paper and with its white
    pub fn page(&mut self, i: usize) {
        let p = &self.layout.pages[i];
        self.canvas.fill(Rect::from_min_size(Pos2::ZERO, vec2(p.w, p.tall)), Ink::WHITE);
        let layout = self.layout;
        let sides = |s: &mut Self| {
            for kind in ["header", "footer"] {
                if s.side != Some((i, kind)) {
                    s.side(i, kind);
                }
            }
        };
        // the text and what is around it step back in turn
        if self.screen {
            let how = 0.55;
            if (p.header.is_some() || p.footer.is_some()) && self.has_sides(p) {
                self.faded(how, sides);
            }
        } else {
            sides(self);
        }
        let text = |s: &mut Self| {
            s.text(&layout.pages[i], layout);
            s.notes(&layout.pages[i]);
        };
        if self.side.is_some() { self.faded(0.4, text) } else { text(self) }
        if let Some((_, kind)) = self.side.filter(|s| s.0 == i) {
            self.side(i, kind);
        }
    }
    fn has_sides(&self, p: &Page) -> bool {
        let some = |n: &Option<String>| n.as_ref().and_then(|n| self.parts.get(n)).is_some_and(|d| d.blocks.len() > 1 || d.para(&[0]).is_none_or(|p| !p.content.is_empty()));
        some(&p.header) || some(&p.footer)
    }
    fn faded(&mut self, how: f32, draw: impl FnOnce(&mut Self)) {
        self.canvas.scene.push_opacity_layer(how);
        draw(self);
        self.canvas.scene.pop_layer();
    }

    fn stack(&mut self, doc: &Doc, width: f32, page: Option<(&str, &str)>, note: Option<&str>) -> Stack {
        let numbers = numbered(doc, self.styles);
        let mut set = Setter { engine: self.engine, boxes: self.boxes, styles: self.styles, numbers: &numbers, notes: &self.layout.notes, page, note, grid: 0.0, edition: self.edition };
        set.stack(&doc.blocks, &mut 0, width, None, false)
    }

    fn side(&mut self, i: usize, kind: &'static str) {
        let p = &self.layout.pages[i];
        let parts = self.parts;
        let Some(doc) = p.side(kind).and_then(|n| parts.get(n)) else { return };
        let (at, stack) = side_box(self.engine, self.boxes, self.styles, self.edition, self.layout, i, kind, doc);
        // (what is selected is in the one that is being typed in)
        let here = self.side == Some((i, kind));
        self.draw_stack(&stack, at, &mut Vec::new(), f32::NEG_INFINITY..f32::INFINITY, here);
    }

    fn text(&mut self, p: &Page, layout: &Layout) {
        let here = self.side.is_none();
        if let Some((item, rows)) = p.heads {
            if let BlockBox::Table(t) = &layout.items[item].block {
                let area = Rect::from_min_max(pos2(0.0, p.top - 1.0), pos2(p.w, p.top + p.head));
                self.canvas.scene.push_opacity_layer(if self.screen { 0.55 } else { 1.0 });
                self.clipped(area, |s| s.table(t, pos2(p.left, p.top), &mut layout.items[item].path.clone(), 0.0..p.head, rows, false));
                self.canvas.scene.pop_layer();
            }
        }
        for it in &layout.items[layout.on_page(p)] {
            let at = pos2(p.left, p.top + it.top - p.from);
            // the part of it that is on this page
            let seen = p.from + p.head - it.top..p.to - it.top;
            let whole = seen.start <= EPS && seen.end >= it.block.height() - EPS;
            let seen = if whole { f32::NEG_INFINITY..f32::INFINITY } else { seen };
            self.block(&it.block, at, &mut it.path.clone(), seen, here);
        }
    }

    fn notes(&mut self, p: &Page) {
        if let Some(first) = p.foot.first() {
            let y = p.top + first.y - RULE + 3.0;
            self.canvas.fill(Rect::from_min_size(pos2(p.left, y), vec2(p.wide * 0.33, 0.5)), Ink::BLACK);
        }
        for n in p.foot.iter().chain(&p.end) {
            let texts = self.texts;
            let Some(doc) = texts.text(&n.key) else { continue };
            let own = self.layout.notes.get(&n.key).cloned().unwrap_or_default();
            let stack = self.stack(doc, p.wide, None, Some(&own));
            self.draw_stack(&stack, pos2(p.left, p.top + n.y), &mut Vec::new(), f32::NEG_INFINITY..f32::INFINITY, false);
        }
    }

    fn clipped(&mut self, area: Rect, draw: impl FnOnce(&mut Self)) {
        let p = self.canvas.pixel_box(area);
        self.canvas.scene.reset_transform();
        self.canvas.scene.push_clip_rect(&p);
        draw(self);
        self.canvas.scene.pop_clip();
    }

    pub fn draw_stack(&mut self, s: &Stack, at: Pos2, path: &mut Path, seen: Range<f32>, here: bool) {
        for (i, (y, b)) in s.parts.iter().enumerate() {
            if y + b.height() < seen.start - EPS || *y > seen.end + EPS {
                continue;
            }
            path.push(i);
            self.block(b, at + vec2(0.0, *y), path, seen.start - y..seen.end - y, here);
            path.pop();
        }
    }

    /// `seen` is the part of it to draw, from its top; `here`: it can have a selection in it
    fn block(&mut self, b: &BlockBox, at: Pos2, path: &mut Path, seen: Range<f32>, here: bool) {
        match b {
            BlockBox::Para(p) => self.para(p, at, path, seen, here),
            BlockBox::Table(t) => {
                if seen.start == f32::NEG_INFINITY {
                    self.table(t, at, path, seen, t.rows.len(), here);
                } else {
                    let wide = t.columns.last().copied().unwrap_or(0.0) + 400.0;
                    let area = Rect::from_min_max(at + vec2(-400.0, seen.start - 1.0), at + vec2(wide, seen.end + 1.0));
                    self.clipped(area, |s| s.table(t, at, path, seen, t.rows.len(), here));
                }
            }
            BlockBox::Stack(s) => self.draw_stack(s, at, path, seen, here),
            BlockBox::Label(l) => {
                let area = Rect::from_min_size(at, vec2(l.width, l.height)).expand2(vec2(3.0, 1.0));
                if self.screen {
                    self.canvas.fill(area, Ink::rgb(0xf4f6f8));
                    self.canvas.stroke_path(&vello_cpu::kurbo::Shape::to_path(&crate::canvas::rect(area), 0.1), Stroke::new(0.75).with_dashes(0.0, [3.0, 3.0]), Ink::rgb(0xc9d3db));
                }
                l.lines.draw(self.canvas, at, 0..l.lines.lines.len(), &mut |_, _, _, _| {});
            }
            BlockBox::Nothing => {}
        }
    }

    fn para(&mut self, p: &Rc<ParaBox>, at: Pos2, path: &Path, seen: Range<f32>, here: bool) {
        self.frame(p, at, &seen);
        // the lines whose middle is seen
        let n = p.lines.lines.len();
        let inside = |i: &usize| {
            let (a, b) = p.line(*i);
            let m = (a + b) / 2.0;
            m > seen.start && m < seen.end
        };
        let Some(first) = (0..n).find(inside) else { return };
        let last = (0..n).rev().find(inside).unwrap_or(first);
        let from = at + vec2(0.0, p.text_y);
        if here {
            let mark = |s: &mut Self, a: usize, b: usize, color: Ink| {
                for (i, r) in p.lines.areas(a..b) {
                    if (first..=last).contains(&i) {
                        s.canvas.fill(r.translate(from.to_vec2()), color);
                    }
                }
            };
            if self.side.is_none() {
                let hits = self.hits;
                let k = hits.list.partition_point(|h| h.0 < *path);
                for (i, h) in hits.list.iter().enumerate().skip(k).take_while(|(_, h)| h.0 == *path) {
                    mark(self, h.1, h.2, Ink::rgb(if hits.current == Some(i) { 0xffb340 } else { 0xffe58a }));
                }
            }
            if let Some((a, b)) = self.selected.text.clone().filter(|(a, b)| *path >= a.path && *path <= b.path && a != b) {
                let whole = p.lines.ends_of(n - 1).1;
                let start = if a.path == *path { a.at } else { 0 };
                let end = if b.path == *path { b.at } else { whole };
                mark(self, start, end, SELECT.alpha(64));
                if b.path != *path {
                    // the end of the paragraph is selected, too
                    let (x, l) = (p.lines.caret(whole, true).min.x, &p.lines.lines[n - 1]);
                    if (first..=last).contains(&(n - 1)) {
                        self.canvas.fill(Rect::from_min_size(from + vec2(x, l.top), vec2(4.0, l.height)), SELECT.alpha(64));
                    }
                }
            }
        }
        let Sheet { canvas, pictures, file, screen, .. } = self;
        let file = *file;
        let screen = *screen;
        p.lines.draw(canvas, from, first..last + 1, &mut |canvas, area, key, name| match pictures.get(key, &|k| Some(file.media(k)?.0)) {
            Some(picture) => canvas.image(area, picture),
            None => missing(canvas, area, name, screen),
        });
        if here {
            if let Some((a, b)) = self.selected.composing.clone().filter(|(a, _)| a.path == *path) {
                for (_, r) in p.lines.areas(a.at..b.at) {
                    let r = r.translate(from.to_vec2());
                    self.canvas.fill(Rect::from_min_max(pos2(r.min.x, r.max.y - 1.2), r.max), SELECT);
                }
            }
        }
        if self.screen {
            for b in p.lines.breaks.iter().filter(|b| (first..=last).contains(&(**b - 1))) {
                self.page_break(p, from, *b - 1);
            }
        }
    }

    /// A page break somebody put in: a line with words, for the screen only
    fn page_break(&mut self, p: &ParaBox, from: Pos2, line: usize) {
        let l = &p.lines.lines[line];
        let (_, end) = p.lines.ends_of(line);
        let x = p.lines.caret(end, true).min.x + 4.0;
        let y = l.top + l.baseline - 3.0;
        let label = t().page_break;
        let look = Look::new(FALLBACK, 8.0, Ink::rgb(0x8a949e));
        let words = self.engine.line(label, &look);
        let size = words.size();
        let right = p.width.max(x + size.x + 24.0);
        let middle = (x + right) / 2.0;
        let gray = Ink::rgb(0x9aa8b4);
        for (a, b) in [(x, middle - size.x / 2.0 - 5.0), (middle + size.x / 2.0 + 5.0, right)] {
            if b > a {
                dashed(self.canvas, from + vec2(a, y), from + vec2(b, y), 0.75, [3.0, 3.0], gray);
            }
        }
        words.draw(self.canvas, from + vec2(middle - size.x / 2.0, y - size.y / 2.0));
    }

    /// The lines around a paragraph and what is behind it
    fn frame(&mut self, p: &ParaBox, at: Pos2, seen: &Range<f32>) {
        let f = &p.look.frame;
        if f.fill.is_none() && f.lines.iter().all(|l| l.is_none_or(|l| l.is_none())) {
            return;
        }
        let set = &p.look.set;
        let pad = |i: usize| f.pad[i].unwrap_or(0.0);
        let left = at.x + set.left + set.first.min(0.0) - pad(3);
        let right = at.x + p.width - set.right + pad(1);
        let (top, bottom) = (at.y + seen.start.max(0.0), at.y + seen.end.min(p.height));
        if let Some(c) = f.fill {
            self.canvas.fill(Rect::from_min_max(pos2(left, top), pos2(right, bottom)), c);
        }
        let begins = seen.start <= EPS && !p.joined.0;
        let ends = seen.end >= p.height - EPS && !p.joined.1;
        if let Some(e) = f.line(0).filter(|_| begins) {
            draw_edge(self.canvas, pos2(left, top + e.width / 2.0), pos2(right, top + e.width / 2.0), &e);
        }
        if let Some(e) = f.line(2).filter(|_| ends) {
            draw_edge(self.canvas, pos2(left, bottom - e.width / 2.0), pos2(right, bottom - e.width / 2.0), &e);
        }
        if let Some(e) = f.line(3) {
            draw_edge(self.canvas, pos2(left - e.width / 2.0, top), pos2(left - e.width / 2.0, bottom), &e);
        }
        if let Some(e) = f.line(1) {
            draw_edge(self.canvas, pos2(right + e.width / 2.0, top), pos2(right + e.width / 2.0, bottom), &e);
        }
    }

    fn table(&mut self, t: &TableBox, at: Pos2, path: &mut Path, seen: Range<f32>, rows: usize, here: bool) {
        let to = at.to_vec2();
        let visible = |a: f32, b: f32| b > seen.start - EPS && a < seen.end + EPS;
        let chosen = self.selected.cells.clone().filter(|(p, _)| here && p == path).map(|c| c.1).unwrap_or_default();
        let cells = || t.cells.iter().filter(|c| c.row < rows && visible(c.area.min.y, c.area.max.y));
        let cut = |r: Rect| Rect::from_min_max(pos2(r.min.x, r.min.y.max(seen.start)), pos2(r.max.x, r.max.y.min(seen.end)));
        for c in cells() {
            if let Some(f) = c.fill {
                self.canvas.fill(cut(c.area).translate(to), f);
            }
            if chosen.contains(&(c.row, c.cell)) {
                self.canvas.fill(cut(c.area).translate(to), SELECT.alpha(48));
            }
        }
        for c in cells() {
            path.extend([c.row, c.cell]);
            let inside = seen.start - c.text.y..seen.end - c.text.y;
            let whole = seen.start == f32::NEG_INFINITY;
            let inside = if whole { seen.clone() } else { inside };
            if c.cut {
                self.clipped(c.area.translate(to), |s| s.draw_stack(&c.stack, at + c.text.to_vec2(), path, inside, here));
            } else {
                self.draw_stack(&c.stack, at + c.text.to_vec2(), path, inside, here);
            }
            path.truncate(path.len() - 2);
        }
        if self.screen && !t.lined {
            for c in cells().filter(|c| !c.gap) {
                let r = cut(c.area).translate(to);
                let gray = Ink::rgb(0xd3dce3);
                for (a, b) in [(r.left_top(), r.right_top()), (r.left_bottom(), r.right_bottom()), (r.left_top(), r.left_bottom()), (r.right_top(), r.right_bottom())] {
                    dashed(self.canvas, a, b, 0.75, [3.0, 3.0], gray);
                }
            }
        }
        let end = t.rows.get(rows.wrapping_sub(1)).map_or(0.0, |r| r.y + r.height);
        for (a, b, e) in &t.edges {
            if a.y == b.y {
                if a.y >= seen.start - 0.5 && a.y <= seen.end + 0.5 && a.y <= end + EPS {
                    draw_edge(self.canvas, *a + to, *b + to, e);
                }
            } else {
                let (y0, y1) = (a.y.max(seen.start), b.y.min(seen.end).min(end));
                if y1 > y0 {
                    draw_edge(self.canvas, pos2(a.x, y0) + to, pos2(b.x, y1) + to, e);
                }
            }
        }
        // where a row goes on on another page there is a line, too
        for y in [seen.start, seen.end] {
            if !y.is_finite() || t.rows.iter().any(|r| (r.y - y).abs() < 0.5 || (r.y + r.height - y).abs() < 0.5) {
                continue;
            }
            for c in cells().filter(|c| c.area.min.y < y && c.area.max.y > y && !c.gap) {
                let edge = t.edges.iter().find(|(a, b, _)| a.y == b.y && a.x <= c.area.min.x + EPS && b.x >= c.area.max.x - EPS && ((a.y - c.area.max.y).abs() < EPS || (a.y - c.area.min.y).abs() < EPS));
                if let Some((_, _, e)) = edge {
                    draw_edge(self.canvas, pos2(c.area.min.x, y) + to, pos2(c.area.max.x, y) + to, e);
                }
            }
        }
    }
}

/// Stands for a picture that cannot be shown
fn missing(canvas: &mut Canvas, area: Rect, _name: &str, _screen: bool) {
    canvas.fill(area, Ink::rgb(0xf0f2f4));
    let path = vello_cpu::kurbo::Shape::to_path(&crate::canvas::rect(area), 0.1);
    canvas.stroke_path(&path, Stroke::new(0.75).with_dashes(0.0, [3.0, 3.0]), Ink::rgb(0xc9d3db));
    // a mountain and a sun
    let s = area.width().min(area.height()).min(40.0);
    let o = area.center() - Vec2::splat(s / 2.0);
    let mut p = BezPath::new();
    for (i, (x, y)) in [(0.1, 0.8), (0.38, 0.42), (0.55, 0.62), (0.68, 0.5), (0.9, 0.8)].iter().enumerate() {
        let at = point(o + vec2(x * s, y * s));
        if i == 0 { p.move_to(at) } else { p.line_to(at) }
    }
    p.close_path();
    canvas.fill_path(&p, Ink::rgb(0xb8c2cc));
    let sun = vello_cpu::kurbo::Circle::new(point(o + vec2(0.68 * s, 0.28 * s)), f64::from(s) * 0.08);
    canvas.fill_path(&vello_cpu::kurbo::Shape::to_path(&sun, 0.1), Ink::rgb(0xb8c2cc));
}
