//! Pages as a PDF file. Text stays text; of the fonts only the letters that are used go in.

use crate::canvas::{Letters, Paper, Picture, outline};
use egui::Vec2;
use skrifa::MetadataProvider;
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::raw::TableProvider;
use std::collections::HashMap;
use std::fmt::Write as _;
use subsetter::GlyphRemapper;
use vello_cpu::PaintType;
use vello_cpu::kurbo::{Affine, BezPath, PathEl, Point, Stroke};
use vello_cpu::peniko::{Brush, Gradient, GradientKind};

struct Font {
    data: parley::FontData,
    letters: GlyphRemapper,
    /// How wide each letter in it is, in thousandths of its size
    widths: Vec<f64>,
}

struct Drawn {
    /// (kept, so that nothing else gets its address)
    picture: Picture,
    wide: f64,
}

type Color = [u8; 4];

/// What a clip or a group remembers from before it
#[derive(Clone, Copy, PartialEq)]
struct State {
    fill: Option<Color>,
    alpha: f32,
}

pub struct Pdf {
    title: String,
    sizes: Vec<Vec2>,
    contents: Vec<Vec<u8>>,
    /// What is on the page that is open
    out: String,
    state: State,
    before: Vec<State>,
    fonts: Vec<Font>,
    font_of: HashMap<(u64, u32), Option<usize>>,
    pictures: Vec<Drawn>,
    picture_of: HashMap<usize, usize>,
    alphas: Vec<u8>,
    shades: Vec<String>,
}

/// A number, without zeros at the end
fn put(out: &mut String, v: f64, places: usize) {
    let v = if v.is_finite() { v } else { 0.0 };
    let from = out.len();
    let _ = write!(out, "{v:.places$}");
    if out[from..].contains('.') {
        out.truncate(out.trim_end_matches('0').trim_end_matches('.').len());
    }
    if &out[from..] == "-0" {
        out.truncate(from);
        out.push('0');
    }
    out.push(' ');
}
fn put_matrix(out: &mut String, m: Affine) {
    let c = m.as_coeffs();
    for v in &c[..4] {
        put(out, *v, 5);
    }
    put(out, c[4], 3);
    put(out, c[5], 3);
}
fn put_path(out: &mut String, path: &BezPath, place: Affine) {
    let mut at = Point::ZERO;
    let points = |out: &mut String, list: &[Point], what: &str| {
        for p in list {
            put(out, p.x, 3);
            put(out, p.y, 3);
        }
        out.push_str(what);
    };
    for e in path.elements() {
        match place * *e {
            PathEl::MoveTo(p) => {
                points(out, &[p], "m\n");
                at = p;
            }
            PathEl::LineTo(p) => {
                points(out, &[p], "l\n");
                at = p;
            }
            PathEl::QuadTo(c, p) => {
                points(out, &[at.lerp(c, 2.0 / 3.0), p.lerp(c, 2.0 / 3.0), p], "c\n");
                at = p;
            }
            PathEl::CurveTo(a, b, p) => {
                points(out, &[a, b, p], "c\n");
                at = p;
            }
            PathEl::ClosePath => out.push_str("h\n"),
        }
    }
}
fn put_color(out: &mut String, c: Color) {
    for v in &c[..3] {
        put(out, f64::from(*v) / 255.0, 3);
    }
}
fn color_of(c: &vello_cpu::peniko::color::DynamicColor) -> Color {
    c.to_alpha_color::<vello_cpu::color::Srgb>().to_rgba8().to_u8_array()
}
/// Text for the names in a PDF file
fn put_text(out: &mut String, text: &str) {
    out.push_str("<FEFF");
    for u in text.encode_utf16() {
        let _ = write!(out, "{u:04X}");
    }
    out.push('>');
}

