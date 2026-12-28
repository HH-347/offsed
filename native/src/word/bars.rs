//! The bars around the pages, their menus and dialogs, and the small windows to fill in
//! the fields of a form.

use super::{Dialog, Todo, Word, commands};
use crate::app::{Cx, full_link, heading, window};
use crate::i18n::{chinese, fill, style_name, t};
use crate::rich::doc::*;
use crate::rich::format::{Command, HIGHLIGHTS, NAMED_SIZES, SIZES, read_size, show_size};
use crate::rich::lines::{Align, Under};
use crate::rich::numbers::number;
use crate::sheet::bars::{font_list, shown_font};
use crate::theme::Theme;
use crate::tools::{Pick, buttons, chooser, color_tool, combo, gap, item, link_fields, menu, menu_item, menu_line, tool};
use egui::{Align as Stand, Color32, CornerRadius, Key, Layout, Popup, PopupCloseBehavior, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use serde_json::{Value, json};

impl Word {
    pub(super) fn toolbar(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let frame = egui::Frame::new().fill(cx.theme.chrome).inner_margin(egui::Margin::symmetric(6, 3));
        egui::Panel::top("word tools").frame(frame).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                let (undo, redo) = (self.ed().can_undo(), self.ed().can_redo());
                if tool("undo", t().undo).keys("Ctrl+Z").enabled(undo).show(ui, cx.icons).clicked() {
                    self.ed_mut().undo();
                }
                if tool("redo", t().redo).keys("Ctrl+Y").enabled(redo).show(ui, cx.icons).clicked() {
                    self.ed_mut().redo();
                }
                gap(ui);
                self.style_tool(ui, cx);
                gap(ui);
                self.text_tools(ui, cx);
                gap(ui);
                self.paragraph_tools(ui, cx);
                gap(ui);
                if tool("image", t().image).show(ui, cx.icons).clicked() {
                    self.todo = Some(Todo::PickPicture);
                }
                let r = tool("table", t().table).show(ui, cx.icons);
                if let Some(Some((rows, columns))) = menu(&r, table_size) {
                    self.insert_table(rows, columns);
                }
                if tool("pageBreak", t().page_break).keys("Ctrl+Enter").enabled(self.side.is_none()).show(ui, cx.icons).clicked() {
                    commands::page_break(&mut self.main);
                }
                if tool("link", t().link).keys("Ctrl+K").show(ui, cx.icons).clicked() {
                    self.ask_link();
                }
                gap(ui);
                if tool("pageSetup", t().page_setup).show(ui, cx.icons).clicked() {
                    self.close_side();
                    self.dialog = Some(Dialog::Page(PageSetup::new(self.page_now())));
                }
                if tool("headFoot", t().head_foot).on(self.side.is_some()).show(ui, cx.icons).clicked() {
                    if self.side.is_some() {
                        self.close_side();
                    } else {
                        self.edit_side(self.current_page(), "header", cx);
                    }
                }
            });
        });
    }

    fn style_tool(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let styles = &self.book.styles;
        let now = commands::style_of(self.ed(), styles);
        // the usual one, then those everybody knows, then those of the file
        let order = ["title", "subtitle", "heading 1", "heading 2", "heading 3", "heading 4", "quote", "list paragraph", "no spacing"];
        let rank = |name: &str| order.iter().position(|o| *o == name.to_lowercase()).unwrap_or(100);
        let normal = styles.style(None).map_or(t().normal.to_string(), |s| style_name(&s.name).to_string());
        let mut list: Vec<_> = styles.list.iter().filter(|s| s.id != styles.default && !s.hidden && !(s.missing && rank(&s.name) == 100)).collect();
        list.sort_by(|a, b| (rank(&a.name), a.name.to_lowercase()).cmp(&(rank(&b.name), b.name.to_lowercase())));
        let mut ids = vec![String::new()];
        let mut names = vec![normal];
        for s in list {
            ids.push(s.id.clone());
            names.push(style_name(&s.name).to_string());
        }
        let value = ids.iter().position(|i| *i == now).map(|i| names[i].clone()).unwrap_or_else(|| styles.style(Some(&now)).map_or(now.clone(), |s| style_name(&s.name).to_string()));
        if let Some(i) = chooser(ui, cx.icons, "style", t().style, 124.0, &value, &names) {
            commands::set_style(self.ed_mut(), &ids[i]);
        }
    }

    fn text_tools(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let now = self.now();
        let mut command = None;
        // the font that matters to who reads this: in Chinese the one for Chinese text
        let name = now.as_ref().map(|n| crate::deck::first_font(if chinese() { &n.look.east } else { &n.look.font })).unwrap_or_default();
        let fonts = font_list(&self.book.styles.fonts, cx.text);
        match combo(ui, cx.icons, "font", t().font, 118.0, shown_font(&name), &fonts) {
            Some(Pick::Listed(i)) => command = Some(Command::Font(fonts[i].clone())),
            Some(Pick::Typed(s)) if !s.trim().is_empty() => command = Some(Command::Font(s.trim().into())),
            _ => {}
        }
        ui.add_space(4.0);
        let mut sizes: Vec<String> = Vec::new();
        if chinese() {
            sizes.extend(NAMED_SIZES.iter().map(|(n, pt)| format!("{n}  {}", show_size(*pt))));
            sizes.push(String::new());
        }
        sizes.extend(SIZES.iter().map(|s| show_size(*s)));
        let size = now.as_ref().map(|n| show_size(n.size)).unwrap_or_default();
        match combo(ui, cx.icons, "size", t().size, 54.0, &size, &sizes) {
            Some(Pick::Listed(i)) => command = sizes[i].split_whitespace().last().and_then(read_size).map(Command::Size),
            Some(Pick::Typed(s)) => command = read_size(&s).map(Command::Size),
            None => {}
        }
        for (icon, tip, keys, c) in [("grow", t().grow, "Ctrl+]", Command::Larger), ("shrink", t().shrink, "Ctrl+[", Command::Smaller)] {
            if tool(icon, tip).keys(keys).show(ui, cx.icons).clicked() {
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
            ("sup", t().sup, "Ctrl+Shift+=", now.as_ref().is_some_and(|n| n.raised), Command::Raised),
            ("sub", t().sub, "Ctrl+=", now.as_ref().is_some_and(|n| n.lowered), Command::Lowered),
        ] {
            if tool(icon, tip).keys(keys).on(on).show(ui, cx.icons).clicked() {
                command = Some(c);
            }
        }
        if let Some(color) = color_tool(ui, cx.icons, "color", t().color, &mut self.color, t().auto) {
            command = Some(Command::Color(color));
        }
        if let Some(h) = self.highlight_tool(ui, cx) {
            command = Some(Command::Highlight(h));
        }
        if tool("clear", t().clear).keys("Ctrl+Space").show(ui, cx.icons).clicked() {
            command = Some(Command::Clear);
        }
        if let Some(c) = command {
            self.format(&c);
        }
    }

    fn highlight_tool(&mut self, ui: &mut Ui, cx: &mut Cx) -> Option<Option<&'static str>> {
        let mut picked = None;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            let main = tool("highlight", t().highlight).show(ui, cx.icons);
            let color = |name: &str| crate::canvas::Ink::rgb(HIGHLIGHTS.iter().find(|h| h.0 == name).map_or(0xffff00, |h| h.1)).egui();
            let bar = Rect::from_min_max(pos2(main.rect.min.x + 6.0, main.rect.max.y - 6.0), pos2(main.rect.max.x - 6.0, main.rect.max.y - 3.0));
            ui.painter().rect_filled(bar, CornerRadius::ZERO, color(self.highlight));
            if main.clicked() {
                picked = Some(Some(self.highlight));
            }
            let arrow = tool("chevron", t().highlight).small().width(14.0).show(ui, cx.icons);
            Popup::menu(&arrow).show(|ui| {
                ui.spacing_mut().item_spacing = vec2(3.0, 3.0);
                for row in HIGHLIGHTS[..15].chunks(5) {
                    ui.horizontal(|ui| {
                        for (name, _) in row {
                            let (rect, r) = ui.allocate_exact_size(Vec2::splat(24.0), Sense::click());
                            ui.painter().rect(rect, CornerRadius::same(3), color(name), Stroke::new(1.0, Color32::from_black_alpha(40)), StrokeKind::Inside);
                            if r.hovered() {
                                ui.painter().rect_stroke(rect.expand(1.0), CornerRadius::same(4), Stroke::new(2.0, cx.theme.ink), StrokeKind::Middle);
                            }
                            if r.clicked() {
                                self.highlight = name;
                                picked = Some(Some(*name));
                            }
                        }
                    });
                }
                if menu_item(ui, t().none, false).clicked() {
                    picked = Some(None);
                }
            });
        });
        picked
    }

    fn paragraph_tools(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let ed = self.ed();
        let p = ed.doc.para(&ed.range().0.path).cloned().unwrap_or_default();
        let styles = self.book.styles.clone();
        let align = p.attr("align").and_then(Value::as_str).and_then(super::look::align_from).or(super::plain_dress(&styles).props(&p).align).unwrap_or_default();
        for (icon, tip, keys, a) in [
            ("alignLeft", t().left, "Ctrl+L", Align::Left),
            ("alignCenter", t().center, "Ctrl+E", Align::Center),
            ("alignRight", t().right, "Ctrl+R", Align::Right),
            ("justify", t().justify, "Ctrl+J", Align::Justify),
        ] {
            if tool(icon, tip).keys(keys).on(align == a).show(ui, cx.icons).clicked() {
                self.format(&Command::Align(a));
            }
        }
        gap(ui);
        let list = commands::list_now(self.ed(), &styles);
        if tool("bullets", t().bullets).keys("Ctrl+Shift+L").on(list == Some(true)).show(ui, cx.icons).clicked() {
            self.toggle_list(true);
        }
        if tool("numbering", t().numbering).on(list == Some(false)).show(ui, cx.icons).clicked() {
            self.toggle_list(false);
        }
        if tool("outdent", t().outdent).show(ui, cx.icons).clicked() {
            commands::indent(self.ed_mut(), &styles, -1);
        }
        if tool("indent", t().indent).show(ui, cx.icons).clicked() {
            commands::indent(self.ed_mut(), &styles, 1);
        }
        if tool("firstLine", t().first_line).on(commands::has_first_line(&p)).show(ui, cx.icons).clicked() {
            commands::first_line(self.ed_mut());
        }
        let r = tool("lineSpacing", t().line_spacing).show(ui, cx.icons);
        let picked = menu(&r, |ui| {
            let mut picked = None;
            for s in commands::SPACINGS {
                let label = if s.fract() == 0.0 { format!("{s:.1}") } else { format!("{s}") };
                if menu_item(ui, &label, commands::has_spacing(&p, s)).clicked() {
                    picked = Some(s);
                }
            }
            picked
        });
        if let Some(Some(s)) = picked {
            commands::line_spacing(self.ed_mut(), s);
        }
    }

    /// The bar for the table the cursor is in
    pub(super) fn table_bar(&mut self, ui: &mut Ui, cx: &mut Cx) {
        if self.ed().in_table().is_none() {
            return;
        }
        let frame = egui::Frame::new().fill(cx.theme.chrome).inner_margin(egui::Margin { left: 6, right: 6, top: 0, bottom: 3 });
        egui::Panel::top("word table").frame(frame).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                for (icon, label, act) in table_acts() {
                    if tool(icon, label).label(label).show(ui, cx.icons).clicked() {
                        act(self.ed_mut());
                    }
                }
            });
        });
    }

    pub(super) fn find_bar(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let Some(mut bar) = self.find.take() else { return };
        let frame = egui::Frame::new().fill(cx.theme.paper).inner_margin(egui::Margin::symmetric(10, 4));
        let act = egui::Panel::top("word find").frame(frame).show(ui, |ui| bar.show(ui, cx.icons)).inner;
        self.find = Some(bar);
        if let Some(act) = act {
            self.search(act, cx);
        }
    }

    pub(super) fn status(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let version = self.main.version;
        if self.counted.0 != version {
            // (not at every letter in a long text)
            let still = self.seen.as_ref().is_none_or(|s| s.version == self.edits()) && self.blink.elapsed().as_millis() > 250;
            if still || self.main.doc.blocks.len() < 400 {
                self.counted = (version, commands::count(&self.main.doc));
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
            }
        }
        let frame = egui::Frame::new().fill(cx.theme.chrome).inner_margin(egui::Margin { left: 12, right: 6, top: 0, bottom: 0 });
        egui::Panel::bottom("word status").frame(frame).show(ui, |ui| {
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 27.0), Sense::hover());
            let small = |s: String| egui::RichText::new(s).size(12.0).color(cx.theme.mute);
            let mut right = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(Layout::right_to_left(Stand::Center)));
            right.spacing_mut().item_spacing.x = 2.0;
            if let Some(z) = crate::tools::zoom_tools(&mut right, cx.icons, self.zoom) {
                self.set_zoom(z, self.view.center());
            }
            let room = Rect::from_min_max(row.min, pos2(right.min_rect().min.x - 10.0, row.max.y));
            let mut left = ui.new_child(egui::UiBuilder::new().max_rect(room).layout(Layout::left_to_right(Stand::Center)));
            left.spacing_mut().item_spacing.x = 18.0;
            let pages = self.book.layout.pages.len();
            if pages > 0 {
                left.label(small(fill(t().page_of, &[&(self.current_page() + 1), &pages])));
            }
            let (words, chars) = self.counted.1;
            left.label(small(fill(t().words, &[&words]))).on_hover_text(fill(t().characters, &[&chars]));
        });
    }

    pub(super) fn stage_menu(&mut self, response: &egui::Response, cx: &mut Cx) {
        Popup::context_menu(response).close_behavior(PopupCloseBehavior::CloseOnClick).show(|ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 1.0);
            let any = !self.ed().is_collapsed();
            if item(ui, Some((cx.icons, "cut")), t().cut, "Ctrl+X", false, any).clicked() {
                self.copy(true);
            }
            if item(ui, Some((cx.icons, "copy")), t().copy, "Ctrl+C", false, any).clicked() {
                self.copy(false);
            }
            if item(ui, Some((cx.icons, "paste")), t().paste, "Ctrl+V", false, true).clicked() {
                self.todo = Some(Todo::Paste { plain: false });
            }
            if item(ui, Some((cx.icons, "")), t().paste_plain, "Ctrl+Shift+V", false, true).clicked() {
                self.todo = Some(Todo::Paste { plain: true });
            }
            menu_line(ui);
            if let Some((url, ..)) = commands::link_at(self.ed()) {
                if !url.starts_with('#') && item(ui, Some((cx.icons, "")), t().open_link, "", false, true).clicked() {
                    self.todo = Some(Todo::OpenLink(url));
                }
                if item(ui, Some((cx.icons, "link")), t().change_link, "Ctrl+K", false, true).clicked() {
                    self.ask_link();
                }
                if item(ui, Some((cx.icons, "")), t().remove_link, "", false, true).clicked() {
                    commands::remove_link(self.ed_mut());
                }
            } else if item(ui, Some((cx.icons, "link")), t().link, "Ctrl+K", false, true).clicked() {
                self.ask_link();
            }
            if self.ed().in_table().is_some() {
                menu_line(ui);
                for (icon, label, act) in table_acts() {
                    if item(ui, Some((cx.icons, icon)), label, "", false, true).clicked() {
                        act(self.ed_mut());
                    }
                }
            }
        });
    }

    /// What one can put into a header or footer, next to it
    pub(super) fn show_side_bar(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let Some((page, kind)) = self.side.as_ref().map(|s| (s.page, s.kind)) else { return };
        let Some(p) = self.book.layout.pages.get(page) else { return };
        let (scale, origin) = (self.scale(), self.origin());
        let top = kind == "header";
        let y = if top { p.y + p.top + 3.0 } else { p.y + p.tall - p.bottom - 3.0 };
        let at = origin + vec2(p.x + p.left, y) * scale;
        let high = 34.0;
        let at = pos2(at.x, if top { at.y } else { at.y - high });
        if at.y + high < self.view.min.y || at.y > self.view.max.y {
            return;
        }
        let theme = cx.theme;
        let mut act = None;
        egui::Area::new(egui::Id::unique("side bar")).order(egui::Order::Middle).fixed_pos(at).constrain_to(self.view).show(ui.ctx(), |ui| {
            egui::Frame::new().fill(theme.paper).stroke(Stroke::new(1.0, theme.rule)).corner_radius(6).inner_margin(egui::Margin::symmetric(8, 3)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.label(egui::RichText::new(if top { t().header } else { t().footer }).color(theme.mute));
                    for (i, label) in [t().page_number, t().page_count, t().done].into_iter().enumerate() {
                        if crate::tools::small_button(ui, label, 0.0).clicked() {
                            act = Some(i);
                        }
                    }
                });
            });
        });
        match act {
            Some(0) => self.insert_page_field("PAGE"),
            Some(1) => self.insert_page_field("NUMPAGES"),
            Some(_) => self.close_side(),
            None => {}
        }
    }

    // ------------------------------------------------------------ dialogs

    pub(super) fn dialogs(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let Some(dialog) = self.dialog.take() else { return };
        let ctx = ui.ctx().clone();
        match dialog {
            Dialog::Link { mut url, mut label, had } => {
                let mut done = None;
                let words: &[&str] = if had { &[t().ok, t().remove_link, t().cancel] } else { &[t().insert, t().cancel] };
                let alone = self.ed().is_collapsed() && !had;
                let closed = window(&ctx, "link", 400.0, |ui| {
                    heading(ui, t().link);
                    let r = link_fields(ui, &mut url, alone.then_some(&mut label));
                    done = buttons(ui, words, r);
                });
                match done {
                    Some(0) => {
                        if let Some(target) = full_link(&url) {
                            commands::set_link(self.ed_mut(), &target, &label);
                        }
                    }
                    Some(1) if had => commands::remove_link(self.ed_mut()),
                    None if !closed => self.dialog = Some(Dialog::Link { url, label, had }),
                    _ => {}
                }
            }
            Dialog::Page(mut setup) => {
                let mut done = None;
                let closed = window(&ctx, "page setup", 420.0, |ui| {
                    heading(ui, t().page_setup);
                    let enter = setup.show(ui, cx);
                    done = buttons(ui, &[t().ok, t().cancel], enter);
                });
                match done {
                    Some(0) => {
                        let now = setup.result();
                        if now != setup.was {
                            self.set_page(&setup.was, &now);
                        }
                    }
                    None if !closed => self.dialog = Some(Dialog::Page(setup)),
                    _ => {}
                }
            }
        }
    }

    // ------------------------------------------------------------ forms

    /// Ticks the field at a place, or opens a small window to choose or type. Without a
    /// place it is the one that is selected.
    pub(super) fn open_field(&mut self, at: Option<Pos>) {
        self.done_filling(true);
        let Some(at) = at.or_else(|| super::field(self.ed())) else { return };
        let Some(atom) = self.ed().doc.para(&at.path).and_then(|p| p.content.atom_at(at.at)).filter(|a| a.kind == "control").cloned() else { return };
        self.ed_mut().select(at.clone(), Pos::new(at.path.clone(), at.at + OBJECT.len_utf8()));
        let info = atom.attrs.get("info").cloned().unwrap_or(Value::Null);
        if info["locked"] == true {
            return;
        }
        let kind = atom.text("kind").to_string();
        if kind == "check" {
            let _ = commands::fill_in(self.ed_mut(), &at, &json!({"on": info["on"] != true}));
            return;
        }
        let was = if atom.attrs.get("empty") == Some(&json!(true)) { String::new() } else { atom.text("label").to_string() };
        let text = |k: &str| info[k].as_str().unwrap_or("").to_string();
        let day = text("date");
        let shown = Day::parse(&day).unwrap_or_else(Day::today);
        self.filling = Some(Filling {
            at,
            kind,
            text: was.clone(),
            was,
            title: text("title"),
            options: info["options"].as_array().into_iter().flatten().filter_map(|o| o.as_str().map(str::to_string)).collect(),
            free: info["free"] == true,
            lines: info["lines"] == true,
            max: info["max"].as_u64().map(|m| m as usize),
            format: text("format"),
            chinese: if text("lang").is_empty() { chinese() } else { text("lang").starts_with("zh") },
            day: Day::parse(&day),
            month: (shown.year, shown.month),
            fresh: true,
        });
    }

    /// Closes the small window, and keeps what was typed in it.
    pub(super) fn done_filling(&mut self, keep: bool) {
        let Some(f) = self.filling.take() else { return };
        if keep && f.kind != "date" && f.text != f.was && (f.options.is_empty() || f.free) {
            let _ = commands::fill_in(self.ed_mut(), &f.at, &json!({"text": f.text}));
        }
    }

    pub(super) fn show_field(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let Some(at) = self.filling.as_ref().map(|f| f.at.clone()) else { return };
        let Some(r) = self.place_of(&at, OBJECT.len_utf8(), cx.text).first().copied() else {
            self.filling = None;
            return;
        };
        let (scale, origin) = (self.scale(), self.origin());
        let below: Pos2 = origin + vec2(r.min.x, r.max.y) * scale + vec2(0.0, 4.0);
        let theme = cx.theme;
        let Some(f) = &mut self.filling else { return };
        let mut act = None;
        egui::Area::new(egui::Id::unique("filling")).order(egui::Order::Foreground).fixed_pos(below).constrain(true).show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                if !f.title.is_empty() {
                    ui.label(egui::RichText::new(&f.title).size(12.0).color(theme.mute));
                }
                act = f.show(ui, cx);
            });
        });
        let back = ui.input(|i| i.key_pressed(Key::Escape));
        let tab = ui.input(|i| i.key_pressed(Key::Tab).then_some(i.modifiers.shift));
        if let Some(value) = act {
            self.filling = None;
            if let Some(value) = value {
                let _ = commands::fill_in(self.ed_mut(), &at, &value);
            }
        } else if back {
            self.filling = None;
        } else if let Some(shift) = tab {
            // on to the next field, or back to the one before
            self.done_filling(true);
            let all = commands::fields(&self.ed().doc);
            let here = all.iter().position(|p| *p == at);
            let to = here.and_then(|i| if shift { i.checked_sub(1) } else { Some(i + 1) }).and_then(|i| all.get(i)).cloned();
            if let Some(to) = to {
                let check = self.ed().doc.para(&to.path).and_then(|p| p.content.atom_at(to.at)).is_some_and(|a| a.text("kind") == "check");
                if check {
                    self.ed_mut().select(to.clone(), Pos::new(to.path.clone(), to.at + OBJECT.len_utf8()));
                } else {
                    self.open_field(Some(to));
                }
            }
        }
        if self.filling.is_none() {
            ui.memory_mut(|m| m.stop_text_input());
        }
    }
}

