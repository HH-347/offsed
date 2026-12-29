//! What the program needs from the computer: files, dialogs, the clipboard, settings.

use crate::i18n::chinese;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::rc::Rc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Word,
    Sheet,
    Deck,
}

impl Kind {
    /// The ending of new files
    pub fn ending(self) -> &'static str {
        match self {
            Kind::Word => "docx",
            Kind::Sheet => "xlsx",
            Kind::Deck => "pptx",
        }
    }
}

/// The files it opens and saves, and what they are called in dialogs
#[rustfmt::skip]
const TYPES: &[(&str, Kind, &str, &str)] = &[
    ("docx", Kind::Word, "Word 文档", "Word document"),
    ("docm", Kind::Word, "启用宏的 Word 文档", "Word document with macros"),
    ("dotx", Kind::Word, "Word 模板", "Word template"),
    ("dotm", Kind::Word, "启用宏的 Word 模板", "Word template with macros"),
    ("xlsx", Kind::Sheet, "Excel 工作簿", "Excel workbook"),
    ("xlsm", Kind::Sheet, "启用宏的 Excel 工作簿", "Excel workbook with macros"),
    ("xltx", Kind::Sheet, "Excel 模板", "Excel template"),
    ("xltm", Kind::Sheet, "启用宏的 Excel 模板", "Excel template with macros"),
    ("csv", Kind::Sheet, "CSV（只存内容）", "CSV (values only)"),
    ("tsv", Kind::Sheet, "制表符分隔的文本", "Text between tabs"),
    ("pptx", Kind::Deck, "PowerPoint 演示文稿", "PowerPoint presentation"),
    ("pptm", Kind::Deck, "启用宏的 PowerPoint 演示文稿", "PowerPoint presentation with macros"),
    ("ppsx", Kind::Deck, "PowerPoint 放映", "PowerPoint show"),
    ("ppsm", Kind::Deck, "启用宏的 PowerPoint 放映", "PowerPoint show with macros"),
    ("potx", Kind::Deck, "PowerPoint 模板", "PowerPoint template"),
    ("potm", Kind::Deck, "启用宏的 PowerPoint 模板", "PowerPoint template with macros"),
];

pub fn kind_of(ending: &str) -> Option<Kind> {
    TYPES.iter().find(|t| t.0 == ending).map(|t| t.1)
}
fn type_name(ending: &str) -> &'static str {
    TYPES.iter().find(|t| t.0 == ending).map_or("", |t| if chinese() { t.2 } else { t.3 })
}

/// The part of a name after its last point, in small letters
pub fn ending(name: &str) -> String {
    Path::new(name).extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default()
}
pub fn base_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// What is on the clipboard
#[derive(Clone, Debug, Default)]
pub struct Clip {
    pub text: String,
    pub html: String,
    /// A picture, as a PNG file
    pub image: Option<Vec<u8>>,
    /// The same to put there, instead of text
    pub pixels: Option<Rc<Pixels>>,
    /// By this what was put there is recognized as long as it is there (0: it is not)
    pub token: u64,
}

/// A picture: its width and height, and red, green, blue and opacity of each point
pub type Pixels = (u32, u32, Vec<u8>);

/// What a clip as HTML has in it to be recognized
pub fn mark(token: u64) -> String {
    format!("offsed-{token}")
}

/// Goes up whenever something is put on the clipboard; 0 where that is not known.
fn clipboard_changes() -> u32 {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn GetClipboardSequenceNumber() -> u32;
        }
        unsafe { GetClipboardSequenceNumber() }
    }
    #[cfg(not(windows))]
    0
}

/// Says that the program cannot go on.
pub fn tell(problem: &str) {
    #[cfg(windows)]
    {
        #[link(name = "user32")]
        unsafe extern "system" {
            fn MessageBoxW(window: isize, text: *const u16, title: *const u16, kind: u32) -> i32;
        }
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        // SAFETY: both texts end with a zero and live as long as the call
        unsafe { MessageBoxW(0, wide(problem).as_ptr(), wide("offsed").as_ptr(), 0x10) };
    }
    #[cfg(not(windows))]
    eprintln!("offsed: {problem}");
}

/// Draws a sheet, by its number
pub type Paint<'a> = &'a mut dyn FnMut(usize, &mut dyn crate::canvas::Paper);

/// Everything that needs a window or belongs to the whole computer; tests have their own.
pub trait Host {
    fn pick_open(&mut self) -> Option<PathBuf>;
    /// Asks where a file goes; `endings` are the kinds to offer, the usual one first
    fn pick_save(&mut self, name: &str, folder: Option<&Path>, endings: &[&str]) -> Option<PathBuf>;
    fn pick_pictures(&mut self) -> Vec<PathBuf>;
    fn clip(&mut self) -> Clip;
    fn set_clip(&mut self, clip: &Clip);
    /// The token of the clip that was put there last, if it is still there
    fn own_clip(&mut self) -> Option<u64>;
    fn open_link(&mut self, link: &str);
    /// Prints sheets of these sizes (in points); `paint` draws each of them. Tells whether
    /// it was sent to a printer.
    fn print(&mut self, title: &str, sheets: &[egui::Vec2], paint: Paint) -> Result<bool, String>;
    /// The folder for settings and copies of unsaved work
    fn folder(&self) -> Option<PathBuf>;
}

