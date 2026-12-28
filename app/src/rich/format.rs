//! What the buttons and keys for formats do with the text that is selected.

use super::doc::*;
use super::edit::Editor;
use super::lines::{Align, Dress, Look, Under};
use crate::canvas::Ink;
use serde_json::{Value, json};

pub const SIZES: [f64; 17] = [8.0, 9.0, 10.0, 10.5, 11.0, 12.0, 14.0, 16.0, 18.0, 20.0, 22.0, 24.0, 26.0, 28.0, 36.0, 48.0, 72.0];
/// The names Chinese typesetting has for sizes
pub const NAMED_SIZES: [(&str, f64); 13] = [
    ("初号", 42.0), ("小初", 36.0), ("一号", 26.0), ("小一", 24.0), ("二号", 22.0), ("小二", 18.0), ("三号", 16.0),
    ("小三", 15.0), ("四号", 14.0), ("小四", 12.0), ("五号", 10.5), ("小五", 9.0), ("六号", 7.5),
];
/// Word's colours to mark text with
pub const HIGHLIGHTS: [(&str, u32); 16] = [
    ("yellow", 0xffff00), ("green", 0x00ff00), ("cyan", 0x00ffff), ("magenta", 0xff00ff), ("blue", 0x0000ff), ("red", 0xff0000),
    ("darkBlue", 0x000080), ("darkCyan", 0x008080), ("darkGreen", 0x008000), ("darkMagenta", 0x800080), ("darkRed", 0x800000),
    ("darkYellow", 0x808000), ("darkGray", 0x808080), ("lightGray", 0xc0c0c0), ("black", 0x000000), ("white", 0xffffff),
];

/// A size as it is typed: `12`, `10.5`, `五号`
pub fn read_size(text: &str) -> Option<f64> {
    let text = text.trim();
    let named = NAMED_SIZES.iter().find(|(n, _)| *n == text).map(|(_, pt)| *pt);
    let size = named.or_else(|| text.trim_end_matches("pt").trim().parse().ok())?;
    (1.0..=1638.0).contains(&size).then(|| (size * 2.0).round() / 2.0)
}
pub fn show_size(pt: f64) -> String {
    format!("{}", (pt * 100.0).round() / 100.0)
}

#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Bold,
    Italic,
    Underline,
    Strike,
    Raised,
    Lowered,
    Color(Option<Ink>),
    Highlight(Option<&'static str>),
    Font(String),
    Size(f64),
    Larger,
    Smaller,
    Align(Align),
    /// Takes away all formats of the text
    Clear,
}

/// How the text that is selected looks (or its beginning)
#[derive(Clone, Debug)]
pub struct Now {
    pub look: Look,
    /// Where the document shows text smaller than it is
    pub size: f64,
    pub raised: bool,
    pub lowered: bool,
}

fn beginning(ed: &Editor) -> Option<(&Para, Marks)> {
    if ed.is_collapsed() {
        return Some((ed.focus_para()?, ed.marks()));
    }
    for (path, from, to) in ed.parts() {
        let p = ed.doc.para(&path)?;
        if from < to {
            return Some((p, p.content.marks_after(from)?.clone()));
        }
    }
    let (a, _) = ed.range();
    Some((ed.doc.para(&a.path)?, ed.marks()))
}

pub fn now(ed: &Editor, dress: &dyn Dress) -> Option<Now> {
    let (p, marks) = beginning(ed)?;
    let look = dress.look(p, &marks);
    let scale = scale_of(p);
    Some(Now { size: (f64::from(look.size) / scale * 100.0).round() / 100.0, raised: look.rise > 0.0, lowered: look.rise < 0.0, look })
}
/// Text on a slide can be made smaller, so that it fits
fn scale_of(p: &Para) -> f64 {
    p.attr("look").and_then(|l| l["scale"].as_f64()).unwrap_or(1.0)
}