type TableAct = (&'static str, &'static str, fn(&mut crate::rich::edit::Editor));

fn table_acts() -> [TableAct; 7] {
    [
        ("rowAbove", t().row_above, |ed| ed.add_row(false)),
        ("rowBelow", t().row_below, |ed| ed.add_row(true)),
        ("colLeft", t().col_left, |ed| ed.add_column(false)),
        ("colRight", t().col_right, |ed| ed.add_column(true)),
        ("delRow", t().del_row, |ed| ed.delete_rows()),
        ("delCol", t().del_col, |ed| ed.delete_columns()),
        ("delTable", t().del_table, |ed| ed.delete_table()),
    ]
}

/// A field of squares to pick how many rows and columns a new table has
fn table_size(ui: &mut Ui) -> Option<(usize, usize)> {
    const N: usize = 8;
    const STEP: f32 = 21.0;
    let theme = Theme::of(ui.ctx());
    let (area, r) = ui.allocate_exact_size(Vec2::splat(STEP * N as f32), Sense::click());
    let over = r.hover_pos().or(r.interact_pointer_pos()).map(|p| {
        let at = |v: f32| ((v / STEP) as usize).min(N - 1) + 1;
        (at(p.y - area.min.y), at(p.x - area.min.x))
    });
    for row in 0..N {
        for column in 0..N {
            let square = Rect::from_min_size(area.min + vec2(column as f32, row as f32) * STEP, Vec2::splat(STEP - 3.0));
            let on = over.is_some_and(|(r, c)| row < r && column < c);
            let (fill, line) = if on { (theme.on, theme.accent) } else { (theme.paper, theme.rule) };
            ui.painter().rect(square, CornerRadius::same(2), fill, Stroke::new(1.0, line), StrokeKind::Inside);
            crate::tools::known(ui, &format!("{} × {} squares", row + 1, column + 1), square);
        }
    }
    ui.vertical_centered(|ui| {
        ui.set_width(STEP * N as f32);
        ui.label(over.map_or(t().table.to_string(), |(r, c)| format!("{r} × {c}")));
    });
    over.filter(|_| r.clicked())
}

