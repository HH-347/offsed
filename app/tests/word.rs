//! What one does with a Word document, through the window: click, type, save, open again.

use offsed_app::driver::Driver;
use offsed_app::host::Clip;
use offsed_app::i18n;
use serde_json::{Value, json};
use std::path::PathBuf;

fn folder(name: &str) -> PathBuf {
    let f = std::env::temp_dir().join(format!("offsed-word-{name}-{}", std::process::id()));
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
    d.shell.app.request(offsed_app::app::Action::New(offsed_app::host::Kind::Word));
    d.settle();
    d
}
/// A document with these blocks, opened from a file
fn with(name: &str, blocks: Value) -> Driver {
    let mut file = offsed::docx::WordDoc::blank().unwrap();
    let path = folder(name).join("test.docx");
    std::fs::write(&path, file.save(&json!({"type": "doc", "content": blocks})).unwrap()).unwrap();
    let mut d = driver();
    d.shell.app.start(Some(path));
    d.settle();
    assert!(d.shell.app.doc.is_some(), "{:?}", d.shell.app.notes.last());
    d
}
fn p(text: &str) -> Value {
    json!({"type": "paragraph", "attrs": {}, "content": [{"type": "text", "text": text}]})
}
/// What is in the file that would be saved
fn saved(d: &mut Driver) -> Value {
    let bytes = d.shell.app.doc.as_mut().unwrap().build("docx").unwrap().bytes;
    offsed::docx::WordDoc::open(bytes).unwrap().model().unwrap()
}
fn text_of(blocks: &Value) -> String {
    let mut out = Vec::new();
    for b in blocks["content"].as_array().unwrap() {
        out.push(match b["type"].as_str().unwrap() {
            "paragraph" => b["content"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|r| match r["type"].as_str().unwrap() {
                    "text" => r["text"].as_str().unwrap().to_string(),
                    "tab" => "\t".into(),
                    "hard_break" => "\u{b}".into(),
                    "page_break" => "[page]".into(),
                    "image" => "[image]".into(),
                    _ => format!("[{}]", r["attrs"]["label"].as_str().unwrap_or("")),
                })
                .collect(),
            "table" => b["content"].as_array().unwrap().iter().map(|r| format!("|{}|", r["content"].as_array().unwrap().iter().map(text_of).collect::<Vec<_>>().join("|"))).collect::<Vec<_>>().join("\n"),
            _ => text_of(b),
        });
    }
    out.join("\n")
}
fn text(d: &mut Driver) -> String {
    text_of(&saved(d)["doc"])
}
fn block(d: &mut Driver, i: usize) -> Value {
    saved(d)["doc"]["content"][i].clone()
}
fn has_mark(run: &Value, kind: &str) -> bool {
    run["marks"].as_array().into_iter().flatten().any(|m| m["type"] == kind && m["attrs"]["on"] != false)
}

#[test]
fn types_and_saves() {
    let mut d = blank();
    assert!(!d.shell.app.doc.as_ref().unwrap().dirty());
    d.text("Hello wrold").key("Enter").text("二 two");
    assert_eq!(text(&mut d), "Hello wrold\n二 two");
    assert!(d.shell.app.doc.as_ref().unwrap().dirty());
    // a double click takes a word; typing replaces it
    let c = d.place("wrold").center();
    d.double_click(c.x, c.y).text("world");
    d.key("Shift+Home").key("Ctrl+B");
    let first = block(&mut d, 0);
    assert_eq!((first["content"][0]["text"].as_str(), has_mark(&first["content"][0], "bold")), (Some("Hello world"), true));
    d.key("Ctrl+Z").key("Ctrl+Z");
    assert_eq!(text(&mut d), "Hello wrold\n二 two");
    d.key("Ctrl+Y");
    assert_eq!(text(&mut d), "Hello world\n二 two");
    // the file on the disk
    let to = folder("save").join("mine.docx");
    d.computer.borrow_mut().save.push(to.clone());
    d.key("Ctrl+S");
    assert_eq!((d.shell.app.name.as_str(), d.shell.app.doc.as_ref().unwrap().dirty()), ("mine.docx", false));
    let again = offsed::docx::WordDoc::open(std::fs::read(&to).unwrap()).unwrap().model().unwrap();
    assert_eq!(text_of(&again["doc"]), "Hello world\n二 two");
    // back to how it was saved: nothing to save
    d.text("x");
    assert!(d.shell.app.doc.as_ref().unwrap().dirty());
    d.key("Ctrl+Z");
    assert!(!d.shell.app.doc.as_ref().unwrap().dirty());
}

