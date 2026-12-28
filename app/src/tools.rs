//! Buttons, menus and palettes for the bars above a document.

use crate::canvas::Ink;
use crate::i18n::t;
use crate::icons::Icons;
use crate::theme::Theme;
use egui::{
    Align2, Color32, CornerRadius, FontId, Popup, PopupCloseBehavior, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2,
};

/// A button of a toolbar
pub struct Tool<'a> {
    icon: &'static str,
    tip: &'a str,
    keys: &'a str,
    on: bool,
    enabled: bool,
    label: Option<&'a str>,
    small: bool,
    width: f32,
}

pub fn tool<'a>(icon: &'static str, tip: &'a str) -> Tool<'a> {
    Tool { icon, tip, keys: "", on: false, enabled: true, label: None, small: false, width: 29.0 }
}

impl<'a> Tool<'a> {
    /// The keys that do the same
    pub fn keys(mut self, keys: &'a str) -> Self {
        self.keys = keys;
        self
    }
    pub fn on(mut self, on: bool) -> Self {
        self.on = on;
        self
    }
    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
    /// Shows words next to the icon
    pub fn label(mut self, label: &'a str) -> Self {
        self.label = Some(label);
        self
    }
    pub fn small(mut self) -> Self {
        self.small = true;
        self.width = 24.0;
        self
    }
    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    pub fn show(self, ui: &mut Ui, icons: &mut Icons) -> Response {
        let theme = Theme::of(ui.ctx());
        let ink = if self.enabled { theme.ink } else { theme.ink.gamma_multiply(0.35) };
        let words = self.label.map(|l| ui.painter().layout_no_wrap(l.to_string(), FontId::proportional(13.0), ink));
        let height = if self.small { 24.0 } else { 29.0 };
        let width = words.as_ref().map_or(self.width, |w| self.width + w.size().x + 9.0);
        let sense = if self.enabled { Sense::click() } else { Sense::hover() };
        let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);
        if ui.is_rect_visible(rect) {
            let round = CornerRadius::same(4);
            if self.on {
                ui.painter().rect_filled(rect, round, theme.on);
            } else if self.enabled && response.hovered() {
                ui.painter().rect_filled(rect, round, theme.hover);
            }
            if response.has_focus() {
                ui.painter().rect_stroke(rect, round, Stroke::new(2.0, theme.accent), StrokeKind::Inside);
            }
            let size = if self.small { 14.0 } else { 20.0 };
            let middle = pos2(rect.min.x + self.width / 2.0, rect.center().y);
            if !self.icon.is_empty() {
                draw_icon(ui, icons, self.icon, Rect::from_center_size(middle, Vec2::splat(size)), ink);
            }
            if let Some(words) = words {
                let at = pos2(rect.min.x + self.width, rect.center().y - words.size().y / 2.0);
                ui.painter().galley(at, words, ink);
            }
        }
        let name = self.tip;
        known(ui, name, rect);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, self.enabled, name));
        if self.tip.is_empty() || self.label == Some(self.tip) {
            return response;
        }
        let tip = if self.keys.is_empty() { self.tip.to_string() } else { format!("{} ({})", self.tip, self.keys) };
        response.on_hover_text(tip)
    }
}

/// A text that `build.rs` has packed
macro_rules! packed {
    ($name:literal) => {
        $crate::tools::unpack(include_bytes!(concat!(env!("OUT_DIR"), "/", $name)))
    };
}
pub(crate) use packed;
pub fn unpack(bytes: &[u8]) -> String {
    let bytes = miniz_oxide::inflate::decompress_to_vec(bytes).unwrap_or_default();
    String::from_utf8(bytes).unwrap_or_default()
}

/// Tests find what they press by its name.
pub fn known(ui: &Ui, name: &str, place: Rect) {
    if cfg!(debug_assertions) {
        ui.data_mut(|d| d.insert_temp(egui::Id::unique(("place of", name)), place));
    }
}
/// Where something with this name was last seen
pub fn place_of(ctx: &egui::Context, name: &str) -> Option<Rect> {
    ctx.data(|d| d.get_temp(egui::Id::unique(("place of", name))))
}