/// The outline of a letter, with y pointing down
pub fn letter_path(font: &parley::FontData, glyph: u32, size: f32, coords: &[i16]) -> BezPath {
    struct Pen(BezPath);
    impl OutlinePen for Pen {
        fn move_to(&mut self, x: f32, y: f32) {
            self.0.move_to((f64::from(x), -f64::from(y)));
        }
        fn line_to(&mut self, x: f32, y: f32) {
            self.0.line_to((f64::from(x), -f64::from(y)));
        }
        fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
            self.0.quad_to((f64::from(cx), -f64::from(cy)), (f64::from(x), -f64::from(y)));
        }
        fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
            self.0.curve_to((f64::from(ax), -f64::from(ay)), (f64::from(bx), -f64::from(by)), (f64::from(x), -f64::from(y)));
        }
        fn close(&mut self) {
            self.0.close_path();
        }
    }
    let mut pen = Pen(BezPath::new());
    let coords: Vec<skrifa::instance::NormalizedCoord> = coords.iter().map(|c| skrifa::instance::NormalizedCoord::from_bits(*c)).collect();
    if let Ok(f) = skrifa::FontRef::from_index(font.data.as_ref(), font.index) {
        if let Some(g) = f.outline_glyphs().get(skrifa::GlyphId::new(glyph)) {
            let how = DrawSettings::unhinted(skrifa::instance::Size::new(size), skrifa::instance::LocationRef::new(&coords));
            let _ = g.draw(how, &mut pen);
        }
    }
    pen.0
}

/// How the letters of a run get to the sheet: the place of the letter, its own turn, and
/// its slant, from a system with y pointing down
pub fn letter_place(l: &Letters, g: &vello_cpu::Glyph, place: Affine) -> Affine {
    place * Affine::translate((f64::from(g.x), f64::from(g.y))) * l.turn.unwrap_or(Affine::IDENTITY) * Affine::skew(-l.lean.to_radians().tan(), 0.0)
}

/// Letters that have colours of their own, such as emoji, as small pictures. Gives the
/// place of the picture on the sheet.
pub fn stamp(l: &Letters, g: &vello_cpu::Glyph, place: Affine) -> Option<(Picture, Affine)> {
    let font = skrifa::FontRef::from_index(l.font.data.as_ref(), l.font.index).ok()?;
    let id = skrifa::GlyphId::new(g.id);
    let own = font.color_glyphs().get(id).is_some() || font.bitmap_strikes().glyph_for_size(skrifa::instance::Size::new(l.size), id).is_some();
    if !own {
        return None;
    }
    // a field two sizes wide and high, with the letter in the middle
    let (dots, side) = (256.0, f64::from(l.size) * 2.0);
    let scale = dots / side;
    let one = vello_cpu::Glyph { x: l.size * 0.5, y: l.size * 1.4, ..*g };
    let (mut scene, mut resources) = (vello_cpu::RenderContext::new(dots as u16, dots as u16), vello_cpu::Resources::new());
    scene.set_transform(Affine::scale(scale));
    let _ = scene.glyph_run(&mut resources, l.font).font_size(l.size).normalized_coords(l.coords).fill_glyphs([one].into_iter());
    scene.flush();
    let mut map = vello_cpu::Pixmap::new(dots as u16, dots as u16);
    scene.render(&mut map, &mut resources);
    let corner = Affine::translate((f64::from(g.x - one.x), f64::from(g.y - one.y))) * Affine::scale(side);
    Some((Picture::from_pixmap(map), place * corner))
}

/// Has a font letters of its own colours?
pub fn has_colors(font: &parley::FontData) -> bool {
    skrifa::FontRef::from_index(font.data.as_ref(), font.index).is_ok_and(|f| [b"COLR", b"CBDT", b"sbix"].iter().any(|t| f.table_data(skrifa::Tag::new(t)).is_some()))
}

impl Pdf {
    pub fn new(title: &str) -> Pdf {
        Pdf {
            title: title.into(),
            sizes: Vec::new(),
            contents: Vec::new(),
            out: String::new(),
            state: State { fill: None, alpha: 1.0 },
            before: Vec::new(),
            fonts: Vec::new(),
            font_of: HashMap::new(),
            pictures: Vec::new(),
            picture_of: HashMap::new(),
            alphas: Vec::new(),
            shades: Vec::new(),
        }
    }
    /// Begins a page; its size is in points.
    pub fn begin(&mut self, size: Vec2) {
        self.sizes.push(size);
        self.out.clear();
        // y points down in everything that comes
        put_matrix(&mut self.out, Affine::new([1.0, 0.0, 0.0, -1.0, 0.0, f64::from(size.y)]));
        self.out.push_str("cm\n");
        self.state = State { fill: None, alpha: 1.0 };
        self.before.clear();
    }
    pub fn end_page(&mut self) {
        self.contents.push(deflate(self.out.as_bytes()));
        self.out.clear();
    }