#[test]
fn paragraphs_and_lists() {
    let mut d = blank();
    d.key("Ctrl+Alt+1").text("Title").key("Enter").text("body").key("Enter");
    d.press("Bullets").text("one").key("Enter").key("Tab").text("deeper").key("Enter").key("Enter").text("after");
    let m = saved(&mut d);
    let at = |i: usize| m["doc"]["content"][i]["attrs"].clone();
    let name = |i: usize| m["styles"]["list"].as_array().unwrap().iter().find(|s| s["id"] == at(i)["style"]).map(|s| s["name"].as_str().unwrap().to_lowercase());
    assert_eq!((name(0).as_deref(), name(1)), (Some("heading 1"), None));
    assert_eq!((at(2)["num"]["lvl"].as_i64(), at(3)["num"]["lvl"].as_i64(), at(4)["num"].clone()), (Some(0), Some(1), Value::Null));
    assert_eq!(text(&mut d), "Title\nbody\none\ndeeper\nafter");
    // alignment, spaces, indents from the bar
    d.press("Centre").press("Line spacing").press("1.5").press("First-line indent").press("Increase indent");
    let a = block(&mut d, 4)["attrs"].clone();
    assert_eq!((a["align"].as_str(), a["spacing"]["w:line"].as_str(), a["ind"]["w:firstLineChars"].as_str(), a["ind"]["w:left"].as_str()), (Some("center"), Some("360"), Some("200"), Some("420")));
    // a page break, and Backspace takes it away again
    d.key("Ctrl+Enter").text("next page");
    assert_eq!(text(&mut d), "Title\nbody\none\ndeeper\nafter[page]\nnext page");
    d.key("Ctrl+Z").key("Ctrl+Z");
    assert_eq!(text(&mut d), "Title\nbody\none\ndeeper\nafter");
}

#[test]
fn selects_copies_and_pastes() {
    let mut d = with("copy", json!([p("first line"), p("second line"), p("third line")]));
    let (a, b) = (d.place("first"), d.place("second"));
    d.drag([a.min.x + 1.0, a.center().y], [b.max.x, b.center().y]).key("Ctrl+C");
    let clip = d.computer.borrow().clip.clone();
    assert_eq!(clip.text.replace("\r\n", "\n"), "first line\nsecond");
    assert!(clip.html.contains("<p") && clip.html.contains("second"));
    d.key("Ctrl+End").key("Ctrl+V");
    assert_eq!(text(&mut d), "first line\nsecond line\nthird linefirst line\nsecond");
    d.key("Ctrl+Z").key("Ctrl+A").key("Ctrl+X");
    assert_eq!(text(&mut d), "");
    d.key("Ctrl+V");
    assert_eq!(text(&mut d), "first line\nsecond line\nthird line");
    // from a web page
    d.computer.borrow_mut().clip = Clip { text: "Big\na\nb".into(), html: "<h2>Big</h2><ul><li>a</li><li><b>b</b></li></ul>".into(), ..Default::default() };
    d.key("Ctrl+End").key("Enter").key("Ctrl+V");
    let m = saved(&mut d);
    let last = &m["doc"]["content"][5];
    assert_eq!(text(&mut d), "first line\nsecond line\nthird line\nBig\na\nb");
    assert!(last["attrs"]["num"]["id"].as_str().is_some() && has_mark(&last["content"][0], "bold"), "{last}");
    // only the text, in the look of where it goes
    d.key("Ctrl+Z").key("Ctrl+Shift+V");
    let last = block(&mut d, 5);
    assert_eq!((last["attrs"]["num"].clone(), last["content"][0]["text"].as_str()), (Value::Null, Some("b")));
    // three clicks take a paragraph
    let c = d.place("second").center();
    d.click(c.x, c.y);
    for _ in 0..3 {
        d.button(true).button(false);
    }
    d.settle().text("!");
    assert_eq!(text(&mut d), "first line\n!\nthird line\nBig\na\nb");
}

