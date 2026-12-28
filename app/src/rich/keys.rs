//! The keyboard for a text: typing, moving, selecting, and the usual shortcuts.

use super::doc::{Doc, Pos};
use super::edit::Editor;
use super::format::Command;
use super::lines::Align;
use egui::{Event, ImeEvent, Key, Pos2, Rect, Ui};

/// Knows where the letters of a text are. It is asked with the text as it is now.
pub trait Places {
    /// Where the cursor stands
    fn caret(&mut self, doc: &Doc, at: &Pos, at_line_end: bool) -> Option<Rect>;
    /// The place on the next line below or above that is as far right as `x`
    fn beside_line(&mut self, doc: &Doc, at: &Pos, at_line_end: bool, x: f32, down: bool) -> Option<(Pos, bool)>;
    /// Where the line begins and ends
    fn line_ends(&mut self, doc: &Doc, at: &Pos, at_line_end: bool) -> Option<(Pos, Pos)>;
    /// The place closest to a point
    fn hit(&mut self, doc: &Doc, p: Pos2) -> Option<(Pos, bool)>;
    /// How far PageUp and PageDown go
    fn page(&self) -> f32;
}

/// What a key asks for that is not a matter of the text alone
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Format(Command),
    Enter,
    /// A new line in the same paragraph
    Break,
    PageBreak,
    Tab { back: bool },
    /// Backspace at the beginning of a paragraph
    Start,
    Escape,
    Copy,
    Cut,
    Paste { plain: bool },
    Undo,
    Redo,
    Link,
    /// A key this knows nothing of
    Other(Key, egui::Modifiers),
}

/// Does what was typed. Gives what is left to do, in the order it was pressed; `act` is
/// called for it at once, so that what comes next finds the text as it is then.
pub fn typing(ui: &Ui, ed: &mut Editor, places: &mut dyn Places, act: &mut dyn FnMut(&mut Editor, &mut dyn Places, Act)) {
    for event in ui.input(|i| i.events.clone()) {
        match event {
            Event::Text(text) if !text.is_empty() && !text.chars().any(char::is_control) => {
                if ed.composing > 0 {
                    ed.compose("", true);
                }
                ed.type_text(&text);
            }
            Event::Ime(ImeEvent::Preedit { text, .. }) => ed.compose(&text, false),
            Event::Ime(ImeEvent::Commit(text)) => {
                if ed.composing > 0 { ed.compose(&text, true) } else if !text.is_empty() { ed.type_text(&text) }
            }
            Event::Copy => act(ed, places, Act::Copy),
            Event::Cut => act(ed, places, Act::Cut),
            Event::Paste(_) | Event::PasteImage(_) => act(ed, places, Act::Paste { plain: false }),
            Event::Key { key, pressed: true, modifiers, .. } if ed.composing == 0 => press(ed, places, key, modifiers, act),
            _ => {}
        }
    }
}

