//! Printing with Windows. Letters go to the printer in the fonts of Windows, if those are
//! the same ones, everything else as outlines and pictures. A page on which things show
//! through each other goes as one picture: printers know nothing of that.

use super::PAPERS;
use super::dots::{Check, Dots, bolder};
use super::pdf::{has_colors, letter_path, letter_place, stamp};
use crate::canvas::{Letters, Paper, Picture};
use crate::host::Paint;
use egui::{Vec2, vec2};
use skrifa::MetadataProvider;
use skrifa::raw::TableProvider;
use std::collections::HashMap;
use std::ptr::{null, null_mut};
use vello_cpu::PaintType;
use vello_cpu::kurbo::{Affine, BezPath, PathEl, Point, Rect, Shape};
use vello_cpu::peniko::{Brush, Gradient, GradientKind};

type Handle = isize;

#[repr(C)]
struct PrintDialog {
    size: u32,
    window: Handle,
    mode: Handle,
    names: Handle,
    dc: Handle,
    flags: u32,
    from: u16,
    to: u16,
    first: u16,
    last: u16,
    copies: u16,
    instance: Handle,
    data: isize,
    hooks: [usize; 2],
    templates: [usize; 2],
    more: [Handle; 2],
}
#[repr(C)]
struct DocInfo {
    size: i32,
    name: *const u16,
    output: *const u16,
    kind: *const u16,
    flags: u32,
}
/// What Windows keeps about a printer and its paper: the beginning of it
#[repr(C)]
struct Mode {
    device: [u16; 32],
    versions: [u16; 2],
    size: u16,
    extra: u16,
    fields: u32,
    orientation: i16,
    paper: i16,
    length: i16,
    width: i16,
}
#[repr(C)]
struct FontNamed {
    height: i32,
    width: i32,
    turns: [i32; 2],
    weight: i32,
    /// italic, underlined, struck out, character set
    look: [u8; 4],
    /// precision (two of them), quality, pitch
    how: [u8; 4],
    name: [u16; 32],
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Spot {
    x: i32,
    y: i32,
}
#[repr(C)]
struct BitmapInfo {
    size: u32,
    width: i32,
    height: i32,
    planes: u16,
    bits: u16,
    rest: [u32; 6],
}

#[link(name = "comdlg32")]
unsafe extern "system" {
    fn PrintDlgW(dialog: *mut PrintDialog) -> i32;
    fn CommDlgExtendedError() -> u32;
}
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GlobalLock(memory: Handle) -> *mut u8;
    fn GlobalUnlock(memory: Handle) -> i32;
    fn GlobalFree(memory: Handle) -> Handle;
    fn GetLastError() -> u32;
}
#[link(name = "gdi32")]
unsafe extern "system" {
    fn GetDeviceCaps(dc: Handle, what: i32) -> i32;
    fn StartDocW(dc: Handle, info: *const DocInfo) -> i32;
    fn StartPage(dc: Handle) -> i32;
    fn EndPage(dc: Handle) -> i32;
    fn EndDoc(dc: Handle) -> i32;
    fn AbortDoc(dc: Handle) -> i32;
    fn ResetDCW(dc: Handle, mode: *const Mode) -> Handle;
    fn DeleteDC(dc: Handle) -> i32;
    fn SaveDC(dc: Handle) -> i32;
    fn RestoreDC(dc: Handle, to: i32) -> i32;
    fn BeginPath(dc: Handle) -> i32;
    fn EndPath(dc: Handle) -> i32;
    fn FillPath(dc: Handle) -> i32;
    fn SelectClipPath(dc: Handle, mode: i32) -> i32;
    fn IntersectClipRect(dc: Handle, left: i32, top: i32, right: i32, bottom: i32) -> i32;
    fn SetPolyFillMode(dc: Handle, mode: i32) -> i32;
    fn MoveToEx(dc: Handle, x: i32, y: i32, before: *mut Spot) -> i32;
    fn PolylineTo(dc: Handle, points: *const Spot, count: u32) -> i32;
    fn PolyBezierTo(dc: Handle, points: *const Spot, count: u32) -> i32;
    fn CloseFigure(dc: Handle) -> i32;
    fn PatBlt(dc: Handle, x: i32, y: i32, width: i32, height: i32, how: u32) -> i32;
    fn CreateSolidBrush(color: u32) -> Handle;
    fn CreateFontIndirectW(font: *const FontNamed) -> Handle;
    fn GetFontData(dc: Handle, table: u32, from: u32, out: *mut u8, size: u32) -> u32;
    fn SelectObject(dc: Handle, object: Handle) -> Handle;
    fn DeleteObject(object: Handle) -> i32;
    fn GetStockObject(which: i32) -> Handle;
    fn SetTextAlign(dc: Handle, how: u32) -> u32;
    fn SetTextColor(dc: Handle, color: u32) -> u32;
    fn SetBkMode(dc: Handle, how: i32) -> i32;
    fn ExtTextOutW(dc: Handle, x: i32, y: i32, options: u32, clip: *const i32, text: *const u16, count: u32, steps: *const i32) -> i32;
    fn SetStretchBltMode(dc: Handle, mode: i32) -> i32;
    fn StretchDIBits(dc: Handle, x: i32, y: i32, width: i32, height: i32, sx: i32, sy: i32, sw: i32, sh: i32, bits: *const u8, info: *const BitmapInfo, usage: u32, how: u32) -> i32;
}

