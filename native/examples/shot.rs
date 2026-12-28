//! Takes a picture of the home screen, or of a file: `shot out.png [file] [WxH] [scale]`
use offsed_app::driver::Driver;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut size = (1180, 800);
    let mut scale = 1.0;
    let mut file = None;
    for a in &args[1..] {
        if let Some((w, h)) = a.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))) {
            size = (w, h);
        } else if let Ok(s) = a.parse::<f32>() {
            scale = s;
        } else {
            file = Some(a.clone());
        }
    }
    let mut d = Driver::new(size.0, size.1);
    d.scale = scale;
    d.dark = std::env::var_os("DARK").is_some();
    if let Some(l) = std::env::var_os("LANGUAGE_ZH") {
        offsed_app::i18n::set_chinese(l == "1");
    }
    d.shell.app.start(file.map(Into::into));
    let t = std::time::Instant::now();
    d.frame();
    let first = t.elapsed();
    let t = std::time::Instant::now();
    d.shot(&args[0]);
    println!("first frame {first:?}, then {:?} each", t.elapsed() / 5);
}
