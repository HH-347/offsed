//! What everything but the toolbars is drawn on.

use egui::{Pos2, Rect, Vec2};
use std::sync::Arc;
use vello_cpu::color::{AlphaColor, Srgb};
use vello_cpu::kurbo::{self, Affine, BezPath, Shape as _, Stroke};
use vello_cpu::{Image, ImageSource, PixelMetadata, Pixmap, RenderContext, Resources};

/// A colour: red, green, blue and how solid it is
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Ink(pub [u8; 4]);

impl Ink {
    pub const BLACK: Ink = Ink([0, 0, 0, 255]);
    pub const WHITE: Ink = Ink([255, 255, 255, 255]);
    pub const NONE: Ink = Ink([0, 0, 0, 0]);

    pub const fn rgb(v: u32) -> Ink {
        Ink([(v >> 16) as u8, (v >> 8) as u8, v as u8, 255])
    }
    pub fn alpha(self, a: u8) -> Ink {
        Ink([self.0[0], self.0[1], self.0[2], a])
    }
    /// `#rrggbb`, `rrggbb` or `#rrggbbaa`
    pub fn parse(s: &str) -> Option<Ink> {
        let hex = s.trim().trim_start_matches('#');
        let n = u32::from_str_radix(hex, 16).ok()?;
        match hex.len() {
            6 => Some(Ink::rgb(n)),
            8 => Some(Ink([(n >> 24) as u8, (n >> 16) as u8, (n >> 8) as u8, n as u8])),
            _ => None,
        }
    }
    pub fn hex(self) -> String {
        format!("{:02X}{:02X}{:02X}", self.0[0], self.0[1], self.0[2])
    }
    pub fn is_none(self) -> bool {
        self.0[3] == 0
    }
    pub fn egui(self) -> egui::Color32 {
        let [r, g, b, a] = self.0;
        egui::Color32::from_rgba_unmultiplied(r, g, b, a)
    }
    pub fn color(self) -> AlphaColor<Srgb> {
        let [r, g, b, a] = self.0;
        AlphaColor::from_rgba8(r, g, b, a)
    }
}

impl From<egui::Color32> for Ink {
    fn from(c: egui::Color32) -> Ink {
        Ink(c.to_srgba_unmultiplied())
    }
}

/// A picture that can be drawn at any size
#[derive(Clone)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    full: Arc<Pixmap>,
    /// Smaller copies, each half as large as the one before
    smaller: Arc<Vec<Arc<Pixmap>>>,
}

impl Picture {
    pub fn decode(bytes: &[u8]) -> Option<Picture> {
        let image = image::load_from_memory(bytes).ok()?;
        let (width, height) = (image.width(), image.height());
        // (no side can be larger than this here)
        let image = if width.max(height) > 8000 { image.thumbnail(8000, 8000) } else { image };
        let mut rgba = image.into_rgba8();
        let full = pixmap(&rgba);
        // Shrinking a photo to a twentieth in one go leaves out most of it.
        let mut smaller = Vec::new();
        while rgba.width() > 64 && rgba.height() > 64 {
            rgba = image::imageops::thumbnail(&rgba, rgba.width() / 2, rgba.height() / 2);
            smaller.push(pixmap(&rgba));
        }
        Some(Picture { width, height, full, smaller: Arc::new(smaller) })
    }
    /// One that was painted here
    pub fn from_pixmap(map: Pixmap) -> Picture {
        Picture { width: u32::from(map.width()), height: u32::from(map.height()), full: Arc::new(map), smaller: Arc::new(Vec::new()) }
    }
    fn for_width(&self, pixels: f64) -> &Arc<Pixmap> {
        let enough = |p: &&Arc<Pixmap>| f64::from(p.width()) >= pixels;
        self.smaller.iter().rev().find(enough).unwrap_or(&self.full)
    }
}

/// The pictures of a file, once they were needed
#[derive(Default)]
pub struct Pictures {
    known: std::collections::HashMap<String, Option<Picture>>,
}

impl Pictures {
    pub fn get(&mut self, key: &str, read: &dyn Fn(&str) -> Option<Vec<u8>>) -> Option<&Picture> {
        if !self.known.contains_key(key) {
            self.known.insert(key.to_string(), read(key).and_then(|b| Picture::decode(&b)));
        }
        self.known.get(key)?.as_ref()
    }
}

fn pixmap(image: &image::RgbaImage) -> Arc<Pixmap> {
    let mut data = image.as_raw().clone();
    data.shrink_to_fit();
    Arc::new(Pixmap::from_parts(data, image.width() as u16, image.height() as u16, PixelMetadata::new(vello_cpu::peniko::ImageAlphaType::Alpha, true)))
}

pub struct Canvas<'a> {
    pub scene: &'a mut RenderContext,
    pub resources: &'a mut Resources,
    /// Pixels for each point of the interface
    pub scale: f64,
    /// From the units in use to pixels
    place: Affine,
}