const RETURN_DC: u32 = 0x100;
const RETURN_DEFAULT: u32 = 0x400;
const PAGE_NUMBERS: u32 = 2;
const NO_SELECTION: u32 = 4;
const DRIVER_COPIES: u32 = 0x40000;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Sets how the paper lies, and its size if printers know it by a number.
fn set_paper(mode: Handle, sheet: Vec2, size: bool) {
    if mode == 0 {
        return;
    }
    let near = |a: f32, b: f32| (a - b).abs() < 4.0;
    let (short, long) = (sheet.min_elem(), sheet.max_elem());
    let known = PAPERS.iter().find(|p| near(p.2, short) && near(p.3, long));
    // SAFETY: the memory is what Windows gave for this, and at least this large
    unsafe {
        let m = GlobalLock(mode).cast::<Mode>();
        if m.is_null() {
            return;
        }
        (*m).fields |= 1;
        (*m).orientation = if sheet.x > sheet.y { 2 } else { 1 };
        if let (true, Some(p)) = (size, known) {
            // (by its number, not by its length, width or name)
            (*m).fields = ((*m).fields | 2) & !(4 | 8 | 0x10000);
            (*m).paper = p.0 as i16;
        }
        GlobalUnlock(mode);
    }
}

/// Asks which printer, and prints. Tells whether anything was sent to it.
pub fn print(window: isize, title: &str, sheets: &[Vec2], paint: Paint) -> Result<bool, String> {
    let Some(first) = sheets.first() else { return Ok(false) };
    let new = || PrintDialog {
        size: std::mem::size_of::<PrintDialog>() as u32,
        window,
        mode: 0,
        names: 0,
        dc: 0,
        flags: 0,
        from: 1,
        to: 1,
        first: 1,
        last: 1,
        copies: 1,
        instance: 0,
        data: 0,
        hooks: [0; 2],
        templates: [0; 2],
        more: [0; 2],
    };
    // the usual printer, with the paper of this document
    let mut usual = new();
    usual.flags = RETURN_DEFAULT;
    // SAFETY: as Windows wants it; its answers are checked
    if unsafe { PrintDlgW(&mut usual) } != 0 {
        set_paper(usual.mode, *first, true);
    }
    let count = sheets.len().min(usize::from(u16::MAX)) as u16;
    let mut dialog = PrintDialog { mode: usual.mode, names: usual.names, last: count, to: count, flags: RETURN_DC | NO_SELECTION | DRIVER_COPIES, ..new() };
    let answer = unsafe { PrintDlgW(&mut dialog) };
    let result = if answer == 0 {
        match unsafe { CommDlgExtendedError() } {
            0 => Ok(false),
            // no printer at all
            0x1008 => Err(crate::i18n::t().no_printer.into()),
            code => Err(format!("{code:#x}")),
        }
    } else if dialog.dc == 0 {
        Err(crate::i18n::t().no_printer.into())
    } else {
        let pages = if dialog.flags & PAGE_NUMBERS != 0 { usize::from(dialog.from.max(1)) - 1..usize::from(dialog.to).min(sheets.len()) } else { 0..sheets.len() };
        let result = pages_to(dialog.dc, dialog.mode, title, None, sheets, pages, paint);
        unsafe { DeleteDC(dialog.dc) };
        result
    };
    for memory in [dialog.mode, dialog.names] {
        if memory != 0 {
            unsafe { GlobalFree(memory) };
        }
    }
    result
}