/// Draws an icon sharply: with one dot of its picture for each pixel.
pub fn draw_icon(ui: &Ui, icons: &mut Icons, name: &'static str, place: Rect, color: Color32) {
    let scale = ui.ctx().pixels_per_point();
    let pixels = (place.width() * scale).round().max(1.0);
    let texture = icons.get(ui.ctx(), name, pixels as u32).id();
    let at = pos2((place.min.x * scale).round() / scale, (place.min.y * scale).round() / scale);
    let place = Rect::from_min_size(at, Vec2::splat(pixels / scale));
    let whole = Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0));
    ui.painter().image(texture, place, whole, color);
}

/// A thin line between groups of buttons
pub fn gap(ui: &mut Ui) {
    let theme = Theme::of(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(7.0, 29.0), Sense::hover());
    ui.painter().vline(rect.center().x, rect.y_range(), Stroke::new(1.0, theme.rule));
}

/// A button with a colour under its icon, and an arrow that shows other colours.
/// Gives the colour that was picked; `None` in it means no colour of its own.
pub fn color_tool(ui: &mut Ui, icons: &mut Icons, icon: &'static str, tip: &str, last: &mut Ink, none: &str) -> Option<Option<Ink>> {
    let mut picked = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        let main = tool(icon, tip).show(ui, icons);
        let bar = Rect::from_min_max(pos2(main.rect.min.x + 6.0, main.rect.max.y - 6.0), pos2(main.rect.max.x - 6.0, main.rect.max.y - 3.0));
        ui.painter().rect_filled(bar, CornerRadius::ZERO, last.egui());
        if main.clicked() {
            picked = Some(Some(*last));
        }
        let arrow = tool("chevron", tip).small().width(14.0).show(ui, icons);
        Popup::menu(&arrow).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            if let Some(color) = palette(ui, *last, none) {
                if let Some(color) = color {
                    *last = color;
                }
                picked = Some(color);
                ui.close();
            }
        });
    });
    picked
}

/// Office's colours: theme-like shades, then the standard ones
#[rustfmt::skip]
const COLORS: [u32; 40] = [
    0x000000, 0x404040, 0x7f7f7f, 0xbfbfbf, 0xffffff, 0x1f4e79, 0x2e75b6, 0x538135, 0xc55a11, 0x7f6000,
    0xc00000, 0xff0000, 0xffc000, 0xffff00, 0x92d050, 0x00b050, 0x00b0f0, 0x0070c0, 0x002060, 0x7030a0,
    0xf4cccc, 0xfce4d6, 0xfff2cc, 0xe2efda, 0xddebf7, 0xd9e1f2, 0xededed, 0xe4dfec, 0xd6dce4, 0xf2f2f2,
    0xe6b8b7, 0xf8cbad, 0xffe699, 0xc6e0b4, 0xbdd7ee, 0xb4c6e7, 0xdbdbdb, 0xccc0da, 0xacb9ca, 0xd9d9d9,
];

pub fn palette(ui: &mut Ui, current: Ink, none: &str) -> Option<Option<Ink>> {
    let mut picked = None;
    let theme = Theme::of(ui.ctx());
    ui.set_width(236.0);
    ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
    if menu_item(ui, none, false).clicked() {
        picked = Some(None);
    }
    for row in COLORS.chunks(10) {
        ui.horizontal(|ui| {
            for c in row {
                let color = Ink::rgb(*c);
                let (rect, response) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
                ui.painter().rect(rect, CornerRadius::same(3), color.egui(), Stroke::new(1.0, Color32::from_black_alpha(40)), StrokeKind::Inside);
                if response.hovered() || response.has_focus() {
                    ui.painter().rect_stroke(rect.expand(1.0), CornerRadius::same(4), Stroke::new(2.0, theme.ink), StrokeKind::Middle);
                }
                if response.on_hover_text(format!("#{}", color.hex())).clicked() {
                    picked = Some(Some(color));
                }
            }
        });
    }
    ui.add_space(3.0);
    ui.horizontal(|ui| {
        ui.label(t().more_colors);
        let id = ui.scope_id().with("hex");
        let mut hex = ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| current.hex());
        let field = ui.add_sized([76.0, 24.0], egui::TextEdit::singleline(&mut hex).char_limit(7).align(egui::Align2::LEFT_CENTER));
        let color = Ink::parse(&hex).filter(|c| c.0[3] == 255);
        let (rect, sample) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::click());
        ui.painter().rect(rect, CornerRadius::same(3), color.unwrap_or(Ink::WHITE).egui(), Stroke::new(1.0, theme.rule), StrokeKind::Inside);
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if (sample.clicked() || enter) && color.is_some() {
            picked = Some(color);
        }
        ui.data_mut(|d| d.insert_temp(id, hex));
    });
    picked
}

