//! Opens a Word file and takes a picture of it: `try_word <file> <picture> [width height scale]`
use offsed_app::driver::Driver;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let n = |i: usize, or: f64| args.get(i).and_then(|v| v.parse::<f64>().ok()).unwrap_or(or);
    let mut d = Driver::new(n(2, 1200.0) as usize, n(3, 860.0) as usize);
    d.scale = n(4, 1.0) as f32;
    offsed_app::i18n::set_chinese(args.get(5).is_none_or(|l| l != "en"));
    let t = std::time::Instant::now();
    d.shell.app.start(Some(args[0].clone().into()));
    d.frame();
    println!("first picture after {:?}", t.elapsed());
    d.settle();
    let t = std::time::Instant::now();
    for _ in 0..20 {
        d.frame();
    }
    println!("{:?} for each picture", t.elapsed() / 20);
    if let Some(m) = d.shell.app.notes.last() {
        println!("{m}");
    }
    for _ in 0..n(6, 0.0) as usize {
        d.move_to([500.0, 500.0]).wheel(0.0, -n(7, 600.0) as f32);
    }
    d.settle().shot(&args[1]);
}
