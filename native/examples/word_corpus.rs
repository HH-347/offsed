//! Opens, lays out, paints and saves many Word files: `word_corpus <files>`; one line for each
use offsed_app::app::Document;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::Instant;

fn main() {
    std::panic::set_hook(Box::new(|i| eprintln!("PANIC {i}")));
    let mut engine = offsed_app::text::TextEngine::default();
    for file in std::env::args().skip(1) {
        let name = std::path::Path::new(&file).file_name().unwrap().to_string_lossy().into_owned();
        let bytes = std::fs::read(&file).unwrap();
        let t = Instant::now();
        let result = catch_unwind(AssertUnwindSafe(|| {
            let mut word = match offsed_app::word::Word::open(bytes) {
                Ok(w) => w,
                Err(e) => return format!("cannot open: {e:#}"),
            };
            let sheets = word.sheets(&mut engine);
            let laid = t.elapsed();
            for (i, s) in sheets.iter().enumerate().take(12) {
                offsed_app::canvas::paint((s.x as u16).max(1), (s.y as u16).max(1), 1.0, &mut |canvas| word.paint_sheet(i, canvas, &mut engine));
            }
            let saved = match word.build("docx") {
                Ok(b) => offsed_app::word::Word::open(b.bytes).map(|mut w| w.sheets(&mut engine).len().to_string()).unwrap_or_else(|e| format!("again: {e:#}")),
                Err(e) => format!("save: {e:#}"),
            };
            format!("{} pages, {saved} after saving, {} ms", sheets.len(), laid.as_millis())
        }));
        println!("{name}\t{}", result.unwrap_or_else(|_| "PANIC".into()));
    }
}
