//! The program around the documents: the home screen, the bar with the file's name,
//! opening, saving, questions and messages.

use crate::canvas::Canvas;
use crate::host::{self, Host, Kind, Settings, base_name, ending, kind_of};
use crate::i18n::{self, fill, t};
use crate::icons::{self, Icons};
use crate::recovery::{Meta, Recovery};
use crate::text::{Look, TextEngine};
use crate::theme::{self, Theme};
use crate::tools::{button, tool};
use egui::{Align, Color32, CornerRadius, FontId, Key, Layout, Modifiers, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// What a view of a document can use
pub struct Cx<'a, 'c> {
    pub canvas: &'a mut Canvas<'c>,
    pub text: &'a mut TextEngine,
    pub icons: &'a mut Icons,
    pub theme: Theme,
    pub notes: &'a mut Notes,
    /// The document gets what is typed: no dialog or field has it
    pub keys: bool,
}

/// The file of a document, ready to be written
pub struct Built {
    pub bytes: Vec<u8>,
    /// Why something is missing in it, if so
    pub missing: Option<String>,
}

/// An open file with its own bars and view
pub trait Document {
    fn kind(&self) -> Kind;
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx);
    fn dirty(&self) -> bool;
    /// Goes up with every change
    fn version(&self) -> u64;
    fn mark_saved(&mut self);
    /// It was opened from a copy, and is not saved yet
    fn mark_unsaved(&mut self);
    /// Takes over what is being typed right now
    fn commit(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn build(&mut self, ending: &str) -> anyhow::Result<Built>;
    /// Opens the bar to find (and replace)
    fn find(&mut self, _replace: bool) {}
    /// Gets ready to be printed; `name` is that of the file. Gives a message if there is
    /// nothing to print.
    fn prepare_print(&mut self, _name: &str, _engine: &mut TextEngine) -> Result<(), &'static str> {
        Ok(())
    }
    /// What can be chosen before it is printed
    fn print_options(&mut self, _ui: &mut Ui, _icons: &mut Icons) {}
    /// The sizes of the sheets of paper it is printed on, in points
    fn sheets(&mut self, _engine: &mut TextEngine) -> Vec<Vec2> {
        Vec::new()
    }
    /// Draws what is on one of them; units are points.
    fn paint_sheet(&mut self, _number: usize, _canvas: &mut Canvas, _engine: &mut TextEngine) {}
    /// All sheets are painted.
    fn end_sheets(&mut self) {}
    /// What has to wait until the picture is shown, such as dialogs of the system
    fn work(&mut self, _tools: &mut Tools) -> bool {
        false
    }
    /// It fills the whole screen (a presentation is running)
    fn full_screen(&self) -> bool {
        false
    }
    /// Has an input method begun a word that goes on in a field which is there only now?
    /// (Asked once after each picture.)
    fn goes_on_composing(&mut self) -> bool {
        false
    }
    /// Takes in pictures from files; tells whether it can do that.
    fn add_pictures(&mut self, _files: &[PathBuf], _notes: &mut Notes) -> bool {
        false
    }
    /// Where a text is in the window, for tests
    fn place_of(&mut self, _text: &str, _engine: &mut TextEngine) -> Option<Rect> {
        None
    }
}

/// What a document can use outside of the picture
pub struct Tools<'a> {
    pub host: &'a mut dyn Host,
    pub text: &'a mut TextEngine,
    pub notes: &'a mut Notes,
    pub name: &'a str,
    pub folder: Option<&'a Path>,
}

/// Short messages at the bottom of the window
#[derive(Default)]
pub struct Notes {
    shown: Option<(String, bool, Instant)>,
}

impl Notes {
    pub fn say(&mut self, text: impl Into<String>) {
        self.shown = Some((text.into(), false, Instant::now() + Duration::from_millis(2800)));
    }
    pub fn warn(&mut self, text: impl Into<String>) {
        self.shown = Some((text.into(), true, Instant::now() + Duration::from_millis(6500)));
    }
    pub fn last(&self) -> Option<&str> {
        self.shown.as_ref().map(|n| n.0.as_str())
    }
}

/// Something that closes the open document
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    New(Kind),
    Open(PathBuf),
    Restore(String),
    Home,
    Quit,
}

enum Dialog {
    AskSave(Action),
    /// Something would be missing in the file
    Loss { to: PathBuf, as_new: bool },
    NoWrite { why: String },
    About,
    Copies,
    Print,
}

enum Todo {
    PickOpen,
    Print,
    SavePdf,
    Save { as_new: bool, anyway: Option<PathBuf> },
}

pub struct App {
    pub host: Box<dyn Host>,
    pub text: TextEngine,
    pub icons: Icons,
    pub settings: Settings,
    pub doc: Option<Box<dyn Document>>,
    pub name: String,
    pub path: Option<PathBuf>,
    pub notes: Notes,
    pub quit: bool,
    dialog: Option<Dialog>,
    todo: Option<Todo>,
    /// A window over the document was closed, and is still on the screen
    closing: bool,
    /// To go on with once the document is saved
    after: Option<Action>,
    recovery: Recovery,
    copies: Vec<Meta>,
    /// When the last copy was made, and of which version
    copied: (Instant, u64),
    /// How long to wait for the next one
    pause: Duration,
    home_height: f32,
    marks: Vec<(Kind, u32, Color32, egui::TextureHandle)>,
    /// The licences of others, while they are shown
    licences: Option<String>,
    fresh: bool,
}

