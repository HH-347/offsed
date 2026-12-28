//! Text with formats, as the core gives it (`src/docx.rs` and `src/pptx.rs`) and takes
//! it back: paragraphs, tables, controls, and what is only carried along.
//!
//! Blocks are shared: a copy of a document costs next to nothing, and only what
//! changes is copied. That is what makes undoing simple.

use serde_json::{Map, Value, json};
use std::ops::Range;
use std::rc::Rc;

pub type Attrs = Map<String, Value>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Color,
    Font,
    Size,
    Bold,
    Italic,
    Highlight,
    Underline,
    Strike,
    Sup,
    Sub,
    Link,
    Change,
    Other,
}

const KINDS: [(&str, Kind); 13] = [
    ("color", Kind::Color),
    ("font", Kind::Font),
    ("size", Kind::Size),
    ("bold", Kind::Bold),
    ("italic", Kind::Italic),
    ("highlight", Kind::Highlight),
    ("underline", Kind::Underline),
    ("strike", Kind::Strike),
    ("sup", Kind::Sup),
    ("sub", Kind::Sub),
    ("link", Kind::Link),
    ("change", Kind::Change),
    ("rprx", Kind::Other),
];

impl Kind {
    fn name(self) -> &'static str {
        KINDS.iter().find(|k| k.1 == self).map_or("", |k| k.0)
    }
    /// Text typed at the end of it has it, too
    fn goes_on(self) -> bool {
        !matches!(self, Kind::Link | Kind::Change)
    }
}

/// A format that a piece of text has
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub kind: Kind,
    pub attrs: Value,
}

/// Sorted by kind, at most one of each
pub type Marks = Rc<[Mark]>;

pub fn no_marks() -> Marks {
    Rc::from([])
}

pub fn marks_from(json: Option<&Value>) -> Marks {
    let mut marks: Vec<Mark> = Vec::new();
    for m in json.and_then(Value::as_array).into_iter().flatten() {
        let Some(kind) = KINDS.iter().find(|k| m["type"] == k.0).map(|k| k.1) else { continue };
        marks.retain(|o| o.kind != kind);
        marks.push(Mark { kind, attrs: m.get("attrs").cloned().unwrap_or(Value::Null) });
    }
    marks.sort_by_key(|m| m.kind);
    marks.into()
}

pub fn marks_to(marks: &[Mark]) -> Value {
    marks.iter().map(|m| if m.attrs.is_null() { json!({"type": m.kind.name()}) } else { json!({"type": m.kind.name(), "attrs": m.attrs}) }).collect()
}

pub fn find(marks: &[Mark], kind: Kind) -> Option<&Mark> {
    marks.iter().find(|m| m.kind == kind)
}

/// The marks with one more, or with one less
pub fn with(marks: &Marks, kind: Kind, attrs: Option<Value>) -> Marks {
    let excluded = match kind {
        Kind::Sup => Some(Kind::Sub),
        Kind::Sub => Some(Kind::Sup),
        _ => None,
    };
    let mut list: Vec<Mark> = marks.iter().filter(|m| m.kind != kind && (attrs.is_none() || Some(m.kind) != excluded)).cloned().collect();
    if let Some(attrs) = attrs {
        list.push(Mark { kind, attrs });
    }
    list.sort_by_key(|m| m.kind);
    list.into()
}

/// Stands for something in the text that is not text
pub const OBJECT: char = '\u{fffc}';

/// Something that takes one place in a paragraph: a picture, a field, a control
#[derive(Clone, Debug, PartialEq)]
pub struct Atom {
    /// "image", "control", "raw" or "page_break"
    pub kind: String,
    pub attrs: Rc<Attrs>,
}

impl Atom {
    pub fn new(kind: &str, attrs: Value) -> Atom {
        let attrs = if let Value::Object(m) = attrs { m } else { Map::new() };
        Atom { kind: kind.into(), attrs: Rc::new(attrs) }
    }
    pub fn text(&self, key: &str) -> &str {
        self.attrs.get(key).and_then(Value::as_str).unwrap_or("")
    }
    pub fn is_page_break(&self) -> bool {
        self.kind == "page_break"
    }
}