/// Prints to a file, without asking anything: for tests. There may be no such printer.
pub fn print_to_file(printer: &str, file: &std::path::Path, title: &str, sheets: &[Vec2], paint: Paint) -> Option<Result<bool, String>> {
    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn CreateDCW(driver: *const u16, device: *const u16, port: *const u16, mode: *const Mode) -> Handle;
    }
    let dc = unsafe { CreateDCW(null(), wide(printer).as_ptr(), null(), null()) };
    if dc == 0 {
        return None;
    }
    let result = pages_to(dc, 0, title, Some(&file.to_string_lossy()), sheets, 0..sheets.len(), paint);
    unsafe { DeleteDC(dc) };
    Some(result)
}

fn pages_to(dc: Handle, mode: Handle, title: &str, output: Option<&str>, sheets: &[Vec2], pages: std::ops::Range<usize>, paint: Paint) -> Result<bool, String> {
    let (name, output) = (wide(title), output.map(wide));
    let info = DocInfo { size: std::mem::size_of::<DocInfo>() as i32, name: name.as_ptr(), output: output.as_ref().map_or(null(), |o| o.as_ptr()), kind: null(), flags: 0 };
    // SAFETY: all calls get what they want; `mode` is locked while it is read
    unsafe {
        if StartDocW(dc, &info) <= 0 {
            let code = GetLastError();
            // (a printer that writes files asks for a name, and that can be cancelled)
            return if code == 1223 || code == 0 { Ok(false) } else { Err(std::io::Error::from_raw_os_error(code as i32).to_string()) };
        }
        let mut fonts = Fonts::default();
        for i in pages {
            let sheet = sheets[i];
            let across = |dc| {
                let (w, h) = (GetDeviceCaps(dc, 110), GetDeviceCaps(dc, 111));
                w > h
            };
            if (sheet.x > sheet.y) != across(dc) && mode != 0 {
                set_paper(mode, sheet, false);
                let m = GlobalLock(mode).cast::<Mode>();
                if !m.is_null() {
                    ResetDCW(dc, m);
                    GlobalUnlock(mode);
                }
            }
            if StartPage(dc) <= 0 {
                let e = std::io::Error::last_os_error();
                AbortDoc(dc);
                return Err(e.to_string());
            }
            let cap = |what| f64::from(GetDeviceCaps(dc, what));
            let dots = [cap(88) / 72.0, cap(90) / 72.0];
            let (whole, off, room) = ([cap(110), cap(111)], [cap(112), cap(113)], [cap(8), cap(10)]);
            let (k, at) = fit([f64::from(sheet.x), f64::from(sheet.y)], dots, whole, off, room);
            draw(dc, sheet, [dots[0] * k, dots[1] * k], at, i, paint, &mut fonts);
            if EndPage(dc) <= 0 {
                let e = std::io::Error::last_os_error();
                AbortDoc(dc);
                return Err(e.to_string());
            }
        }
        EndDoc(dc);
    }
    Ok(true)
}

/// Where a sheet goes on the paper: as large as it is if that is the paper it was made
/// for, otherwise in the middle and not larger than the printer can reach.
fn fit(sheet: [f64; 2], dots: [f64; 2], whole: [f64; 2], off: [f64; 2], room: [f64; 2]) -> (f64, [f64; 2]) {
    let same = [0, 1].iter().all(|i| (whole[*i] / dots[*i] - sheet[*i]).abs() < sheet[*i] * 0.02);
    if same {
        return (1.0, [-off[0], -off[1]]);
    }
    let known = PAPERS.iter().any(|p| (f64::from(p.2) - sheet[0].min(sheet[1])).abs() < 4.0 && (f64::from(p.3) - sheet[0].max(sheet[1])).abs() < 4.0);
    let mut k = (room[0] / (sheet[0] * dots[0])).min(room[1] / (sheet[1] * dots[1]));
    if known {
        // a small sheet stays small on larger paper
        k = k.min(1.0);
    }
    (k, [0, 1].map(|i| (room[i] - sheet[i] * dots[i] * k) / 2.0))
}