const COPY_EVERY: Duration = Duration::from_secs(30);

impl App {
    pub fn new(host: Box<dyn Host>) -> App {
        let settings = Settings::read(host.folder().as_deref());
        i18n::set_chinese(match settings.language.as_str() {
            "zh" => true,
            "en" => false,
            _ => host::region().chinese,
        });
        App {
            host,
            text: TextEngine::default(),
            icons: Icons::default(),
            settings,
            doc: None,
            name: String::new(),
            path: None,
            notes: Notes::default(),
            quit: false,
            dialog: None,
            todo: None,
            closing: false,
            after: None,
            recovery: Recovery::default(),
            copies: Vec::new(),
            copied: (Instant::now(), 0),
            pause: COPY_EVERY,
            home_height: 480.0,
            marks: Vec::new(),
            licences: None,
            fresh: true,
        }
    }

    fn recovery_folder(&self) -> Option<PathBuf> {
        self.host.folder().map(|f| f.join("recovery"))
    }

    pub fn start(&mut self, file: Option<PathBuf>) {
        if let Some(folder) = self.recovery_folder() {
            self.copies = self.recovery.list(&folder);
        }
        if let Some(file) = file {
            self.act(Action::Open(file));
            if !self.copies.is_empty() {
                self.dialog = Some(Dialog::Copies);
            }
        }
    }
    /// The window is about to close.
    pub fn close(&mut self) {
        self.request(Action::Quit);
    }
    pub fn end(&mut self) {
        if let Some(folder) = self.recovery_folder() {
            self.recovery.close(&folder);
        }
    }
    /// The program has to end because of a mistake in it. Keeps what is unsaved, and tells
    /// what the next one has to open.
    pub fn rescue(&mut self) -> Option<String> {
        let doc = self.doc.as_ref()?;
        if doc.dirty() {
            self.keep_copy();
            return self.recovery.leave_behind();
        }
        self.path.as_ref().map(|p| p.to_string_lossy().into_owned())
    }
    /// Goes on where the program before had to end, see `rescue`.
    pub fn go_on(&mut self, with: Option<String>) {
        match with {
            Some(id) if self.copies.iter().any(|c| c.id == id) => self.act(Action::Restore(id)),
            Some(path) => self.act(Action::Open(path.into())),
            None => {}
        }
        self.notes.warn(t().went_wrong);
    }
    pub fn title(&self) -> String {
        match &self.doc {
            Some(d) => format!("{}{} - offsed", if d.dirty() { "● " } else { "" }, self.name),
            None => "offsed".into(),
        }
    }
    pub fn full_screen(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| d.full_screen())
    }

    /// Does it, after asking about changes that are not saved
    pub fn request(&mut self, action: Action) {
        if self.dialog.is_some() && action == Action::Quit {
            return;
        }
        if self.doc.as_ref().is_some_and(|d| d.dirty()) {
            self.dialog = Some(Dialog::AskSave(action));
        } else {
            self.act(action);
        }
    }

    fn act(&mut self, action: Action) {
        match action {
            Action::Quit => {
                self.forget_copy();
                self.quit = true;
            }
            Action::Home => {
                self.forget_copy();
                self.doc = None;
                self.path = None;
            }
            Action::New(kind) => match new_document(kind) {
                Ok(doc) => {
                    self.name = format!("{}.{}", t().untitled, kind.ending());
                    self.path = None;
                    self.opened(doc);
                }
                Err(e) => self.notes.warn(fill(t().open_failed, &[&format!("{e:#}")])),
            },
            Action::Open(path) => match std::fs::read(&path) {
                Ok(bytes) => {
                    let name = base_name(&path);
                    if self.open_bytes(name, Some(path.clone()), bytes) {
                        self.settings.remember(&path);
                        self.settings.write(self.host.folder().as_deref());
                    }
                }
                Err(e) => {
                    self.settings.recent.retain(|p| p != &path);
                    self.settings.write(self.host.folder().as_deref());
                    self.notes.warn(fill(t().open_failed, &[&e]));
                }
            },
            Action::Restore(id) => {
                let Some(folder) = self.recovery_folder() else { return };
                match self.recovery.read(&folder, &id) {
                    Ok((meta, bytes)) => {
                        if self.open_bytes(meta.name, meta.path.map(PathBuf::from), bytes) {
                            if let Some(d) = &mut self.doc {
                                d.mark_unsaved();
                            }
                            self.keep_copy();
                            let _ = self.recovery.drop_copy(&folder, &id);
                            self.copies.retain(|c| c.id != id);
                        }
                    }
                    Err(e) => self.notes.warn(fill(t().open_failed, &[&e])),
                }
            }
        }
    }

    fn opened(&mut self, doc: Box<dyn Document>) {
        self.forget_copy();
        self.doc = Some(doc);
        self.copied = (Instant::now(), 0);
        self.pause = COPY_EVERY;
        self.fresh = true;
    }

    pub fn open_bytes(&mut self, name: String, path: Option<PathBuf>, bytes: Vec<u8>) -> bool {
        if let Some(problem) = cannot_open(&name, &bytes) {
            self.notes.warn(problem);
            return false;
        }
        match open_document(&name, bytes) {
            Ok(doc) => {
                self.name = name;
                self.path = path;
                self.opened(doc);
                true
            }
            Err(e) => {
                self.notes.warn(fill(t().open_failed, &[&format!("{e:#}")]));
                false
            }
        }
    }

    // ------------------------------------------------------------ saving

    pub fn save(&mut self, as_new: bool) {
        self.todo = Some(Todo::Save { as_new, anyway: None });
    }

    /// The kinds of file to offer: the one it is, then the usual one
    fn endings(&self, kind: Kind) -> Vec<&'static str> {
        const ALL: [&str; 16] = ["docx", "docm", "dotx", "dotm", "xlsx", "xlsm", "xltx", "xltm", "csv", "tsv", "pptx", "pptm", "ppsx", "ppsm", "potx", "potm"];
        let own = ending(&self.name);
        let mut list: Vec<&'static str> = ALL.into_iter().filter(|e| *e == own && kind_of(e) == Some(kind)).collect();
        for e in [Some(kind.ending()), (kind == Kind::Sheet).then_some("csv")].into_iter().flatten() {
            if !list.contains(&e) {
                list.push(e);
            }
        }
        list
    }

    fn save_now(&mut self, as_new: bool, anyway: Option<PathBuf>) {
        let after = self.after.take();
        let Some(doc) = &mut self.doc else { return };
        if let Err(problem) = doc.commit() {
            self.notes.warn(fill(t().bad_cell, &[&problem]));
            return;
        }
        let kind = doc.kind();
        let forced = anyway.is_some();
        let target = match anyway.or_else(|| self.path.clone().filter(|_| !as_new)) {
            Some(p) => p,
            None => {
                let endings = self.endings(kind);
                let folder = self.path.as_ref().and_then(|p| p.parent()).map(Path::to_path_buf);
                let Some(mut p) = self.host.pick_save(&self.name, folder.as_deref(), &endings) else { return };
                if kind_of(&ending(&base_name(&p))) != Some(kind) {
                    p.as_mut_os_string().push(format!(".{}", endings[0]));
                }
                p
            }
        };
        let Some(doc) = &mut self.doc else { return };
        let end = ending(&base_name(&target));
        let built = match doc.build(&end) {
            Ok(b) => b,
            Err(e) => {
                self.notes.warn(fill(t().save_failed, &[&format!("{e:#}")]));
                return;
            }
        };
        if built.missing.is_some() && !forced {
            self.after = after;
            self.dialog = Some(Dialog::Loss { to: target, as_new });
            return;
        }
        if let Err(e) = host::write_file(&target, &built.bytes) {
            self.after = after;
            self.dialog = Some(Dialog::NoWrite { why: e.to_string() });
            return;
        }
        doc.mark_saved();
        let was = ending(&self.name);
        self.name = base_name(&target);
        self.settings.remember(&target);
        self.settings.write(self.host.folder().as_deref());
        self.path = Some(target);
        self.forget_copy();
        self.notes.say(match end.as_str() {
            "csv" | "tsv" => t().saved_csv,
            e if was.ends_with('m') && !e.ends_with('m') => t().saved_no_macros,
            _ => t().saved,
        });
        if let Some(action) = after {
            self.act(action);
        }
    }

    // ------------------------------------------------------------ printing

    fn ask_print(&mut self) {
        let Some(doc) = &mut self.doc else { return };
        if let Err(problem) = doc.commit() {
            self.notes.warn(fill(t().bad_cell, &[&problem]));
            return;
        }
        match doc.prepare_print(&self.name, &mut self.text) {
            Ok(()) => self.dialog = Some(Dialog::Print),
            Err(message) => self.notes.say(message),
        }
    }
    fn print_now(&mut self) {
        let App { doc, host, text, notes, name, .. } = self;
        let Some(doc) = doc else { return };
        let sizes = doc.sheets(text);
        let sent = host.print(name, &sizes, &mut |n, paper| doc.paint_sheet(n, &mut Canvas::on_paper(paper), text));
        doc.end_sheets();
        match sent {
            Ok(true) => notes.say(t().sent_to_printer),
            Ok(false) => {}
            Err(e) => notes.warn(fill(t().print_failed, &[&e])),
        }
    }
    fn save_pdf(&mut self) {
        let stem = self.name.rsplit_once('.').map_or(self.name.as_str(), |(n, _)| n).to_string();
        let folder = self.path.as_ref().and_then(|p| p.parent()).map(Path::to_path_buf);
        let Some(mut path) = self.host.pick_save(&format!("{stem}.pdf"), folder.as_deref(), &["pdf"]) else { return };
        if ending(&base_name(&path)) != "pdf" {
            path.as_mut_os_string().push(".pdf");
        }
        let App { doc, text, notes, .. } = self;
        let Some(doc) = doc else { return };
        let file = crate::paper::to_pdf(&mut **doc, text, &stem);
        match host::write_file(&path, &file) {
            Ok(()) => notes.say(t().pdf_saved),
            Err(e) => notes.warn(fill(t().save_failed, &[&e])),
        }
    }

    // ------------------------------------------------------------ copies of unsaved work

    fn forget_copy(&mut self) {
        if let Some(folder) = self.recovery_folder() {
            self.recovery.clear(&folder);
        }
    }
    pub fn keep_copy(&mut self) {
        let (Some(folder), Some(doc)) = (self.recovery_folder(), &mut self.doc) else { return };
        self.copied = (Instant::now(), doc.version());
        let own = ending(&self.name);
        let end = if kind_of(&own) == Some(doc.kind()) && own != "csv" && own != "tsv" { own } else { doc.kind().ending().to_string() };
        let built = doc.build(&end);
        // (what takes long is done less often)
        self.pause = COPY_EVERY.max(self.copied.0.elapsed() * 20);
        if let Ok(built) = built {
            let path = self.path.as_ref().map(|p| p.to_string_lossy().into_owned());
            let _ = self.recovery.keep(&folder, Meta { id: String::new(), name: self.name.clone(), path, time: 0 }, &built.bytes);
        }
    }

    // ------------------------------------------------------------ after the picture

    /// Does what stops the window for a while. Tells whether something has changed.
    pub fn work(&mut self) -> bool {
        if self.todo.is_some() && std::mem::take(&mut self.closing) {
            // paints once more first, without it
            return true;
        }
        match self.todo.take() {
            Some(Todo::PickOpen) => {
                if let Some(path) = self.host.pick_open() {
                    self.request(Action::Open(path));
                }
                return true;
            }
            Some(Todo::Save { as_new, anyway }) => {
                self.save_now(as_new, anyway);
                return true;
            }
            Some(Todo::Print) => {
                self.print_now();
                return true;
            }
            Some(Todo::SavePdf) => {
                self.save_pdf();
                return true;
            }
            None => {}
        }
        if let Some(doc) = &mut self.doc {
            if doc.dirty() && doc.version() != self.copied.1 && self.copied.0.elapsed() > self.pause {
                self.keep_copy();
            }
        }
        let Some(doc) = &mut self.doc else { return false };
        let folder = self.path.as_ref().and_then(|p| p.parent());
        doc.work(&mut Tools { host: &mut *self.host, text: &mut self.text, notes: &mut self.notes, name: &self.name, folder })
    }

    // ------------------------------------------------------------ the picture

    pub fn show(&mut self, ui: &mut Ui, canvas: &mut Canvas) {
        let theme = Theme::of(ui.ctx());
        let asked = self.dialog.is_some();
        self.shortcuts(ui);
        let dropped: Vec<PathBuf> = ui.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
        if let Some(first) = dropped.first().filter(|_| self.dialog.is_none()) {
            // a document is opened, a picture goes into the one that is open
            let document = kind_of(&ending(&base_name(first))).is_some();
            if document || !self.doc.as_mut().is_some_and(|d| d.add_pictures(&dropped, &mut self.notes)) {
                self.request(Action::Open(first.clone()));
            }
        }
        let full = self.full_screen();
        if self.doc.is_some() {
            if !full {
                self.top_bar(ui, theme);
            }
            let free = self.dialog.is_none();
            if std::mem::take(&mut self.fresh) {
                ui.memory_mut(|m| m.stop_text_input());
            }
            let App { doc, text, icons, notes, .. } = self;
            if let Some(doc) = doc {
                doc.show(ui, &mut Cx { canvas, text, icons, theme, notes, keys: free });
                if doc.dirty() {
                    ui.ctx().request_repaint_after(self.pause);
                }
            }
        } else {
            self.home(ui, canvas, theme);
        }
        self.dialogs(ui, theme);
        self.closing = asked && self.dialog.is_none();
        self.message(ui, theme);
    }

    fn shortcuts(&mut self, ui: &mut Ui) {
        let pressed = |modifiers: Modifiers, key: Key| crate::tools::take_key(ui, modifiers, key);
        let shift = Modifiers::COMMAND | Modifiers::SHIFT;
        if self.dialog.is_some() || self.full_screen() {
            return;
        }
        if pressed(shift, Key::S) && self.doc.is_some() {
            self.save(true);
        } else if pressed(Modifiers::COMMAND, Key::S) && self.doc.is_some() {
            self.save(false);
        }
        if pressed(Modifiers::COMMAND, Key::O) {
            self.todo = Some(Todo::PickOpen);
        }
        if pressed(Modifiers::COMMAND, Key::P) {
            self.ask_print();
        }
        if pressed(Modifiers::COMMAND, Key::N) {
            self.request(Action::New(self.doc.as_ref().map_or(Kind::Word, |d| d.kind())));
        }
        if let Some(doc) = &mut self.doc {
            if pressed(Modifiers::COMMAND, Key::F) {
                doc.find(false);
            }
            if pressed(Modifiers::COMMAND, Key::H) {
                doc.find(true);
            }
        }
    }

    fn top_bar(&mut self, ui: &mut Ui, theme: Theme) {
        let frame = egui::Frame::new().fill(theme.paper).inner_margin(egui::Margin::symmetric(8, 3));
        egui::Panel::top("file").frame(frame).show(ui, |ui| {
            let (whole, _) = ui.allocate_exact_size(vec2(ui.available_width(), 29.0), Sense::hover());
            let Some(doc) = &mut self.doc else { return };
            let kind = doc.kind();
            let mut left = ui.new_child(egui::UiBuilder::new().max_rect(whole).layout(Layout::left_to_right(Align::Center)));
            left.spacing_mut().item_spacing.x = 2.0;
            let home = tool("home", t().home).show(&mut left, &mut self.icons).clicked();
            let mut right = ui.new_child(egui::UiBuilder::new().max_rect(whole).layout(Layout::right_to_left(Align::Center)));
            right.spacing_mut().item_spacing.x = 2.0;
            let icons = &mut self.icons;
            let print = tool("print", t().print).keys("Ctrl+P").show(&mut right, icons).clicked();
            let find = tool("find", t().find).keys("Ctrl+F").show(&mut right, icons).clicked();
            let save_as = tool("saveAs", t().save_as).keys("Ctrl+Shift+S").show(&mut right, icons).clicked();
            let save = tool("save", t().save).keys("Ctrl+S").show(&mut right, icons).clicked();
            let open = tool("open", t().open).keys("Ctrl+O").show(&mut right, icons).clicked();
            let new = tool("new", t().new).keys("Ctrl+N").show(&mut right, icons).clicked();
            // the name, in the middle of what is left
            let room = Rect::from_min_max(pos2(left.min_rect().max.x + 12.0, whole.min.y), pos2(right.min_rect().min.x - 12.0, whole.max.y));
            let mut job = egui::text::LayoutJob::single_section(self.name.clone(), egui::TextFormat::simple(FontId::new(14.0, theme::bold()), theme.ink));
            job.wrap = egui::text::TextWrapping::truncate_at_width(room.width().max(20.0));
            let name = ui.painter().layout_job(job);
            let size = name.size();
            let at = pos2((whole.center().x - size.x / 2.0).clamp(room.min.x, (room.max.x - size.x).max(room.min.x)), whole.center().y - size.y / 2.0);
            if doc.dirty() {
                ui.painter().circle_filled(pos2(at.x - 11.0, whole.center().y), 3.5, theme.red);
            }
            ui.painter().galley(at, name, theme.ink);
            if let Some(path) = &self.path {
                ui.interact(Rect::from_min_size(at, size), ui.scope_id().with("name"), Sense::hover()).on_hover_text(path.to_string_lossy());
            }
            if find {
                doc.find(false);
            }
            if print {
                self.ask_print();
            }
            if save || save_as {
                self.save(save_as);
            }
            if open {
                self.todo = Some(Todo::PickOpen);
            }
            if new {
                self.request(Action::New(kind));
            }
            if home {
                self.request(Action::Home);
            }
        });
    }

    fn home(&mut self, ui: &mut Ui, canvas: &mut Canvas, theme: Theme) {
        let area = ui.max_rect();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let width = 580.0f32.min(area.width() - 40.0);
            let top = ((area.height() - self.home_height) / 2.0).max(32.0);
            ui.add_space(top);
            ui.horizontal(|ui| {
                ui.add_space(((area.width() - width) / 2.0).max(20.0));
                let inner = ui.vertical(|ui| {
                    ui.set_width(width);
                    self.home_parts(ui, canvas, theme, width);
                });
                let height = inner.response.rect.height() + 8.0;
                if (height - self.home_height).abs() > 0.5 {
                    // (now that it is known, once more: it would jump otherwise)
                    ui.ctx().request_discard("the height of the home screen");
                }
                self.home_height = height;
            });
            ui.add_space(24.0);
        });
    }

    fn home_parts(&mut self, ui: &mut Ui, canvas: &mut Canvas, theme: Theme, width: f32) {
        ui.spacing_mut().item_spacing = vec2(12.0, 0.0);
        // the name of the program, with a proofreader's mark where the two halves meet
        let size = (width / 5.2).clamp(60.0, 104.0);
        let (place, _) = ui.allocate_exact_size(vec2(width, size * 0.98), Sense::hover());
        let look = Look { bold: true, spacing: -size * 0.03, ..Look::new("Bahnschrift, 'Barlow Semi Condensed', 'Segoe UI', 'Noto Sans', 'DejaVu Sans', sans-serif", size, theme.ink.into()) };
        let word = self.text.line("offsed", &look);
        let line = word.layout.get(0).map(|l| *l.metrics());
        let base = place.min.y + size * 0.76;
        let above = line.map_or(size * 0.9, |m| m.baseline);
        word.draw(canvas, pos2(place.min.x - size * 0.03, base - above));
        let gap = word.caret(3, parley::Affinity::Upstream).min.x + place.min.x - size * 0.045;
        let mut caret = vello_cpu::kurbo::BezPath::new();
        let at = |x: f32, y: f32| vello_cpu::kurbo::Point::new(f64::from(x), f64::from(y));
        caret.move_to(at(gap - size * 0.075, base + size * 0.15));
        caret.line_to(at(gap, base + size * 0.065));
        caret.line_to(at(gap + size * 0.075, base + size * 0.15));
        canvas.stroke_path(&caret, vello_cpu::kurbo::Stroke::new(f64::from(size) * 0.032), theme.red.into());

        ui.add_space(16.0);
        ui.add(egui::Label::new(egui::RichText::new(t().app_tag).size(16.0).color(theme.mute)).wrap());
        ui.add_space(26.0);
        let mut action = None;
        let wide = (width - 24.0) / 3.0;
        ui.horizontal(|ui| {
            for (kind, label) in [(Kind::Word, t().new_doc), (Kind::Sheet, t().new_sheet), (Kind::Deck, t().new_deck)] {
                if self.card(ui, theme, vec2(wide, 124.0), Some(kind), label) {
                    action = Some(Action::New(kind));
                }
            }
        });
        ui.add_space(12.0);
        if self.card(ui, theme, vec2(width, 76.0), None, t().open_file) {
            self.todo = Some(Todo::PickOpen);
        }
        ui.add_space(12.0);
        // where files can be dropped
        let dragging = ui.input(|i| !i.raw.hovered_files.is_empty());
        let (drop, _) = ui.allocate_exact_size(vec2(width, 48.0), Sense::hover());
        let line = if dragging { theme.accent } else { theme.rule };
        if dragging {
            ui.painter().rect_filled(drop, CornerRadius::same(8), theme.on);
        }
        let corners = [drop.left_top(), drop.right_top(), drop.right_bottom(), drop.left_bottom(), drop.left_top()];
        for side in corners.windows(2) {
            ui.painter().extend(egui::Shape::dashed_line(side, Stroke::new(1.5, line), 5.0, 4.0));
        }
        ui.painter().text(drop.center(), egui::Align2::CENTER_CENTER, t().drop_hint, FontId::proportional(13.0), if dragging { theme.accent } else { theme.mute });

        if !self.copies.is_empty() {
            ui.add_space(24.0);
            ui.label(egui::RichText::new(t().not_saved_before).family(theme::bold()).color(theme.mute));
            ui.add_space(4.0);
            action = self.copy_list(ui, theme).or(action);
        }
        if !self.settings.recent.is_empty() {
            ui.add_space(24.0);
            ui.label(egui::RichText::new(t().recent).family(theme::bold()).color(theme.mute));
            ui.add_space(6.0);
            for path in &self.settings.recent {
                let (row, response) = ui.allocate_exact_size(vec2(width, 48.0), Sense::click());
                if response.hovered() || response.has_focus() {
                    ui.painter().rect_filled(row, CornerRadius::same(6), theme.paper);
                }
                let cut = |text: String, font: FontId, color| {
                    let mut job = egui::text::LayoutJob::single_section(text, egui::TextFormat::simple(font, color));
                    job.wrap = egui::text::TextWrapping::truncate_at_width(width - 20.0);
                    ui.painter().layout_job(job)
                };
                let name = cut(base_name(path), FontId::new(13.0, theme::bold()), theme.ink);
                let folder = cut(path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(), FontId::proportional(12.0), theme.mute);
                ui.painter().galley(row.min + vec2(10.0, 7.0), name, theme.ink);
                ui.painter().galley(row.min + vec2(10.0, 26.0), folder, theme.mute);
                crate::tools::known(ui, &base_name(path), row);
                if response.on_hover_text(path.to_string_lossy()).clicked() {
                    action = Some(Action::Open(path.clone()));
                }
            }
        }
        ui.add_space(22.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 20.0;
            let language = ui.link(t().language);
            crate::tools::known(ui, t().language, language.rect);
            if language.clicked() {
                i18n::set_chinese(!i18n::chinese());
                self.settings.language = if i18n::chinese() { "zh" } else { "en" }.into();
                self.settings.write(self.host.folder().as_deref());
            }
            if ui.link(t().about).clicked() {
                self.dialog = Some(Dialog::About);
            }
        });
        if let Some(action) = action {
            self.request(action);
        }
    }

    /// A large button of the home screen
    fn card(&mut self, ui: &mut Ui, theme: Theme, size: Vec2, kind: Option<Kind>, label: &str) -> bool {
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let active = response.hovered() || response.has_focus();
        ui.painter().rect(rect, CornerRadius::same(8), theme.paper, Stroke::new(1.0, if active { theme.accent } else { theme.rule }), StrokeKind::Inside);
        let font = FontId::new(15.0, theme::bold());
        let scale = ui.ctx().pixels_per_point();
        match kind {
            Some(kind) => {
                let pixels = (48.0 * scale).round() as u32;
                let known = self.marks.iter().position(|m| (m.0, m.1, m.2) == (kind, pixels, theme.ink));
                let i = known.unwrap_or_else(|| {
                    let image = icons::mark(kind, pixels, theme.ink, theme.red);
                    self.marks.push((kind, pixels, theme.ink, ui.ctx().load_texture("mark", image, egui::TextureOptions::LINEAR)));
                    self.marks.len() - 1
                });
                let place = Rect::from_center_size(pos2(rect.center().x, rect.min.y + 42.0), Vec2::splat(48.0));
                let place = Rect::from_min_size(pos2((place.min.x * scale).round() / scale, (place.min.y * scale).round() / scale), Vec2::splat(pixels as f32 / scale));
                ui.painter().image(self.marks[i].3.id(), place, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                let mut job = egui::text::LayoutJob::simple(label.to_string(), font, theme.ink, size.x - 20.0);
                job.halign = Align::Center;
                let words = ui.painter().layout_job(job);
                ui.painter().galley(pos2(rect.center().x, rect.min.y + 92.0 - words.size().y / 2.0), words, theme.ink);
            }
            None => {
                crate::tools::draw_icon(ui, &mut self.icons, "open", Rect::from_center_size(pos2(rect.min.x + 42.0, rect.center().y), Vec2::splat(36.0)), theme.ink);
                ui.painter().text(pos2(rect.min.x + 80.0, rect.center().y), egui::Align2::LEFT_CENTER, label, font, theme.ink);
            }
        }
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
        crate::tools::known(ui, label, rect);
        response.clicked()
    }

    /// Copies of work that was not saved the last time
    fn copy_list(&mut self, ui: &mut Ui, theme: Theme) -> Option<Action> {
        let mut action = None;
        let mut gone = None;
        for copy in &self.copies {
            ui.horizontal(|ui| {
                ui.add_space(10.0);
                ui.label(egui::RichText::new(&copy.name).family(theme::bold()));
                ui.label(egui::RichText::new(ago(copy.time)).color(theme.mute).size(12.0));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if button(ui, t().drop_copy, false).clicked() {
                        gone = Some(copy.id.clone());
                    }
                    if button(ui, t().restore, true).clicked() {
                        action = Some(Action::Restore(copy.id.clone()));
                    }
                });
            });
            ui.add_space(4.0);
        }
        if let (Some(id), Some(folder)) = (gone, self.recovery_folder()) {
            let _ = self.recovery.drop_copy(&folder, &id);
            self.copies.retain(|c| c.id != id);
        }
        action
    }

    // ------------------------------------------------------------ dialogs and messages

    fn dialogs(&mut self, ui: &mut Ui, theme: Theme) {
        let Some(dialog) = self.dialog.take() else { return };
        let ctx = ui.ctx().clone();
        let mut next = None; // what stays open
        match dialog {
            Dialog::AskSave(action) => {
                let answer = ask(&ctx, theme, &fill(t().ask_save, &[&self.name]), None, &[t().save, t().discard, t().cancel]);
                match answer {
                    None => next = Some(Dialog::AskSave(action)),
                    Some(0) => {
                        self.after = Some(action);
                        self.save(false);
                    }
                    Some(1) => {
                        self.forget_copy();
                        self.act(action);
                    }
                    _ => {}
                }
            }
            Dialog::Loss { to, as_new } => {
                let words = if as_new { vec![t().save_anyway, t().cancel] } else { vec![t().save_as_new, t().save_anyway, t().cancel] };
                match ask(&ctx, theme, t().loss_title, Some(t().loss_text), &words).map(|i| if as_new { i + 1 } else { i }) {
                    None => next = Some(Dialog::Loss { to, as_new }),
                    Some(0) => self.save(true),
                    Some(1) => self.todo = Some(Todo::Save { as_new, anyway: Some(to) }),
                    _ => self.after = None,
                }
            }
            Dialog::NoWrite { why } => {
                let text = fill(t().no_write_text, &[&self.name, &why]);
                match ask(&ctx, theme, t().no_write_title, Some(&text), &[t().save_as, t().cancel]) {
                    None => next = Some(Dialog::NoWrite { why }),
                    Some(0) => self.save(true),
                    _ => self.after = None,
                }
            }
            Dialog::Print => {
                let App { doc, icons, name, todo, .. } = self;
                let Some(doc) = doc else { return };
                let mut done = None;
                let closed = window(&ctx, "print", 400.0, |ui| {
                    heading(ui, &fill(t().print_file, &[name]));
                    doc.print_options(ui, icons);
                    ui.add_space(14.0);
                    done = crate::tools::buttons(ui, &[t().print_now, t().export_pdf, t().cancel], ui.memory(|m| m.focused().is_none()));
                });
                match done {
                    Some(0) => *todo = Some(Todo::Print),
                    Some(1) => *todo = Some(Todo::SavePdf),
                    Some(_) => {}
                    None if closed => {}
                    None => next = Some(Dialog::Print),
                }
            }
            Dialog::About => {
                let mut open = true;
                let closed = window(&ctx, "about", 540.0, |ui| {
                    heading(ui, t().about);
                    ui.label(fill(t().version, &[&crate::VERSION]));
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        ui.label(t().about_text);
                        if ui.link("github.com/HH-347/offsed").clicked() {
                            self.host.open_link(env!("CARGO_PKG_REPOSITORY"));
                        }
                    });
                    ui.add_space(12.0);
                    ui.label(egui::RichText::new(t().privacy).family(theme::bold()));
                    ui.add_space(2.0);
                    ui.add(egui::Label::new(t().privacy_text).wrap());
                    ui.add_space(8.0);
                    if ui.link(t().made_with).clicked() {
                        self.licences = if self.licences.is_none() { Some(crate::tools::packed!("notices.txt")) } else { None };
                    }
                    if let Some(text) = &self.licences {
                        egui::ScrollArea::vertical().max_height(220.0).auto_shrink([false, true]).show(ui, |ui| {
                            ui.add(egui::Label::new(egui::RichText::new(text).monospace()).wrap());
                        });
                    }
                    ui.add_space(14.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if button(ui, t().close, true).clicked() {
                            open = false;
                        }
                    });
                });
                if open && !closed {
                    next = Some(Dialog::About);
                }
            }
            Dialog::Copies => {
                let mut open = true;
                let mut action = None;
                let closed = window(&ctx, "copies", 520.0, |ui| {
                    heading(ui, t().not_saved_before);
                    action = self.copy_list(ui, theme);
                    ui.add_space(12.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if button(ui, t().later, false).clicked() {
                            open = false;
                        }
                    });
                });
                if let Some(action) = action {
                    self.request(action);
                } else if open && !closed && !self.copies.is_empty() {
                    next = Some(Dialog::Copies);
                }
            }
        }
        if self.dialog.is_none() {
            self.dialog = next;
        }
    }

    fn message(&mut self, ui: &mut Ui, theme: Theme) {
        let Some((text, bad, until)) = &self.notes.shown else { return };
        let Some(left) = until.checked_duration_since(Instant::now()) else {
            self.notes.shown = None;
            return;
        };
        ui.ctx().request_repaint_after(left);
        let (fill, ink) = if *bad { (if theme.dark { Color32::from_rgb(0xc4, 0x2f, 0x27) } else { theme.red }, Color32::WHITE) } else { (theme.ink, theme.paper) };
        egui::Area::new(egui::Id::unique("message"))
            .order(egui::Order::Tooltip)
            .interactable(false)
            .anchor(egui::Align2::CENTER_BOTTOM, vec2(0.0, -44.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::new().fill(fill).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::symmetric(16, 9)).show(ui, |ui| {
                    ui.set_max_width(540.0);
                    ui.label(egui::RichText::new(text).color(ink));
                });
            });
    }
}

