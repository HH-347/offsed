//! What goes to a printer of Windows looks like the PDF file and the screen.
#![cfg(windows)]

use egui::{Rect, Vec2, pos2, vec2};
use offsed_app::canvas::{Canvas, Ink};
use offsed_app::paper::{dots::Dots, gdi};
use offsed_app::text::{Look, TextEngine};

const SIZE: Vec2 = vec2(400.0, 300.0);
const DOTS: f64 = 3.0;

/// Paints it both ways, and gives the largest difference between areas of ten by ten dots
fn difference(name: &str, draw: impl Fn(&mut Canvas, &mut TextEngine)) -> f64 {
    let mut engine = TextEngine::default();
    let mut dots = Dots::new(SIZE, DOTS);
    draw(&mut Canvas::on_paper(&mut dots), &mut engine);
    let (w, h, ours) = dots.finish();
    let (gw, gh, theirs) = gdi::to_picture(SIZE, DOTS, 0, &mut |_, paper| draw(&mut Canvas::on_paper(paper), &mut engine));
    let (w, h) = (usize::from(w), usize::from(h));
    assert_eq!((w, h), (gw, gh));
    if let Some(folder) = std::env::var_os("OFFSED_SHOTS") {
        let save = |end: &str, rgb: Vec<u8>| image::RgbImage::from_raw(w as u32, h as u32, rgb).unwrap().save(std::path::Path::new(&folder).join(format!("{name}-{end}.png"))).unwrap();
        save("dots", ours.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect());
        save("gdi", theirs.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]).collect());
    }
    let mut worst = 0.0f64;
    for y in (0..h - 9).step_by(10) {
        for x in (0..w - 9).step_by(10) {
            let mean = |of: &dyn Fn(usize) -> [u8; 3]| {
                let mut sum = [0.0; 3];
                for j in y..y + 10 {
                    for i in x..x + 10 {
                        let c = of((j * w + i) * 4);
                        (0..3).for_each(|k| sum[k] += f64::from(c[k]) / 100.0);
                    }
                }
                sum
            };
            let a = mean(&|i| [ours[i], ours[i + 1], ours[i + 2]]);
            let b = mean(&|i| [theirs[i + 2], theirs[i + 1], theirs[i]]);
            worst = (0..3).map(|k| (a[k] - b[k]).abs()).fold(worst, f64::max);
        }
    }
    worst
}

#[test]
fn letters_are_the_same() {
    for family in ["Arial", "Calibri", "Times New Roman", "SimSun", "Microsoft YaHei", "Segoe UI", "nothing of that name"] {
        for (bold, italic) in [(false, false), (true, false), (false, true)] {
            let worst = difference(&format!("letters-{family}-{bold}-{italic}"), |canvas, engine| {
                for (i, size) in [9.0, 12.0, 20.0, 36.0].into_iter().enumerate() {
                    let look = Look { bold, italic, ..Look::new(family, size, Ink::BLACK) };
                    engine.line("Total 1,234.50 fiÄß 你好世界", &look).draw(canvas, pos2(10.0, 10.0 + 60.0 * i as f32));
                }
            });
            // (the letters of Windows are drawn a little lighter or darker)
            assert!(worst < 110.0, "{family} bold {bold} italic {italic}: {worst}");
        }
    }
}

#[test]
fn shapes_and_pictures_are_the_same() {
    let rgba: Vec<u8> = (0..64 * 64).flat_map(|i| [(i % 64 * 4) as u8, (i / 64 * 4) as u8, 128, 255]).collect();
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_raw(64, 64, rgba).unwrap().write_to(&mut png, image::ImageFormat::Png).unwrap();
    let picture = offsed_app::canvas::Picture::decode(png.get_ref()).unwrap();
    let worst = difference("shapes", |canvas, _| {
        canvas.fill(Rect::from_min_size(pos2(20.0, 20.0), vec2(100.0, 50.0)), Ink::rgb(0x336699));
        canvas.line(pos2(20.0, 90.0), pos2(180.0, 90.0), 1.0, Ink::BLACK);
        canvas.line(pos2(20.0, 100.0), pos2(180.0, 140.0), 2.0, Ink::rgb(0xcc0000));
        canvas.clip(Rect::from_min_size(pos2(200.0, 20.0), vec2(60.0, 60.0)), |canvas| canvas.fill(Rect::from_min_size(pos2(180.0, 0.0), vec2(50.0, 50.0)), Ink::rgb(0x22aa44)));
        canvas.image(Rect::from_min_size(pos2(200.0, 120.0), vec2(120.0, 90.0)), &picture);
        // half clear, over something else: the whole page is painted as a picture
        canvas.fill(Rect::from_min_size(pos2(60.0, 200.0), vec2(80.0, 60.0)), Ink::rgb(0xffcc00));
        canvas.fill(Rect::from_min_size(pos2(100.0, 220.0), vec2(80.0, 60.0)), Ink::rgb(0x0000ff).alpha(120));
    });
    assert!(worst < 60.0, "{worst}");
}

#[test]
fn a_real_printer_takes_it() {
    let file = std::env::temp_dir().join(format!("offsed-print-{}.pdf", std::process::id()));
    let mut engine = TextEngine::default();
    let sheets = [vec2(595.3, 841.9), vec2(841.9, 595.3)];
    let printed = gdi::print_to_file("Microsoft Print to PDF", &file, "Test", &sheets, &mut |number, paper| {
        let look = Look::new("Arial", 20.0, Ink::BLACK);
        engine.line(&format!("Sheet {number} 你好"), &look).draw(&mut Canvas::on_paper(paper), pos2(72.0, 72.0));
    });
    // (not every Windows has it)
    let Some(printed) = printed else { return println!("no printer for files here") };
    assert_eq!(printed, Ok(true));
    // the file is written by another program, a little later
    let done = |bytes: &[u8]| bytes.starts_with(b"%PDF") && bytes.windows(5).rev().take(64).any(|w| w == b"%%EOF");
    for _ in 0..200 {
        if std::fs::read(&file).is_ok_and(|b| done(&b)) {
            let _ = std::fs::remove_file(&file);
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    panic!("there is no complete file: {:?}", std::fs::metadata(&file));
}
