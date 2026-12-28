//! How long things take in a workbook: `sheet_speed <file>`
use offsed_app::driver::Driver;
use std::time::Instant;

fn main() {
    let path = std::path::PathBuf::from(std::env::args().nth(1).expect("a file"));
    let mut d = Driver::new(1300, 900);
    let t = Instant::now();
    d.shell.app.start(Some(path));
    d.frame();
    println!("open and first picture  {:?}", t.elapsed());
    d.settle();
    let mut time = |what: &str, n: u32, act: &mut dyn FnMut(&mut Driver)| {
        let t = Instant::now();
        for _ in 0..n {
            act(&mut d);
        }
        println!("{what:<24}{:?}", t.elapsed() / n);
    };
    time("the same picture", 20, &mut |d| {
        d.frame();
    });
    time("an arrow key", 10, &mut |d| {
        d.key("ArrowDown");
    });
    time("a turn of the wheel", 10, &mut |d| {
        d.move_to([500.0, 500.0]).wheel(0.0, -300.0);
    });
    time("Ctrl+End, Ctrl+Home", 3, &mut |d| {
        d.key("Ctrl+End").key("Ctrl+Home");
    });
    d.click_on("D3");
    let mut time = |what: &str, act: &mut dyn FnMut(&mut Driver)| {
        let t = Instant::now();
        act(&mut d);
        println!("{what:<24}{:?}", t.elapsed());
    };
    time("typing a number", &mut |d| {
        d.text("123").key("Enter");
    });
    time("undo", &mut |d| {
        d.key("Ctrl+Z");
    });
    time("sorting", &mut |d| {
        d.press("Sort A to Z");
        d.press("Sort A to Z");
    });
    time("filter on", &mut |d| {
        d.key("Ctrl+Shift+L").settle();
    });
    time("building the file", &mut |d| {
        println!("{} bytes", d.shell.app.doc.as_mut().unwrap().build("xlsx").unwrap().bytes.len());
    });
}