/// A window over everything else. Tells whether it was closed with Esc or a click next to it.
pub fn window(ctx: &egui::Context, id: &str, width: f32, content: impl FnOnce(&mut Ui)) -> bool {
    let theme = Theme::of(ctx);
    let frame = egui::Frame::new().fill(theme.paper).corner_radius(CornerRadius::same(10)).inner_margin(20).shadow(ctx.global_style().visuals.window_shadow);
    let shown = egui::Modal::new(egui::Id::unique(id)).frame(frame).backdrop_color(Color32::from_black_alpha(90)).show(ctx, |ui| {
        ui.set_width(width.min(ctx.content_rect().width() - 60.0));
        content(ui);
    });
    shown.should_close()
}

pub fn heading(ui: &mut Ui, text: &str) {
    ui.add(egui::Label::new(egui::RichText::new(text).heading()).wrap());
    ui.add_space(12.0);
}

/// Asks something. Gives the number of the button; the last one is for not doing it.
pub fn ask(ctx: &egui::Context, theme: Theme, title: &str, text: Option<&str>, buttons: &[&str]) -> Option<usize> {
    let mut answer = None;
    let closed = window(ctx, "ask", 400.0, |ui| {
        heading(ui, title);
        if let Some(text) = text {
            ui.add(egui::Label::new(egui::RichText::new(text).color(theme.ink)).wrap());
            ui.add_space(12.0);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            for (i, label) in buttons.iter().enumerate().rev() {
                let b = button(ui, label, i == 0);
                if i == 0 && ui.memory(|m| m.focused().is_none()) {
                    b.request_focus();
                }
                if b.clicked() {
                    answer = Some(i);
                }
            }
        });
    });
    if closed && answer.is_none() {
        answer = Some(buttons.len() - 1);
    }
    answer
}

