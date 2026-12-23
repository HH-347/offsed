//! offsed desktop app: one window showing the editor page (editor/dist), plus the
//! few things a web page cannot do on its own: open and save files by path,
//! show the system's file dialogs, and ask before closing with unsaved changes.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod recovery;

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use tauri::ipc::{InvokeBody, Request, Response};
use tauri::webview::NewWindowResponse;
use tauri::{
    AppHandle, Emitter, Manager, State, Url, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_dialog::DialogExt;

use recovery::{Meta, Recovery};

/// File types the editor opens.
const EDITABLE: &[&str] = &[
    "docx", "docm", "dotx", "dotm", "xlsx", "xlsm", "xltx", "xltm", "csv", "tsv", "pptx", "pptm",
    "ppsx", "ppsm", "potx", "potm",
];
/// Old ones, for which it says what to do.
const OLD: &[&str] = &["doc", "dot", "xls", "xlt", "ppt", "pps", "pot"];

#[derive(Default)]
struct AppState {
    /// the file named on the command line ("Open with offsed", or dropped on the .exe)
    startup: Mutex<Option<String>>,
    /// files the person chose in this session; only these can be written
    granted: Mutex<HashSet<PathBuf>>,
    /// the page is running and will answer when the window is about to close
    ready: AtomicBool,
    recovery: Recovery,
}

impl AppState {
    fn grant(&self, p: &Path) {
        self.granted.lock().unwrap().insert(p.to_path_buf());
    }
}

fn openable(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        EDITABLE
            .iter()
            .chain(OLD)
            .any(|x| x.eq_ignore_ascii_case(e))
    })
}

#[tauri::command]
fn read_file(path: String, state: State<'_, AppState>) -> Result<Response, String> {
    let p = PathBuf::from(&path);
    if !openable(&p) {
        return Err(format!("not a document: {path}"));
    }
    let data = std::fs::read(&p).map_err(|e| e.to_string())?;
    state.grant(&p);
    Ok(Response::new(data))
}

/// The body is the file's bytes; the `path` header (URI-encoded) says where they go.
#[tauri::command]
fn write_file(request: Request<'_>, state: State<'_, AppState>) -> Result<(), String> {
    let InvokeBody::Raw(data) = request.body() else {
        return Err("expected the file's bytes".into());
    };
    let path = request
        .headers()
        .get("path")
        .and_then(|v| v.to_str().ok())
        .ok_or("no path given")?;
    let p = PathBuf::from(percent_decode(path)?);
    if !state.granted.lock().unwrap().contains(&p) {
        return Err("this file was not chosen in offsed".into());
    }
    // write next to the file first, so a failed save never leaves half a document
    let tmp = p.with_extension("offsed-tmp");
    std::fs::write(&tmp, data).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &p).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        e.to_string()
    })
}

#[tauri::command]
async fn pick_open(
    app: AppHandle,
    lang: Option<String>,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    let zh = lang.as_deref() == Some("zh");
    let picked = app
        .dialog()
        .file()
        .add_filter(
            if zh {
                "Word、Excel、PowerPoint 文件"
            } else {
                "Word, Excel and PowerPoint files"
            },
            EDITABLE,
        )
        .add_filter(if zh { "所有文件" } else { "All files" }, &["*"])
        .blocking_pick_file();
    let Some(p) = picked.and_then(|f| f.into_path().ok()) else {
        return Ok(None);
    };
    state.grant(&p);
    Ok(Some(p.to_string_lossy().into_owned()))
}

/// Asks where a file goes. `types` are the kinds to offer, as name and ending;
/// the first one is used if the name has none of these endings.
#[tauri::command]
async fn pick_save(
    app: AppHandle,
    name: String,
    types: Vec<(String, String)>,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    let mut dialog = app.dialog().file().set_file_name(&name);
    for (label, ext) in &types {
        dialog = dialog.add_filter(label, &[ext]);
    }
    let Some(mut p) = dialog.blocking_save_file().and_then(|f| f.into_path().ok()) else {
        return Ok(None);
    };
    let known = |p: &Path| {
        p.extension()
            .is_some_and(|e| types.iter().any(|(_, x)| e.eq_ignore_ascii_case(x)))
    };
    if let Some((_, ext)) = types.first().filter(|_| !known(&p)) {
        p.as_mut_os_string().push(format!(".{ext}"));
    }
    state.grant(&p);
    Ok(Some(p.to_string_lossy().into_owned()))
}

/// How dates are written where the person is.
#[derive(serde::Serialize)]
struct Region {
    /// the system's short date, such as `dd/MM/yyyy`
    pattern: Option<String>,
    /// or a language tag
    tag: Option<String>,
}

#[tauri::command]
fn region() -> Region {
    Region {
        pattern: short_date(),
        tag: ["LC_ALL", "LC_TIME", "LANG"]
            .iter()
            .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
            .and_then(|v| language_tag(&v)),
    }
}

#[cfg(windows)]
fn short_date() -> Option<String> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocaleInfoEx(name: *const u16, kind: u32, data: *mut u16, len: i32) -> i32;
    }
    const LOCALE_SSHORTDATE: u32 = 0x1F;
    let mut buf = [0u16; 80];
    // no name means the settings of the person who is signed in
    let n = unsafe {
        GetLocaleInfoEx(
            std::ptr::null(),
            LOCALE_SSHORTDATE,
            buf.as_mut_ptr(),
            buf.len() as i32,
        )
    };
    (n > 1).then(|| String::from_utf16_lossy(&buf[..n as usize - 1]))
}

#[cfg(not(windows))]
fn short_date() -> Option<String> {
    None
}

