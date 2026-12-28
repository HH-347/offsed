//! What buttons and keys do with whole paragraphs: styles, lists, indents, spaces,
//! links, page breaks, the fields of a form.

use super::look::Styles;
use crate::rich::doc::*;
use crate::rich::edit::{Editor, Step};
use offsed::docx::WordDoc;
use serde_json::{Value, json};

/// The name of a style is one of a heading: body text comes after it
fn is_heading(styles: &Styles, p: &Para) -> bool {
    let id = p.attr("style").and_then(Value::as_str);
    let name = styles.style(id).map_or(id.unwrap_or("").to_lowercase(), |s| s.name.to_lowercase());
    ["heading", "title", "subtitle", "标题"].iter().any(|h| name.starts_with(h))
}

/// Enter: a new paragraph like this one; an empty line of a list ends the list.
pub fn enter(ed: &mut Editor, styles: &Styles) {
    let empty = ed.is_collapsed() && ed.focus_para().is_some_and(|p| p.content.is_empty());
    if empty && ed.focus_para().is_some_and(|p| styles.list_of(p).is_some()) {
        leave_list(ed, styles);
        return;
    }
    ed.split(&|p, at_end| if at_end && is_heading(styles, p) { Attrs::new() } else { p.attrs.clone() });
}

/// Backspace at the start of a paragraph: in a list first the mark goes.
pub fn start(ed: &mut Editor, styles: &Styles) {
    if ed.focus_para().is_some_and(|p| styles.list_of(p).is_some()) { leave_list(ed, styles) } else { ed.delete(false, false) }
}

fn leave_list(ed: &mut Editor, styles: &Styles) {
    ed.change_paras(&|p| {
        // (a style that is a list has to be told not to be one)
        let none = if styles.has_list(p) { json!({"id": "0", "lvl": 0}) } else { Value::Null };
        p.set("num", none);
    });
}

/// A page begins where the cursor is.
pub fn page_break(ed: &mut Editor) {
    if ed.doc.cell_of(&ed.focus.path).is_some() {
        return;
    }
    ed.together(|ed| {
        ed.insert_atom(Atom::new("page_break", Value::Null));
        ed.split(&|p, _| p.attrs.clone());
    });
}

/// Tab at the start of a line of a list, or over several, makes the level of the list
/// lower. Tells whether it did something.
pub fn tab_in_list(ed: &mut Editor, styles: &Styles, back: bool) -> bool {
    let whole = !ed.is_collapsed() || ed.focus.at == 0;
    let in_list = ed.focus_para().is_some_and(|p| styles.list_of(p).is_some());
    if whole && in_list {
        indent(ed, styles, if back { -1 } else { 1 });
    }
    whole && in_list
}

pub fn set_style(ed: &mut Editor, id: &str) {
    let id = if id.is_empty() { Value::Null } else { json!(id) };
    ed.change_paras(&|p| p.set("style", id.clone()));
}

/// The style of the paragraph with the cursor; empty for the usual one
pub fn style_of(ed: &Editor, styles: &Styles) -> String {
    let (a, _) = ed.range();
    let id = ed.doc.para(&a.path).and_then(|p| p.attr("style")).and_then(Value::as_str).unwrap_or("");
    if id == styles.default { String::new() } else { id.into() }
}

pub const SPACINGS: [f64; 6] = [1.0, 1.15, 1.5, 2.0, 2.5, 3.0];

/// Lines so many times as far apart as usual
pub fn line_spacing(ed: &mut Editor, times: f64) {
    ed.change_paras(&|p| {
        let mut s = p.attr("spacing").and_then(Value::as_object).cloned().unwrap_or_default();
        s.insert("w:line".into(), json!(((240.0 * times).round() as i64).to_string()));
        s.insert("w:lineRule".into(), json!("auto"));
        p.set("spacing", Value::Object(s));
    });
}
pub fn has_spacing(p: &Para, times: f64) -> bool {
    let line = p.attr("spacing").and_then(|s| s["w:line"].as_str()).and_then(|v| v.parse::<f64>().ok());
    line == Some((240.0 * times).round()) && p.attr("spacing").is_none_or(|s| s["w:lineRule"].as_str().is_none_or(|r| r == "auto"))
}

