//! Takes a picture of every slide of a file.
use offsed_app::driver::Driver;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut d = Driver::new(1180, 740);
    d.shell.app.start(Some(args[2].clone().into()));
    d.settle();
    let n: usize = args.get(3).and_then(|n| n.parse().ok()).unwrap_or(1);
    for i in 0..n {
        let at = std::time::Instant::now();
        d.frame();
        let first = at.elapsed();
        let at = std::time::Instant::now();
        d.frame();
        println!("{} {:?} {:?}", i + 1, first, at.elapsed());
        d.shot(&format!("{}/s{}.png", args[1], i + 1));
        d.key("PageDown");
    }
}