/// So many bytes of text with the same marks
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub len: usize,
    pub marks: Marks,
}

/// What is in a paragraph: text, in which a tab is a tab character, a line break a line
/// feed, and everything else an [`OBJECT`] with an entry in `atoms`
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Content {
    pub text: String,
    pub runs: Vec<Run>,
    pub atoms: Vec<Atom>,
}

impl Content {
    pub fn plain(text: &str, marks: &Marks) -> Content {
        let text: String = text.chars().filter(|c| *c != OBJECT).collect();
        Content { runs: vec![Run { len: text.len(), marks: marks.clone() }], text, atoms: Vec::new() }.tidy()
    }
    pub fn atom(atom: Atom, marks: &Marks) -> Content {
        Content { text: OBJECT.into(), runs: vec![Run { len: OBJECT.len_utf8(), marks: marks.clone() }], atoms: vec![atom] }
    }
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
    /// The number of the atom at a place, or that the next one after it has
    pub fn atom_index(&self, at: usize) -> usize {
        self.text[..at].matches(OBJECT).count()
    }
    pub fn atom_at(&self, at: usize) -> Option<&Atom> {
        self.text[at..].starts_with(OBJECT).then(|| self.atoms.get(self.atom_index(at))).flatten()
    }

    fn tidy(mut self) -> Content {
        self.runs.retain(|r| r.len > 0);
        let mut i = 1;
        while i < self.runs.len() {
            if self.runs[i].marks == self.runs[i - 1].marks {
                self.runs[i - 1].len += self.runs[i].len;
                self.runs.remove(i);
            } else {
                i += 1;
            }
        }
        self
    }

    pub fn slice(&self, range: Range<usize>) -> Content {
        let mut runs = Vec::new();
        let mut at = 0;
        for r in &self.runs {
            let (a, b) = (at.max(range.start), (at + r.len).min(range.end));
            if a < b {
                runs.push(Run { len: b - a, marks: r.marks.clone() });
            }
            at += r.len;
        }
        let atoms = self.atoms[self.atom_index(range.start)..self.atom_index(range.end)].to_vec();
        Content { text: self.text[range].to_string(), runs, atoms }
    }
    pub fn append(&mut self, other: Content) {
        self.text.push_str(&other.text);
        self.runs.extend(other.runs);
        self.atoms.extend(other.atoms);
        *self = std::mem::take(self).tidy();
    }
    /// Puts something else in place of a part.
    pub fn replace(&mut self, range: Range<usize>, with: Content) {
        let after = self.slice(range.end..self.text.len());
        *self = self.slice(0..range.start);
        self.append(with);
        self.append(after);
    }

    /// The marks of text that is typed at a place
    pub fn marks_at(&self, at: usize) -> Marks {
        let mut end = 0;
        for (i, r) in self.runs.iter().enumerate() {
            end += r.len;
            if at < end || (at == end && i + 1 == self.runs.len()) || (at == end && at > 0) {
                if at < end && at > end - r.len {
                    return r.marks.clone(); // in the middle of it
                }
                let next = if at == end { self.runs.get(i + 1).map(|r| &r.marks) } else { None };
                if at > 0 && r.marks.iter().any(|m| !m.kind.goes_on() && !next.is_some_and(|n| n.contains(m))) {
                    return r.marks.iter().filter(|m| m.kind.goes_on() || next.is_some_and(|n| n.contains(m))).cloned().collect();
                }
                return r.marks.clone();
            }
        }
        no_marks()
    }
    /// The marks of the character after a place
    pub fn marks_after(&self, at: usize) -> Option<&Marks> {
        let mut end = 0;
        self.runs.iter().find(|r| {
            end += r.len;
            at < end
        }).map(|r| &r.marks)
    }