fn number(v: Option<&Value>) -> f64 {
    v.and_then(|v| v.as_str().and_then(|s| s.parse().ok()).or(v.as_f64())).unwrap_or(0.0)
}

pub fn has_first_line(p: &Para) -> bool {
    p.attr("ind").is_some_and(|i| number(i.get("w:firstLineChars")) != 0.0 || number(i.get("w:firstLine")) != 0.0)
}
/// The first line two characters in, as Chinese texts have it; or no more
pub fn first_line(ed: &mut Editor) {
    let on = ed.paras().iter().all(|p| ed.doc.para(p).is_some_and(has_first_line));
    ed.change_paras(&|p| {
        let mut ind = p.attr("ind").and_then(Value::as_object).cloned().unwrap_or_default();
        for k in ["w:firstLine", "w:firstLineChars", "w:hanging", "w:hangingChars"] {
            ind.remove(k);
        }
        if !on {
            ind.insert("w:firstLineChars".into(), json!("200"));
            ind.insert("w:firstLine".into(), json!("420"));
        }
        p.set("ind", if ind.is_empty() { Value::Null } else { Value::Object(ind) });
    });
}

/// Further in or out: a level of a list, or two characters
pub fn indent(ed: &mut Editor, styles: &Styles, by: i64) {
    ed.change_paras(&|p| {
        if let Some((id, level)) = styles.list_of(p) {
            p.set("num", json!({"id": &*id, "lvl": (level as i64 + by).clamp(0, 8)}));
            return;
        }
        let mut ind = p.attr("ind").and_then(Value::as_object).cloned().unwrap_or_default();
        let left = (number(ind.get("w:left").or(ind.get("w:start"))) + by as f64 * 420.0).max(0.0);
        for k in ["w:start", "w:leftChars", "w:startChars", "w:left"] {
            ind.remove(k);
        }
        if left > 0.0 {
            ind.insert("w:left".into(), json!((left.round() as i64).to_string()));
        }
        p.set("ind", if ind.is_empty() { Value::Null } else { Value::Object(ind) });
    });
}

/// The list the first of the selected paragraphs is in, and whether it is one of bullets
pub fn list_now(ed: &Editor, styles: &Styles) -> Option<bool> {
    let (a, _) = ed.range();
    let (id, _) = styles.list_of(ed.doc.para(&a.path)?)?;
    Some(styles.is_bullet(&id))
}

/// Makes a list of the selected paragraphs, or no list if they are one.
pub fn toggle_list(ed: &mut Editor, styles: &mut Styles, file: &mut WordDoc, bullet: bool) {
    let paras = ed.paras();
    let of = |ed: &Editor, styles: &Styles, path: &[usize]| ed.doc.para(path).and_then(|p| styles.list_of(p)).filter(|(id, _)| styles.is_bullet(id) == bullet);
    if paras.iter().all(|p| of(ed, styles, p).is_some()) {
        leave_list(ed, styles);
        return;
    }
    // it joins the list just above; otherwise a numbered one begins at 1 again
    let above = paras.first().and_then(|p| {
        let mut p = p.clone();
        *p.last_mut()? = p.last()?.checked_sub(1)?;
        of(ed, styles, &p)
    });
    let usual = if bullet { styles.bullet.clone() } else { styles.decimal.clone() };
    let id = match above {
        Some((id, _)) => id,
        None if bullet || !is_used(&ed.doc, styles, &usual) => usual,
        None => new_list(styles, file, false),
    };
    let styles = &*styles;
    ed.change_paras(&|p| {
        let level = styles.list_of(p).filter(|(id, _)| styles.is_bullet(id) == bullet).map_or(0, |l| l.1);
        p.set("num", json!({"id": &*id, "lvl": level}));
    });
}
pub fn new_list(styles: &mut Styles, file: &mut WordDoc, bullet: bool) -> std::rc::Rc<str> {
    let id = file.new_list(bullet);
    styles.add_list(&id, bullet);
    id.into()
}
fn is_used(doc: &Doc, styles: &Styles, id: &str) -> bool {
    let mut used = false;
    doc.each_para(&mut |_, _, p| {
        used |= styles.list_of(p).is_some_and(|l| &*l.0 == id);
        !used
    });
    used
}

