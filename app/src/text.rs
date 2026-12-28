//! Fonts, and text of many fonts and sizes in one line, which egui does not have.

use crate::canvas::{Canvas, Ink};
use egui::{Pos2, Rect, Vec2};
use parley::{
    Alignment, FontContext, FontFamily, FontStyle, FontWeight, GlyphRun, Layout, LayoutContext,
    PositionedLayoutItem, StyleProperty,
};
use std::borrow::Cow;
use std::ops::Range;
use std::sync::Arc;

/// What to take where a font does not exist, or does not have a character
pub const FALLBACK: &str = "'Segoe UI', 'Microsoft YaHei', 'PingFang SC', 'Noto Sans CJK SC', 'DejaVu Sans', sans-serif";

/// Names that fonts have besides the one in a file, and fonts that look nearly the same
#[rustfmt::skip]
const LIKE: &[(&str, &str)] = &[
    ("宋体", "SimSun, 'Noto Serif CJK SC'"), ("SimSun", "'Noto Serif CJK SC'"), ("新宋体", "NSimSun, SimSun, 'Noto Serif CJK SC'"), ("NSimSun", "SimSun, 'Noto Serif CJK SC'"),
    ("黑体", "SimHei, 'Noto Sans CJK SC'"), ("SimHei", "'Noto Sans CJK SC'"),
    ("微软雅黑", "'Microsoft YaHei', 'Noto Sans CJK SC'"), ("Microsoft YaHei", "'Noto Sans CJK SC'"), ("Microsoft YaHei UI", "'Microsoft YaHei', 'Noto Sans CJK SC'"),
    ("微软雅黑 Light", "'Microsoft YaHei Light', 'Microsoft YaHei', 'Noto Sans CJK SC'"),
    ("楷体", "KaiTi, 'AR PL UKai CN', 'Noto Serif CJK SC'"), ("楷体_GB2312", "KaiTi, 'Noto Serif CJK SC'"), ("KaiTi", "'Noto Serif CJK SC'"),
    ("仿宋", "FangSong, 'Noto Serif CJK SC'"), ("仿宋_GB2312", "FangSong, 'Noto Serif CJK SC'"), ("FangSong", "'Noto Serif CJK SC'"),
    ("等线", "DengXian, 'Microsoft YaHei', 'Noto Sans CJK SC'"), ("DengXian", "'Microsoft YaHei', 'Noto Sans CJK SC'"), ("等线 Light", "'DengXian Light', DengXian, 'Microsoft YaHei', 'Noto Sans CJK SC'"),
    ("细明体", "MingLiU, 'Noto Serif CJK TC'"), ("新細明體", "PMingLiU, 'Noto Serif CJK TC'"), ("標楷體", "DFKai-SB, 'Noto Serif CJK TC'"), ("微軟正黑體", "'Microsoft JhengHei', 'Noto Sans CJK TC'"),
    ("ＭＳ 明朝", "'MS Mincho', 'Noto Serif CJK JP'"), ("ＭＳ ゴシック", "'MS Gothic', 'Noto Sans CJK JP'"), ("ＭＳ Ｐゴシック", "'MS PGothic', 'Noto Sans CJK JP'"), ("游ゴシック", "'Yu Gothic', 'Noto Sans CJK JP'"), ("游明朝", "'Yu Mincho', 'Noto Serif CJK JP'"),
    ("맑은 고딕", "'Malgun Gothic', 'Noto Sans CJK KR'"),
    ("Calibri", "Carlito"), ("Calibri Light", "Calibri, Carlito"), ("Cambria", "Caladea"), ("Aptos", "Calibri, Carlito"), ("Aptos Narrow", "Calibri, Carlito"), ("Aptos Display", "Calibri, Carlito"),
    // (what LibreOffice and Google write into files, where it is not there)
    ("Liberation Sans", "Arial"), ("Liberation Serif", "'Times New Roman'"), ("Liberation Mono", "'Courier New'"), ("Carlito", "Calibri"), ("Caladea", "Cambria"),
    ("Arimo", "Arial, 'Liberation Sans'"), ("Tinos", "'Times New Roman', 'Liberation Serif'"), ("Cousine", "'Courier New', 'Liberation Mono'"),
    ("Arial", "'Liberation Sans'"), ("Helvetica", "Arial, 'Liberation Sans'"), ("Times New Roman", "'Liberation Serif'"), ("Times", "'Times New Roman', 'Liberation Serif'"), ("Courier New", "'Liberation Mono'"),
];

/// A font by the name a file gives it, with others to take in its place
pub fn font_stack(name: &str) -> String {
    let name: String = name.chars().filter(|c| !matches!(c, '\'' | '"' | '\\' | ',' | ';') && !c.is_control()).collect();
    match LIKE.iter().find(|(n, _)| n.eq_ignore_ascii_case(&name)) {
        Some((_, like)) => format!("'{name}', {like}, {FALLBACK}"),
        None if name.is_empty() => FALLBACK.to_string(),
        None => format!("'{name}', {FALLBACK}"),
    }
}

