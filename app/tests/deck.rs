//! What one does with slides, through the window: click, type, save, open again.

use offsed_app::driver::Driver;
use offsed_app::i18n;
use serde_json::Value;
use std::path::PathBuf;

const DECK: &str = "../examples/deck.pptx";

fn folder(name: &str) -> PathBuf {
    let f = std::env::temp_dir().join(format!("offsed-deck-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&f);
    std::fs::create_dir_all(&f).unwrap();
    f
}
fn open(file: &str) -> Driver {
    let mut d = Driver::new(1180, 800);
    i18n::set_chinese(false);
    d.shell.app.start(Some(file.into()));
    d.settle();
    assert!(d.shell.app.doc.is_some(), "{:?}", d.shell.app.notes.last());
    d
}
fn blank() -> Driver {
    let mut d = Driver::new(1180, 800);
    i18n::set_chinese(false);
    d.shell.app.start(None);
    d.shell.app.request(offsed_app::app::Action::New(offsed_app::host::Kind::Deck));
    d.settle();
    d
}
/// What is in the file that would be saved
fn saved(d: &mut Driver) -> (Value, Vec<u8>) {
    let bytes = d.shell.app.doc.as_mut().unwrap().build("pptx").unwrap().bytes;
    (offsed::pptx::PptDoc::open(bytes.clone()).unwrap().model().unwrap(), bytes)
}
fn text_of(v: &Value) -> String {
    let mut out = Vec::new();
    for p in v["content"].as_array().unwrap() {
        out.push(p["content"].as_array().into_iter().flatten().map(|r| r["text"].as_str().or(r["attrs"]["label"].as_str()).unwrap_or(if r["type"] == "hard_break" { "\u{b}" } else { "" })).collect::<String>());
    }
    out.join("\n")
}
fn shape_text(m: &Value, slide: usize, shape: usize) -> String {
    text_of(&m["slides"][slide]["shapes"][shape]["text"]["doc"])
}

#[test]
fn changes_text_and_undoes() {
    let mut d = open(DECK);
    // the title: a click selects it, a second one starts to change it
    d.click(640.0, 175.0).click(940.0, 175.0).key("End").text("!");
    assert_eq!(shape_text(&saved(&mut d).0, 0, 0), "ACME Quarterly Review!");
    d.key("Home").text("The ").key("Ctrl+Z");
    assert_eq!(shape_text(&saved(&mut d).0, 0, 0), "ACME Quarterly Review!");
    d.key("Escape").key("Escape").key("Ctrl+Z");
    assert_eq!(shape_text(&saved(&mut d).0, 0, 0), "ACME Quarterly Review");
    d.key("Ctrl+Y");
    assert_eq!(shape_text(&saved(&mut d).0, 0, 0), "ACME Quarterly Review!");
    // what stays as it was is written as it was
    let (m, _) = saved(&mut d);
    assert_eq!(shape_text(&m, 0, 1), "Revenue grew 20% this quarter\nACME is now in 12 countries\nThank you, ACME team!");
}

#[test]
fn formats_what_is_selected() {
    let mut d = open(DECK);
    d.double_click(500.0, 280.0).key("Ctrl+Home").key("Shift+End").key("Ctrl+B").key("Ctrl+E");
    let (m, _) = saved(&mut d);
    let p = &m["slides"][0]["shapes"][1]["text"]["doc"]["content"][0];
    assert_eq!(p["attrs"]["align"], "center");
    assert!(p["content"][0]["marks"].as_array().unwrap().iter().any(|m| m["type"] == "bold" && m["attrs"]["on"] == true), "{p}");
    // without typing, a format is for the whole text of the shape
    d.key("Escape").key("Ctrl+I");
    let (m, _) = saved(&mut d);
    let paras = m["slides"][0]["shapes"][1]["text"]["doc"]["content"].as_array().unwrap().clone();
    assert!(paras.iter().all(|p| p["content"].as_array().unwrap().iter().all(|r| r["marks"].as_array().unwrap().iter().any(|m| m["type"] == "italic"))));
}

#[test]
fn chinese_is_typed_into_a_selected_shape() {
    use egui::{Event, ImeEvent};
    let mut d = open(DECK);
    d.click(700.0, 550.0).settle();
    d.broken_off = 0;
    for text in ["n", "nihao"] {
        d.event(Event::Ime(ImeEvent::Preedit { text: text.into(), active_range_chars: None })).frame();
    }
    d.event(Event::Ime(ImeEvent::Commit("你好".into()))).settle();
    assert_eq!(d.broken_off, 0);
    d.key("Escape");
    let (m, _) = saved(&mut d);
    assert_eq!(shape_text(&m, 0, 1), "Revenue grew 20% this quarter\nACME is now in 12 countries\nThank you, ACME team!你好");
}

#[test]
fn moves_and_resizes() {
    let mut d = open(DECK);
    let place = |d: &mut Driver| {
        let s = saved(d).0["slides"][0]["shapes"][1].clone();
        ["x", "y", "w", "h"].map(|k| s[k].as_f64().unwrap())
    };
    let before = place(&mut d);
    d.drag([700.0, 550.0], [760.0, 520.0]);
    let after = place(&mut d);
    // 720 points of the slide are as wide as 870 of the window
    let k = 12700.0 * 720.0 / 870.0;
    assert!((after[0] - before[0] - 60.0 * k).abs() < 2.0 * k && (after[1] - before[1] + 30.0 * k).abs() < 2.0 * k, "{before:?} {after:?}");
    assert_eq!((after[2], after[3]), (before[2], before[3]));
    d.key("Ctrl+Z");
    assert_eq!(place(&mut d), before);
    // by its right lower corner
    d.click(700.0, 550.0);
    d.drag([1082.0, 678.0], [1032.0, 628.0]);
    let small = place(&mut d);
    assert!((small[0] - before[0]).abs() < 1.0 && (before[2] - small[2] - 50.0 * k).abs() < 2.0 * k && (before[3] - small[3] - 50.0 * k).abs() < 2.0 * k, "{small:?}");
    d.key("ArrowRight");
    assert_eq!(place(&mut d)[0], small[0] + 4.0 * 12700.0);
    d.key("Delete");
    assert_eq!(saved(&mut d).0["slides"][0]["shapes"].as_array().unwrap().len(), 1);
}

#[test]
fn adds_copies_moves_and_deletes_slides() {
    let mut d = open(DECK);
    let count = |d: &mut Driver| saved(d).0["slides"].as_array().unwrap().len();
    d.key("Ctrl+D");
    assert_eq!(count(&mut d), 2);
    d.key("Ctrl+Z");
    assert_eq!(count(&mut d), 1);
    d.key("Ctrl+Y");
    // the copy is another slide
    d.click(640.0, 175.0).click(940.0, 175.0).key("End").text(" 2").key("Escape").key("Escape");
    let (m, _) = saved(&mut d);
    assert_eq!((shape_text(&m, 0, 0), shape_text(&m, 1, 0)), ("ACME Quarterly Review".into(), "ACME Quarterly Review 2".into()));
    // dragged above the first one in the list
    d.drag([110.0, 270.0], [110.0, 85.0]);
    let (m, bytes) = saved(&mut d);
    assert_eq!(shape_text(&m, 0, 0), "ACME Quarterly Review 2");
    // and it can be opened again
    let f = folder("slides").join("a.pptx");
    std::fs::write(&f, bytes).unwrap();
    let mut again = open(f.to_str().unwrap());
    assert_eq!(count(&mut again), 2);
    // with the menu of the list
    again.right_click(110.0, 170.0).press("Delete this slide");
    let (m, _) = saved(&mut again);
    assert_eq!((count(&mut again), shape_text(&m, 0, 0)), (1, "ACME Quarterly Review".into()));
}

#[test]
fn a_text_box_grows_with_its_text() {
    let mut d = blank();
    d.press("Text box").text("one").key("Enter").text("two").key("Enter").text("三").key("Escape").key("Escape");
    let (m, _) = saved(&mut d);
    let shapes = m["slides"][0]["shapes"].as_array().unwrap();
    let s = shapes.last().unwrap();
    assert_eq!(text_of(&s["text"]["doc"]), "one\ntwo\n三");
    let h = s["h"].as_f64().unwrap() / 12700.0;
    assert!(h > 65.0 && h < 90.0, "{h}");
    // its text is as large as in PowerPoint
    assert_eq!(s["text"]["doc"]["content"][0]["attrs"]["look"]["size"], 18.0);
}

#[test]
fn takes_pictures_and_text_from_elsewhere() {
    let f = folder("paste");
    let mut png = Vec::new();
    image::RgbImage::from_pixel(400, 200, image::Rgb([200, 30, 30])).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    std::fs::write(f.join("a.png"), &png).unwrap();
    let mut d = blank();
    d.computer.borrow_mut().pictures = vec![f.join("a.png")];
    let shapes = |d: &mut Driver| saved(d).0["slides"][0]["shapes"].as_array().unwrap().clone();
    let before = shapes(&mut d).len();
    d.press("Picture");
    let now = shapes(&mut d);
    assert_eq!((now.len(), &now[before]["kind"]), (before + 1, &Value::from("pic")));
    assert_eq!(now[before]["w"].as_f64().unwrap() / now[before]["h"].as_f64().unwrap(), 2.0);
    // from the clipboard
    d.computer.borrow_mut().clip = offsed_app::host::Clip { image: Some(png), ..Default::default() };
    d.key("Escape").key("Ctrl+V");
    assert_eq!(shapes(&mut d).len(), before + 2);
    d.computer.borrow_mut().clip = offsed_app::host::Clip { text: "a b".into(), html: "<p>a <b>b</b></p><table><tr><td>c</td></tr></table>".into(), ..Default::default() };
    d.key("Escape").key("Ctrl+V");
    let now = shapes(&mut d);
    let text = &now.last().unwrap()["text"]["doc"];
    assert_eq!(text_of(text), "a b\nc");
    assert!(text["content"][0]["content"][1]["marks"].as_array().unwrap().iter().any(|m| m["type"] == "bold"), "{text}");
}

#[test]
fn finds_and_replaces() {
    let mut d = open(DECK);
    d.key("Ctrl+D").key("PageUp").key("Ctrl+H").text("acme").key("Enter").key("Enter");
    // typing goes to the field, not to the slide; "Replace" changes the one that was found
    d.key("Tab");
    d.press("Next").press("Replace");
    let (m, _) = saved(&mut d);
    let all = |m: &Value| (0..2).flat_map(|i| [shape_text(m, i, 0), shape_text(m, i, 1)]).collect::<Vec<_>>().join("\n");
    assert_eq!(all(&m).matches("ACME").count(), 5, "{}", all(&m));
    d.key("Ctrl+H").press("Replace all");
    let (m, _) = saved(&mut d);
    assert_eq!(all(&m).matches("ACME").count(), 0);
    assert_eq!(d.shell.app.notes.last(), Some("Replaced 5"));
    d.press("Close").key("Ctrl+Z");
    assert_eq!(all(&saved(&mut d).0).matches("ACME").count(), 5);
}

#[test]
fn shows_the_slides() {
    let mut d = open(DECK);
    d.key("Ctrl+D").key("F5");
    assert!(d.shell.app.full_screen());
    d.key("Space");
    assert!(d.shell.app.full_screen());
    d.key("ArrowRight");
    assert!(!d.shell.app.full_screen());
    d.key("F5").key("Escape");
    assert!(!d.shell.app.full_screen());
}

/// The shapes of a slide in the file that would be saved
fn shapes(d: &mut Driver, slide: usize) -> Vec<Value> {
    saved(d).0["slides"][slide]["shapes"].as_array().unwrap().clone()
}

#[test]
fn whole_shapes_are_copied() {
    let f = folder("copies");
    let mut png = Vec::new();
    image::RgbImage::from_fn(300, 150, |x, _| image::Rgb([(x % 256) as u8, 90, 30])).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
    std::fs::write(f.join("a.png"), &png).unwrap();
    let mut d = open(DECK);
    // a picture that is cut can be put in again, on another slide too
    d.computer.borrow_mut().pictures = vec![f.join("a.png")];
    d.press("Picture").key("Ctrl+X");
    assert_eq!(shapes(&mut d, 0).len(), 2);
    assert!(d.computer.borrow().clip.pixels.as_ref().is_some_and(|p| (p.0, p.1) == (300, 150)));
    d.key("Ctrl+V").key("Ctrl+V");
    let now = shapes(&mut d, 0);
    assert_eq!((now.len(), &now[2]["kind"], &now[3]["kind"]), (4, &Value::from("pic"), &Value::from("pic")));
    // (the second one a little aside)
    assert_eq!(now[2]["img"], now[3]["img"]);
    assert_eq!(now[3]["x"].as_f64().unwrap() - now[2]["x"].as_f64().unwrap(), 14.0 * 12700.0);
    d.key("Ctrl+Z").key("Ctrl+Z").key("Ctrl+Z");
    assert_eq!(shapes(&mut d, 0).len(), 3);
    // a shape of the file goes with all it is, also after it was changed here
    d.click(640.0, 175.0).key("ArrowRight").key("Ctrl+B").key("Ctrl+C");
    assert_eq!(d.computer.borrow().clip.text.trim(), "ACME Quarterly Review");
    d.key("Escape").key("Ctrl+D").key("Ctrl+V");
    let (first, copy) = (shapes(&mut d, 1)[0].clone(), shapes(&mut d, 1).pop().unwrap());
    assert_eq!(text_of(&copy["text"]["doc"]), "ACME Quarterly Review");
    assert!(copy["ph"].is_null() && !first["ph"].is_null());
    for k in ["w", "h", "fill"] {
        assert_eq!(copy[k], first[k], "{k}");
    }
    let look = |s: &Value| s["text"]["doc"]["content"][0]["attrs"]["look"].clone();
    assert_eq!(look(&copy), look(&first));
    let bold = |s: &Value| s["text"]["doc"]["content"][0]["content"][0]["marks"].as_array().unwrap().iter().any(|m| m["type"] == "bold");
    assert!(bold(&copy) && bold(&first));
    // beside itself
    let before = shapes(&mut d, 1).len();
    d.key("Ctrl+D");
    assert_eq!(shapes(&mut d, 1).len(), before + 1);
    // what was copied elsewhere since then is pasted, not the shape
    d.computer.borrow_mut().clip = offsed_app::host::Clip { text: "words".into(), ..Default::default() };
    d.key("Escape").key("Ctrl+V");
    assert_eq!(text_of(&shapes(&mut d, 1).last().unwrap()["text"]["doc"]), "words");
}

#[test]
fn shapes_and_slides_go_into_other_files() {
    let mut d = open(DECK);
    d.click(640.0, 175.0).key("Ctrl+C").key("Escape");
    let clip = d.computer.borrow().clip.clone();
    let mut other = blank();
    other.computer.borrow_mut().clip = clip;
    other.key("Ctrl+V");
    let copy = shapes(&mut other, 0).pop().unwrap();
    assert_eq!(text_of(&copy["text"]["doc"]), "ACME Quarterly Review");
    // a whole slide: click on it in the list
    d.click(110.0, 85.0).key("Ctrl+C");
    let clip = d.computer.borrow().clip.clone();
    assert!(clip.text.contains("12 countries"), "{}", clip.text);
    other.computer.borrow_mut().clip = clip;
    other.key("Escape").key("Escape").key("Ctrl+V");
    let (m, _) = saved(&mut other);
    assert_eq!(m["slides"].as_array().unwrap().len(), 2);
    assert_eq!((shape_text(&m, 1, 0), m["slides"][1]["shapes"].as_array().unwrap().len()), ("ACME Quarterly Review".into(), 2));
    assert!(m["slides"][1]["shapes"][0]["ph"].is_null());
    // and in its own file
    d.key("Ctrl+V");
    let (m, _) = saved(&mut d);
    assert_eq!(m["slides"].as_array().unwrap().len(), 2);
    assert_eq!((shape_text(&m, 1, 0), &m["slides"][1]["shapes"][0]["ph"]), ("ACME Quarterly Review".into(), &m["slides"][0]["shapes"][0]["ph"]));
}

#[test]
fn delete_in_the_list_deletes_the_slide() {
    let mut d = open(DECK);
    let count = |d: &mut Driver| saved(d).0["slides"].as_array().unwrap().len();
    d.key("Ctrl+D").key("Ctrl+D");
    // nothing is selected on the slide: nothing is deleted
    d.click(1100.0, 760.0).key("Delete");
    assert_eq!(count(&mut d), 3);
    d.click(110.0, 170.0).key("Delete");
    assert_eq!((count(&mut d), d.shell.app.notes.last()), (2, Some("Deleted. Press Ctrl+Z to undo.")));
    d.key("Ctrl+Z");
    assert_eq!(count(&mut d), 3);
    // cut, and put somewhere else
    d.click(110.0, 170.0).key("Ctrl+X");
    assert_eq!(count(&mut d), 2);
    d.key("Ctrl+V");
    assert_eq!(count(&mut d), 3);
    // a shape that is selected goes, and pressing the key once more does no more harm
    d.click(640.0, 175.0).key("Delete").key("Delete");
    assert_eq!(count(&mut d), 3);
}

#[test]
fn tab_changes_the_level() {
    let mut d = open(DECK);
    let of = |d: &mut Driver, i: usize| {
        let p = shapes(d, 0)[1]["text"]["doc"]["content"][i].clone();
        let text = p["content"].as_array().unwrap().iter().filter_map(|r| r["text"].as_str()).collect::<String>();
        (p["attrs"]["lvl"].as_u64().unwrap(), p["attrs"]["look"]["left"].as_f64().unwrap(), text)
    };
    let first = of(&mut d, 1);
    // at the beginning of a line it goes in, elsewhere a tab is typed
    d.click(700.0, 550.0).click(700.0, 550.0).key("Ctrl+Home").key("ArrowDown").key("Tab");
    let second = of(&mut d, 1);
    assert!(second.0 == first.0 + 1 && second.1 > first.1 && second.2 == first.2, "{second:?}");
    d.key("ArrowRight").key("Tab");
    assert_eq!((of(&mut d, 1).0, of(&mut d, 1).2), (1, "A\tCME is now in 12 countries".into()));
    d.key("Ctrl+Z").key("Shift+Tab");
    assert_eq!(of(&mut d, 1), first);
    // several lines at once, and back in one step
    d.key("Ctrl+A").key("Tab");
    assert_eq!((of(&mut d, 0).0, of(&mut d, 1).0, of(&mut d, 2).0), (1, 1, 1));
    d.key("Ctrl+Z");
    assert_eq!((of(&mut d, 0).0, of(&mut d, 1).0, of(&mut d, 2).0), (0, 0, 0));
    // in a new box
    d.key("Escape").key("Escape").press("Text box").text("one").key("Enter").key("Tab").text("two").key("Escape");
    let s = shapes(&mut d, 0).pop().unwrap();
    let left = |i: usize| s["text"]["doc"]["content"][i]["attrs"]["look"]["left"].as_f64().unwrap_or(0.0);
    assert!(left(0) == 0.0 && left(1) > 0.0, "{s}");
}