/// One line of a menu
pub fn menu_item(ui: &mut Ui, label: &str, on: bool) -> Response {
    item(ui, None, label, "", on, true)
}

/// One line of a menu with an icon and the keys that do the same
pub fn item(ui: &mut Ui, icon: Option<(&mut Icons, &'static str)>, label: &str, keys: &str, on: bool, enabled: bool) -> Response {
    let theme = Theme::of(ui.ctx());
    let ink = if enabled { theme.ink } else { theme.ink.gamma_multiply(0.35) };
    let words = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(13.5), ink);
    let short = ui.painter().layout_no_wrap(keys.to_string(), FontId::proportional(12.0), theme.mute);
    let before = if icon.is_some() { 30.0 } else { 10.0 };
    let keys_width = if keys.is_empty() { 0.0 } else { short.size().x + 24.0 };
    let wanted = before + words.size().x + keys_width + 14.0;
    // all lines of a menu are as wide as the widest one
    let id = ui.scope_id().with("menu width");
    let width = wanted.max(ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0)).max(if ui.is_sizing_pass() { 0.0 } else { ui.available_width().min(ui.min_rect().width()) });
    ui.data_mut(|d| d.insert_temp(id, width));
    let (rect, response) = ui.allocate_exact_size(vec2(width, 28.0), if enabled { Sense::click() } else { Sense::hover() });
    let round = CornerRadius::same(4);
    if enabled && (response.hovered() || response.has_focus()) {
        ui.painter().rect_filled(rect, round, theme.hover);
    } else if on {
        ui.painter().rect_filled(rect, round, theme.on);
    }
    if let Some((icons, name)) = icon {
        if !name.is_empty() {
            draw_icon(ui, icons, name, Rect::from_center_size(pos2(rect.min.x + 16.0, rect.center().y), Vec2::splat(18.0)), ink);
        }
    }
    ui.painter().galley(pos2(rect.min.x + before, rect.center().y - words.size().y / 2.0), words, ink);
    if !keys.is_empty() {
        let size = short.size();
        ui.painter().galley(pos2(rect.max.x - 10.0 - size.x, rect.center().y - size.y / 2.0), short, theme.mute);
    }
    known(ui, label, rect);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, label));
    response
}

pub fn menu_line(ui: &mut Ui) {
    let theme = Theme::of(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.min_rect().width().max(60.0), 7.0), Sense::hover());
    ui.painter().hline(rect.x_range().shrink(4.0), rect.center().y, Stroke::new(1.0, theme.rule));
}

/// The menu under a button: it closes with a click
pub fn menu<R>(button: &Response, content: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    Popup::menu(button).show(|ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 1.0);
        content(ui)
    }).map(|r| r.inner)
}

/// A box that shows what is chosen, with a list to choose something else from
pub fn chooser(ui: &mut Ui, icons: &mut Icons, name: &str, tip: &str, width: f32, value: &str, list: &[String]) -> Option<usize> {
    let theme = Theme::of(ui.ctx());
    let (rect, r) = ui.push_id(("chooser", name), |ui| ui.allocate_exact_size(vec2(width, 28.0), Sense::click())).inner;
    let line = if r.hovered() || r.has_focus() { theme.accent } else { theme.rule };
    ui.painter().rect(rect, CornerRadius::same(4), theme.paper, Stroke::new(1.0, line), StrokeKind::Inside);
    let mut job = egui::text::LayoutJob::simple_singleline(value.to_string(), FontId::proportional(13.0), theme.ink);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width - 28.0);
    let words = ui.painter().layout_job(job);
    ui.painter().galley(pos2(rect.min.x + 8.0, rect.center().y - words.size().y / 2.0), words, theme.ink);
    draw_icon(ui, icons, "chevron", Rect::from_center_size(pos2(rect.max.x - 11.0, rect.center().y), Vec2::splat(14.0)), theme.mute);
    known(ui, tip, rect);
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    let picked = pick_from(&r, rect, width, value, list);
    r.on_hover_text(tip);
    picked
}
/// The list under a box
fn pick_from(button: &Response, under: Rect, width: f32, value: &str, list: &[String]) -> Option<usize> {
    let mut picked = None;
    Popup::menu(button).anchor(under).width(width.max(90.0)).show(|ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 1.0);
        egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
            for (i, name) in list.iter().enumerate() {
                if name.is_empty() {
                    menu_line(ui);
                } else if menu_item(ui, name, name == value).clicked() {
                    picked = Some(i);
                }
            }
        });
    });
    picked
}

