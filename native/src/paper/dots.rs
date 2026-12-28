//! A page as dots, for printers: the way for pages on which things show through each other.

use super::pdf::letter_place;
use crate::canvas::{Letters, Paper, Picture, outline};
use egui::Vec2;
use vello_cpu::kurbo::{Affine, BezPath, Diagonal2, Rect, Shape, Stroke};
use vello_cpu::peniko::{Brush, ImageSampler};
use vello_cpu::{Image, ImageSource, PaintType, Pixmap, RenderContext, Resources};

pub struct Dots {
    scene: RenderContext,
    resources: Resources,
    size: [u16; 2],
    scale: Affine,
    /// What `end` ends: a clip or not
    clips: Vec<bool>,
}

impl Dots {
    /// `scale` is the number of dots for each point.
    pub fn new(size: Vec2, scale: f64) -> Dots {
        let size = [size.x, size.y].map(|v| (f64::from(v) * scale).round().clamp(1.0, 60000.0) as u16);
        Dots { scene: RenderContext::new(size[0], size[1]), resources: Resources::new(), size, scale: Affine::scale(scale), clips: Vec::new() }
    }
    /// Its width, its height, and its dots as red, green, blue and alpha
    pub fn finish(mut self) -> (u16, u16, Vec<u8>) {
        self.scene.flush();
        let mut map = Pixmap::new(self.size[0], self.size[1]);
        self.scene.render(&mut map, &mut self.resources);
        let data = map.data().iter().flat_map(|p| [p.r, p.g, p.b, p.a].map(|c| c.saturating_add(255 - p.a))).collect();
        (self.size[0], self.size[1], data)
    }
}

impl Paper for Dots {
    fn fill(&mut self, path: &BezPath, place: Affine, paint: &PaintType) {
        self.scene.set_paint(paint.clone());
        self.scene.set_transform(self.scale * place);
        self.scene.fill_path(path);
    }
    fn letters(&mut self, l: &Letters, place: Affine) {
        self.scene.set_paint(l.color.color());
        self.scene.set_transform(self.scale * place);
        let turn = l.turn.unwrap_or(Affine::IDENTITY) * Affine::skew(-l.lean.to_radians().tan(), 0.0);
        let mut draw = self.scene.glyph_run(&mut self.resources, l.font).font_size(l.size).normalized_coords(l.coords).glyph_transform(turn);
        if l.bolder > 0.0 {
            draw = draw.font_embolden(glifo::FontEmbolden::new(Diagonal2::new(l.bolder, l.bolder)));
        }
        let _ = draw.fill_glyphs(l.glyphs.iter().copied());
    }
    fn image(&mut self, picture: &Picture, place: Affine) {
        let place = self.scale * place;
        let [a, b, ..] = place.as_coeffs();
        let map = picture.for_width(a.hypot(b));
        self.scene.set_paint(Image { image: ImageSource::Pixmap(map.clone()), sampler: ImageSampler::default() });
        self.scene.set_paint_transform(Affine::scale_non_uniform(1.0 / f64::from(map.width()), 1.0 / f64::from(map.height())));
        self.scene.set_transform(place);
        self.scene.fill_rect(&Rect::new(0.0, 0.0, 1.0, 1.0));
        self.scene.reset_paint_transform();
    }
    fn clip(&mut self, path: &BezPath, place: Affine) {
        self.clips.push(true);
        self.scene.set_transform(self.scale * place);
        self.scene.push_clip_path(path);
    }
    fn fade(&mut self, how: f32) {
        self.clips.push(false);
        self.scene.push_opacity_layer(how);
    }
    fn end(&mut self) {
        match self.clips.pop() {
            Some(true) => self.scene.pop_clip(),
            Some(false) => self.scene.pop_layer(),
            None => {}
        }
    }
}

/// Finds out whether things on a page show through each other.
#[derive(Default)]
pub struct Check {
    painted: Vec<Rect>,
    clips: Vec<Option<Rect>>,
    faded: usize,
    kinds: Vec<bool>,
    /// They do.
    pub mixed: bool,
}

