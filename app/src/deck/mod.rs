//! PowerPoint files: the slides on the left, the open one next to them, with shapes to
//! move and text to change, and a slide show.

mod bars;
pub use bars::first_font;
mod copied;
mod draw;
mod frame;
mod model;
mod shapes;

use crate::app::{Built, Cx, Document, Tools};
use crate::canvas::{Canvas, Ink, Picture, Pictures};
use crate::host::{Clip, Kind};
use crate::i18n::{fill, t};
use crate::rich::cache::LineCache;
use crate::rich::doc::{Doc, Pos, no_marks};
use crate::rich::edit::{Editor, word_at};
use crate::rich::format::{self, Command};
use crate::rich::keys::{Act, Places, typing};
use crate::rich::{clip, find};
use crate::text::TextEngine;
use crate::tools::{Find, FindBar};
use draw::{Editing, Stage};
use egui::{CursorIcon, Key, Modifiers, PointerButton, Pos2, Rect, Sense, Ui, Vec2, pos2, vec2};
use frame::{SlideDress, Spot, Spotted};
use model::{Common, EMU, Shape, Slide, What};
use offsed::pptx::PptDoc;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;
use vello_cpu::kurbo::{Affine, Point};

/// How the slides were, to go back to
#[derive(Clone)]
struct Snap {
    slides: Vec<Rc<Slide>>,
    cur: usize,
}

/// The text somebody is changing
struct Edited {
    shape: usize,
    path: String,
    ed: Editor,
    start: Doc,
    before: Snap,
}

#[derive(Clone, Copy, PartialEq)]
enum Grip {
    Move,
    /// Which sides go along: -1 the left or the top, 1 the right or the bottom
    Size(f64, f64),
    /// Selecting text
    Text,
}

struct Drag {
    grip: Grip,
    from: Pos2,
    shape: Shape,
    before: Snap,
    moved: bool,
    /// It was selected before: a click changes its text
    again: Option<String>,
}

enum Todo {
    Paste { plain: bool },
    PickPicture,
}

pub struct Deck {
    file: PptDoc,
    common: Common,
    slides: Vec<Rc<Slide>>,
    cur: usize,
    sel: Option<usize>,
    /// The list was clicked last: keys are for the slide in it
    in_list: bool,
    editing: Option<Edited>,
    drag: Option<Drag>,
    past: Vec<Snap>,
    future: Vec<Snap>,
    version: u64,
    changed: bool,
    pictures: Pictures,
    cache: LineCache,
    thumbs: HashMap<*const Slide, (Rc<Slide>, u16, Picture)>,
    /// Scrolls the list to the slide that is open
    reveal: bool,
    /// The slide show, and since when
    show: Option<(usize, Instant)>,
    color: Ink,
    find: Option<FindBar>,
    todo: Option<Todo>,
    to_clipboard: Option<Clip>,
    /// Since when the cursor blinks
    blink: Instant,
    number: u64,
    /// The scale the slide had, from its points to those of the window
    scale: f32,
    /// A box to make as high as its text
    grow: Option<usize>,
    /// How many slides are printed on each page
    on_page: usize,
}

