//! Paints a sheet of a document the way it goes to a printer (Windows only):
//! `gdi <file> <picture.png> [number of the sheet] [dots per inch]`

fn main() {
    #[cfg(windows)]
    {
        use offsed_app::app::Document;
        use offsed_app::canvas::Canvas;
        let a: Vec<String> = std::env::args().collect();
        let bytes = std::fs::read(&a[1]).unwrap();
        let mut doc: Box<dyn Document> = match a[1].rsplit('.').next() {
            Some("pptx") => Box::new(offsed_app::deck::Deck::open(bytes).unwrap()),
            Some("xlsx" | "csv") => Box::new(offsed_app::sheet::Workbook::open(bytes, &a[1]).unwrap()),
            _ => Box::new(offsed_app::word::Word::open(bytes).unwrap()),
        };
        let number: usize = a.get(3).map_or(0, |v| v.parse().unwrap());
        let dots: f64 = a.get(4).map_or(150.0, |v| v.parse().unwrap()) / 72.0;
        let mut engine = offsed_app::text::TextEngine::default();
        doc.prepare_print("test", &mut engine).unwrap();
        let sheets = doc.sheets(&mut engine);
        let t = std::time::Instant::now();
        let (w, h, data) = offsed_app::paper::gdi::to_picture(sheets[number], dots, number, &mut |n, paper| doc.paint_sheet(n, &mut Canvas::on_paper(paper), &mut engine));
        println!("{} sheets, {w} x {h}, {:?}", sheets.len(), t.elapsed());
        let rgb: Vec<u8> = data.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
        image::RgbImage::from_raw(w as u32, h as u32, rgb).unwrap().save(&a[2]).unwrap();
    }
}