impl<'a> Canvas<'a> {
    pub fn new(scene: &'a mut RenderContext, resources: &'a mut Resources, scale: f64) -> Self {
        Canvas { scene, resources, scale, place: Affine::scale(scale) }
    }

    /// Draws in other units: `origin` is where their zero is, and `zoom` how large they are
    pub fn placed<R>(&mut self, origin: Pos2, zoom: f32, draw: impl FnOnce(&mut Self) -> R) -> R {
        // whole pixels, so that all lines are equally sharp
        let origin = self.place * kurbo::Point::new(origin.x as f64, origin.y as f64);
        let k = self.zoom() * zoom as f64;
        let place = Affine::new([k, 0.0, 0.0, k, origin.x.round(), origin.y.round()]);
        self.with(place, draw)
    }
    /// Draws moved, turned or stretched
    pub fn transformed<R>(&mut self, transform: Affine, draw: impl FnOnce(&mut Self) -> R) -> R {
        self.with(self.place * transform, draw)
    }
    fn with<R>(&mut self, place: Affine, draw: impl FnOnce(&mut Self) -> R) -> R {
        let before = std::mem::replace(&mut self.place, place);
        let result = draw(self);
        self.place = before;
        result
    }
    /// Pixels for each of the units in use
    pub fn zoom(&self) -> f64 {
        let [a, b, ..] = self.place.as_coeffs();
        a.hypot(b)
    }
    fn is_upright(&self) -> bool {
        let [a, b, c, d, ..] = self.place.as_coeffs();
        b == 0.0 && c == 0.0 && a > 0.0 && d > 0.0
    }
    /// A box with its edges on whole pixels, at least one pixel wide and high
    fn pixels(&self, r: Rect) -> kurbo::Rect {
        let p = self.place.transform_rect_bbox(rect(r));
        let (x0, y0) = (p.x0.round(), p.y0.round());
        kurbo::Rect::new(x0, y0, p.x1.round().max(x0 + 1.0), p.y1.round().max(y0 + 1.0))
    }