#[test]
fn tables() {
    let mut d = blank();
    d.press("Table");
    // the square in the second row and third column
    let first = d.place_named("2 × 3 squares");
    d.click(first.center().x, first.center().y);
    d.text("a").key("Tab").text("b").key("Tab").text("c").key("Tab").text("d").key("Tab").key("Tab").text("f").key("Tab").text("new row");
    assert_eq!(text(&mut d), "|a|b|c|\n|d||f|\n|new row|||\n");
    d.key("Shift+Tab").text("F");
    d.press("Insert column left").text("x");
    assert_eq!(text(&mut d), "|a|b||c|\n|d||x|F|\n|new row||||\n");
    d.press("Delete column").press("Delete row");
    assert_eq!(text(&mut d), "|a|b|c|\n|new row|||\n");
    // cells that are selected together
    let (a, b) = (d.place("a").center(), d.place("b").center());
    d.drag([a.x, a.y], [b.x, b.y]).key("Ctrl+B").key("Delete");
    assert_eq!(text(&mut d), "|||c|\n|new row|||\n");
    // a line between two columns
    let c = d.place("c");
    let grid = |d: &mut Driver| block(d, 0)["attrs"]["grid"].as_array().unwrap().iter().map(|v| v.as_i64().unwrap()).collect::<Vec<_>>();
    let before = grid(&mut d);
    let x = c.min.x - 7.2;
    d.drag([x, c.center().y], [x + 40.0, c.center().y]);
    let after = grid(&mut d);
    assert!((after[1] - before[1] - 600).abs() <= 20 && (before[2] - after[2] - 600).abs() <= 20 && after[0] == before[0], "{before:?} {after:?}");
    d.click_on("c").press("Delete table");
    assert_eq!(text(&mut d), "");
}

#[test]
fn pictures() {
    let mut d = with("picture", json!([p("before "), p("after")]));
    let file = folder("pictures").join("red.png");
    image::RgbImage::from_pixel(200, 100, image::Rgb([200, 30, 30])).save(&file).unwrap();
    d.computer.borrow_mut().pictures.push(file);
    d.click_on("before").key("End").press("Picture");
    let size = |d: &mut Driver| {
        let a = block(d, 0)["content"][1]["attrs"].clone();
        (a["cx"].as_i64().unwrap(), a["cy"].as_i64().unwrap())
    };
    assert_eq!((text(&mut d).as_str(), size(&mut d)), ("before [image]\nafter", (200 * 9525, 100 * 9525)));
    // a click selects it, a corner makes it larger
    let end = d.place("before ").max;
    let (x, y) = (end.x + 100.0, end.y - 40.0);
    d.click(x, y);
    let red = |d: &Driver, x: f32, y: f32| d.pixels[y as usize * d.size.0 + x as usize] & 0xffffff;
    assert_eq!(red(&d, x, y), 0xc81e1e);
    let bottom = (0..200).map(|i| y + i as f32).find(|y| red(&d, x, *y) != 0xc81e1e).unwrap();
    d.drag([end.x + 200.0, bottom], [end.x + 300.0, bottom + 10.0]);
    let (w, h) = size(&mut d);
    assert!((w - 300 * 9525).abs() < 2 * 9525 && (w - 2 * h).abs() < 9525, "{w} {h}");
    // it goes along to another place, and Delete takes it away
    d.key("Ctrl+X").key("Ctrl+End").key("Ctrl+V");
    assert_eq!(text(&mut d), "before \nafter[image]");
    d.key("Backspace");
    assert_eq!(text(&mut d), "before \nafter");
}

