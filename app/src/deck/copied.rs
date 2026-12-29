//! Copying shapes and whole slides: within a file, and into one that is opened later.

use super::model::What;
use super::*;
use crate::host::Pixels;
use crate::rich::edit::Fragment;
use offsed::pptx::Piece;
use std::cell::RefCell;

/// A shape with everything it needs to be put on another slide
struct Taken {
    shape: Shape,
    /// What the file says about it. One that was only just made has none
    piece: Option<Piece>,
    /// The picture of a new one, and what kind of file it is
    picture: Option<(Vec<u8>, String)>,
}

struct Copied {
    /// By this the clipboard says that it still is the last thing that was copied
    token: u64,
    /// The deck it is from, and the size of its slides
    from: u64,
    size: (f64, f64),
    shapes: Vec<Taken>,
    /// It is a whole slide; and the name of its layout
    slide: Option<(Rc<Slide>, String)>,
}

thread_local! {
    static COPIED: RefCell<Option<Rc<Copied>>> = const { RefCell::new(None) };
}

impl Deck {
    fn take(&self, i: usize) -> Option<Taken> {
        let slide = self.slide()?;
        let shape = (**slide.shapes.get(i)?).clone();
        let piece = match (&shape.piece, shape.number) {
            (Some(key), _) => self.file.copy_piece(key),
            (None, Some(n)) => self.file.copy_shape(&slide.key, n as usize),
            (None, None) => None,
        };
        if piece.is_none() && !shape.is_new {
            return None;
        }
        let picture = match &shape.what {
            What::Picture { key: Some(key), .. } if shape.is_new => {
                let ending = key.rsplit('.').next().unwrap_or("png").to_string();
                self.file.media(key).map(|m| (m.0, ending))
            }
            _ => None,
        };
        Some(Taken { shape, piece, picture })
    }

    /// Copies the shape that is selected, or the whole slide if there is none.
    pub(super) fn copy_shapes(&mut self, cut: bool) {
        let token = new_number();
        let (shapes, slide) = if let Some(i) = self.sel {
            (self.take(i).into_iter().collect::<Vec<_>>(), None)
        } else {
            let Some(slide) = self.slide().cloned() else { return };
            let layout = self.common.layout(&slide.layout).map(|l| l.name.clone()).unwrap_or_default();
            ((0..slide.shapes.len()).filter_map(|i| self.take(i)).collect(), Some((slide, layout)))
        };
        if shapes.is_empty() && slide.is_none() {
            return;
        }
        self.to_clipboard = Some(self.for_others(&shapes, token));
        let size = (self.common.width, self.common.height);
        COPIED.with(|c| *c.borrow_mut() = Some(Rc::new(Copied { token, from: self.number, size, shapes, slide })));
        match (cut, self.sel) {
            (true, Some(_)) => self.delete_shape(),
            (true, None) => self.cut_slide(),
            _ => {}
        }
    }

    /// What other programs get: the picture, or the text
    fn for_others(&self, shapes: &[Taken], token: u64) -> Clip {
        let mut blocks = Vec::new();
        for t in shapes {
            t.shape.each_text("", &mut |_, t| {
                if !t.is_empty() {
                    blocks.extend(t.doc.blocks.iter().cloned());
                }
            });
        }
        let mut out = Clip::default();
        if !blocks.is_empty() {
            let piece = Fragment { blocks, open_start: false, open_end: false };
            out = clip::copy(piece, self.number, &self.dress(), &|_| None, None);
        } else if let [t] = shapes {
            out.pixels = self.pixels(&t.shape);
        }
        if out.pixels.is_none() {
            out.html = format!("<span id=\"{}\"></span>{}", crate::host::mark(token), out.html);
        }
        out.token = token;
        out
    }

    fn pixels(&self, s: &Shape) -> Option<Rc<Pixels>> {
        // (large enough to be printed, small enough to be quick)
        const MOST: u32 = 2400;
        let What::Picture { key: Some(key), crop } = &s.what else { return None };
        let image = image::load_from_memory(&self.file.media(key)?.0).ok()?;
        let part = |share: f32, all: u32| (share.clamp(0.0, 1.0) * all as f32).round() as u32;
        let (w, h) = (image.width(), image.height());
        let (x, y) = (part(crop[0], w), part(crop[1], h));
        let size = (part(1.0 - crop[2].max(0.0), w).saturating_sub(x), part(1.0 - crop[3].max(0.0), h).saturating_sub(y));
        if size.0 == 0 || size.1 == 0 {
            return None;
        }
        let mut image = image.crop_imm(x, y, size.0, size.1);
        if size.0.max(size.1) > MOST {
            image = image.resize(MOST, MOST, image::imageops::FilterType::Triangle);
        }
        let image = image.into_rgba8();
        Some(Rc::new((image.width(), image.height(), image.into_raw())))
    }