// ---------------------------------------------------------------- the page

/// In twentieths of a point, as Word writes them
const PAPERS: [(&str, f64, f64); 7] =
    [("A4", 11906.0, 16838.0), ("A3", 16838.0, 23811.0), ("A5", 8391.0, 11906.0), ("B5", 10318.0, 14570.0), ("16K", 10433.0, 14742.0), ("Letter", 12240.0, 15840.0), ("Legal", 12240.0, 20160.0)];
const SIDES: [&str; 4] = ["top", "bottom", "left", "right"];

pub(super) struct PageSetup {
    pub was: Value,
    papers: Vec<(String, f64, f64)>,
    paper: usize,
    landscape: bool,
    /// How much a centimetre or an inch is
    unit: f64,
    /// As it is typed, and as it was
    margins: [(String, String); 4],
}

impl PageSetup {
    pub fn new(was: Value) -> PageSetup {
        let inches = !chinese() && crate::host::region().inches;
        let unit = if inches { 1440.0 } else { 1440.0 / 2.54 };
        let n = |k: &str| was[k].as_f64().unwrap_or(0.0);
        let (w, h) = (n("w"), n("h"));
        let (short, long) = (w.min(h), w.max(h));
        let near = |a: f64, b: f64| (a - b).abs() < 30.0;
        let mut papers: Vec<(String, f64, f64)> = PAPERS.iter().map(|p| (p.0.to_string(), p.1, p.2)).collect();
        let paper = papers.iter().position(|p| near(p.1, short) && near(p.2, long)).unwrap_or_else(|| {
            papers.insert(0, (t().custom_paper.into(), short, long));
            0
        });
        let margins = SIDES.map(|k| {
            let text = format!("{}", (n(k) / unit * 100.0).round() / 100.0);
            (text.clone(), text)
        });
        PageSetup { papers, paper, landscape: w > h, unit, margins, was }
    }

