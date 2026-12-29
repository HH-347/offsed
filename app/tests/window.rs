//! The program in its window, used the way somebody at the computer uses it: it starts,
//! opens files, takes what is typed, saves, asks, and ends.
//!
//!     cargo test --test window somebody_uses_it -- --ignored --nocapture
//!
//! `OFFSED_EXE` is the program to try, if not the one built for tests; pictures of the
//! screen go to the folder `OFFSED_SHOTS`.
#![cfg(windows)]

use std::ffi::OsStr;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::ptr::null_mut;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::ProcessStatus::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::core::BOOL;

fn exe() -> PathBuf {
    std::env::var_os("OFFSED_EXE").map_or(PathBuf::from(env!("CARGO_BIN_EXE_offsed")), PathBuf::from).canonicalize().unwrap()
}

fn sleep(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}

/// Waits for something, for half a minute at most
fn wait<T>(what: &str, mut look: impl FnMut() -> Option<T>) -> T {
    let start = Instant::now();
    loop {
        if let Some(found) = look() {
            return found;
        }
        assert!(start.elapsed().as_secs() < 30, "waited in vain: {what}");
        sleep(10);
    }
}

fn title(window: HWND) -> String {
    let mut text = [0u16; 300];
    let n = unsafe { GetWindowTextW(window, text.as_mut_ptr(), text.len() as i32) };
    String::from_utf16_lossy(&text[..n.max(0) as usize])
}

/// The windows of a process that can be seen, the topmost first
fn windows(process: u32) -> Vec<HWND> {
    unsafe extern "system" fn each(window: HWND, to: LPARAM) -> BOOL {
        let (process, found) = unsafe { &mut *(to as *mut (u32, Vec<HWND>)) };
        let mut of = 0;
        unsafe { GetWindowThreadProcessId(window, &mut of) };
        if of == *process && unsafe { IsWindowVisible(window) } != 0 {
            found.push(window);
        }
        1
    }
    let mut to = (process, Vec::new());
    unsafe { EnumWindows(Some(each), &raw mut to as LPARAM) };
    to.1
}

/// The whole screen as it is now
fn picture(name: &str) {
    let Some(folder) = std::env::var_os("OFFSED_SHOTS") else { return };
    unsafe {
        let screen = GetDC(null_mut());
        let (w, h) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let dc = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let before = SelectObject(dc, bitmap);
        BitBlt(dc, 0, 0, w, h, screen, 0, 0, SRCCOPY);
        SelectObject(dc, before);
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..std::mem::zeroed() };
        let mut dots = vec![0u8; (w * h * 4) as usize];
        GetDIBits(dc, bitmap, 0, h as u32, dots.as_mut_ptr().cast(), &mut info, DIB_RGB_COLORS);
        DeleteObject(bitmap);
        DeleteDC(dc);
        ReleaseDC(null_mut(), screen);
        let rgb = dots.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
        std::fs::create_dir_all(&folder).unwrap();
        image::RgbImage::from_raw(w as u32, h as u32, rgb).unwrap().save(Path::new(&folder).join(format!("{name}.png"))).unwrap();
    }
}

fn key(code: u16, up: bool) {
    // (these are the ones beside the letters, not those of the number block)
    let beside = matches!(code, VK_END | VK_HOME | VK_LEFT | VK_UP | VK_RIGHT | VK_DOWN | VK_DELETE | VK_PRIOR | VK_NEXT);
    let flags = if up { KEYEVENTF_KEYUP } else { 0 } | if beside { KEYEVENTF_EXTENDEDKEY } else { 0 };
    let scan = unsafe { MapVirtualKeyW(u32::from(code), MAPVK_VK_TO_VSC) } as u16;
    let input = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: code, wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } } };
    assert_eq!(unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) }, 1, "a key cannot be pressed");
}
fn press(with: &[u16], code: u16) {
    with.iter().for_each(|&k| key(k, false));
    key(code, false);
    key(code, true);
    with.iter().rev().for_each(|&k| key(k, true));
    sleep(60);
}
/// Types a text, key by key
fn write(text: &str) {
    for c in text.encode_utf16() {
        let found = unsafe { VkKeyScanW(c) };
        assert_ne!(found, -1, "there is no key for it");
        press(if found & 0x100 != 0 { &[VK_SHIFT] } else { &[] }, (found & 0xff) as u16);
    }
}
fn click(x: i32, y: i32) {
    unsafe { SetCursorPos(x, y) };
    sleep(60);
    for flags in [MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP] {
        let input = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } } };
        assert_eq!(unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) }, 1, "the mouse cannot be used");
        sleep(60);
    }
}

