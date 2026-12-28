//! Colours, the look of egui's own widgets, and the fonts of the interface.

use crate::canvas::Ink;
use egui::epaint::text::{FallbackRequest, FontData, FontInsert, FontPriority, FontProvider, InsertFontFamily};
use egui::{Color32, CornerRadius, FontFamily, FontId, Margin, Shadow, Stroke, TextStyle, vec2};
use parley::fontique::{Attributes, Collection, FallbackKey, FontStyle, FontWeight, FontWidth, GenericFamily, QueryFamily, QueryFont, QueryStatus, SourceCache};
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Theme {
    pub dark: bool,
    pub paper: Color32,
    pub chrome: Color32,
    pub desk: Color32,
    pub ink: Color32,
    pub mute: Color32,
    pub rule: Color32,
    pub hover: Color32,
    pub on: Color32,
    pub accent: Color32,
    pub red: Color32,
}

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub const LIGHT: Theme = Theme {
    dark: false,
    paper: rgb(0xffffff),
    chrome: rgb(0xf4f7f9),
    desk: rgb(0xe3e8ec),
    ink: rgb(0x16202a),
    mute: rgb(0x5a6672),
    rule: rgb(0xd9e0e6),
    hover: rgb(0xe6edf1),
    on: rgb(0xcdeaf6),
    accent: rgb(0x0b6b8a),
    red: rgb(0xc42f27),
};
pub const DARK: Theme = Theme {
    dark: true,
    paper: rgb(0x121a21),
    chrome: rgb(0x18212a),
    desk: rgb(0x0c1116),
    ink: rgb(0xe6ecf0),
    mute: rgb(0x9aa8b4),
    rule: rgb(0x2a3540),
    hover: rgb(0x22303b),
    on: rgb(0x1f4b5d),
    accent: rgb(0x6cc5de),
    red: rgb(0xff7b6f),
};

/// What is selected in a document, which is always white
pub const SELECT: Ink = Ink::rgb(0x0b6b8a);

impl Theme {
    pub fn of(ctx: &egui::Context) -> Theme {
        if ctx.theme() == egui::Theme::Dark { DARK } else { LIGHT }
    }

    fn apply(self, style: &mut egui::Style) {
        let v = &mut style.visuals;
        *v = if self.dark { egui::Visuals::dark() } else { egui::Visuals::light() };
        v.panel_fill = self.chrome;
        v.window_fill = self.paper;
        v.window_stroke = Stroke::new(1.0, self.rule);
        v.window_corner_radius = CornerRadius::same(10);
        v.menu_corner_radius = CornerRadius::same(6);
        v.window_shadow = Shadow { offset: [0, 12], blur: 32, spread: 0, color: Color32::from_black_alpha(70) };
        v.popup_shadow = Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(45) };
        v.extreme_bg_color = self.paper;
        v.text_edit_bg_color = Some(self.paper);
        v.faint_bg_color = self.chrome;
        v.hyperlink_color = self.accent;
        v.selection.bg_fill = if self.dark { rgb(0x2b6076) } else { rgb(0xb3dcec) };
        v.selection.stroke = Stroke::new(1.0, self.accent);
        v.weak_text_color = Some(self.mute);
        v.text_cursor.stroke = Stroke::new(1.5, self.ink);
        v.collapsing_header_frame = false;
        let w = &mut v.widgets;
        for (state, fill, line) in [
            (&mut w.noninteractive, self.paper, self.rule),
            (&mut w.inactive, self.paper, self.rule),
            (&mut w.hovered, self.hover, self.rule),
            (&mut w.active, self.on, self.accent),
            (&mut w.open, self.hover, self.rule),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::new(1.0, line);
            state.fg_stroke = Stroke::new(1.0, self.ink);
            state.corner_radius = CornerRadius::same(4);
            state.expansion = 0.0;
        }
        style.text_styles = [
            (TextStyle::Small, FontId::proportional(12.0)),
            (TextStyle::Body, FontId::proportional(13.0)),
            (TextStyle::Button, FontId::proportional(13.0)),
            (TextStyle::Heading, FontId::new(16.0, bold())),
            (TextStyle::Monospace, FontId::monospace(11.5)),
        ]
        .into();
        let s = &mut style.spacing;
        s.item_spacing = vec2(6.0, 4.0);
        s.button_padding = vec2(12.0, 6.0);
        s.interact_size = vec2(30.0, 28.0);
        s.menu_margin = Margin::same(4);
        s.combo_height = 420.0;
        s.icon_width = 16.0;
        s.icon_width_inner = 10.0;
        s.scroll = egui::style::ScrollStyle::floating();
        s.scroll.bar_width = 9.0;
        s.scroll.floating_width = 6.0;
        s.scroll.floating_allocated_width = 9.0;
        s.scroll.dormant_handle_opacity = 0.3;
        s.scroll.active_handle_opacity = 0.35;
        s.scroll.interact_handle_opacity = 0.6;
        style.interaction.tooltip_delay = 0.45;
        style.interaction.selectable_labels = false;
        style.animation_time = 0.0;
    }
}

/// Text that stands out a little
pub fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}