    /// Tells whether Enter was pressed in a field.
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx) -> bool {
        let theme = cx.theme;
        let mut enter = false;
        let label = |ui: &mut Ui, text: &str| ui.label(egui::RichText::new(text).color(theme.mute));
        let half = (ui.available_width() - 16.0) / 2.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            ui.vertical(|ui| {
                label(ui, t().paper);
                let names: Vec<String> = self.papers.iter().map(|p| p.0.clone()).collect();
                if let Some(i) = chooser(ui, cx.icons, "paper", t().paper, half, &names[self.paper], &names) {
                    self.paper = i;
                }
            });
            ui.vertical(|ui| {
                label(ui, t().orientation);
                let ways = [t().portrait.to_string(), t().landscape.to_string()];
                if let Some(i) = chooser(ui, cx.icons, "orientation", t().orientation, half, &ways[usize::from(self.landscape)], &ways) {
                    self.landscape = i == 1;
                }
            });
        });
        ui.add_space(12.0);
        label(ui, if self.unit > 1000.0 { t().margins_inch } else { t().margins });
        let quarter = (ui.available_width() - 3.0 * 12.0) / 4.0;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            for ((text, _), name) in self.margins.iter_mut().zip([t().top_m, t().bottom_m, t().left_m, t().right_m]) {
                ui.vertical(|ui| {
                    label(ui, name);
                    let r = ui.add_sized([quarter, 28.0], egui::TextEdit::singleline(text).margin(egui::Margin::symmetric(8, 0)).align(egui::Align2::LEFT_CENTER));
                    enter |= r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                });
            }
        });
        ui.add_space(16.0);
        enter
    }

    pub fn result(&self) -> Value {
        let n = |k: &str| self.was[k].as_f64().unwrap_or(0.0);
        let (_, a, b) = &self.papers[self.paper];
        let (w, h) = if self.landscape { (*b, *a) } else { (*a, *b) };
        let mut now = self.was.clone();
        let near = |a: f64, b: f64| (a - b).abs() < 30.0;
        let (w, h) = if near(w, n("w")) && near(h, n("h")) { (n("w"), n("h")) } else { (w, h) };
        let mut sides = SIDES.map(n);
        for (side, (text, was)) in sides.iter_mut().zip(&self.margins) {
            if let Some(v) = text.trim().replace(',', ".").parse::<f64>().ok().filter(|v| *v >= 0.0 && text != was) {
                *side = (v * self.unit).round();
            }
        }
        // something has to be left to write on
        if w - sides[2] - sides[3] < 720.0 {
            (sides[2], sides[3]) = (n("left").min(w / 4.0), n("right").min(w / 4.0));
        }
        if h - sides[0] - sides[1] < 720.0 {
            (sides[0], sides[1]) = (n("top").min(h / 4.0), n("bottom").min(h / 4.0));
        }
        (now["w"], now["h"]) = (json!(w as i64), json!(h as i64));
        for (k, v) in SIDES.iter().zip(sides) {
            now[*k] = json!(v.round() as i64);
        }
        now
    }
}

