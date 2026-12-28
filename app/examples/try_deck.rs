//! Goes through what one does with slides, and takes pictures.
use offsed_app::driver::Driver;
use offsed_app::i18n;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let folder = &args[1];
    let mut d = Driver::new(1180, 800);
    i18n::set_chinese(true);
    d.shell.app.start(Some(args[2].clone().into()));
    d.shot(&format!("{folder}/d1.png"));
    d.double_click(640.0, 300.0);
    d.shot(&format!("{folder}/d2.png"));
    d.text("新的 text ").key("Enter").text("第二行");
    d.shot(&format!("{folder}/d3.png"));
    d.key("Escape");
    d.drag([640.0, 300.0], [700.0, 340.0]);
    d.shot(&format!("{folder}/d4.png"));
    d.key("Ctrl+Z").key("Escape").key("PageDown");
    d.shot(&format!("{folder}/d5.png"));
    d.key("PageDown");
    d.shot(&format!("{folder}/d6.png"));
    d.key("F5");
    d.shot(&format!("{folder}/d7.png"));
}
