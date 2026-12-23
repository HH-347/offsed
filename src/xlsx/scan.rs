//! Reads the cells of a sheet without building a tree: a big sheet has
//! hundreds of thousands of them, and nearly all are copied as they are.

use super::Px;
use std::ops::Range;

#[derive(Clone, Copy, Debug)]
pub struct Cell<'a> {
    pub col: u32,
    /// the whole `<c ...>...</c>`
    pub raw: &'a str,
    pub attrs: &'a str,
    pub inner: &'a str,
}

#[derive(Clone, Debug)]
pub struct Row<'a> {
    pub n: u32,
    pub raw: &'a str,
    pub attrs: &'a str,
    pub cells: Range<usize>,
}

#[derive(Default, Debug)]
pub struct Data<'a> {
    /// in ascending order
    pub rows: Vec<Row<'a>>,
    pub cells: Vec<Cell<'a>>,
}

/// A sheet split into its cells and what is around them.
pub struct Sheet<'a> {
    pub px: Px,
    /// up to `<sheetData`
    pub head: &'a str,
    /// everything between `<sheetData>` and `</sheetData>`
    pub body: &'a str,
    /// after `</sheetData>`
    pub tail: &'a str,
}

/// The attributes of a tag, without the entities resolved.
pub fn attrs(s: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut rest = s;
    std::iter::from_fn(move || {
        rest = rest.trim_start();
        let eq = rest.find('=')?;
        let name = rest[..eq].trim_end();
        let after = rest[eq + 1..].trim_start();
        let q = after.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        let end = after[1..].find(q)?;
        let value = &after[1..1 + end];
        rest = &after[end + 2..];
        Some((name, value))
    })
}

pub fn attr<'a>(s: &'a str, name: &str) -> Option<&'a str> {
    attrs(s).find(|(k, _)| *k == name).map(|(_, v)| v)
}

/// The end of the tag that starts at `at`: past the `>`.
fn tag_end(b: &[u8], at: usize) -> Option<usize> {
    let mut i = at + 1;
    while i < b.len() {
        match b[i] {
            b'>' => return Some(i + 1),
            q @ (b'"' | b'\'') => {
                i += 1;
                while i < b.len() && b[i] != q {
                    i += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// The next tag at or after `from`, skipping comments and the like:
/// (start, end, name, attributes, closes itself).
struct Tag<'a> {
    start: usize,
    end: usize,
    name: &'a str,
    attrs: &'a str,
    empty: bool,
}

fn next_tag(s: &str, from: usize) -> Option<Tag<'_>> {
    let b = s.as_bytes();
    let mut i = from;
    loop {
        i += s.get(i..)?.find('<')?;
        let rest = &s[i..];
        if rest.starts_with("<!--") {
            i += rest.find("-->")? + 3;
        } else if rest.starts_with("<![CDATA[") {
            i += rest.find("]]>")? + 3;
        } else if rest.starts_with("<?") {
            i += rest.find("?>")? + 2;
        } else {
            break;
        }
    }
    let end = tag_end(b, i)?;
    let empty = b[end - 2] == b'/';
    let inner = &s[i + 1..end - if empty { 2 } else { 1 }];
    let n = inner
        .bytes()
        .position(|c| c.is_ascii_whitespace())
        .unwrap_or(inner.len());
    Some(Tag {
        start: i,
        end,
        name: &inner[..n],
        attrs: &inner[n..],
        empty,
    })
}

pub fn split<'a>(xml: &'a str) -> Option<Sheet<'a>> {
    // the root element says which prefix the part uses
    let root = next_tag(xml, 0)?;
    let px = Px::of(root.name);
    let open = px.name("sheetData");
    let mut at = root.end;
    loop {
        let t = next_tag(xml, at)?;
        if t.name == open {
            if t.empty {
                return Some(Sheet {
                    px,
                    head: &xml[..t.start],
                    body: "",
                    tail: &xml[t.end..],
                });
            }
            let close = format!("</{open}");
            let e = t.end + xml[t.end..].find(&close)?;
            let e2 = tag_end(xml.as_bytes(), e)?;
            return Some(Sheet {
                px,
                head: &xml[..t.start],
                body: &xml[t.end..e],
                tail: &xml[e2..],
            });
        }
        at = t.end;
    }
}

/// The rows and cells in `body`. Positions that are not written (they are
/// optional) follow from the ones before.
pub fn data<'a>(body: &'a str, px: &Px) -> Data<'a> {
    let (row_tag, cell_tag) = (px.name("row"), px.name("c"));
    let row_close = format!("</{row_tag}");
    let cell_close = format!("</{cell_tag}>");
    let mut d = Data::default();
    let mut at = 0;
    let mut last_row = 0;
    while let Some(t) = next_tag(body, at) {
        at = t.end;
        if t.name != row_tag {
            continue;
        }
        let n = attr(t.attrs, "r")
            .and_then(|v| v.parse().ok())
            .unwrap_or(last_row + 1);
        last_row = n;
        let first = d.cells.len();
        let mut end = t.end;
        if !t.empty {
            let mut last_col = 0;
            loop {
                let Some(c) = next_tag(body, at) else {
                    end = body.len();
                    break;
                };
                if c.name.starts_with('/') {
                    end = c.end;
                    at = c.end;
                    if body[c.start..].starts_with(&row_close) {
                        break;
                    }
                    continue;
                }
                if c.name != cell_tag {
                    // something unknown: skip it whole
                    at = if c.empty {
                        c.end
                    } else {
                        let close = format!("</{}>", c.name);
                        body[c.end..]
                            .find(&close)
                            .map_or(body.len(), |p| c.end + p + close.len())
                    };
                    continue;
                }
                let (inner, stop) = if c.empty {
                    ("", c.end)
                } else {
                    match body[c.end..].find(&cell_close) {
                        Some(p) => (&body[c.end..c.end + p], c.end + p + cell_close.len()),
                        None => (&body[c.end..], body.len()),
                    }
                };
                let col = attr(c.attrs, "r")
                    .and_then(super::refs::parse_cell)
                    .map(|(_, c)| c)
                    .unwrap_or(last_col + 1);
                last_col = col;
                d.cells.push(Cell {
                    col,
                    raw: &body[c.start..stop],
                    attrs: c.attrs,
                    inner,
                });
                at = stop;
            }
        }
        // cells out of order would be written out of order
        d.cells[first..].sort_by_key(|c| c.col);
        d.rows.push(Row {
            n,
            raw: &body[t.start..end.max(t.end)],
            attrs: t.attrs,
            cells: first..d.cells.len(),
        });
    }
    if !d.rows.is_sorted_by_key(|r| r.n) {
        d.rows.sort_by_key(|r| r.n);
    }
    d
}

