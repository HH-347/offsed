//! What is copied and pasted, made fit for this document: only the same one knows its
//! ids of styles, lists, links and pictures.

use super::commands::new_list;
use super::look::Styles;
use crate::canvas::Picture;
use crate::rich::clip::From;
use crate::rich::doc::*;
use crate::rich::edit::Fragment;
use crate::rich::html::data_of;
use offsed::docx::WordDoc;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::rc::Rc;

/// What another document needs to use a text that was copied here
#[derive(Default)]
pub struct Along {
    pub pictures: HashMap<String, Rc<Vec<u8>>>,
    /// The names of its styles
    styles: HashMap<String, String>,
    /// Which of its lists are ones with bullets
    bullets: HashMap<String, bool>,
}

impl Along {
    pub fn of(piece: &Fragment, file: &WordDoc, styles: &Styles) -> Along {
        let mut along = Along::default();
        Doc { blocks: piece.blocks.clone(), page: None }.each_para(&mut |_, _, p| {
            for a in p.content.atoms.iter().filter(|a| a.kind == "image") {
                let key = a.text("rid");
                if !along.pictures.contains_key(key) {
                    if let Some((bytes, _)) = file.media(key) {
                        along.pictures.insert(key.into(), Rc::new(bytes));
                    }
                }
            }
            if let Some(id) = p.attr("style").and_then(Value::as_str) {
                if let Some(s) = styles.style(Some(id)) {
                    along.styles.insert(id.into(), s.name.clone());
                }
            }
            if let Some((id, _)) = styles.list_of(p) {
                along.bullets.insert(id.to_string(), styles.is_bullet(&id));
            }
            true
        });
        along
    }
}

/// The ending for the name of a picture file, if it is a kind that can be shown
pub fn picture_ending(bytes: &[u8]) -> Option<&'static str> {
    Some(match image::guess_format(bytes).ok()? {
        image::ImageFormat::Png => "png",
        image::ImageFormat::Jpeg => "jpg",
        image::ImageFormat::Gif => "gif",
        image::ImageFormat::Bmp => "bmp",
        _ => return None,
    })
}

/// A new picture for the text, not wider than `width` twentieths of a point
pub fn new_picture(file: &mut WordDoc, bytes: &[u8], name: &str, size: Option<(f64, f64)>, width: f64) -> Option<Atom> {
    let bytes = &*crate::canvas::upright(bytes);
    let ending = picture_ending(bytes)?;
    let (mut w, mut h) = match size.filter(|s| s.0 >= 1.0 && s.1 >= 1.0) {
        Some(s) => s,
        None => Picture::decode(bytes).map(|p| (f64::from(p.width), f64::from(p.height)))?,
    };
    let most = width / 15.0; // in dots of which 96 are an inch
    if w > most {
        (w, h) = (most, h * most / w);
    }
    let rid = file.add_image(bytes.to_vec(), ending);
    Some(Atom::new("image", json!({"rid": rid, "cx": (w * 9525.0).round() as i64, "cy": (h * 9525.0).round() as i64, "alt": name})))
}

pub struct Fit<'a> {
    pub file: &'a mut WordDoc,
    pub styles: &'a mut Styles,
    /// How wide the text is, in twentieths of a point
    pub width: f64,
    pub along: Option<Rc<Along>>,
    lists: HashMap<String, Rc<str>>,
    pictures: HashMap<String, String>,
}