/// A font for Chinese, Japanese or Korean text, by its name
pub fn is_east_font(name: &str) -> bool {
    const EAST: [&str; 22] = [
        "simsun", "nsimsun", "simhei", "kaiti", "fangsong", "microsoft yahei", "microsoft jhenghei", "dengxian", "pmingliu", "mingliu", "ms gothic", "ms mincho", "yu gothic", "yu mincho",
        "meiryo", "malgun gothic", "source han", "noto sans cjk", "noto serif cjk", "noto sans sc", "noto serif sc", "pingfang",
    ];
    let small = name.to_lowercase();
    !name.is_ascii() || EAST.iter().any(|e| small.starts_with(e))
}

/// A Chinese font applies to all text; a western font leaves the Chinese one as it was.
fn font_map(marks: &Marks, name: &str) -> Value {
    let mut map = if is_east_font(name) { Attrs::new() } else { find(marks, Kind::Font).and_then(|m| m.attrs["map"].as_object().cloned()).unwrap_or_default() };
    for k in ["w:asciiTheme", "w:hAnsiTheme", "w:cstheme"] {
        map.remove(k);
    }
    for k in ["w:ascii", "w:hAnsi", "w:cs"] {
        map.insert(k.into(), json!(name));
    }
    if is_east_font(name) {
        map.insert("w:eastAsia".into(), json!(name));
    }
    json!({"map": map})
}

pub fn apply(ed: &mut Editor, command: &Command, dress: &dyn Dress) {
    let Some((para, marks)) = beginning(ed).map(|(p, m)| (p.clone(), m)) else { return };
    let look = dress.look(&para, &marks);
    // what it looks like without a mark of its own
    let plain = |kind| dress.look(&para, &with(&marks, kind, None));
    match command {
        Command::Bold => {
            let on = !look.bold;
            ed.set_mark(Kind::Bold, (on != plain(Kind::Bold).bold).then(|| json!({"on": on})));
        }
        Command::Italic => {
            let on = !look.italic;
            ed.set_mark(Kind::Italic, (on != plain(Kind::Italic).italic).then(|| json!({"on": on})));
        }
        Command::Underline => {
            let styled = plain(Kind::Underline).under != Under::None;
            let on = look.under == Under::None;
            ed.set_mark(Kind::Underline, (on != styled).then(|| json!({"val": if on { "single" } else { "none" }})));
        }
        Command::Strike => {
            let on = look.strike == 0;
            ed.set_mark(Kind::Strike, (on != (plain(Kind::Strike).strike > 0)).then(|| json!({"on": on})));
        }
        Command::Raised => ed.set_mark(Kind::Sup, find(&marks, Kind::Sup).is_none().then_some(Value::Null)),
        Command::Lowered => ed.set_mark(Kind::Sub, find(&marks, Kind::Sub).is_none().then_some(Value::Null)),
        Command::Color(c) => ed.set_mark(Kind::Color, c.map(|c| json!({"map": {"w:val": c.hex()}}))),
        Command::Highlight(name) => ed.set_mark(Kind::Highlight, name.map(|n| json!({"val": n}))),
        Command::Font(name) if name.is_empty() => ed.set_mark(Kind::Font, None),
        Command::Font(name) => ed.change_marks(&|_, m| with(m, Kind::Font, Some(font_map(m, name)))),
        Command::Size(pt) => ed.set_mark(Kind::Size, Some(json!({"pt": pt}))),
        Command::Larger | Command::Smaller => {
            let up = *command == Command::Larger;
            ed.change_marks(&|p, m| {
                let size = f64::from(dress.look(p, m).size) / scale_of(p);
                with(m, Kind::Size, Some(json!({"pt": step(size, up)})))
            });
        }
        Command::Align(align) => {
            let name = match align {
                Align::Left => "left",
                Align::Center => "center",
                Align::Right => "right",
                Align::Justify => "both",
                Align::Distribute => "distribute",
            };
            ed.change_paras(&|p| p.set("align", json!(name)));
        }
        Command::Clear => ed.change_marks(&|_, m| m.iter().filter(|m| matches!(m.kind, Kind::Link | Kind::Change | Kind::Other)).cloned().collect()),
    }
}

/// The next size in the list
fn step(size: f64, up: bool) -> f64 {
    if up {
        SIZES.into_iter().find(|s| *s > size + 0.01).unwrap_or((size + 4.0).round())
    } else {
        SIZES.into_iter().rev().find(|s| *s < size - 0.01).unwrap_or((size - 1.0).round().max(1.0))
    }
}