/// Draws a sheet; `dots` is how many there are for each point, `at` where it begins.
pub fn draw(dc: isize, sheet: Vec2, dots: [f64; 2], at: [f64; 2], number: usize, paint: Paint, fonts: &mut Fonts) {
    let mut check = Check::default();
    paint(number, &mut check);
    // SAFETY: only what is set here is used later
    unsafe {
        SetPolyFillMode(dc, 2);
        SetBkMode(dc, 1);
        SetTextAlign(dc, 24);
        SetStretchBltMode(dc, 3);
    }
    let mut gdi = Gdi { dc, dots, place: Affine::new([dots[0], 0.0, 0.0, dots[1], at[0], at[1]]), fade: 1.0, before: Vec::new(), fonts };
    if check.mixed {
        // enough for letters to be sharp, and not more than the printer has
        let fine = dots[0].min(300.0 / 72.0);
        let mut page = Dots::new(sheet, fine);
        paint(number, &mut page);
        let (w, h, data) = page.finish();
        let whole = gdi.place.transform_rect_bbox(Rect::new(0.0, 0.0, f64::from(sheet.x), f64::from(sheet.y)));
        gdi.bitmap(whole, usize::from(w), usize::from(h), &mut |x, y| {
            let i = (y * usize::from(w) + x) * 4;
            [data[i], data[i + 1], data[i + 2]]
        });
    } else {
        paint(number, &mut gdi);
    }
}

/// The fonts of Windows that are used, by font, its number in the file and its size
#[derive(Default)]
pub struct Fonts {
    known: HashMap<(u64, u32, i32), Option<Handle>>,
}

impl Fonts {
    /// The same font as Windows has it. If the one it gives is another one, the numbers
    /// of the letters would be those of other letters.
    fn get(&mut self, dc: Handle, font: &parley::FontData, height: i32) -> Option<Handle> {
        *self.known.entry((font.data.id(), font.index, height)).or_insert_with(|| {
            let f = skrifa::FontRef::from_index(font.data.as_ref(), font.index).ok()?;
            // (not every printer gets along with the other kind)
            f.table_data(skrifa::Tag::new(b"glyf"))?;
            let names = f.localized_strings(skrifa::string::StringId::FAMILY_NAME);
            let mut family = None;
            for n in names {
                let english = n.language().is_some_and(|l| l.starts_with("en"));
                if family.is_none() || english {
                    family = Some(n.chars().collect::<String>());
                }
            }
            let mut name = [0u16; 32];
            for (to, c) in name.iter_mut().take(31).zip(family?.encode_utf16()) {
                *to = c;
            }
            let (weight, italic) = f.os2().map_or((400, false), |t| (i32::from(t.us_weight_class()), t.fs_selection().bits() & 1 != 0));
            let named = FontNamed { height: -height, width: 0, turns: [0; 2], weight, look: [u8::from(italic), 0, 0, 1], how: [8, 0, 0, 0], name };
            let head = f.table_data(skrifa::Tag::new(b"head"))?;
            let mut theirs = [0u8; 54];
            // SAFETY: the buffer is as large as it says
            unsafe {
                let font = CreateFontIndirectW(&named);
                if font == 0 {
                    return None;
                }
                let before = SelectObject(dc, font);
                let size = GetFontData(dc, u32::from_le_bytes(*b"head"), 0, theirs.as_mut_ptr(), 54);
                SelectObject(dc, before);
                if size == 54 && head.as_bytes().get(..54) == Some(&theirs[..]) {
                    return Some(font);
                }
                DeleteObject(font);
            }
            None
        })
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        for font in self.known.values().flatten() {
            unsafe { DeleteObject(*font) };
        }
    }
}

struct Gdi<'f> {
    dc: Handle,
    /// For each point
    dots: [f64; 2],
    /// From points to dots
    place: Affine,
    fade: f32,
    /// What `end` ends: a clip, or a fade with what was there before it
    before: Vec<Option<f32>>,
    fonts: &'f mut Fonts,
}

fn spot(p: Point) -> Spot {
    Spot { x: p.x.round() as i32, y: p.y.round() as i32 }
}

