//! Runs the program without a window: for tests, and to take pictures of it.

use crate::Shell;
use crate::host::{Clip, Host};
use egui::{Event, Key, Modifiers, PointerButton, Pos2, Vec2};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// What the program asked the computer for, and what it is told
#[derive(Default)]
pub struct Computer {
    pub clip: Clip,
    /// The answers of the next dialogs
    pub open: Vec<PathBuf>,
    pub save: Vec<PathBuf>,
    pub pictures: Vec<PathBuf>,
    pub links: Vec<String>,
    /// What was printed, as PDF files
    pub printed: Vec<Vec<u8>>,
    pub folder: Option<PathBuf>,
}

struct Pretend(Rc<RefCell<Computer>>);

impl Host for Pretend {
    fn pick_open(&mut self) -> Option<PathBuf> {
        self.0.borrow_mut().open.pop()
    }
    fn pick_save(&mut self, _: &str, _: Option<&Path>, _: &[&str]) -> Option<PathBuf> {
        self.0.borrow_mut().save.pop()
    }
    fn pick_pictures(&mut self) -> Vec<PathBuf> {
        std::mem::take(&mut self.0.borrow_mut().pictures)
    }
    fn clip(&mut self) -> Clip {
        let mut clip = self.0.borrow().clip.clone();
        if let Some(p) = &clip.pixels {
            let mut png = std::io::Cursor::new(Vec::new());
            let image = image::RgbaImage::from_raw(p.0, p.1, p.2.clone()).expect("as many bytes as it says");
            image.write_to(&mut png, image::ImageFormat::Png).expect("a picture");
            clip.image = Some(png.into_inner());
        }
        clip
    }
    fn own_clip(&mut self) -> Option<u64> {
        Some(self.0.borrow().clip.token).filter(|t| *t != 0)
    }
    fn set_clip(&mut self, clip: &Clip) {
        self.0.borrow_mut().clip = clip.clone();
    }
    fn open_link(&mut self, link: &str) {
        self.0.borrow_mut().links.push(link.into());
    }
    fn print(&mut self, title: &str, sheets: &[Vec2], paint: crate::host::Paint) -> Result<bool, String> {
        let mut pdf = crate::paper::pdf::Pdf::new(title);
        for (i, size) in sheets.iter().enumerate() {
            pdf.begin(*size);
            paint(i, &mut pdf);
            pdf.end_page();
        }
        self.0.borrow_mut().printed.push(pdf.finish());
        Ok(true)
    }
    fn folder(&self) -> Option<PathBuf> {
        self.0.borrow().folder.clone()
    }
}

/// A file that is let go over the window
#[derive(Debug)]
struct Dropped(PathBuf);
impl egui::DroppedFile for Dropped {
    fn path(&self) -> &std::path::Path {
        &self.0
    }
    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

pub struct Driver {
    pub shell: Shell,
    pub computer: Rc<RefCell<Computer>>,
    pub size: (usize, usize),
    pub scale: f32,
    pub dark: bool,
    pub pixels: Vec<u32>,
    /// Files that are let go over the window next
    pub dropped: Vec<PathBuf>,
    /// Pictures at whose end a word that an input method was composing would be lost
    pub broken_off: usize,
    events: Vec<Event>,
    modifiers: Modifiers,
    time: f64,
    pointer: Pos2,
}

impl Driver {
    pub fn new(width: usize, height: usize) -> Driver {
        let computer = Rc::new(RefCell::new(Computer::default()));
        let shell = Shell::new(Box::new(Pretend(computer.clone())));
        Driver {
            shell,
            computer,
            size: (width, height),
            scale: 1.0,
            dark: false,
            pixels: Vec::new(),
            dropped: Vec::new(),
            broken_off: 0,
            events: Vec::new(),
            modifiers: Modifiers::NONE,
            time: 0.0,
            pointer: Pos2::ZERO,
        }
    }

