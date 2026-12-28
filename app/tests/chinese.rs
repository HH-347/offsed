//! The other language. It is the same for everything in a process, so this test has one of
//! its own.

use offsed_app::driver::Driver;
use offsed_app::i18n;

#[test]
fn speaks_chinese() {
    let mut d = Driver::new(1100, 1000);
    i18n::set_chinese(false);
    d.shell.app.start(None);
    d.settle();
    d.press("中文");
    assert!(i18n::chinese());
    d.press("新建 Word 文档");
    assert_eq!(d.shell.app.title(), "未命名.docx - offsed");
}
