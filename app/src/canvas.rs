//! What everything but the toolbars is drawn on.

use egui::{Pos2, Rect, Vec2};
use std::sync::Arc;
use vello_cpu::color::{AlphaColor, Srgb};
use vello_cpu::kurbo::{self, Affine, BezPath, Shape as _, Stroke};
use vello_cpu::{Glyph, Image, ImageSource, PaintType, PixelMetadata, Pixmap, RenderContext, Resources};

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
    /// The file, if it is a photo: a PDF takes it as it is
    jpeg: Option<Arc<Vec<u8>>>,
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
        let jpeg = matches!(image::guess_format(bytes), Ok(image::ImageFormat::Jpeg)).then(|| Arc::new(bytes.to_vec()));
        Some(Picture { width, height, full, smaller: Arc::new(smaller), jpeg })
    }
    /// One that was painted here
    pub fn from_pixmap(map: Pixmap) -> Picture {
        Picture { width: u32::from(map.width()), height: u32::from(map.height()), full: Arc::new(map), smaller: Arc::new(Vec::new()), jpeg: None }
    }
    /// The same for all copies of one picture
    pub fn id(&self) -> usize {
        Arc::as_ptr(&self.full) as usize
    }
    pub fn jpeg(&self) -> Option<&[u8]> {
        self.jpeg.as_ref().map(|j| j.as_slice())
    }
    /// Its dots as red, green, blue and alpha, enough of them for so many across
    pub fn dots(&self, across: f64) -> (u16, u16, Vec<u8>) {
        let map = self.for_width(across);
        let plain = |c: u8, a: u8| if a == 0 { 0 } else { (u32::from(c) * 255 / u32::from(a)).min(255) as u8 };
        let data = map.data().iter().flat_map(|p| [plain(p.r, p.a), plain(p.g, p.a), plain(p.b, p.a), p.a]).collect();
        (map.width(), map.height(), data)
    }
    /// Can something be seen through parts of it?
    pub fn is_clear(&self) -> bool {
        self.jpeg.is_none() && self.full.data().iter().any(|p| p.a < 250)
    }
    pub(crate) fn for_width(&self, pixels: f64) -> &Arc<Pixmap> {
        let enough = |p: &&Arc<Pixmap>| f64::from(p.width()) >= pixels;
        self.smaller.iter().rev().find(enough).unwrap_or(&self.full)
    }
}

/// Phones save photos the way they were held, with a note on how to turn them that Office
/// takes no notice of. Such a photo is turned for good before it goes into a document.
pub fn upright(bytes: &[u8]) -> std::borrow::Cow<'_, [u8]> {
    let turned = || {
        let mut from = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_decoder().ok()?;
        let how = image::ImageDecoder::orientation(&mut from).ok().filter(|o| *o != image::metadata::Orientation::NoTransforms)?;
        let mut picture = image::DynamicImage::from_decoder(from).ok()?;
        picture.apply_orientation(how);
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 92).encode_image(&picture.into_rgb8()).ok()?;
        Some(out)
    };
    match image::guess_format(bytes) {
        Ok(image::ImageFormat::Jpeg) => turned().map_or(bytes.into(), Into::into),
        _ => bytes.into(),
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
    to: To<'a>,
    /// Pixels for each point of the interface
    pub scale: f64,
    /// From the units in use to pixels
    place: Affine,
}

enum To<'a> {
    Screen { scene: &'a mut RenderContext, resources: &'a mut Resources },
    Paper(&'a mut dyn Paper),
}

/// Letters of one font and size, each at its place
pub struct Letters<'r> {
    pub font: &'r parley::FontData,
    pub size: f32,
    /// The place on the axes of a variable font
    pub coords: &'r [i16],
    pub glyphs: &'r [Glyph],
    /// Leans to the right by so many degrees, for fonts without slanted letters
    pub lean: f64,
    /// Turned by itself, for upright text in columns
    pub turn: Option<Affine>,
    /// Made bold by so much, for fonts without bold letters
    pub bolder: f64,
    pub color: Ink,
}

/// Something pages are printed on or written to. `place` always leads to the sheet, in
/// points with zero at its top left corner.
pub trait Paper {
    fn fill(&mut self, path: &BezPath, place: Affine, paint: &PaintType);
    fn letters(&mut self, letters: &Letters, place: Affine);
    /// `place` leads from a square with sides of 1
    fn image(&mut self, picture: &Picture, place: Affine);
    /// Draws only within an outline, until `end`
    fn clip(&mut self, path: &BezPath, place: Affine);
    /// Draws so that what is under it shows through, until `end`
    fn fade(&mut self, how: f32);
    fn end(&mut self);
}

