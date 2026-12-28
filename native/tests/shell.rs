//! The program around the documents: opening, saving, asking, and work that was not saved.

use offsed_app::app::{Action, Built, Cx, Document};
use offsed_app::driver::Driver;
use offsed_app::host::Kind;
use offsed_app::i18n;
use std::path::{Path, PathBuf};

fn folder(name: &str) -> PathBuf {
    let f = std::env::temp_dir().join(format!("offsed-shell-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&f);
    std::fs::create_dir_all(&f).unwrap();
    f
}
/// The program with a folder of its own for settings and copies
fn start(own: &Path, file: Option<PathBuf>) -> Driver {
    let mut d = Driver::new(1100, 1000);
    d.computer.borrow_mut().folder = Some(own.join("settings"));
    d.shell.app.settings = offsed_app::host::Settings::read(Some(&own.join("settings")));
    i18n::set_chinese(false);
    d.shell.app.start(file);
    d.settle();
    d
}
fn example(name: &str) -> PathBuf {
    PathBuf::from(format!("{}/../examples/{name}", env!("CARGO_MANIFEST_DIR")))
}
fn kind(d: &Driver) -> Option<Kind> {
    d.shell.app.doc.as_ref().map(|d| d.kind())
}
fn note(d: &Driver) -> String {
    d.shell.app.notes.last().unwrap_or_default().to_string()
}

#[test]
fn opens_and_saves() {
    let own = folder("open");
    let mut d = start(&own, None);
    assert_eq!((kind(&d), d.shell.app.title()), (None, "offsed".into()));
    d.press("New Word document");
    assert_eq!((kind(&d), d.shell.app.title()), (Some(Kind::Word), "Untitled.docx - offsed".into()));
    d.text("Hello").settle();
    assert_eq!(d.shell.app.title(), "● Untitled.docx - offsed");
    // it asks for a name, and adds the ending
    d.computer.borrow_mut().save.push(own.join("letter"));
    d.key("Ctrl+S").settle();
    assert!(own.join("letter.docx").exists());
    assert_eq!((d.shell.app.title(), note(&d)), ("letter.docx - offsed".into(), "Saved".into()));
    // the second time it does not
    d.text(" you").key("Ctrl+S").settle();
    assert!(!d.shell.app.doc.as_ref().unwrap().dirty());
    d.press("Home");
    assert_eq!(kind(&d), None);
    // and it is among the files opened last, also for the next time
    drop(d);
    let mut d = start(&own, None);
    assert_eq!(d.shell.app.settings.recent, [own.join("letter.docx")]);
    d.press("letter.docx");
    assert_eq!(kind(&d), Some(Kind::Word));
    // a file that is gone is forgotten
    std::fs::remove_file(own.join("letter.docx")).unwrap();
    d.press("Home");
    d.press("letter.docx");
    assert!(note(&d).starts_with("Could not open"), "{}", note(&d));
    assert!(d.shell.app.settings.recent.is_empty());
}

#[test]
fn asks_before_work_is_lost() {
    let own = folder("ask");
    let mut d = start(&own, None);
    d.press("New Excel workbook");
    d.text("5").key("Enter").settle();
    d.shell.app.close();
    d.settle();
    assert!(!d.shell.app.quit);
    d.press("Cancel");
    assert_eq!(kind(&d), Some(Kind::Sheet));
    // saving goes on to what was wanted
    d.computer.borrow_mut().open.push(example("deck.pptx"));
    d.computer.borrow_mut().save.push(own.join("five.xlsx"));
    d.key("Ctrl+O").settle();
    d.press("Save");
    assert!(own.join("five.xlsx").exists());
    assert_eq!((kind(&d), d.shell.app.name.as_str()), (Some(Kind::Deck), "deck.pptx"));
    // and so does not saving
    d.press("Duplicate this slide");
    d.shell.app.close();
    d.settle();
    d.press("Don't save");
    assert!(d.shell.app.quit);
}

#[test]
fn unsaved_work_comes_back() {
    let own = folder("copies");
    let mut d = start(&own, None);
    d.press("New Excel workbook");
    d.text("precious").key("Enter").settle();
    d.shell.app.keep_copy();
    // the program ends without saying goodbye
    drop(d);
    let mut d = start(&own, None);
    d.press("Restore");
    assert_eq!(d.shell.app.title(), "● Untitled.xlsx - offsed");
    let bytes = d.shell.app.doc.as_mut().unwrap().build("xlsx").unwrap().bytes;
    let b = offsed_app::sheet::Workbook::open(bytes, "x.xlsx").unwrap();
    assert_eq!(b.m.get_formatted_cell_value(0, 1, 1).unwrap(), "precious");
    // once it is saved the copy goes
    d.computer.borrow_mut().save.push(own.join("p.xlsx"));
    d.key("Ctrl+S").settle();
    d.shell.app.end();
    drop(d);
    let left = std::fs::read_dir(own.join("settings/recovery")).unwrap().count();
    assert_eq!(left, 0);
}

#[test]
fn files_that_cannot_be_opened() {
    let own = folder("wrong");
    let mut d = start(&own, None);
    let mut open = |name: &str, bytes: &[u8]| {
        let path = own.join(name);
        std::fs::write(&path, bytes).unwrap();
        d.shell.app.request(Action::Open(path));
        d.settle();
        assert_eq!(kind(&d), None);
        note(&d)
    };
    let old = [&[0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1][..], &[0; 600]].concat();
    assert!(open("old.xls", &old).contains("xlsx"));
    let locked = [&old[..], &"EncryptedPackage".bytes().flat_map(|b| [b, 0]).collect::<Vec<_>>()].concat();
    assert!(open("locked.docx", &locked).contains("password"));
    assert!(open("notes.md", b"hello").contains("notes.md"));
    assert!(open("broken.docx", b"PK\x03\x04 and so on").starts_with("Could not open"));
}

#[test]
fn files_that_are_dropped() {
    let own = folder("drop");
    let mut d = start(&own, None);
    let drop_file = |d: &mut Driver, path: PathBuf| {
        d.dropped.push(path);
        d.settle();
    };
    drop_file(&mut d, example("invitation.docx"));
    assert_eq!(kind(&d), Some(Kind::Word));
    let picture = PathBuf::from(format!("{}/icon.png", env!("CARGO_MANIFEST_DIR")));
    drop_file(&mut d, picture.clone());
    let bytes = d.shell.app.doc.as_mut().unwrap().build("docx").unwrap().bytes;
    let model = offsed::docx::WordDoc::open(bytes).unwrap().model().unwrap().to_string();
    assert!(model.contains("\"image\""), "{model}");
    // a sheet takes no pictures, and stays as it is
    d.key("Ctrl+Z").settle();
    d.shell.app.request(Action::Open(example("budget.xlsx")));
    d.settle();
    if d.shell.app.doc.as_ref().unwrap().kind() == Kind::Word {
        d.press("Don't save");
    }
    drop_file(&mut d, picture);
    assert_eq!(kind(&d), Some(Kind::Sheet));
    assert!(note(&d).contains("icon.png"));
}

/// A document in which something goes wrong
struct Broken(usize);
impl Document for Broken {
    fn kind(&self) -> Kind {
        Kind::Word
    }
    fn show(&mut self, _: &mut egui::Ui, _: &mut Cx) {
        if self.0 > 0 {
            self.0 -= 1;
            panic!("(this is a test)");
        }
    }
    fn dirty(&self) -> bool {
        true
    }
    fn version(&self) -> u64 {
        1
    }
    fn mark_saved(&mut self) {}
    fn mark_unsaved(&mut self) {}
    fn build(&mut self, _: &str) -> anyhow::Result<Built> {
        Ok(Built { bytes: b"the work".to_vec(), missing: None })
    }
    fn find(&mut self, _: bool) {}
    fn work(&mut self, _: &mut offsed_app::app::Tools) -> bool {
        false
    }
}

#[test]
fn mistakes_do_not_end_it() {
    let own = folder("broken");
    let mut d = start(&own, None);
    d.shell.app.name = "Report.docx".into();
    d.shell.app.doc = Some(Box::new(Broken(1)));
    d.settle();
    assert!(note(&d).starts_with("Something went wrong"));
    assert!(kind(&d).is_some());
    // the copy is there, for the case that it does end
    let copies = std::fs::read_dir(own.join("settings/recovery")).unwrap().flatten().filter(|f| f.path().extension().is_some_and(|e| e == "bin")).count();
    assert_eq!(copies, 1);
    // again and again: the document is closed, and its copy is offered
    d.shell.app.doc = Some(Box::new(Broken(100)));
    d.settle();
    assert!(kind(&d).is_none());
    d.press("Restore");
    assert!(note(&d).starts_with("Could not open"), "{}", note(&d));
}

#[test]
fn speaks_chinese() {
    let own = folder("words");
    let mut d = start(&own, None);
    d.press("中文");
    assert!(i18n::chinese());
    d.press("新建 Word 文档");
    assert_eq!(d.shell.app.title(), "未命名.docx - offsed");
}