    /// Everything that comes is that solid, as well as what it is drawn with.
    fn solid(&mut self, alpha: f32) {
        let a = (alpha.clamp(0.0, 1.0) * 255.0).round() as u8;
        if a == 255 && self.alphas.is_empty() {
            return;
        }
        let i = self.alphas.iter().position(|x| *x == a).unwrap_or_else(|| {
            self.alphas.push(a);
            self.alphas.len() - 1
        });
        let _ = write!(self.out, "/A{i} gs\n");
    }
    fn fill_with(&mut self, color: Color) {
        let with = Some(color);
        if self.state.fill != with {
            put_color(&mut self.out, color);
            self.out.push_str("rg\n");
            let solid = |c: Option<Color>| c.map_or(255, |c| c[3]);
            if solid(self.state.fill) != color[3] || self.state.alpha != 1.0 {
                self.solid(f32::from(color[3]) / 255.0 * self.state.alpha);
            }
            self.state.fill = with;
        }
    }

    fn font(&mut self, l: &Letters) -> Option<usize> {
        // (a variable font would have to be cut to one of its forms)
        if l.coords.iter().any(|c| *c != 0) {
            return None;
        }
        let key = (l.font.data.id(), l.font.index);
        if let Some(known) = self.font_of.get(&key) {
            return *known;
        }
        let font = skrifa::FontRef::from_index(l.font.data.as_ref(), l.font.index).ok();
        let usable = font.is_some_and(|f| {
            let outlines = [b"glyf", b"CFF "].iter().any(|t| f.table_data(skrifa::Tag::new(t)).is_some());
            // (some fonts say that they must not be put into files)
            let allowed = f.os2().map_or(true, |t| t.fs_type() & 0xf != 2);
            outlines && allowed
        });
        let i = usable.then(|| {
            self.fonts.push(Font { data: l.font.clone(), letters: GlyphRemapper::new(), widths: Vec::new() });
            self.fonts.len() - 1
        });
        self.font_of.insert(key, i);
        i
    }

    fn picture(&mut self, picture: &Picture, wide: f64) -> usize {
        let i = *self.picture_of.entry(picture.id()).or_insert_with(|| {
            self.pictures.push(Drawn { picture: picture.clone(), wide: 0.0 });
            self.pictures.len() - 1
        });
        self.pictures[i].wide = self.pictures[i].wide.max(wide);
        i
    }