    pub fn change_marks(&mut self, range: Range<usize>, change: &dyn Fn(&Marks) -> Marks) {
        let mut runs = Vec::new();
        let mut at = 0;
        for r in &self.runs {
            let (a, b) = (at.max(range.start).min(at + r.len), (at + r.len).min(range.end).max(at));
            if a < b {
                runs.push(Run { len: a - at, marks: r.marks.clone() });
                runs.push(Run { len: b - a, marks: change(&r.marks) });
                runs.push(Run { len: at + r.len - b, marks: r.marks.clone() });
            } else {
                runs.push(r.clone());
            }
            at += r.len;
        }
        self.runs = runs;
        *self = std::mem::take(self).tidy();
    }

    fn from_json(list: Option<&Value>) -> Content {
        let mut c = Content::default();
        for n in list.and_then(Value::as_array).into_iter().flatten() {
            let marks = marks_from(n.get("marks"));
            let kind = n["type"].as_str().unwrap_or("");
            let before = c.text.len();
            match kind {
                "text" => c.text.extend(n["text"].as_str().unwrap_or("").chars().filter(|x| *x != OBJECT)),
                "tab" => c.text.push('\t'),
                "hard_break" => c.text.push('\n'),
                _ => {
                    c.text.push(OBJECT);
                    c.atoms.push(Atom::new(kind, n.get("attrs").cloned().unwrap_or(Value::Null)));
                }
            }
            c.runs.push(Run { len: c.text.len() - before, marks });
        }
        c.tidy()
    }