// ---------------------------------------------------------------- links

/// The link around the cursor or at the beginning of what is selected: its address and
/// from where to where it is
pub fn link_at(ed: &Editor) -> Option<(String, Pos, Pos)> {
    let (a, _) = ed.range();
    let p = ed.doc.para(&a.path)?;
    let has = |m: &Marks| find(m, Kind::Link).cloned();
    let here = p.content.marks_after(a.at).and_then(has).or_else(|| Some(p.content.marks_at(a.at)).as_ref().and_then(has))?;
    // the runs next to each other with the same link
    let (mut from, mut to, mut at) = (None, 0, 0);
    for r in &p.content.runs {
        let same = has(&r.marks).is_some_and(|m| m == here);
        if same {
            from.get_or_insert(at);
            to = at + r.len;
        } else if from.is_some() && to < a.at {
            from = None;
        } else if from.is_some() {
            break;
        }
        at += r.len;
    }
    let address = match here.attrs["href"].as_str() {
        Some(h) if !h.is_empty() => h.to_string(),
        _ => format!("#{}", here.attrs["anchor"].as_str()?),
    };
    Some((address, Pos::new(a.path.clone(), from?), Pos::new(a.path, to)))
}

pub fn set_link(ed: &mut Editor, address: &str, text: &str) {
    let mark = json!({"href": address});
    if !ed.is_collapsed() {
        ed.set_mark(Kind::Link, Some(mark));
        return;
    }
    if let Some((_, from, to)) = link_at(ed) {
        let was = ed.focus.clone();
        ed.select(from, to);
        ed.set_mark(Kind::Link, Some(mark));
        ed.go(was, false);
        return;
    }
    let plain = ed.marks();
    let marks = with(&plain, Kind::Link, Some(mark));
    ed.insert(Content::plain(if text.trim().is_empty() { address } else { text.trim() }, &marks), Step::Other);
    // what is typed after it is no part of it
    ed.stored = Some(with(&plain, Kind::Link, None));
}
pub fn remove_link(ed: &mut Editor) {
    let was = (ed.anchor.clone(), ed.focus.clone());
    if let Some((_, from, to)) = link_at(ed).filter(|_| ed.is_collapsed()) {
        ed.select(from, to);
    }
    ed.set_mark(Kind::Link, None);
    ed.select(was.0, was.1);
}

// ---------------------------------------------------------------- pictures

/// The picture that is selected, and nothing else
pub fn picture(ed: &Editor) -> Option<(&Atom, Pos)> {
    let (a, b) = ed.range();
    if a.path != b.path || b.at != a.at + OBJECT.len_utf8() {
        return None;
    }
    ed.doc.para(&a.path)?.content.atom_at(a.at).filter(|x| x.kind == "image").map(|x| (x, a))
}
/// Gives the atom that is selected other attributes; it stays selected.
pub fn replace_atom(ed: &mut Editor, at: &Pos, atom: Atom) {
    let marks = ed.doc.para(&at.path).and_then(|p| p.content.marks_after(at.at).cloned()).unwrap_or_else(no_marks);
    let end = Pos::new(at.path.clone(), at.at + OBJECT.len_utf8());
    ed.select(at.clone(), end.clone());
    ed.insert(Content::atom(atom, &marks), Step::Other);
    ed.select(at.clone(), end);
}

// ---------------------------------------------------------------- forms

/// Everything in a text that is there to be filled in
pub fn fields(doc: &Doc) -> Vec<Pos> {
    let mut out = Vec::new();
    doc.each_para(&mut |path, _, p| {
        for (i, (at, _)) in p.text().match_indices(OBJECT).enumerate() {
            if p.content.atoms.get(i).is_some_and(|a| a.kind == "control" && a.attrs.get("info").is_none_or(|i| i["locked"] != true)) {
                out.push(Pos::new(path.clone(), at));
            }
        }
        true
    });
    out
}