    /// The shape as one of this file, for a slide with this layout
    fn settle(&mut self, t: &Taken, copied: &Copied, layout: &str) -> Shape {
        let elsewhere = copied.from != self.number;
        let mut s = t.shape.clone();
        if let Some(piece) = &t.piece {
            let (key, _) = self.file.add_piece(piece);
            // in another file it takes on the colours and fonts of that one
            let new = if elsewhere || s.placeholder.is_some() { self.file.piece_model(&key, layout) } else { None };
            if let Some(v) = new {
                let mut new = Shape::parse(&v);
                for path in s.texts() {
                    if let (Some(text), Some(to)) = (s.text_at(&path).filter(|t| t.changed), new.text_mut(&path)) {
                        (to.doc, to.changed) = (text.doc.clone(), true);
                    }
                }
                new.resize(s.w, s.h);
                (new.x, new.y) = (s.x, s.y);
                s = new;
            }
            s.piece = Some(key.into());
            (s.number, s.moved) = (None, true);
        } else if let (true, What::Picture { key, .. }, Some((bytes, ending))) = (elsewhere, &mut s.what, &t.picture) {
            *key = Some(self.file.add_image(bytes.clone(), ending));
        }
        s.placeholder = None;
        if elsewhere {
            // slides of another size
            s.x += ((self.common.width - copied.size.0) / 2.0).round();
            s.y += ((self.common.height - copied.size.1) / 2.0).round();
        }
        s
    }

    /// Puts a shape on the slide, a little aside if there is one at the same place already.
    fn put(&mut self, t: &Taken, copied: &Copied) {
        let Some(slide) = self.slide().cloned() else { return };
        let mut s = self.settle(t, copied, &slide.layout);
        let near = |a: f64, b: f64| (a - b).abs() < EMU;
        while slide.shapes.iter().any(|o| near(o.x, s.x) && near(o.y, s.y)) {
            s.x += 14.0 * EMU;
            s.y += 14.0 * EMU;
        }
        self.add_shape(s);
    }

    /// Pastes what was copied here last, if that is what this token stands for.
    pub(super) fn paste_shapes(&mut self, token: u64) -> bool {
        let Some(copied) = COPIED.with(|c| c.borrow().clone()).filter(|c| c.token == token) else { return false };
        self.stop_editing();
        match &copied.slide {
            Some((slide, layout)) => self.paste_slide(slide, layout, &copied),
            None => copied.shapes.iter().for_each(|t| self.put(t, &copied)),
        }
        true
    }

    fn paste_slide(&mut self, slide: &Rc<Slide>, layout: &str, copied: &Copied) {
        let new = if copied.from == self.number {
            let Ok(key) = self.file.duplicate_slide(&slide.key) else { return };
            Slide { key, ..(**slide).clone() }
        } else {
            // a slide with the layout of the same name, or without any, and all the shapes
            let layouts = &self.common.layouts;
            let named = |name: &str| layouts.iter().find(|l| l.name == name);
            let Some(key) = named(layout).or(named("Blank")).or(layouts.first()).map(|l| l.key.clone()) else { return };
            let Ok(v) = self.file.new_slide(&key) else { return };
            let shapes = copied.shapes.iter().map(|t| Rc::new(self.settle(t, copied, &key))).collect();
            Slide { shapes, hidden: slide.hidden, ..Slide::parse(&v) }
        };
        let before = self.snap();
        let at = if self.slides.is_empty() { 0 } else { self.cur + 1 };
        self.slides.insert(at, Rc::new(new));
        self.go(at);
        self.in_list = true;
        self.remember(before);
    }

    /// Puts a copy of the shape that is selected beside it.
    pub(super) fn double_shape(&mut self) {
        let Some(taken) = self.sel.and_then(|i| self.take(i)) else { return };
        let size = (self.common.width, self.common.height);
        self.put(&taken, &Copied { token: 0, from: self.number, size, shapes: Vec::new(), slide: None });
    }
}
