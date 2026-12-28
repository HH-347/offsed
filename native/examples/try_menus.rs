//! Opens the menus and dialogs of the spreadsheet, and takes pictures of them.
use offsed_app::driver::Driver;

fn main() {
    let out = std::env::args().nth(1).expect("a folder");
    let file = std::env::args().nth(2).expect("a file");
    let at = |n: &str| format!("{out}/{n}.png");
    let mut d = Driver::new(1180, 800);
    offsed_app::i18n::set_chinese(true);
    d.shell.app.start(Some(file.into()));
    d.settle();
    d.click(299.0, 138.0).shot(&at("m filter"));
    d.key("Escape").settle();
    d.drag([60.0, 160.0], [340.0, 260.0]);
    d.click(425.0, 54.0).shot(&at("m color"));
    d.key("Escape").settle();
    d.click(490.0, 54.0).shot(&at("m borders"));
    d.key("Escape").settle();
    d.click(203.0, 54.0).shot(&at("m fonts"));
    d.key("Escape").settle();
    d.click(815.0, 54.0).shot(&at("m formats"));
    d.key("Escape").settle();
    d.click(160.0, 785.0).right_click(160.0, 785.0).shot(&at("m tab"));
    d.key("Escape").settle();
    d.double_click(160.0, 785.0).shot(&at("m rename"));
    d.key("Escape").settle();
    d.key("Ctrl+K").shot(&at("m link"));
    d.key("Escape").settle();
    d.key("Ctrl+F").text("em").shot(&at("m find"));
    d.dark = true;
    d.shot(&at("m dark"));
}