/// How a piece of text looks
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// Names of fonts, the best one first, as in CSS
    pub font: Arc<str>,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
    pub color: Ink,
    /// Behind the text
    pub back: Ink,
    /// Added between letters
    pub spacing: f32,
    /// How far above the line, for raised and lowered text
    pub rise: f32,
}

impl Look {
    pub fn new(font: &str, size: f32, color: Ink) -> Look {
        Look {
            font: font.into(),
            size,
            bold: false,
            italic: false,
            underline: false,
            strike: false,
            color,
            back: Ink::NONE,
            spacing: 0.0,
            rise: 0.0,
        }
    }
}

/// Text that is ready to be drawn
#[derive(Clone)]
pub struct Laid {
    pub layout: Layout<Ink>,
    /// Colours behind parts of the text
    backs: Vec<(Range<usize>, Ink)>,
}

pub struct TextEngine {
    pub fonts: FontContext,
    layouts: LayoutContext<Ink>,
    /// For text with formats (`rich`)
    pub rich: LayoutContext<crate::rich::lines::Tag>,
    names: Option<Arc<[String]>>,
    /// Which fonts are made for Chinese, Japanese or Korean
    east: std::collections::HashMap<(u64, u32), bool>,
    /// Lists of fonts of which this computer has none but the last resorts
    missing: std::collections::HashMap<std::rc::Rc<str>, bool>,
}

impl Default for TextEngine {
    fn default() -> Self {
        TextEngine { fonts: FontContext::new(), layouts: LayoutContext::new(), rich: LayoutContext::new(), names: None, east: Default::default(), missing: Default::default() }
    }
}

/// How lines are broken and where they stand
#[derive(Clone, Copy, Debug)]
pub struct Lines {
    pub width: Option<f32>,
    pub align: Alignment,
    /// Of the first line (below zero: of the others)
    pub indent: f32,
    pub height: Option<parley::LineHeight>,
}

impl Default for Lines {
    fn default() -> Self {
        Lines { width: None, align: Alignment::Start, indent: 0.0, height: None }
    }
}

impl TextEngine {
    /// Names of all fonts there are
    pub fn names(&mut self) -> Arc<[String]> {
        self.names
            .get_or_insert_with(|| {
                let mut names: Vec<String> = self.fonts.collection.family_names().map(str::to_string).collect();
                names.retain(|n| !n.starts_with(['.', '@']));
                names.sort_by_key(|n| n.to_lowercase());
                names.dedup();
                names.into()
            })
            .clone()
    }
    /// Is a font made for Chinese, Japanese or Korean text?
    pub fn is_east(&mut self, font: &parley::FontData) -> bool {
        *self.east.entry((font.data.id(), font.index)).or_insert_with(|| {
            use skrifa::MetadataProvider;
            let font = skrifa::FontRef::from_index(font.data.as_ref(), font.index);
            font.is_ok_and(|f| ['中', '한', 'あ'].iter().any(|c| f.charmap().map(*c).is_some_and(|g| g.to_u32() != 0)))
        })
    }
    /// Does another font stand in for the one that a list (see [`font_stack`]) begins with?
    pub fn is_missing(&mut self, stack: &std::rc::Rc<str>) -> bool {
        if let Some(known) = self.missing.get(stack) {
            return *known;
        }
        let wanted = stack.strip_suffix(FALLBACK).unwrap_or(stack);
        let mut names = wanted.split(',').map(|n| n.trim().trim_matches(['\'', '"'])).filter(|n| !n.is_empty()).enumerate();
        // (one of the names of the font itself, not of one that is only like it)
        let there = names.any(|(i, n)| (i == 0 || !n.starts_with("Noto") && !n.starts_with("AR PL")) && self.has(n));
        self.missing.insert(stack.clone(), !there);
        !there
    }
    pub fn has(&mut self, name: &str) -> bool {
        self.fonts.collection.family_id(name).is_some()
    }

    pub fn line(&mut self, text: &str, look: &Look) -> Laid {
        self.lay(text, &[(text.len(), look.clone())], &[], Lines::default())
    }