impl<'a> Data<'a> {
    pub fn row(&self, n: u32) -> Option<&Row<'a>> {
        self.rows
            .binary_search_by_key(&n, |r| r.n)
            .ok()
            .map(|i| &self.rows[i])
    }

    pub fn cells_of(&self, r: Option<&Row<'a>>) -> &[Cell<'a>] {
        r.map_or(&[], |r| &self.cells[r.cells.clone()])
    }

    pub fn cell(&self, row: u32, col: u32) -> Option<&Cell<'a>> {
        let cells = self.cells_of(self.row(row));
        cells
            .binary_search_by_key(&col, |c| c.col)
            .ok()
            .map(|i| &cells[i])
    }
}

/// `<f>` of a cell.
#[derive(Clone, Copy, Debug)]
pub struct Formula<'a> {
    pub attrs: &'a str,
    /// with its entities, as in the file
    pub text: &'a str,
}

/// What is in a cell.
#[derive(Clone, Copy, Debug, Default)]
pub struct Content<'a> {
    pub style: usize,
    pub typ: &'a str,
    pub dynamic: bool,
    pub formula: Option<Formula<'a>>,
    /// the text of `<v>`, with its entities
    pub value: Option<&'a str>,
    /// the text of the first `<t>` in `<is>`
    pub inline: Option<&'a str>,
}

impl<'a> Cell<'a> {
    pub fn content(&self, px: &Px) -> Content<'a> {
        let mut c = Content::default();
        for (k, v) in attrs(self.attrs) {
            match k {
                "s" => c.style = v.parse().unwrap_or(0),
                "t" => c.typ = v,
                "cm" => c.dynamic = true,
                _ => {}
            }
        }
        let s = self.inner;
        let mut at = 0;
        while let Some(t) = next_tag(s, at) {
            at = t.end;
            if t.name.starts_with('/') {
                continue;
            }
            let name = px.strip(t.name);
            let text = if t.empty {
                ""
            } else {
                let close = format!("</{}", t.name);
                match s[t.end..].find(&close) {
                    Some(p) => {
                        // look inside rich text, but not inside a formula or value
                        if matches!(name, "f" | "v" | "t") {
                            at = t.end + p;
                        }
                        &s[t.end..t.end + p]
                    }
                    None => "",
                }
            };
            match name {
                "f" => {
                    c.formula = Some(Formula {
                        attrs: t.attrs,
                        text,
                    })
                }
                "v" => c.value = Some(text),
                "t" if c.inline.is_none() => c.inline = Some(text),
                _ => {}
            }
        }
        c
    }
}