/// `en_SG.UTF-8` as `en-SG`.
fn language_tag(locale: &str) -> Option<String> {
    let name = locale.split(['.', '@']).next()?;
    (name.len() > 1 && name != "POSIX").then(|| name.replace('_', "-"))
}

#[tauri::command]
fn initial_file(state: State<'_, AppState>) -> Option<String> {
    state.startup.lock().unwrap().take()
}

#[tauri::command]
fn set_title(window: WebviewWindow, title: String) {
    let _ = window.set_title(&title);
}

#[tauri::command]
fn ready(state: State<'_, AppState>) {
    state.ready.store(true, Ordering::SeqCst);
}

#[tauri::command]
fn quit(app: AppHandle) {
    if let Ok(dir) = recovery_dir(&app) {
        app.state::<AppState>().recovery.close(&dir);
    }
    app.exit(0);
}

fn recovery_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_local_data_dir()
        .map(|d| d.join("recovery"))
        .map_err(|e| e.to_string())
}

/// The body is the file; the `meta` header (URI-encoded JSON) says what it is.
#[tauri::command]
fn recovery_keep(
    app: AppHandle,
    request: Request<'_>,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let InvokeBody::Raw(data) = request.body() else {
        return Err("expected the file's bytes".into());
    };
    let meta = request
        .headers()
        .get("meta")
        .and_then(|v| v.to_str().ok())
        .ok_or("no description given")?;
    let meta: Meta = serde_json::from_str(&percent_decode(meta)?).map_err(|e| e.to_string())?;
    state.recovery.keep(&recovery_dir(&app)?, meta, data)
}

#[tauri::command]
fn recovery_clear(app: AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    state.recovery.clear(&recovery_dir(&app)?);
    Ok(())
}

#[tauri::command]
fn recovery_list(app: AppHandle, state: State<'_, AppState>) -> Result<Vec<Meta>, String> {
    Ok(state.recovery.list(&recovery_dir(&app)?))
}

#[tauri::command]
fn recovery_read(
    app: AppHandle,
    id: String,
    state: State<'_, AppState>,
) -> Result<Response, String> {
    let (meta, data) = state.recovery.read(&recovery_dir(&app)?, &id)?;
    // saving it goes back to where the file was opened from
    if let Some(p) = meta.path.map(PathBuf::from).filter(|p| openable(p)) {
        state.grant(&p);
    }
    Ok(Response::new(data))
}

#[tauri::command]
fn recovery_drop(app: AppHandle, id: String, state: State<'_, AppState>) -> Result<(), String> {
    state.recovery.drop_copy(&recovery_dir(&app)?, &id)
}

fn percent_decode(s: &str) -> Result<String, String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = b
                .get(i + 1..i + 3)
                .and_then(|h| std::str::from_utf8(h).ok())
                .ok_or("bad path")?;
            out.push(u8::from_str_radix(hex, 16).map_err(|_| "bad path")?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|e| e.to_string())
}

/// offsed's own page. The window shows nothing else, whatever a document links to.
fn own_page(url: &Url) -> bool {
    url.scheme() == "tauri" || url.host_str() == Some("tauri.localhost")
}

/// The project's page, in the browser of the system.
#[tauri::command]
fn open_site() -> Result<(), String> {
    open::that_detached(env!("CARGO_PKG_REPOSITORY")).map_err(|e| e.to_string())
}

fn main() {
    let state = AppState::default();
    if let Some(arg) = std::env::args().nth(1) {
        let p = PathBuf::from(&arg);
        if p.is_file() {
            state.grant(&p);
            *state.startup.lock().unwrap() = Some(arg);
        }
    }
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .manage(state)
        .invoke_handler(tauri::generate_handler![
            read_file,
            write_file,
            pick_open,
            pick_save,
            initial_file,
            region,
            set_title,
            ready,
            quit,
            recovery_keep,
            recovery_clear,
            recovery_list,
            recovery_read,
            recovery_drop,
            open_site
        ])
        .setup(|app| {
            let window = app.config().app.windows[0].clone();
            WebviewWindowBuilder::from_config(app, &window)?
                .on_navigation(own_page)
                .on_new_window(|_, _| NewWindowResponse::Deny)
                .build()?;
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                // let the page ask about unsaved changes; it calls `quit` when done
                if window.state::<AppState>().ready.load(Ordering::SeqCst) {
                    api.prevent_close();
                    let _ = window.emit("close-requested", ());
                }
            }
        })
        .run(tauri::generate_context!())
        .expect("offsed could not start");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_its_own_page() {
        let ok = |u: &str| own_page(&u.parse().unwrap());
        assert!(ok("tauri://localhost/") && ok("http://tauri.localhost/index.html"));
        assert!(!ok("https://example.com/") && !ok("file:///C:/x.html"));
        assert!(!ok("https://tauri.localhost.example.com/"));
    }

    #[test]
    fn decodes_paths() {
        assert_eq!(
            percent_decode("C%3A%5CUsers%5C%E6%96%87%E6%A1%A3.docx").unwrap(),
            "C:\\Users\\文档.docx"
        );
        assert_eq!(percent_decode("plain").unwrap(), "plain");
        assert!(percent_decode("%zz").is_err());
    }

    #[test]
    fn reads_the_region() {
        assert_eq!(language_tag("en_SG.UTF-8").as_deref(), Some("en-SG"));
        assert_eq!(language_tag("C"), None);
        assert_eq!(language_tag("POSIX"), None);
        #[cfg(windows)]
        assert!(short_date().unwrap().contains('y'));
    }
}