/// Puts something into a field of a form.
pub fn fill_in(ed: &mut Editor, at: &Pos, value: &Value) -> anyhow::Result<()> {
    let Some(old) = ed.doc.para(&at.path).and_then(|p| p.content.atom_at(at.at)).cloned() else { return Ok(()) };
    let made = offsed::docx::controls::set(old.text("xml"), value)?;
    let mut atom = Atom::new("control", made["attrs"].clone());
    if let Some(up) = old.attrs.get("up") {
        std::rc::Rc::make_mut(&mut atom.attrs).insert("up".into(), up.clone());
    }
    if atom == old {
        return Ok(());
    }
    // its own marks, and those of what it is in
    let was = ed.doc.para(&at.path).and_then(|p| p.content.marks_after(at.at).cloned()).unwrap_or_else(no_marks);
    let mut marks = marks_from(made.get("marks"));
    for k in [Kind::Link, Kind::Change] {
        if let Some(m) = find(&was, k) {
            marks = with(&marks, k, Some(m.attrs.clone()));
        }
    }
    let end = Pos::new(at.path.clone(), at.at + OBJECT.len_utf8());
    ed.select(at.clone(), end.clone());
    ed.insert(Content::atom(atom, &marks), Step::Other);
    ed.go(end, false);
    Ok(())
}

/// The control around a place that still shows a hint, such as "Click here to enter
/// text": where its text is
pub fn hint_around(doc: &Doc, path: &[usize]) -> Option<(Path, String)> {
    (1..path.len()).rev().find_map(|n| match &**doc.block(&path[..n])? {
        Block::Control { attrs, .. } => attrs.get("hint").and_then(Value::as_str).map(|h| (path[..n].to_vec(), h.to_string())),
        _ => None,
    })
}
pub fn text_in(doc: &Doc, control: &Path) -> String {
    match doc.block(control).map(|b| &**b) {
        Some(Block::Control { blocks, .. }) => Doc { blocks: blocks.clone(), page: None }.plain().trim_end_matches('\n').replace(OBJECT, ""),
        _ => String::new(),
    }
}
/// What is typed in place of a hint is not a hint, and not grey.
pub fn leave_hint(ed: &mut Editor) {
    let path = ed.focus.path.clone();
    let Some((control, hint)) = hint_around(&ed.doc, &path) else { return };
    if text_in(&ed.doc, &control) == hint {
        return;
    }
    let grey = |m: &Mark| m.kind == Kind::Other && m.attrs["xml"].as_str().is_some_and(|x| x.contains("w:val=\"PlaceholderText\""));
    let clean = |m: &Marks| -> Marks {
        m.iter()
            .filter_map(|m| {
                if !grey(m) {
                    return Some(m.clone());
                }
                let rest = m.attrs["xml"].as_str().unwrap_or("").replace("<w:rStyle w:val=\"PlaceholderText\"/>", "");
                (!rest.is_empty()).then(|| Mark { attrs: json!({"xml": rest}), ..m.clone() })
            })
            .collect()
    };
    // (a part of the change that was just made, not a step of its own)
    let n = control.len();
    for p in ed.doc.paras().into_iter().filter(|p| p.len() > n && p[..n] == control[..]) {
        if let Some(p) = ed.doc.para_mut(&p) {
            let len = p.text().len();
            p.content.change_marks(0..len, &clean);
        }
    }
    if let Some(Block::Control { attrs, .. }) = ed.doc.block_mut(&control) {
        attrs.remove("hint");
        if let Some(Value::String(shell)) = attrs.get_mut("shell") {
            if let Some(from) = shell.find("<w:showingPlcHdr") {
                if let Some(to) = shell[from..].find("/>") {
                    shell.replace_range(from..from + to + 2, "");
                }
            }
        }
    }
    if let Some(m) = &ed.stored {
        ed.stored = Some(clean(m));
    }
}

// ---------------------------------------------------------------- counting