    /// Lays out one paragraph. The looks are each for so many bytes of the text, and
    /// the boxes (for pictures and tabs) each for one U+FFFC in it.
    pub fn lay(&mut self, text: &str, looks: &[(usize, Look)], boxes: &[parley::InlineBox], lines: Lines) -> Laid {
        let mut builder = self.layouts.ranged_builder(&mut self.fonts, text, 1.0, false);
        let first = looks.first().map(|(_, l)| l);
        if let Some(look) = first {
            for property in properties(look) {
                builder.push_default(property);
            }
        }
        builder.push_default(StyleProperty::WhiteSpaceCollapse(parley::WhiteSpaceCollapse::Preserve));
        builder.push_default(StyleProperty::OverflowWrap(parley::OverflowWrap::Anywhere));
        if let Some(height) = lines.height {
            builder.push_default(StyleProperty::LineHeight(height));
        }
        let mut at = 0;
        let mut backs = Vec::new();
        for (len, look) in looks {
            let range = at..at + len;
            at += len;
            if !look.back.is_none() {
                backs.push((range.clone(), look.back));
            }
            if Some(look) != first && !range.is_empty() {
                for property in properties(look) {
                    builder.push(property, range.clone());
                }
            }
        }
        for b in boxes {
            builder.push_inline_box(b.clone());
        }
        let mut layout = builder.build(text);
        if lines.indent != 0.0 {
            let options = parley::IndentOptions { hanging: lines.indent < 0.0, ..Default::default() };
            layout.set_text_indent(lines.indent.abs(), options);
        }
        // (the alignment counts from the next time lines are broken)
        layout.set_alignment(lines.align, parley::AlignmentOptions::default());
        layout.break_all_lines(lines.width);
        Laid { layout, backs }
    }
}

fn properties(look: &Look) -> impl Iterator<Item = StyleProperty<'_, Ink>> {
    [
        StyleProperty::FontFamily(FontFamily::Source(Cow::Borrowed(&look.font))),
        StyleProperty::FontSize(look.size),
        StyleProperty::FontWeight(if look.bold { FontWeight::BOLD } else { FontWeight::NORMAL }),
        StyleProperty::FontStyle(if look.italic { FontStyle::Italic } else { FontStyle::Normal }),
        StyleProperty::Underline(look.underline),
        StyleProperty::Strikethrough(look.strike),
        StyleProperty::Brush(look.color),
        StyleProperty::LetterSpacing(look.spacing),
    ]
    .into_iter()
}

impl Laid {
    pub fn size(&self) -> Vec2 {
        Vec2::new(self.layout.width(), self.layout.height())
    }

    pub fn draw(&self, canvas: &mut Canvas, at: Pos2) {
        self.draw_lines(canvas, at, 0..self.layout.len());
    }

    /// Draws some of the lines, where they would be if all were drawn.
    pub fn draw_lines(&self, canvas: &mut Canvas, at: Pos2, lines: Range<usize>) {
        for (range, color) in &self.backs {
            for (area, line) in self.areas(range.clone()) {
                if lines.contains(&line) {
                    canvas.fill(area.translate(at.to_vec2()), *color);
                }
            }
        }
        for line in lines.filter_map(|i| self.layout.get(i)) {
            for item in line.items() {
                if let PositionedLayoutItem::GlyphRun(run) = item {
                    draw_run(canvas, &run, at);
                }
            }
        }
    }

    /// Where a part of the text is: a box in each line, with the number of the line
    pub fn areas(&self, range: Range<usize>) -> Vec<(Rect, usize)> {
        let cursor = |i| parley::Cursor::from_byte_index(&self.layout, i, parley::Affinity::Downstream);
        let end = parley::Cursor::from_byte_index(&self.layout, range.end, parley::Affinity::Upstream);
        parley::Selection::new(cursor(range.start), end)
            .geometry(&self.layout)
            .into_iter()
            .map(|(b, line)| (from_box(b), line))
            .collect()
    }

    pub fn caret(&self, index: usize, affinity: parley::Affinity) -> Rect {
        from_box(parley::Cursor::from_byte_index(&self.layout, index, affinity).geometry(&self.layout, 0.0))
    }
}

pub fn from_box(b: parley::BoundingBox) -> Rect {
    Rect::from_min_max(Pos2::new(b.x0 as f32, b.y0 as f32), Pos2::new(b.x1 as f32, b.y1 as f32))
}

fn draw_run(canvas: &mut Canvas, glyphs: &GlyphRun<'_, Ink>, at: Pos2) {
    let run = glyphs.run();
    let style = glyphs.style();
    if style.brush.is_none() {
        return;
    }
    let placed = glyphs.positioned_glyphs().map(|g| vello_cpu::Glyph { id: g.id, x: g.x + at.x, y: g.y + at.y });
    canvas.glyphs(run, placed, style.brush, None);
    let metrics = run.font_metrics();
    let from = at.x + glyphs.offset();
    let base = at.y + glyphs.baseline();
    let mut bar = |line: &parley::layout::Decoration<Ink>, offset: f32, size: f32| {
        let top = base - line.offset.unwrap_or(offset);
        let area = Rect::from_min_size(Pos2::new(from, top), Vec2::new(glyphs.advance(), line.size.unwrap_or(size)));
        canvas.fill(area, line.brush);
    };
    if let Some(line) = &style.underline {
        bar(line, metrics.underline_offset, metrics.underline_size);
    }
    if let Some(line) = &style.strikethrough {
        bar(line, metrics.strikethrough_offset, metrics.strikethrough_size);
    }
}
