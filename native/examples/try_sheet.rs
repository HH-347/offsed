//! Goes through the spreadsheet with keys and mouse, and takes pictures on the way.
use offsed_app::driver::Driver;
use offsed_app::host::Kind;

fn main() {
    let out = std::env::args().nth(1).expect("a folder");
    let at = |n: &str| format!("{out}/{n}.png");
    let mut d = Driver::new(1180, 800);
    offsed_app::i18n::set_chinese(true);
    d.settle();
    d.shell.app.request(offsed_app::app::Action::New(Kind::Sheet));
    d.settle();
    // typing goes down with Enter and right with Tab, and back
    for row in [["项目", "一月", "二月", "合计"], ["房租", "3200", "3200", "=B2+C2"], ["水电", "245.5", "260", "=SUM(B3:C3)"]] {
        for (i, v) in row.iter().enumerate() {
            d.text(v).key(if i == 3 { "Enter" } else { "Tab" });
        }
    }
    d.shot(&at("typed"));
    // a formula with help, and cells picked with the mouse
    d.click(70.0, 198.0).text("=SU").shot(&at("functions"));
    d.key("Tab").shot(&at("arguments"));
    d.drag([130.0, 158.0], [200.0, 178.0]).shot(&at("reference"));
    d.text(")").key("Enter").shot(&at("result"));
    d.drag([60.0, 138.0], [250.0, 198.0]).shot(&at("selected"));
    d.right_click(150.0, 170.0).shot(&at("menu"));
    d.key("Escape");
    d.click(400.0, 300.0).double_click(400.0, 300.0).text("两行\u{a0}文字").key("Alt+Enter").text("第二行").shot(&at("two lines"));
    d.key("Escape").shot(&at("escaped"));
}