#[test]
fn headers_and_footers() {
    let mut d = with("sides", json!([p("text"), {"type": "paragraph", "attrs": {}, "content": [{"type": "page_break"}]}, p("more")]));
    let c = d.place("text");
    // two clicks in the margin at the top
    d.double_click(c.min.x + 20.0, c.min.y - 50.0).text("My header").press("Done");
    d.press("Header and footer").key("End").text("!").key("Escape");
    let m = saved(&mut d);
    let part = |m: &Value, kind: &str| m["page"]["refs"][kind]["default"].as_str().map(|n| m["parts"][n].clone());
    assert_eq!(text_of(&part(&m, "header").unwrap()), "My header!");
    assert_eq!((part(&m, "footer"), text_of(&m["doc"]).as_str()), (None, "text\n[page]\nmore"));
    assert!(d.shell.app.doc.as_ref().unwrap().dirty());
    // a page number in the footer
    d.move_to([640.0, 500.0]).wheel(0.0, -500.0);
    let c = d.place("more");
    let y = c.min.y - 96.0 - 16.0 - 40.0;
    d.double_click(c.min.x + 200.0, y).press("Page number").text(" / ").press("Number of pages").press("Done");
    let m = saved(&mut d);
    let footer = part(&m, "footer").unwrap();
    let instr: Vec<_> = footer["content"][0]["content"].as_array().unwrap().iter().filter_map(|a| a["attrs"]["instr"].as_str().map(str::to_string)).collect();
    assert_eq!((text_of(&footer).as_str(), instr), ("[1] / [2]", vec!["PAGE".to_string(), "NUMPAGES".to_string()]));
    assert_eq!(footer["content"][0]["attrs"]["align"], "center");
    // one that stays empty is not there
    let mut d = blank();
    d.press("Header and footer").press("Done");
    assert!(!d.shell.app.doc.as_ref().unwrap().dirty());
    assert_eq!(part(&saved(&mut d), "header"), None);
}

#[test]
fn page_setup() {
    let mut d = with("page", json!([p("text")]));
    let was = saved(&mut d)["page"].clone();
    d.press("Page setup").press("Orientation").press("Landscape").press("OK");
    let now = saved(&mut d)["page"].clone();
    assert_eq!((now["w"].clone(), now["h"].clone(), now["left"].clone()), (was["h"].clone(), was["w"].clone(), was["left"].clone()));
    d.key("Ctrl+Z");
    assert_eq!(saved(&mut d)["page"]["w"], was["w"]);
    assert!(!d.shell.app.doc.as_ref().unwrap().dirty());
}

#[test]
fn links() {
    let mut d = with("links", json!([p("see here for more")]));
    let c = d.place("here").center();
    d.double_click(c.x, c.y).key("Ctrl+K").text("example.com").key("Enter").settle();
    let run = block(&mut d, 0)["content"][1].clone();
    assert_eq!((run["text"].as_str(), run["marks"][0]["attrs"]["href"].as_str()), (Some("here"), Some("https://example.com")));
    // with Ctrl a click follows it
    use egui::Modifiers;
    d.hold(Modifiers::CTRL | Modifiers::COMMAND).click(c.x, c.y).hold(Modifiers::NONE);
    assert_eq!(d.computer.borrow().links, ["https://example.com"]);
    d.click(c.x, c.y).key("Ctrl+K").press("Remove link");
    assert_eq!(block(&mut d, 0)["content"].as_array().unwrap().len(), 1);
}

#[test]
fn finds_and_replaces() {
    let mut d = with("find", json!([p("one two One"), {"type": "table", "attrs": {"grid": [4000]}, "content": [{"type": "table_row", "attrs": {}, "content": [{"type": "table_cell", "attrs": {"w": 4000}, "content": [p("two one")]}]}]}, p("end")]));
    d.key("Ctrl+H").text("one").key("Enter").key("Tab").key("Tab").key("Tab").text("1").key("Enter");
    assert_eq!(text(&mut d), "1 two One\n|two one|\nend");
    d.press("Replace all");
    assert_eq!(text(&mut d), "1 two 1\n|two 1|\nend");
    d.press("Close").key("Ctrl+Z");
    assert_eq!(text(&mut d), "1 two One\n|two one|\nend");
}

#[test]
fn input_methods() {
    use egui::{Event, ImeEvent};
    let mut d = blank();
    let compose = |d: &mut Driver, text: &str| { d.event(Event::Ime(ImeEvent::Preedit { text: text.into(), active_range_chars: None })).frame(); };
    d.text("a");
    d.broken_off = 0;
    compose(&mut d, "ni");
    compose(&mut d, "ni hao");
    d.settle();
    compose(&mut d, "");
    d.event(Event::Ime(ImeEvent::Commit("你好".into()))).settle();
    assert_eq!((text(&mut d).as_str(), d.broken_off), ("a你好", 0));
    d.key("Ctrl+Z");
    assert!(["", "a"].contains(&text(&mut d).as_str()));
    // a click somewhere else ends it: what is there stays, and the input method begins anew
    d.key("Ctrl+A").text("one").key("Enter").text("two");
    d.broken_off = 0;
    compose(&mut d, "ni");
    assert_eq!(d.broken_off, 0);
    d.click_on("one");
    assert_eq!((text(&mut d).as_str(), d.broken_off), ("one\ntwoni", 1));
}