fn new_number() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1 << 32);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl Deck {
    pub fn open(bytes: Vec<u8>) -> anyhow::Result<Deck> {
        Self::from_file(PptDoc::open(bytes)?)
    }
    pub fn blank() -> anyhow::Result<Deck> {
        Self::from_file(PptDoc::blank()?)
    }
    fn from_file(file: PptDoc) -> anyhow::Result<Deck> {
        let (common, slides) = model::parse(&file.model()?);
        Ok(Deck {
            file,
            common,
            slides,
            cur: 0,
            sel: None,
            in_list: false,
            editing: None,
            drag: None,
            past: Vec::new(),
            future: Vec::new(),
            version: 0,
            changed: false,
            pictures: Pictures::default(),
            cache: LineCache::default(),
            thumbs: HashMap::new(),
            reveal: true,
            show: None,
            color: Ink::rgb(0xc00000),
            find: None,
            todo: None,
            to_clipboard: None,
            blink: Instant::now(),
            number: new_number(),
            scale: 1.0,
            grow: None,
            on_page: 1,
        })
    }

    fn dress(&self) -> SlideDress {
        SlideDress { link: self.common.link }
    }
    fn slide(&self) -> Option<&Rc<Slide>> {
        self.slides.get(self.cur)
    }
    fn shape(&self, i: usize) -> Option<&Rc<Shape>> {
        self.slide()?.shapes.get(i)
    }
    fn shape_mut(&mut self, i: usize) -> Option<&mut Shape> {
        let slide = Rc::make_mut(self.slides.get_mut(self.cur)?);
        slide.shapes.get_mut(i).map(Rc::make_mut)
    }

    // ------------------------------------------------------------ changes and undoing

    fn snap(&self) -> Snap {
        Snap { slides: self.slides.clone(), cur: self.cur }
    }
    /// Has to be called with how it was after every change.
    fn remember(&mut self, before: Snap) {
        self.past.push(before);
        if self.past.len() > 200 {
            self.past.remove(0);
        }
        self.future.clear();
        self.touched();
    }
    fn touched(&mut self) {
        self.version += 1;
        self.changed = true;
    }
    fn restore(&mut self, snap: Snap) -> Snap {
        let now = self.snap();
        self.slides = snap.slides;
        self.cur = snap.cur.min(self.slides.len().saturating_sub(1));
        self.sel = None;
        self.reveal = true;
        self.touched();
        now
    }
    fn can_undo(&self) -> bool {
        !self.past.is_empty() || self.editing.as_ref().is_some_and(|e| e.ed.can_undo())
    }
    fn can_redo(&self) -> bool {
        !self.future.is_empty() || self.editing.as_ref().is_some_and(|e| e.ed.can_redo())
    }
    /// While a text is being changed, this is for what was typed there.
    fn undo(&mut self) {
        if let Some(e) = self.editing.as_mut().filter(|e| e.ed.can_undo()) {
            e.ed.undo();
            self.version += 1;
            return;
        }
        self.stop_editing();
        if let Some(snap) = self.past.pop() {
            let now = self.restore(snap);
            self.future.push(now);
        }
    }
    fn redo(&mut self) {
        if let Some(e) = self.editing.as_mut().filter(|e| e.ed.can_redo()) {
            e.ed.redo();
            self.version += 1;
            return;
        }
        self.stop_editing();
        if let Some(snap) = self.future.pop() {
            let now = self.restore(snap);
            self.past.push(now);
        }
    }

    // ------------------------------------------------------------ text

    fn start_editing(&mut self, i: usize, path: &str) -> bool {
        self.stop_editing();
        let Some(text) = self.shape(i).and_then(|s| s.text_at(path)) else { return false };
        let doc = text.doc.clone();
        let mut ed = Editor::new(doc.clone());
        ed.go(doc.end(), false);
        self.sel = Some(i);
        self.editing = Some(Edited { shape: i, path: path.into(), ed, start: doc, before: self.snap() });
        self.blink = Instant::now();
        true
    }

    /// Takes over what was typed so far; one can go on typing.
    fn keep_typed(&mut self) {
        let Some(e) = &mut self.editing else { return };
        if e.ed.composing > 0 {
            e.ed.compose("", true);
        }
        if e.ed.doc.is_same(&e.start) {
            return;
        }
        let (doc, i, path) = (e.ed.doc.clone(), e.shape, e.path.clone());
        let before = std::mem::replace(&mut e.before, Snap { slides: Vec::new(), cur: 0 });
        e.start = doc.clone();
        if let Some(text) = self.shape_mut(i).and_then(|s| s.text_mut(&path)) {
            text.doc = doc;
            text.changed = true;
        }
        let now = self.snap();
        if let Some(e) = &mut self.editing {
            e.before = now;
        }
        self.remember(before);
    }

    fn stop_editing(&mut self) {
        let changed = self.editing.as_ref().is_some_and(|e| !e.ed.doc.is_same(&e.start));
        self.keep_typed();
        let Some(e) = self.editing.take() else { return };
        // a box that is as high as its text
        let grows = |s: &Shape| e.path.is_empty() && s.text.as_ref().is_some_and(|t| t.grows && t.direction == model::Direction::Across);
        if changed && self.shape(e.shape).is_some_and(|s| grows(s)) {
            self.grow = Some(e.shape);
        }
    }

    fn format(&mut self, command: &Command) -> bool {
        let dress = self.dress();
        if let Some(e) = &mut self.editing {
            format::apply(&mut e.ed, command, &dress);
            self.version += 1;
            return true;
        }
        // all the text of the shape
        let Some(i) = self.sel else { return false };
        let paths = self.shape(i).map(|s| s.texts()).unwrap_or_default();
        if paths.is_empty() {
            return false;
        }
        let before = self.snap();
        let mut any = false;
        for path in paths {
            let Some(text) = self.shape_mut(i).and_then(|s| s.text_mut(&path)) else { continue };
            let mut ed = Editor::new(text.doc.clone());
            ed.select(ed.doc.start(), ed.doc.end());
            format::apply(&mut ed, command, &dress);
            if !ed.doc.is_same(&text.doc) {
                text.doc = ed.doc;
                text.changed = true;
                any = true;
            }
        }
        if any {
            self.remember(before);
        }
        true
    }
    /// How the text looks that a format would be for
    fn now(&self) -> Option<format::Now> {
        let dress = self.dress();
        if let Some(e) = &self.editing {
            return format::now(&e.ed, &dress);
        }
        let s = self.shape(self.sel?)?;
        let first = s.texts().into_iter().next()?;
        let mut ed = Editor::new(s.text_at(&first)?.doc.clone());
        ed.select(ed.doc.start(), ed.doc.end());
        format::now(&ed, &dress)
    }

    // ------------------------------------------------------------ slides

    fn go(&mut self, i: usize) {
        self.stop_editing();
        self.cur = i.min(self.slides.len().saturating_sub(1));
        self.sel = None;
        self.reveal = true;
    }
    fn new_slide(&mut self, layout: &str, cx: &mut Cx) {
        self.stop_editing();
        let slide = match self.file.new_slide(layout) {
            Ok(v) => Slide::parse(&v),
            Err(e) => return cx.notes.warn(e.to_string()),
        };
        let before = self.snap();
        let at = if self.slides.is_empty() { 0 } else { self.cur + 1 };
        self.slides.insert(at, Rc::new(slide));
        self.go(at);
        self.remember(before);
    }
    fn duplicate(&mut self) {
        self.stop_editing();
        let Some(slide) = self.slide().cloned() else { return };
        let Ok(key) = self.file.duplicate_slide(&slide.key) else { return };
        let before = self.snap();
        self.slides.insert(self.cur + 1, Rc::new(Slide { key, ..(*slide).clone() }));
        self.go(self.cur + 1);
        self.remember(before);
    }
    fn remove_slide(&mut self, cx: &mut Cx) {
        if !self.slides.is_empty() {
            self.cut_slide();
            cx.notes.say(t().slide_deleted);
        }
    }
    fn cut_slide(&mut self) {
        self.stop_editing();
        let before = self.snap();
        if self.cur < self.slides.len() {
            self.slides.remove(self.cur);
            self.go(self.cur);
            self.remember(before);
        }
    }
    fn move_slide(&mut self, from: usize, to: usize) {
        self.stop_editing();
        if from == to || from >= self.slides.len() || to >= self.slides.len() {
            return;
        }
        let before = self.snap();
        let slide = self.slides.remove(from);
        self.slides.insert(to, slide);
        self.go(to);
        self.remember(before);
    }
    fn hide_slide(&mut self) {
        let before = self.snap();
        let Some(slide) = self.slides.get_mut(self.cur) else { return };
        let hidden = slide.hidden;
        Rc::make_mut(slide).hidden = !hidden;
        self.remember(before);
    }

    fn add_shape(&mut self, shape: Shape) {
        self.stop_editing();
        let before = self.snap();
        let Some(slide) = self.slides.get_mut(self.cur) else { return };
        let slide = Rc::make_mut(slide);
        slide.shapes.push(Rc::new(shape));
        self.sel = Some(slide.shapes.len() - 1);
        self.remember(before);
    }
    fn add_text_box(&mut self) {
        let (cw, ch) = (self.common.width, self.common.height);
        let w = (cw * 0.4).round();
        let look = serde_json::json!({"size": 18.0, "color": "000000", "line": 1.0, "latin": self.common.fonts.iter().find(|f| f.is_ascii()), "ea": self.common.fonts.iter().find(|f| !f.is_ascii())});
        let doc = Doc::from_json(&serde_json::json!({"type": "doc", "content": [{"type": "paragraph", "attrs": {"look": look, "lvl": 0}}]}));
        let mut s = Shape::empty(What::Shape);
        s.is_new = true;
        (s.x, s.y, s.w, s.h) = (((cw - w) / 2.0).round(), (ch * 0.4).round(), w, 369332.0);
        s.text = Some(model::Text { anchor: model::Anchor::Top, inset: [7.2, 3.6, 7.2, 3.6], wrap: true, direction: model::Direction::Across, grows: true, doc, changed: true });
        self.add_shape(s);
        if let Some(i) = self.sel {
            self.start_editing(i, "");
        }
    }
    /// Puts in a picture file. Tells whether it is one.
    pub fn add_picture(&mut self, bytes: Vec<u8>) -> bool {
        let ending = match image::guess_format(&bytes) {
            Ok(image::ImageFormat::Png) => "png",
            Ok(image::ImageFormat::Jpeg) => "jpg",
            Ok(image::ImageFormat::Gif) => "gif",
            Ok(image::ImageFormat::Bmp) => "bmp",
            _ => return false,
        };
        let bytes = crate::canvas::upright(&bytes).into_owned();
        let Some(picture) = Picture::decode(&bytes) else { return false };
        if self.slides.is_empty() {
            return true;
        }
        let key = self.file.add_image(bytes, ending);
        // as large as at 96 dots to an inch, but not larger than most of the slide
        let (w, h) = (f64::from(picture.width) * 9525.0, f64::from(picture.height) * 9525.0);
        let k = (self.common.width * 0.6 / w).min(self.common.height * 0.6 / h).min(1.0);
        let mut s = Shape::empty(What::Picture { key: Some(key), crop: [0.0; 4] });
        s.is_new = true;
        (s.w, s.h) = ((w * k).round(), (h * k).round());
        (s.x, s.y) = (((self.common.width - s.w) / 2.0).round(), ((self.common.height - s.h) / 2.0).round());
        self.add_shape(s);
        true
    }
    fn delete_shape(&mut self) {
        let (Some(i), true) = (self.sel, self.editing.is_none()) else { return };
        let before = self.snap();
        if let Some(slide) = self.slides.get_mut(self.cur) {
            if i < slide.shapes.len() {
                Rc::make_mut(slide).shapes.remove(i);
                self.remember(before);
            }
        }
        self.sel = None;
    }

    // ------------------------------------------------------------ clipboard

    fn copy(&mut self, cut: bool) {
        let dress = self.dress();
        let number = self.number;
        if let Some(e) = &mut self.editing {
            if !e.ed.is_collapsed() {
                self.to_clipboard = Some(clip::copy(e.ed.fragment(), number, &dress, &|_| None, None));
                if cut {
                    e.ed.delete_selection();
                    self.version += 1;
                }
            }
        } else if self.sel.is_some() || self.in_list {
            self.copy_shapes(cut);
        }
    }
    fn paste(&mut self, clip: &Clip, plain: bool) {
        if let Some(image) = clip.image.clone().filter(|_| clip.text.trim().is_empty()) {
            self.add_picture(image);
            return;
        }
        if self.editing.is_none() {
            if clip.text.trim().is_empty() || self.slides.is_empty() {
                return;
            }
            self.add_text_box();
        }
        let (piece, from) = clip::paste(clip, self.number, plain);
        let Some(e) = &mut self.editing else { return };
        // paragraphs from elsewhere take the look of the one they are pasted into
        let like = e.ed.focus_para().map(|p| p.attrs.clone()).unwrap_or_default();
        e.ed.paste(bars::for_slide(piece, &like, matches!(from, clip::From::Own(_) | clip::From::Other)));
        self.version += 1;
    }

    // ------------------------------------------------------------ the slide that is open

    /// The texts of a shape and where they are
    fn spots(&mut self, i: usize, cx: &mut Cx) -> Vec<Spot> {
        let mut out = Vec::new();
        let dress = self.dress();
        // (with the text as it is typed: it can make a table higher)
        let Some(shape) = self.shape_now(i) else { return out };
        frame::spots(cx.text, &mut self.cache, &shape, Affine::IDENTITY, false, "", &dress, &mut out);
        out
    }
    fn shape_now(&self, i: usize) -> Option<Rc<Shape>> {
        let mut shape = self.shape(i)?.clone();
        if let Some(e) = self.editing.as_ref().filter(|e| e.shape == i) {
            if let Some(text) = Rc::make_mut(&mut shape).text_mut(&e.path) {
                text.doc = e.ed.doc.clone();
            }
        }
        Some(shape)
    }

    /// The text of a shape at a point: of a table or a group the one that is there, of
    /// anything else its own
    fn text_under(&mut self, i: usize, p: Pos2, cx: &mut Cx) -> Option<String> {
        let own = self.shape(i)?.text_at("").is_some();
        if own {
            return Some(String::new());
        }
        let at = Point::new(f64::from(p.x), f64::from(p.y));
        let inside = |s: &Spot| {
            let q = s.to_slide.inverse() * at;
            q.x >= 0.0 && q.y >= 0.0 && q.x <= f64::from(s.size.x) && q.y <= f64::from(s.size.y)
        };
        self.spots(i, cx).into_iter().rev().find(inside).map(|s| s.path)
    }

    /// The top shape at a point of the slide
    fn shape_under(&mut self, p: Pos2, cx: &mut Cx) -> Option<usize> {
        let near = 4.0 / self.scale;
        let n = self.slide()?.shapes.len();
        (0..n).rev().find(|i| {
            let Some(s) = self.shape(*i).cloned() else { return false };
            let q = frame::place(&s).inverse() * Point::new(f64::from(p.x), f64::from(p.y));
            let q = pos2(q.x as f32, q.y as f32);
            let mut size = s.size();
            if let What::Table(t) = &s.what {
                let dress = self.dress();
                size.y = frame::row_heights(cx.text, &mut self.cache, t, &dress).iter().sum();
            }
            if s.is_line() {
                let (a, b) = (pos2(if s.flip_h { size.x } else { 0.0 }, if s.flip_v { size.y } else { 0.0 }), pos2(if s.flip_h { 0.0 } else { size.x }, if s.flip_v { 0.0 } else { size.y }));
                let way = b - a;
                let k = if way.length_sq() > 0.0 { ((q - a).dot(way) / way.length_sq()).clamp(0.0, 1.0) } else { 0.0 };
                return (a + way * k).distance(q) < near.max(s.line.as_ref().map_or(0.0, |l| l.width / 2.0) + 2.0);
            }
            Rect::from_min_size(Pos2::ZERO, size).expand(near / 2.0).contains(q)
        })
    }

    /// Where the handles of the selected shape are, and which sides they move
    fn handles(&self, size: Vec2, s: &Shape) -> Vec<(Pos2, (f64, f64))> {
        let place = frame::place(s);
        let at = |x: f64, y: f64| {
            let p = place * Point::new((x + 1.0) / 2.0 * f64::from(size.x), (y + 1.0) / 2.0 * f64::from(size.y));
            (pos2(p.x as f32, p.y as f32), (x, y))
        };
        if s.locked {
            return Vec::new();
        }
        if s.is_line() {
            let same = s.flip_h == s.flip_v;
            return if same { vec![at(-1.0, -1.0), at(1.0, 1.0)] } else { vec![at(-1.0, 1.0), at(1.0, -1.0)] };
        }
        let mut all = vec![at(-1.0, -1.0), at(1.0, -1.0), at(-1.0, 1.0), at(1.0, 1.0)];
        // those in the middle of the sides only where there is room for them
        let room = 34.0 / self.scale;
        if size.x > room {
            all.extend([at(0.0, -1.0), at(0.0, 1.0)]);
        }
        if size.y > room {
            all.extend([at(-1.0, 0.0), at(1.0, 0.0)]);
        }
        all
    }
    /// The size a shape is shown with: a table can be higher than its rows say.
    fn shown_size(&mut self, i: usize, cx: &mut Cx) -> Option<(Vec2, Rc<Shape>)> {
        let s = self.shape_now(i)?;
        let mut size = s.size();
        if let What::Table(t) = &s.what {
            let dress = self.dress();
            size.y = size.y.max(frame::row_heights(cx.text, &mut self.cache, t, &dress).iter().sum());
        }
        Some((size, s))
    }
    fn handle_under(&mut self, p: Pos2, cx: &mut Cx) -> Option<(f64, f64)> {
        let i = self.sel.filter(|_| self.editing.is_none())?;
        let (size, s) = self.shown_size(i, cx)?;
        let near = 8.0 / self.scale;
        self.handles(size, &s).into_iter().filter(|(at, _)| at.distance(p) < near).min_by(|a, b| a.0.distance(p).total_cmp(&b.0.distance(p))).map(|h| h.1)
    }

    /// A point of the slide in the system of the text that is being changed
    fn in_text(&mut self, p: Pos2, cx: &mut Cx) -> Option<Pos2> {
        let (i, path) = self.editing.as_ref().map(|e| (e.shape, e.path.clone()))?;
        let spot = self.spots(i, cx).into_iter().find(|s| s.path == path)?;
        let text = self.shape(i)?.text_at(&path)?.clone();
        let dress = self.dress();
        let doc = self.editing.as_ref()?.ed.doc.clone();
        let frame = frame::lay_out(cx.text, &mut self.cache, &text, &doc, spot.size, &dress);
        let q = (spot.to_slide * frame.to_box).inverse() * Point::new(f64::from(p.x), f64::from(p.y));
        Some(pos2(q.x as f32, q.y as f32))
    }
    fn with_places<R>(&mut self, cx: &mut Cx, act: impl FnOnce(&mut Editor, &mut Spotted) -> R) -> Option<R> {
        let (i, path) = self.editing.as_ref().map(|e| (e.shape, e.path.clone()))?;
        let size = self.spots(i, cx).into_iter().find(|s| s.path == path)?.size;
        let text = self.shape(i)?.text_at(&path)?.clone();
        let dress = self.dress();
        let Deck { editing, cache, .. } = self;
        let e = editing.as_mut()?;
        Some(act(&mut e.ed, &mut Spotted { engine: cx.text, cache, text, size, dress: &dress }))
    }
    fn put_cursor(&mut self, p: Pos2, extend: bool, clicks: u32, cx: &mut Cx) {
        let Some(q) = self.in_text(p, cx) else { return };
        self.blink = Instant::now();
        self.with_places(cx, |ed, places| {
            let Some((at, end)) = places.hit(&ed.doc, q) else { return };
            let len = ed.doc.para(&at.path).map_or(0, |p| p.text().len());
            match clicks {
                2 => {
                    let (a, b) = ed.doc.para(&at.path).map_or((0, 0), |p| word_at(p.text(), at.at));
                    ed.select(Pos::new(at.path.clone(), a), Pos::new(at.path, b));
                }
                3 => ed.select(Pos::new(at.path.clone(), 0), Pos::new(at.path, len)),
                _ => {
                    ed.go(at, extend);
                    ed.at_line_end = end;
                }
            }
        });
    }

    fn pointer(&mut self, ui: &Ui, cx: &mut Cx, response: &egui::Response, origin: Pos2) {
        let scale = self.scale;
        let Some(pointer) = ui.input(|i| i.pointer.latest_pos()) else { return };
        let p = pos2((pointer.x - origin.x) / scale, (pointer.y - origin.y) / scale);
        let (pressed, down, released) = ui.input(|i| (i.pointer.primary_pressed(), i.pointer.primary_down(), i.pointer.primary_released()));
        let shift = ui.input(|i| i.modifiers.shift);
        if response.contains_pointer() && (pressed || ui.input(|i| i.pointer.button_pressed(PointerButton::Secondary))) {
            self.press(p, shift, !pressed, cx);
        }
        let clicks = if response.triple_clicked() { 3 } else if response.double_clicked() { 2 } else { 0 };
        if self.drag.is_some() && down && !pressed {
            self.move_drag(p, shift, cx);
        }
        if released || !down {
            if let Some(d) = self.drag.take() {
                if d.moved && d.grip != Grip::Text {
                    if let Some(s) = self.sel.and_then(|i| self.shape_mut(i)) {
                        s.moved = true;
                    }
                    self.remember(d.before);
                } else if let (Grip::Move, Some(path), Some(i)) = (d.grip, d.again, self.sel) {
                    if self.start_editing(i, &path) {
                        self.put_cursor(p, false, 1, cx);
                    }
                }
            }
        }
        if clicks > 1 {
            if self.editing.is_some() {
                self.put_cursor(p, false, clicks, cx);
            } else if let Some(i) = self.sel {
                if let Some(path) = self.text_under(i, p, cx) {
                    if self.start_editing(i, &path) {
                        self.put_cursor(p, false, 1, cx);
                    }
                }
            }
        }
        if response.contains_pointer() {
            ui.output_mut(|o| o.cursor_icon = self.cursor(p, cx));
        }
    }

    fn press(&mut self, p: Pos2, shift: bool, right: bool, cx: &mut Cx) {
        self.in_list = false;
        let handle = self.handle_under(p, cx).filter(|_| !right);
        let hit = if handle.is_some() { self.sel } else { self.shape_under(p, cx) };
        let path = hit.and_then(|i| self.text_under(i, p, cx));
        if let Some(e) = &self.editing {
            if Some(e.shape) == hit && path.is_some() {
                let same = path.as_ref() == Some(&e.path);
                if !same {
                    // another cell, or another text of the group
                    let (i, path) = (e.shape, path.clone().unwrap_or_default());
                    self.start_editing(i, &path);
                }
                if right && self.editing.as_ref().is_some_and(|e| !e.ed.is_collapsed()) && same {
                    return;
                }
                self.put_cursor(p, shift && same, 1, cx);
                if let Some(s) = self.shape(hit.unwrap_or(0)) {
                    self.drag = Some(Drag { grip: Grip::Text, from: p, shape: (**s).clone(), before: self.snap(), moved: false, again: None });
                }
                return;
            }
            self.stop_editing();
        }
        let was = self.sel;
        self.sel = hit;
        let Some(i) = hit else { return };
        let Some((size, s)) = self.shown_size(i, cx) else { return };
        if s.locked || right {
            return;
        }
        let mut shape = (*s).clone();
        shape.h = shape.h.max(f64::from(size.y) * EMU);
        let grip = handle.map_or(Grip::Move, |(x, y)| Grip::Size(x, y));
        self.drag = Some(Drag { grip, from: p, shape, before: self.snap(), moved: false, again: path.filter(|_| was == Some(i)) });
    }

    fn move_drag(&mut self, p: Pos2, shift: bool, cx: &mut Cx) {
        let scale = self.scale;
        let Some(d) = &mut self.drag else { return };
        if !d.moved && d.from.distance(p) * scale < 4.0 {
            return;
        }
        d.moved = true;
        let (grip, from, old) = (d.grip, d.from, d.shape.clone());
        if grip == Grip::Text {
            self.put_cursor(p, true, 1, cx);
            return;
        }
        let by = (f64::from(p.x - from.x) * EMU, f64::from(p.y - from.y) * EMU);
        let Some(s) = self.sel.and_then(|i| self.shape_mut(i)) else { return };
        match grip {
            Grip::Size(sx, sy) => {
                // in the shape's own directions; the opposite side stays where it is
                let (sin, cos) = old.turn.to_radians().sin_cos();
                let own = (by.0 * cos + by.1 * sin, -by.0 * sin + by.1 * cos);
                let least = if old.is_line() { 0.0 } else { 8.0 * EMU };
                let (mut w, mut h) = ((old.w + sx * own.0).max(least), (old.h + sy * own.1).max(least));
                let keeps = matches!(old.what, What::Picture { .. }) != shift;
                if keeps && sx != 0.0 && sy != 0.0 && old.w > 0.0 && old.h > 0.0 {
                    let k = (w / old.w).max(h / old.h);
                    (w, h) = (old.w * k, old.h * k);
                }
                let (dx, dy) = (sx * (w - old.w) / 2.0, sy * (h - old.h) / 2.0);
                let (cx, cy) = (old.x + old.w / 2.0 + dx * cos - dy * sin, old.y + old.h / 2.0 + dx * sin + dy * cos);
                if let (What::Table(t), What::Table(before)) = (&mut s.what, &old.what) {
                    *t = before.clone();
                }
                s.resize(w.round(), h.round());
                (s.x, s.y) = ((cx - w / 2.0).round(), (cy - h / 2.0).round());
            }
            _ => {
                // with Shift only across or only up and down
                let by = if shift { if by.0.abs() > by.1.abs() { (by.0, 0.0) } else { (0.0, by.1) } } else { by };
                (s.x, s.y) = ((old.x + by.0).round(), (old.y + by.1).round());
            }
        }
    }

    fn cursor(&mut self, p: Pos2, cx: &mut Cx) -> CursorIcon {
        match self.drag.as_ref().map(|d| d.grip) {
            Some(Grip::Text) => return CursorIcon::Text,
            Some(Grip::Move) if self.drag.as_ref().is_some_and(|d| d.moved) => return CursorIcon::Move,
            _ => {}
        }
        let turned = |(x, y): (f64, f64), turn: f64| {
            let a = (y.atan2(x).to_degrees() + turn).rem_euclid(180.0);
            match a {
                22.5..67.5 => CursorIcon::ResizeNwSe,
                67.5..112.5 => CursorIcon::ResizeVertical,
                112.5..157.5 => CursorIcon::ResizeNeSw,
                _ => CursorIcon::ResizeHorizontal,
            }
        };
        if let Some(h) = self.handle_under(p, cx) {
            let turn = self.sel.and_then(|i| self.shape(i)).map_or(0.0, |s| s.turn);
            return turned(h, turn);
        }
        let Some(i) = self.shape_under(p, cx) else { return CursorIcon::Default };
        if self.editing.as_ref().is_some_and(|e| e.shape == i) {
            return CursorIcon::Text;
        }
        if self.sel == Some(i) && self.shape(i).is_some_and(|s| !s.locked) { CursorIcon::Move } else { CursorIcon::Default }
    }

    // ------------------------------------------------------------ keys

    fn keys(&mut self, ui: &Ui, cx: &mut Cx) {
        if self.editing.is_some() {
            self.text_keys(ui, cx);
            return;
        }
        for event in ui.input(|i| i.events.clone()) {
            match event {
                egui::Event::Copy => self.copy(false),
                egui::Event::Cut => self.copy(true),
                egui::Event::Paste(_) | egui::Event::PasteImage(_) => self.todo = Some(Todo::Paste { plain: false }),
                egui::Event::Key { key: Key::Delete | Key::Backspace, pressed: true, .. } if self.in_list && self.sel.is_none() => self.remove_slide(cx),
                egui::Event::Key { key, pressed: true, modifiers, .. } => self.key(key, modifiers),
                // typing goes on at the end of the text of the shape that is selected
                egui::Event::Text(text) | egui::Event::Ime(egui::ImeEvent::Commit(text)) if !text.trim().is_empty() && !text.chars().any(char::is_control) => {
                    self.type_in_selected(|ed| ed.type_text(&text));
                }
                egui::Event::Ime(egui::ImeEvent::Preedit { text, .. }) if !text.is_empty() => self.type_in_selected(|ed| ed.compose(&text, false)),
                _ => {}
            }
        }
    }
    /// The shape that is selected and the first text in it, if one can type there
    fn typeable(&self) -> Option<(usize, String)> {
        let i = self.sel?;
        let s = self.shape(i).filter(|s| s.text.is_some())?;
        Some((i, s.texts().into_iter().next()?))
    }
    fn type_in_selected(&mut self, act: impl FnOnce(&mut Editor)) {
        let Some((i, path)) = self.typeable() else { return };
        self.start_editing(i, &path);
        if let Some(e) = &mut self.editing {
            act(&mut e.ed);
            self.version += 1;
        }
    }

    fn key(&mut self, key: Key, m: Modifiers) {
        let (ctrl, shift) = (m.command, m.shift);
        match (key, ctrl) {
            (Key::Z, true) if shift => self.redo(),
            (Key::Z, true) => self.undo(),
            (Key::Y, true) => self.redo(),
            (Key::F5, _) => self.present(if shift { self.cur } else { 0 }),
            (Key::B, true) => drop(self.format(&Command::Bold)),
            (Key::I, true) => drop(self.format(&Command::Italic)),
            (Key::U, true) => drop(self.format(&Command::Underline)),
            (Key::D, true) if self.sel.is_none() => self.duplicate(),
            (Key::D, true) => return self.double_shape(),
            _ => {}
        }
        let Some(i) = self.sel else {
            match key {
                Key::PageDown | Key::ArrowDown | Key::ArrowRight => self.go(self.cur + 1),
                Key::PageUp | Key::ArrowUp | Key::ArrowLeft => self.go(self.cur.saturating_sub(1)),
                Key::Home => self.go(0),
                Key::End => self.go(self.slides.len()),
                _ => {}
            }
            return;
        };
        let step = if ctrl { 1.0 } else if shift { 40.0 } else { 4.0 } * EMU;
        let by = match key {
            Key::ArrowLeft => (-step, 0.0),
            Key::ArrowRight => (step, 0.0),
            Key::ArrowUp => (0.0, -step),
            Key::ArrowDown => (0.0, step),
            Key::Delete | Key::Backspace => return self.delete_shape(),
            Key::Escape => return self.sel = None,
            Key::Tab => {
                let n = self.slide().map_or(1, |s| s.shapes.len().max(1));
                return self.sel = Some(if shift { (i + n - 1) % n } else { (i + 1) % n });
            }
            Key::Enter | Key::F2 => {
                if let Some(path) = self.shape(i).and_then(|s| s.texts().into_iter().next()) {
                    self.start_editing(i, &path);
                }
                return;
            }
            Key::PageDown => return self.go(self.cur + 1),
            Key::PageUp => return self.go(self.cur.saturating_sub(1)),
            _ => return,
        };
        let before = self.snap();
        let Some(s) = self.shape_mut(i).filter(|s| !s.locked) else { return };
        (s.x, s.y, s.moved) = (s.x + by.0, s.y + by.1, true);
        self.remember(before);
    }

    fn text_keys(&mut self, ui: &Ui, cx: &mut Cx) {
        let Some(e) = &self.editing else { return };
        let (version, focus) = (e.ed.version, (e.ed.anchor.clone(), e.ed.focus.clone()));
        let dress = self.dress();
        let in_table = e.path.rsplit('/').next().is_some_and(|s| s.starts_with('c'));
        let mut later = Vec::new();
        self.with_places(cx, |ed, places| {
            typing(ui, ed, places, &mut |ed, _, act| match act {
                Act::Format(f) => format::apply(ed, &f, &dress),
                // a new line goes on in the look of the one before
                Act::Enter => ed.split(&|p, _| p.attrs.clone()),
                Act::Break => {
                    let marks = ed.marks();
                    ed.insert(crate::rich::doc::Content::plain("\n", &marks), crate::rich::edit::Step::Other);
                }
                Act::Start => ed.delete(false, false),
                other => later.push(other),
            });
        });
        for act in later {
            match act {
                Act::Tab { back } if in_table => self.next_cell(back),
                Act::Tab { back } => self.change_level(back),
                Act::Escape => self.stop_editing(),
                Act::Copy => self.copy(false),
                Act::Cut => self.copy(true),
                Act::Paste { plain } => self.todo = Some(Todo::Paste { plain }),
                Act::Undo => self.undo(),
                Act::Redo => self.redo(),
                Act::Other(Key::F5, _) => self.present(self.cur),
                _ => {}
            }
        }
        if let Some(e) = &self.editing {
            if e.ed.version != version || (&e.ed.anchor, &e.ed.focus) != (&focus.0, &focus.1) {
                self.blink = Instant::now();
            }
            if e.ed.version != version {
                self.version += 1;
            }
        }
    }
    /// Tab at the beginning of a line takes it one level down in the outline, and Shift+Tab
    /// up again. Within a line it is a tab.
    fn change_level(&mut self, back: bool) {
        let Some(slide) = self.slides.get(self.cur) else { return };
        let Some(e) = &mut self.editing else { return };
        let Some(shape) = slide.shapes.get(e.shape) else { return };
        let (from, to) = e.ed.range();
        let whole = e.ed.doc.para(&to.path).is_some_and(|p| to.at == p.text().len());
        if !back && from.path == to.path && (from.at > 0 || to.at > 0 && !whole) {
            e.ed.type_text("\t");
            return;
        }
        let mut changed = Vec::new();
        for path in e.ed.paras() {
            let Some(p) = e.ed.doc.para(&path) else { continue };
            let level = p.attr("lvl").and_then(|l| l.as_u64()).unwrap_or(0) as usize;
            let level = if back { level.saturating_sub(1) } else { (level + 1).min(8) };
            let place = serde_json::json!({"slide": slide.key, "n": shape.number, "piece": shape.piece.as_deref(), "path": e.path, "empty": p.content.is_empty()});
            let new = self.file.at_level(&place, &serde_json::Value::Object(p.attrs.clone()), level);
            changed.push(new.and_then(|v| v.as_object().cloned()).unwrap_or_else(|| p.attrs.clone()));
        }
        let next = std::cell::RefCell::new(changed.into_iter());
        e.ed.change_paras(&|p| {
            if let Some(attrs) = next.borrow_mut().next() {
                p.attrs = attrs;
            }
        });
    }
    fn next_cell(&mut self, back: bool) {
        let Some((i, path)) = self.editing.as_ref().map(|e| (e.shape, e.path.clone())) else { return };
        let all = self.shape(i).map(|s| s.texts()).unwrap_or_default();
        let here = all.iter().position(|p| *p == path).unwrap_or(0);
        let to = if back { here.checked_sub(1) } else { Some(here + 1) };
        if let Some(to) = to.and_then(|n| all.get(n)) {
            self.start_editing(i, to);
            if let Some(e) = &mut self.editing {
                e.ed.select(e.ed.doc.start(), e.ed.doc.end());
            }
        }
    }

    // ------------------------------------------------------------ painting

    fn stage(&mut self, ui: &mut Ui, cx: &mut Cx, keys: bool) {
        let area = ui.available_rect_before_wrap();
        let id = egui::Id::unique("stage");
        let response = ui.interact(area, id, Sense::click_and_drag());
        let free = ui.memory(|m| m.focused()).is_none_or(|f| f == id);
        if keys && free {
            ui.memory_mut(|m| {
                m.request_focus(id);
                m.set_focus_lock_filter(id, egui::EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: true });
            });
            if !egui::Popup::is_any_open(ui.ctx()) {
                self.keys(ui, cx);
            }
        }
        let size = self.common.size();
        self.scale = ((area.width() - 40.0) / size.x).min((area.height() - 40.0) / size.y).max(0.05);
        let origin = area.center() - size * self.scale / 2.0;
        if cx.keys {
            self.pointer(ui, cx, &response, origin);
        }
        if let Some(i) = self.grow.take() {
            self.grow_box(i, cx);
        }
        let Some(slide) = self.slide().cloned() else {
            ui.painter().text(area.center(), egui::Align2::CENTER_CENTER, t().no_slides, egui::FontId::proportional(14.0), cx.theme.mute);
            return;
        };
        // the paper and its shadow
        let paper = Rect::from_min_size(origin, size * self.scale);
        let shadow = egui::Shadow { offset: [0, 2], blur: 12, spread: 0, color: egui::Color32::from_black_alpha(36) };
        cx.canvas.shadow(paper, shadow.blur.into(), Ink::BLACK.alpha(36));
        let blink = self.blink.elapsed().as_millis() / 530 % 2 == 0;
        let has_keys = ui.memory(|m| m.has_focus(id)) && ui.input(|i| i.focused);
        let editing = self.editing.as_ref().map(|e| {
            let (from, to) = e.ed.range();
            let start = Pos::new(e.ed.focus.path.clone(), e.ed.focus.at.saturating_sub(e.ed.composing));
            Editing { shape: e.shape, path: &e.path, doc: &e.ed.doc, from, to, caret: (blink && has_keys).then(|| (e.ed.focus.clone(), e.ed.at_line_end)), composing: (e.ed.composing > 0).then(|| (start, e.ed.focus.clone())) }
        });
        let Deck { cache, pictures, file, common, .. } = self;
        let scale = self.scale;
        let clip = Rect::from_min_size(origin, size * scale);
        let engine = &mut *cx.text;
        cx.canvas.clip(clip, |canvas| {
            canvas.placed(origin, scale, |canvas| Stage { canvas, engine, cache, pictures, file, common, guides: true, editing: editing.as_ref() }.slide(&slide));
        });
        self.marks(ui, cx, origin);
        if self.editing.is_some() {
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(530 - (self.blink.elapsed().as_millis() % 530) as u64));
            if has_keys {
                self.tell_input_method(ui, cx, origin);
            }
        } else if let Some(s) = self.typeable().filter(|_| has_keys).and_then(|(i, _)| self.shape(i)) {
            // so that an input method can be used to start typing
            let corner = pos2((s.x / EMU) as f32, (s.y / EMU) as f32);
            let place = Rect::from_min_size(origin + corner.to_vec2() * scale, vec2(1.0, 20.0));
            ui.output_mut(|o| o.ime = Some(egui::output::IMEOutput { purpose: egui::IMEPurpose::Normal, rect: place, cursor_rect: place, should_interrupt_composition: false }));
        }
        self.stage_menu(&response, cx);
    }

    /// Makes a box as high as the text in it.
    fn grow_box(&mut self, i: usize, cx: &mut Cx) {
        let dress = self.dress();
        let Some(s) = self.shape(i).cloned() else { return };
        let Some(text) = &s.text else { return };
        let frame = frame::lay_out(cx.text, &mut self.cache, text, &text.doc, vec2(s.size().x, 0.0), &dress);
        let height = (f64::from(frame.height + text.inset[1] + text.inset[3]) * EMU).round();
        if (height - s.h).abs() > EMU / 2.0 {
            let anchor = text.anchor;
            if let Some(s) = self.shape_mut(i) {
                let more = height - s.h;
                s.y -= match anchor {
                    model::Anchor::Top => 0.0,
                    model::Anchor::Middle => (more / 2.0).round(),
                    model::Anchor::Bottom => more,
                };
                (s.h, s.moved) = (height, true);
            }
        }
    }

    /// The outline and the handles of what is selected
    fn marks(&mut self, ui: &Ui, cx: &mut Cx, origin: Pos2) {
        let Some(i) = self.sel else { return };
        let Some((size, s)) = self.shown_size(i, cx) else { return };
        let scale = self.scale;
        let place = frame::place(&s);
        let on_screen = |p: Pos2| origin + p.to_vec2() * scale;
        let corner = |x: f32, y: f32| {
            let p = place * Point::new(f64::from(x), f64::from(y));
            on_screen(pos2(p.x as f32, p.y as f32))
        };
        let e = 1.5 / scale;
        let line = egui::Stroke::new(1.5, egui::Color32::from_rgb(0x0b, 0x6b, 0x8a));
        let mut corners = vec![corner(-e, -e), corner(size.x + e, -e), corner(size.x + e, size.y + e), corner(-e, size.y + e)];
        let painter = ui.painter().with_clip_rect(ui.available_rect_before_wrap());
        if self.editing.is_some() {
            corners.push(corners[0]);
            painter.extend(egui::Shape::dashed_line(&corners, line, 5.0, 3.0));
            // the cell, or the text in a group
            let path = self.editing.as_ref().map(|e| e.path.clone()).unwrap_or_default();
            if !path.is_empty() {
                if let Some(spot) = self.spots(i, cx).into_iter().find(|s| s.path == path) {
                    let at = |x: f32, y: f32| {
                        let p = spot.to_slide * Point::new(f64::from(x), f64::from(y));
                        on_screen(pos2(p.x as f32, p.y as f32))
                    };
                    let soft = egui::Stroke::new(1.5, line.color.gamma_multiply(0.5));
                    painter.add(egui::Shape::closed_line(vec![at(0.0, 0.0), at(spot.size.x, 0.0), at(spot.size.x, spot.size.y), at(0.0, spot.size.y)], soft));
                }
            }
            return;
        }
        if !s.is_line() {
            painter.add(egui::Shape::closed_line(corners, line));
        }
        for (at, _) in self.handles(size, &s) {
            let r = Rect::from_center_size(on_screen(at), Vec2::splat(9.0));
            painter.rect(r, 2.0, egui::Color32::WHITE, line, egui::StrokeKind::Inside);
        }
    }

    /// Where the cursor is, so that the window of an input method can stand there
    fn tell_input_method(&mut self, ui: &Ui, cx: &mut Cx, origin: Pos2) {
        let scale = self.scale;
        let Some((i, path)) = self.editing.as_ref().map(|e| (e.shape, e.path.clone())) else { return };
        let Some(spot) = self.spots(i, cx).into_iter().find(|s| s.path == path) else { return };
        let found = self.with_places(cx, |ed, places| {
            let caret = places.caret(&ed.doc, &ed.focus, ed.at_line_end)?;
            Some((caret, places.frame(&ed.doc).to_box))
        });
        let Some((caret, to_box)) = found.flatten() else { return };
        let r = (spot.to_slide * to_box).transform_rect_bbox(crate::canvas::rect(caret));
        let place = |x: f64, y: f64| origin + vec2(x as f32, y as f32) * scale;
        let rect = Rect::from_min_max(place(r.x0, r.y0), place(r.x1, r.y1) + vec2(1.0, 0.0));
        let over = self.editing.as_mut().is_some_and(|e| std::mem::take(&mut e.ed.interrupted));
        ui.output_mut(|o| o.ime = Some(egui::output::IMEOutput { purpose: egui::IMEPurpose::Normal, rect, cursor_rect: rect, should_interrupt_composition: over }));
    }

    /// A slide as a picture so many pixels wide
    fn thumb(&mut self, slide: &Rc<Slide>, pixels: u16, cx: &mut Cx) -> Picture {
        let known = self.thumbs.get(&Rc::as_ptr(slide)).filter(|t| t.1 == pixels).map(|t| t.2.clone());
        if let Some(p) = known {
            return p;
        }
        let size = self.common.size();
        let Deck { cache, pictures, file, common, .. } = self;
        let engine = &mut *cx.text;
        let height = (f32::from(pixels) * size.y / size.x).round().max(1.0) as u16;
        let scale = f64::from(pixels) / f64::from(size.x);
        let picture = cx.canvas.picture(pixels, height, scale, |canvas| Stage { canvas, engine, cache, pictures, file, common, guides: false, editing: None }.slide(slide));
        self.thumbs.retain(|_, t| Rc::strong_count(&t.0) > 1);
        self.thumbs.insert(Rc::as_ptr(slide), (slide.clone(), pixels, picture.clone()));
        picture
    }

    // ------------------------------------------------------------ the slide show

    /// The slides that are shown, by their numbers
    fn shown(&self) -> Vec<usize> {
        (0..self.slides.len()).filter(|i| !self.slides[*i].hidden).collect()
    }
    pub fn present(&mut self, from: usize) {
        self.stop_editing();
        let order = self.shown();
        if !order.is_empty() {
            let at = order.iter().position(|i| *i >= from).unwrap_or(order.len() - 1);
            self.show = Some((at, Instant::now()));
        }
    }
    fn running(&mut self, ui: &mut Ui, cx: &mut Cx, at: usize, since: Instant) {
        let area = ui.max_rect();
        let order = self.shown();
        cx.canvas.fill(area, Ink::BLACK);
        let response = ui.interact(area, egui::Id::unique("show"), Sense::click());
        let mut next = response.clicked() as i32 - response.secondary_clicked() as i32;
        let mut stop = order.is_empty();
        for event in ui.input(|i| i.events.clone()) {
            match event {
                egui::Event::Key { key: Key::Escape, pressed: true, .. } => stop = true,
                egui::Event::Key { key: Key::Space | Key::Enter | Key::ArrowRight | Key::ArrowDown | Key::PageDown | Key::N, pressed: true, .. } => next += 1,
                egui::Event::Key { key: Key::ArrowLeft | Key::ArrowUp | Key::PageUp | Key::Backspace | Key::P, pressed: true, .. } => next -= 1,
                egui::Event::Key { key: Key::Home, pressed: true, .. } => next = -(at as i32),
                egui::Event::Key { key: Key::End, pressed: true, .. } => next = order.len() as i32 - 1 - at as i32,
                egui::Event::MouseWheel { delta, .. } => next -= delta.y.signum() as i32,
                _ => {}
            }
        }
        let to = at as i32 + next;
        if stop || to >= order.len() as i32 {
            self.show = None;
            self.go(order.get(at).copied().unwrap_or(0));
            ui.ctx().request_repaint();
            return;
        }
        let to = to.max(0) as usize;
        self.show = Some((to, since));
        if to != at {
            ui.ctx().request_repaint();
        }
        let size = self.common.size();
        let scale = (area.width() / size.x).min(area.height() / size.y);
        let origin = area.center() - size * scale / 2.0;
        let slide = self.slides[order[to]].clone();
        let Deck { cache, pictures, file, common, .. } = self;
        let engine = &mut *cx.text;
        cx.canvas.clip(Rect::from_min_size(origin, size * scale), |canvas| {
            canvas.placed(origin, scale, |canvas| Stage { canvas, engine, cache, pictures, file, common, guides: false, editing: None }.slide(&slide));
        });
        // how to go on, for a moment
        let left = std::time::Duration::from_secs(4).saturating_sub(since.elapsed());
        if !left.is_zero() {
            let words = ui.painter().layout_no_wrap(t().exit_show.into(), egui::FontId::proportional(12.0), egui::Color32::from_gray(210));
            let r = Rect::from_center_size(pos2(area.center().x, area.max.y - 22.0), words.size() + vec2(20.0, 8.0));
            ui.painter().rect_filled(r, 4.0, egui::Color32::from_black_alpha(150));
            ui.painter().galley(r.min + vec2(10.0, 4.0), words, egui::Color32::WHITE);
            ui.ctx().request_repaint_after(left);
        }
        ui.output_mut(|o| o.cursor_icon = CursorIcon::None);
    }

    // ------------------------------------------------------------ finding

    fn places_of(&self, wanted: &str, match_case: bool) -> Vec<Found> {
        let mut all = Vec::new();
        for (n, slide) in self.slides.iter().enumerate() {
            for (i, s) in slide.shapes.iter().enumerate() {
                s.each_text("", &mut |path, text| {
                    let open = self.editing.as_ref().filter(|e| n == self.cur && e.shape == i && e.path == path);
                    let doc = open.map_or(&text.doc, |e| &e.ed.doc);
                    all.extend(find::matches(doc, wanted, match_case).into_iter().map(|(p, from, to)| Found { slide: n, shape: i, path: path.into(), para: p, from, to }));
                });
            }
        }
        all
    }
    fn search(&mut self, act: Find, cx: &mut Cx) {
        let Some(bar) = &mut self.find else { return };
        let (wanted, with, case) = (bar.text.clone(), bar.with.clone(), bar.match_case);
        let all = self.places_of(&wanted, case);
        if let Some(bar) = &mut self.find {
            bar.count = Some(all.len());
        }
        // where the cursor is among them
        let here = self.editing.as_ref().map(|e| {
            let (a, b) = e.ed.range();
            (self.cur, e.shape, e.path.clone(), a, b)
        });
        let is_here = |f: &Found| here.as_ref().is_some_and(|h| (h.0, h.1, &h.2) == (f.slide, f.shape, &f.path) && h.3 == Pos::new(f.para.clone(), f.from) && h.4 == Pos::new(f.para.clone(), f.to));
        let after = |f: &Found| match &here {
            Some(h) => (f.slide, f.shape) > (h.0, h.1) || (f.slide, f.shape) == (h.0, h.1) && (f.path != h.2 || Pos::new(f.para.clone(), f.from) >= h.4),
            None => f.slide >= self.cur,
        };
        let now = all.iter().position(is_here);
        match act {
            Find::Close => self.find = None,
            Find::Search => {}
            Find::Next | Find::Previous | Find::Replace if all.is_empty() => {}
            Find::Next => {
                let to = now.map(|i| (i + 1) % all.len()).or_else(|| all.iter().position(after)).unwrap_or(0);
                self.reveal_found(&all[to]);
            }
            Find::Previous => {
                let to = now.map(|i| (i + all.len() - 1) % all.len()).or_else(|| all.iter().rposition(|f| !after(f))).unwrap_or(all.len() - 1);
                self.reveal_found(&all[to]);
            }
            Find::Replace => match now {
                Some(_) => {
                    if let Some(e) = &mut self.editing {
                        let marks = e.ed.marks();
                        e.ed.insert(crate::rich::doc::Content::plain(&with, &marks), crate::rich::edit::Step::Other);
                        self.version += 1;
                    }
                    self.search(Find::Next, cx);
                }
                None => self.search(Find::Next, cx),
            },
            Find::ReplaceAll => {
                self.stop_editing();
                let before = self.snap();
                // from the end, so that the places before stay right
                for f in all.iter().rev() {
                    let slide = Rc::make_mut(&mut self.slides[f.slide]);
                    let Some(text) = Rc::make_mut(&mut slide.shapes[f.shape]).text_mut(&f.path) else { continue };
                    if let Some(p) = text.doc.para_mut(&f.para) {
                        let marks = p.content.marks_after(f.from).cloned().unwrap_or_else(no_marks);
                        p.content.replace(f.from..f.to, crate::rich::doc::Content::plain(&with, &marks));
                        text.changed = true;
                    }
                }
                if !all.is_empty() {
                    self.remember(before);
                }
                cx.notes.say(fill(t().replaced, &[&all.len()]));
                if let Some(bar) = &mut self.find {
                    bar.count = None;
                }
            }
        }
    }
    fn reveal_found(&mut self, f: &Found) {
        if self.cur != f.slide {
            self.go(f.slide);
        }
        if self.editing.as_ref().is_none_or(|e| (e.shape, &e.path) != (f.shape, &f.path)) {
            self.start_editing(f.shape, &f.path);
        }
        if let Some(e) = &mut self.editing {
            e.ed.select(Pos::new(f.para.clone(), f.from), Pos::new(f.para.clone(), f.to));
        }
    }
}