/// The `<si>` entries of a shared strings part: where they are, and whether
/// each is more than plain text.
pub struct Strings<'a> {
    pub px: Px,
    pub items: Vec<(Range<usize>, bool)>,
    pub xml: &'a str,
    /// the `<sst ...>` tag and its attributes
    pub open: Range<usize>,
    pub attrs: &'a str,
}

impl<'a> Strings<'a> {
    pub fn read(xml: &'a str) -> Option<Strings<'a>> {
        let root = next_tag(xml, 0)?;
        let px = Px::of(root.name);
        let si = px.name("si");
        let close = format!("</{si}>");
        let (run, hint) = (format!("<{}", px.name("r")), format!("<{}", px.name("rPh")));
        let mut items = Vec::new();
        let mut at = root.end;
        while let Some(t) = next_tag(xml, at) {
            at = t.end;
            if t.name != si {
                continue;
            }
            if !t.empty {
                at = t.end + xml[t.end..].find(&close)? + close.len();
            }
            let raw = &xml[t.start..at];
            items.push((t.start..at, raw.contains(&run) || raw.contains(&hint)));
        }
        Some(Strings {
            px,
            items,
            xml,
            open: root.start..root.end,
            attrs: root.attrs,
        })
    }

    /// The text of entry `n` with its entities (for the engine's plain strings).
    pub fn text(&self, n: usize) -> Option<&'a str> {
        let raw = &self.xml[self.items.get(n)?.0.clone()];
        let a = raw.find(&format!("<{}", self.px.name("t")))?;
        let e = tag_end(raw.as_bytes(), a)?;
        if raw.as_bytes()[e - 2] == b'/' {
            return Some("");
        }
        let z = raw[e..].find("</")?;
        Some(&raw[e..e + z])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_rows_and_cells() {
        let xml = "<?xml version=\"1.0\"?>\n<worksheet xmlns=\"m\"><cols/><sheetData>\n <row r=\"2\" ht='15'><c r=\"B2\" t=\"s\" s=\"4\"><v>7</v></c><c r=\"D2\"/></row><row><c><f>A1&gt;2</f><v>1</v></c><c t=\"inlineStr\"><is><r><rPr/><t>x</t></r><r><t>y</t></r></is></c></row><!-- </row> --><row r=\"9\"/></sheetData><mergeCells/></worksheet>";
        let s = split(xml).unwrap();
        assert!(s.head.ends_with("<cols/>") && s.tail.starts_with("<mergeCells/>"));
        let d = data(s.body, &s.px);
        assert_eq!(d.rows.iter().map(|r| r.n).collect::<Vec<_>>(), [2, 3, 9]);
        assert_eq!(attr(d.rows[0].attrs, "ht"), Some("15"));
        let c = d.cell(2, 2).unwrap().content(&s.px);
        assert_eq!((c.typ, c.style, c.value), ("s", 4, Some("7")));
        assert!(d.cell(2, 3).is_none());
        let c = d.cell(3, 1).unwrap().content(&s.px);
        assert_eq!(c.formula.unwrap().text, "A1&gt;2");
        assert_eq!(d.cell(3, 2).unwrap().content(&s.px).inline, Some("x"));
        assert_eq!(d.rows[2].raw, "<row r=\"9\"/>");
    }

    #[test]
    fn reads_prefixed_parts() {
        let xml = "<x:worksheet xmlns:x=\"m\"><x:sheetData><x:row r=\"1\"><x:c r=\"A1\"><x:v>1</x:v></x:c></x:row></x:sheetData></x:worksheet>";
        let s = split(xml).unwrap();
        let d = data(s.body, &s.px);
        assert_eq!(d.cell(1, 1).unwrap().content(&s.px).value, Some("1"));
        assert!(
            split("<worksheet><sheetData/></worksheet>")
                .unwrap()
                .body
                .is_empty()
        );
    }

    #[test]
    fn reads_strings() {
        let xml = "<sst count=\"3\"><si><t>a &amp; b</t></si><si><r><t>x</t></r></si><si><t xml:space=\"preserve\"> z </t></si><si><t/></si></sst>";
        let s = Strings::read(xml).unwrap();
        assert_eq!(
            s.items.iter().map(|i| i.1).collect::<Vec<_>>(),
            [false, true, false, false]
        );
        assert_eq!(s.text(0), Some("a &amp; b"));
        assert_eq!(s.text(2), Some(" z "));
        assert_eq!(s.text(3), Some(""));
    }
}