    fn gradient(&mut self, g: &Gradient, path: &BezPath, place: Affine) {
        let stops: Vec<(f64, Color)> = g.stops.iter().map(|s| (f64::from(s.offset), color_of(&s.color))).collect();
        let Some(first) = stops.first().copied() else { return };
        let mut all = vec![(0.0, first.1)];
        for s in &stops {
            // (two at one place are a hard edge)
            all.push((s.0.max(all[all.len() - 1].0), s.1));
        }
        all.push((1.0, all[all.len() - 1].1));
        let mut shade = String::new();
        match g.kind {
            GradientKind::Linear(l) => {
                shade.push_str("/ShadingType 2 /Coords [");
                for v in [l.start.x, l.start.y, l.end.x, l.end.y] {
                    put(&mut shade, v, 3);
                }
            }
            GradientKind::Radial(r) => {
                shade.push_str("/ShadingType 3 /Coords [");
                for v in [r.start_center.x, r.start_center.y, f64::from(r.start_radius), r.end_center.x, r.end_center.y, f64::from(r.end_radius)] {
                    put(&mut shade, v, 3);
                }
            }
            GradientKind::Sweep(_) => {
                self.fill_with(first.1);
                put_path(&mut self.out, path, place);
                self.out.push_str("f\n");
                return;
            }
        }
        shade.push_str("] /Extend [true true] /ColorSpace /DeviceRGB /Function << /FunctionType 3 /Domain [0 1] /Functions [");
        let parts: Vec<_> = all.windows(2).filter(|w| w[1].0 > w[0].0).collect();
        for w in &parts {
            shade.push_str("<< /FunctionType 2 /Domain [0 1] /N 1 /C0 [");
            put_color(&mut shade, w[0].1);
            shade.push_str("] /C1 [");
            put_color(&mut shade, w[1].1);
            shade.push_str("] >> ");
        }
        shade.push_str("] /Bounds [");
        for w in &parts[1.min(parts.len())..] {
            put(&mut shade, w[0].0, 4);
        }
        shade.push_str("] /Encode [");
        parts.iter().for_each(|_| shade.push_str("0 1 "));
        shade.push_str("] >>");
        let i = self.shades.iter().position(|s| *s == shade).unwrap_or_else(|| {
            self.shades.push(shade);
            self.shades.len() - 1
        });
        // seen through as much as its colours on average
        let solid = stops.iter().map(|s| f32::from(s.1[3])).sum::<f32>() / stops.len() as f32 / 255.0;
        self.clip(path, place);
        if solid < 1.0 || self.state.alpha < 1.0 {
            self.solid(solid * self.state.alpha);
        }
        put_matrix(&mut self.out, place);
        let _ = write!(self.out, "cm /S{i} sh\n");
        self.end();
    }

    /// Letters that cannot be written as text
    fn outlines(&mut self, l: &Letters, place: Affine) {
        for g in l.glyphs {
            let mut path = letter_path(l.font, g.id, l.size, l.coords);
            if path.is_empty() {
                continue;
            }
            if l.bolder > 0.0 {
                path.extend(outline(&path, &Stroke::new(l.bolder)));
            }
            self.fill_with(l.color.0);
            put_path(&mut self.out, &path, letter_place(l, g, place));
            self.out.push_str("f\n");
        }
    }

    // ------------------------------------------------------------ the file

    pub fn finish(mut self) -> Vec<u8> {
        let mut file = File::default();
        let [catalog, pages, resources, info] = [(); 4].map(|()| file.reserve());
        let mut kids = String::new();
        for (size, content) in self.sizes.iter().zip(&self.contents) {
            let (page, stream) = (file.reserve(), file.reserve());
            let _ = write!(kids, "{page} 0 R ");
            let mut d = format!("<< /Type /Page /Parent {pages} 0 R /Resources {resources} 0 R /Contents {stream} 0 R /MediaBox [0 0 ");
            put(&mut d, f64::from(size.x), 2);
            put(&mut d, f64::from(size.y), 2);
            d.push_str("] >>");
            file.write(page, &d);
            file.stream(stream, "/Filter /FlateDecode", content);
        }
        file.write(pages, &format!("<< /Type /Pages /Count {} /Kids [{kids}] >>", self.sizes.len()));
        file.write(catalog, &format!("<< /Type /Catalog /Pages {pages} 0 R /ViewerPreferences << /DisplayDocTitle true >> >>"));
        let mut d = String::from("<< /Producer (offsed) /Title ");
        put_text(&mut d, &self.title);
        d.push_str(" >>");
        file.write(info, &d);

        let mut r = String::from("<< /Font << ");
        for (i, f) in std::mem::take(&mut self.fonts).into_iter().enumerate() {
            if let Some(id) = write_font(&mut file, f, i) {
                let _ = write!(r, "/F{i} {id} 0 R ");
            }
        }
        r.push_str(">> /XObject << ");
        for (i, p) in self.pictures.iter().enumerate() {
            let id = write_picture(&mut file, p);
            let _ = write!(r, "/I{i} {id} 0 R ");
        }
        r.push_str(">> /ExtGState << ");
        for (i, a) in self.alphas.iter().enumerate() {
            let mut v = String::new();
            put(&mut v, f64::from(*a) / 255.0, 3);
            let _ = write!(r, "/A{i} << /ca {v}/CA {v}>> ");
        }
        r.push_str(">> /Shading << ");
        for (i, s) in self.shades.iter().enumerate() {
            let _ = write!(r, "/S{i} << {s} >> ");
        }
        r.push_str(">> >>");
        file.write(resources, &r);
        file.finish(catalog, info)
    }
}