struct Found {
    slide: usize,
    shape: usize,
    path: String,
    para: crate::rich::doc::Path,
    from: usize,
    to: usize,
}

const ON_PAGE: [usize; 4] = [1, 2, 4, 6];
/// In points
const A4: Vec2 = vec2(595.3, 841.9);

impl Document for Deck {
    fn kind(&self) -> Kind {
        Kind::Deck
    }
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx) {
        self.cache.next_turn();
        if let Some((at, since)) = self.show {
            self.running(ui, cx, at, since);
            return;
        }
        self.toolbar(ui, cx);
        self.find_bar(ui, cx);
        self.status(ui, cx);
        self.side(ui, cx);
        let keys = cx.keys;
        self.stage(ui, cx, keys);
    }
    fn dirty(&self) -> bool {
        self.changed || self.editing.as_ref().is_some_and(|e| !e.ed.doc.is_same(&e.start))
    }
    fn version(&self) -> u64 {
        self.version
    }
    fn mark_saved(&mut self) {
        self.changed = false;
    }
    fn mark_unsaved(&mut self) {
        self.changed = true;
    }
    fn commit(&mut self) -> Result<(), String> {
        self.keep_typed();
        Ok(())
    }
    fn build(&mut self, ending: &str) -> anyhow::Result<Built> {
        self.keep_typed();
        Ok(Built { bytes: offsed::ooxml::retarget(self.file.save(&model::edits(&self.slides))?, ending)?, missing: None })
    }
    fn prepare_print(&mut self, _name: &str, _engine: &mut crate::text::TextEngine) -> Result<(), &'static str> {
        if self.slides.iter().any(|s| !s.hidden) { Ok(()) } else { Err(t().no_slides) }
    }
    fn print_options(&mut self, ui: &mut Ui, icons: &mut crate::icons::Icons) {
        ui.label(egui::RichText::new(t().on_each_page).color(crate::theme::Theme::of(ui.ctx()).mute));
        let names: Vec<String> = ON_PAGE.iter().map(|n| if *n == 1 { t().one_slide.to_string() } else { fill(t().several_slides, &[n]) }).collect();
        let now = ON_PAGE.iter().position(|n| *n == self.on_page).unwrap_or(0);
        if let Some(i) = crate::tools::chooser(ui, icons, "on each page", t().on_each_page, 240.0, &names[now], &names) {
            self.on_page = ON_PAGE[i];
        }
    }
    fn sheets(&mut self, _engine: &mut TextEngine) -> Vec<Vec2> {
        let shown = self.slides.iter().filter(|s| !s.hidden).count();
        let size = if self.on_page == 1 { self.common.size() } else { A4 };
        vec![size; shown.div_ceil(self.on_page)]
    }
    fn paint_sheet(&mut self, number: usize, canvas: &mut Canvas, engine: &mut TextEngine) {
        let slides: Vec<Rc<Slide>> = self.slides.iter().filter(|s| !s.hidden).skip(number * self.on_page).take(self.on_page).cloned().collect();
        let size = self.common.size();
        // several: in boxes on a sheet of A4, with a line around each
        let (columns, rows) = if self.on_page > 2 { (2, self.on_page / 2) } else { (1, self.on_page) };
        const EDGE: f32 = 42.5;
        let field = vec2((A4.x - 2.0 * EDGE) / columns as f32, (A4.y - 2.0 * EDGE) / rows as f32);
        let k = ((field.x - 12.0) / size.x).min((field.y - 18.0) / size.y);
        let Deck { cache, pictures, file, common, on_page, .. } = self;
        for (i, slide) in slides.iter().enumerate() {
            let mut paint = |canvas: &mut Canvas| Stage { canvas, engine: &mut *engine, cache: &mut *cache, pictures: &mut *pictures, file: &*file, common: &*common, guides: false, editing: None }.slide(slide);
            let whole = Rect::from_min_size(Pos2::ZERO, size);
            if *on_page == 1 {
                canvas.clip(whole, |canvas| paint(canvas));
                continue;
            }
            let middle = pos2(EDGE + field.x * ((i % columns) as f32 + 0.5), EDGE + field.y * ((i / columns) as f32 + 0.5));
            canvas.placed(middle - size * k / 2.0, k, |canvas| {
                canvas.clip(whole, |canvas| paint(canvas));
                let line = vello_cpu::kurbo::Shape::to_path(&crate::canvas::rect(whole), 0.1);
                canvas.stroke_path(&line, vello_cpu::kurbo::Stroke::new(f64::from(0.5 / k)), Ink::rgb(0x999999));
            });
        }
    }
    fn find(&mut self, replace: bool) {
        match &mut self.find {
            Some(bar) => bar.focus(replace),
            None => {
                let text = self.editing.as_ref().map(|e| e.ed.selected_text()).unwrap_or_default();
                self.find = Some(FindBar::open(text, replace));
            }
        }
    }
    fn work(&mut self, tools: &mut Tools) -> bool {
        if let Some(clip) = self.to_clipboard.take() {
            tools.host.set_clip(&clip);
        }
        match self.todo.take() {
            Some(Todo::Paste { plain }) => {
                let own = tools.host.own_clip().filter(|_| !plain);
                if !own.is_some_and(|token| self.paste_shapes(token)) {
                    let clip = tools.host.clip();
                    self.paste(&clip, plain);
                }
            }
            Some(Todo::PickPicture) => {
                let files = tools.host.pick_pictures();
                self.add_pictures(&files, tools.notes);
            }
            None => return false,
        }
        true
    }
    fn add_pictures(&mut self, files: &[std::path::PathBuf], notes: &mut crate::app::Notes) -> bool {
        for path in files {
            if !std::fs::read(path).is_ok_and(|bytes| self.add_picture(bytes)) {
                notes.warn(fill(t().bad_picture, &[&crate::host::base_name(path)]));
            }
        }
        true
    }
    fn full_screen(&self) -> bool {
        self.show.is_some()
    }
}
