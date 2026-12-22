//! offsed desktop app: one window showing the editor page (editor/dist), plus the
//! few things a web page cannot do on its own: open and save files by path,
//! show the system's file dialogs, and ask before closing with unsaved changes.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use tauri::ipc::{InvokeBody, Request, Response};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow, WindowEvent};
use tauri_plugin_dialog::DialogExt;

/// File types the editor opens (it says itself which ones it cannot edit yet).
const OPENABLE: &[&str] = &[
    "docx", "docm", "dotx", "dotm", "doc", "xlsx", "xlsm", "xls", "pptx", "ppt", "csv",
];

#[derive(Default)]
struct AppState {
    /// the file named on the command line ("Open with offsed", or dropped on the .exe)
    startup: Mutex<Option<String>>,
    /// files the person chose in this session; only these can be written
    granted: Mutex<HashSet<PathBuf>>,
    /// the page is running and will answer when the window is about to close
    ready: AtomicBool,
}

impl AppState {
    fn grant(&self, p: &Path) {
        self.granted.lock().unwrap().insert(p.to_path_buf());
    }
}

fn openable(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| OPENABLE.iter().any(|x| x.eq_ignore_ascii_case(e)))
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
            &["docx", "docm", "dotx", "dotm", "xlsx", "xlsm", "pptx"],
        )
        .add_filter(if zh { "所有文件" } else { "All files" }, &["*"])
        .blocking_pick_file();
    let Some(p) = picked.and_then(|f| f.into_path().ok()) else {
        return Ok(None);
    };
    state.grant(&p);
    Ok(Some(p.to_string_lossy().into_owned()))
}

/// `ext` is the kind being saved: docx, xlsx or pptx.
#[tauri::command]
async fn pick_save(
    app: AppHandle,
    name: String,
    ext: Option<String>,
    lang: Option<String>,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    let zh = lang.as_deref() == Some("zh");
    let ext = match ext.as_deref() {
        Some("xlsx") => "xlsx",
        Some("pptx") => "pptx",
        _ => "docx",
    };
    let label = match (ext, zh) {
        ("xlsx", true) => "Excel 工作簿",
        ("xlsx", false) => "Excel workbook",
        ("pptx", true) => "PowerPoint 演示文稿",
        ("pptx", false) => "PowerPoint presentation",
        (_, true) => "Word 文档",
        (_, false) => "Word document",
    };
    let picked = app
        .dialog()
        .file()
        .set_file_name(&name)
        .add_filter(label, &[ext])
        .blocking_save_file();
    let Some(mut p) = picked.and_then(|f| f.into_path().ok()) else {
        return Ok(None);
    };
    if !p.extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) {
        p.as_mut_os_string().push(format!(".{ext}"));
    }
    state.grant(&p);
    Ok(Some(p.to_string_lossy().into_owned()))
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
    app.exit(0);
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
            set_title,
            ready,
            quit
        ])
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
    fn decodes_paths() {
        assert_eq!(
            percent_decode("C%3A%5CUsers%5C%E6%96%87%E6%A1%A3.docx").unwrap(),
            "C:\\Users\\文档.docx"
        );
        assert_eq!(percent_decode("plain").unwrap(), "plain");
        assert!(percent_decode("%zz").is_err());
    }
}
