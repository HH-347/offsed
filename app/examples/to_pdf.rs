//! Makes a PDF file of a document: `to_pdf <file> <file.pdf>`
use offsed_app::app::Document;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let bytes = std::fs::read(&a[1]).unwrap();
    let mut doc: Box<dyn Document> = match a[1].rsplit('.').next() {
        Some("pptx") => Box::new(offsed_app::deck::Deck::open(bytes).unwrap()),
        Some("xlsx" | "csv") => Box::new(offsed_app::sheet::Workbook::open(bytes, &a[1]).unwrap()),
        _ => Box::new(offsed_app::word::Word::open(bytes).unwrap()),
    };
    let mut engine = offsed_app::text::TextEngine::default();
    let name = a[1].rsplit('/').next().unwrap();
    doc.prepare_print(name, &mut engine).unwrap();
    let t = std::time::Instant::now();
    let pdf = offsed_app::paper::to_pdf(&mut *doc, &mut engine, "test");
    println!("{} bytes, {:?}", pdf.len(), t.elapsed());
    std::fs::write(&a[2], pdf).unwrap();
}