fn press(ed: &mut Editor, places: &mut dyn Places, key: Key, m: egui::Modifiers, act: &mut dyn FnMut(&mut Editor, &mut dyn Places, Act)) {
    let (ctrl, shift) = (m.command, m.shift);
    let format = match (key, ctrl, shift, m.alt) {
        (Key::B, true, false, false) => Some(Command::Bold),
        (Key::I, true, false, false) => Some(Command::Italic),
        (Key::U, true, false, false) => Some(Command::Underline),
        (Key::E, true, false, false) => Some(Command::Align(Align::Center)),
        (Key::L, true, false, false) => Some(Command::Align(Align::Left)),
        (Key::R, true, false, false) => Some(Command::Align(Align::Right)),
        (Key::J, true, false, false) => Some(Command::Align(Align::Justify)),
        (Key::CloseBracket, true, false, false) | (Key::Period, true, true, false) => Some(Command::Larger),
        (Key::OpenBracket, true, false, false) | (Key::Comma, true, true, false) => Some(Command::Smaller),
        (Key::Equals, true, false, false) => Some(Command::Lowered),
        (Key::Equals | Key::Plus, true, true, false) => Some(Command::Raised),
        (Key::Space, true, false, false) => Some(Command::Clear),
        _ => None,
    };
    if let Some(f) = format {
        act(ed, places, Act::Format(f));
        return;
    }
    let go = |ed: &mut Editor, to: Pos, at_end: bool| {
        ed.go(to, shift);
        ed.at_line_end = at_end;
    };
    match key {
        Key::ArrowLeft => ed.move_by(false, ctrl, shift),
        Key::ArrowRight => ed.move_by(true, ctrl, shift),
        Key::ArrowUp | Key::ArrowDown if ctrl => {
            // to the beginning of this paragraph, or of the one before or after it
            let down = key == Key::ArrowDown;
            let here = Pos::new(ed.focus.path.clone(), 0);
            let to = if down || ed.focus.at == 0 { ed.doc.next(&here.path, down).map(|p| Pos::new(p, 0)) } else { Some(here) };
            let to = to.unwrap_or_else(|| if down { ed.doc.end() } else { ed.doc.start() });
            go(ed, to, false);
        }
        Key::ArrowUp | Key::ArrowDown => {
            let down = key == Key::ArrowDown;
            if !shift && !ed.is_collapsed() {
                // from the end of the selection that is nearer
                let (a, b) = ed.range();
                let goal = ed.goal;
                ed.go(if down { b } else { a }, false);
                ed.goal = goal;
            }
            let Some(x) = ed.goal.or_else(|| places.caret(&ed.doc, &ed.focus, ed.at_line_end).map(|r| r.min.x)) else { return };
            match places.beside_line(&ed.doc, &ed.focus, ed.at_line_end, x, down) {
                Some((to, end)) => go(ed, to, end),
                None => {
                    let to = places.line_ends(&ed.doc, &ed.focus, ed.at_line_end).map(|(a, b)| if down { b } else { a });
                    if let Some(to) = to {
                        go(ed, to, false);
                    }
                }
            }
            ed.goal = Some(x);
        }
        Key::PageUp | Key::PageDown => {
            let Some(c) = places.caret(&ed.doc, &ed.focus, ed.at_line_end) else { return };
            let x = ed.goal.unwrap_or(c.min.x);
            let by = if key == Key::PageDown { places.page() } else { -places.page() };
            if let Some((to, end)) = places.hit(&ed.doc, Pos2::new(x, c.center().y + by)) {
                go(ed, to, end);
            }
            ed.goal = Some(x);
        }
        Key::Home if ctrl => go(ed, ed.doc.start(), false),
        Key::End if ctrl => go(ed, ed.doc.end(), false),
        Key::Home | Key::End => {
            if let Some((a, b)) = places.line_ends(&ed.doc, &ed.focus, ed.at_line_end) {
                let end = key == Key::End;
                go(ed, if end { b } else { a }, end);
            }
        }
        Key::Backspace if ed.is_collapsed() && ed.focus.at == 0 => act(ed, places, Act::Start),
        Key::Backspace => ed.delete(false, ctrl),
        Key::Delete if shift => act(ed, places, Act::Cut),
        Key::Delete => ed.delete(true, ctrl),
        Key::Enter if ctrl => act(ed, places, Act::PageBreak),
        Key::Enter if shift => act(ed, places, Act::Break),
        Key::Enter => act(ed, places, Act::Enter),
        Key::Tab if !ctrl => act(ed, places, Act::Tab { back: shift }),
        Key::Escape => act(ed, places, Act::Escape),
        Key::A if ctrl => ed.select_all(),
        Key::Z if ctrl && shift => act(ed, places, Act::Redo),
        Key::Z if ctrl => act(ed, places, Act::Undo),
        Key::Y if ctrl => act(ed, places, Act::Redo),
        Key::K if ctrl => act(ed, places, Act::Link),
        Key::V if ctrl && shift => act(ed, places, Act::Paste { plain: true }),
        Key::Insert if shift => act(ed, places, Act::Paste { plain: false }),
        Key::Insert if ctrl => act(ed, places, Act::Copy),
        _ => act(ed, places, Act::Other(key, m)),
    }
}