const FINE: f64 = 0.05;

impl<'a> Canvas<'a> {
    pub fn new(scene: &'a mut RenderContext, resources: &'a mut Resources, scale: f64) -> Self {
        Canvas { to: To::Screen { scene, resources }, scale, place: Affine::scale(scale) }
    }
    /// For paper: units are points
    pub fn on_paper(paper: &'a mut dyn Paper) -> Self {
        Canvas { to: To::Paper(paper), scale: 1.0, place: Affine::IDENTITY }
    }
    /// Lines do not have to be as wide as a dot of a screen
    pub fn is_paper(&self) -> bool {
        matches!(self.to, To::Paper(_))
    }

    /// Draws in other units: `origin` is where their zero is, and `zoom` how large they are
    pub fn placed<R>(&mut self, origin: Pos2, zoom: f32, draw: impl FnOnce(&mut Self) -> R) -> R {
        // whole pixels, so that all lines are equally sharp
        let mut origin = self.place * point(origin);
        if !self.is_paper() {
            origin = origin.round();
        }
        let k = self.zoom() * zoom as f64;
        let place = Affine::new([k, 0.0, 0.0, k, origin.x, origin.y]);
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

    pub fn fill(&mut self, r: Rect, color: Ink) {
        if color.is_none() || r.width() <= 0.0 || r.height() <= 0.0 {
            return;
        }
        let (upright, pixels) = (self.is_upright(), self.pixels(r));
        match &mut self.to {
            To::Paper(paper) => paper.fill(&rect(r).to_path(FINE), self.place, &color.color().into()),
            To::Screen { scene, .. } => {
                scene.set_paint(color.color());
                if upright {
                    scene.reset_transform();
                    scene.fill_rect(&pixels);
                } else {
                    scene.set_transform(self.place);
                    scene.fill_rect(&rect(r));
                }
            }
        }
    }
    /// A line along an edge, `width` pixels wide and inside of what is left or above of it
    pub fn line(&mut self, from: Pos2, to: Pos2, pixels: f64, color: Ink) {
        let upright = self.is_upright();
        let (a, b) = (self.place * point(from), self.place * point(to));
        match &mut self.to {
            To::Paper(paper) => {
                // (as a box if it can be one: printers draw that well however thin it is)
                let path = if a.x == b.x || a.y == b.y {
                    kurbo::Rect::from_points(a, b).inflate(pixels / 2.0, pixels / 2.0).to_path(FINE)
                } else {
                    outline(&kurbo::Line::new(a, b).to_path(FINE), &Stroke::new(pixels).with_caps(kurbo::Cap::Square))
                };
                paper.fill(&path, Affine::IDENTITY, &color.color().into());
            }
            To::Screen { scene, .. } => {
                scene.set_paint(color.color());
                scene.reset_transform();
                if upright && (from.x == to.x || from.y == to.y) {
                    let w = pixels.round().max(1.0);
                    let before = (w / 2.0).floor();
                    let (x0, y0) = (a.x.min(b.x).round(), a.y.min(b.y).round());
                    let (x1, y1) = (a.x.max(b.x).round(), a.y.max(b.y).round());
                    let line = if from.x == to.x { kurbo::Rect::new(x0 - before, y0, x0 - before + w, y1) } else { kurbo::Rect::new(x0, y0 - before, x1, y0 - before + w) };
                    scene.fill_rect(&line);
                } else {
                    scene.set_stroke(Stroke::new(pixels));
                    scene.stroke_path(&kurbo::Line::new(a, b).to_path(0.1));
                }
            }
        }
    }
    /// The outline of a box, on the inside of its edge
    pub fn frame(&mut self, r: Rect, pixels: f64, color: Ink) {
        let p = self.pixels(r);
        let w = pixels.round().max(1.0);
        for side in [
            kurbo::Rect::new(p.x0, p.y0, p.x1, p.y0 + w),
            kurbo::Rect::new(p.x0, p.y1 - w, p.x1, p.y1),
            kurbo::Rect::new(p.x0, p.y0 + w, p.x0 + w, p.y1 - w),
            kurbo::Rect::new(p.x1 - w, p.y0 + w, p.x1, p.y1 - w),
        ] {
            match &mut self.to {
                To::Paper(paper) => paper.fill(&side.to_path(FINE), Affine::IDENTITY, &color.color().into()),
                To::Screen { scene, .. } => {
                    scene.set_paint(color.color());
                    scene.reset_transform();
                    scene.fill_rect(&side);
                }
            }
        }
    }
    pub fn fill_path(&mut self, path: &BezPath, color: Ink) {
        if !color.is_none() {
            self.fill_path_with(path, color.color());
        }
    }
    /// A soft shadow under a box (on the screen only)
    pub fn shadow(&mut self, r: Rect, blur: f32, color: Ink) {
        let p = self.pixels(r);
        let down = (2.0 * self.scale).round();
        let scale = self.scale as f32;
        if let To::Screen { scene, .. } = &mut self.to {
            scene.set_paint(color.color());
            scene.reset_transform();
            scene.fill_blurred_rounded_rect(&kurbo::Rect::new(p.x0, p.y0 + down, p.x1, p.y1 + down), 0.0, blur / 2.0 * scale);
        }
    }
    /// Fills with a gradient or a picture
    pub fn fill_path_with(&mut self, path: &BezPath, paint: impl Into<PaintType>) {
        match &mut self.to {
            To::Paper(paper) => paper.fill(path, self.place, &paint.into()),
            To::Screen { scene, .. } => {
                scene.set_paint(paint);
                scene.set_transform(self.place);
                scene.fill_path(path);
            }
        }
    }
    pub fn stroke_path(&mut self, path: &BezPath, stroke: Stroke, color: Ink) {
        if color.is_none() {
            return;
        }
        match &mut self.to {
            To::Paper(paper) => paper.fill(&outline(path, &stroke), self.place, &color.color().into()),
            To::Screen { scene, .. } => {
                scene.set_paint(color.color());
                scene.set_transform(self.place);
                scene.set_stroke(stroke);
                scene.stroke_path(path);
            }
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
        // the whole picture, of which the box shows a part
        let (w, h) = (f64::from(r.width() / part.width()), f64::from(r.height() / part.height()));
        let (x, y) = (f64::from(r.min.x) - f64::from(part.min.x) * w, f64::from(r.min.y) - f64::from(part.min.y) * h);
        let zoom = self.zoom();
        match &mut self.to {
            To::Paper(paper) => {
                let cut = part != Rect::from_min_size(Pos2::ZERO, Vec2::splat(1.0));
                if cut {
                    paper.clip(&rect(r).to_path(FINE), self.place);
                }
                paper.image(picture, self.place * Affine::new([w, 0.0, 0.0, h, x, y]));
                if cut {
                    paper.end();
                }
            }
            To::Screen { scene, .. } => {
                let pixmap = picture.for_width(w * zoom);
                let (sx, sy) = (w / f64::from(pixmap.width()), h / f64::from(pixmap.height()));
                scene.set_paint(Image { image: ImageSource::Pixmap(pixmap.clone()), sampler: vello_cpu::peniko::ImageSampler::default() });
                scene.set_paint_transform(Affine::new([sx, 0.0, 0.0, sy, x, y]));
                scene.set_transform(self.place);
                scene.fill_rect(&rect(r));
                scene.reset_paint_transform();
            }
        }
    }
    /// Draws only within a box
    pub fn clip<R>(&mut self, r: Rect, draw: impl FnOnce(&mut Self) -> R) -> R {
        self.begin_clip(r);
        let result = draw(self);
        self.end_clip();
        result
    }
    /// The same, until `end_clip`
    pub fn begin_clip(&mut self, r: Rect) {
        let (upright, pixels) = (self.is_upright(), self.pixels(r));
        match &mut self.to {
            To::Paper(paper) => paper.clip(&rect(r).to_path(FINE), self.place),
            To::Screen { scene, .. } => {
                if upright {
                    scene.reset_transform();
                    scene.push_clip_rect(&pixels);
                } else {
                    scene.set_transform(self.place);
                    scene.push_clip_path(&rect(r).to_path(0.1));
                }
            }
        }
    }
    /// Draws only within an outline
    pub fn clip_path<R>(&mut self, path: &BezPath, draw: impl FnOnce(&mut Self) -> R) -> R {
        match &mut self.to {
            To::Paper(paper) => paper.clip(path, self.place),
            To::Screen { scene, .. } => {
                scene.set_transform(self.place);
                scene.push_clip_path(path);
            }
        }
        let result = draw(self);
        self.end_clip();
        result
    }
    pub fn end_clip(&mut self) {
        match &mut self.to {
            To::Paper(paper) => paper.end(),
            To::Screen { scene, .. } => scene.pop_clip(),
        }
    }
    /// Draws so that what is under it shows through, until `end_fade`
    pub fn begin_fade(&mut self, how: f32) {
        match &mut self.to {
            To::Paper(paper) => paper.fade(how),
            To::Screen { scene, .. } => scene.push_opacity_layer(how),
        }
    }
    pub fn end_fade(&mut self) {
        match &mut self.to {
            To::Paper(paper) => paper.end(),
            To::Screen { scene, .. } => scene.pop_layer(),
        }
    }
    /// Paints a picture by itself, of so many pixels
    pub fn picture(&mut self, width: u16, height: u16, scale: f64, draw: impl FnOnce(&mut Canvas)) -> Picture {
        let mut own = Resources::new();
        let resources = match &mut self.to {
            // (it has the letters already that are on the screen)
            To::Screen { resources, .. } => &mut **resources,
            To::Paper(_) => &mut own,
        };
        let mut scene = RenderContext::new(width, height);
        draw(&mut Canvas::new(&mut scene, resources, scale));
        scene.flush();
        let mut map = Pixmap::new(width, height);
        scene.render(&mut map, resources);
        Picture::from_pixmap(map)
    }
    /// The part of the picture that is seen, in the units in use
    pub fn visible(&self) -> Rect {
        let To::Screen { scene, .. } = &self.to else { return Rect::EVERYTHING };
        let all = kurbo::Rect::new(0.0, 0.0, f64::from(scene.width()), f64::from(scene.height()));
        let r = self.place.inverse().transform_rect_bbox(all);
        Rect::from_min_max(Pos2::new(r.x0 as f32, r.y0 as f32), Pos2::new(r.x1 as f32, r.y1 as f32))
    }

    /// Letters of one font and size, each at its place and turned by itself
    pub fn glyphs<B: parley::Brush>(&mut self, run: &parley::Run<'_, B>, glyphs: impl Iterator<Item = Glyph> + Clone, color: Ink, turn: Option<Affine>) {
        let coords: Vec<i16> = run.normalized_coords().iter().map(|c| c.to_bits()).collect();
        let synthesis = run.synthesis();
        let lean = synthesis.skew().map(f64::from);
        let bolder = if synthesis.embolden() { f64::from(run.font_size()) / 40.0 } else { 0.0 };
        match &mut self.to {
            To::Paper(paper) => {
                let glyphs: Vec<Glyph> = glyphs.collect();
                paper.letters(&Letters { font: run.font(), size: run.font_size(), coords: &coords, glyphs: &glyphs, lean: lean.unwrap_or(0.0), turn, bolder, color }, self.place);
            }
            To::Screen { scene, resources } => {
                scene.set_paint(color.color());
                scene.set_transform(self.place);
                let mut draw = scene.glyph_run(resources, run.font()).font_size(run.font_size()).hint(true).normalized_coords(&coords).atlas_cache(true);
                // (what is above the line goes to the right: y points down)
                let skew = lean.map(|angle| Affine::skew(-angle.to_radians().tan(), 0.0));
                if skew.is_some() || turn.is_some() {
                    draw = draw.glyph_transform(turn.unwrap_or(Affine::IDENTITY) * skew.unwrap_or(Affine::IDENTITY));
                }
                if bolder > 0.0 {
                    draw = draw.font_embolden(glifo::FontEmbolden::new(kurbo::Diagonal2::new(bolder, bolder)));
                }
                let _ = draw.fill_glyphs(glyphs);
            }
        }
    }
}

/// The outline of a line that is drawn with some width
pub fn outline(path: &BezPath, stroke: &Stroke) -> BezPath {
    kurbo::stroke(path.iter(), stroke, &kurbo::StrokeOpts::default(), FINE)
}

/// Paints a picture that is not for the window: its width, its height, and its dots as
/// red, green, blue and alpha.
pub fn paint(width: u16, height: u16, scale: f64, draw: &mut dyn FnMut(&mut Canvas)) -> (u16, u16, Vec<u8>) {
    let (mut scene, mut resources) = (RenderContext::new(width, height), Resources::new());
    draw(&mut Canvas::new(&mut scene, &mut resources, scale));
    scene.flush();
    let mut map = Pixmap::new(width, height);
    scene.render(&mut map, &mut resources);
    let data = map.data().iter().flat_map(|p| [p.r, p.g, p.b, p.a]).collect();
    (width, height, data)
}

pub fn point(p: Pos2) -> kurbo::Point {
    kurbo::Point::new(f64::from(p.x), f64::from(p.y))
}
pub fn rect(r: Rect) -> kurbo::Rect {
    kurbo::Rect::new(f64::from(r.min.x), f64::from(r.min.y), f64::from(r.max.x), f64::from(r.max.y))
}