/// What a [`combo`] was given
pub enum Pick {
    /// One of the lines of its list
    Listed(usize),
    Typed(String),
}

/// A field to type in, with a list under it (for fonts and sizes)
pub fn combo(ui: &mut Ui, icons: &mut Icons, name: &str, tip: &str, width: f32, value: &str, list: &[String]) -> Option<Pick> {
    let theme = Theme::of(ui.ctx());
    let mut picked = None;
    let id = ui.scope_id().with(("combo", name));
    let (rect, _) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
    let field = Rect::from_min_max(rect.min, pos2(rect.max.x - 18.0, rect.max.y));
    let arrow = Rect::from_min_max(pos2(field.max.x, rect.min.y), rect.max);
    let focused = ui.memory(|m| m.has_focus(id));
    let line = if focused { theme.accent } else { theme.rule };
    ui.painter().rect(rect, CornerRadius::same(4), theme.paper, Stroke::new(1.0, line), StrokeKind::Inside);
    let mut text = if focused { ui.data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| value.to_string()) } else { value.to_string() };
    let edit = egui::TextEdit::singleline(&mut text)
        .id(id)
        .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(6, 0)))
        .align(egui::Align2::LEFT_CENTER);
    // (a child of its own, so that what comes next goes on after the arrow)
    let response = ui.new_child(egui::UiBuilder::new().max_rect(field).id_salt(("combo", name))).put(field, edit);
    if response.gained_focus() {
        select_all(ui, id, &text);
    }
    if response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && text != value {
        picked = Some(Pick::Typed(text.clone()));
    }
    ui.data_mut(|d| d.insert_temp(id, text));
    let button = ui.interact(arrow, id.with("arrow"), Sense::click());
    if button.hovered() {
        ui.painter().rect_filled(arrow.shrink(1.0), CornerRadius::same(3), theme.hover);
    }
    draw_icon(ui, icons, "chevron", Rect::from_center_size(arrow.center(), Vec2::splat(14.0)), theme.mute);
    let whole = response.union(button.clone());
    if let Some(i) = pick_from(&button, rect, width, value, list) {
        picked = Some(Pick::Listed(i));
    }
    whole.on_hover_text(tip);
    picked
}

/// Takes a key away from whatever would get it later, if it was pressed with exactly
/// these modifiers. (egui's own `consume_key` does not mind more of them.)
pub fn take_key(ui: &Ui, modifiers: egui::Modifiers, key: egui::Key) -> bool {
    ui.input_mut(|i| {
        let wanted = |e: &egui::Event| matches!(e, egui::Event::Key { key: k, pressed: true, modifiers: m, .. } if *k == key && m.alt == modifiers.alt && m.shift == modifiers.shift && m.command == modifiers.command);
        let found = i.events.iter().position(wanted);
        if let Some(at) = found {
            i.events.remove(at);
        }
        found.is_some()
    })
}

/// Selects everything in a field
pub fn select_all(ui: &Ui, id: egui::Id, text: &str) {
    if let Some(mut state) = egui::TextEdit::load_state(ui.ctx(), id) {
        let all = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(text.chars().count()));
        state.cursor.set_char_range(Some(all));
        state.store(ui.ctx(), id);
    }
}

/// A few words that can be clicked, for a bar at the bottom
pub fn small_button(ui: &mut Ui, label: &str, width: f32) -> Response {
    let theme = Theme::of(ui.ctx());
    let words = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(12.0), theme.mute);
    let (rect, response) = ui.allocate_exact_size(vec2(width.max(words.size().x + 14.0), 22.0), Sense::click());
    if response.hovered() || response.has_focus() {
        ui.painter().rect_filled(rect, CornerRadius::same(4), theme.hover);
    }
    ui.painter().galley(rect.center() - words.size() / 2.0, words, theme.mute);
    known(ui, label, rect);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    response
}