/// Words and characters: every Chinese character is a word, as Word counts them
pub fn count(doc: &Doc) -> (usize, usize) {
    let (mut words, mut chars) = (0, 0);
    doc.each_para(&mut |_, _, p| {
        let mut inside = false;
        for c in p.text().chars().filter(|c| *c != OBJECT) {
            chars += usize::from(!c.is_whitespace());
            let east = matches!(c, '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{3040}'..='\u{30ff}' | '\u{ac00}'..='\u{d7af}' | '\u{20000}'..='\u{3ffff}');
            if east {
                words += 1;
                inside = false;
            } else if c.is_alphanumeric() {
                words += usize::from(!inside);
                inside = true;
            } else if !(inside && matches!(c, '\'' | '’' | '_' | '-')) {
                inside = false;
            }
        }
        true
    });
    (words, chars)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(text: &str) -> Value {
        json!({"type": "paragraph", "attrs": {}, "content": if text.is_empty() { json!([]) } else { json!([{"type": "text", "text": text}]) }})
    }
    fn styles() -> Styles {
        let level = |f: &str, t: &str| json!({"fmt": f, "text": t, "start": 1, "left": 720, "hanging": 360});
        Styles::parse(&json!({
            "styles": {"default": "Normal", "list": [{"id": "Normal", "name": "Normal", "props": {}}, {"id": "Heading1", "name": "heading 1", "props": {}}, {"id": "Listed", "name": "Listed", "props": {"num": {"id": "7", "lvl": 0}}}]},
            "numbering": {"1": {"levels": [level("bullet", "•"), level("bullet", "o")]}, "2": {"levels": [level("decimal", "%1."), level("lowerLetter", "%2)")]}, "7": {"levels": [level("decimal", "%1.")]}},
            "lists": {"bullet": "1", "decimal": "2"},
        }))
    }
    fn editor(blocks: Vec<Value>) -> Editor {
        Editor::new(Doc::from_json(&json!({"content": blocks})))
    }
    fn nums(ed: &Editor) -> Vec<String> {
        ed.doc.paras().iter().map(|p| ed.doc.para(p).unwrap().attr("num").map_or(String::new(), |n| format!("{}/{}", n["id"].as_str().unwrap(), n["lvl"]))).collect()
    }

    #[test]
    fn lists() {
        let mut file = WordDoc::blank().unwrap();
        let mut st = styles();
        let mut ed = editor(vec![p("a"), p("b"), p("c"), p("d")]);
        ed.select(Pos::new(vec![0], 0), Pos::new(vec![1], 1));
        toggle_list(&mut ed, &mut st, &mut file, false);
        assert_eq!(nums(&ed), ["2/0", "2/0", "", ""]);
        // the next one joins it; one further away begins again
        ed.go(Pos::new(vec![2], 0), false);
        toggle_list(&mut ed, &mut st, &mut file, false);
        assert_eq!(nums(&ed)[2], "2/0");
        toggle_list(&mut ed, &mut st, &mut file, false);
        assert_eq!(nums(&ed)[2], "");
        ed.go(Pos::new(vec![3], 0), false);
        toggle_list(&mut ed, &mut st, &mut file, false);
        assert_ne!(nums(&ed)[3], "2/0");
        assert_eq!(list_now(&ed, &st), Some(false));
        // Tab, Enter on an empty line, Backspace at the start
        assert!(tab_in_list(&mut ed, &st, false));
        assert!(nums(&ed)[3].ends_with("/1"));
        ed.go(Pos::new(vec![1], 1), false);
        enter(&mut ed, &st);
        assert_eq!(nums(&ed)[..3], ["2/0", "2/0", "2/0"]);
        enter(&mut ed, &st);
        assert_eq!((nums(&ed)[2].as_str(), ed.doc.blocks.len()), ("", 5));
        ed.go(Pos::new(vec![0], 0), false);
        start(&mut ed, &st);
        assert_eq!((nums(&ed)[0].as_str(), ed.doc.plain().as_str()), ("", "a\nb\n\nc\nd"));
        // a style with a list
        set_style(&mut ed, "Listed");
        assert_eq!(list_now(&ed, &st), Some(false));
        start(&mut ed, &st);
        assert_eq!((nums(&ed)[0].as_str(), list_now(&ed, &st)), ("0/0", None));
    }

    #[test]
    fn body_text_after_a_heading() {
        let mut ed = editor(vec![p("Title")]);
        set_style(&mut ed, "Heading1");
        ed.go(Pos::new(vec![0], 5), false);
        enter(&mut ed, &styles());
        assert_eq!(style_of(&ed, &styles()), "");
        ed.go(Pos::new(vec![0], 2), false);
        enter(&mut ed, &styles());
        assert_eq!(style_of(&ed, &styles()), "Heading1");
        ed.undo();
        assert_eq!(ed.doc.plain(), "Title\n");
    }

    #[test]
    fn indents_and_spaces() {
        let mut ed = editor(vec![p("a")]);
        indent(&mut ed, &styles(), 1);
        first_line(&mut ed);
        line_spacing(&mut ed, 1.5);
        let q = ed.focus_para().unwrap();
        assert_eq!((q.attr("ind").unwrap()["w:left"].as_str(), has_first_line(q), has_spacing(q, 1.5)), (Some("420"), true, true));
        first_line(&mut ed);
        indent(&mut ed, &styles(), -1);
        assert_eq!(ed.focus_para().unwrap().attr("ind"), None);
    }

    #[test]
    fn links() {
        let mut ed = editor(vec![p("see here now")]);
        ed.select(Pos::new(vec![0], 4), Pos::new(vec![0], 8));
        set_link(&mut ed, "https://a.example", "");
        ed.go(Pos::new(vec![0], 6), false);
        let (address, from, to) = link_at(&ed).unwrap();
        assert_eq!((address.as_str(), from.at, to.at), ("https://a.example", 4, 8));
        set_link(&mut ed, "https://b.example", "");
        assert_eq!(link_at(&ed).unwrap().0, "https://b.example");
        remove_link(&mut ed);
        assert_eq!(link_at(&ed), None);
        ed.go(Pos::new(vec![0], 12), false);
        set_link(&mut ed, "https://c.example", " there");
        ed.type_text("!");
        assert_eq!(ed.doc.plain(), "see here nowthere!");
        assert_eq!(link_at(&ed), None);
    }

    #[test]
    fn breaks_pages_in_one_step() {
        let mut ed = editor(vec![p("ab")]);
        ed.go(Pos::new(vec![0], 1), false);
        page_break(&mut ed);
        assert_eq!((ed.doc.blocks.len(), ed.focus.clone()), (2, Pos::new(vec![1], 0)));
        ed.undo();
        assert_eq!((ed.doc.plain().as_str(), ed.can_undo()), ("ab", false));
    }

    #[test]
    fn counts_words() {
        let ed = editor(vec![p("你好, world it's 3-day"), p("")]);
        assert_eq!(count(&ed.doc), (5, 17));
    }

    #[test]
    fn hints_go_when_something_is_typed() {
        let grey = json!([{"type": "rprx", "attrs": {"xml": "<w:rStyle w:val=\"PlaceholderText\"/>"}}]);
        let control = json!({"type": "sdt", "attrs": {"hint": "Click", "shell": "<w:sdt><w:sdtPr><w:showingPlcHdr/></w:sdtPr></w:sdt>"}, "content": [{"type": "paragraph", "attrs": {}, "content": [{"type": "text", "text": "Click", "marks": grey}]}]});
        let mut ed = editor(vec![control]);
        assert!(hint_around(&ed.doc, &[0, 0]).is_some());
        ed.select(Pos::new(vec![0, 0], 0), Pos::new(vec![0, 0], 5));
        ed.type_text("Hi");
        leave_hint(&mut ed);
        assert_eq!(hint_around(&ed.doc, &[0, 0]), None);
        assert!(ed.marks().is_empty());
        let Block::Control { attrs, .. } = &**ed.doc.block(&[0]).unwrap() else { panic!() };
        assert_eq!(attrs["shell"], "<w:sdt><w:sdtPr></w:sdtPr></w:sdt>");
    }
}