pub struct Desktop {
    pub window: Option<Rc<winit::window::Window>>,
    clipboard: Option<arboard::Clipboard>,
    /// What was put there with a token, and how often the clipboard had changed then
    own: Option<(Clip, u32)>,
}

impl Desktop {
    pub fn new() -> Desktop {
        Desktop { window: None, clipboard: arboard::Clipboard::new().ok(), own: None }
    }
    fn dialog(&self) -> rfd::FileDialog {
        let dialog = rfd::FileDialog::new();
        match &self.window {
            Some(w) => dialog.set_parent(&**w),
            None => dialog,
        }
    }
}

impl Default for Desktop {
    fn default() -> Self {
        Self::new()
    }
}

impl Host for Desktop {
    fn pick_open(&mut self) -> Option<PathBuf> {
        let (all, any) = if chinese() { ("Word、Excel、PowerPoint 文件", "所有文件") } else { ("Word, Excel and PowerPoint files", "All files") };
        let endings: Vec<&str> = TYPES.iter().map(|t| t.0).collect();
        self.dialog().add_filter(all, &endings).add_filter(any, &["*"]).pick_file()
    }
    fn pick_save(&mut self, name: &str, folder: Option<&Path>, endings: &[&str]) -> Option<PathBuf> {
        let mut dialog = self.dialog().set_file_name(name);
        if let Some(folder) = folder {
            dialog = dialog.set_directory(folder);
        }
        for ending in endings {
            let name = if *ending == "pdf" { "PDF" } else { type_name(ending) };
            dialog = dialog.add_filter(name, &[*ending]);
        }
        dialog.save_file()
    }
    fn pick_pictures(&mut self) -> Vec<PathBuf> {
        let name = if chinese() { "图片" } else { "Pictures" };
        self.dialog().add_filter(name, &["png", "jpg", "jpeg", "gif", "bmp"]).pick_files().unwrap_or_default()
    }
    fn clip(&mut self) -> Clip {
        let Some(c) = &mut self.clipboard else { return Clip::default() };
        let image = c.get_image().ok().and_then(|i| {
            let image = image::RgbaImage::from_raw(i.width as u32, i.height as u32, i.bytes.into_owned())?;
            let mut png = Vec::new();
            image.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
            Some(png)
        });
        Clip { text: c.get_text().unwrap_or_default(), html: c.get().html().unwrap_or_default(), image, ..Clip::default() }
    }
    fn set_clip(&mut self, clip: &Clip) {
        let Some(c) = &mut self.clipboard else { return };
        let _ = match &clip.pixels {
            Some(p) => c.set_image(arboard::ImageData { width: p.0 as usize, height: p.1 as usize, bytes: (&p.2[..]).into() }),
            None if clip.html.is_empty() => c.set_text(clip.text.clone()),
            None => c.set_html(clip.html.clone(), Some(clip.text.clone())),
        };
        self.own = (clip.token != 0).then(|| (clip.clone(), clipboard_changes()));
    }
    fn own_clip(&mut self) -> Option<u64> {
        let (clip, changes) = self.own.as_ref()?;
        let c = self.clipboard.as_mut()?;
        // (a program that watches the clipboard can have put the same there again)
        let there = *changes != 0 && *changes == clipboard_changes()
            || match &clip.pixels {
                Some(p) => c.get_image().is_ok_and(|i| (i.width, i.height) == (p.0 as usize, p.1 as usize) && i.bytes[..] == p.2[..]),
                None => c.get().html().is_ok_and(|html| html.contains(&mark(clip.token))),
            };
        there.then_some(clip.token)
    }
    fn open_link(&mut self, link: &str) {
        // only what a browser or a mail program shows, never a program to run
        let ok = ["https://", "http://", "mailto:"].iter().any(|s| link.get(..s.len()).is_some_and(|l| l.eq_ignore_ascii_case(s)));
        if ok {
            open_with_system(link);
        }
    }
    #[cfg(windows)]
    fn print(&mut self, title: &str, sheets: &[egui::Vec2], paint: Paint) -> Result<bool, String> {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let window = self.window.as_ref().and_then(|w| match w.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
            _ => None,
        });
        crate::paper::gdi::print(window.unwrap_or(0), title, sheets, paint)
    }
    /// The program for PDF files prints it.
    #[cfg(not(windows))]
    fn print(&mut self, title: &str, sheets: &[egui::Vec2], paint: Paint) -> Result<bool, String> {
        let mut pdf = crate::paper::pdf::Pdf::new(title);
        for (i, size) in sheets.iter().enumerate() {
            pdf.begin(*size);
            paint(i, &mut pdf);
            pdf.end_page();
        }
        let path = std::env::temp_dir().join(format!("offsed-{}.pdf", std::process::id()));
        std::fs::write(&path, pdf.finish()).map_err(|e| e.to_string())?;
        open_with_system(&path.to_string_lossy());
        Ok(false)
    }
    fn folder(&self) -> Option<PathBuf> {
        let from = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        let base = if cfg!(windows) {
            from("LOCALAPPDATA")
        } else {
            from("XDG_DATA_HOME").or_else(|| from("HOME").map(|h| h.join(".local/share")))
        };
        base.map(|b| b.join("offsed"))
    }
}