/// A button of a dialog; the main one is dark
pub fn button(ui: &mut Ui, label: &str, main: bool) -> Response {
    let theme = Theme::of(ui.ctx());
    let (fill, ink) = if main { (theme.ink, theme.paper) } else { (theme.paper, theme.ink) };
    let words = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(13.0), ink);
    let (rect, response) = ui.allocate_exact_size(vec2(words.size().x + 28.0, 30.0), Sense::click());
    let fill = if response.hovered() { if main { theme.ink.gamma_multiply(0.85) } else { theme.hover } } else { fill };
    ui.painter().rect(rect, CornerRadius::same(4), fill, Stroke::new(1.0, if main { theme.ink } else { theme.rule }), StrokeKind::Inside);
    if response.has_focus() {
        ui.painter().rect_stroke(rect.expand(2.0), CornerRadius::same(6), Stroke::new(2.0, theme.accent), StrokeKind::Middle);
    }
    ui.painter().galley(Align2::CENTER_CENTER.anchor_size(rect.center(), words.size()).min, words, ink);
    known(ui, label, rect);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    response
}

/// The fields of a dialog for a link. Tells whether Enter was pressed in one.
pub fn link_fields(ui: &mut Ui, url: &mut String, label: Option<&mut String>) -> bool {
    let theme = Theme::of(ui.ctx());
    let mut enter = false;
    let mut field = |ui: &mut Ui, name: &str, text: &mut String, hint: &str, first: bool| {
        ui.label(egui::RichText::new(name).color(theme.mute));
        let r = ui.add(egui::TextEdit::singleline(text).hint_text(hint).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(8, 6)));
        if first && ui.memory(|m| m.focused().is_none()) && !r.lost_focus() {
            r.request_focus();
        }
        enter |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        ui.add_space(8.0);
    };
    field(ui, t().link_url, url, "https://", true);
    if let Some(label) = label {
        field(ui, t().link_text, label, "", false);
    }
    ui.add_space(6.0);
    enter
}

/// The buttons at the bottom of a dialog; Enter presses the first one.
pub fn buttons(ui: &mut Ui, words: &[&str], enter: bool) -> Option<usize> {
    let mut done = (enter && ui.input(|i| i.key_pressed(egui::Key::Enter))).then_some(0);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        for (i, w) in words.iter().enumerate().rev() {
            if button(ui, w, i == 0).clicked() {
                done = Some(i);
            }
        }
    });
    done
}

/// The buttons for the size of what is shown, from right to left. Gives the new one.
pub fn zoom_tools(ui: &mut Ui, icons: &mut Icons, now: f32) -> Option<f32> {
    let mut to = None;
    if tool("zoomIn", t().zoom_in).small().show(ui, icons).clicked() {
        to = Some((now * 10.0).round() / 10.0 + 0.1);
    }
    let percent = format!("{}%", (now * 100.0).round());
    if small_button(ui, &percent, 44.0).on_hover_text(t().zoom).clicked() {
        to = Some(1.0);
    }
    if tool("zoomOut", t().zoom_out).small().show(ui, icons).clicked() {
        to = Some((now * 10.0).round() / 10.0 - 0.1);
    }
    to
}

/// The bar to find and replace
#[derive(Default)]
pub struct FindBar {
    pub text: String,
    pub with: String,
    pub match_case: bool,
    /// How many there are
    pub count: Option<usize>,
    focus: Option<bool>,
}

pub enum Find {
    /// The text or the way to look for it is another one
    Search,
    Next,
    Previous,
    Replace,
    ReplaceAll,
    Close,
}

impl FindBar {
    pub fn open(text: String, replace: bool) -> FindBar {
        FindBar { text, focus: Some(replace), ..FindBar::default() }
    }
    pub fn focus(&mut self, replace: bool) {
        self.focus = Some(replace);
    }

