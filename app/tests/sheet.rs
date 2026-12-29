//! What one does with a workbook, through the window: click, type, save, open again.

use offsed_app::driver::Driver;
use offsed_app::host::{Clip, Kind};
use offsed_app::i18n;
use offsed_app::sheet::Workbook;
use std::path::PathBuf;

fn folder(name: &str) -> PathBuf {
    let f = std::env::temp_dir().join(format!("offsed-sheet-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&f);
    std::fs::create_dir_all(&f).unwrap();
    f
}
fn driver() -> Driver {
    i18n::set_chinese(false);
    let d = Driver::new(1300, 900);
    i18n::set_chinese(false);
    d
}
fn blank() -> Driver {
    let mut d = driver();
    d.shell.app.start(None);
    d.shell.app.request(offsed_app::app::Action::New(Kind::Sheet));
    d.settle();
    d
}
/// A workbook with these cells, line by line
fn with(rows: &[&str]) -> Driver {
    let mut d = blank();
    d.computer.borrow_mut().clip = Clip { text: rows.join("\n"), ..Clip::default() };
    d.key("Ctrl+V").settle();
    d
}
fn open(name: &str, file: &str, bytes: &[u8]) -> (Driver, PathBuf) {
    let path = folder(name).join(file);
    std::fs::write(&path, bytes).unwrap();
    let mut d = driver();
    d.shell.app.start(Some(path.clone()));
    d.settle();
    assert!(d.shell.app.doc.is_some(), "{:?}", d.shell.app.notes.last());
    (d, path)
}
/// What is in the file that would be saved
fn saved(d: &mut Driver) -> Workbook {
    let bytes = d.shell.app.doc.as_mut().unwrap().build("xlsx").unwrap().bytes;
    Workbook::open(bytes, "x.xlsx").unwrap()
}
fn at(cell: &str) -> (i32, i32) {
    offsed_app::sheet::grid::parse_cell(cell).unwrap()
}
/// What some cells show, once saved and opened again
fn shown(d: &mut Driver, cells: &str) -> Vec<String> {
    let b = saved(d);
    cells.split(' ').map(|c| b.m.get_formatted_cell_value(0, at(c).0, at(c).1).unwrap()).collect()
}
fn formula(d: &mut Driver, cell: &str) -> String {
    saved(d).m.get_cell_content(0, at(cell).0, at(cell).1).unwrap()
}
fn column(d: &mut Driver, name: &str, rows: i32) -> String {
    let b = saved(d);
    (1..=rows).map(|r| b.m.get_formatted_cell_value(0, r, at(&format!("{name}1")).1).unwrap()).collect::<Vec<_>>().join(" ")
}
fn select(d: &mut Driver, from: &str, to: &str) {
    let (a, b) = (d.place(from).center(), d.place(to).center());
    d.drag([a.x, a.y], [b.x, b.y]);
}
fn double(d: &mut Driver, cell: &str) {
    let c = d.place(cell).center();
    d.double_click(c.x, c.y);
}
fn right(d: &mut Driver, cell: &str) {
    let c = d.place(cell).center();
    d.right_click(c.x, c.y);
}

#[test]
fn typing_goes_into_cells() {
    let mut d = blank();
    d.text("12").key("Enter").text("30").key("Enter").text("=SUM(A1:A2)").key("Enter").settle();
    assert_eq!(shown(&mut d, "A1 A2 A3"), ["12", "30", "42"]);
    assert_eq!(formula(&mut d, "A3"), "=SUM(A1:A2)");
    // Tab goes right, Enter then back under the first one
    d.text("x").key("Tab").text("y").key("Tab").text("z").key("Enter").text("under x").key("Enter").settle();
    assert_eq!(shown(&mut d, "A4 B4 C4 A5"), ["x", "y", "z", "under x"]);
    // into what is there
    d.click_on("A1");
    d.key("F2").text("5").key("Enter").settle();
    double(&mut d, "A2");
    d.key("Backspace").text("1").key("Enter").settle();
    assert_eq!(shown(&mut d, "A1 A2 A3"), ["125", "31", "156"]);
    // Escape leaves it as it was
    d.click_on("A1");
    d.text("9").key("Escape").settle();
    assert_eq!(shown(&mut d, "A1"), ["125"]);
    d.key("Delete").settle();
    assert_eq!(shown(&mut d, "A1 A3"), ["", "31"]);
    d.key("Ctrl+Z").settle();
    assert_eq!(shown(&mut d, "A1 A3"), ["125", "156"]);
    d.key("Ctrl+Y").settle();
    assert_eq!(shown(&mut d, "A1 A3"), ["", "31"]);
}

#[test]
fn chinese_is_typed_at_once() {
    let mut d = blank();
    use egui::{Event, ImeEvent};
    d.broken_off = 0;
    d.event(Event::Ime(ImeEvent::Preedit { text: "n".into(), active_range_chars: None })).frame().frame();
    d.event(Event::Ime(ImeEvent::Preedit { text: "nihao".into(), active_range_chars: None })).frame();
    d.event(Event::Ime(ImeEvent::Commit("你好".into()))).frame().frame();
    assert_eq!(d.broken_off, 0);
    d.key("Enter").settle();
    assert_eq!(shown(&mut d, "A1 A2"), ["你好", ""]);
    // and several characters that come at once without one
    d.event(Event::Text("世界".into())).frame();
    d.key("Enter").settle();
    assert_eq!(shown(&mut d, "A2"), ["世界"]);
}

#[test]
fn formulas_take_cells_that_are_clicked() {
    let mut d = with(&["1\t10", "2\t20", "3\t30"]);
    d.click_on("D1");
    d.text("=sum(");
    select(&mut d, "A1", "B3");
    d.text(")").key("Enter").settle();
    assert_eq!((formula(&mut d, "D1"), shown(&mut d, "D1")), ("=SUM(A1:B3)".into(), vec!["66".to_string()]));
    // arrows, and F4 for a fixed one
    d.text("=").key("ArrowLeft").key("ArrowLeft").key("F4").text("*2").key("Enter").settle();
    assert_eq!((formula(&mut d, "D2"), shown(&mut d, "D2")), ("=$B$2*2".into(), vec!["40".to_string()]));
    // the names of functions are offered
    d.text("=aver").key("Tab").settle();
    select(&mut d, "A1", "A3");
    d.key("Enter").settle();
    assert_eq!((formula(&mut d, "D3"), shown(&mut d, "D3")), ("=AVERAGE(A1:A3)".into(), vec!["2".to_string()]));
    // Alt+= sums what is above
    d.click_on("B4");
    d.key("Alt+Equals").key("Enter").settle();
    assert_eq!(formula(&mut d, "B4"), "=SUM(B1:B3)");
}

#[test]
fn formats() {
    let mut d = with(&["Name\tPrice", "Tea\t3.5", "Milk\t12"]);
    select(&mut d, "A1", "B1");
    d.key("Ctrl+B").settle();
    d.press("Centre");
    select(&mut d, "B2", "B3");
    d.press("More decimals");
    d.press("More decimals");
    let b = saved(&mut d);
    let style = |cell: &str| b.m.get_cell_style(0, at(cell).0, at(cell).1).unwrap();
    assert!(style("A1").font.b && style("B1").font.b && !style("A2").font.b);
    assert_eq!(b.m.get_formatted_cell_value(0, 2, 2).unwrap(), "3.50");
    assert_eq!(b.m.get_formatted_cell_value(0, 3, 2).unwrap(), "12.00");
    // borders and merged cells
    select(&mut d, "A1", "B3");
    d.press("Borders");
    d.press("All borders");
    select(&mut d, "A5", "B6");
    d.press("Merge cells");
    d.text("wide").key("Enter").settle();
    let b = saved(&mut d);
    let style = |cell: &str| b.m.get_cell_style(0, at(cell).0, at(cell).1).unwrap();
    assert!(style("A2").border.top.is_some() && style("B3").border.right.is_some());
    let m = &b.m.get_merged_cells(0).unwrap()[0];
    assert_eq!((m.row, m.column, m.width, m.height), (5, 1, 2, 2));
    assert_eq!(b.m.get_formatted_cell_value(0, 5, 1).unwrap(), "wide");
    // the number format of the first cell for others
    d.click_on("B2");
    d.press("Copy the formatting");
    select(&mut d, "D1", "D2");
    d.click_on("D1");
    d.text("7").key("Enter").settle();
    assert_eq!(shown(&mut d, "D1"), ["7.00"]);
}

#[test]
fn sizes_of_columns_and_rows() {
    let mut d = with(&["a very long text that does not fit\tb", "c\td"]);
    let wide = d.place("A1").width();
    let head = d.place("A:");
    // by its edge
    d.drag([head.max.x, head.center().y], [head.max.x + 50.0, head.center().y]);
    assert_eq!(d.place("A1").width(), wide + 50.0);
    let head = d.place("A:");
    d.double_click(head.max.x, head.center().y);
    let fitted = d.place("A1").width();
    assert!(fitted > 150.0 && fitted < 400.0, "{fitted}");
    let row = d.place("2:");
    d.drag([row.center().x, row.max.y], [row.center().x, row.max.y + 30.0]);
    assert_eq!(d.place("A2").height(), row.height() + 30.0);
    // the same after saving
    let bytes = d.shell.app.doc.as_mut().unwrap().build("xlsx").unwrap().bytes;
    let (mut e, _) = open("sizes", "x.xlsx", &bytes);
    assert_eq!((e.place("A1").width(), e.place("A2").height()), (fitted, row.height() + 30.0));
    // hidden, and shown again
    let b = d.place("B:").center();
    d.click(b.x, b.y);
    d.key("Ctrl+0").settle();
    assert_eq!(d.place("C1").min.x, d.place("A1").max.x);
    let (a, c) = (d.place("A:").center(), d.place("C:").center());
    d.drag([a.x, a.y], [c.x, c.y]);
    d.right_click(a.x, a.y);
    d.press("Unhide columns");
    assert!(d.place("C1").min.x > d.place("A1").max.x);
}

#[test]
fn copy_and_paste() {
    let mut d = with(&["1\t=A1*2", "2", "3"]);
    // formulas move along
    d.click_on("B1");
    d.key("Ctrl+C").settle();
    assert_eq!(d.computer.borrow().clip.text.trim_end(), "2");
    assert!(d.computer.borrow().clip.html.contains("<td>2</td>"));
    select(&mut d, "B2", "B3");
    d.key("Ctrl+V").settle();
    assert_eq!((formula(&mut d, "B3"), shown(&mut d, "B1 B2 B3")), ("=A3*2".into(), vec!["2".to_string(), "4".into(), "6".into()]));
    // only what they show
    d.click_on("B3");
    d.key("Ctrl+C").settle();
    right(&mut d, "D1");
    d.press("Paste values only");
    assert_eq!((formula(&mut d, "D1"), shown(&mut d, "D1")), ("6".into(), vec!["6".to_string()]));
    // cut
    select(&mut d, "A1", "A3");
    d.key("Ctrl+X").settle();
    d.click_on("F5");
    d.key("Ctrl+V").settle();
    assert_eq!(shown(&mut d, "A1 F5 F6 F7 B3"), ["", "1", "2", "3", "6"]);
    assert_eq!(formula(&mut d, "B3"), "=F7*2");
    // from another program: lines with tabs, and a cell with a line break in it
    d.computer.borrow_mut().clip = Clip { text: "x\t\"two\nlines\"\r\ny\t5%\r\n".into(), ..Clip::default() };
    d.click_on("A10");
    d.key("Ctrl+V").settle();
    assert_eq!(shown(&mut d, "A10 B10 A11 B11"), ["x", "two\nlines", "y", "5%"]);
}

#[test]
fn a_copy_is_exact() {
    let mut d = with(&["\tB\tC", "a\t5\" pipe\t"]);
    // empty places are not left out, and quotes are as they are
    select(&mut d, "A1", "C2");
    d.key("Ctrl+C").settle();
    assert_eq!(d.computer.borrow().clip.text, "\tB\tC\na\t5\" pipe\t");
    // it goes to the first of the cells that are selected, wherever that began
    select(&mut d, "F8", "E5");
    d.key("Ctrl+V").settle();
    assert_eq!(shown(&mut d, "E5 F5 G5 E6 F6 E7"), ["", "B", "C", "a", "5\" pipe", ""]);
    d.computer.borrow_mut().clip = Clip { text: "1\t2".into(), ..Clip::default() };
    select(&mut d, "F12", "E10");
    d.key("Ctrl+V").settle();
    assert_eq!(shown(&mut d, "E10 F10 E11"), ["1", "2", ""]);
    // where there is no room for all of it nothing changes
    d.key("Ctrl+ArrowRight").key("Ctrl+ArrowRight").key("Ctrl+V").settle();
    d.press("OK");
    assert_eq!(shown(&mut d, "XFD10"), [""]);
    // very many cells go as text only: other programs would take the table instead
    d.key("Ctrl+Home").settle();
    select(&mut d, "A1", "B1");
    d.key("Ctrl+C").settle();
    assert!(d.computer.borrow().clip.html.contains("<td>B</td>"));
    d.click_on("A1");
    d.key("Ctrl+ArrowDown").key("Ctrl+ArrowDown").text("end").key("Enter").key("Ctrl+Home").settle();
    d.click_on("A:");
    d.key("Ctrl+C").settle();
    let clip = d.computer.borrow().clip.clone();
    assert!(clip.html.is_empty() && clip.text.len() > 1_000_000 && clip.text.ends_with("\nend"));
}

#[test]
fn filling() {
    let mut d = with(&["1\tMon\t2027-01-30\tx", "2\tTue\t2027-01-31\ty"]);
    select(&mut d, "A1", "D2");
    let h = d.place("handle").center();
    let to = d.place("D5").center();
    d.drag([h.x, h.y], [to.x, to.y]);
    assert_eq!(shown(&mut d, "A5 C5 D5"), ["5", "2027-02-03", "x"]);
    // as far as the cells beside go
    d.click_on("E1");
    d.text("=A1*10").key("Enter").settle();
    d.click_on("E1");
    let h = d.place("handle").center();
    d.double_click(h.x, h.y);
    assert_eq!(column(&mut d, "E", 6), "10 20 30 40 50 ");
    // Ctrl+D
    d.click_on("F1");
    d.text("7").key("Enter").settle();
    select(&mut d, "F1", "F3");
    d.key("Ctrl+D").settle();
    assert_eq!(column(&mut d, "F", 4), "7 7 7 ");
    // whole columns only as far as there is something in the sheet
    d.click_on("G1");
    d.text("8").key("Enter").settle();
    d.click_on("G:");
    d.key("Ctrl+D").settle();
    d.click_on("A2");
    d.key("Ctrl+C").settle();
    d.click_on("H:");
    d.key("Ctrl+V").settle();
    assert_eq!((column(&mut d, "G", 6), column(&mut d, "H", 6)), ("8 8 8 8 8 ".into(), "2 2 2 2 2 ".into()));
}

#[test]
fn new_sheets_are_saved_even_if_nothing_is_in_them() {
    let mut d = with(&["1"]);
    let names = |bytes: Vec<u8>| Workbook::open(bytes, "x.xlsx").unwrap().m.get_worksheets_properties().into_iter().map(|s| s.name).collect::<Vec<_>>();
    d.press("New sheet").press("New sheet");
    let bytes = d.shell.app.doc.as_mut().unwrap().build("xlsx").unwrap().bytes;
    assert_eq!(names(bytes.clone()), ["Sheet1", "Sheet2", "Sheet3"]);
    // the way early versions left them
    let path = folder("empty").join("a.xlsx");
    std::fs::write(&path, &bytes).unwrap();
    let file = offsed::Package::open(&path).unwrap();
    let mut out = offsed::Bundle::new();
    for n in &file.names {
        let part = file.read(n).unwrap();
        out.add(n, if n.ends_with("sheet2.xml") { b"" } else { &part }).unwrap();
    }
    let (mut d, _) = open("empty", "b.xlsx", &out.finish().unwrap());
    d.key("Ctrl+B").settle();
    let bytes = d.shell.app.doc.as_mut().unwrap().build("xlsx").unwrap().bytes;
    std::fs::write(&path, &bytes).unwrap();
    let file = offsed::Package::open(&path).unwrap();
    let empty: Vec<_> = file.names.iter().filter(|n| !n.ends_with('/') && file.read(n).unwrap().is_empty()).collect();
    assert!(empty.is_empty(), "{empty:?}");
    assert_eq!(names(bytes), ["Sheet1", "Sheet2", "Sheet3"]);
}

#[test]
fn the_whole_sheet_at_once() {
    let mut d = with(&["1\ta", "2\tb"]);
    let corner = |d: &mut Driver| {
        let (a, b) = (d.place("A:"), d.place("1:"));
        d.click(b.center().x, a.center().y);
    };
    let bold = |d: &mut Driver, cell: &str| saved(d).m.get_cell_style(0, at(cell).0, at(cell).1).unwrap().font.b;
    corner(&mut d);
    d.key("Ctrl+B").settle();
    assert!(bold(&mut d, "A1") && bold(&mut d, "Z99"));
    d.key("Delete").settle();
    assert_eq!((shown(&mut d, "A1 B2"), bold(&mut d, "B2")), (vec![String::new(); 2], true));
    d.key("Ctrl+Z").settle();
    assert_eq!(shown(&mut d, "A1 B2"), ["1", "b"]);
    corner(&mut d);
    d.press("Clear the formatting");
    assert!(!bold(&mut d, "A1") && !bold(&mut d, "Z99"));
    // from a cell to the end of the column: nobody wants a million of them
    d.click_on("C5");
    d.key("Ctrl+Shift+ArrowDown").key("Ctrl+B").settle();
    assert!(bold(&mut d, "C5") && bold(&mut d, "C500") && !bold(&mut d, "C4"));
    assert!(d.shell.app.doc.as_mut().unwrap().build("xlsx").unwrap().bytes.len() < 100_000);
    // wrapping makes rows higher, and is taken back in one go
    d.key("Ctrl+Home").settle();
    d.text("a text that is far too long for its cell").key("Enter").settle();
    d.click_on("A1");
    d.press("Wrap text").key("Ctrl+Z").settle();
    assert!(!saved(&mut d).m.get_cell_style(0, 1, 1).unwrap().alignment.is_some_and(|a| a.wrap_text));
}

#[test]
fn rows_and_columns() {
    let mut d = with(&["1\ta", "2\tb", "3\tc", "=SUM(A1:A3)"]);
    let r = d.place("2:").center();
    d.click(r.x, r.y);
    d.key("Ctrl+Plus").settle();
    assert_eq!((column(&mut d, "A", 5), formula(&mut d, "A5")), ("1  2 3 6".into(), "=SUM(A1:A4)".into()));
    d.key("Ctrl+Minus").settle();
    assert_eq!((column(&mut d, "A", 4), formula(&mut d, "A4")), ("1 2 3 6".into(), "=SUM(A1:A3)".into()));
    right(&mut d, "A1");
    d.press("Insert a column");
    assert_eq!(shown(&mut d, "A1 B1 C1 B4"), ["", "1", "a", "6"]);
    right(&mut d, "A1");
    d.press("Delete columns");
    assert_eq!(shown(&mut d, "A1 B1 A4"), ["1", "a", "6"]);
}

const PEOPLE: [&str; 6] = ["Name\tAge\tCity", "Bob\t41\tRome", "Ann\t9\tOslo", "Cid\t100\tRome", "Dan\t\tBern", "Eve\t23\tOslo"];

#[test]
fn sorting() {
    let mut d = with(&PEOPLE);
    d.click_on("B3");
    d.press("Sort A to Z");
    d.press("Sort A to Z");
    assert_eq!((column(&mut d, "A", 6), column(&mut d, "B", 6)), ("Name Ann Eve Bob Cid Dan".into(), "Age 9 23 41 100 ".into()));
    d.click_on("A2");
    d.press("Sort A to Z");
    d.press("Sort Z to A");
    assert_eq!(column(&mut d, "A", 6), "Name Eve Dan Cid Bob Ann");
    d.key("Ctrl+Z").key("Ctrl+Z").settle();
    assert_eq!(column(&mut d, "A", 6), "Name Bob Ann Cid Dan Eve");
}

#[test]
fn filters() {
    let mut d = with(&PEOPLE);
    d.click_on("A1");
    d.key("Ctrl+Shift+L").settle();
    d.press("Filter C");
    d.press("Rome");
    d.press("OK");
    let hidden = |d: &mut Driver| {
        let b = saved(d);
        (1..=6).filter(|r| b.m.get_row_height(0, *r).unwrap() == 0.0).collect::<Vec<_>>()
    };
    assert_eq!(hidden(&mut d), [2, 4]);
    // what is looked for
    d.press("Filter C");
    d.text("os");
    d.settle().press("OK");
    assert_eq!(hidden(&mut d), [2, 4, 5]);
    // a new line at the end, and sorting while some are hidden
    d.press("Filter A");
    d.press("Sort Z to A");
    assert_eq!(column(&mut d, "A", 6), "Name Bob Eve Cid Dan Ann");
    d.press("Filter C");
    d.press("Clear this column's filter");
    assert_eq!(hidden(&mut d), Vec::<i32>::new());
    d.key("Ctrl+Shift+L").settle();
    assert!(saved(&mut d).m.get_filters(0).unwrap().is_empty());
}

#[test]
fn finding_and_replacing() {
    let mut d = with(&["cat\tdog", "Cat\tcatalogue", "=\"cat\"&1\tx"]);
    d.key("Ctrl+F").settle();
    d.text("cat").settle();
    d.key("Enter").settle();
    d.key("Escape").settle();
    d.text("found").key("Enter").settle();
    // (the search began at A1 and went on to the next one)
    assert_eq!(shown(&mut d, "A1 A2"), ["cat", "found"]);
    d.key("Ctrl+H").settle();
    d.text("cat").key("Tab").settle();
    d.text("cow").settle();
    d.press("Replace all");
    assert_eq!(shown(&mut d, "A1 A2 B2"), ["cow", "found", "cowalogue"]);
    d.key("Escape").key("Ctrl+Z").settle();
    assert_eq!(shown(&mut d, "A1 B2"), ["cat", "catalogue"]);
}

#[test]
fn several_sheets() {
    let mut d = with(&["5"]);
    d.press("New sheet");
    d.text("=Sheet1!A1+1").key("Enter").settle();
    let c = d.place_named("Sheet2").center();
    d.double_click(c.x, c.y);
    d.text("Extra").key("Enter").settle();
    let b = saved(&mut d);
    let names = |b: &Workbook| b.m.get_worksheets_properties().iter().map(|s| s.name.clone()).collect::<Vec<_>>();
    assert_eq!(names(&b), ["Sheet1", "Extra"]);
    assert_eq!(b.m.get_formatted_cell_value(1, 1, 1).unwrap(), "6");
    // a formula with cells of another sheet, by clicking
    d.press("Sheet1");
    d.click_on("B1");
    d.text("=");
    d.press("Extra");
    d.click_on("A1");
    d.text("*2").key("Enter").settle();
    assert_eq!((formula(&mut d, "B1"), shown(&mut d, "B1")), ("=Extra!A1*2".into(), vec!["12".to_string()]));
    let c = d.place_named("Extra").center();
    d.right_click(c.x, c.y);
    d.press("Delete the sheet");
    d.press("Delete the sheet");
    assert_eq!(names(&saved(&mut d)), ["Sheet1"]);
    d.key("Ctrl+Z").settle();
    assert_eq!(names(&saved(&mut d)), ["Sheet1", "Extra"]);
}

#[test]
fn frozen_rows_stay() {
    let rows: Vec<String> = (1..=200).map(|i| format!("{i}\tb{i}")).collect();
    let mut d = with(&rows.iter().map(String::as_str).collect::<Vec<_>>());
    d.key("Ctrl+Home").settle();
    d.press("Freeze panes");
    d.press("Freeze the first row");
    let first = d.place("A1");
    d.move_to([500.0, 500.0]).wheel(0.0, -900.0);
    d.settle().settle();
    assert_eq!(d.place("A1"), first);
    assert!(d.place("A60").min.y < 900.0);
    let b = saved(&mut d);
    assert_eq!((b.m.get_frozen_rows_count(0).unwrap(), b.m.get_frozen_columns_count(0).unwrap()), (1, 0));
    // Ctrl+End, and back
    d.key("Ctrl+End").settle();
    d.text("last").key("Enter").settle();
    assert_eq!(shown(&mut d, "B200"), ["last"]);
}

#[test]
fn links() {
    let mut d = with(&["offsed"]);
    d.key("Ctrl+K").settle();
    d.text("example.com");
    d.press("Insert");
    let b = saved(&mut d);
    assert!(matches!(b.m.get_cell_link(0, 1, 1).unwrap(), Some(ironcalc_base::types::Link::External { target, .. }) if target == "https://example.com"));
    right(&mut d, "A1");
    d.press("Open the link");
    assert_eq!(d.computer.borrow().links, ["https://example.com"]);
}

#[test]
fn text_files() {
    let (mut d, path) = open("csv", "list.csv", "名字;金额\r\n小明;1,5\r\n小红;007\r\n".as_bytes());
    assert_eq!(shown(&mut d, "A1 B1 A3 B3"), ["名字", "金额", "小红", "007"]);
    d.click_on("A4");
    d.text("小刚").key("Tab").text("3").key("Enter").settle();
    d.key("Ctrl+S").settle();
    assert_eq!(String::from_utf8(std::fs::read(&path).unwrap()).unwrap().trim_start_matches('\u{feff}'), "名字;金额\r\n小明;1,5\r\n小红;007\r\n小刚;3\r\n");
    assert!(!d.shell.app.doc.as_ref().unwrap().dirty());
    // what is new is as wide as the rest, what was there is as it was
    let (mut d, path) = open("csv", "few.csv", b"a,b,c\nd\n,,\n\"e\",3.10\n");
    d.click_on("A6");
    d.text("x").key("Enter").settle();
    d.key("Ctrl+S").settle();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "a,b,c\nd\n,,\ne,3.10\n,,\nx,,\n");
}

#[test]
fn a_file_is_saved_and_the_rest_of_it_kept() {
    let bytes = std::fs::read(format!("{}/../examples/budget.xlsx", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let (mut d, path) = open("save", "budget.xlsx", &bytes);
    assert!(!d.shell.app.doc.as_ref().unwrap().dirty());
    d.click_on("B2");
    d.text("2000").settle();
    // half typed: saving takes it along
    d.key("Ctrl+S").settle();
    assert!(!d.shell.app.doc.as_ref().unwrap().dirty());
    let b = Workbook::open(std::fs::read(&path).unwrap(), "budget.xlsx").unwrap();
    assert_eq!(b.m.get_formatted_cell_value(0, 2, 2).unwrap(), "2000");
    assert_eq!(b.m.get_formatted_cell_value(0, 4, 2).unwrap(), "2300");
    // under another name
    let other = path.with_file_name("other.xlsx");
    d.computer.borrow_mut().save.push(other.clone());
    d.key("Ctrl+Shift+S").settle();
    assert!(other.exists());
}

#[test]
fn a_wrong_formula_is_not_lost() {
    let mut d = blank();
    d.text("=1+*").key("Enter").settle();
    assert_eq!(formula(&mut d, "A1"), "=1+*");
    d.key("ArrowUp").key("F2").key("Backspace").text("2").key("Enter").settle();
    assert_eq!(shown(&mut d, "A1"), ["3"]);
}

#[test]
fn rows_are_as_high_as_their_texts() {
    let mut d = with(&["one two three four five six seven", "b"]);
    let low = d.place("A2").height();
    d.click_on("A1");
    assert_eq!(d.place("A1").height(), low);
    d.press("Wrap text");
    let high = d.place("A1").height();
    assert!(high > 2.0 * low, "{high}");
    // nothing of that is in the file: whoever opens it works it out again
    let b = saved(&mut d);
    assert_eq!(b.m.get_row_height(0, 1).unwrap(), b.m.get_row_height(0, 2).unwrap());
    // a wider column needs fewer lines
    let head = d.place("A:");
    d.drag([head.max.x, head.center().y], [head.max.x + 300.0, head.center().y]);
    assert_eq!(d.place("A1").height(), low);
    // a height of its own stays
    let row = d.place("1:");
    d.drag([row.center().x, row.max.y], [row.center().x, row.max.y + 30.0]);
    d.click_on("A1");
    assert_eq!(d.place("A1").height(), low + 30.0);
    let row = d.place("1:");
    d.double_click(row.center().x, row.max.y);
    assert_eq!(d.place("A1").height(), low);
}

/// A list of which only the lines of Rome are seen
fn only_rome() -> Driver {
    let mut d = with(&["Name\tCity\tAge", "Ann\tOslo\t1", "Bob\tRome\t2", "Cid\tOslo\t3", "Dan\tRome\t4"]);
    d.click_on("A1");
    d.key("Ctrl+Shift+L").settle();
    d.press("Filter B").press("Oslo").press("OK");
    d
}

#[test]
fn what_a_filter_hides_stays_as_it_is() {
    let all = "Name Ann Bob Cid Dan ";
    let mut d = only_rome();
    // copied without the hidden ones, and pasted next to each other
    select(&mut d, "A3", "C5");
    d.key("Ctrl+C").settle();
    assert_eq!(d.computer.borrow().clip.text, "Bob\tRome\t2\nDan\tRome\t4");
    let html = d.computer.borrow().clip.html.clone();
    assert!(!html.contains("Cid") && html.contains("Dan"), "{html}");
    d.click_on("E10").key("Ctrl+V").settle();
    assert_eq!(shown(&mut d, "E10 E11 E12"), ["Bob", "Dan", ""]);
    d.key("Ctrl+Z").settle();
    // whole columns too
    d.click_on("A1").key("Ctrl+Space").key("Ctrl+C").settle();
    let clip = d.computer.borrow().clip.clone();
    assert!(clip.html.contains("Dan") && !clip.html.contains("Ann"), "{}", clip.html);
    // cleared
    select(&mut d, "A3", "C5");
    d.key("Delete").settle();
    assert_eq!(column(&mut d, "A", 5), "Name Ann  Cid ");
    d.key("Ctrl+Z").settle();
    assert_eq!(column(&mut d, "A", 6), all);
    // filled: only those that are seen, with the first one of them
    select(&mut d, "A3", "A5");
    d.key("Ctrl+D").settle();
    assert_eq!(column(&mut d, "A", 6), "Name Ann Bob Cid Bob ");
    d.key("Ctrl+Z").settle();
    // one thing into all of them
    d.click_on("C3").key("Ctrl+C").settle();
    select(&mut d, "A3", "A5");
    d.key("Ctrl+V").settle();
    assert_eq!(column(&mut d, "A", 6), "Name Ann 2 Cid 2 ");
    d.key("Ctrl+Z").settle();
    // and the lines themselves deleted
    let (from, to) = (d.place("A3").center(), d.place("A5").center());
    d.drag([14.0, from.y], [14.0, to.y]);
    d.right_click(14.0, from.y).press("Delete rows");
    assert_eq!(column(&mut d, "A", 5), "Name Ann Cid  ");
    d.key("Ctrl+Z").settle();
    assert_eq!(column(&mut d, "A", 6), all);
}

#[test]
fn columns_become_wide_enough_for_numbers() {
    let wide = |d: &mut Driver, c: i32| saved(d).m.get_column_width(0, c).unwrap();
    let mut d = blank();
    let usual = wide(&mut d, 1);
    d.click_on("A1").text("13800138000").key("Enter").settle();
    d.click_on("B1").text("2026-12-29").key("Enter").settle();
    d.click_on("C1").text("a text that is longer than that").key("Enter").settle();
    d.click_on("D1").text("0.123456789012").key("Enter").settle();
    assert!(wide(&mut d, 1) > usual && wide(&mut d, 2) > usual);
    assert_eq!((wide(&mut d, 3), wide(&mut d, 4)), (usual, usual));
    // in one step with what was typed
    d.key("Ctrl+Z").key("Ctrl+Z").key("Ctrl+Z").settle();
    assert_eq!((wide(&mut d, 2), shown(&mut d, "B1")), (usual, vec![String::new()]));
    // but not a column that was given a width
    let edge = |d: &mut Driver| {
        let a = d.place("B1");
        [a.max.x, a.min.y - 8.0]
    };
    let e = edge(&mut d);
    d.drag(e, [e[0] - 20.0, e[1]]);
    let narrow = wide(&mut d, 2);
    assert!(narrow < usual);
    d.click_on("B1").text("2026-12-29").key("Enter").settle();
    assert_eq!(wide(&mut d, 2), narrow);
    // pasted, filled and formatted ones too
    let mut d = with(&["2026-12-30\t5"]);
    assert!(wide(&mut d, 1) > usual);
    d.click_on("B1").text("12345678").key("Enter").settle();
    assert_eq!(wide(&mut d, 2), usual);
    d.click_on("B1").press("Currency").settle();
    assert!(wide(&mut d, 2) > usual);
}

#[test]
fn a_line_break_makes_two_lines() {
    let mut d = blank();
    d.click_on("B2").text("one").key("Alt+Enter").text("two").key("Enter").settle();
    let b = saved(&mut d);
    assert_eq!(b.m.get_cell_content(0, 2, 2).unwrap(), "one\ntwo");
    assert!(b.m.get_cell_style(0, 2, 2).unwrap().alignment.unwrap().wrap_text);
    // the row is as high as both, without having been given a height
    assert!(d.place("B2").height() > 1.7 * d.place("B3").height());
    assert_eq!(b.m.get_row_height(0, 2).unwrap(), ironcalc_base::DEFAULT_ROW_HEIGHT);
    // a click on it selects this cell, and none of those that were under the pointer before
    let c = d.place("B2");
    d.click(c.center().x, c.min.y + 3.0).settle();
    d.key("Ctrl+C").settle();
    assert_eq!(d.computer.borrow().clip.text.trim_matches('"').trim(), "one\ntwo");
}

#[test]
fn merging_asks_before_it_drops_anything() {
    let mut d = with(&["a\tb\tc", "1\t\t"]);
    select(&mut d, "A1", "C1");
    d.press("Merge cells").press("Cancel");
    assert_eq!(saved(&mut d).m.get_merged_cells(0).unwrap().len(), 0);
    d.press("Merge cells").key("Enter").settle();
    let b = saved(&mut d);
    assert_eq!(b.m.get_merged_cells(0).unwrap().len(), 1);
    assert_eq!(shown(&mut d, "A1 B1 C1 A2"), ["a", "", "", "1"]);
    // in one step
    d.key("Ctrl+Z").settle();
    assert_eq!(saved(&mut d).m.get_merged_cells(0).unwrap().len(), 0);
    assert_eq!(shown(&mut d, "A1 B1 C1 A2"), ["a", "b", "c", "1"]);
    // where nothing is lost it does not ask
    select(&mut d, "A2", "C2");
    d.press("Merge cells").settle();
    assert_eq!(saved(&mut d).m.get_merged_cells(0).unwrap().len(), 1);
}

#[test]
fn percentages_are_typed_as_such() {
    let mut d = blank();
    select(&mut d, "A1", "A3");
    d.press("Percent");
    d.text("15").key("Enter").text("2.5").key("Enter").text("7%").key("Enter").settle();
    assert_eq!(shown(&mut d, "A1 A2 A3"), ["15%", "3%", "7%"]);
    d.click_on("A2").key("F2").key("Backspace").key("Backspace").text("6").key("Enter").settle();
    assert_eq!(saved(&mut d).m.get_cell_content(0, 2, 1).unwrap(), "0.026");
}