// ---------------------------------------------------------------- the fields of a form

/// A field somebody is filling in, in a small window under it
pub(super) struct Filling {
    pub at: Pos,
    pub kind: String,
    text: String,
    was: String,
    title: String,
    options: Vec<String>,
    /// Something else than the options can be typed
    free: bool,
    /// Several lines
    lines: bool,
    max: Option<usize>,
    format: String,
    chinese: bool,
    day: Option<Day>,
    /// The month the calendar shows
    month: (i64, u32),
    fresh: bool,
}

impl Filling {
    /// Gives what was picked or typed: `Some(None)` closes it as it is.
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx) -> Option<Option<Value>> {
        if self.kind == "date" {
            return self.calendar(ui, cx).map(|d| Some(json!({"date": d.iso(), "text": d.write(&self.format, self.chinese)})));
        }
        let mut picked = None;
        if self.options.is_empty() || self.free {
            let id = egui::Id::unique("filling text");
            let mut edit = if self.lines { egui::TextEdit::multiline(&mut self.text).desired_rows(3) } else { egui::TextEdit::singleline(&mut self.text) };
            if let Some(max) = self.max.filter(|m| *m > 0) {
                edit = edit.char_limit(max);
            }
            let r = ui.add(edit.id(id).desired_width(240.0).margin(egui::Margin::symmetric(8, 6)));
            // (first a window is only measured, and the end of the click that opened it would
            // take the keyboard away again)
            if self.fresh && !ui.is_sizing_pass() && !ui.input(|i| i.pointer.any_down() || i.pointer.any_released()) {
                self.fresh = false;
                r.request_focus();
                crate::tools::select_all(ui, id, &self.text);
            }
            if !self.lines && r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                picked = Some((self.text != self.was).then(|| json!({"text": self.text})));
            }
        }
        ui.spacing_mut().item_spacing = vec2(0.0, 1.0);
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for o in &self.options {
                if menu_item(ui, o, *o == self.was).clicked() {
                    picked = Some(Some(json!({"text": o})));
                }
            }
        });
        picked
    }

    fn calendar(&mut self, ui: &mut Ui, cx: &mut Cx) -> Option<Day> {
        const CELL: f32 = 30.0;
        let theme = cx.theme;
        let mut picked = None;
        ui.set_width(CELL * 7.0);
        ui.spacing_mut().item_spacing = vec2(0.0, 1.0);
        let (year, month) = self.month;
        ui.horizontal(|ui| {
            if tool("left", t().prev).small().show(ui, cx.icons).clicked() {
                self.month = if month == 1 { (year - 1, 12) } else { (year, month - 1) };
            }
            let title = if chinese() { format!("{year} 年 {month} 月") } else { format!("{} {year}", MONTHS[month as usize - 1]) };
            ui.add_sized([CELL * 7.0 - 60.0, 26.0], egui::Label::new(egui::RichText::new(title).family(crate::theme::bold())));
            if tool("right", t().next).small().show(ui, cx.icons).clicked() {
                self.month = if month == 12 { (year + 1, 1) } else { (year, month + 1) };
            }
        });
        let names: [&str; 7] = if chinese() { ["日", "一", "二", "三", "四", "五", "六"] } else { ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"] };
        let cell = |ui: &mut Ui, text: &str, color: Color32, sense: Sense| {
            let (r, response) = ui.allocate_exact_size(Vec2::splat(CELL), sense);
            if response.hovered() && sense.senses_click() {
                ui.painter().rect_filled(r.shrink(1.0), CornerRadius::same(4), theme.hover);
            }
            ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, text, egui::FontId::proportional(13.0), color);
            (r, response)
        };
        ui.horizontal(|ui| names.iter().for_each(|n| drop(cell(ui, n, theme.mute, Sense::hover()))));
        let first = Day { year, month, day: 1 };
        let (before, days) = (first.weekday(), first.days_in_month());
        let today = Day::today();
        for week in 0..(before + days).div_ceil(7) {
            ui.horizontal(|ui| {
                for column in 0..7 {
                    let n = week * 7 + column;
                    if n < before || n >= before + days {
                        cell(ui, "", theme.mute, Sense::hover());
                        continue;
                    }
                    let d = Day { year, month, day: n - before + 1 };
                    let (r, response) = cell(ui, &d.day.to_string(), theme.ink, Sense::click());
                    crate::tools::known(ui, &format!("Day {}", d.day), r);
                    if self.day == Some(d) || today == d {
                        ui.painter().rect_stroke(r.shrink(2.0), CornerRadius::same(4), Stroke::new(if self.day == Some(d) { 2.0 } else { 1.0 }, theme.accent), StrokeKind::Inside);
                    }
                    if response.clicked() {
                        picked = Some(d);
                    }
                }
            });
        }
        picked
    }
}

