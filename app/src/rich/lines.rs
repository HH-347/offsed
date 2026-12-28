//! A paragraph in lines: how wide and high they are, where every letter stands, and
//! where a click or the cursor belongs. Everything is in points of the paper.

use super::doc::{Atom, Marks, OBJECT, Para};
use crate::canvas::{Canvas, Ink};
use crate::text::TextEngine;
use egui::{Pos2, Rect, Vec2, pos2, vec2};
use parley::layout::PositionedLayoutItem;
use parley::{Affinity, FontFamily, FontStyle, FontWeight, InlineBox, InlineBoxKind, Layout, StyleProperty};
use std::borrow::Cow;
use std::collections::HashMap;
use std::ops::Range;
use std::rc::Rc;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Under {
    #[default]
    None,
    Single,
    Double,
    Thick,
    Dotted,
    Dashed,
    Wave,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Caps {
    #[default]
    None,
    All,
    Small,
}

/// How a piece of text looks
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// Names of fonts, the best one first, as in CSS
    pub font: Rc<str>,
    /// The same for Chinese, Japanese and Korean text
    pub east: Rc<str>,
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub under: Under,
    /// One line through it, or two
    pub strike: u8,
    pub color: Ink,
    /// Behind the text
    pub back: Ink,
    pub spacing: f32,
    /// How far above the line, for raised and lowered text
    pub rise: f32,
    /// It is drawn smaller than it is, as raised and lowered text is
    pub small: bool,
    pub caps: Caps,
    /// Letters that leave a gap are moved together, and some are joined. Word does not,
    /// unless it is told to; without this lines would end elsewhere.
    pub kern: bool,
    pub joined: bool,
    /// It takes no room at all
    pub hidden: bool,
}

impl Look {
    pub fn new(font: &str, size: f32) -> Look {
        let font: Rc<str> = crate::text::font_stack(font).into();
        Look { east: font.clone(), font, size, bold: false, italic: false, under: Under::None, strike: 0, color: Ink::BLACK, back: Ink::NONE, spacing: 0.0, rise: 0.0, small: false, caps: Caps::None, kern: true, joined: true, hidden: false }
    }
}

/// What stands in the text for something that is not text
#[derive(Clone, Debug, PartialEq)]
pub enum Shown {
    Text(String, Look),
    /// A picture, or a box in its place, so wide and high
    Picture { key: String, size: Vec2, name: String },
    Nothing,
    /// A new page begins after it
    PageBreak,
    /// Goes to the left, the middle or the right of the line, wherever that is
    Place(TabKind),
}

/// Knows how the text of a document looks
pub trait Dress {
    fn look(&self, para: &Para, marks: &Marks) -> Look;
    fn atom(&self, para: &Para, atom: &Atom, marks: &Marks) -> Shown;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Left,
    Center,
    Right,
    Justify,
    /// The last line, too
    Distribute,
}