    /// Paints once, with what happened since the last time.
    pub fn frame(&mut self) -> &mut Self {
        let (w, h) = self.size;
        self.time += 0.05;
        self.pixels.resize(w * h, 0);
        let mut input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(w as f32, h as f32) / self.scale)),
            time: Some(self.time),
            events: std::mem::take(&mut self.events),
            focused: true,
            system_theme: Some(if self.dark { egui::Theme::Dark } else { egui::Theme::Light }),
            max_texture_side: Some(8192),
            dropped_files: self.dropped.drain(..).map(|p| std::sync::Arc::new(Dropped(p)) as egui::DroppedFileHandle).collect(),
            ..Default::default()
        };
        input.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(self.scale);
        let out = self.shell.frame(input, &mut self.pixels, w, h);
        for command in out.output.commands {
            if let egui::OutputCommand::CopyText(text) = command {
                self.computer.borrow_mut().clip = Clip { text, ..Default::default() };
            }
        }
        self.broken_off += usize::from(out.output.ime.is_none_or(|i| i.should_interrupt_composition));
        self.shell.app.work();
        self
    }
    /// Paints until nothing is left to do.
    pub fn settle(&mut self) -> &mut Self {
        for _ in 0..4 {
            self.frame();
        }
        self
    }
    pub fn event(&mut self, event: Event) -> &mut Self {
        self.events.push(event);
        self
    }
    /// Moves the pointer in steps, as a hand does.
    pub fn move_to(&mut self, to: impl Into<Pos2>) -> &mut Self {
        self.pointer = to.into();
        self.event(Event::PointerMoved(self.pointer)).frame()
    }
    pub fn button(&mut self, pressed: bool) -> &mut Self {
        let (pos, modifiers) = (self.pointer, self.modifiers);
        self.event(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers }).frame()
    }
    pub fn click(&mut self, x: f32, y: f32) -> &mut Self {
        self.time += 1.0;
        self.move_to([x, y]).button(true).button(false).settle()
    }
    /// Clicks on a button or a line of a menu with this name.
    pub fn press(&mut self, name: &str) -> &mut Self {
        let place = crate::tools::place_of(&self.shell.ctx, name).unwrap_or_else(|| panic!("nothing is called {name}"));
        self.click(place.center().x, place.center().y)
    }
    /// Where a button or something else with a name is
    pub fn place_named(&mut self, name: &str) -> egui::Rect {
        crate::tools::place_of(&self.shell.ctx, name).unwrap_or_else(|| panic!("nothing is called {name}"))
    }
    /// Where a text of the document is in the window
    pub fn place(&mut self, text: &str) -> egui::Rect {
        let app = &mut self.shell.app;
        app.doc.as_mut().and_then(|d| d.place_of(text, &mut app.text)).unwrap_or_else(|| panic!("{text} is not there"))
    }
    /// Clicks in the middle of a text.
    pub fn click_on(&mut self, text: &str) -> &mut Self {
        let c = self.place(text).center();
        self.click(c.x, c.y)
    }
    pub fn double_click(&mut self, x: f32, y: f32) -> &mut Self {
        self.time += 1.0;
        self.move_to([x, y]).button(true).button(false).button(true).button(false).settle()
    }
    pub fn right_click(&mut self, x: f32, y: f32) -> &mut Self {
        self.time += 1.0;
        self.move_to([x, y]);
        let (pos, modifiers) = (self.pointer, self.modifiers);
        for pressed in [true, false] {
            self.event(Event::PointerButton { pos, button: PointerButton::Secondary, pressed, modifiers }).frame();
        }
        self.settle()
    }
    pub fn drag(&mut self, from: [f32; 2], to: [f32; 2]) -> &mut Self {
        self.time += 1.0;
        self.move_to(from).button(true);
        for i in 1..=5 {
            let part = i as f32 / 5.0;
            self.move_to([from[0] + (to[0] - from[0]) * part, from[1] + (to[1] - from[1]) * part]);
        }
        self.button(false).settle()
    }
    pub fn wheel(&mut self, x: f32, y: f32) -> &mut Self {
        let modifiers = self.modifiers;
        self.event(Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: Vec2::new(x, y), modifiers, phase: egui::TouchPhase::Move, source: egui::MouseWheelSource::Unknown }).settle()
    }
    pub fn hold(&mut self, modifiers: Modifiers) -> &mut Self {
        self.modifiers = modifiers;
        self.event(Event::ModifiersChanged(modifiers)).frame()
    }
    /// Types text as a keyboard does, letter by letter.
    pub fn text(&mut self, text: &str) -> &mut Self {
        for c in text.chars() {
            self.event(Event::Text(c.to_string())).frame();
        }
        self
    }
    /// Presses keys such as "Enter", "Ctrl+B" or "Shift+ArrowLeft".
    pub fn key(&mut self, name: &str) -> &mut Self {
        let mut parts: Vec<&str> = name.split('+').collect();
        let last = parts.pop().unwrap_or_default();
        let mut modifiers = Modifiers::NONE;
        for part in parts {
            modifiers |= match part {
                "Ctrl" => Modifiers::CTRL | Modifiers::COMMAND,
                "Shift" => Modifiers::SHIFT,
                "Alt" => Modifiers::ALT,
                _ => panic!("{name}?"),
            };
        }
        // (what egui-winit makes of these)
        let event = match (modifiers.command_only(), last) {
            (true, "C") => Some(Event::Copy),
            (true, "X") => Some(Event::Cut),
            (true, "V") => Some(Event::Paste(self.computer.borrow().clip.text.clone())),
            _ => None,
        };
        if let Some(event) = event {
            return self.event(event).settle();
        }
        let key = Key::from_name(last).unwrap_or_else(|| panic!("{name}?"));
        let was = self.modifiers;
        self.hold(modifiers);
        for pressed in [true, false] {
            self.event(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }).frame();
        }
        self.hold(was)
    }

    /// Writes what is seen as a PNG file.
    pub fn shot(&mut self, path: &str) -> &mut Self {
        self.settle();
        let (w, h) = self.size;
        let rgb: Vec<u8> = self.pixels.iter().flat_map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]).collect();
        image::RgbImage::from_raw(w as u32, h as u32, rgb).expect("the size").save(path).expect("written");
        self
    }
}