impl Paper for Pdf {
    fn fill(&mut self, path: &BezPath, place: Affine, paint: &PaintType) {
        match paint {
            Brush::Solid(c) => self.fill_with(c.to_rgba8().to_u8_array()),
            Brush::Gradient(g) => return self.gradient(g, path, place),
            Brush::Image(_) => return,
        }
        put_path(&mut self.out, path, place);
        self.out.push_str("f\n");
    }

    fn letters(&mut self, l: &Letters, place: Affine) {
        if l.glyphs.is_empty() || l.color.is_none() {
            return;
        }
        if has_colors(l.font) {
            for g in l.glyphs {
                match stamp(l, g, place) {
                    Some((picture, place)) => self.image(&picture, place),
                    None => self.outlines(&Letters { glyphs: std::slice::from_ref(g), font: l.font, coords: l.coords, ..*l }, place),
                }
            }
            return;
        }
        let Some(i) = self.font(l) else { return self.outlines(l, place) };
        self.fill_with(l.color.0);
        let size = f64::from(l.size);
        if l.bolder > 0.0 {
            put_color(&mut self.out, l.color.0);
            self.out.push_str("RG ");
            put(&mut self.out, l.bolder * place.determinant().abs().sqrt(), 3);
            self.out.push_str("w 2 Tr\n");
        }
        let _ = write!(self.out, "BT /F{i} 1 Tf\n");
        let Pdf { out, fonts, .. } = self;
        let font = &mut fonts[i];
        let known = skrifa::FontRef::from_index(font.data.data.as_ref(), font.data.index).ok();
        let widths = known.as_ref().map(|f| (f.glyph_metrics(skrifa::instance::Size::unscaled(), skrifa::instance::LocationRef::default()), f64::from(f.head().map_or(1000, |h| h.units_per_em()))));
        // where the next letter would stand by itself, and on which line
        let mut pen: Option<(f64, f32)> = None;
        for g in l.glyphs {
            let id = font.letters.remap(g.id as u16);
            while font.widths.len() <= usize::from(id) {
                font.widths.push(0.0);
            }
            if font.widths[usize::from(id)] == 0.0 {
                let wide = widths.as_ref().and_then(|(m, em)| Some(f64::from(m.advance_width(skrifa::GlyphId::new(g.id))?) / em * 1000.0));
                font.widths[usize::from(id)] = wide.unwrap_or(0.0);
            }
            let x = f64::from(g.x);
            match pen.filter(|p| p.1 == g.y && l.turn.is_none()) {
                Some((at, _)) => {
                    let by = ((at - x) / size * 1000.0).round();
                    if by != 0.0 {
                        out.push('>');
                        put(out, by, 0);
                        out.push('<');
                    }
                    pen = Some((at - by * size / 1000.0, g.y));
                }
                None => {
                    if pen.is_some() {
                        out.push_str(">] TJ\n");
                    }
                    put_matrix(out, letter_place(l, g, place) * Affine::scale_non_uniform(size, -size));
                    out.push_str("Tm [<");
                    pen = Some((x, g.y));
                }
            }
            let _ = write!(out, "{id:04X}");
            if let Some(p) = &mut pen {
                p.0 += font.widths[usize::from(id)] * size / 1000.0;
            }
        }
        out.push_str(">] TJ ET\n");
        if l.bolder > 0.0 {
            out.push_str("0 Tr\n");
        }
    }