struct Program {
    child: Child,
    window: HWND,
}

impl Program {
    fn start(file: Option<&Path>) -> Program {
        let title = file.map_or("offsed".into(), |f| format!("{} - offsed", f.file_name().unwrap().display()));
        let clock = Instant::now();
        let mut child = Command::new(exe()).args(file).spawn().unwrap();
        let window = wait(&title, || {
            assert!(child.try_wait().unwrap().is_none(), "{title}: it ended");
            windows(child.id()).into_iter().find(|&w| self::title(w) == title)
        });
        let time = clock.elapsed().as_millis();
        sleep(1500);
        let mut memory: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
        let size = size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        unsafe { K32GetProcessMemoryInfo(child.as_raw_handle(), &mut memory, size) };
        let mb = |bytes: usize| bytes / (1 << 20);
        // (GitHub shows such lines on the page of the run)
        println!("::notice title={title}::window after {time} ms, {} MB of memory, {} MB of it its own", mb(memory.WorkingSetSize), mb(memory.PagefileUsage));
        let program = Program { child, window };
        program.to_the_front();
        program
    }
    fn to_the_front(&self) {
        wait("the window in front", || {
            if unsafe { GetForegroundWindow() } == self.window {
                return Some(());
            }
            // (Windows lets only the program that is used put a window in front)
            key(VK_MENU, false);
            unsafe { SetForegroundWindow(self.window) };
            key(VK_MENU, true);
            sleep(200);
            None
        });
    }
    /// What it has loaded besides itself and Windows
    fn needs(&self) -> Vec<String> {
        let mut modules = [null_mut(); 1024];
        let mut bytes = 0;
        unsafe { K32EnumProcessModules(self.child.as_raw_handle(), modules.as_mut_ptr(), size_of_val(&modules) as u32, &mut bytes) };
        let count = (bytes as usize / size_of::<usize>()).min(modules.len());
        assert!(count > 10, "{count} modules");
        let own = exe().file_name().map(OsStr::to_ascii_lowercase);
        let system = std::env::var("SystemRoot").unwrap_or(r"C:\Windows".into()).to_lowercase();
        let path = |m: &_| {
            let mut name = [0u16; 600];
            let n = unsafe { K32GetModuleFileNameExW(self.child.as_raw_handle(), *m, name.as_mut_ptr(), name.len() as u32) };
            String::from_utf16_lossy(&name[..n as usize]).to_lowercase()
        };
        modules[..count].iter().map(path).filter(|p| !p.starts_with(&system) && Path::new(p).file_name() != own.as_deref()).collect()
    }
    fn title(&self) -> String {
        title(self.window)
    }
    fn middle(&self) -> (i32, i32) {
        let mut r: RECT = unsafe { std::mem::zeroed() };
        unsafe { GetWindowRect(self.window, &mut r) };
        ((r.left + r.right) / 2, (r.top + r.bottom) / 2)
    }
    /// Ctrl+S, until the mark for changes is gone from the title
    fn save(&self) {
        wait("the mark for changes", || self.title().starts_with('●').then_some(()));
        press(&[VK_CONTROL], VK_S);
        wait("that it is saved", || (!self.title().starts_with('●')).then_some(()));
    }
    fn close(&self) {
        unsafe { PostMessageW(self.window, WM_CLOSE, 0, 0) };
    }
    fn ends(&mut self) {
        let status = wait("the end of the program", || self.child.try_wait().unwrap());
        assert_eq!(status.code(), Some(0));
    }
}
impl Drop for Program {
    fn drop(&mut self) {
        if std::thread::panicking() {
            picture("problem");
            let _ = self.child.kill();
        }
    }
}

