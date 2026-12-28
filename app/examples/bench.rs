//! How long everyday things take: `bench <docx> <xlsx> <pptx>`
use offsed_app::driver::Driver;
use std::time::Instant;

fn main() {
    let files: Vec<std::path::PathBuf> = std::env::args().skip(1).map(Into::into).collect();
    let t = Instant::now();
    let mut d = Driver::new(1280, 860);
    println!("{:<34}{:>9.1} ms", "start", t.elapsed().as_secs_f64() * 1e3);
    let time = |d: &mut Driver, what: &str, n: u32, act: &mut dyn FnMut(&mut Driver)| {
        let t = Instant::now();
        (0..n).for_each(|_| act(d));
        println!("{what:<34}{:>9.1} ms", t.elapsed().as_secs_f64() * 1e3 / f64::from(n));
    };
    time(&mut d, "home, first picture", 1, &mut |d| {
        d.shell.app.start(None);
        d.frame();
    });
    time(&mut d, "home, picture", 20, &mut |d| {
        d.frame();
    });
    for file in files {
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        println!("{name}");
        time(&mut d, "  open, first picture", 1, &mut |d| {
            d.shell.app.request(offsed_app::app::Action::Open(file.clone()));
            d.frame();
        });
        time(&mut d, "  the rest of it", 1, &mut |d| {
            d.settle();
        });
        time(&mut d, "  the same picture", 20, &mut |d| {
            d.frame();
        });
        time(&mut d, "  a turn of the wheel", 20, &mut |d| {
            d.move_to([640.0, 500.0]).wheel(0.0, -240.0);
        });
        let center = [640.0, 500.0];
        d.click(center[0], center[1]);
        time(&mut d, "  a letter", 10, &mut |d| {
            d.text("a");
        });
        d.key("Escape");
        time(&mut d, "  save", 1, &mut |d| {
            let end = name.rsplit('.').next().unwrap().to_string();
            d.shell.app.doc.as_mut().unwrap().build(&end).unwrap();
        });
        d.shell.app.doc.as_mut().unwrap().mark_saved();
    }
}