    pub fn show(&mut self, ui: &mut Ui, icons: &mut Icons) -> Option<Find> {
        let mut act = None;
        let theme = Theme::of(ui.ctx());
        let (find, with) = (egui::Id::unique("find"), egui::Id::unique("replace with"));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            // Tab goes from one field to the other, over the buttons between them
            let focused = ui.memory(|m| m.focused());
            for (from, to, shift) in [(find, with, false), (with, find, true)] {
                let modifiers = if shift { egui::Modifiers::SHIFT } else { egui::Modifiers::NONE };
                if focused == Some(from) && take_key(ui, modifiers, egui::Key::Tab) {
                    ui.memory_mut(|m| m.request_focus(to));
                    select_all(ui, to, if shift { &self.text } else { &self.with });
                }
            }
            let field = |ui: &mut Ui, id: egui::Id, text: &mut String, hint: &str, width: f32| {
                ui.add_sized([width, 28.0], egui::TextEdit::singleline(text).id(id).hint_text(hint).lock_focus(true).margin(egui::Margin::symmetric(8, 0)).align(egui::Align2::LEFT_CENTER))
            };
            let enter = |ui: &Ui, r: &Response| r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let q = field(ui, find, &mut self.text, t().find_ph, 190.0);
            if q.changed() {
                act = Some(Find::Search);
            }
            if enter(ui, &q) {
                act = Some(if ui.input(|i| i.modifiers.shift) { Find::Previous } else { Find::Next });
                q.request_focus();
            }
            if tool("up", t().prev).show(ui, icons).clicked() {
                act = Some(Find::Previous);
            }
            if tool("down", t().next).show(ui, icons).clicked() {
                act = Some(Find::Next);
            }
            let count = match self.count {
                Some(1) => crate::i18n::fill(t().result, &[&1]),
                Some(n) if !self.text.is_empty() => crate::i18n::fill(t().results, &[&n]),
                _ => String::new(),
            };
            ui.add_sized([70.0, 28.0], egui::Label::new(egui::RichText::new(count).color(theme.mute)));
            let r = field(ui, with, &mut self.with, t().replace_ph, 160.0);
            if enter(ui, &r) {
                act = Some(Find::Replace);
                r.request_focus();
            }
            if button(ui, t().replace, false).clicked() {
                act = Some(Find::Replace);
            }
            if button(ui, t().replace_all, false).clicked() {
                act = Some(Find::ReplaceAll);
            }
            if ui.checkbox(&mut self.match_case, t().match_case).changed() {
                act = Some(Find::Search);
            }
            if tool("close", t().close).show(ui, icons).clicked() {
                act = Some(Find::Close);
            }
            if [&q, &r].iter().any(|f| f.has_focus() || f.lost_focus()) && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                act = Some(Find::Close);
            }
            if let Some(replace) = self.focus.take() {
                let id = if replace && !self.text.is_empty() { with } else { find };
                ui.memory_mut(|m| m.request_focus(id));
                let text = if id == with { &self.with } else { &self.text };
                select_all(ui, id, text);
                act = Some(Find::Search);
            }
        });
        if matches!(act, Some(Find::Close)) {
            ui.memory_mut(|m| m.stop_text_input());
        }
        act
    }
}

/// A bar to scroll with: `start` and `part` are shares of the whole. Gives the new start.
pub fn scrollbar(ui: &mut Ui, name: &str, track: Rect, start: f32, part: f32) -> Option<f32> {
    let theme = Theme::of(ui.ctx());
    let upright = track.height() > track.width();
    let length = if upright { track.height() } else { track.width() };
    let size = (part.clamp(0.0, 1.0) * length).max(28.0).min(length);
    let free = (length - size).max(1.0);
    let at = start.clamp(0.0, 1.0) * length / length.max(1.0);
    // the thumb is never shorter than what can be grabbed, so its way is a bit shorter
    let from = (at / (1.0 - part).max(1e-6)).clamp(0.0, 1.0) * free;
    let thumb = if upright {
        Rect::from_min_size(pos2(track.min.x, track.min.y + from), vec2(track.width(), size))
    } else {
        Rect::from_min_size(pos2(track.min.x + from, track.min.y), vec2(size, track.height()))
    };
    ui.painter().rect_filled(track, CornerRadius::ZERO, theme.chrome);
    if part >= 1.0 {
        return None;
    }
    let id = ui.scope_id().with(("scroll", name));
    let response = ui.interact(track, id, Sense::click_and_drag());
    let color = if response.dragged() { theme.mute } else if response.hovered() { theme.mute.gamma_multiply(0.7) } else { theme.mute.gamma_multiply(0.45) };
    ui.painter().rect_filled(thumb.shrink(2.5), CornerRadius::same(4), color);
    let pointer = response.interact_pointer_pos()?;
    let along = if upright { pointer.y - track.min.y } else { pointer.x - track.min.x };
    if ui.input(|i| i.pointer.primary_pressed()) {
        // grabbed next to the thumb: it jumps there
        let hold = if thumb.contains(pointer) { along - from } else { size / 2.0 };
        ui.data_mut(|d| d.insert_temp(id, hold));
    }
    let hold = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(size / 2.0);
    Some(((along - hold) / free).clamp(0.0, 1.0) * (1.0 - part))
}
