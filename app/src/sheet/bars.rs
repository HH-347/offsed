//! The bars around the cells, their menus and dialogs.

use super::{Dialog, FilterMenu, Stats, Todo, Workbook, edit, grid, rules};
use crate::app::{Cx, ask, heading, window};
use crate::canvas::Ink;
use crate::i18n::{chinese, fill, t};
use crate::theme;
use crate::tools::{Pick, buttons, link_fields, color_tool, combo, draw_icon, gap, item, menu, menu_item, menu_line, tool};
use egui::{Align, FontId, Key, Layout, Popup, PopupCloseBehavior, Rect, Sense, Ui, Vec2, pos2, vec2};
use grid::{LAST_COLUMN, LAST_ROW, View};
use ironcalc_base::types::{BorderItem, BorderStyle, Color, HorizontalAlignment, Link, VerticalAlignment};
use ironcalc_base::{BorderArea, BorderType, ContentKind};

pub const FONTS_ZH: [&str; 6] = ["宋体", "黑体", "微软雅黑", "楷体", "仿宋", "等线"];
pub const FONTS_LATIN: [&str; 10] = ["Calibri", "Cambria", "Times New Roman", "Arial", "Georgia", "Verdana", "Tahoma", "Segoe UI", "Consolas", "Courier New"];
/// Windows' Chinese fonts are stored under either name; people know this one.
const ZH_NAMES: [(&str, &str); 7] = [("SimSun", "宋体"), ("SimHei", "黑体"), ("Microsoft YaHei", "微软雅黑"), ("KaiTi", "楷体"), ("FangSong", "仿宋"), ("DengXian", "等线"), ("NSimSun", "新宋体")];

pub fn shown_font(name: &str) -> &str {
    if chinese() { ZH_NAMES.iter().find(|(n, _)| *n == name).map_or(name, |(_, zh)| zh) } else { name }
}

/// The fonts to choose from: those of the document, the usual ones, then all others
pub fn font_list(own: &[String], text: &mut crate::text::TextEngine) -> Vec<String> {
    let mut list: Vec<String> = Vec::new();
    let add = |list: &mut Vec<String>, names: &mut dyn Iterator<Item = String>| {
        let before = list.len();
        for n in names {
            if !n.is_empty() && !list.contains(&n) {
                list.push(n);
            }
        }
        if list.len() > before {
            list.push(String::new());
        }
    };
    add(&mut list, &mut own.iter().map(|f| shown_font(f).to_string()));
    let (first, second): (&[&str], &[&str]) = if chinese() { (&FONTS_ZH, &FONTS_LATIN) } else { (&FONTS_LATIN, &FONTS_ZH) };
    add(&mut list, &mut first.iter().map(|s| s.to_string()));
    add(&mut list, &mut second.iter().map(|s| s.to_string()));
    let all = text.names();
    add(&mut list, &mut all.iter().cloned());
    while list.last().is_some_and(String::is_empty) {
        list.pop();
    }
    list
}

/// One decimal more or less
pub fn decimals(format: &str, more: bool) -> String {
    if format.eq_ignore_ascii_case("general") {
        return if more { "0.0".into() } else { "0".into() };
    }
    let mut out = Vec::new();
    for section in format.split(';') {
        let chars: Vec<char> = section.chars().collect();
        // where the digits are, outside of quotes and brackets
        let (mut quoted, mut bracket) = (false, false);
        let (mut point, mut last) = (None, None);
        for (i, c) in chars.iter().enumerate() {
            match c {
                '"' => quoted = !quoted,
                '[' if !quoted => bracket = true,
                ']' if !quoted => bracket = false,
                _ if quoted || bracket || (i > 0 && chars[i - 1] == '\\') => {}
                // (the digits of an exponent are not decimals)
                'E' | 'e' if last.is_some() => break,
                '.' if point.is_none() && last.is_some() => point = Some(i),
                '0' | '#' | '?' => last = Some(i),
                _ => {}
            }
        }
        let mut chars = chars;
        match (more, point, last) {
            (true, Some(p), Some(l)) => chars.insert(l.max(p) + 1, '0'),
            (true, None, Some(l)) => {
                chars.insert(l + 1, '0');
                chars.insert(l + 1, '.');
            }
            (false, Some(p), Some(l)) if l > p => {
                chars.remove(l);
                if l == p + 1 {
                    chars.remove(p);
                }
            }
            _ => {}
        }
        out.push(chars.into_iter().collect::<String>());
    }
    out.join(";")
}

impl Workbook {
    fn formats(&self) -> Vec<(&'static str, String)> {
        let f = self.m.get_fmt_settings();
        let money = if chinese() { "\"¥\"#,##0.00".to_string() } else { f.currency_format.clone() };
        vec![
            (t().f_general, "general".into()),
            (t().f_number, "#,##0.00".into()),
            (t().f_money, money),
            (t().f_date, f.short_date),
            (t().f_long_date, if chinese() { "yyyy\"年\"m\"月\"d\"日\"".into() } else { f.long_date }),
            (t().f_time, "h:mm:ss".into()),
            (t().f_percent, "0.00%".into()),
            (t().f_science, "0.00E+00".into()),
            (t().f_text, "@".into()),
        ]
    }