/// A file of the examples in a folder of its own
fn example(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!("offsed-window-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let to = folder.join(name);
    std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("../examples").join(name), &to).unwrap();
    to
}
fn texts(file: &Path) -> Vec<String> {
    let package = offsed::Package::open(file).unwrap();
    offsed::paragraphs(&package, false).unwrap().into_iter().map(|t| t.text).collect()
}

/// (all in one, as there is only one keyboard)
#[test]
#[ignore = "it takes the keyboard and the mouse"]
fn somebody_uses_it() {
    let mut p = Program::start(None);
    picture("home");
    assert_eq!(p.needs(), Vec::<String>::new());
    p.close();
    p.ends();

    let file = example("invitation.docx");
    let mut p = Program::start(Some(&file));
    picture("word");
    assert_eq!(p.needs(), Vec::<String>::new());
    let (x, y) = p.middle();
    click(x, y);
    press(&[VK_CONTROL], VK_END);
    write("Typed in Windows, 100%");
    p.save();
    assert!(texts(&file).last().unwrap().ends_with("Typed in Windows, 100%"), "{:?}", texts(&file));
    // what is not saved is asked about
    write("!");
    wait("the mark for changes", || p.title().starts_with('●').then_some(()));
    p.close();
    sleep(500);
    picture("word-asks");
    assert!(p.child.try_wait().unwrap().is_none(), "it did not ask");
    press(&[], VK_ESCAPE);
    sleep(300);
    p.save();
    p.close();
    p.ends();
    assert!(texts(&file).last().unwrap().ends_with("Typed in Windows, 100%!"));

    let file = example("budget.xlsx");
    let mut p = Program::start(Some(&file));
    picture("excel");
    assert_eq!(p.needs(), Vec::<String>::new());
    press(&[VK_CONTROL], VK_END);
    press(&[], VK_DOWN);
    write("Typed in Windows");
    press(&[], VK_RETURN);
    picture("excel-typed");
    p.save();
    assert!(texts(&file).iter().any(|t| t == "Typed in Windows"), "{:?}", texts(&file));
    p.close();
    p.ends();

    let file = example("deck.pptx");
    let mut p = Program::start(Some(&file));
    picture("powerpoint");
    assert_eq!(p.needs(), Vec::<String>::new());
    // the show of the slides
    press(&[], VK_F5);
    sleep(700);
    picture("powerpoint-show");
    press(&[], VK_ESCAPE);
    sleep(500);
    // the dialogs of Windows: opening a file, and printing
    for (code, name) in [(VK_O, "open"), (VK_P, "print")] {
        press(&[VK_CONTROL], code);
        if code == VK_P {
            sleep(500);
            picture("print-options");
            press(&[], VK_RETURN);
        }
        let dialog = wait(name, || {
            let all = windows(p.child.id());
            let front = unsafe { GetForegroundWindow() };
            all.into_iter().find(|&w| w != p.window && w == front)
        });
        sleep(1000);
        picture(name);
        println!("{name}: {:?}", title(dialog));
        press(&[], VK_ESCAPE);
        wait("that the dialog is gone", || (unsafe { IsWindow(dialog) } == 0).then_some(()));
        sleep(300);
    }
    p.close();
    p.ends();
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// Shapes, pictures and whole slides go over the clipboard of Windows and come back, and what
/// other programs put there comes in.
#[test]
#[ignore = "it takes the keyboard, the mouse and the clipboard"]
fn shapes_are_copied() {
    const COPY: u16 = b'C' as u16;
    const CUT: u16 = b'X' as u16;
    const PASTE: u16 = b'V' as u16;
    let keys = |code| {
        press(&[VK_CONTROL], code);
        sleep(300);
    };
    let file = example("deck.pptx");
    // how many slides there are, and shapes and pictures on them
    let count = || {
        let package = offsed::Package::open(&file).unwrap();
        let slides: Vec<_> = (1..9).filter_map(|n| package.read(&format!("ppt/slides/slide{n}.xml")).ok()).map(|x| String::from_utf8(x).unwrap()).collect();
        let all = slides.concat();
        (slides.len(), all.matches("</p:sp>").count(), all.matches("</p:pic>").count())
    };
    let elsewhere = || arboard::Clipboard::new().unwrap();
    let (slides, shapes, _) = count();
    let mut p = Program::start(Some(&file));
    let (x, y) = p.middle();
    click(x, y);
    keys(COPY);
    keys(PASTE);
    picture("copied-shape");
    p.save();
    assert_eq!(count(), (slides, shapes + 1, 0));

    elsewhere().set_image(arboard::ImageData { width: 40, height: 30, bytes: [200, 60, 30, 255].repeat(1200).into() }).unwrap();
    keys(PASTE);
    p.save();
    assert_eq!(count(), (slides, shapes + 1, 1));
    keys(CUT);
    p.save();
    assert_eq!(count(), (slides, shapes + 1, 0));
    let there = elsewhere().get_image().unwrap();
    assert_eq!((there.width, there.height, &there.bytes[..4]), (40, 30, &[200, 60, 30, 255][..]));
    keys(PASTE);
    picture("copied-picture");
    p.save();
    assert_eq!(count(), (slides, shapes + 1, 1));

    // the last thing that was copied is somewhere else now
    elsewhere().set_text("from elsewhere").unwrap();
    keys(PASTE);
    press(&[], VK_ESCAPE);
    p.save();
    assert_eq!(count(), (slides, shapes + 2, 1));
    assert!(texts(&file).iter().any(|t| t == "from elsewhere"), "{:?}", texts(&file));

    // a slide, clicked in the list
    let mut r: RECT = unsafe { std::mem::zeroed() };
    unsafe { GetWindowRect(p.window, &mut r) };
    click(r.left + 117, r.top + 156);
    keys(COPY);
    keys(PASTE);
    picture("copied-slide");
    p.save();
    assert_eq!(count(), (slides + 1, 2 * (shapes + 2), 2));
    press(&[], VK_DELETE);
    p.save();
    assert_eq!(count(), (slides, shapes + 2, 1));
    p.close();
    p.ends();
    let _ = std::fs::remove_dir_all(file.parent().unwrap());
}

/// With the Pinyin keyboard of Windows, which has to be installed:
///     Add-WindowsCapability -Online -Name Language.Basic~~~zh-CN~0.0.1.0
///     Set-WinUserLanguageList zh-CN, en-US -Force
#[test]
#[ignore = "it takes the keyboard, and needs the Chinese one"]
fn chinese_is_typed() {
    const CHINESE: isize = 0x0804_0804;
    for (name, first) in [("invitation.docx", "word"), ("budget.xlsx", "excel"), ("deck.pptx", "powerpoint")] {
        let file = example(name);
        let mut p = Program::start(Some(&file));
        unsafe { PostMessageW(p.window, WM_INPUTLANGCHANGEREQUEST, 0, CHINESE) };
        sleep(3000);
        // (on a slide this only selects the shape there)
        let (x, y) = p.middle();
        click(x, y);
        if first != "powerpoint" {
            press(&[VK_CONTROL], VK_END);
        }
        if first == "excel" {
            press(&[], VK_DOWN);
        }
        let keys = |text: &str| text.bytes().for_each(|b| press(&[], u16::from(b.to_ascii_uppercase())));
        keys("nihao");
        sleep(1500);
        picture(&format!("chinese-{first}-1"));
        // one letter back, and again
        press(&[], VK_BACK);
        keys("o");
        sleep(500);
        press(&[], VK_SPACE);
        sleep(500);
        keys("shijie");
        press(&[], VK_SPACE);
        sleep(500);
        picture(&format!("chinese-{first}-2"));
        if first == "excel" {
            press(&[], VK_RETURN);
        }
        p.save();
        picture(&format!("chinese-{first}-3"));
        assert!(texts(&file).iter().any(|t| t.ends_with("你好世界")), "{:?}", texts(&file));
        p.close();
        p.ends();
    }
}