    fn to_json(&self) -> Vec<Value> {
        let mut out = Vec::new();
        let mut at = 0;
        let mut atoms = self.atoms.iter();
        for r in &self.runs {
            let marks = (!r.marks.is_empty()).then(|| marks_to(&r.marks));
            let mut add = |mut node: Value| {
                if let Some(m) = &marks {
                    node["marks"] = m.clone();
                }
                out.push(node);
            };
            let mut rest = &self.text[at..at + r.len];
            while !rest.is_empty() {
                let to = rest.find([OBJECT, '\t', '\n']).unwrap_or(rest.len());
                if to > 0 {
                    add(json!({"type": "text", "text": &rest[..to]}));
                }
                rest = &rest[to..];
                let Some(c) = rest.chars().next() else { break };
                match c {
                    '\t' => add(json!({"type": "tab"})),
                    '\n' => add(json!({"type": "hard_break"})),
                    _ => {
                        if let Some(a) = atoms.next() {
                            add(if a.attrs.is_empty() { json!({"type": a.kind}) } else { json!({"type": a.kind, "attrs": *a.attrs}) });
                        }
                    }
                }
                rest = &rest[c.len_utf8()..];
            }
            at += r.len;
        }
        out
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Para {
    pub attrs: Attrs,
    pub content: Content,
}

impl Para {
    pub fn new(attrs: Attrs) -> Para {
        Para { attrs, content: Content::default() }
    }
    pub fn text(&self) -> &str {
        &self.content.text
    }
    pub fn attr(&self, key: &str) -> Option<&Value> {
        self.attrs.get(key).filter(|v| !v.is_null())
    }
    pub fn set(&mut self, key: &str, value: Value) {
        self.attrs.insert(key.into(), value);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub attrs: Attrs,
    pub blocks: Blocks,
}

impl Cell {
    pub fn columns(&self) -> usize {
        self.attrs.get("colspan").and_then(Value::as_u64).unwrap_or(1).max(1) as usize
    }
    /// It goes on from the cell above
    pub fn is_continued(&self) -> bool {
        self.attrs.get("vmerge").is_some_and(|v| v == "continue")
    }
    /// There is no cell here in the file, as long as nothing is in it
    pub fn is_gap(&self) -> bool {
        self.attrs.get("skip").is_some_and(|v| !v.is_null() && v != false)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub attrs: Attrs,
    pub cells: Vec<Cell>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Table {
    pub attrs: Attrs,
    /// (shared like blocks, so that a change in one does not copy a long table)
    pub rows: Vec<Rc<Row>>,
}

impl Table {
    pub fn columns(&self) -> usize {
        self.rows.iter().map(|r| r.cells.iter().map(Cell::columns).sum()).max().unwrap_or(0)
    }
    /// The widths of its columns, in twentieths of a point
    pub fn grid(&self) -> Vec<f64> {
        self.attrs.get("grid").and_then(Value::as_array).map(|g| g.iter().filter_map(Value::as_f64).collect()).unwrap_or_default()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Block {
    Para(Para),
    Table(Table),
    /// A control around paragraphs and tables
    Control { attrs: Attrs, blocks: Blocks },
    /// Carried along as it is
    Raw { attrs: Attrs },
}

pub type Blocks = Vec<Rc<Block>>;

fn attrs_of(v: &Value) -> Attrs {
    v.get("attrs").and_then(Value::as_object).cloned().unwrap_or_default()
}

pub fn blocks_from(json: Option<&Value>) -> Blocks {
    json.and_then(Value::as_array).into_iter().flatten().filter_map(|b| Block::from_json(b).map(Rc::new)).collect()
}
pub fn blocks_to(blocks: &Blocks) -> Value {
    blocks.iter().map(|b| b.to_json()).collect()
}

impl Block {
    fn from_json(v: &Value) -> Option<Block> {
        let attrs = attrs_of(v);
        Some(match v["type"].as_str()? {
            "paragraph" => Block::Para(Para { attrs, content: Content::from_json(v.get("content")) }),
            "table" => {
                let cell = |c: &Value| Cell { attrs: attrs_of(c), blocks: blocks_from(c.get("content")) };
                let row = |r: &Value| Rc::new(Row { attrs: attrs_of(r), cells: r["content"].as_array().into_iter().flatten().map(cell).collect() });
                Block::Table(Table { attrs, rows: v["content"].as_array().into_iter().flatten().map(row).collect() })
            }
            "sdt" => Block::Control { attrs, blocks: blocks_from(v.get("content")) },
            "raw_block" => Block::Raw { attrs },
            _ => return None,
        })
    }
    fn to_json(&self) -> Value {
        match self {
            Block::Para(p) => {
                let content = p.content.to_json();
                let mut v = json!({"type": "paragraph", "attrs": p.attrs});
                if !content.is_empty() {
                    v["content"] = Value::Array(content);
                }
                v
            }
            Block::Table(t) => {
                let cell = |c: &Cell| json!({"type": "table_cell", "attrs": c.attrs, "content": blocks_to(&c.blocks)});
                let row = |r: &Rc<Row>| json!({"type": "table_row", "attrs": r.attrs, "content": r.cells.iter().map(cell).collect::<Vec<_>>()});
                json!({"type": "table", "attrs": t.attrs, "content": t.rows.iter().map(row).collect::<Vec<_>>()})
            }
            Block::Control { attrs, blocks } => json!({"type": "sdt", "attrs": attrs, "content": blocks_to(blocks)}),
            Block::Raw { attrs } => json!({"type": "raw_block", "attrs": attrs}),
        }
    }
    pub fn para(&self) -> Option<&Para> {
        if let Block::Para(p) = self { Some(p) } else { None }
    }
}

pub fn para(p: Para) -> Rc<Block> {
    Rc::new(Block::Para(p))
}

/// The way to a block: its number, and for one in a table those of the row, of the cell
/// and in the cell; for one in a control the number in it
pub type Path = Vec<usize>;

/// A place in the text. Earlier ones are smaller.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Pos {
    pub path: Path,
    pub at: usize,
}

impl Pos {
    pub fn new(path: Path, at: usize) -> Pos {
        Pos { path, at }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Doc {
    pub blocks: Blocks,
    /// The paper of a Word document (of its last section): a change of it is one of the text
    pub page: Option<Rc<Value>>,
}

impl Doc {
    pub fn from_json(v: &Value) -> Doc {
        let mut blocks = blocks_from(v.get("content"));
        if blocks.is_empty() {
            blocks.push(para(Para::default()));
        }
        Doc { blocks, page: None }
    }
    pub fn to_json(&self) -> Value {
        json!({"type": "doc", "content": blocks_to(&self.blocks)})
    }
    /// Is it the very same one, without looking into it?
    pub fn is_same(&self, other: &Doc) -> bool {
        let page = match (&self.page, &other.page) {
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            (a, b) => a.is_none() && b.is_none(),
        };
        page && self.blocks.len() == other.blocks.len() && self.blocks.iter().zip(&other.blocks).all(|(a, b)| Rc::ptr_eq(a, b))
    }

    /// The block at the end of a path
    pub fn block(&self, path: &[usize]) -> Option<&Rc<Block>> {
        let mut list = &self.blocks;
        let mut rest = path;
        loop {
            let b = list.get(*rest.first()?)?;
            rest = &rest[1..];
            if rest.is_empty() {
                return Some(b);
            }
            match &**b {
                Block::Table(t) => {
                    list = &t.rows.get(*rest.first()?)?.cells.get(*rest.get(1)?)?.blocks;
                    rest = &rest[2..];
                }
                Block::Control { blocks, .. } => list = blocks,
                _ => return None,
            }
        }
    }
    /// The blocks among which the one at the end of a path is
    pub fn list(&self, path: &[usize]) -> Option<&Blocks> {
        let mut list = &self.blocks;
        let mut rest = path;
        while rest.len() > 1 {
            let b = list.get(rest[0])?;
            rest = &rest[1..];
            match &**b {
                Block::Table(t) => {
                    list = &t.rows.get(rest[0])?.cells.get(*rest.get(1)?)?.blocks;
                    rest = &rest[2..];
                }
                Block::Control { blocks, .. } => list = blocks,
                _ => return None,
            }
        }
        Some(list)
    }
    pub fn list_mut(&mut self, path: &[usize]) -> Option<&mut Blocks> {
        let mut list = &mut self.blocks;
        let mut rest = path;
        while rest.len() > 1 {
            let b = list.get_mut(rest[0])?;
            rest = &rest[1..];
            match Rc::make_mut(b) {
                Block::Table(t) => {
                    list = &mut Rc::make_mut(t.rows.get_mut(rest[0])?).cells.get_mut(*rest.get(1)?)?.blocks;
                    rest = &rest[2..];
                }
                Block::Control { blocks, .. } => list = blocks,
                _ => return None,
            }
        }
        Some(list)
    }
    pub fn block_mut(&mut self, path: &[usize]) -> Option<&mut Block> {
        let last = *path.last()?;
        self.list_mut(path)?.get_mut(last).map(Rc::make_mut)
    }
    pub fn para(&self, path: &[usize]) -> Option<&Para> {
        self.block(path)?.para()
    }
    pub fn para_mut(&mut self, path: &[usize]) -> Option<&mut Para> {
        match self.block_mut(path)? {
            Block::Para(p) => Some(p),
            _ => None,
        }
    }

    /// Goes through all paragraphs, in the order of the text. `visit` tells whether to go on.
    pub fn each_para<'a>(&'a self, visit: &mut dyn FnMut(&Path, &'a Rc<Block>, &'a Para) -> bool) {
        fn walk<'a>(list: &'a Blocks, path: &mut Path, visit: &mut dyn FnMut(&Path, &'a Rc<Block>, &'a Para) -> bool) -> bool {
            for (i, b) in list.iter().enumerate() {
                path.push(i);
                let go_on = match &**b {
                    Block::Para(p) => visit(path, b, p),
                    Block::Table(t) => t.rows.iter().enumerate().all(|(r, row)| {
                        row.cells.iter().enumerate().all(|(c, cell)| {
                            path.extend([r, c]);
                            let on = walk(&cell.blocks, path, visit);
                            path.truncate(path.len() - 2);
                            on
                        })
                    }),
                    Block::Control { blocks, .. } => walk(blocks, path, visit),
                    Block::Raw { .. } => true,
                };
                path.pop();
                if !go_on {
                    return false;
                }
            }
            true
        }
        walk(&self.blocks, &mut Vec::new(), visit);
    }
    pub fn paras(&self) -> Vec<Path> {
        let mut out = Vec::new();
        self.each_para(&mut |path, _, _| {
            out.push(path.clone());
            true
        });
        out
    }
    /// The paths of the paragraphs from one place to another
    pub fn between(&self, from: &Path, to: &Path) -> Vec<Path> {
        let mut out = Vec::new();
        self.each_para(&mut |path, _, _| {
            if path >= from && path <= to {
                out.push(path.clone());
            }
            path <= to
        });
        out
    }
    pub fn first(&self) -> Path {
        let mut found = vec![0];
        self.each_para(&mut |path, _, _| {
            found = path.clone();
            false
        });
        found
    }
    pub fn last(&self) -> Path {
        let mut found = vec![0];
        // (from behind, it is in the last block that has one)
        for i in (0..self.blocks.len()).rev() {
            let one = Doc { blocks: vec![self.blocks[i].clone()], page: None };
            if let Some(mut p) = one.paras().pop() {
                p[0] = i;
                found = p;
                break;
            }
        }
        found
    }
    /// The paragraph before or after another one
    pub fn next(&self, path: &Path, forward: bool) -> Option<Path> {
        // most of the time it is a neighbour
        let mut near = path.clone();
        if let Some(i) = path.last().and_then(|l| if forward { l.checked_add(1) } else { l.checked_sub(1) }) {
            *near.last_mut()? = i;
            if self.para(&near).is_some() {
                return Some(near);
            }
        }
        let mut before = None;
        let mut found = None;
        self.each_para(&mut |p, _, _| {
            if forward {
                if p > path {
                    found = Some(p.clone());
                    return false;
                }
            } else if p >= path {
                found = before.take();
                return false;
            } else {
                before = Some(p.clone());
            }
            true
        });
        found
    }
    pub fn start(&self) -> Pos {
        Pos::new(self.first(), 0)
    }
    pub fn end(&self) -> Pos {
        let path = self.last();
        let at = self.para(&path).map_or(0, |p| p.text().len());
        Pos::new(path, at)
    }

    /// The innermost cell a path goes through: the path of its table, the row and the cell
    pub fn cell_of(&self, path: &[usize]) -> Option<(Path, usize, usize)> {
        let mut n = path.len();
        while n >= 4 {
            let table = &path[..n - 3];
            if let Some(Block::Table(_)) = self.block(table).map(|b| &**b) {
                return Some((table.to_vec(), path[n - 3], path[n - 2]));
            }
            n -= 1;
        }
        None
    }
    pub fn table(&self, path: &[usize]) -> Option<&Table> {
        match &**self.block(path)? {
            Block::Table(t) => Some(t),
            _ => None,
        }
    }

    /// The text, a line for each paragraph
    pub fn plain(&self) -> String {
        let mut out = String::new();
        let mut first = true;
        self.each_para(&mut |_, _, p| {
            if !std::mem::take(&mut first) {
                out.push('\n');
            }
            out.extend(p.text().chars().filter(|c| *c != OBJECT));
            true
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Value {
        json!({"type": "doc", "content": [
            {"type": "paragraph", "attrs": {"style": "Title"}, "content": [
                {"type": "text", "text": "One "},
                {"type": "text", "text": "two", "marks": [{"type": "bold", "attrs": {"on": true}}, {"type": "sup"}]},
                {"type": "tab"},
                {"type": "image", "attrs": {"rid": "rId5", "cx": 100, "cy": 50}},
                {"type": "hard_break"},
                {"type": "text", "text": "三"}]},
            {"type": "table", "attrs": {"grid": [100, 200]}, "content": [
                {"type": "table_row", "attrs": {}, "content": [
                    {"type": "table_cell", "attrs": {}, "content": [{"type": "paragraph", "attrs": {}, "content": [{"type": "text", "text": "a"}]}]},
                    {"type": "table_cell", "attrs": {}, "content": [{"type": "paragraph", "attrs": {}}, {"type": "paragraph", "attrs": {}, "content": [{"type": "text", "text": "b"}]}]}]}]},
            {"type": "sdt", "attrs": {"shell": "x"}, "content": [{"type": "paragraph", "attrs": {}, "content": [{"type": "text", "text": "in"}]}]},
            {"type": "raw_block", "attrs": {"xml": "<x/>"}},
            {"type": "paragraph", "attrs": {}, "content": [{"type": "text", "text": "end"}]}]})
    }

    #[test]
    fn goes_there_and_back() {
        let d = Doc::from_json(&sample());
        assert_eq!(d.to_json(), sample());
        let p = d.para(&[0]).unwrap();
        assert_eq!(p.text(), "One two\t\u{fffc}\n三");
        assert_eq!(p.content.atom_at(8).unwrap().text("rid"), "rId5");
        assert_eq!(d.plain(), "One two\t\n三\na\n\nb\nin\nend");
    }

    #[test]
    fn finds_its_way() {
        let d = Doc::from_json(&sample());
        assert_eq!(d.paras(), [vec![0], vec![1, 0, 0, 0], vec![1, 0, 1, 0], vec![1, 0, 1, 1], vec![2, 0], vec![4]]);
        assert_eq!((d.first(), d.last()), (vec![0], vec![4]));
        assert_eq!(d.next(&vec![0], true), Some(vec![1, 0, 0, 0]));
        assert_eq!(d.next(&vec![4], false), Some(vec![2, 0]));
        assert_eq!(d.next(&vec![1, 0, 1, 1], false), Some(vec![1, 0, 1, 0]));
        assert_eq!(d.next(&vec![4], true), None);
        assert_eq!(d.cell_of(&[1, 0, 1, 1]), Some((vec![1], 0, 1)));
        assert_eq!(d.cell_of(&[2, 0]), None);
        assert_eq!(d.list(&[1, 0, 1, 1]).unwrap().len(), 2);
        assert_eq!(d.list(&[2, 0]).unwrap().len(), 1);
        assert_eq!(d.between(&vec![1, 0, 1, 0], &vec![2, 0]).len(), 3);
        assert!(Pos::new(vec![1, 0, 0, 0], 5) < Pos::new(vec![1, 0, 1, 0], 0));
    }

    #[test]
    fn changes_content() {
        let bold = with(&no_marks(), Kind::Bold, Some(json!({"on": true})));
        let mut c = Content::plain("hello world", &no_marks());
        c.change_marks(0..5, &|m| with(m, Kind::Bold, Some(json!({"on": true}))));
        assert_eq!(c.runs.len(), 2);
        assert_eq!(c.marks_at(0), bold);
        assert_eq!(c.marks_at(5), bold);
        assert_eq!(c.marks_at(6), no_marks());
        c.replace(3..8, Content::atom(Atom::new("image", json!({"rid": "x"})), &no_marks()));
        assert_eq!((c.text.as_str(), c.atoms.len(), c.runs.len()), ("hel\u{fffc}rld", 1, 2));
        c.replace(3..6, Content::default());
        assert_eq!((c.text.as_str(), c.atoms.len()), ("helrld", 0));
        // text after a link is not part of it
        let mut l = Content::plain("site", &with(&bold, Kind::Link, Some(json!({"href": "x"}))));
        assert_eq!(l.marks_at(4), bold);
        assert_eq!(l.marks_at(2).len(), 2);
        l.append(Content::plain("!", &no_marks()));
        assert_eq!(l.marks_at(4), bold);
        let raised = with(&with(&no_marks(), Kind::Sup, Some(Value::Null)), Kind::Sub, Some(Value::Null));
        assert_eq!(raised.len(), 1);
    }

    #[test]
    fn copies_only_what_changes() {
        let a = Doc::from_json(&sample());
        let mut b = a.clone();
        assert!(a.is_same(&b));
        b.para_mut(&[1, 0, 1, 1]).unwrap().set("align", json!("center"));
        assert!(!a.is_same(&b) && Rc::ptr_eq(&a.blocks[0], &b.blocks[0]) && !Rc::ptr_eq(&a.blocks[1], &b.blocks[1]));
        assert_eq!(a.para(&[1, 0, 1, 1]).unwrap().attr("align"), None);
    }
}