impl Gdi<'_> {
    /// A colour on white paper, as Windows writes it
    fn color(&self, c: [u8; 4]) -> u32 {
        let solid = f32::from(c[3]) / 255.0 * self.fade;
        let [r, g, b] = [0, 1, 2].map(|i| (255.0 - (255.0 - f32::from(c[i])) * solid).round() as u32);
        r | g << 8 | b << 16
    }

    /// Puts an outline into the path that is open; `place` leads to dots.
    fn outline(&self, path: &BezPath, place: Affine) {
        let mut at = Point::ZERO;
        let mut lines: Vec<Spot> = Vec::new();
        let mut curves: Vec<Spot> = Vec::new();
        let dc = self.dc;
        // SAFETY: the lists live as long as the calls
        let flush = |lines: &mut Vec<Spot>, curves: &mut Vec<Spot>| unsafe {
            if !lines.is_empty() {
                PolylineTo(dc, lines.as_ptr(), lines.len() as u32);
                lines.clear();
            }
            if !curves.is_empty() {
                PolyBezierTo(dc, curves.as_ptr(), curves.len() as u32);
                curves.clear();
            }
        };
        for e in path.elements() {
            match place * *e {
                PathEl::MoveTo(p) => {
                    flush(&mut lines, &mut curves);
                    let s = spot(p);
                    unsafe { MoveToEx(dc, s.x, s.y, null_mut()) };
                    at = p;
                }
                PathEl::LineTo(p) => {
                    if !curves.is_empty() {
                        flush(&mut lines, &mut curves);
                    }
                    lines.push(spot(p));
                    at = p;
                }
                PathEl::QuadTo(c, p) => {
                    if !lines.is_empty() {
                        flush(&mut lines, &mut curves);
                    }
                    curves.extend([at.lerp(c, 2.0 / 3.0), p.lerp(c, 2.0 / 3.0), p].map(spot));
                    at = p;
                }
                PathEl::CurveTo(a, b, p) => {
                    if !lines.is_empty() {
                        flush(&mut lines, &mut curves);
                    }
                    curves.extend([a, b, p].map(spot));
                    at = p;
                }
                PathEl::ClosePath => {
                    flush(&mut lines, &mut curves);
                    unsafe { CloseFigure(dc) };
                }
            }
        }
        flush(&mut lines, &mut curves);
    }

    fn brush(&self, color: u32, draw: impl FnOnce()) {
        unsafe {
            let brush = CreateSolidBrush(color);
            let before = SelectObject(self.dc, brush);
            draw();
            SelectObject(self.dc, before);
            DeleteObject(brush);
        }
    }
    /// Fills outlines that are in dots already.
    fn solid(&self, paths: &[(BezPath, Affine)], color: u32) {
        self.brush(color, || unsafe {
            BeginPath(self.dc);
            for (path, place) in paths {
                self.outline(path, *place);
            }
            EndPath(self.dc);
            FillPath(self.dc);
        });
    }

    /// Puts a picture into a box of dots.
    fn bitmap(&self, to: Rect, w: usize, h: usize, dot: &mut dyn FnMut(usize, usize) -> [u8; 3]) {
        if w == 0 || h == 0 {
            return;
        }
        // blue, green, red; the last row first, each filled up to four bytes
        let row = (w * 3).next_multiple_of(4);
        let mut bits = vec![0u8; row * h];
        for y in 0..h {
            let line = &mut bits[row * (h - 1 - y)..][..w * 3];
            for (x, d) in line.chunks_exact_mut(3).enumerate() {
                let [r, g, b] = dot(x, y);
                d.copy_from_slice(&[b, g, r]);
            }
        }
        let info = BitmapInfo { size: 40, width: w as i32, height: h as i32, planes: 1, bits: 24, rest: [0; 6] };
        let (a, b) = (spot(to.origin()), spot(Point::new(to.x1, to.y1)));
        // SAFETY: there are as many bytes as the size says
        unsafe { StretchDIBits(self.dc, a.x, a.y, (b.x - a.x).max(1), (b.y - a.y).max(1), 0, 0, w as i32, h as i32, bits.as_ptr(), &info, 0, 0x00cc_0020) };
    }

    /// How many dots to paint for a box, if there are not to be more than so many in an inch
    fn grid(&self, to: Rect, fine: f64) -> (usize, usize) {
        let part = [0, 1].map(|i| (fine / 72.0 / self.dots[i].abs().max(1e-6)).min(1.0));
        ((to.width() * part[0]).round().clamp(1.0, 12000.0) as usize, (to.height() * part[1]).round().clamp(1.0, 12000.0) as usize)
    }

    fn gradient(&mut self, g: &Gradient, path: &BezPath, place: Affine) {
        let all = place * path.clone();
        let to = all.bounding_box();
        if to.width() < 0.5 || to.height() < 0.5 {
            return;
        }
        let stops: Vec<(f64, [u8; 4])> = g.stops.iter().map(|s| (f64::from(s.offset), s.color.to_alpha_color::<vello_cpu::color::Srgb>().to_rgba8().to_u8_array())).collect();
        let Some((first, last)) = stops.first().zip(stops.last()) else { return };
        let color = |t: f64| -> [u8; 4] {
            if t <= first.0 {
                return first.1;
            }
            let Some(i) = stops.iter().position(|s| s.0 >= t) else { return last.1 };
            let (a, b) = (&stops[i.saturating_sub(1)], &stops[i]);
            let part = if b.0 > a.0 { (t - a.0) / (b.0 - a.0) } else { 1.0 };
            [0, 1, 2, 3].map(|k| (f64::from(a.1[k]) + (f64::from(b.1[k]) - f64::from(a.1[k])) * part).round() as u8)
        };
        let (w, h) = self.grid(to, 150.0);
        let back = place.inverse();
        let kind = g.kind;
        let fade = self.fade;
        self.begin_clip(path, place);
        self.bitmap(to, w, h, &mut |x, y| {
            let p = back * Point::new(to.x0 + (x as f64 + 0.5) * to.width() / w as f64, to.y0 + (y as f64 + 0.5) * to.height() / h as f64);
            let t = match kind {
                GradientKind::Linear(l) => {
                    let along = l.end - l.start;
                    (p - l.start).dot(along) / along.hypot2().max(1e-9)
                }
                GradientKind::Radial(r) => ((p - r.end_center).hypot() - f64::from(r.start_radius)) / f64::from(r.end_radius - r.start_radius).max(1e-6),
                GradientKind::Sweep(_) => 0.0,
            };
            on_white(color(t), fade)
        });
        unsafe { RestoreDC(self.dc, -1) };
    }

    fn begin_clip(&self, path: &BezPath, place: Affine) {
        unsafe {
            SaveDC(self.dc);
            let place = place * path.clone();
            if let Some(r) = is_box(&place) {
                let (a, b) = (spot(r.origin()), spot(Point::new(r.x1, r.y1)));
                IntersectClipRect(self.dc, a.x, a.y, b.x, b.y);
                return;
            }
            BeginPath(self.dc);
            self.outline(&place, Affine::IDENTITY);
            EndPath(self.dc);
            SelectClipPath(self.dc, 1);
        }
    }

    fn as_outlines(&self, l: &Letters, place: Affine) {
        let paths: Vec<(BezPath, Affine)> = l.glyphs.iter().map(|g| (bolder(letter_path(l.font, g.id, l.size, l.coords), l.bolder), letter_place(l, g, place))).filter(|p| !p.0.is_empty()).collect();
        if !paths.is_empty() {
            self.solid(&paths, self.color(l.color.0));
        }
    }
    /// The letters as text in a font of Windows. Gives false if that cannot be done.
    fn as_text(&mut self, l: &Letters, place: Affine) -> bool {
        let [a, b, c, d, ..] = place.as_coeffs();
        if a <= 0.0 || (a - d).abs() > a * 1e-3 || b != 0.0 || c != 0.0 || l.turn.is_some() || l.lean != 0.0 || l.bolder > 0.0 || l.coords.iter().any(|c| *c != 0) {
            return false;
        }
        let height = (f64::from(l.size) * d).round() as i32;
        // (Windows gives small letters other shapes, and the largest are few)
        if !(12..2000).contains(&height) {
            return false;
        }
        let Some(font) = self.fonts.get(self.dc, l.font, height) else { return false };
        unsafe {
            let before = SelectObject(self.dc, font);
            SetTextColor(self.dc, self.color(l.color.0));
            let mut from = 0;
            while from < l.glyphs.len() {
                let line = l.glyphs[from..].iter().take_while(|g| g.y == l.glyphs[from].y && g.id <= 0xffff).take(1000).count();
                if line == 0 {
                    from += 1;
                    continue;
                }
                let run = &l.glyphs[from..from + line];
                let at: Vec<Spot> = run.iter().map(|g| spot(place * Point::new(f64::from(g.x), f64::from(g.y)))).collect();
                let ids: Vec<u16> = run.iter().map(|g| g.id as u16).collect();
                // from each letter to the next one
                let steps: Vec<i32> = at.windows(2).map(|w| w[1].x - w[0].x).chain([0]).collect();
                ExtTextOutW(self.dc, at[0].x, at[0].y, 0x10, null(), ids.as_ptr(), line as u32, steps.as_ptr());
                from += line;
            }
            SelectObject(self.dc, before);
        }
        true
    }
}

