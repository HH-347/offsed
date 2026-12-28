//! Printing and PDF files, through the window.

use offsed_app::driver::Driver;
use offsed_app::i18n;
use serde_json::json;
use std::path::PathBuf;

fn folder(name: &str) -> PathBuf {
    let f = std::env::temp_dir().join(format!("offsed-print-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&f);
    std::fs::create_dir_all(&f).unwrap();
    f
}
fn open(name: &str, file: &str, bytes: Vec<u8>) -> (Driver, PathBuf) {
    i18n::set_chinese(false);
    let folder = folder(name);
    let path = folder.join(file);
    std::fs::write(&path, bytes).unwrap();
    let mut d = Driver::new(1300, 900);
    i18n::set_chinese(false);
    d.shell.app.start(Some(path));
    d.settle();
    assert!(d.shell.app.doc.is_some(), "{:?}", d.shell.app.notes.last());
    (d, folder)
}
fn example(name: &str) -> Vec<u8> {
    std::fs::read(format!("{}/../examples/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap()
}
/// How many pages a PDF file has, and how large they are
fn pages(pdf: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(pdf);
    text.split("/MediaBox [").skip(1).map(|t| t.split(']').next().unwrap().trim().to_string()).collect()
}

#[test]
fn a_document_becomes_a_pdf_file() {
    let mut file = offsed::docx::WordDoc::blank().unwrap();
    let blocks: Vec<_> = (0..90).map(|i| json!({"type": "paragraph", "attrs": {}, "content": [{"type": "text", "text": format!("Line {i} 你好")}]})).collect();
    let bytes = file.save(&json!({"type": "doc", "content": blocks})).unwrap();
    let (mut d, folder) = open("word", "Letter.docx", bytes);
    let to = folder.join("Letter.pdf");
    d.computer.borrow_mut().save.push(to.clone());
    d.key("Ctrl+P").settle();
    d.press("Save as PDF…");
    let pdf = std::fs::read(&to).unwrap();
    assert!(pdf.starts_with(b"%PDF-"));
    assert!(pages(&pdf).len() > 1, "{:?}", pages(&pdf));
    assert_eq!(d.shell.app.notes.last(), Some("Saved as PDF"));
    // the document itself was not saved, and is as it was
    assert!(!d.shell.app.doc.as_ref().unwrap().dirty());

    d.press("Print");
    d.press("Print…");
    assert_eq!(d.computer.borrow().printed.len(), 1);
    assert_eq!(pages(&d.computer.borrow().printed[0]).len(), pages(&pdf).len());
    assert_eq!(d.shell.app.notes.last(), Some("Sent to the printer"));
}

#[test]
fn slides_on_paper() {
    let (mut d, _) = open("deck", "Talk.pptx", example("deck.pptx"));
    for _ in 0..5 {
        d.press("Duplicate this slide");
    }
    d.key("Ctrl+P").settle();
    d.press("Print…");
    let sizes = pages(&d.computer.borrow().printed[0]);
    assert_eq!(sizes, vec!["0 0 720 540"; 6]);

    d.key("Ctrl+P").settle();
    d.press("On each page");
    d.press("4 slides (A4 handout)");
    d.press("Print…");
    let sizes = pages(&d.computer.borrow().printed[1]);
    assert_eq!(sizes, vec!["0 0 595.3 841.9"; 2]);
}

#[test]
fn a_sheet_on_paper() {
    let rows: String = (1..=130).map(|i| format!("{i},Item {i},{}\n", i * 3)).collect();
    let (mut d, _) = open("sheet", "List.csv", format!("No,What,How much\n{rows}").into_bytes());
    d.key("Ctrl+P").settle();
    d.press("Print…");
    let usual = if offsed_app::host::region().inches { "0 0 612 792" } else { "0 0 595.3 841.9" };
    assert_eq!(pages(&d.computer.borrow().printed[0]), vec![usual; 3]);
    d.key("Ctrl+P").settle();
    d.press("Orientation");
    d.press("Landscape");
    d.press("Paper");
    d.press("A3");
    d.press("Print…");
    assert_eq!(pages(&d.computer.borrow().printed[1]), vec!["0 0 1190.6 841.9"; 3]);
}