    fn image(&mut self, picture: &Picture, place: Affine) {
        let [a, b, ..] = place.as_coeffs();
        let i = self.picture(picture, a.hypot(b));
        self.out.push_str("q ");
        if self.state.alpha < 1.0 || self.state.fill.is_some_and(|c| c[3] != 255) {
            self.solid(self.state.alpha);
        }
        put_matrix(&mut self.out, place * Affine::new([1.0, 0.0, 0.0, -1.0, 0.0, 1.0]));
        let _ = write!(self.out, "cm /I{i} Do Q\n");
    }

    fn clip(&mut self, path: &BezPath, place: Affine) {
        self.before.push(self.state);
        self.out.push_str("q\n");
        put_path(&mut self.out, path, place);
        self.out.push_str("W n\n");
    }
    fn fade(&mut self, how: f32) {
        self.before.push(self.state);
        self.out.push_str("q\n");
        self.state.alpha *= how;
        self.state.fill = None;
    }
    fn end(&mut self) {
        if let Some(state) = self.before.pop() {
            self.out.push_str("Q\n");
            self.state = state;
        }
    }
}

fn deflate(data: &[u8]) -> Vec<u8> {
    miniz_oxide::deflate::compress_to_vec_zlib(data, 6)
}

/// The objects of a PDF file
#[derive(Default)]
struct File {
    data: Vec<u8>,
    places: Vec<usize>,
}

impl File {
    fn reserve(&mut self) -> usize {
        if self.places.is_empty() {
            self.data.extend_from_slice(b"%PDF-1.7\n%\xE2\xE3\xCF\xD3\n");
        }
        self.places.push(0);
        self.places.len()
    }
    fn write(&mut self, id: usize, text: &str) {
        self.places[id - 1] = self.data.len();
        self.data.extend_from_slice(format!("{id} 0 obj\n{text}\nendobj\n").as_bytes());
    }
    fn stream(&mut self, id: usize, about: &str, data: &[u8]) {
        self.places[id - 1] = self.data.len();
        self.data.extend_from_slice(format!("{id} 0 obj\n<< {about} /Length {} >>\nstream\n", data.len()).as_bytes());
        self.data.extend_from_slice(data);
        self.data.extend_from_slice(b"\nendstream\nendobj\n");
    }
    fn finish(mut self, catalog: usize, info: usize) -> Vec<u8> {
        let at = self.data.len();
        let mut end = format!("xref\n0 {}\n0000000000 65535 f \n", self.places.len() + 1);
        for p in &self.places {
            let _ = write!(end, "{p:010} 00000 n \n");
        }
        let _ = write!(end, "trailer\n<< /Size {} /Root {catalog} 0 R /Info {info} 0 R >>\nstartxref\n{at}\n%%EOF\n", self.places.len() + 1);
        self.data.extend_from_slice(end.as_bytes());
        self.data
    }
}

/// Which character a letter of a font stands for: of several the usual one
fn characters(font: &skrifa::FontRef, letters: &GlyphRemapper) -> HashMap<u16, u32> {
    let odd = |c: u32| match c {
        0xa0 | 0xad | 0x2010..=0x2011 => 1,
        0x2e80..=0x2fdf | 0xf900..=0xfaff | 0x2f800..=0x2fa1f => 2,
        0xe000..=0xf8ff | 0xf0000.. => 3,
        _ => 0,
    };
    let mut out: HashMap<u16, u32> = HashMap::new();
    for (c, g) in font.charmap().mappings() {
        let Ok(old) = u16::try_from(g.to_u32()) else { continue };
        let Some(new) = letters.get(old) else { continue };
        let better = out.get(&new).is_none_or(|o| (odd(c), c) < (odd(*o), *o));
        if better {
            out.insert(new, c);
        }
    }
    out
}