fn on_white(c: [u8; 4], fade: f32) -> [u8; 3] {
    let solid = f32::from(c[3]) / 255.0 * fade;
    [0, 1, 2].map(|i| (255.0 - (255.0 - f32::from(c[i])) * solid).round() as u8)
}

/// The box a path is, if it is one that stands upright
fn is_box(path: &BezPath) -> Option<Rect> {
    let mut points = Vec::new();
    for e in path.elements() {
        match e {
            PathEl::MoveTo(p) if points.is_empty() => points.push(*p),
            PathEl::LineTo(p) => points.push(*p),
            PathEl::ClosePath => {}
            _ => return None,
        }
    }
    if points.len() == 5 && points[0] == points[4] {
        points.pop();
    }
    let [a, b, c, d] = points[..] else { return None };
    let near = |a: f64, b: f64| (a - b).abs() < 1e-6;
    let upright = (near(a.x, b.x) && near(b.y, c.y) && near(c.x, d.x) && near(d.y, a.y)) || (near(a.y, b.y) && near(b.x, c.x) && near(c.y, d.y) && near(d.x, a.x));
    upright.then(|| Rect::from_points(a, c))
}

impl Paper for Gdi<'_> {
    fn fill(&mut self, path: &BezPath, place: Affine, paint: &PaintType) {
        let place = self.place * place;
        match paint {
            Brush::Solid(c) => {
                let color = self.color(c.to_rgba8().to_u8_array());
                let dots = place * path.clone();
                if let Some(r) = is_box(&dots) {
                    // (a thin line is still a line)
                    let (a, b) = (spot(r.origin()), spot(Point::new(r.x1, r.y1)));
                    self.brush(color, || unsafe {
                        PatBlt(self.dc, a.x, a.y, (b.x - a.x).max(1), (b.y - a.y).max(1), 0x00f0_0021);
                    });
                    return;
                }
                self.solid(&[(dots, Affine::IDENTITY)], color);
            }
            Brush::Gradient(g) => self.gradient(g, path, place),
            Brush::Image(_) => {}
        }
    }

    fn letters(&mut self, l: &Letters, place: Affine) {
        if l.glyphs.is_empty() || l.color.is_none() {
            return;
        }
        if has_colors(l.font) {
            for g in l.glyphs {
                match stamp(l, g, place) {
                    Some((picture, place)) => self.image(&picture, place),
                    None => self.as_outlines(&Letters { glyphs: std::slice::from_ref(g), font: l.font, coords: l.coords, ..*l }, self.place * place),
                }
            }
            return;
        }
        let place = self.place * place;
        if !self.as_text(l, place) {
            self.as_outlines(l, place);
        }
    }

    fn image(&mut self, picture: &Picture, place: Affine) {
        let place = self.place * place;
        let to = place.transform_rect_bbox(Rect::new(0.0, 0.0, 1.0, 1.0));
        if to.width() < 0.5 || to.height() < 0.5 {
            return;
        }
        let (w, h) = self.grid(to, 300.0);
        let [a, b, c, d, ..] = place.as_coeffs();
        let (sw, sh, data) = picture.dots(a.hypot(b) * w as f64 / to.width());
        let (sw, sh) = (usize::from(sw), usize::from(sh));
        let back = place.inverse();
        let turned = b.abs() + c.abs() > 1e-6 || a < 0.0 || d < 0.0;
        if turned {
            self.begin_clip(&Rect::new(0.0, 0.0, 1.0, 1.0).to_path(0.1), place);
        }
        let fade = self.fade;
        // between the four dots around a place
        let dot = |x: i64, y: i64| {
            let i = (y.clamp(0, sh as i64 - 1) as usize * sw + x.clamp(0, sw as i64 - 1) as usize) * 4;
            on_white([data[i], data[i + 1], data[i + 2], data[i + 3]], fade)
        };
        self.bitmap(to, w, h, &mut |x, y| {
            let p = back * Point::new(to.x0 + (x as f64 + 0.5) * to.width() / w as f64, to.y0 + (y as f64 + 0.5) * to.height() / h as f64);
            let (u, v) = (p.x * sw as f64 - 0.5, p.y * sh as f64 - 0.5);
            let (x0, y0) = (u.floor(), v.floor());
            let (fx, fy) = ((u - x0) as f32, (v - y0) as f32);
            let (x0, y0) = (x0 as i64, y0 as i64);
            let all = [dot(x0, y0), dot(x0 + 1, y0), dot(x0, y0 + 1), dot(x0 + 1, y0 + 1)];
            [0, 1, 2].map(|k| {
                let [a, b, c, d] = all.map(|p| f32::from(p[k]));
                ((a * (1.0 - fx) + b * fx) * (1.0 - fy) + (c * (1.0 - fx) + d * fx) * fy).round() as u8
            })
        });
        if turned {
            unsafe { RestoreDC(self.dc, -1) };
        }
    }

    fn clip(&mut self, path: &BezPath, place: Affine) {
        self.before.push(None);
        self.begin_clip(path, self.place * place);
    }
    fn fade(&mut self, how: f32) {
        self.before.push(Some(self.fade));
        self.fade *= how;
    }
    fn end(&mut self) {
        match self.before.pop() {
            Some(None) => {
                unsafe { RestoreDC(self.dc, -1) };
            }
            Some(Some(fade)) => self.fade = fade,
            None => {}
        }
    }
}