/// How long ago a copy was made
fn ago(time: u64) -> String {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let minutes = now.saturating_sub(time) / 60_000;
    let zh = i18n::chinese();
    match minutes {
        0..=1 => if zh { "刚才".into() } else { "just now".into() },
        2..=119 => if zh { format!("{minutes} 分钟前") } else { format!("{minutes} minutes ago") },
        120..=2879 => if zh { format!("{} 小时前", minutes / 60) } else { format!("{} hours ago", minutes / 60) },
        _ => if zh { format!("{} 天前", minutes / 1440) } else { format!("{} days ago", minutes / 1440) },
    }
}

/// Why a file cannot be opened, in words
fn cannot_open(name: &str, bytes: &[u8]) -> Option<String> {
    let end = ending(name);
    if bytes.starts_with(&[0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1]) {
        // an old binary file, or a new one with a password: that is wrapped in the old format
        let mark: Vec<u8> = "EncryptedPackage".bytes().flat_map(|b| [b, 0]).collect();
        if bytes.windows(mark.len()).any(|w| w == mark) {
            return Some(t().locked.into());
        }
        let new = match end.get(..3) {
            Some("xls") | Some("xlt") => "xlsx",
            Some("ppt") | Some("pps") | Some("pot") => "pptx",
            _ => "docx",
        };
        return Some(fill(t().old_format, &[&new]));
    }
    kind_of(&end).is_none().then(|| fill(t().cannot_open, &[&name]))
}