impl Check {
    fn paint(&mut self, bounds: Rect, clear: bool, white: bool) {
        let bounds = self.clips.iter().flatten().fold(bounds, |b, c| b.intersect(*c));
        if self.mixed || bounds.width() <= 0.0 || bounds.height() <= 0.0 {
            return;
        }
        let over = |p: &Rect| {
            let both = p.intersect(bounds);
            // (things that only touch each other do not count)
            both.width() > 0.2 && both.height() > 0.2
        };
        if (clear || self.faded > 0) && self.painted.iter().any(over) {
            self.mixed = true;
        }
        // white on white is nothing; on something else it hides that, or it does not matter
        if !white {
            self.painted.push(bounds);
        }
    }
}

impl Paper for Check {
    fn fill(&mut self, path: &BezPath, place: Affine, paint: &PaintType) {
        let (clear, white) = match paint {
            Brush::Solid(c) => {
                let [r, g, b, a] = c.to_rgba8().to_u8_array();
                (a < 255, [r, g, b] == [255; 3])
            }
            Brush::Gradient(g) => (g.stops.iter().any(|s| s.color.components[3] < 0.998), false),
            Brush::Image(_) => (true, false),
        };
        self.paint((place * path.clone()).bounding_box(), clear, white);
    }
    fn letters(&mut self, l: &Letters, place: Affine) {
        let em = f64::from(l.size);
        for g in l.glyphs {
            let corner = letter_place(l, g, place);
            self.paint(corner.transform_rect_bbox(Rect::new(0.0, -0.75 * em, 0.6 * em, 0.0)), l.color.0[3] < 255, l.color.0[..3] == [255; 3]);
        }
    }
    fn image(&mut self, picture: &Picture, place: Affine) {
        self.paint(place.transform_rect_bbox(Rect::new(0.0, 0.0, 1.0, 1.0)), picture.is_clear(), false);
    }
    fn clip(&mut self, path: &BezPath, place: Affine) {
        self.kinds.push(true);
        self.clips.push(Some((place * path.clone()).bounding_box()));
    }
    fn fade(&mut self, how: f32) {
        self.kinds.push(false);
        self.clips.push(None);
        self.faded += usize::from(how < 1.0);
    }
    fn end(&mut self) {
        self.clips.pop();
        if self.kinds.pop() == Some(false) {
            self.faded = self.faded.saturating_sub(1);
        }
    }
}

/// The part of an outline that is seen when it is only made bold
pub fn bolder(path: BezPath, by: f64) -> BezPath {
    let mut path = path;
    if by > 0.0 && !path.is_empty() {
        path.extend(outline(&path, &Stroke::new(by)));
    }
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::{Canvas, Ink};
    use egui::{pos2, vec2};

    fn mixed(draw: impl FnOnce(&mut Canvas)) -> bool {
        let mut check = Check::default();
        draw(&mut Canvas::on_paper(&mut check));
        check.mixed
    }

    #[test]
    fn finds_what_shows_through() {
        let r = |x: f32| egui::Rect::from_min_size(pos2(x, 10.0), vec2(20.0, 20.0));
        let half = Ink::rgb(0xff0000).alpha(100);
        assert!(!mixed(|c| c.fill(r(10.0), half)));
        assert!(!mixed(|c| {
            c.fill(r(10.0), Ink::BLACK);
            c.fill(r(30.0), half);
        }));
        assert!(mixed(|c| {
            c.fill(r(10.0), Ink::BLACK);
            c.fill(r(25.0), half);
        }));
        // only within a clip that leaves out what is under it
        assert!(!mixed(|c| {
            c.fill(r(10.0), Ink::BLACK);
            c.clip(r(30.0), |c| c.fill(r(25.0), half));
        }));
        assert!(mixed(|c| {
            c.fill(r(10.0), Ink::BLACK);
            c.begin_fade(0.5);
            c.fill(r(10.0), Ink::BLACK);
            c.end_fade();
        }));
    }

    #[test]
    fn paints_dots() {
        let mut dots = Dots::new(vec2(10.0, 10.0), 2.0);
        Canvas::on_paper(&mut dots).fill(egui::Rect::from_min_size(pos2(5.0, 0.0), vec2(5.0, 10.0)), Ink::rgb(0x336699));
        let (w, h, data) = dots.finish();
        assert_eq!((w, h, data.len()), (20, 20, 1600));
        assert_eq!((&data[0..4], &data[19 * 4..20 * 4]), (&[255u8, 255, 255, 255][..], &[0x33, 0x66, 0x99, 255][..]));
    }
}