/// Paints a sheet the way it goes to a printer, on a picture: for tests. Gives its width
/// and height, and its dots as blue, green, red and nothing.
pub fn to_picture(sheet: Vec2, dots: f64, number: usize, paint: Paint) -> (usize, usize, Vec<u8>) {
    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn CreateCompatibleDC(dc: Handle) -> Handle;
        fn CreateDIBSection(dc: Handle, info: *const BitmapInfo, usage: u32, bits: *mut *mut u8, section: Handle, offset: u32) -> Handle;
        fn GdiFlush() -> i32;
    }
    let (w, h) = ((f64::from(sheet.x) * dots).round() as usize, (f64::from(sheet.y) * dots).round() as usize);
    let info = BitmapInfo { size: 40, width: w as i32, height: -(h as i32), planes: 1, bits: 32, rest: [0; 6] };
    let mut bits: *mut u8 = null_mut();
    // SAFETY: the picture is read before it is given back
    unsafe {
        let dc = CreateCompatibleDC(0);
        let map = CreateDIBSection(dc, &info, 0, &mut bits, 0, 0);
        let before = SelectObject(dc, map);
        SelectObject(dc, GetStockObject(0));
        PatBlt(dc, 0, 0, w as i32, h as i32, 0x00f0_0021);
        let mut fonts = Fonts::default();
        draw(dc, vec2(sheet.x, sheet.y), [dots, dots], [0.0, 0.0], number, paint, &mut fonts);
        GdiFlush();
        let data = if bits.is_null() { Vec::new() } else { std::slice::from_raw_parts(bits, w * h * 4).to_vec() };
        SelectObject(dc, before);
        DeleteObject(map);
        DeleteDC(dc);
        (w, h, data)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheets_and_paper() {
        let a4 = [595.3, 841.9];
        let dots = [600.0 / 72.0; 2];
        let whole = a4.map(|v| v * dots[0]);
        let (off, room) = ([100.0, 100.0], [whole[0] - 200.0, whole[1] - 200.0]);
        assert_eq!(fit(a4, dots, whole, off, room), (1.0, [-100.0, -100.0]));
        // a small sheet in the middle, a slide as large as possible
        let (k, at) = fit([419.5, 595.3], dots, whole, off, room);
        assert_eq!(k, 1.0);
        assert!(at[0] > 0.0 && at[1] > 0.0);
        let (k, _) = fit([400.0, 400.0], dots, whole, off, room);
        assert!((k - room[0] / (400.0 * dots[0])).abs() < 1e-9);
    }
}