fn write_font(file: &mut File, f: Font, number: usize) -> Option<usize> {
    let font = skrifa::FontRef::from_index(f.data.data.as_ref(), f.data.index).ok()?;
    let small = subsetter::subset(f.data.data.as_ref(), f.data.index, &f.letters).ok()?;
    // of a font with PostScript outlines only the table with these goes in
    let cff = table(&small, b"CFF ").map(<[u8]>::to_vec);
    let [id, inner, about, data, words] = [(); 5].map(|()| file.reserve());

    let name: String = font.localized_strings(skrifa::string::StringId::POSTSCRIPT_NAME).english_or_first().map(|s| s.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').collect()).unwrap_or_default();
    // six letters before the name say that it is a part of a font
    let mut n = number as u32;
    let tag: String = (0..6).map(|_| { let c = char::from(b'A' + (n % 26) as u8); n /= 26; c }).collect();
    let name = format!("{tag}+{}", if name.is_empty() { "Font" } else { &name });

    let em = f64::from(font.head().map_or(1000, |h| h.units_per_em()));
    let k = |v: f64| (v / em * 1000.0).round();
    let m = font.metrics(skrifa::instance::Size::unscaled(), skrifa::instance::LocationRef::default());
    let kind = if cff.is_some() { "/CIDFontType0" } else { "/CIDFontType2 /CIDToGIDMap /Identity" };
    file.write(id, &format!("<< /Type /Font /Subtype /Type0 /BaseFont /{name} /Encoding /Identity-H /DescendantFonts [{inner} 0 R] /ToUnicode {words} 0 R >>"));
    let mut widths = String::new();
    for w in &f.widths {
        put(&mut widths, *w, 1);
    }
    file.write(inner, &format!("<< /Type /Font /Subtype {kind} /BaseFont /{name} /CIDSystemInfo << /Registry (Adobe) /Ordering (Identity) /Supplement 0 >> /FontDescriptor {about} 0 R /DW 0 /W [0 [{widths}]] >>"));
    let b = m.bounds.unwrap_or_default();
    let (up, down) = (k(f64::from(m.ascent)), k(f64::from(m.descent)));
    let angle = f64::from(m.italic_angle);
    let file_key = if cff.is_some() { "/FontFile3" } else { "/FontFile2" };
    file.write(
        about,
        &format!(
            "<< /Type /FontDescriptor /FontName /{name} /Flags {} /FontBBox [{} {} {} {}] /ItalicAngle {angle:.0} /Ascent {up} /Descent {down} /CapHeight {} /StemV 80 {file_key} {data} 0 R >>",
            if angle != 0.0 { 4 | 64 } else { 4 },
            k(f64::from(b.x_min)),
            k(f64::from(b.y_min)),
            k(f64::from(b.x_max)),
            k(f64::from(b.y_max)),
            k(f64::from(m.cap_height.unwrap_or(m.ascent))),
        ),
    );
    match &cff {
        Some(c) => file.stream(data, "/Subtype /CIDFontType0C /Filter /FlateDecode", &deflate(c)),
        None => file.stream(data, &format!("/Length1 {} /Filter /FlateDecode", small.len()), &deflate(&small)),
    }

    // what the letters mean, for finding and copying
    let mut list: Vec<(u16, u32)> = characters(&font, &f.letters).into_iter().collect();
    list.sort_unstable();
    let mut map = String::from("/CIDInit /ProcSet findresource begin 12 dict begin begincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /Adobe-Identity-UCS def /CMapType 2 def\n1 begincodespacerange <0000> <FFFF> endcodespacerange\n");
    for part in list.chunks(100) {
        let _ = write!(map, "{} beginbfchar\n", part.len());
        for (g, c) in part {
            let _ = write!(map, "<{g:04X}> <");
            for u in char::from_u32(*c).unwrap_or(' ').encode_utf16(&mut [0; 2]) {
                let _ = write!(map, "{u:04X}");
            }
            map.push_str(">\n");
        }
        map.push_str("endbfchar\n");
    }
    map.push_str("endcmap CMapName currentdict /CMap defineresource pop end end\n");
    file.stream(words, "/Filter /FlateDecode", &deflate(map.as_bytes()));
    Some(id)
}

/// A table of a font file
fn table<'f>(font: &'f [u8], tag: &[u8; 4]) -> Option<&'f [u8]> {
    let n = u16::from_be_bytes(font.get(4..6)?.try_into().ok()?);
    let entry = (0..usize::from(n)).map(|i| 12 + 16 * i).filter_map(|at| font.get(at..at + 16)).find(|e| e[..4] == tag[..])?;
    let v = |i: usize| u32::from_be_bytes([entry[i], entry[i + 1], entry[i + 2], entry[i + 3]]) as usize;
    font.get(v(8)..v(8) + v(12))
}