    pub fn toolbar(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let v = self.m.get_selected_view();
        let style = self.m.get_cell_style(v.sheet, v.row, v.column).unwrap_or_default();
        let frame = egui::Frame::new().fill(cx.theme.chrome).inner_margin(egui::Margin::symmetric(6, 3));
        egui::Panel::top("sheet tools").frame(frame).show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
                let icons = &mut *cx.icons;
                if tool("undo", t().undo).keys("Ctrl+Z").enabled(self.m.can_undo()).show(ui, icons).clicked() {
                    self.undo();
                }
                if tool("redo", t().redo).keys("Ctrl+Y").enabled(self.m.can_redo()).show(ui, icons).clicked() {
                    self.redo();
                }
                let r = tool("painter", t().painter).on(self.painter.is_some()).show(ui, icons);
                if r.clicked() || r.double_clicked() {
                    self.take_styles(r.double_clicked());
                }
                gap(ui);
                let fonts = font_list(&[style.font.name.clone()], cx.text);
                let name = shown_font(&style.font.name).to_string();
                match combo(ui, icons, "font", t().font, 112.0, &name, &fonts) {
                    Some(Pick::Listed(i)) => self.restyle("font.name", &fonts[i]),
                    Some(Pick::Typed(s)) if !s.trim().is_empty() => self.restyle("font.name", s.trim()),
                    _ => {}
                }
                ui.add_space(4.0);
                let sizes: Vec<String> = [8, 9, 10, 11, 12, 14, 16, 18, 20, 22, 24, 26, 28, 36, 48, 72].iter().map(|s| s.to_string()).collect();
                let size = match combo(ui, icons, "size", t().size, 50.0, &style.font.sz.to_string(), &sizes) {
                    Some(Pick::Listed(i)) => Some(sizes[i].clone()),
                    Some(Pick::Typed(s)) => s.trim().parse::<f32>().ok().map(|n| (n.round() as i32).clamp(1, 409).to_string()),
                    None => None,
                };
                if let Some(size) = size {
                    self.restyle("font.size", &size);
                }
                gap(ui);
                for (icon, tip, keys, path, on) in [
                    ("bold", t().bold, "Ctrl+B", "font.b", style.font.b),
                    ("italic", t().italic, "Ctrl+I", "font.i", style.font.i),
                    ("underline", t().underline, "Ctrl+U", "font.u", style.font.u),
                    ("strike", t().strike, "Ctrl+5", "font.strike", style.font.strike),
                ] {
                    if tool(icon, tip).keys(keys).on(on).show(ui, icons).clicked() {
                        self.restyle(path, if on { "false" } else { "true" });
                    }
                }
                let hex = |c: Option<Ink>| c.map(|c| format!("#{}", c.hex())).unwrap_or_default();
                if let Some(color) = color_tool(ui, icons, "color", t().color, &mut self.text_color, t().auto) {
                    self.restyle("font.color", &hex(color));
                }
                if let Some(color) = color_tool(ui, icons, "fill", t().fill_color, &mut self.fill_color, t().none) {
                    self.restyle("fill.color", &hex(color));
                }
                let r = tool("borders", t().borders).show(ui, icons);
                if let Some(Some(which)) = menu(&r, |ui| borders_menu(ui, icons)) {
                    self.act(|b| b.m.set_area_with_border(&b.area(), &which));
                }
                gap(ui);
                let a = style.alignment.clone().unwrap_or_default();
                for (icon, tip, value, on) in [
                    ("alignLeft", t().left, "left", a.horizontal == HorizontalAlignment::Left),
                    ("alignCenter", t().center, "center", a.horizontal == HorizontalAlignment::Center),
                    ("alignRight", t().right, "right", a.horizontal == HorizontalAlignment::Right),
                ] {
                    if tool(icon, tip).on(on).show(ui, icons).clicked() {
                        self.restyle("alignment.horizontal", if on { "general" } else { value });
                    }
                }
                for (icon, tip, value, on) in [
                    ("top", t().top, "top", a.vertical == VerticalAlignment::Top),
                    ("middle", t().middle, "center", a.vertical == VerticalAlignment::Center),
                    ("bottom", t().bottom, "bottom", a.vertical == VerticalAlignment::Bottom && style.alignment.is_some()),
                ] {
                    if tool(icon, tip).on(on).show(ui, icons).clicked() {
                        self.restyle("alignment.vertical", value);
                    }
                }
                if tool("wrap", t().wrap).on(a.wrap_text).show(ui, icons).clicked() {
                    self.wrap(!a.wrap_text, cx.text);
                }
                let area = self.area();
                let joined = self.merged().iter().any(|x| x.row < area.row + area.height && area.row < x.row + x.height && x.column < area.column + area.width && area.column < x.column + x.width);
                let whole = area.width >= LAST_COLUMN || area.height >= LAST_ROW;
                let tip = if joined { t().unmerge } else { t().merge };
                if tool("merge", tip).on(joined).enabled(!whole && (joined || (area.width > 1 || area.height > 1))).show(ui, icons).clicked() {
                    self.act(|b| if joined { b.m.unmerge_cells(&b.area()) } else { b.m.merge_cells_center(&b.area()) });
                }
                gap(ui);
                self.format_tools(ui, icons, &style.num_fmt);
                gap(ui);
                let r = tool("sort", t().sort_up).show(ui, icons);
                match menu(&r, |ui| {
                    let up = item(ui, Some((icons, "sortUp")), t().sort_up, "", false, true).clicked();
                    let down = item(ui, Some((icons, "sortDown")), t().sort_down, "", false, true).clicked();
                    if up { Some(false) } else { down.then_some(true) }
                }) {
                    Some(Some(descending)) => self.sort(descending),
                    _ => {}
                }
                let filtered = self.m.get_filters(v.sheet).is_ok_and(|f| f.iter().any(|f| f.shown));
                if tool("filter", if filtered { t().filter_off } else { t().filter }).keys("Ctrl+Shift+L").on(filtered).show(ui, icons).clicked() {
                    self.toggle_filter();
                }
                self.freeze_tool(ui, icons);
                gap(ui);
                let r = tool("sum", t().sum).keys("Alt+=").show(ui, icons);
                if r.clicked() {
                    self.sum();
                }
                if tool("link", t().link).keys("Ctrl+K").show(ui, icons).clicked() {
                    self.open_link_dialog();
                }
                if tool("clear", t().clear_formats).show(ui, icons).clicked() {
                    self.act(|b| b.m.range_clear_formatting(&b.area()));
                }
            });
        });
    }

    /// Wraps text; rows without a height of their own become high enough.
    fn wrap(&mut self, on: bool, text: &mut crate::text::TextEngine) {
        let before = self.m.count_changes();
        self.act(|b| b.m.update_range_style(&b.area(), "alignment.wrap_text", if on { "true" } else { "false" }));
        self.fit_rows(text);
        self.m.join_changes(before);
    }

    /// Makes the selected rows high enough for what is in them. (Rows without a height of
    /// their own are that high anyway.)
    pub fn fit_rows(&mut self, text: &mut crate::text::TextEngine) {
        let area = self.area();
        let sizes = &self.sizes();
        let Ok((rows, columns)) = self.m.get_used_area(area.sheet) else { return };
        let merged = self.merged();
        let mut heights = Vec::new();
        for row in area.row..(area.row + area.height).min(rows + 1).min(area.row + 2000) {
            if self.m.get_row_height(area.sheet, row).is_ok_and(|h| h == ironcalc_base::DEFAULT_ROW_HEIGHT) {
                continue;
            }
            let mut highest = sizes.default_height;
            for column in 1..=columns.min(200) {
                let Ok(value) = self.m.get_formatted_cell_value(area.sheet, row, column) else { continue };
                if value.is_empty() || merged.iter().any(|x| (x.row..x.row + x.height).contains(&row) && (x.column..x.column + x.width).contains(&column)) {
                    continue;
                }
                let Ok(style) = self.m.get_cell_style(area.sheet, row, column) else { continue };
                let wrap = style.alignment.as_ref().is_some_and(|a| a.wrap_text);
                let width = grid::column_width(&self.m, sizes, area.sheet, column) - 5.0;
                let lines = crate::text::Lines { width: wrap.then_some(width.max(4.0)), ..Default::default() };
                let laid = self.texts.get(text, &value, &grid::cell_look(&self.m, &style, 1.0), lines);
                highest = highest.max((laid.size().y + 1.0).ceil());
            }
            let now = grid::row_height(&self.m, sizes, area.sheet, row);
            if now > 0.0 && (now - highest).abs() > 1.0 {
                heights.push((row, highest));
            }
        }
        if !heights.is_empty() {
            self.act(|b| heights.iter().try_for_each(|(r, h)| b.m.set_rows_height(area.sheet, *r, *r, sizes.engine_height(*h))));
        }
    }

    fn take_styles(&mut self, keep: bool) {
        if self.painter.is_some() && !keep {
            self.painter = None;
            return;
        }
        let a = self.area();
        let style = |r: i32, c: i32| self.m.get_cell_style(a.sheet, r, c).unwrap_or_default();
        let rows = (a.row..a.row + a.height.min(200)).map(|r| (a.column..a.column + a.width.min(100)).map(|c| style(r, c)).collect()).collect();
        self.painter = Some((rows, keep));
    }

    fn format_tools(&mut self, ui: &mut Ui, icons: &mut crate::icons::Icons, format: &str) {
        let formats = self.formats();
        let known = formats.iter().find(|(_, f)| f.eq_ignore_ascii_case(format)).map(|(n, _)| *n);
        let mut names: Vec<String> = formats.iter().map(|(n, _)| n.to_string()).collect();
        names.push(String::new());
        names.push(t().f_custom.into());
        match combo(ui, icons, "format", t().number_format, 92.0, known.unwrap_or(format), &names) {
            Some(Pick::Listed(i)) if i < formats.len() => self.restyle("num_fmt", &formats[i].1),
            Some(Pick::Listed(_)) => self.dialog = Some(Dialog::Format(format.to_string())),
            Some(Pick::Typed(s)) if !s.trim().is_empty() => self.restyle("num_fmt", s.trim()),
            _ => {}
        }
        ui.add_space(3.0);
        if tool("money", t().money).show(ui, icons).clicked() {
            let money = formats[2].1.clone();
            self.restyle("num_fmt", &money);
        }
        if tool("percent", t().percent).show(ui, icons).clicked() {
            self.restyle("num_fmt", "0%");
        }
        if tool("moreDecimals", t().more_decimals).show(ui, icons).clicked() {
            self.restyle("num_fmt", &decimals(format, true));
        }
        if tool("fewerDecimals", t().fewer_decimals).show(ui, icons).clicked() {
            self.restyle("num_fmt", &decimals(format, false));
        }
    }

    fn freeze_tool(&mut self, ui: &mut Ui, icons: &mut crate::icons::Icons) {
        let v = self.m.get_selected_view();
        let rows = self.m.get_frozen_rows_count(v.sheet).unwrap_or(0);
        let columns = self.m.get_frozen_columns_count(v.sheet).unwrap_or(0);
        let r = tool("freeze", t().freeze).on(rows + columns > 0).show(ui, icons);
        let to = menu(&r, |ui| {
            let mut to = None;
            // what is above and to the left of the cell
            if (v.row, v.column) != (1, 1) && menu_item(ui, t().freeze_here, false).clicked() {
                to = Some((v.row - 1, v.column - 1));
            }
            if menu_item(ui, t().freeze_row, false).clicked() {
                to = Some((1, 0));
            }
            if menu_item(ui, t().freeze_col, false).clicked() {
                to = Some((0, 1));
            }
            if rows + columns > 0 && menu_item(ui, t().unfreeze, false).clicked() {
                to = Some((0, 0));
            }
            to
        });
        if let Some(Some((rows, columns))) = to {
            self.act(|b| {
                b.m.set_frozen_rows_count(v.sheet, rows)?;
                b.m.set_frozen_columns_count(v.sheet, columns)
            });
        }
    }

    pub fn formula_bar(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let theme = cx.theme;
        let v = self.m.get_selected_view();
        let text = match &self.editing {
            Some(e) => e.text.clone(),
            None => self.m.get_cell_content(v.sheet, v.row, v.column).unwrap_or_default(),
        };
        let lines = text.lines().count().clamp(1, 6) as f32;
        let height = 12.0 + lines * 16.0;
        let frame = egui::Frame::new().fill(theme.paper).inner_margin(egui::Margin::symmetric(6, 2));
        egui::Panel::top("formula").frame(frame).show(ui, |ui| {
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
            // the cell, or what is selected; a name typed here is gone to
            let place = Rect::from_min_size(row.min, vec2(96.0, 27.0));
            let id = egui::Id::unique("cell name");
            let [r1, c1, r2, c2] = self.range();
            let single = self.merged().iter().any(|x| [x.row, x.column, x.row + x.height - 1, x.column + x.width - 1] == [r1, c1, r2, c2]);
            let mut name = if ui.memory(|m| m.has_focus(id)) {
                ui.data(|d| d.get_temp::<String>(id)).unwrap_or_default()
            } else if (r1, c1) == (r2, c2) || single {
                edit::name_of([v.row, v.column, v.row, v.column])
            } else {
                edit::name_of([r1, c1, r2, c2])
            };
            let field = egui::TextEdit::singleline(&mut name).id(id).frame(egui::Frame::NONE).align(egui::Align2::CENTER_CENTER);
            let r = ui.put(place, field).on_hover_text(t().name_box);
            if r.gained_focus() {
                crate::tools::select_all(ui, id, &name);
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                self.go_to(&name);
            }
            ui.data_mut(|d| d.insert_temp(id, name));
            ui.painter().vline(place.max.x + 4.0, row.y_range(), egui::Stroke::new(1.0, theme.rule));
            ui.painter().text(pos2(place.max.x + 20.0, row.min.y + 13.0), egui::Align2::CENTER_CENTER, "fx", FontId::proportional(13.0), theme.mute);
            let place = Rect::from_min_max(pos2(place.max.x + 34.0, row.min.y), row.max);
            let font = FontId::proportional(13.5);
            if self.editing.is_some() {
                self.field(ui, place, font, true);
                return;
            }
            // not being typed in: a click starts it
            let mut shown = text.clone();
            let field = egui::TextEdit::multiline(&mut shown).id(edit::bar_field()).frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(6, 6))).font(font).desired_width(place.width()).desired_rows(1);
            let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(place).id_salt("bar"));
            inside.set_clip_rect(place.intersect(ui.clip_rect()));
            let r = inside.add(field);
            if r.gained_focus() || r.has_focus() {
                self.start_editing(None, true);
            }
        });
        ui.painter().hline(ui.max_rect().x_range(), ui.available_rect_before_wrap().min.y, egui::Stroke::new(1.0, theme.rule));
    }

    /// Goes to a cell, a range or a name.
    pub fn go_to(&mut self, name: &str) {
        let name = name.trim();
        let range = |s: &str| {
            let (a, b) = s.split_once(':').unwrap_or((s, s));
            Some((grid::parse_cell(a)?, grid::parse_cell(b)?))
        };
        let mut wanted = (None, range(name));
        if wanted.1.is_none() {
            // `Sheet2!$B$3`, as a name or typed here
            let known = self.m.get_defined_name_list().into_iter().find(|d| d.name.eq_ignore_ascii_case(name)).map(|d| d.formula);
            let target = known.unwrap_or_else(|| name.to_string());
            let target = target.trim_start_matches('=');
            if let Some((sheet, cells)) = target.rsplit_once('!') {
                let sheet = sheet.trim_matches('\'').replace("''", "'");
                wanted = (self.m.get_worksheets_properties().iter().position(|s| s.name.eq_ignore_ascii_case(&sheet)), range(cells));
            }
        }
        if let (sheet, Some(((r1, c1), (r2, c2)))) = wanted {
            if let Some(sheet) = sheet {
                self.show_sheet(sheet as u32);
            }
            let _ = self.m.set_selected_cell(r1.min(r2), c1.min(c2));
            if (r1, c1) != (r2, c2) {
                let _ = self.m.set_selected_range(r1.min(r2), c1.min(c2), r1.max(r2), c1.max(c2));
            }
            self.reveal = true;
        }
    }

    // ------------------------------------------------------------ under the cells

    fn stats(&mut self) -> Stats {
        let key = (self.version, self.sheet(), self.range());
        if let Some((k, s)) = &self.stats {
            if *k == key {
                return s.clone();
            }
        }
        let [r1, c1, r2, c2] = key.2;
        let mut s = Stats { min: f64::INFINITY, max: f64::NEG_INFINITY, ..Stats::default() };
        if (r1, c1) != (r2, c2) {
            let (rows, columns) = self.used(key.1);
            for c in c1..=c2.min(columns) {
                if r1 > rows {
                    break;
                }
                for (i, cell) in self.m.get_column_contents(key.1, c, r1, r2.min(rows)).unwrap_or_default().iter().enumerate() {
                    if cell.kind == ContentKind::Empty || self.m.get_row_height(key.1, r1 + i as i32).is_ok_and(|h| h == 0.0) {
                        continue;
                    }
                    s.count += 1;
                    if matches!(cell.kind, ContentKind::Number | ContentKind::Date) {
                        s.numbers += 1;
                        s.sum += cell.number;
                        s.min = s.min.min(cell.number);
                        s.max = s.max.max(cell.number);
                    }
                }
            }
        }
        self.stats = Some((key, s.clone()));
        s
    }

    pub fn tabs(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let theme = cx.theme;
        let frame = egui::Frame::new().fill(theme.chrome).inner_margin(egui::Margin { left: 6, right: 6, top: 0, bottom: 0 });
        egui::Panel::bottom("tabs").frame(frame).show(ui, |ui| {
            let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), 29.0), Sense::hover());
            let mut right = ui.new_child(egui::UiBuilder::new().max_rect(row).layout(Layout::right_to_left(Align::Center)));
            right.spacing_mut().item_spacing.x = 2.0;
            if let Some(z) = crate::tools::zoom_tools(&mut right, cx.icons, self.zoom) {
                self.zoom = z.clamp(0.4, 3.0);
            }
            right.add_space(8.0);
            let s = self.stats();
            if s.numbers > 1 {
                let show = |v: f64| {
                    let text = format!("{:.6}", v);
                    let text = text.trim_end_matches('0').trim_end_matches('.').to_string();
                    if text.len() > 17 { format!("{v:.5E}") } else { text }
                };
                let average = s.sum / s.numbers as f64;
                let words = format!("{} {}   {} {}   {} {}", t().average, show(average), t().count, s.count, t().sum, show(s.sum));
                let more = format!("{} {}\n{} {}", t().maximum, show(s.max), t().minimum, show(s.min));
                right.label(egui::RichText::new(words).size(12.0).color(theme.mute)).on_hover_text(more);
            } else if s.count > 1 {
                right.label(egui::RichText::new(format!("{} {}", t().count, s.count)).size(12.0).color(theme.mute));
            }
            let room = Rect::from_min_max(row.min, pos2(right.min_rect().min.x - 10.0, row.max.y));
            let mut left = ui.new_child(egui::UiBuilder::new().max_rect(room).layout(Layout::left_to_right(Align::Center)));
            left.set_clip_rect(room);
            left.spacing_mut().item_spacing.x = 0.0;
            self.sheet_tabs(&mut left, cx);
        });
        ui.painter().hline(ui.max_rect().x_range(), ui.available_rect_before_wrap().max.y, egui::Stroke::new(1.0, theme.rule));
    }

    fn sheet_tabs(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let theme = cx.theme;
        let sheets = self.m.get_worksheets_properties();
        if tool("plus", t().add_sheet).small().show(ui, cx.icons).clicked() {
            self.act(|b| b.m.new_sheet());
            self.show_tab = true;
        }
        let r = tool("bullets", t().all_sheets).small().show(ui, cx.icons);
        let active = self.sheet();
        let go = Popup::menu(&r).show(|ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 1.0);
            let mut go = None;
            egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                for (i, s) in sheets.iter().enumerate() {
                    let hidden = s.state != "visible";
                    let name = if hidden { fill(t().show_sheet, &[&s.name]) } else { s.name.clone() };
                    if menu_item(ui, &name, i as u32 == active).clicked() {
                        go = Some((i as u32, hidden));
                    }
                }
            });
            go
        });
        if let Some(Some((sheet, hidden))) = go.map(|r| r.inner) {
            if hidden {
                self.act(|b| b.m.unhide_sheet(sheet));
            }
            self.show_sheet(sheet);
        }
        ui.add_space(6.0);
        egui::ScrollArea::horizontal().id_salt("tabs").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for (i, s) in sheets.iter().enumerate().filter(|(_, s)| s.state == "visible") {
                let i = i as u32;
                if self.renaming.as_ref().is_some_and(|r| r.0 == i) {
                    self.rename_field(ui, i);
                    continue;
                }
                let on = i == self.sheet();
                let font = FontId::new(13.0, if on { theme::bold() } else { egui::FontFamily::Proportional });
                let words = ui.painter().layout_no_wrap(s.name.clone(), font, if on { theme.ink } else { theme.mute });
                let (rect, r) = ui.allocate_exact_size(vec2(words.size().x + 24.0, 29.0), Sense::click());
                if on {
                    ui.painter().rect_filled(rect, 0, theme.paper);
                } else if r.hovered() {
                    ui.painter().rect_filled(rect, 0, theme.hover);
                }
                if let Some(color) = grid::ink(&self.m, &s.color) {
                    ui.painter().rect_filled(Rect::from_min_max(pos2(rect.min.x, rect.max.y - 3.0), rect.max), 0, color.egui());
                } else if on {
                    ui.painter().rect_filled(Rect::from_min_max(rect.min, pos2(rect.max.x, rect.min.y + 2.0)), 0, theme.accent);
                }
                ui.painter().vline(rect.max.x, rect.y_range(), egui::Stroke::new(1.0, theme.rule));
                ui.painter().galley(rect.center() - words.size() / 2.0, words, theme.ink);
                r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, &s.name));
                crate::tools::known(ui, &s.name, rect);
                if on && std::mem::take(&mut self.show_tab) {
                    r.scroll_to_me(None);
                }
                if r.clicked() || r.secondary_clicked() {
                    self.show_sheet(i);
                }
                if r.double_clicked() {
                    self.renaming = Some((i, s.name.clone(), true));
                }
                self.tab_menu(&r, i, &sheets, cx);
            }
        });
    }

    fn rename_field(&mut self, ui: &mut Ui, sheet: u32) {
        let Some((_, name, fresh)) = &mut self.renaming else { return };
        let id = egui::Id::unique("sheet name");
        let r = ui.add_sized([130.0, 24.0], egui::TextEdit::singleline(name).id(id).align(egui::Align2::LEFT_CENTER));
        if std::mem::take(fresh) {
            r.request_focus();
            crate::tools::select_all(ui, id, name);
            // (there is no state to change before the field was shown once)
            let end = egui::text::CCursorRange::two(egui::text::CCursor::new(0), egui::text::CCursor::new(name.chars().count()));
            let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
            state.cursor.set_char_range(Some(end));
            state.store(ui.ctx(), id);
            return;
        }
        if !r.lost_focus() {
            return;
        }
        let name = name.trim().to_string();
        self.renaming = None;
        let was = self.m.get_worksheets_properties().get(sheet as usize).map(|s| s.name.clone()).unwrap_or_default();
        if !ui.input(|i| i.key_pressed(Key::Escape)) && !name.is_empty() && name != was {
            self.act(|b| b.m.rename_sheet(sheet, &name));
        }
    }

    fn tab_menu(&mut self, r: &egui::Response, sheet: u32, sheets: &[ironcalc_base::types::SheetProperties], cx: &mut Cx) {
        let seen = sheets.iter().filter(|s| s.state == "visible").count();
        let id = r.id.with("color");
        Popup::context_menu(r).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 1.0);
            if ui.data(|d| d.get_temp::<bool>(id)).unwrap_or(false) {
                if let Some(color) = crate::tools::palette(ui, Ink::rgb(0x0070c0), t().none) {
                    let color = color.map_or(Color::None, |c| Color::Rgb(format!("#{}", c.hex())));
                    self.act(|b| b.m.set_sheet_color(sheet, &color));
                    ui.data_mut(|d| d.insert_temp(id, false));
                    ui.close();
                }
                return;
            }
            let icons = &mut *cx.icons;
            let mut done = true;
            if item(ui, Some((icons, "")), t().rename, "", false, true).clicked() {
                self.renaming = Some((sheet, sheets[sheet as usize].name.clone(), true));
            } else if item(ui, Some((icons, "duplicate")), t().duplicate, "", false, true).clicked() {
                self.act(|b| b.m.duplicate_sheet(sheet));
            } else if item(ui, Some((icons, "")), t().move_left, "", false, sheet > 0).clicked() {
                self.act(|b| b.m.move_sheet(sheet, sheet - 1));
            } else if item(ui, Some((icons, "")), t().move_right, "", false, (sheet as usize) + 1 < sheets.len()).clicked() {
                self.act(|b| b.m.move_sheet(sheet, sheet + 1));
            } else if item(ui, Some((icons, "fill")), t().tab_color, "", false, true).clicked() {
                ui.data_mut(|d| d.insert_temp(id, true));
                done = false;
            } else if item(ui, Some((icons, "")), t().show_grid, "", self.m.get_show_grid_lines(sheet).unwrap_or(true), true).clicked() {
                let on = self.m.get_show_grid_lines(sheet).unwrap_or(true);
                self.act(|b| b.m.set_show_grid_lines(sheet, !on));
            } else if item(ui, Some((icons, "")), t().hide_sheet, "", false, seen > 1).clicked() {
                self.act(|b| b.m.hide_sheet(sheet));
            } else if item(ui, Some((icons, "trash")), t().delete_sheet, "", false, seen > 1).clicked() {
                self.dialog = Some(Dialog::DeleteSheet(sheet));
            } else {
                done = false;
            }
            if done {
                ui.close();
            }
        });
    }

    // ------------------------------------------------------------ menus over the cells

    pub fn context_menu(&mut self, response: &egui::Response, cx: &mut Cx) {
        let [r1, c1, r2, c2] = self.range();
        let whole_rows = c1 == 1 && c2 == LAST_COLUMN;
        let whole_columns = r1 == 1 && r2 == LAST_ROW;
        let icons = &mut *cx.icons;
        let engine = &mut *cx.text;
        Popup::context_menu(response).show(|ui| {
            ui.spacing_mut().item_spacing = vec2(0.0, 1.0);
            let mut line = |ui: &mut Ui, icon: &'static str, label: &str, keys: &str| item(ui, Some((icons, icon)), label, keys, false, true).clicked();
            if line(ui, "cut", t().cut, "Ctrl+X") {
                self.copy(true);
            }
            if line(ui, "copy", t().copy, "Ctrl+C") {
                self.copy(false);
            }
            if line(ui, "paste", t().paste, "Ctrl+V") {
                self.todo = Some(Todo::Paste { values: false });
            }
            if line(ui, "", t().paste_values, "") {
                self.todo = Some(Todo::Paste { values: true });
            }
            menu_line(ui);
            let (rows, columns) = (r2 - r1 + 1, c2 - c1 + 1);
            if !whole_columns {
                let label = if rows == 1 { t().insert_row.to_string() } else { fill(t().insert_rows, &[&rows]) };
                if line(ui, "rowAbove", &label, if whole_rows { "Ctrl++" } else { "" }) {
                    self.insert(Some(true));
                }
            }
            if !whole_rows {
                let label = if columns == 1 { t().insert_col.to_string() } else { fill(t().insert_cols, &[&columns]) };
                if line(ui, "colLeft", &label, if whole_columns { "Ctrl++" } else { "" }) {
                    self.insert(Some(false));
                }
            }
            if !whole_columns && line(ui, "delRow", t().delete_rows, "") {
                self.delete(Some(true));
            }
            if !whole_rows && line(ui, "delCol", t().delete_cols, "") {
                self.delete(Some(false));
            }
            if whole_rows {
                if line(ui, "", t().hide_rows, "Ctrl+9") {
                    self.act(|b| b.m.set_rows_hidden(b.sheet(), r1, r2, true));
                }
                if line(ui, "", t().show_rows, "") {
                    self.act(|b| b.m.set_rows_hidden(b.sheet(), (r1 - 1).max(1), (r2 + 1).min(LAST_ROW), false));
                }
            }
            if whole_columns {
                if line(ui, "", t().fit_cols, "") {
                    self.fit_columns(c1, c2, engine);
                }
                if line(ui, "", t().hide_cols, "Ctrl+0") {
                    self.act(|b| b.m.set_columns_hidden(b.sheet(), c1, c2, true));
                }
                if line(ui, "", t().show_cols, "") {
                    self.act(|b| b.m.set_columns_hidden(b.sheet(), (c1 - 1).max(1), (c2 + 1).min(LAST_COLUMN), false));
                }
            }
            menu_line(ui);
            if line(ui, "", t().clear_contents, "Delete") {
                self.act(|b| b.m.range_clear_contents(&b.area()));
            }
            if line(ui, "clear", t().clear_everything, "") {
                self.act(|b| b.m.range_clear_all(&b.area()));
            }
            menu_line(ui);
            if line(ui, "sortUp", t().sort_up, "") {
                self.sort(false);
            }
            if line(ui, "sortDown", t().sort_down, "") {
                self.sort(true);
            }
            let (sheet, row, column) = self.m.get_selected_cell();
            let link = self.m.get_cell_link(sheet, row, column).ok().flatten();
            if line(ui, "link", t().link, "Ctrl+K") {
                self.open_link_dialog();
            }
            if let Some(link) = link {
                if line(ui, "", t().open_link, "") {
                    self.follow = Some(link);
                }
            }
        });
    }

    /// The buttons under which the filters of the columns are
    pub fn filter_buttons(&mut self, ui: &mut Ui, cx: &mut Cx, view: &View) {
        let sizes = &self.sizes();
        let filters = self.m.get_filters(view.sheet).unwrap_or_default();
        for f in filters.iter().filter(|f| f.shown) {
            for column in f.column1..=f.column2 {
                if !view.columns.iter().any(|l| l.index == column) || !view.rows.iter().any(|l| l.index == f.row1) {
                    continue;
                }
                let Some((cell, clip)) = view.boxes(&self.m, sizes, [f.row1, column, f.row1, column]).into_iter().last() else { continue };
                let size = (16.0 * view.zoom).clamp(12.0, 22.0);
                let place = Rect::from_min_size(cell.max - Vec2::splat(size + 1.5), Vec2::splat(size));
                if !clip.contains_rect(place) || cell.width() < size + 3.0 {
                    continue;
                }
                let on = f.columns.iter().any(|c| c.column == column);
                let id = egui::Id::unique(("filter", view.sheet, f.table.clone(), column));
                crate::tools::known(ui, &format!("Filter {}", grid::column_name(column)), place);
                let r = ui.interact(place, id, Sense::click());
                let light = theme::LIGHT;
                ui.painter().rect(place, 3, if r.hovered() { light.hover } else { light.chrome }, egui::Stroke::new(1.0, light.rule), egui::StrokeKind::Inside);
                draw_icon(ui, cx.icons, if on { "filter" } else { "chevron" }, Rect::from_center_size(place.center(), Vec2::splat(size * 0.75)), if on { light.accent } else { light.mute });
                if r.clicked() {
                    let own = f.columns.iter().find(|c| c.column == column).map(rules::Rule::read);
                    let other = own.is_some_and(|r| r.other.is_some() || r.conditions.is_some());
                    self.filter = Some(FilterMenu { column, choices: rules::choices(&self.m, view.sheet, f, column), search: String::new(), other, fresh: true });
                }
                let act = Popup::from_toggle_button_response(&r).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                    let menu = self.filter.as_mut().filter(|m| m.column == column)?;
                    let act = filter_menu(ui, cx, menu, on);
                    if act.is_some() {
                        ui.close();
                    }
                    act
                });
                match act.and_then(|r| r.inner) {
                    Some(FilterAct::Sort(descending)) => {
                        let area = ironcalc_base::expressions::types::Area { sheet: view.sheet, row: f.row1 + 1, column: f.column1, width: f.column2 - f.column1 + 1, height: f.row2 - f.row1 };
                        self.act(|b| rules::sort(&mut b.m, &area, column, descending));
                    }
                    Some(FilterAct::Rule(rule)) => self.act(|b| rules::set_rule(&mut b.m, view.sheet, f, column, rule)),
                    _ => {}
                }
            }
        }
    }

    // ------------------------------------------------------------ dialogs

    pub fn dialogs(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let ctx = ui.ctx().clone();
        let Some(dialog) = self.dialog.take() else { return };
        let mut next = None;
        match dialog {
            Dialog::Problem(text) => {
                if ask(&ctx, cx.theme, &text, None, &[t().ok]).is_none() {
                    next = Some(Dialog::Problem(text));
                }
            }
            Dialog::DeleteSheet(sheet) => {
                let name = self.m.get_worksheets_properties().get(sheet as usize).map(|s| s.name.clone()).unwrap_or_default();
                match ask(&ctx, cx.theme, &fill(t().ask_delete_sheet, &[&name]), None, &[t().delete_sheet, t().cancel]) {
                    None => next = Some(Dialog::DeleteSheet(sheet)),
                    Some(0) => self.act(|b| b.m.delete_sheet(sheet)),
                    _ => {}
                }
            }
            Dialog::Format(mut format) => {
                let mut done = None;
                let closed = window(&ctx, "format", 380.0, |ui| {
                    heading(ui, t().number_format);
                    let r = ui.add(egui::TextEdit::singleline(&mut format).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(8, 6)));
                    if ui.memory(|m| m.focused().is_none()) {
                        r.request_focus();
                    }
                    ui.add_space(6.0);
                    let examples = "0.00    #,##0    0.0%    yyyy-mm-dd    h:mm    \"¥\"#,##0.00    0.00;[Red]-0.00";
                    ui.label(egui::RichText::new(examples).size(12.0).color(cx.theme.mute));
                    ui.add_space(14.0);
                    done = buttons(ui, &[t().ok, t().cancel], r.lost_focus());
                });
                match done {
                    Some(0) if !format.trim().is_empty() => self.restyle("num_fmt", format.trim()),
                    None if !closed => next = Some(Dialog::Format(format)),
                    _ => {}
                }
            }
            Dialog::Link { mut url, mut label, had } => {
                let mut done = None;
                let words: &[&str] = if had { &[t().ok, t().remove_link, t().cancel] } else { &[t().insert, t().cancel] };
                let closed = window(&ctx, "link", 400.0, |ui| {
                    heading(ui, t().link);
                    let r = link_fields(ui, &mut url, Some(&mut label));
                    done = buttons(ui, words, r);
                });
                match done {
                    Some(0) => {
                        let (sheet, row, column) = self.m.get_selected_cell();
                        if let Some(target) = crate::app::full_link(&url) {
                            let link = match target.strip_prefix('#') {
                                Some(place) => Link::Internal { location: place.into(), tooltip: None },
                                None => Link::External { target: target.clone(), tooltip: None },
                            };
                            let text = if label.trim().is_empty() { target.trim_start_matches("mailto:").to_string() } else { label.trim().to_string() };
                            let shown = self.m.get_formatted_cell_value(sheet, row, column).unwrap_or_default();
                            self.act(|b| b.m.set_cell_link(sheet, row, column, link, (text != shown).then_some(text.as_str())));
                        }
                    }
                    Some(1) if had => {
                        let (sheet, row, column) = self.m.get_selected_cell();
                        self.act(|b| b.m.delete_cell_link(sheet, row, column));
                    }
                    None if !closed => next = Some(Dialog::Link { url, label, had }),
                    _ => {}
                }
            }
        }
        if self.dialog.is_none() {
            self.dialog = next;
        }
    }
}

