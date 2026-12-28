//! How long things take in a long Word document: `word_speed <file>`
use offsed_app::driver::Driver;
use std::time::Instant;

fn main() {
    let file = std::env::args().nth(1).unwrap();
    let mut d = Driver::new(1200, 860);
    let time = |what: &str, d: &mut Driver, f: &mut dyn FnMut(&mut Driver)| {
        let t = Instant::now();
        f(d);
        println!("{what}: {:?}", t.elapsed());
    };
    time("open", &mut d, &mut |d| d.shell.app.start(Some(file.clone().into())));
    for i in 0..6 {
        time(&format!("frame {i}"), &mut d, &mut |d| drop(d.frame()));
    }
    let t = Instant::now();
    let mut n = 0;
    while t.elapsed().as_secs() < 60 {
        let one = Instant::now();
        d.frame();
        n += 1;
        if one.elapsed().as_millis() < 9 {
            break;
        }
    }
    println!("all laid out after {:?}, {n} frames", t.elapsed());
    d.click(600.0, 400.0);
    for i in 0..3 {
        time(&format!("a letter {i}"), &mut d, &mut |d| drop(d.text("x")));
    }
    time("Enter", &mut d, &mut |d| drop(d.key("Enter")));
    for i in 0..3 {
        time(&format!("a letter {i}"), &mut d, &mut |d| drop(d.text("y")));
    }
    time("scroll", &mut d, &mut |d| drop(d.wheel(0.0, -500.0)));
    time("end", &mut d, &mut |d| drop(d.key("Ctrl+End")));
    time("a letter", &mut d, &mut |d| drop(d.text("x")));
    time("a letter", &mut d, &mut |d| drop(d.text("x")));
    time("undo", &mut d, &mut |d| drop(d.key("Ctrl+Z")));
    time("everything bold", &mut d, &mut |d| drop(d.key("Ctrl+A").key("Ctrl+B")));
    d.settle();
    let t = Instant::now();
    let built = d.shell.app.doc.as_mut().unwrap().build("docx").unwrap();
    println!("save: {:?}, {} bytes", t.elapsed(), built.bytes.len());
}