/// How many colours the dots of a JPEG picture have, and its size
fn jpeg(data: &[u8]) -> Option<(u8, u16, u16)> {
    let mut at = 2;
    loop {
        while *data.get(at)? == 0xff {
            at += 1;
        }
        let kind = data[at];
        let n = |i: usize| Some(u16::from_be_bytes([*data.get(at + i)?, *data.get(at + i + 1)?]));
        if matches!(kind, 0xc0..=0xcf) && !matches!(kind, 0xc4 | 0xc8 | 0xcc) {
            return Some((*data.get(at + 8)?, n(6)?, n(4)?));
        }
        at += 1 + usize::from(n(1)?);
    }
}

fn write_picture(file: &mut File, p: &Drawn) -> usize {
    let id = file.reserve();
    if let Some(data) = p.picture.jpeg() {
        if let Some((colors @ (1 | 3), w, h)) = jpeg(data) {
            let space = if colors == 1 { "/DeviceGray" } else { "/DeviceRGB" };
            file.stream(id, &format!("/Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace {space} /BitsPerComponent 8 /Interpolate true /Filter /DCTDecode"), data);
            return id;
        }
    }
    // (more than 300 dots to an inch are of no use on paper)
    let (w, h, dots) = p.picture.dots(p.wide / 72.0 * 300.0);
    let clear = dots.chunks_exact(4).any(|d| d[3] != 255);
    let mask = clear.then(|| {
        let m = file.reserve();
        let data: Vec<u8> = dots.chunks_exact(4).map(|d| d[3]).collect();
        file.stream(m, &format!("/Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode"), &deflate(&data));
        m
    });
    let data: Vec<u8> = dots.chunks_exact(4).flat_map(|d| [d[0], d[1], d[2]]).collect();
    let mask = mask.map(|m| format!("/SMask {m} 0 R ")).unwrap_or_default();
    file.stream(id, &format!("/Type /XObject /Subtype /Image /Width {w} /Height {h} /ColorSpace /DeviceRGB /BitsPerComponent 8 {mask}/Filter /FlateDecode"), &deflate(&data));
    id
}

#[cfg(test)]
mod tests {
    use super::*;
    use vello_cpu::kurbo::Shape;

    #[test]
    fn writes_numbers() {
        let one = |v: f64, places| {
            let mut s = String::new();
            put(&mut s, v, places);
            s
        };
        assert_eq!([one(1.0, 3), one(-0.0001, 3), one(12.345678, 3), one(100.0, 0), one(0.5, 2)], ["1 ", "0 ", "12.346 ", "100 ", "0.5 "]);
    }

    #[test]
    fn reads_the_size_of_a_photo() {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(30, 20, image::Rgb([9, 8, 7])).write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
        assert_eq!(jpeg(&out.into_inner()), Some((3, 30, 20)));
    }

    #[test]
    fn makes_a_file() {
        let mut pdf = Pdf::new("名 (1)");
        pdf.begin(Vec2::new(200.0, 100.0));
        let path = vello_cpu::kurbo::Rect::new(10.0, 10.0, 50.0, 40.0).to_path(0.1);
        pdf.fill(&path, Affine::IDENTITY, &crate::canvas::Ink::rgb(0xff0000).color().into());
        pdf.clip(&path, Affine::IDENTITY);
        pdf.fill(&path, Affine::translate((5.0, 5.0)), &crate::canvas::Ink::rgb(0x0000ff).alpha(100).color().into());
        pdf.end();
        pdf.end_page();
        let file = pdf.finish();
        assert!(file.starts_with(b"%PDF-1.7") && file.ends_with(b"%%EOF\n"));
        let text = String::from_utf8_lossy(&file);
        assert!(text.contains("/Count 1") && text.contains("/Title <FEFF540D0020002800310029>") && text.contains("/A0 << /ca 0.392 /CA 0.392 >>"), "{text}");
    }
}