/// How far lines are apart
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Leading {
    /// So many times what the fonts say
    Times(f32),
    Exactly(f32),
    AtLeast(f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabKind {
    Left,
    Center,
    Right,
    Decimal,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Filled {
    #[default]
    No,
    Dots,
    Dashes,
    Line,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tab {
    pub at: f32,
    pub kind: TabKind,
    pub fill: Filled,
}

/// What stands before the first line of a paragraph in a list
#[derive(Clone, Debug, PartialEq)]
pub struct Marker {
    pub text: String,
    pub look: Look,
    /// What is between it and the text
    pub gap: MarkerGap,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum MarkerGap {
    /// Up to the next tab stop
    Tab,
    Space,
    None,
    /// The mark is at least this wide
    Wide(f32),
}

/// How a paragraph is set
#[derive(Clone, Debug, PartialEq)]
pub struct Setting {
    pub align: Align,
    pub left: f32,
    pub right: f32,
    /// Of the first line, from `left`
    pub first: f32,
    pub leading: Leading,
    /// Lines take whole lines of a grid this high
    pub grid: Option<f32>,
    pub tabs: Vec<Tab>,
    pub every_tab: f32,
    pub marker: Option<Marker>,
    pub wrap: bool,
    /// For Chinese, Japanese and Korean fonts Word adds three tenths to the height
    pub east_extra: bool,
    /// The lines run down, and Chinese characters stand upright in them
    pub upright: bool,
}

impl Default for Setting {
    fn default() -> Self {
        Setting { align: Align::Left, left: 0.0, right: 0.0, first: 0.0, leading: Leading::Times(1.0), grid: None, tabs: Vec::new(), every_tab: 36.0, marker: None, wrap: true, east_extra: true, upright: false }
    }
}

/// Which of the looks a piece of text has
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Tag(pub u32);

/// One line: where its top is, how high it is, and where the letters stand in it
#[derive(Clone, Debug)]
pub struct Line {
    pub top: f32,
    pub height: f32,
    pub baseline: f32,
    /// The part of the shown text that is on it
    range: Range<usize>,
}

impl Line {
    pub fn bottom(&self) -> f32 {
        self.top + self.height
    }
}

/// Something in the text that takes room
#[derive(Clone, Debug, PartialEq)]
enum Boxed {
    Tab(Filled),
    Picture { key: String, name: String },
}

/// An atom in the paragraph and what is shown for it
#[derive(Clone, Copy, Debug)]
struct Piece {
    at: usize,
    shown: usize,
    shown_len: usize,
}

pub struct Lines {
    layout: Layout<Tag>,
    looks: Vec<Look>,
    pub lines: Vec<Line>,
    pub height: f32,
    /// Where the lines begin, from the left edge of the column
    pub x: f32,
    pub width: f32,
    text: String,
    pieces: Vec<Piece>,
    boxes: Vec<Boxed>,
    marker: Option<(Layout<Tag>, f32)>,
    align: Align,
    upright: bool,
    /// After which lines a new page begins; the number of lines if after the paragraph
    pub breaks: Vec<usize>,
}

fn is_east(c: char) -> bool {
    matches!(c, '\u{1100}'..='\u{11ff}' | '\u{2e80}'..='\u{a4cf}' | '\u{ac00}'..='\u{d7ff}' | '\u{f900}'..='\u{faff}' | '\u{fe30}'..='\u{fe4f}' | '\u{ff00}'..='\u{ffef}' | '\u{20000}'..='\u{3ffff}')
}
/// Characters that Chinese and western fonts both have, in another shape
fn is_shared(c: char) -> bool {
    matches!(c, '“' | '”' | '‘' | '’' | '…' | '—' | '·' | '×' | '°' | '±' | '÷' | '§' | '¶')
}

/// Collects the text that is shown, and how it looks
#[derive(Default)]
struct Builder {
    wrap: bool,
    upright: bool,
    text: String,
    looks: Vec<Look>,
    /// So many bytes with a look
    runs: Vec<(usize, u32)>,
    boxes: Vec<(InlineBox, Boxed)>,
    /// Boxes that stand for a place in the line
    places: HashMap<usize, TabKind>,
    pieces: Vec<Piece>,
    breaks: Vec<usize>,
}

impl Builder {
    fn tag(&mut self, look: Look) -> u32 {
        if let Some(i) = self.looks.iter().rposition(|l| *l == look) {
            return i as u32;
        }
        self.looks.push(look);
        self.looks.len() as u32 - 1
    }
    fn run(&mut self, len: usize, tag: u32) {
        match self.runs.last_mut() {
            Some(r) if r.1 == tag => r.0 += len,
            _ => self.runs.push((len, tag)),
        }
    }
    fn words(&mut self, text: &str, look: &Look) {
        let mut before_east = self.text.chars().next_back().is_some_and(is_east);
        let mut chars = text.char_indices().peekable();
        let mut from = 0;
        let mut now: Option<(bool, bool)> = None; // written in the eastern font, as a small capital
        while let Some((i, c)) = chars.next() {
            let next_east = chars.peek().is_some_and(|(_, n)| is_east(*n));
            let east = is_east(c) || is_shared(c) && (before_east || next_east) || (now.is_some_and(|n| n.0) && c == ' ' && next_east);
            let small = look.caps == Caps::Small && c.is_lowercase();
            if !is_shared(c) && c != ' ' {
                before_east = is_east(c);
            }
            if now != Some((east, small)) {
                self.piece(&text[from..i], look, now);
                from = i;
                now = Some((east, small));
            }
        }
        self.piece(&text[from..], look, now);
    }
    fn piece(&mut self, text: &str, look: &Look, how: Option<(bool, bool)>) {
        let Some((east, small)) = how.filter(|_| !text.is_empty()) else { return };
        let mut look = look.clone();
        if east {
            look.font = look.east.clone();
        }
        if small {
            look.size *= 0.8;
        }
        if small || look.caps == Caps::All {
            for c in text.chars() {
                // (a letter whose capital is longer stays as it is, so that places in the text fit)
                let mut up = c.to_uppercase();
                match (up.next(), up.next()) {
                    (Some(u), None) if u.len_utf8() == c.len_utf8() => self.text.push(u),
                    _ => self.text.push(c),
                }
            }
        } else {
            self.text.push_str(text);
        }
        look.caps = Caps::None;
        look.east = look.font.clone();
        let tag = self.tag(look);
        self.run(text.len(), tag);
    }
    fn boxed(&mut self, what: Boxed, size: Vec2, look: &Look) {
        let id = self.boxes.len() as u64;
        self.boxes.push((InlineBox { id, kind: InlineBoxKind::InFlow, index: self.text.len(), width: size.x, height: size.y, baseline: None, vertical_align: parley::VerticalAlign::default() }, what));
        self.text.push(OBJECT);
        let tag = self.tag(look.clone());
        self.run(OBJECT.len_utf8(), tag);
    }
}

fn build(engine: &mut TextEngine, b: &Builder) -> Layout<Tag> {
    let mut builder = engine.rich.ranged_builder(&mut engine.fonts, &b.text, 1.0, false);
    builder.push_default(StyleProperty::WhiteSpaceCollapse(parley::WhiteSpaceCollapse::Preserve));
    // (a long word is only broken where nothing else helps, and says how wide it wants to be)
    builder.push_default(StyleProperty::OverflowWrap(parley::OverflowWrap::BreakWord));
    if !b.wrap {
        builder.push_default(StyleProperty::TextWrapMode(parley::TextWrapMode::NoWrap));
    }
    let mut at = 0;
    for (len, tag) in &b.runs {
        let look = &b.looks[*tag as usize];
        let range = at..at + len;
        at += len;
        let size = if look.small { look.size * 0.66 } else { look.size };
        builder.push(StyleProperty::FontFamily(FontFamily::Source(Cow::Borrowed(&look.font))), range.clone());
        builder.push(StyleProperty::FontSize(size.max(0.5)), range.clone());
        if look.bold {
            builder.push(StyleProperty::FontWeight(FontWeight::BOLD), range.clone());
        }
        if look.italic {
            builder.push(StyleProperty::FontStyle(FontStyle::Italic), range.clone());
        }
        if look.spacing != 0.0 {
            builder.push(StyleProperty::LetterSpacing(look.spacing), range.clone());
        }
        // (in upright text brackets and commas have other shapes)
        let features = match (b.upright, look.kern, look.joined) {
            (true, ..) => "\"vert\" 1",
            (_, true, true) => "",
            (_, true, false) => "\"liga\" 0, \"clig\" 0",
            (_, false, true) => "\"kern\" 0",
            (_, false, false) => "\"kern\" 0, \"liga\" 0, \"clig\" 0",
        };
        if !features.is_empty() {
            builder.push(StyleProperty::FontFeatures(parley::FontFeatures::Source(Cow::Borrowed(features))), range.clone());
        }
        builder.push(StyleProperty::Brush(Tag(*tag)), range);
    }
    for (one, _) in &b.boxes {
        builder.push_inline_box(one.clone());
    }
    builder.build(&b.text)
}

/// Where a place in the text is from the start of its line, and which line that is
fn place(layout: &Layout<Tag>, at: usize, after: bool) -> (f32, usize) {
    let cursor = parley::Cursor::from_byte_index(layout, at, if after { Affinity::Downstream } else { Affinity::Upstream });
    let cluster = if after { cursor.downstream_cluster(layout).or(cursor.upstream_cluster(layout)) } else { cursor.upstream_cluster(layout).or(cursor.downstream_cluster(layout)) };
    (cursor.geometry(layout, 0.0).x0 as f32, cluster.map_or(0, |c| c.path().line_index()))
}

impl Lines {
    /// Lays out a paragraph in a column this wide.
    pub fn new(engine: &mut TextEngine, para: &Para, set: &Setting, column: f32, dress: &dyn Dress) -> Lines {
        let mut b = Builder { wrap: set.wrap, upright: set.upright, ..Builder::default() };
        let c = &para.content;
        let (mut at, mut atoms) = (0, c.atoms.iter());
        let last = c.text.len();
        let mut gone = false;
        for r in &c.runs {
            let look = dress.look(para, &r.marks);
            let mut rest = &c.text[at..at + r.len];
            if look.hidden {
                atoms.by_ref().take(rest.matches(OBJECT).count()).for_each(drop);
                at += r.len;
                gone = true;
                continue;
            }
            while !rest.is_empty() {
                let to = rest.find([OBJECT, '\t', '\n']).unwrap_or(rest.len());
                b.words(&rest[..to], &look);
                at += to;
                rest = &rest[to..];
                let Some(x) = rest.chars().next() else { break };
                match x {
                    '\t' => {
                        b.pieces.push(Piece { at, shown: b.text.len(), shown_len: OBJECT.len_utf8() });
                        b.boxed(Boxed::Tab(Filled::No), Vec2::ZERO, &look);
                    }
                    '\n' => {
                        b.text.push('\n');
                        let tag = b.tag(look.clone());
                        b.run(1, tag);
                    }
                    _ => {
                        let shown = b.text.len();
                        match atoms.next().map_or(Shown::Nothing, |a| dress.atom(para, a, &r.marks)) {
                            Shown::Text(text, look) => {
                                // (what stands for one thing has no tabs of its own)
                                let text: String = text.replace(['\r', '\u{b}'], "\n").chars().map(|c| if c != '\n' && c.is_control() || c == OBJECT { ' ' } else { c }).collect();
                                b.words(&text, &look);
                            }
                            Shown::Picture { key, size, name } => b.boxed(Boxed::Picture { key, name }, size, &look),
                            Shown::Nothing => {}
                            Shown::PageBreak => {
                                b.breaks.push(b.text.len());
                                if at + x.len_utf8() < last {
                                    b.text.push('\n');
                                    let tag = b.tag(look.clone());
                                    b.run(1, tag);
                                }
                            }
                            Shown::Place(kind) => {
                                b.places.insert(b.boxes.len(), kind);
                                b.boxed(Boxed::Tab(Filled::No), Vec2::ZERO, &look);
                            }
                        }
                        b.pieces.push(Piece { at, shown, shown_len: b.text.len() - shown });
                    }
                }
                at += x.len_utf8();
                rest = &rest[x.len_utf8()..];
            }
        }
        // an empty line is as high as text on it would be
        let empty = b.text.is_empty();
        if empty {
            let look = dress.look(para, &super::doc::marks_from(para.attr("typed")));
            b.words("x", &look);
        }

        // the list mark, and where the text of the first line begins after it
        let mut start = set.left + set.first;
        let mut marker = None;
        if let Some(m) = &set.marker {
            let mut one = Builder::default();
            one.words(&m.text, &m.look);
            let base = b.looks.len() as u32;
            for r in &mut one.runs {
                r.1 += base;
            }
            let looks = one.looks.clone();
            b.looks.extend(looks);
            let mut shifted = Builder { text: one.text, runs: one.runs, looks: Vec::new(), ..Builder::default() };
            shifted.looks = b.looks.clone();
            let mut layout = build(engine, &shifted);
            layout.break_all_lines(None);
            let end = start + layout.full_width();
            let to = match m.gap {
                MarkerGap::None => end,
                MarkerGap::Space => end + m.look.size * 0.25,
                MarkerGap::Tab => next_stop(set, end - 0.01).at,
                MarkerGap::Wide(w) => end.max(start + w),
            };
            marker = Some((layout, start));
            start = to;
        }
        let mut width = (column - set.left - set.right).max(8.0);
        let x = set.left;
        let indent = start - x;

        let mut layout = build(engine, &b);
        if b.boxes.iter().any(|(_, b)| matches!(b, Boxed::Tab(_))) {
            width = set_tabs(engine, &mut b, &mut layout, set, indent, width);
        }
        finish(&mut layout, set, indent, width);

        let mut lines = Lines { layout, looks: b.looks, lines: Vec::new(), height: 0.0, x, width, text: b.text, pieces: b.pieces, boxes: b.boxes.into_iter().map(|(_, b)| b).collect(), marker, align: set.align, upright: set.upright, breaks: Vec::new() };
        lines.measure(engine, set, empty);
        lines.breaks = b.breaks.iter().map(|at| if *at + 1 >= lines.text.len() + 1 { lines.lines.len() } else { lines.line_of(*at, false) + 1 }).collect();
        if empty {
            lines.text.clear();
            for l in &mut lines.lines {
                l.range = 0..0;
            }
            if gone {
                // (all of it is hidden: it is not even an empty line)
                lines.lines.iter_mut().for_each(|l| l.height = 0.0);
                lines.height = 0.0;
            }
        }
        lines
    }

    /// How high the lines are, and where the letters stand in them
    fn measure(&mut self, engine: &mut TextEngine, set: &Setting, empty: bool) {
        let _ = empty;
        let mut top = 0.0;
        for line in self.layout.lines() {
            let (mut up, mut down, mut natural) = (0.0f32, 0.0f32, 0.0f32);
            let mut picture = 0.0f32;
            for item in line.items() {
                match item {
                    PositionedLayoutItem::GlyphRun(g) => {
                        let run = g.run();
                        let m = run.font_metrics();
                        let look = &self.looks[g.style().brush.0 as usize];
                        // raised and lowered text does not make a line higher
                        let k = look.size / run.font_size().max(0.1);
                        let (mut a, mut d, mut gap) = (m.ascent * k, m.descent * k, m.leading * k);
                        let mut extra = 1.0;
                        if set.east_extra && engine.is_east(run.font()) {
                            extra = 1.3;
                            if engine.is_missing(&look.font) {
                                // like the usual Chinese fonts of Windows, not like the one
                                // that stands in: its lines can be half as high again
                                (a, d, gap) = (look.size * 0.86, look.size * 0.14, 0.0);
                            }
                        }
                        up = up.max(a);
                        down = down.max(d);
                        natural = natural.max((a + d + gap) * extra);
                    }
                    PositionedLayoutItem::InlineBox(b) => picture = picture.max(b.height),
                }
            }
            if natural == 0.0 && picture == 0.0 {
                // nothing but a line break: as high as the text before it
                let look = line.runs().next().map(|r| (r.font_metrics().ascent, r.font_metrics().descent, r.font_metrics().leading));
                let (a, d, l) = look.unwrap_or((9.0, 3.0, 0.0));
                (up, down, natural) = (a, d, a + d + l);
            }
            natural = natural.max(up + down);
            let gridded = |h: f32| set.grid.map_or(h, |g| (h / g - 0.01).ceil().max(1.0) * g);
            let height = match set.leading {
                Leading::Exactly(h) => h,
                Leading::Times(x) => gridded(natural) * x,
                Leading::AtLeast(h) => gridded(natural).max(h),
            };
            // the letters are in the middle of the line
            let mut baseline = (height - up - down) / 2.0 + up;
            let mut height = height;
            if picture > 0.0 && !matches!(set.leading, Leading::Exactly(_)) {
                let missing = picture - baseline;
                if missing > 0.0 {
                    let all = gridded(height + missing);
                    baseline += all - height;
                    height = all;
                }
            }
            self.lines.push(Line { top, height, baseline, range: line.text_range() });
            top += height;
        }
        self.height = top;
    }

    /// How wide it has to be for its longest word
    pub fn least_width(&self) -> f32 {
        self.layout.calculate_content_widths().min
    }

    // ------------------------------------------------------------ places

    fn shown(&self, at: usize) -> usize {
        let mut shift = 0isize;
        for p in &self.pieces {
            let len = if self.is_tab(p) { 1 } else { OBJECT.len_utf8() };
            if at <= p.at {
                break;
            }
            // (what is one place in the paragraph can be many letters)
            shift = (p.shown + p.shown_len) as isize - (p.at + len) as isize;
        }
        (at as isize + shift).clamp(0, self.text.len() as isize) as usize
    }
    /// A tab is one byte long in the paragraph; everything else that stands for something
    /// is as long as the character for it.
    fn is_tab(&self, p: &Piece) -> bool {
        p.shown_len == OBJECT.len_utf8() && self.tabs().any(|t| t == p.shown)
    }
    fn tabs(&self) -> impl Iterator<Item = usize> + '_ {
        let mut boxes = self.boxes.iter();
        self.text.match_indices(OBJECT).filter_map(move |(i, _)| matches!(boxes.next(), Some(Boxed::Tab(_))).then_some(i))
    }

    /// The place in the paragraph for one in the text that is shown
    fn at(&self, shown: usize) -> usize {
        let mut shift = 0isize;
        for p in &self.pieces {
            if shown <= p.shown {
                break;
            }
            let len = if self.is_tab(p) { 1 } else { OBJECT.len_utf8() };
            let end = p.shown + p.shown_len;
            if shown < end {
                // in the middle of what stands for one thing: before or after it
                return if shown - p.shown < p.shown_len / 2 { p.at } else { p.at + len };
            }
            shift = (p.at + len) as isize - end as isize;
        }
        (shown as isize + shift).max(0) as usize
    }

    fn line_of(&self, shown: usize, at_end: bool) -> usize {
        let last = self.lines.len().saturating_sub(1);
        self.lines.iter().position(|l| shown < l.range.end || at_end && shown == l.range.end && shown > l.range.start).unwrap_or(last)
    }
    /// The number of the line a place is on; at the place where a line is broken `at_end`
    /// tells which one
    pub fn line_at(&self, at: usize, at_end: bool) -> usize {
        self.line_of(self.shown(at), at_end)
    }
    /// The places where a line begins and ends
    pub fn ends_of(&self, line: usize) -> (usize, usize) {
        let Some(l) = self.lines.get(line) else { return (0, 0) };
        let mut end = l.range.end;
        if self.text[..end].ends_with('\n') && end > l.range.start {
            end -= 1;
        }
        (self.at(l.range.start), self.at(end))
    }

    /// Where the cursor stands, from the left edge of the column
    pub fn caret(&self, at: usize, at_end: bool) -> Rect {
        let shown = self.shown(at);
        let line = self.line_of(shown, at_end);
        let l = &self.lines[line];
        let x = if self.text.is_empty() { self.empty_x() } else { place(&self.layout, shown, !(at_end && shown == l.range.end)).0 };
        // as high as the letters, not as the line
        let (up, down) = self.letters(shown).unwrap_or((l.baseline, l.height - l.baseline));
        let base = l.top + l.baseline;
        Rect::from_min_max(pos2(self.x + x, base - up), pos2(self.x + x, base + down))
    }
    fn empty_x(&self) -> f32 {
        // (the letter that stands for an empty line has its middle in the middle)
        let Some(line) = self.layout.get(0) else { return 0.0 };
        let m = line.metrics();
        m.offset + match self.align {
            Align::Center => m.advance / 2.0,
            Align::Right => m.advance,
            _ => 0.0,
        }
    }
    /// How high letters at a place are, above and below the line they stand on
    fn letters(&self, shown: usize) -> Option<(f32, f32)> {
        let cursor = parley::Cursor::from_byte_index(&self.layout, shown, Affinity::Upstream);
        let cluster = cursor.upstream_cluster(&self.layout).or(cursor.downstream_cluster(&self.layout))?;
        let m = *cluster.run().font_metrics();
        Some((m.ascent, m.descent))
    }

    /// The place closest to a point: where it is in the paragraph, and whether that is the
    /// end of a line that goes on
    pub fn hit(&self, p: Pos2) -> (usize, bool) {
        if self.text.is_empty() || self.lines.is_empty() {
            return (0, false);
        }
        let i = self.lines.iter().position(|l| p.y < l.bottom()).unwrap_or(self.lines.len() - 1);
        self.hit_line(i, p.x)
    }
    pub fn hit_line(&self, i: usize, x: f32) -> (usize, bool) {
        let (Some(line), Some(l)) = (self.layout.get(i), self.lines.get(i)) else { return (0, false) };
        if self.text.is_empty() {
            return (0, false);
        }
        let m = line.metrics();
        let y = m.block_min_coord + 0.5 * (m.block_max_coord - m.block_min_coord);
        let cursor = parley::Cursor::from_point(&self.layout, x - self.x, y);
        let mut index = cursor.index().clamp(l.range.start, l.range.end);
        // the line break itself is not a place to go to
        if index == l.range.end && self.text[l.range.clone()].ends_with('\n') {
            index -= 1;
        }
        let end = index == l.range.end && i + 1 < self.lines.len();
        (self.at(index), end)
    }

    /// Where a part of the paragraph is: a box for each line
    pub fn areas(&self, range: Range<usize>) -> Vec<(usize, Rect)> {
        let (a, b) = (self.shown(range.start), self.shown(range.end));
        if a >= b || self.text.is_empty() {
            return Vec::new();
        }
        let start = parley::Cursor::from_byte_index(&self.layout, a, Affinity::Downstream);
        let end = parley::Cursor::from_byte_index(&self.layout, b, Affinity::Upstream);
        let boxes = parley::Selection::new(start, end).geometry(&self.layout);
        boxes
            .into_iter()
            .filter_map(|(r, i)| {
                let l = self.lines.get(i)?;
                Some((i, Rect::from_min_max(pos2(self.x + r.x0 as f32, l.top), pos2(self.x + r.x1 as f32, l.bottom()))))
            })
            .collect()
    }

    /// The pictures: for which place each stands, where it is, what it shows
    pub fn pictures(&self) -> Vec<(usize, Rect, &str, &str)> {
        let mut found = Vec::new();
        for (i, line) in self.layout.lines().enumerate() {
            for item in line.items() {
                let PositionedLayoutItem::InlineBox(b) = item else { continue };
                if let Some(Boxed::Picture { key, name }) = self.boxes.get(b.id as usize) {
                    let bottom = self.lines[i].top + self.lines[i].baseline;
                    let place = Rect::from_min_size(pos2(self.x + b.x, bottom - b.height), vec2(b.width, b.height));
                    let shown = self.text.match_indices(OBJECT).nth(b.id as usize).map_or(0, |(i, _)| i);
                    let at = self.pieces.iter().find(|p| p.shown == shown).map_or(0, |p| p.at);
                    found.push((at, place, key.as_str(), name.as_str()));
                }
            }
        }
        found
    }

    // ------------------------------------------------------------ painting

    /// Paints some of the lines, where they would be if all were painted. Pictures are
    /// painted by `picture`.
    pub fn draw(&self, canvas: &mut Canvas, at: Pos2, lines: Range<usize>, picture: &mut dyn FnMut(&mut Canvas, Rect, &str, &str)) {
        if let (true, Some((marker, x)), Some(first)) = (lines.start == 0, &self.marker, self.lines.first()) {
            if let Some(line) = marker.lines().next() {
                self.draw_line(canvas, &line, first, pos2(at.x + x, at.y), true, &mut |_, _, _, _| {});
            }
        }
        if self.text.is_empty() {
            return;
        }
        for i in lines {
            if let (Some(line), Some(l)) = (self.layout.get(i), self.lines.get(i)) {
                self.draw_line(canvas, &line, l, pos2(at.x + self.x, at.y), false, picture);
            }
        }
    }

    fn draw_line(&self, canvas: &mut Canvas, line: &parley::Line<'_, Tag>, l: &Line, at: Pos2, is_marker: bool, picture: &mut dyn FnMut(&mut Canvas, Rect, &str, &str)) {
        let base = at.y + l.top + l.baseline;
        // colours behind the text first
        for item in line.items() {
            if let PositionedLayoutItem::GlyphRun(g) = item {
                let look = &self.looks[g.style().brush.0 as usize];
                if !look.back.is_none() {
                    let m = g.run().font_metrics();
                    let place = Rect::from_min_max(pos2(at.x + g.offset(), base - m.ascent - look.rise), pos2(at.x + g.offset() + g.advance(), base + m.descent - look.rise));
                    canvas.fill(place, look.back);
                }
            }
        }
        for item in line.items() {
            match item {
                PositionedLayoutItem::GlyphRun(g) => {
                    let run = g.run();
                    let look = &self.looks[g.style().brush.0 as usize];
                    let y = base - look.rise;
                    let down = y - g.baseline();
                    let glyphs = g.positioned_glyphs().map(|p| vello_cpu::Glyph { id: p.id, x: p.x + at.x, y: p.y + down });
                    let m = run.font_metrics();
                    let east = |r: Range<usize>| self.text.get(r).and_then(|t| t.chars().next()).is_some_and(|c| is_east(c) || is_shared(c));
                    let turn = (self.upright && !is_marker && east(run.text_range())).then(|| {
                        // back upright, around the middle of the character
                        let middle = vello_cpu::kurbo::Point::new(f64::from(run.font_size()) / 2.0, f64::from(m.descent - m.ascent) / 2.0);
                        vello_cpu::kurbo::Affine::rotate_about(-std::f64::consts::FRAC_PI_2, middle)
                    });
                    canvas.glyphs(run, glyphs, look.color, turn);
                    let (from, to) = (at.x + g.offset(), at.x + g.offset() + g.advance());
                    if look.under != Under::None {
                        underline(canvas, from, to, y - m.underline_offset, m.underline_size.max(look.size / 24.0), look);
                    }
                    let thick = m.strikethrough_size.max(look.size / 24.0);
                    let middle = y - m.strikethrough_offset;
                    match look.strike {
                        0 => {}
                        1 => canvas.fill(Rect::from_min_max(pos2(from, middle), pos2(to, middle + thick)), look.color),
                        _ => {
                            for d in [-thick, thick] {
                                canvas.fill(Rect::from_min_max(pos2(from, middle + d), pos2(to, middle + d + thick)), look.color);
                            }
                        }
                    }
                }
                PositionedLayoutItem::InlineBox(b) if !is_marker => {
                    let place = Rect::from_min_size(pos2(at.x + b.x, base - b.height), vec2(b.width, b.height));
                    match self.boxes.get(b.id as usize) {
                        Some(Boxed::Picture { key, name }) => picture(canvas, place, key, name),
                        Some(Boxed::Tab(fill)) => {
                            let color = self.tab_look(b.id as usize).map_or(Ink::BLACK, |l| l.color);
                            leader(canvas, place.min.x, place.max.x, base, *fill, color);
                            if let Some(look) = self.tab_look(b.id as usize).filter(|l| l.under != Under::None) {
                                underline(canvas, place.min.x, place.max.x, base + look.size * 0.1, look.size / 18.0, look);
                            }
                        }
                        None => {}
                    }
                }
                _ => {}
            }
        }
    }
    fn tab_look(&self, id: usize) -> Option<&Look> {
        let at = self.text.match_indices(OBJECT).nth(id)?.0;
        let cluster = parley::layout::Cluster::from_byte_index(&self.layout, at)?;
        self.looks.get(cluster.style().brush.0 as usize)
    }
}

fn underline(canvas: &mut Canvas, from: f32, to: f32, y: f32, thick: f32, look: &Look) {
    let color = look.color;
    let bar = |canvas: &mut Canvas, a: f32, b: f32, y: f32, h: f32| canvas.fill(Rect::from_min_max(pos2(a, y), pos2(b, y + h)), color);
    match look.under {
        Under::None => {}
        Under::Single => bar(canvas, from, to, y, thick),
        Under::Thick => bar(canvas, from, to, y, thick * 2.0),
        Under::Double => {
            bar(canvas, from, to, y, thick * 0.8);
            bar(canvas, from, to, y + thick * 2.0, thick * 0.8);
        }
        Under::Dotted | Under::Dashed => {
            let (on, off) = if look.under == Under::Dotted { (thick, thick * 1.6) } else { (thick * 4.0, thick * 2.5) };
            let mut x = from;
            while x < to {
                bar(canvas, x, (x + on).min(to), y, thick);
                x += on + off;
            }
        }
        Under::Wave => {
            let mut path = vello_cpu::kurbo::BezPath::new();
            let step = thick * 2.2;
            let (mut x, mut up) = (from, false);
            path.move_to((f64::from(x), f64::from(y + thick)));
            while x < to {
                x = (x + step).min(to);
                path.line_to((f64::from(x), f64::from(if up { y + thick } else { y + thick * 2.6 })));
                up = !up;
            }
            canvas.stroke_path(&path, vello_cpu::kurbo::Stroke::new(f64::from(thick) * 0.8), color);
        }
    }
}

/// What a tab is filled with, as in a table of contents
fn leader(canvas: &mut Canvas, from: f32, to: f32, base: f32, fill: Filled, color: Ink) {
    let (on, off, y) = match fill {
        Filled::No => return,
        Filled::Dots => (0.9, 2.9, base - 1.0),
        Filled::Dashes => (2.4, 2.4, base - 3.0),
        Filled::Line => (to - from, 0.0, base + 0.8),
    };
    // (dots of all lines are below each other)
    let step = on + off;
    let mut x = if fill == Filled::Line { from } else { (from / step).ceil() * step + 1.0 };
    while x + on <= to {
        canvas.fill(Rect::from_min_size(pos2(x, y), vec2(on, 0.8)), color);
        x += step.max(0.1);
    }
}

fn finish(layout: &mut Layout<Tag>, set: &Setting, indent: f32, width: f32) {
    // (below nothing: a first line that begins further left than the others)
    if indent != 0.0 {
        layout.set_text_indent(indent, parley::IndentOptions::default());
    }
    let align = match set.align {
        Align::Left => parley::Alignment::Left,
        Align::Center => parley::Alignment::Center,
        Align::Right => parley::Alignment::Right,
        Align::Justify | Align::Distribute => parley::Alignment::Justify,
    };
    let last = (set.align == Align::Distribute).then_some(parley::Alignment::Justify);
    // (it counts from the next time lines are broken)
    layout.set_alignment(align, parley::AlignmentOptions { last_line_alignment: last, align_when_overflowing: !set.wrap });
    layout.break_all_lines(Some(width));
}

/// The tab stop after a place, both from the left edge of the column
fn next_stop(set: &Setting, x: f32) -> Tab {
    if let Some(t) = set.tabs.iter().find(|t| t.at > x + 0.4) {
        return *t;
    }
    if set.left > x + 0.4 {
        return Tab { at: set.left, kind: TabKind::Left, fill: Filled::No };
    }
    let every = set.every_tab.max(1.0);
    Tab { at: ((x / every + 0.01).floor() + 1.0) * every, kind: TabKind::Left, fill: Filled::No }
}

/// Gives every tab the width to its stop. Gives how wide the lines are to be: more than
/// before if a stop is further right than the text goes.
fn set_tabs(engine: &mut TextEngine, b: &mut Builder, layout: &mut Layout<Tag>, set: &Setting, indent: f32, width: f32) -> f32 {
    let tabs: Vec<usize> = (0..b.boxes.len()).filter(|i| matches!(b.boxes[*i].1, Boxed::Tab(_))).collect();
    let mut wide = width;
    let object = OBJECT.len_utf8();
    let mut again = 0;
    // first as if there was room for everything in one line; then as the lines really are
    let mut one_line = true;
    let mut n = 0;
    while n < tabs.len() && again < 40 {
        again += 1;
        if one_line {
            layout.break_all_lines(None);
        } else {
            finish(layout, &Setting { align: Align::Left, ..set.clone() }, indent, wide);
        }
        let mut changed = false;
        while n < tabs.len() {
            let i = tabs[n];
            let index = b.boxes[i].0.index;
            let (x, line) = place(layout, index, true);
            // from the left edge of the column
            let first = if one_line { !b.text[..index].contains('\n') } else { line == 0 };
            let x = set.left + x + if one_line && first { indent } else { 0.0 };
            let room = set.left + width;
            let stop = match b.places.get(&i) {
                Some(kind) => Tab { at: match kind { TabKind::Center => (set.left + room + set.right) / 2.0, TabKind::Right => room + set.right, _ => set.left }, kind: *kind, fill: Filled::No },
                None => next_stop(set, x),
            };
            let mut w = stop.at - x;
            if stop.kind != TabKind::Left {
                // the text after it, up to the next tab, ends there or stands around it
                let next = b.text[index + object..].find([OBJECT, '\n']).map_or(b.text.len(), |j| {
                    let j = index + object + j;
                    // (a picture belongs to the text)
                    if b.text[j..].starts_with(OBJECT) && !tabs.iter().any(|t| b.boxes[*t].0.index == j) { b.text.len() } else { j }
                });
                let point = if stop.kind == TabKind::Decimal { b.text[index + object..next].find(['.', ',']).map_or(next, |j| index + object + j) } else { next };
                let (from, l1) = place(layout, index + object, true);
                let (to, l2) = place(layout, point, false);
                let text = if l1 == l2 { to - from } else { 0.0 };
                w -= if stop.kind == TabKind::Center { text / 2.0 } else { text };
                // a stop further right than the text goes: the line goes on into the margin
                if stop.at > room + 0.5 {
                    wide = wide.max(stop.at - set.left + 1.0);
                } else {
                    w -= 0.05;
                }
            }
            let w = w.max(0.0);
            b.boxes[i].1 = Boxed::Tab(stop.fill);
            n += 1;
            if (b.boxes[i].0.width - w).abs() > 0.1 {
                b.boxes[i].0.width = w;
                changed = true;
                break;
            }
        }
        if changed {
            *layout = build(engine, b);
        }
        if n == tabs.len() && one_line {
            layout.break_all_lines(None);
            let fits = layout.lines().enumerate().all(|(i, l)| l.metrics().advance + if i == 0 { indent } else { 0.0 } <= wide + 0.5);
            if !fits {
                // it takes more than one line: once more, with the lines as they are
                one_line = false;
                n = 0;
            }
        }
    }
    wide
}

#[cfg(test)]
mod tests {
    use super::super::doc::{Content, Doc, no_marks};
    use super::*;
    use serde_json::json;

    struct Plain;
    impl Dress for Plain {
        fn look(&self, _: &Para, marks: &Marks) -> Look {
            Look { bold: marks.iter().any(|m| m.kind == super::super::doc::Kind::Bold), ..Look::new("Liberation Sans", 10.0) }
        }
        fn atom(&self, _: &Para, atom: &Atom, _: &Marks) -> Shown {
            match atom.kind.as_str() {
                "image" => Shown::Picture { key: "a".into(), size: vec2(30.0, 40.0), name: String::new() },
                "page_break" => Shown::PageBreak,
                _ => Shown::Text(atom.text("label").into(), Look::new("Liberation Sans", 10.0)),
            }
        }
    }
    fn lay(text: &str, set: Setting, width: f32) -> Lines {
        let para = Para { content: Content::plain(text, &no_marks()), ..Para::default() };
        Lines::new(&mut TextEngine::default(), &para, &set, width, &Plain)
    }

    #[test]
    fn breaks_lines() {
        let l = lay("one two three four five six", Setting::default(), 60.0);
        assert!(l.lines.len() > 2);
        assert!((l.height - l.lines.iter().map(|l| l.height).sum::<f32>()).abs() < 0.01);
        // the end of a line and the start of the next one are the same place
        let (_, end) = l.ends_of(0);
        let (a, b) = (l.caret(end, true), l.caret(end, false));
        assert!(a.min.y < b.min.y && a.min.x > b.min.x);
        assert!(a.height() > 10.0 && a.height() < 12.5);
        assert_eq!(l.hit(pos2(500.0, 1.0)), (end, true));
        assert_eq!(l.hit(pos2(-5.0, l.height + 9.0)).0, l.ends_of(l.lines.len() - 1).0);
        assert_eq!(l.line_at(end, true), 0);
        assert_eq!(l.line_at(end, false), 1);
    }

    #[test]
    fn empty_lines_have_a_height() {
        let l = lay("", Setting { align: Align::Center, ..Setting::default() }, 100.0);
        assert_eq!(l.lines.len(), 1);
        assert!(l.height > 10.0 && l.height < 13.0);
        assert!((l.caret(0, false).min.x - 50.0).abs() < 4.0);
        assert_eq!(l.hit(pos2(80.0, 5.0)), (0, false));
        let two = lay("a\n", Setting::default(), 100.0);
        assert_eq!(two.lines.len(), 2);
        assert_eq!(two.line_at(2, false), 1);
        assert_eq!(two.ends_of(0), (0, 1));
    }

    #[test]
    fn lines_go_to_their_side() {
        let ends = |align| {
            let l = lay("some words that take up more than one line", Setting { align, ..Setting::default() }, 100.0);
            assert!(l.lines.len() > 1);
            let (a, b) = l.ends_of(0);
            (l.caret(a, false).min.x, l.caret(b, true).min.x, l.caret(l.ends_of(l.lines.len() - 1).1, true).min.x)
        };
        let (left, right) = (ends(Align::Left), ends(Align::Right));
        assert!(left.0.abs() < 0.1 && left.1 < right.1 - 1.0, "{left:?} {right:?}");
        // (the space at the end of a line hangs over)
        assert!(right.1 > 99.0 && right.0 > 1.0 && (right.2 - 100.0).abs() < 0.1, "{right:?}");
        let middle = ends(Align::Center);
        assert!((middle.0 - right.0 / 2.0).abs() < 0.2);
        let wide = ends(Align::Justify);
        assert!(wide.0.abs() < 0.1 && wide.1 > 99.0 && wide.2 < 99.0, "{wide:?}");
        assert!((ends(Align::Distribute).2 - 100.0).abs() < 0.1);
        assert!((lay("", Setting { align: Align::Right, ..Setting::default() }, 100.0).caret(0, false).min.x - 100.0).abs() < 0.1);
    }

    #[test]
    fn tabs_go_to_their_stops() {
        let l = lay("a\tb", Setting::default(), 200.0);
        assert!((l.caret(2, false).min.x - 36.0).abs() < 0.3);
        let set = Setting { tabs: vec![Tab { at: 150.0, kind: TabKind::Right, fill: Filled::Dots }], ..Setting::default() };
        let l = lay("Contents\t12", set.clone(), 200.0);
        assert!((l.caret(11, false).min.x - 150.0).abs() < 0.3, "{:?}", l.caret(11, false));
        // one that is where the text ends stays on its line
        let l = lay("Contents\t12", Setting { tabs: vec![Tab { at: 150.0, kind: TabKind::Right, fill: Filled::Dots }], ..Setting::default() }, 150.0);
        assert_eq!(l.lines.len(), 1);
        // and one beyond it, too
        let l = lay("Contents\t12", set, 140.0);
        assert_eq!(l.lines.len(), 1);
        let set = Setting { tabs: vec![Tab { at: 100.0, kind: TabKind::Center, fill: Filled::No }, Tab { at: 200.0, kind: TabKind::Right, fill: Filled::No }], ..Setting::default() };
        let l = lay("a\tmid\tright", set, 200.0);
        assert!(((l.caret(2, false).min.x + l.caret(5, false).min.x) / 2.0 - 100.0).abs() < 0.4);
        assert!((l.caret(11, false).min.x - 200.0).abs() < 0.4);
        // in a paragraph of several lines
        let long = "word ".repeat(12) + "\tend";
        let l = lay(&long, Setting::default(), 120.0);
        let x = l.caret(long.len() - 3, false).min.x;
        assert!((x / 36.0 - (x / 36.0).round()).abs() < 0.03, "{x}");
    }

    #[test]
    fn hanging_first_lines_and_marks() {
        let set = Setting { left: 36.0, first: -18.0, marker: Some(Marker { text: "1.".into(), look: Look::new("Liberation Sans", 10.0), gap: MarkerGap::Tab }), ..Setting::default() };
        let l = lay("some text that goes on for more than one line", set, 120.0);
        assert!((l.caret(0, false).min.x - 36.0).abs() < 0.3);
        let (start, _) = l.ends_of(1);
        assert!((l.caret(start, false).min.x - 36.0).abs() < 0.3);
        let l = lay("some text that goes on for more than one line", Setting { left: 36.0, first: -18.0, ..Setting::default() }, 120.0);
        assert!((l.caret(0, false).min.x - 18.0).abs() < 0.3);
        let (start, _) = l.ends_of(1);
        assert!((l.caret(start, false).min.x - 36.0).abs() < 0.3);
        let l = lay("some text that goes on", Setting { first: 20.0, ..Setting::default() }, 60.0);
        assert!((l.caret(0, false).min.x - 20.0).abs() < 0.3);
    }

    #[test]
    fn things_in_the_text() {
        let doc = Doc::from_json(&json!({"content": [{"type": "paragraph", "attrs": {}, "content": [
            {"type": "text", "text": "ab"}, {"type": "raw", "attrs": {"label": "12345"}}, {"type": "tab"}, {"type": "image"}, {"type": "text", "text": "cd"}]}]}));
        let l = Lines::new(&mut TextEngine::default(), doc.para(&[0]).unwrap(), &Setting::default(), 200.0, &Plain);
        // ab, one place for 12345, a tab, a picture, cd
        let x: Vec<f32> = [0, 2, 5, 6, 9, 11].into_iter().map(|i| l.caret(i, false).min.x).collect();
        assert!(x.windows(2).all(|w| w[0] < w[1]), "{x:?}");
        assert!((x[2] - x[1]) > 20.0 && (x[4] - x[3] - 30.0).abs() < 0.2);
        for (i, x) in [0, 2, 5, 6, 9, 11].into_iter().zip(&x) {
            assert_eq!(l.hit(pos2(*x + 0.2, 20.0)).0, i);
        }
        assert_eq!(l.hit(pos2(x[1] + 3.0, 20.0)).0, 2);
        assert_eq!(l.hit(pos2(x[2] - 3.0, 20.0)).0, 5);
        let p = l.pictures();
        assert_eq!((p.len(), p[0].0), (1, 6));
        assert!(l.height > 40.0);
        assert_eq!(l.areas(0..11).len(), 1);
    }

    #[test]
    fn pages_end_where_somebody_wants_it() {
        let doc = |content: serde_json::Value| Doc::from_json(&json!({"content": [{"type": "paragraph", "attrs": {}, "content": content}]}));
        let lay = |d: Doc| Lines::new(&mut TextEngine::default(), d.para(&[0]).unwrap(), &Setting::default(), 200.0, &Plain);
        let l = lay(doc(json!([{"type": "text", "text": "ab"}, {"type": "page_break"}, {"type": "text", "text": "cd"}])));
        assert_eq!((l.lines.len(), l.breaks.clone()), (2, vec![1]));
        assert_eq!((l.line_at(2, false), l.line_at(5, false)), (0, 1));
        let l = lay(doc(json!([{"type": "text", "text": "ab"}, {"type": "page_break"}])));
        assert_eq!((l.lines.len(), l.breaks.clone()), (1, vec![1]));
        let l = lay(doc(json!([{"type": "page_break"}])));
        assert_eq!((l.lines.len(), l.breaks.clone()), (1, vec![1]));
    }

    #[test]
    fn heights_of_lines() {
        let one = lay("text", Setting::default(), 200.0).height;
        assert!((lay("text", Setting { leading: Leading::Times(2.0), ..Setting::default() }, 200.0).height - 2.0 * one).abs() < 0.01);
        assert_eq!(lay("text", Setting { leading: Leading::Exactly(30.0), ..Setting::default() }, 200.0).height, 30.0);
        assert_eq!(lay("text", Setting { grid: Some(15.6), ..Setting::default() }, 200.0).height, 15.6);
        assert_eq!(lay("text", Setting { leading: Leading::AtLeast(5.0), ..Setting::default() }, 200.0).height, one);
    }
}