fn borders_menu(ui: &mut Ui, icons: &mut crate::icons::Icons) -> Option<BorderArea> {
    let mut which = None;
    for (icon, label, kind) in [
        ("borderAll", t().border_all, BorderType::All),
        ("borderOuter", t().border_outer, BorderType::Outer),
        ("borderInner", t().border_inner, BorderType::Inner),
        ("borderTop", t().border_top, BorderType::Top),
        ("borderBottom", t().border_bottom, BorderType::Bottom),
        ("borderLeft", t().border_left, BorderType::Left),
        ("borderRight", t().border_right, BorderType::Right),
        ("borderNone", t().border_none, BorderType::None),
    ] {
        if item(ui, Some((icons, icon)), label, "", false, true).clicked() {
            which = Some(BorderArea { item: BorderItem { style: BorderStyle::Thin, color: Color::Rgb("#000000".into()) }, r#type: kind });
        }
    }
    which
}

enum FilterAct {
    Sort(bool),
    Rule(Option<rules::Rule>),
    Close,
}

fn filter_menu(ui: &mut Ui, cx: &mut Cx, m: &mut FilterMenu, on: bool) -> Option<FilterAct> {
    let theme = cx.theme;
    ui.set_width(250.0);
    ui.spacing_mut().item_spacing = vec2(4.0, 2.0);
    let icons = &mut *cx.icons;
    if item(ui, Some((icons, "sortUp")), t().sort_up, "", false, true).clicked() {
        return Some(FilterAct::Sort(false));
    }
    if item(ui, Some((icons, "sortDown")), t().sort_down, "", false, true).clicked() {
        return Some(FilterAct::Sort(true));
    }
    if item(ui, Some((icons, "clear")), t().filter_clear, "", false, on).clicked() {
        return Some(FilterAct::Rule(None));
    }
    menu_line(ui);
    let search = ui.add(egui::TextEdit::singleline(&mut m.search).hint_text(t().find_ph).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(8, 5)));
    if std::mem::take(&mut m.fresh) {
        search.request_focus();
    }
    if m.other {
        ui.add(egui::Label::new(egui::RichText::new(if chinese() { "这一列用的是别的条件（比如大于、前十名）。在这里选了，就会换掉它。" } else { "This column has another kind of rule (such as “greater than”). Choosing here replaces it." }).size(12.0).color(theme.mute)).wrap());
    }
    let wanted = m.search.trim().to_lowercase();
    let found: Vec<usize> = (0..m.choices.len()).filter(|i| wanted.is_empty() || m.choices[*i].text.to_lowercase().contains(&wanted)).collect();
    ui.add_space(3.0);
    let mut all = found.iter().all(|i| m.choices[*i].on);
    let r = ui.checkbox(&mut all, t().filter_all);
    crate::tools::known(ui, t().filter_all, r.rect);
    if r.changed() {
        for i in &found {
            m.choices[*i].on = all;
        }
    }
    egui::ScrollArea::vertical().max_height(230.0).auto_shrink([false, true]).show_rows(ui, 20.0, found.len(), |ui, rows| {
        for i in rows {
            let c = &mut m.choices[found[i]];
            ui.horizontal(|ui| {
                ui.set_height(20.0);
                let text = if c.text.is_empty() { t().filter_empty.to_string() } else { c.text.replace('\n', " ") };
                let short: String = text.chars().take(26).collect();
                let short = if short.len() < text.len() { format!("{short}…") } else { short };
                let r = ui.checkbox(&mut c.on, short);
                crate::tools::known(ui, &text, r.rect);
                r.on_hover_text(text);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.add_space(6.0);
                    ui.label(egui::RichText::new(c.count.to_string()).size(11.0).color(theme.mute));
                });
            });
        }
    });
    ui.add_space(6.0);
    let enter = search.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
    let done = buttons(ui, &[t().ok, t().cancel], enter);
    // what the search does not show is not chosen, as in Excel
    let chosen: Vec<&rules::Choice> = found.iter().map(|i| &m.choices[*i]).filter(|c| c.on).collect();
    match done {
        Some(0) if chosen.is_empty() => None,
        Some(0) if chosen.len() == m.choices.len() => Some(FilterAct::Rule(None)),
        Some(0) => Some(FilterAct::Rule(Some(rules::Rule::of(&chosen)))),
        Some(_) => Some(FilterAct::Close),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn more_and_fewer_decimals() {
        let more = |f: &str| decimals(f, true);
        let fewer = |f: &str| decimals(f, false);
        assert_eq!([more("general"), more("0"), more("0.0"), more("#,##0"), more("0%"), more("\"¥\"#,##0.00")], ["0.0", "0.0", "0.00", "#,##0.0", "0.0%", "\"¥\"#,##0.000"]);
        assert_eq!([fewer("0.00"), fewer("0.0"), fewer("0"), fewer("0.0%"), fewer("#,##0.00;[Red]-#,##0.00")], ["0.0", "0", "0", "0%", "#,##0.0;[Red]-#,##0.0"]);
        assert_eq!([more("0.00E+00"), fewer("0.00E+00")], ["0.000E+00", "0.0E+00"]);
    }
}