/// An address as people type it, completed: `example.com`, `me@example.com`, `#Sheet2!A1`
pub fn full_link(typed: &str) -> Option<String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return None;
    }
    let scheme = typed.split_once(':').is_some_and(|(s, rest)| s.len() > 1 && s.starts_with(|c: char| c.is_ascii_alphabetic()) && s.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c)) && !rest.starts_with(|c: char| c.is_ascii_digit()));
    Some(if scheme || typed.starts_with('#') {
        typed.into()
    } else if typed.contains('@') && !typed.contains('/') {
        format!("mailto:{typed}")
    } else {
        format!("https://{typed}")
    })
}

fn new_document(kind: Kind) -> anyhow::Result<Box<dyn Document>> {
    match kind {
        Kind::Sheet => Ok(Box::new(crate::sheet::Workbook::blank()?)),
        Kind::Deck => Ok(Box::new(crate::deck::Deck::blank()?)),
        Kind::Word => Ok(Box::new(crate::word::Word::blank()?)),
    }
}

fn open_document(name: &str, bytes: Vec<u8>) -> anyhow::Result<Box<dyn Document>> {
    match kind_of(&ending(name)) {
        Some(Kind::Sheet) => Ok(Box::new(crate::sheet::Workbook::open(bytes, name)?)),
        Some(Kind::Deck) => Ok(Box::new(crate::deck::Deck::open(bytes)?)),
        _ => Ok(Box::new(crate::word::Word::open(bytes)?)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn completes_links() {
        let full = |s: &str| full_link(s).unwrap_or_default();
        assert_eq!([full("example.com"), full(" me@example.com "), full("http://a.b"), full("#Sheet2!A1"), full("")], ["https://example.com", "mailto:me@example.com", "http://a.b", "#Sheet2!A1", ""]);
        assert_eq!(full("localhost:8080"), "https://localhost:8080");
    }
}