    /// A box on whole pixels, for the scene itself
    pub fn pixel_box(&self, r: Rect) -> kurbo::Rect {
        self.pixels(r)
    }
    pub fn fill(&mut self, r: Rect, color: Ink) {
        if color.is_none() || r.width() <= 0.0 || r.height() <= 0.0 {
            return;
        }
        self.scene.set_paint(color.color());
        if self.is_upright() {
            let r = self.pixels(r);
            self.scene.reset_transform();
            self.scene.fill_rect(&r);
        } else {
            self.scene.set_transform(self.place);
            self.scene.fill_rect(&rect(r));
        }
    }
    /// A line along an edge, `width` pixels wide and inside of what is left or above of it
    pub fn line(&mut self, from: Pos2, to: Pos2, pixels: f64, color: Ink) {
        let (a, b) = (self.place * point(from), self.place * point(to));
        self.scene.set_paint(color.color());
        if self.is_upright() && (from.x == to.x || from.y == to.y) {
            let w = pixels.round().max(1.0);
            let before = (w / 2.0).floor();
            let (x0, y0) = (a.x.min(b.x).round(), a.y.min(b.y).round());
            let (x1, y1) = (a.x.max(b.x).round(), a.y.max(b.y).round());
            let line = if from.x == to.x {
                kurbo::Rect::new(x0 - before, y0, x0 - before + w, y1)
            } else {
                kurbo::Rect::new(x0, y0 - before, x1, y0 - before + w)
            };
            self.scene.reset_transform();
            self.scene.fill_rect(&line);
        } else {
            self.scene.reset_transform();
            self.scene.set_stroke(Stroke::new(pixels));
            self.scene.stroke_path(&kurbo::Line::new(a, b).to_path(0.1));
        }
    }
    /// The outline of a box, on the inside of its edge
    pub fn frame(&mut self, r: Rect, pixels: f64, color: Ink) {
        let p = self.pixels(r);
        let w = pixels.round().max(1.0);
        self.scene.set_paint(color.color());
        self.scene.reset_transform();
        for side in [
            kurbo::Rect::new(p.x0, p.y0, p.x1, p.y0 + w),
            kurbo::Rect::new(p.x0, p.y1 - w, p.x1, p.y1),
            kurbo::Rect::new(p.x0, p.y0 + w, p.x0 + w, p.y1 - w),
            kurbo::Rect::new(p.x1 - w, p.y0 + w, p.x1, p.y1 - w),
        ] {
            self.scene.fill_rect(&side);
        }
    }
    pub fn fill_path(&mut self, path: &BezPath, color: Ink) {
        if !color.is_none() {
            self.fill_path_with(path, color.color());
        }
    }
    /// A soft shadow under a box
    pub fn shadow(&mut self, r: Rect, blur: f32, color: Ink) {
        let p = self.pixels(r);
        self.scene.set_paint(color.color());
        self.scene.reset_transform();
        let down = (2.0 * self.scale).round();
        self.scene.fill_blurred_rounded_rect(&kurbo::Rect::new(p.x0, p.y0 + down, p.x1, p.y1 + down), 0.0, blur / 2.0 * self.scale as f32);
    }
    /// Fills with a gradient or a picture
    pub fn fill_path_with(&mut self, path: &BezPath, paint: impl Into<vello_cpu::PaintType>) {
        self.scene.set_paint(paint);
        self.scene.set_transform(self.place);
        self.scene.fill_path(path);
    }
    pub fn stroke_path(&mut self, path: &BezPath, stroke: Stroke, color: Ink) {
        if !color.is_none() {
            self.scene.set_paint(color.color());
            self.scene.set_transform(self.place);
            self.scene.set_stroke(stroke);
            self.scene.stroke_path(path);
        }
    }
    pub fn image(&mut self, r: Rect, picture: &Picture) {
        self.image_part(r, picture, Rect::from_min_size(Pos2::ZERO, Vec2::splat(1.0)));
    }
    /// A part of a picture, given in shares of its width and height, that fills the box
    pub fn image_part(&mut self, r: Rect, picture: &Picture, part: Rect) {
        if r.width() <= 0.0 || r.height() <= 0.0 || part.width() <= 0.0 || part.height() <= 0.0 {
            return;
        }
        let whole = f64::from(r.width() / part.width());
        let pixmap = picture.for_width(whole * self.zoom());
        let (w, h) = (f64::from(pixmap.width()), f64::from(pixmap.height()));
        let sx = whole / w;
        let sy = f64::from(r.height() / part.height()) / h;
        let x = f64::from(r.min.x) - f64::from(part.min.x) * w * sx;
        let y = f64::from(r.min.y) - f64::from(part.min.y) * h * sy;
        self.scene.set_paint(Image {
            image: ImageSource::Pixmap(pixmap.clone()),
            sampler: vello_cpu::peniko::ImageSampler::default(),
        });
        self.scene.set_paint_transform(Affine::new([sx, 0.0, 0.0, sy, x, y]));
        self.scene.set_transform(self.place);
        self.scene.fill_rect(&rect(r));
        self.scene.reset_paint_transform();
    }
    /// Draws only within a box
    pub fn clip<R>(&mut self, r: Rect, draw: impl FnOnce(&mut Self) -> R) -> R {
        if self.is_upright() {
            let p = self.pixels(r);
            self.scene.reset_transform();
            self.scene.push_clip_rect(&p);
        } else {
            self.scene.set_transform(self.place);
            self.scene.push_clip_path(&rect(r).to_path(0.1));
        }
        let result = draw(self);
        self.scene.pop_clip();
        result
    }
    /// Draws only within an outline
    pub fn clip_path<R>(&mut self, path: &BezPath, draw: impl FnOnce(&mut Self) -> R) -> R {
        self.scene.set_transform(self.place);
        self.scene.push_clip_path(path);
        let result = draw(self);
        self.scene.pop_clip();
        result
    }
    /// The part of the picture that is seen, in the units in use
    pub fn visible(&self) -> Rect {
        let all = kurbo::Rect::new(0.0, 0.0, f64::from(self.scene.width()), f64::from(self.scene.height()));
        let r = self.place.inverse().transform_rect_bbox(all);
        Rect::from_min_max(Pos2::new(r.x0 as f32, r.y0 as f32), Pos2::new(r.x1 as f32, r.y1 as f32))
    }

    /// Letters of one font and size, each at its place and turned by itself
    pub fn glyphs<B: parley::Brush>(&mut self, run: &parley::Run<'_, B>, glyphs: impl Iterator<Item = vello_cpu::Glyph> + Clone, color: Ink, turn: Option<Affine>) {
        self.scene.set_paint(color.color());
        self.scene.set_transform(self.place);
        let coords: Vec<i16> = run.normalized_coords().iter().map(|c| c.to_bits()).collect();
        let synthesis = run.synthesis();
        let mut draw = self
            .scene
            .glyph_run(self.resources, run.font())
            .font_size(run.font_size())
            .hint(true)
            .normalized_coords(&coords)
            .atlas_cache(true);
        let skew = synthesis.skew().map(|angle| Affine::skew(f64::from(angle).to_radians().tan(), 0.0));
        if skew.is_some() || turn.is_some() {
            draw = draw.glyph_transform(turn.unwrap_or(Affine::IDENTITY) * skew.unwrap_or(Affine::IDENTITY));
        }
        if synthesis.embolden() {
            let by = f64::from(run.font_size()) / 40.0;
            draw = draw.font_embolden(glifo::FontEmbolden::new(kurbo::Diagonal2::new(by, by)));
        }
        let _ = draw.fill_glyphs(glyphs);
    }
}

pub fn point(p: Pos2) -> kurbo::Point {
    kurbo::Point::new(f64::from(p.x), f64::from(p.y))
}
pub fn rect(r: Rect) -> kurbo::Rect {
    kurbo::Rect::new(f64::from(r.min.x), f64::from(r.min.y), f64::from(r.max.x), f64::from(r.max.y))
}