impl<'a> Fit<'a> {
    pub fn new(file: &'a mut WordDoc, styles: &'a mut Styles, width: f64, along: Option<Rc<Along>>) -> Fit<'a> {
        Fit { file, styles, width, along, lists: HashMap::new(), pictures: HashMap::new() }
    }

    pub fn piece(&mut self, piece: Fragment, from: From) -> Fragment {
        if matches!(from, From::Own(_)) {
            return piece;
        }
        if from == From::Outside {
            self.along = None;
        }
        Fragment { blocks: self.blocks(&piece.blocks, self.width), ..piece }
    }

    fn blocks(&mut self, blocks: &Blocks, width: f64) -> Blocks {
        let mut out = Blocks::new();
        for b in blocks {
            match &**b {
                Block::Para(p) => out.push(para(self.para(p, width))),
                Block::Table(t) => out.extend(self.table(t, width)),
                Block::Control { blocks, .. } => out.extend(self.blocks(blocks, width)),
                Block::Raw { attrs } => {
                    let label = attrs.get("label").and_then(Value::as_str).unwrap_or("");
                    if !label.trim().is_empty() {
                        out.push(para(Para { attrs: Attrs::new(), content: Content::plain(label, &no_marks()) }));
                    }
                }
            }
        }
        out
    }

    fn table(&mut self, t: &Table, width: f64) -> Option<Rc<Block>> {
        let columns = t.columns();
        if columns == 0 {
            return None;
        }
        // as wide as it was, but no wider than there is room
        let had = t.grid();
        let total: f64 = had.iter().sum();
        let grid: Vec<f64> = if had.len() == columns && total > 0.0 {
            let k = (width / total).min(1.0);
            had.iter().map(|w| (w * k).round()).collect()
        } else {
            vec![(width / columns as f64).floor(); columns]
        };
        let rows = t.rows.iter().filter(|r| !r.cells.is_empty()).map(|r| {
            let mut at = 0;
            let mut cells: Vec<Cell> = r
                .cells
                .iter()
                .map(|c| {
                    let n = c.columns();
                    let w: f64 = grid.iter().skip(at).take(n).sum();
                    at += n;
                    let mut attrs = Attrs::new();
                    attrs.insert("w".into(), json!(w.round() as i64));
                    for k in ["colspan", "vmerge"] {
                        if let Some(v) = c.attrs.get(k).filter(|v| !v.is_null()) {
                            attrs.insert(k.into(), v.clone());
                        }
                    }
                    let mut blocks = self.blocks(&c.blocks, (w - 216.0).max(300.0));
                    if blocks.last().is_none_or(|b| b.para().is_none()) {
                        blocks.push(para(Para::default()));
                    }
                    Cell { attrs, blocks }
                })
                .collect();
            // rows that are shorter than the others are filled up
            while at < columns {
                cells.push(Cell { attrs: Attrs::from_iter([("w".to_string(), json!(grid[at]))]), blocks: vec![para(Para::default())] });
                at += 1;
            }
            Rc::new(Row { attrs: Attrs::new(), cells })
        });
        let rows: Vec<Rc<Row>> = rows.collect();
        let grid: Vec<i64> = grid.iter().map(|w| w.round() as i64).collect();
        Some(Rc::new(Block::Table(Table { attrs: Attrs::from_iter([("grid".to_string(), json!(grid))]), rows })))
    }

    fn para(&mut self, p: &Para, width: f64) -> Para {
        let mut attrs = Attrs::new();
        if let Some(s) = p.attr("style").and_then(Value::as_str).and_then(|id| self.style(id)) {
            attrs.insert("style".into(), json!(s));
        }
        for k in ["align", "ind", "spacing"] {
            if let Some(v) = p.attr(k) {
                attrs.insert(k.into(), v.clone());
            }
        }
        if let Some(n) = p.attr("num") {
            let id = n["id"].as_str().unwrap_or("0");
            if id != "0" {
                let list = self.list(id);
                attrs.insert("num".into(), json!({"id": &*list, "lvl": n["lvl"]}));
            } else if p.attr("style").is_some() {
                attrs.insert("num".into(), n.clone());
            }
        }
        let mut content = Content::default();
        let mut at = 0;
        for r in &p.content.runs {
            let piece = p.content.slice(at..at + r.len);
            at += r.len;
            let marks = self.marks(&r.marks);
            let mut atoms = piece.atoms.iter();
            for part in piece.text.split_inclusive(OBJECT) {
                content.append(Content::plain(part, &marks));
                if part.ends_with(OBJECT) {
                    let Some(a) = atoms.next() else { continue };
                    match a.kind.as_str() {
                        "image" => {
                            if let Some(a) = self.picture(a, width) {
                                content.append(Content::atom(a, &marks));
                            }
                        }
                        "page_break" => content.append(Content::atom(a.clone(), &marks)),
                        _ => content.append(Content::plain(a.text("label"), &marks)),
                    }
                }
            }
        }
        Para { attrs, content }
    }

    /// The style here that has the same name, or is meant by a heading of a web page
    fn style(&self, id: &str) -> Option<String> {
        let name = self.along.as_ref().and_then(|a| a.styles.get(id)).map(|n| n.to_lowercase());
        let name = name.unwrap_or_else(|| id.strip_prefix("Heading").map_or_else(|| id.to_lowercase(), |n| format!("heading {n}")));
        let list = &self.styles.list;
        let found = list.iter().find(|s| s.name.to_lowercase() == name).or_else(|| list.iter().find(|s| s.id == id && self.along.is_none()))?;
        (found.id != self.styles.default).then(|| found.id.clone())
    }

    /// The list here for one from elsewhere: numbers begin again with every list
    fn list(&mut self, id: &str) -> Rc<str> {
        if let Some(l) = self.lists.get(id) {
            return l.clone();
        }
        let bullet = self.along.as_ref().and_then(|a| a.bullets.get(id).copied()).unwrap_or(id == "__bullet");
        let list = if bullet { self.styles.bullet.clone() } else { new_list(self.styles, self.file, false) };
        self.lists.insert(id.into(), list.clone());
        list
    }

    fn marks(&self, marks: &Marks) -> Marks {
        marks
            .iter()
            .filter_map(|m| match m.kind {
                Kind::Change => None,
                Kind::Link => m.attrs["href"].as_str().filter(|h| !h.is_empty()).map(|h| Mark { attrs: json!({"href": h}), ..m.clone() }),
                Kind::Other => m.attrs["xml"].as_str().is_some_and(|x| !x.contains("w:rStyle") && !x.contains("r:")).then(|| m.clone()),
                _ => Some(m.clone()),
            })
            .collect()
    }

    fn picture(&mut self, a: &Atom, width: f64) -> Option<Atom> {
        let key = if a.text("rid").is_empty() { a.text("src") } else { a.text("rid") };
        let n = |k: &str| a.attrs.get(k).and_then(Value::as_f64);
        let size = match (n("cx"), n("cy")) {
            (Some(w), Some(h)) => Some((w / 9525.0, h / 9525.0)),
            _ => n("width").zip(n("height")),
        };
        if let (Some(rid), Some((w, h))) = (self.pictures.get(key), size) {
            return Some(Atom::new("image", json!({"rid": rid, "cx": (w * 9525.0) as i64, "cy": (h * 9525.0) as i64, "alt": a.text("alt")})));
        }
        let bytes = match self.along.as_ref().and_then(|p| p.pictures.get(key)) {
            Some(b) => b.clone(),
            None => Rc::new(data_of(a.text("src"))?),
        };
        let made = new_picture(self.file, &bytes, a.text("alt"), size, width)?;
        self.pictures.insert(key.into(), made.text("rid").into());
        Some(made)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rich::html;

    fn dot() -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(8, 4, image::Rgba([255, 0, 0, 255])).write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn web_pages_become_text_of_this_document() {
        let mut file = WordDoc::blank().unwrap();
        let mut styles = Styles::parse(&file.model().unwrap());
        let html_text = "<h1>Big</h1><ul><li>a</li></ul><ol><li>one</li><li>two</li></ol><p>x<img src=\"http://a.example/b.png\"></p><table><tr><td>1</td><td>2</td></tr><tr><td>3</td></tr></table>";
        let piece = Fragment { blocks: html::read(html_text), open_start: false, open_end: false };
        let mut fit = Fit::new(&mut file, &mut styles, 9000.0, None);
        let made = fit.piece(piece, From::Outside);
        let p = |i: usize| made.blocks[i].para().unwrap();
        let name = |i: usize| styles.style(p(i).attr("style").and_then(Value::as_str)).unwrap().name.to_lowercase();
        assert_eq!(name(0), "heading 1");
        assert!(styles.is_bullet(p(1).attr("num").unwrap()["id"].as_str().unwrap()));
        let number = p(2).attr("num").unwrap()["id"].clone();
        assert!(!styles.is_bullet(number.as_str().unwrap()) && p(3).attr("num").unwrap()["id"] == number);
        assert_eq!(p(4).text(), "x");
        let Block::Table(t) = &*made.blocks[5] else { panic!() };
        assert_eq!((t.grid(), t.rows[1].cells.len()), (vec![4500.0, 4500.0], 2));
    }

    #[test]
    fn pictures_go_along() {
        let mut one = WordDoc::blank().unwrap();
        let styles = Styles::parse(&one.model().unwrap());
        let atom = new_picture(&mut one, &dot(), "dot", None, 9000.0).unwrap();
        assert_eq!((atom.attrs["cx"].as_i64(), atom.attrs["cy"].as_i64()), (Some(76200), Some(38100)));
        let mut content = Content::plain("a", &no_marks());
        content.append(Content::atom(atom.clone(), &no_marks()));
        content.append(Content::atom(atom, &no_marks()));
        let piece = Fragment { blocks: vec![para(Para { attrs: Attrs::new(), content })], open_start: true, open_end: true };
        let along = Along::of(&piece, &one, &styles);
        assert_eq!(along.pictures.len(), 1);

        let mut two = WordDoc::blank().unwrap();
        let mut styles = Styles::parse(&two.model().unwrap());
        let mut fit = Fit::new(&mut two, &mut styles, 9000.0, Some(Rc::new(along)));
        let made = fit.piece(piece, From::Other);
        let p = made.blocks[0].para().unwrap();
        assert_eq!((p.text().chars().count(), p.content.atoms[0].text("rid") == p.content.atoms[1].text("rid")), (3, true));
        assert_eq!(two.media(p.content.atoms[0].text("rid")).unwrap().0, dot());
    }
}
