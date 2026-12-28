//! A page of a Word document as a picture, as it would be printed: `word_pages <file> <picture without ending> [page]`
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let page: usize = args.get(2).and_then(|n| n.parse().ok()).unwrap_or(1);
    let mut word = offsed_app::word::Word::open(std::fs::read(&args[0]).unwrap()).unwrap();
    let mut engine = offsed_app::text::TextEngine::default();
    let n = offsed_app::app::Document::sheets(&mut word, &mut engine);
    println!("{} pages", n.len());
    let (w, h) = (n[page - 1].x, n[page - 1].y);
    let k = 96.0f32 / 72.0;
    let picture = offsed_app::canvas::paint((w * k).round() as u16, (h * k).round() as u16, f64::from(k), &mut |canvas| {
        offsed_app::app::Document::paint_sheet(&mut word, page - 1, canvas, &mut engine);
    });
    image::RgbaImage::from_raw(u32::from(picture.0), u32::from(picture.1), picture.2).unwrap().save(format!("{}.png", args[1])).unwrap();
}