#[cfg(windows)]
pub fn open_with_system(what: &str) {
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(window: *const u8, verb: *const u16, file: *const u16, parameters: *const u16, folder: *const u16, show: i32) -> isize;
    }
    let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let (verb, file) = (wide("open"), wide(what));
    unsafe { ShellExecuteW(std::ptr::null(), verb.as_ptr(), file.as_ptr(), std::ptr::null(), std::ptr::null(), 1) };
}
#[cfg(not(windows))]
pub fn open_with_system(what: &str) {
    let _ = std::process::Command::new("xdg-open").arg(what).spawn();
}

/// Writes next to the file first, so that a failed save never leaves half of it.
pub fn write_file(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("offsed-tmp");
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

#[derive(Serialize, Deserialize, Default, Clone)]
#[serde(default)]
pub struct Settings {
    /// "zh" or "en"; empty for the language of the computer
    pub language: String,
    pub recent: Vec<PathBuf>,
}

impl Settings {
    pub fn read(folder: Option<&Path>) -> Settings {
        let read = |f: &Path| serde_json::from_slice(&std::fs::read(f.join("settings.json")).ok()?).ok();
        folder.and_then(read).unwrap_or_default()
    }
    pub fn write(&self, folder: Option<&Path>) {
        let Some(folder) = folder else { return };
        if let Ok(text) = serde_json::to_vec_pretty(self) {
            let _ = std::fs::create_dir_all(folder).and_then(|()| write_file(&folder.join("settings.json"), &text));
        }
    }
    pub fn remember(&mut self, path: &Path) {
        self.recent.retain(|p| p != path);
        self.recent.insert(0, path.to_path_buf());
        self.recent.truncate(8);
    }
}

/// How the computer is set up: its language, and how it writes dates
pub struct Region {
    pub chinese: bool,
    /// The day comes before the month: 23/12/2026
    pub day_first: bool,
    /// Paper is measured in inches
    pub inches: bool,
}

#[cfg(windows)]
pub fn region() -> Region {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocaleInfoEx(name: *const u16, kind: u32, data: *mut u16, len: i32) -> i32;
        fn GetUserDefaultUILanguage() -> u16;
    }
    const LOCALE_SSHORTDATE: u32 = 0x1F;
    let mut buf = [0u16; 80];
    // no name means the settings of the person who is signed in
    let n = unsafe { GetLocaleInfoEx(std::ptr::null(), LOCALE_SSHORTDATE, buf.as_mut_ptr(), buf.len() as i32) };
    let pattern = String::from_utf16_lossy(&buf[..(n.max(1) - 1) as usize]);
    let day_first = matches!((pattern.find('d'), pattern.find('M')), (Some(d), Some(m)) if d < m);
    const LOCALE_IMEASURE: u32 = 0x0D;
    let mut one = [0u16; 4];
    let n = unsafe { GetLocaleInfoEx(std::ptr::null(), LOCALE_IMEASURE, one.as_mut_ptr(), one.len() as i32) };
    Region { chinese: unsafe { GetUserDefaultUILanguage() } & 0x3ff == 4, day_first, inches: n > 0 && one[0] == u16::from(b'1') }
}

#[cfg(not(windows))]
pub fn region() -> Region {
    let set = |names: &[&str]| names.iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty())).unwrap_or_default();
    let dates = set(&["LC_ALL", "LC_TIME", "LANG"]);
    let month_first = ["en_US", "C", "POSIX", "zh", "ja", "ko", "hu", "lt", "sv", "en_PH", "en_CA"].iter().any(|l| dates.starts_with(l));
    Region { chinese: set(&["LC_ALL", "LC_MESSAGES", "LANG"]).starts_with("zh"), day_first: !month_first && !dates.is_empty(), inches: ["en_US", "en_CA", "en_PH", "es_US"].iter().any(|l| dates.starts_with(l)) }
}

/// How far the clock on the wall is ahead of UTC, in seconds
pub fn offset() -> i64 {
    chrono::Local::now().offset().local_minus_utc().into()
}