pub fn set_up(ctx: &egui::Context, collection: &Collection) {
    for (which, theme) in [(egui::Theme::Light, LIGHT), (egui::Theme::Dark, DARK)] {
        ctx.style_mut_of(which, |style| theme.apply(style));
    }
    ctx.options_mut(|o| {
        // Ctrl and the wheel make the document larger, not the program
        o.zoom_with_keyboard = false;
        o.theme_preference = egui::ThemePreference::System;
        // (for systems that do not say)
        o.fallback_theme = egui::Theme::Light;
    });
    ctx.set_font_providers(vec![Arc::new(UiFonts { fonts: Mutex::new((collection.clone(), SourceCache::default())) })]);
}

const LATIN: &[&str] = &["Segoe UI", "Noto Sans", "DejaVu Sans", "Liberation Sans", "Arial", "Helvetica Neue"];
const CHINESE: &[&str] = &["Microsoft YaHei UI", "Microsoft YaHei", "PingFang SC", "Noto Sans CJK SC", "Noto Sans SC", "Source Han Sans SC", "WenQuanYi Micro Hei"];
const SYMBOLS: &[&str] = &["Segoe UI Symbol", "Segoe UI Emoji", "Noto Sans Symbols", "Noto Sans Symbols 2", "DejaVu Sans"];

/// Gives egui the fonts there are on the computer; they were already listed for the
/// documents, and are not listed again.
struct UiFonts {
    fonts: Mutex<(Collection, SourceCache)>,
}

impl UiFonts {
    fn find(&self, names: &[&str], weight: f32, c: char) -> Option<QueryFont> {
        let mut fonts = self.fonts.lock().ok()?;
        let (collection, cache) = &mut *fonts;
        let mut query = collection.query(cache);
        query.set_families(names.iter().map(|n| QueryFamily::Named(n)));
        query.set_attributes(Attributes::new(FontWidth::NORMAL, FontStyle::Normal, FontWeight::new(weight)));
        first_with(&mut query, c)
    }
    fn find_any(&self, weight: f32, c: char) -> Option<QueryFont> {
        let mut fonts = self.fonts.lock().ok()?;
        let (collection, cache) = &mut *fonts;
        let script = icu_script(c);
        let mut query = collection.query(cache);
        query.set_families([GenericFamily::SansSerif, GenericFamily::SystemUi, GenericFamily::Emoji, GenericFamily::Serif].map(QueryFamily::Generic));
        if let Some(script) = script {
            query.set_fallbacks(FallbackKey::new(script, None));
        }
        query.set_attributes(Attributes::new(FontWidth::NORMAL, FontStyle::Normal, FontWeight::new(weight)));
        first_with(&mut query, c)
    }
}

/// The scripts people are likely to meet in names of files and fonts
fn icu_script(c: char) -> Option<parley::fontique::Script> {
    let tag = match c as u32 {
        0x0370..=0x03ff => b"Grek",
        0x0400..=0x052f => b"Cyrl",
        0x0590..=0x05ff => b"Hebr",
        0x0600..=0x06ff => b"Arab",
        0x0900..=0x097f => b"Deva",
        0x0b80..=0x0bff => b"Taml",
        0x0e00..=0x0e7f => b"Thai",
        0x3040..=0x30ff => b"Kana",
        0x1100..=0x11ff | 0xac00..=0xd7af => b"Hang",
        0x2e80..=0x303f | 0x3400..=0x9fff | 0xf900..=0xfaff | 0xff00..=0xffef | 0x20000..=0x3ffff => b"Hani",
        _ => return None,
    };
    Some(parley::fontique::Script::from_bytes(*tag))
}

fn first_with(query: &mut parley::fontique::Query, c: char) -> Option<QueryFont> {
    let mut found = None;
    query.matches_with(|font| {
        if font.charmap().and_then(|m| m.map(c)).is_some_and(|glyph| glyph != 0) {
            found = Some(font.clone());
            QueryStatus::Stop
        } else {
            QueryStatus::Continue
        }
    });
    found
}

fn weight_of(family: &FontFamily) -> f32 {
    match family {
        FontFamily::Name(n) if &**n == "bold" => 600.0,
        _ => 400.0,
    }
}

fn insert(font: QueryFont, family: &FontFamily) -> FontInsert {
    let (blob, id) = font.blob.into_raw_parts();
    FontInsert {
        name: format!("{id}:{}", font.index),
        data: FontData::from_blob(blob, font.index),
        families: vec![InsertFontFamily { family: family.clone(), priority: FontPriority::Lowest }],
    }
}

impl FontProvider for UiFonts {
    fn fonts_for_family(&self, family: &FontFamily) -> Vec<FontInsert> {
        let names: &[&str] = match family {
            FontFamily::Monospace => &["Consolas", "Noto Sans Mono", "DejaVu Sans Mono", "Liberation Mono", "Courier New"],
            _ => LATIN,
        };
        let weight = weight_of(family);
        let latin = self.find(names, weight, 'a').or_else(|| self.find_any(weight, 'a'));
        // In Chinese text, the punctuation of the Chinese font fits better than the
        // Latin one's; but only what the Latin font lacks comes from there.
        latin.into_iter().chain(self.find(CHINESE, weight, '的')).map(|f| insert(f, family)).collect()
    }
    fn font_for(&self, request: &FallbackRequest<'_>) -> Option<FontInsert> {
        let c = request.cluster.chars().next()?;
        let weight = weight_of(request.family);
        self.find(SYMBOLS, weight, c).or_else(|| self.find_any(weight, c)).map(|f| insert(f, request.family))
    }
}