const MONTHS: [&str; 12] = ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"];
const WEEKDAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Day {
    year: i64,
    month: u32,
    day: u32,
}

impl Day {
    /// `2026-12-23`
    fn parse(iso: &str) -> Option<Day> {
        let mut parts = iso.get(..10)?.split('-');
        let mut n = || parts.next()?.parse::<i64>().ok();
        let (year, month, day) = (n()?, n()? as u32, n()? as u32);
        ((1..=12).contains(&month) && (1..=31).contains(&day)).then_some(Day { year, month, day })
    }
    fn iso(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
    /// Days since 1970
    fn number(self) -> i64 {
        let y = if self.month <= 2 { self.year - 1 } else { self.year };
        let (era, m) = (y.div_euclid(400), i64::from((self.month + 9) % 12));
        let year = y.rem_euclid(400);
        era * 146097 + year * 365 + year / 4 - year / 100 + (153 * m + 2) / 5 + i64::from(self.day) - 1 - 719468
    }
    fn from_number(n: i64) -> Day {
        let z = n + 719468;
        let (era, day) = (z.div_euclid(146097), z.rem_euclid(146097));
        let year = (day - day / 1460 + day / 36524 - day / 146096) / 365;
        let rest = day - (365 * year + year / 4 - year / 100);
        let m = (5 * rest + 2) / 153;
        let month = if m < 10 { m + 3 } else { m - 9 } as u32;
        Day { year: year + era * 400 + i64::from(month <= 2), month, day: (rest - (153 * m + 2) / 5 + 1) as u32 }
    }
    pub fn today() -> Day {
        let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        Day::from_number((since + crate::host::offset()).div_euclid(86400))
    }
    /// 0 is Sunday
    fn weekday(self) -> u32 {
        (self.number() + 4).rem_euclid(7) as u32
    }
    fn days_in_month(self) -> u32 {
        let next = if self.month == 12 { Day { year: self.year + 1, month: 1, day: 1 } } else { Day { month: self.month + 1, day: 1, ..self } };
        (next.number() - Day { day: 1, ..self }.number()) as u32
    }

    /// The way people here write it
    pub fn shown(self) -> String {
        self.write("", chinese())
    }
    /// The day the way a form wants it: `yyyy'年'M'月'd'日'`, `d MMMM yyyy`, ...
    fn write(self, pattern: &str, zh: bool) -> String {
        let Day { year, month, day } = self;
        if pattern.is_empty() {
            return if zh { format!("{year}/{month}/{day}") } else if crate::host::region().day_first { format!("{day:02}/{month:02}/{year}") } else { format!("{month}/{day}/{year}") };
        }
        let zh_day = |n: u32| ["日", "一", "二", "三", "四", "五", "六"][n as usize];
        let mut out = String::new();
        let chars: Vec<char> = pattern.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if c == '\'' || c == '"' {
                let end = chars[i + 1..].iter().position(|x| *x == c).map_or(chars.len(), |n| i + 1 + n);
                out.extend(&chars[i + 1..end]);
                i = end + 1;
                continue;
            }
            let n = chars[i..].iter().take_while(|x| **x == c).count();
            let (m, w) = (month as usize - 1, self.weekday());
            let text = match (c, n) {
                ('y', 1..=2) => format!("{:02}", year.rem_euclid(100)),
                ('y', _) => year.to_string(),
                ('M', 1) => month.to_string(),
                ('M', 2) => format!("{month:02}"),
                ('M', _) if zh => format!("{month}月"),
                ('M', 3) => MONTHS[m][..3].to_string(),
                ('M', _) => MONTHS[m].to_string(),
                ('d', 1) => day.to_string(),
                ('d', 2) => format!("{day:02}"),
                ('d', 3) if zh => format!("周{}", zh_day(w)),
                ('d', _) if zh => format!("星期{}", zh_day(w)),
                ('d', 3) => WEEKDAYS[w as usize][..3].to_string(),
                ('d', _) => WEEKDAYS[w as usize].to_string(),
                ('E', _) => year.to_string().chars().map(|c| "〇一二三四五六七八九".chars().nth(c.to_digit(10).unwrap_or(0) as usize).unwrap_or(c)).collect(),
                ('O', _) => number(month, "chineseCounting"),
                ('A', _) => number(day, "chineseCounting"),
                _ => c.to_string().repeat(n),
            };
            out += &text;
            i += n;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days() {
        let d = Day::parse("2026-12-28").unwrap();
        assert_eq!((d.weekday(), d.days_in_month(), Day::from_number(d.number())), (1, 31, d));
        assert_eq!(Day { year: 2028, month: 2, day: 1 }.days_in_month(), 29);
        assert_eq!(Day::from_number(0), Day { year: 1970, month: 1, day: 1 });
        assert_eq!(d.write("yyyy'年'M'月'd'日'", true), "2026年12月28日");
        assert_eq!(d.write("dddd, d MMMM yyyy", false), "Monday, 28 December 2026");
        assert_eq!(d.write("EEEE年O月A日", true), "二〇二六年十二月二十八日");
        assert_eq!(d.write("dd/MM/yy ddd", false), "28/12/26 Mon");
        assert_eq!(d.write("", true), "2026/12/28");
    }

    #[test]
    fn a_page_can_be_changed() {
        let was = json!({"w": 11906, "h": 16838, "top": 1440, "bottom": 1440, "left": 1800, "right": 1800, "start": 3});
        let mut s = PageSetup::new(was.clone());
        assert_eq!((s.papers[s.paper].0.as_str(), s.landscape, s.result()), ("A4", false, was));
        s.landscape = true;
        s.margins[0].0 = "2".into();
        let now = s.result();
        assert_eq!((now["w"].as_i64(), now["h"].as_i64(), now["left"].as_i64(), now["start"].as_i64()), (Some(16838), Some(11906), Some(1800), Some(3)));
        assert_eq!(now["top"].as_f64().unwrap(), (2.0 * s.unit).round());
        // nothing left to write on
        s.margins[2].0 = "99".into();
        assert_eq!(s.result()["left"], 1800);
    }
}
