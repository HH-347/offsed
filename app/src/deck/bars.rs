//! The bars around a slide, the list of slides, and their menus.

use super::{Deck, Todo};
use crate::app::Cx;
use crate::i18n::{chinese, fill, t};
use crate::rich::doc::*;
use crate::rich::edit::Fragment;
use crate::rich::format::{Command, read_size, show_size};
use crate::rich::lines::{Align, Under};
use crate::sheet::bars::{font_list, shown_font};
use crate::tools::{Pick, color_tool, combo, gap, item, menu, menu_item, menu_line, tool};
use egui::{Align as Side, FontId, Layout, Popup, PopupCloseBehavior, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use std::rc::Rc;

#[rustfmt::skip]
const LAYOUTS: [(&str, &str); 11] = [
    ("Title Slide", "标题幻灯片"), ("Title and Content", "标题和内容"), ("Section Header", "节标题"), ("Two Content", "两栏内容"),
    ("Comparison", "比较"), ("Title Only", "仅标题"), ("Blank", "空白"), ("Content with Caption", "内容与标题"),
    ("Picture with Caption", "图片与标题"), ("Title and Vertical Text", "标题和竖排文字"), ("Vertical Title and Text", "竖排标题与文本"),
];
const SIZES: [u32; 16] = [10, 12, 14, 16, 18, 20, 24, 28, 32, 36, 40, 44, 54, 60, 72, 96];

fn layout_name(name: &str) -> &str {
    if chinese() { LAYOUTS.iter().find(|l| l.0 == name).map_or(name, |l| l.1) } else { name }
}

/// A piece of text made fit for a slide: paragraphs only. What comes from a slide keeps
/// its look; everything else takes that of the paragraph it is put in.
pub fn for_slide(piece: Fragment, like: &Attrs, own: bool) -> Fragment {
    fn walk(blocks: &Blocks, like: &Attrs, own: bool, out: &mut Blocks) {
        for b in blocks {
            match &**b {
                Block::Para(p) => out.push(para(convert(p, like, own))),
                Block::Table(t) => t.rows.iter().flat_map(|r| &r.cells).filter(|c| !c.is_continued() && !c.is_gap()).for_each(|c| walk(&c.blocks, like, own, out)),
                Block::Control { blocks, .. } => walk(blocks, like, own, out),
                Block::Raw { attrs } => {
                    if let Some(l) = attrs.get("label").and_then(|l| l.as_str()).filter(|l| !l.is_empty()) {
                        out.push(para(Para { attrs: like.clone(), content: Content::plain(l, &no_marks()) }));
                    }
                }
            }
        }
    }
    let (open_start, open_end) = (piece.open_start, piece.open_end || piece.blocks.last().is_some_and(|b| b.para().is_none()));
    let mut blocks = Vec::new();
    walk(&piece.blocks, like, own, &mut blocks);
    Fragment { blocks, open_start, open_end }
}

fn convert(p: &Para, like: &Attrs, own: bool) -> Para {
    // (only slides have looks worked out from a master)
    let from_slide = own && p.attrs.contains_key("look");
    let mut attrs = if from_slide { p.attrs.clone() } else { like.clone() };
    if !from_slide {
        match p.attr("align") {
            Some(a) => drop(attrs.insert("align".into(), a.clone())),
            None => {}
        }
        for k in ["typed", "end"] {
            attrs.remove(k);
        }
    }
    let mut content = Content::default();
    let mut at = 0;
    for r in &p.content.runs {
        let piece = p.content.slice(at..at + r.len);
        at += r.len;
        let fits = |m: &&Mark| match m.kind {
            Kind::Highlight | Kind::Link | Kind::Change => false,
            Kind::Other => m.attrs["xml"].as_str().is_some_and(|x| x.starts_with("<a:")),
            _ => true,
        };
        let marks: Marks = r.marks.iter().filter(fits).cloned().collect();
        let mut atoms = piece.atoms.iter();
        for part in piece.text.split_inclusive(OBJECT) {
            content.append(Content::plain(part, &marks));
            if part.ends_with(OBJECT) {
                let Some(a) = atoms.next() else { continue };
                if a.kind == "raw" && a.text("kind") == "field" && a.text("xml").starts_with("<a:fld") {
                    content.append(Content::atom(a.clone(), &marks));
                } else {
                    content.append(Content::plain(a.text("label"), &marks));
                }
            }
        }
    }
    Para { attrs, content }
}

impl Deck {
    pub(super) fn toolbar(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let frame = egui::Frame::new().fill(cx.theme.chrome).inner_margin(egui::Margin::symmetric(6, 3));
        egui::Panel::top("deck tools").frame(frame).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                if tool("undo", t().undo).keys("Ctrl+Z").enabled(self.can_undo()).show(ui, cx.icons).clicked() {
                    self.undo();
                }
                if tool("redo", t().redo).keys("Ctrl+Y").enabled(self.can_redo()).show(ui, cx.icons).clicked() {
                    self.redo();
                }
                gap(ui);
                let r = tool("new", t().new_slide).label(t().new_slide).show(ui, cx.icons);
                if let Some(Some(layout)) = menu(&r, |ui| self.layouts(ui)) {
                    self.new_slide(&layout, cx);
                }
                let any = !self.slides.is_empty();
                if tool("copy", t().dup_slide).enabled(any).show(ui, cx.icons).clicked() {
                    self.duplicate();
                }
                if tool("delTable", t().del_slide).enabled(any).show(ui, cx.icons).clicked() {
                    self.remove_slide(cx);
                }
                if tool("up", t().slide_up).enabled(self.cur > 0).show(ui, cx.icons).clicked() {
                    self.move_slide(self.cur, self.cur - 1);
                }
                if tool("down", t().slide_down).enabled(self.cur + 1 < self.slides.len()).show(ui, cx.icons).clicked() {
                    self.move_slide(self.cur, self.cur + 1);
                }
                gap(ui);
                if tool("textbox", t().text_box).label(t().text_box).enabled(any).show(ui, cx.icons).clicked() {
                    self.add_text_box();
                }
                if tool("image", t().image).enabled(any).show(ui, cx.icons).clicked() {
                    self.todo = Some(Todo::PickPicture);
                }
                gap(ui);
                self.text_tools(ui, cx);
                gap(ui);
                if tool("play", t().present).keys("F5").label(t().present).enabled(any).show(ui, cx.icons).clicked() {
                    self.present(self.cur);
                }
            });
        });
    }

    fn text_tools(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let now = self.now();
        let mut command = None;
        let name = now.as_ref().map(|n| first_font(if n.look.font == n.look.east { &n.look.east } else { &n.look.font })).unwrap_or_default();
        let fonts = font_list(&self.common.fonts, cx.text);
        match combo(ui, cx.icons, "font", t().font, 112.0, shown_font(&name), &fonts) {
            Some(Pick::Listed(i)) => command = Some(Command::Font(fonts[i].clone())),
            Some(Pick::Typed(s)) if !s.trim().is_empty() => command = Some(Command::Font(s.trim().into())),
            _ => {}
        }
        ui.add_space(4.0);
        let sizes: Vec<String> = SIZES.iter().map(|s| s.to_string()).collect();
        let size = now.as_ref().map(|n| show_size(n.size)).unwrap_or_default();
        match combo(ui, cx.icons, "size", t().size, 50.0, &size, &sizes) {
            Some(Pick::Listed(i)) => command = Some(Command::Size(f64::from(SIZES[i]))),
            Some(Pick::Typed(s)) => command = read_size(&s).map(Command::Size),
            None => {}
        }
        for (icon, tip, keys, on, c) in [
            ("grow", t().grow, "Ctrl+]", false, Command::Larger),
            ("shrink", t().shrink, "Ctrl+[", false, Command::Smaller),
        ] {
            if tool(icon, tip).keys(keys).on(on).show(ui, cx.icons).clicked() {
                command = Some(c);
            }
        }
        gap(ui);
        let look = now.as_ref().map(|n| &n.look);
        for (icon, tip, keys, on, c) in [
            ("bold", t().bold, "Ctrl+B", look.is_some_and(|l| l.bold), Command::Bold),
            ("italic", t().italic, "Ctrl+I", look.is_some_and(|l| l.italic), Command::Italic),
            ("underline", t().underline, "Ctrl+U", look.is_some_and(|l| l.under != Under::None), Command::Underline),
            ("strike", t().strike, "", look.is_some_and(|l| l.strike > 0), Command::Strike),
        ] {
            if tool(icon, tip).keys(keys).on(on).show(ui, cx.icons).clicked() {
                command = Some(c);
            }
        }
        if let Some(color) = color_tool(ui, cx.icons, "color", t().color, &mut self.color, t().auto) {
            command = Some(Command::Color(color));
        }
        gap(ui);
        for (icon, tip, keys, align) in [("alignLeft", t().left, "Ctrl+L", Align::Left), ("alignCenter", t().center, "Ctrl+E", Align::Center), ("alignRight", t().right, "Ctrl+R", Align::Right)] {
            if tool(icon, tip).keys(keys).on(self.alignment() == Some(align)).show(ui, cx.icons).clicked() {
                command = Some(Command::Align(align));
            }
        }
        if let Some(c) = command {
            if !self.format(&c) {
                cx.notes.say(t().pick_text);
            }
        }
    }
    fn alignment(&self) -> Option<Align> {
        let name = |p: &Para| p.attr("align").or_else(|| p.attr("look").map(|l| &l["align"])).and_then(|a| a.as_str()).unwrap_or("left").to_string();
        let name = match &self.editing {
            Some(e) => name(e.ed.focus_para()?),
            None => {
                let s = self.shape(self.sel?)?;
                let first = s.texts().into_iter().next()?;
                name(s.text_at(&first)?.doc.blocks.first()?.para()?)
            }
        };
        Some(match name.as_str() {
            "center" => Align::Center,
            "right" => Align::Right,
            "both" => Align::Justify,
            _ => Align::Left,
        })
    }

    fn layouts(&mut self, ui: &mut Ui) -> Option<String> {
        let mut picked = None;
        let here = self.slide().map(|s| s.layout.clone());
        egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
            for l in &self.common.layouts {
                let name = if l.name.is_empty() { &l.key } else { &l.name };
                if menu_item(ui, layout_name(name), here.as_ref() == Some(&l.key)).clicked() {
                    picked = Some(l.key.clone());
                }
            }
        });
        picked
    }

    pub(super) fn find_bar(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let Some(mut bar) = self.find.take() else { return };
        let frame = egui::Frame::new().fill(cx.theme.paper).inner_margin(egui::Margin::symmetric(10, 4));
        let act = egui::Panel::top("deck find").frame(frame).show(ui, |ui| bar.show(ui, cx.icons)).inner;
        self.find = Some(bar);
        if let Some(act) = act {
            self.search(act, cx);
        }
    }

    pub(super) fn status(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let frame = egui::Frame::new().fill(cx.theme.chrome).inner_margin(egui::Margin::symmetric(12, 3));
        egui::Panel::bottom("deck status").frame(frame).show(ui, |ui| {
            ui.horizontal(|ui| {
                let small = |s: String| egui::RichText::new(s).size(12.0).color(cx.theme.mute);
                let count = if self.slides.is_empty() { t().no_slides.to_string() } else { fill(t().slide_of, &[&(self.cur + 1), &self.slides.len()]) };
                ui.label(small(count));
                ui.with_layout(Layout::right_to_left(Side::Center), |ui| ui.add(egui::Label::new(small(t().deck_hint.into())).truncate()));
            });
        });
    }

    /// The list of slides
    pub(super) fn side(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let theme = cx.theme;
        let wide = if ui.available_width() < 700.0 { 120.0 } else { 196.0 };
        let frame = egui::Frame::new().inner_margin(egui::Margin { left: 6, right: 0, top: 6, bottom: 6 });
        egui::Panel::left("slides").frame(frame).exact_size(wide).resizable(false).show(ui, |ui| {
            // (painted with the slides, not over them)
            cx.canvas.fill(ui.max_rect().expand2(vec2(6.0, 6.0)), theme.chrome.into());
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                let size = self.common.size();
                let across = wide - 46.0;
                let high = across * size.y / size.x;
                let mut act = None;
                let mut tops = Vec::new();
                let mut dropped = None;
                let mut budget = 3; // new pictures for each frame, so that long files open at once
                for i in 0..self.slides.len() {
                    let (row, r) = ui.allocate_exact_size(vec2(wide - 16.0, high + 10.0), Sense::click_and_drag());
                    tops.push(row.min.y);
                    if i == self.cur && self.reveal {
                        ui.scroll_to_rect(row, None);
                    }
                    if !ui.is_rect_visible(row) {
                        continue;
                    }
                    // (the menu of one before can have deleted it)
                    let Some(slide) = self.slides.get(i).cloned() else { break };
                    let place = Rect::from_min_size(pos2(row.max.x - across - 2.0, row.min.y + 5.0), vec2(across, high));
                    ui.painter().text(pos2(place.min.x - 6.0, place.min.y + 1.0), egui::Align2::RIGHT_TOP, i + 1, FontId::proportional(11.0), theme.mute);
                    let pixels = (across * ui.ctx().pixels_per_point()).round() as u16;
                    let ready = self.thumbs.get(&Rc::as_ptr(&slide)).is_some_and(|t| t.1 == pixels);
                    if ready || budget > 0 {
                        budget -= i32::from(!ready);
                        let picture = self.thumb(&slide, pixels, cx);
                        let seen = ui.clip_rect();
                        cx.canvas.clip(seen, |c| c.image(place, &picture));
                    } else {
                        ui.ctx().request_repaint();
                    }
                    let here = i == self.cur;
                    let line = if here { Stroke::new(2.0, theme.accent) } else { Stroke::new(1.0, if r.hovered() { theme.mute } else { theme.rule }) };
                    ui.painter().rect_stroke(place.expand(if here { 2.0 } else { 0.0 }), 0.0, line, StrokeKind::Outside);
                    if slide.hidden {
                        ui.painter().rect_filled(place, 0.0, theme.chrome.gamma_multiply(0.6));
                        ui.painter().line_segment([place.left_top(), place.right_bottom()], Stroke::new(1.5, theme.mute));
                    }
                    if r.clicked() || r.secondary_clicked() {
                        act = Some(i);
                    }
                    if r.dragged() || r.drag_stopped() {
                        dropped = r.interact_pointer_pos().map(|p| (i, p.y, r.drag_stopped()));
                    }
                    r.context_menu(|ui| self.slide_menu(ui, cx));
                }
                // where a slide that is dragged would go
                if let Some((from, y, done)) = dropped {
                    let step = high + 14.0;
                    let first = tops.first().copied().unwrap_or(0.0);
                    let to = ((y - first) / step).round().clamp(0.0, self.slides.len() as f32) as usize;
                    let line = first + to as f32 * step - 2.0;
                    ui.painter().hline(ui.min_rect().x_range().shrink(6.0), line, Stroke::new(2.0, theme.accent));
                    if done {
                        self.move_slide(from, if to > from { to - 1 } else { to });
                    }
                }
                if let Some(i) = act {
                    self.go(i);
                    self.in_list = true;
                    self.reveal = false;
                } else {
                    self.reveal = false;
                }
            });
        });
    }

    fn slide_menu(&mut self, ui: &mut Ui, cx: &mut Cx) {
        ui.spacing_mut().item_spacing = vec2(0.0, 1.0);
        let hidden = self.slide().is_some_and(|s| s.hidden);
        if item(ui, Some((cx.icons, "cut")), t().cut, "Ctrl+X", false, true).clicked() {
            self.copy(true);
            ui.close();
        }
        if item(ui, Some((cx.icons, "copy")), t().copy, "Ctrl+C", false, true).clicked() {
            self.copy(false);
            ui.close();
        }
        if item(ui, Some((cx.icons, "paste")), t().paste, "Ctrl+V", false, true).clicked() {
            self.todo = Some(Todo::Paste { plain: false });
            ui.close();
        }
        menu_line(ui);
        if item(ui, Some((cx.icons, "new")), t().new_slide, "", false, true).clicked() {
            let layout = self.slide().map(|s| s.layout.clone()).unwrap_or_default();
            // after a title slide comes one with content
            let next = self.common.layouts.iter().position(|l| l.key == layout).map(|i| if i == 0 && self.cur == 0 { 1.min(self.common.layouts.len() - 1) } else { i }).unwrap_or(0);
            if let Some(l) = self.common.layouts.get(next).map(|l| l.key.clone()) {
                self.new_slide(&l, cx);
            }
            ui.close();
        }
        if item(ui, Some((cx.icons, "")), t().dup_slide, "Ctrl+D", false, true).clicked() {
            self.duplicate();
            ui.close();
        }
        if item(ui, Some((cx.icons, "")), if hidden { t().show_slide } else { t().hide_slide }, "", false, true).clicked() {
            self.hide_slide();
            ui.close();
        }
        menu_line(ui);
        if item(ui, Some((cx.icons, "up")), t().slide_up, "", false, self.cur > 0).clicked() {
            self.move_slide(self.cur, self.cur - 1);
            ui.close();
        }
        if item(ui, Some((cx.icons, "down")), t().slide_down, "", false, self.cur + 1 < self.slides.len()).clicked() {
            self.move_slide(self.cur, self.cur + 1);
            ui.close();
        }
        menu_line(ui);
        if item(ui, Some((cx.icons, "delTable")), t().del_slide, "Delete", false, true).clicked() {
            self.remove_slide(cx);
            ui.close();
        }
    }

    pub(super) fn stage_menu(&mut self, response: &egui::Response, cx: &mut Cx) {
        Popup::context_menu(response).close_behavior(PopupCloseBehavior::CloseOnClick).show(|ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 1.0);
            let text = self.editing.as_ref().is_some_and(|e| !e.ed.is_collapsed());
            let any = text || self.editing.is_none() && self.sel.is_some();
            if item(ui, Some((cx.icons, "cut")), t().cut, "Ctrl+X", false, any).clicked() {
                self.copy(true);
            }
            if item(ui, Some((cx.icons, "copy")), t().copy, "Ctrl+C", false, any).clicked() {
                self.copy(false);
            }
            if item(ui, Some((cx.icons, "paste")), t().paste, "Ctrl+V", false, true).clicked() {
                self.todo = Some(Todo::Paste { plain: false });
            }
            if self.editing.is_none() && self.sel.is_some() {
                menu_line(ui);
                if item(ui, Some((cx.icons, "delTable")), t().delete, "Delete", false, true).clicked() {
                    self.delete_shape();
                }
            }
        });
    }
}

/// The first name in a list of fonts as CSS has it
pub fn first_font(list: &str) -> String {
    list.split(',').next().unwrap_or("").trim().trim_matches(['\'', '"']).to_string()
}