#[cfg(test)]
mod tests {
    use super::super::lines::Shown;
    use super::*;

    /// Paragraphs with the style "h" are bold and large.
    struct Styled;
    impl Dress for Styled {
        fn look(&self, para: &Para, marks: &Marks) -> Look {
            let mut l = Look::new("Arial", 11.0);
            if para.attr("style").is_some_and(|s| s == "h") {
                (l.bold, l.size) = (true, 20.0);
            }
            for m in marks.iter() {
                match m.kind {
                    Kind::Bold => l.bold = m.attrs["on"] == true,
                    Kind::Size => l.size = m.attrs["pt"].as_f64().unwrap() as f32,
                    Kind::Underline => l.under = if m.attrs["val"] == "none" { Under::None } else { Under::Single },
                    _ => {}
                }
            }
            l
        }
        fn atom(&self, _: &Para, _: &Atom, _: &Marks) -> Shown {
            Shown::Nothing
        }
    }

    fn editor() -> Editor {
        let p = |style: &str, text: &str| json!({"type": "paragraph", "attrs": {"style": style}, "content": [{"type": "text", "text": text}]});
        Editor::new(Doc::from_json(&json!({"type": "doc", "content": [p("", "plain text"), p("h", "heading")]})))
    }
    fn all_marks(ed: &Editor, i: usize) -> Vec<(Kind, Value)> {
        ed.doc.para(&[i]).unwrap().content.runs[0].marks.iter().map(|m| (m.kind, m.attrs.clone())).collect()
    }

    #[test]
    fn toggles_against_the_style() {
        let mut ed = editor();
        ed.select(Pos::new(vec![0], 0), Pos::new(vec![0], 10));
        apply(&mut ed, &Command::Bold, &Styled);
        assert_eq!(all_marks(&ed, 0), [(Kind::Bold, json!({"on": true}))]);
        apply(&mut ed, &Command::Bold, &Styled);
        assert_eq!(all_marks(&ed, 0), []);
        ed.select(Pos::new(vec![1], 0), Pos::new(vec![1], 7));
        apply(&mut ed, &Command::Bold, &Styled);
        assert_eq!(all_marks(&ed, 1), [(Kind::Bold, json!({"on": false}))]);
        apply(&mut ed, &Command::Bold, &Styled);
        assert_eq!(all_marks(&ed, 1), []);
        apply(&mut ed, &Command::Underline, &Styled);
        assert!(now(&ed, &Styled).unwrap().look.under == Under::Single);
    }

    #[test]
    fn every_piece_grows_by_itself() {
        let mut ed = editor();
        ed.select_all();
        apply(&mut ed, &Command::Larger, &Styled);
        assert_eq!((all_marks(&ed, 0), all_marks(&ed, 1)), (vec![(Kind::Size, json!({"pt": 12.0}))], vec![(Kind::Size, json!({"pt": 22.0}))]));
        apply(&mut ed, &Command::Font("宋体".into()), &Styled);
        apply(&mut ed, &Command::Font("Arial".into()), &Styled);
        let font = &all_marks(&ed, 0)[0].1["map"];
        assert_eq!((&font["w:ascii"], &font["w:eastAsia"]), (&json!("Arial"), &json!("宋体")));
        apply(&mut ed, &Command::Clear, &Styled);
        assert!(all_marks(&ed, 0).is_empty());
        assert_eq!((read_size("五号"), read_size("12.3 pt"), read_size("x"), show_size(10.5)), (Some(10.5), Some(12.5), None, "10.5".into()));
    }

    #[test]
    fn an_empty_line_keeps_its_look() {
        let mut ed = Editor::new(Doc::from_json(&json!({"content": [{"type": "paragraph"}, {"type": "paragraph"}]})));
        apply(&mut ed, &Command::Bold, &Styled);
        ed.go(Pos::new(vec![1], 0), false);
        assert!(!now(&ed, &Styled).unwrap().look.bold);
        ed.go(Pos::new(vec![0], 0), false);
        ed.type_text("x");
        assert_eq!(all_marks(&ed, 0), [(Kind::Bold, json!({"on": true}))]);
    }
}