fn form() -> Driver {
    let control = |pr: &str, text: &str| json!({"type": "control", "attrs": {"kind": "text", "label": text, "xml": format!("<w:sdt><w:sdtPr>{pr}</w:sdtPr><w:sdtContent><w:r><w:t>{text}</w:t></w:r></w:sdtContent></w:sdt>")}});
    let line = |text: &str, c: Value| json!({"type": "paragraph", "attrs": {}, "content": [{"type": "text", "text": text}, c]});
    with("form", json!([
        line("Agree: ", control("<w14:checkbox xmlns:w14=\"http://schemas.microsoft.com/office/word/2010/wordml\"><w14:checked w14:val=\"0\"/></w14:checkbox>", "☐")),
        line("Colour: ", control("<w:dropDownList><w:listItem w:displayText=\"Red\" w:value=\"r\"/><w:listItem w:displayText=\"Blue\" w:value=\"b\"/></w:dropDownList>", "Red")),
        line("Day: ", control("<w:alias w:val=\"The day\"/><w:date w:fullDate=\"2026-12-03T00:00:00Z\"><w:dateFormat w:val=\"d MMMM yyyy\"/><w:lid w:val=\"en-GB\"/></w:date>", "3 December 2026")),
        line("Name: ", control("<w:text/>", "nobody")),
    ]))
}

#[test]
fn fills_in_forms() {
    let mut d = form();
    let after = |d: &mut Driver, label: &str| {
        let r = d.place(label);
        (r.max.x + 6.0, r.center().y)
    };
    let (x, y) = after(&mut d, "Agree: ");
    d.click(x, y);
    let (x, y) = after(&mut d, "Colour: ");
    d.click(x, y).press("Blue");
    let (x, y) = after(&mut d, "Day: ");
    d.click(x, y).press("Day 28");
    let (x, y) = after(&mut d, "Name: ");
    d.click(x, y).text("Ann").key("Enter");
    assert_eq!(text(&mut d), "Agree: [☒]\nColour: [Blue]\nDay: [28 December 2026]\nName: [Ann]");
    // with the keyboard: Tab goes on to the next one, Escape leaves it as it is
    let (x, y) = after(&mut d, "Colour: ");
    d.click(x, y).key("Tab").key("Tab").text("Bob").key("Tab");
    let (x, y) = after(&mut d, "Name: ");
    d.click(x, y).text("Eve").key("Escape");
    assert_eq!(text(&mut d), "Agree: [☒]\nColour: [Blue]\nDay: [28 December 2026]\nName: [Bob]");
}

#[test]
fn moves_around() {
    let lines: Vec<Value> = (0..200).map(|i| p(&format!("line {i} of many"))).collect();
    let mut d = with("around", json!(lines));
    let caret = |d: &mut Driver, t: &str| {
        d.text("^");
        let all = text(d);
        d.key("Backspace");
        assert_eq!(all.lines().find(|l| l.contains('^')).unwrap(), t);
    };
    d.key("Ctrl+End");
    caret(&mut d, "line 199 of many^");
    d.key("ArrowUp").key("Home");
    caret(&mut d, "^line 198 of many");
    d.key("Ctrl+Home").key("ArrowDown").key("ArrowDown").key("Ctrl+ArrowRight");
    caret(&mut d, "line ^2 of many");
    d.key("PageDown").key("PageUp");
    caret(&mut d, "line ^2 of many");
    // the wheel and the size
    d.move_to([600.0, 500.0]).wheel(0.0, -3000.0).click(600.0, 500.0).key("Home");
    let at = d.place("line 60 of");
    assert!(at.min.y < 900.0, "{at:?}");
    d.press("Zoom in").press("Zoom in");
    let (a, b) = (d.place("line 0").height(), 0.0);
    assert!(a > 18.0 + b);
}
