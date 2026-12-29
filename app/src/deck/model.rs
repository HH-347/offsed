//! Slides as the core reads them (`src/pptx.rs`), in types of their own. Places and
//! sizes are in EMU, as in the file: 12700 to a point.

use crate::canvas::Ink;
use crate::rich::doc::Doc;
use serde_json::{Value, json};
use std::rc::Rc;
use vello_cpu::kurbo::BezPath;

pub const EMU: f64 = 12700.0;

#[derive(Clone, Debug, PartialEq)]
pub enum Fill {
    Solid(Ink),
    /// Colours at shares of the way: in the direction of a CSS angle, or from the middle
    Gradient { angle: Option<f64>, stops: Vec<(f32, Ink)> },
}

impl Fill {
    /// Darker (below 0) or lighter, for the sides of a cube and the like
    pub fn shaded(&self, by: f32) -> Fill {
        let ink = |c: Ink| {
            let one = |v: u8| if by < 0.0 { f32::from(v) * (1.0 + by) } else { f32::from(v) + (255.0 - f32::from(v)) * by } as u8;
            Ink([one(c.0[0]), one(c.0[1]), one(c.0[2]), c.0[3]])
        };
        match self {
            Fill::Solid(c) => Fill::Solid(ink(*c)),
            Fill::Gradient { angle, stops } => Fill::Gradient { angle: *angle, stops: stops.iter().map(|(at, c)| (*at, ink(*c))).collect() },
        }
    }
    /// As the core writes it: a colour of 6 or 8 digits, `none`, or a gradient as CSS
    fn parse(v: &Value) -> Option<Fill> {
        let s = v.as_str()?;
        if let Some(c) = Ink::parse(s) {
            return Some(Fill::Solid(c));
        }
        let (kind, rest) = s.split_once("-gradient(")?;
        let mut parts: Vec<&str> = rest.trim_end_matches(')').split(',').map(str::trim).collect();
        let angle = match parts.first()?.strip_suffix("deg") {
            Some(a) => {
                parts.remove(0);
                a.parse().ok()
            }
            None => None,
        };
        let stop = |s: &str| {
            let (c, at) = s.split_once(' ')?;
            Some((at.trim_end_matches('%').parse::<f32>().ok()? / 100.0, Ink::parse(c)?))
        };
        let stops = parts.into_iter().filter_map(stop).collect();
        Some(Fill::Gradient { angle: if kind == "linear" { Some(angle.unwrap_or(180.0)) } else { None }, stops })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub color: Ink,
    /// In points
    pub width: f32,
    pub dash: String,
    /// What is at its ends: "triangle", "oval", ...
    pub head: Option<String>,
    pub tail: Option<String>,
}

impl Line {
    fn parse(v: &Value) -> Option<Line> {
        let end = |k: &str| v[k].as_str().map(str::to_string);
        Some(Line { color: Ink::parse(v["color"].as_str()?)?, width: (v["w"].as_f64().unwrap_or(EMU) / EMU) as f32, dash: end("dash").unwrap_or_default(), head: end("head"), tail: end("tail") })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Top,
    Middle,
    Bottom,
}

/// Which way lines run
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Across,
    /// From the top to the bottom, the letters turned with the line
    Down,
    Up,
    /// From the top to the bottom, Chinese characters upright
    Upright,
}

/// Text in a shape or a cell
#[derive(Clone, Debug)]
pub struct Text {
    pub anchor: Anchor,
    /// Free on the left, at the top, on the right and at the bottom, in points
    pub inset: [f32; 4],
    pub wrap: bool,
    pub direction: Direction,
    /// The shape becomes as high as its text
    pub grows: bool,
    pub doc: Doc,
    pub changed: bool,
}

impl Text {
    fn parse(v: &Value) -> Option<Text> {
        if v.is_null() {
            return None;
        }
        let inset = |i: usize, or: f64| (v["inset"][i].as_f64().unwrap_or(or) / EMU) as f32;
        Some(Text {
            anchor: match v["anchor"].as_str() {
                Some("ctr") => Anchor::Middle,
                Some("b") => Anchor::Bottom,
                _ => Anchor::Top,
            },
            inset: [inset(0, 91440.0), inset(1, 45720.0), inset(2, 91440.0), inset(3, 45720.0)],
            wrap: v["wrap"] != false,
            direction: match v["vert"].as_str() {
                None | Some("horz") => Direction::Across,
                Some("vert") => Direction::Down,
                Some("vert270") => Direction::Up,
                _ => Direction::Upright,
            },
            grows: v["grows"] == true,
            doc: Doc::from_json(&v["doc"]),
            changed: false,
        })
    }
    pub fn is_empty(&self) -> bool {
        let mut empty = true;
        self.doc.each_para(&mut |_, _, p| {
            empty &= p.content.is_empty();
            empty
        });
        empty
    }
}

#[derive(Clone, Debug)]
pub struct Cell {
    pub text: Text,
    pub fill: Option<Fill>,
    /// Left, top, right, bottom
    pub lines: [Option<Line>; 4],
    pub across: usize,
    pub down: usize,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub height: f64,
    /// `None` where a cell from the left or from above reaches
    pub cells: Vec<Option<Cell>>,
}

#[derive(Clone, Debug, Default)]
pub struct Table {
    pub columns: Vec<f64>,
    pub rows: Vec<Row>,
}

/// An outline drawn by hand, in units of its own
#[derive(Clone, Debug)]
pub struct Free {
    pub width: f64,
    pub height: f64,
    pub path: BezPath,
    pub fill: bool,
    pub line: bool,
}

#[derive(Clone, Debug)]
pub enum What {
    Shape,
    Line,
    Picture { key: Option<String>, crop: [f32; 4] },
    Table(Table),
    Group(Vec<Rc<Shape>>),
    /// A chart, a diagram, ...: only its place is shown
    Other(String),
}

#[derive(Clone, Debug)]
pub struct Shape {
    pub what: What,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub turn: f64,
    pub flip_h: bool,
    pub flip_v: bool,
    pub placeholder: Option<String>,
    pub geometry: String,
    pub adjust: Rc<[(String, f64)]>,
    pub free: Rc<[Free]>,
    pub fill: Option<Fill>,
    /// A picture it is filled with
    pub filled_with: Option<String>,
    pub line: Option<Line>,
    pub text: Option<Text>,
    /// It is shown, but nothing in it can be changed
    pub locked: bool,
    pub is_new: bool,
    pub moved: bool,
    /// Which one of the shapes in the file it is
    pub number: Option<u64>,
    /// Or, of a copy, what it is a copy of: see `PptDoc::add_piece`
    pub piece: Option<Rc<str>>,
}

impl Shape {
    pub fn empty(what: What) -> Shape {
        Shape {
            what,
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
            turn: 0.0,
            flip_h: false,
            flip_v: false,
            placeholder: None,
            geometry: "rect".into(),
            adjust: Rc::from([]),
            free: Rc::from([]),
            fill: None,
            filled_with: None,
            line: None,
            text: None,
            locked: false,
            is_new: false,
            moved: false,
            number: None,
            piece: None,
        }
    }

    pub fn parse(v: &Value) -> Shape {
        let n = |k: &str| v[k].as_f64().unwrap_or(0.0);
        let what = match v["kind"].as_str().unwrap_or("") {
            "line" => What::Line,
            "pic" => {
                let crop = |i: usize| v["crop"][i].as_f64().unwrap_or(0.0) as f32;
                What::Picture { key: v["img"].as_str().map(str::to_string), crop: [crop(0), crop(1), crop(2), crop(3)] }
            }
            "table" => What::Table(parse_table(&v["table"])),
            "group" => What::Group(v["children"].as_array().into_iter().flatten().map(|c| Rc::new(Shape::parse(c))).collect()),
            "other" => What::Other(v["what"].as_str().unwrap_or("object").into()),
            _ => What::Shape,
        };
        let free: Vec<Free> = v["paths"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| Some(Free { width: p["w"].as_f64()?.max(1.0), height: p["h"].as_f64()?.max(1.0), path: BezPath::from_svg(p["d"].as_str()?).ok()?, fill: p["fill"] == true, line: p["line"] == true }))
            .collect();
        Shape {
            what,
            x: n("x"),
            y: n("y"),
            w: n("w"),
            h: n("h"),
            turn: n("rot"),
            flip_h: v["flipH"] == true,
            flip_v: v["flipV"] == true,
            placeholder: v["ph"].as_str().map(str::to_string),
            geometry: v["geom"].as_str().unwrap_or("rect").into(),
            adjust: v["adj"].as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.clone(), v.as_f64()?))).collect(),
            free: free.into(),
            fill: Fill::parse(&v["fill"]),
            filled_with: v["fillImg"].as_str().map(str::to_string),
            line: Line::parse(&v["line"]),
            text: Text::parse(&v["text"]),
            locked: v["locked"] == true,
            is_new: false,
            moved: false,
            number: v["n"].as_u64(),
            piece: None,
        }
    }

    /// Its width and height in points
    pub fn size(&self) -> egui::Vec2 {
        egui::vec2((self.w / EMU) as f32, (self.h / EMU) as f32)
    }
    pub fn is_line(&self) -> bool {
        matches!(self.what, What::Line) || matches!(self.what, What::Shape) && self.geometry == "line"
    }

    /// The paths of all its texts, as the core names them: "" is its own, "c1,3" the
    /// fourth cell in the second row of a table, "g2" the third shape of a group.
    pub fn texts(&self) -> Vec<String> {
        let mut out = Vec::new();
        self.each_text("", &mut |path, _| out.push(path.to_string()));
        out
    }
    pub fn each_text(&self, path: &str, visit: &mut dyn FnMut(&str, &Text)) {
        if self.locked {
            return;
        }
        if let Some(t) = &self.text {
            visit(path, t);
        }
        let to = |step: String| if path.is_empty() { step } else { format!("{path}/{step}") };
        match &self.what {
            What::Table(t) => {
                for (r, row) in t.rows.iter().enumerate() {
                    for (c, cell) in row.cells.iter().enumerate() {
                        if let Some(cell) = cell {
                            visit(&to(format!("c{r},{c}")), &cell.text);
                        }
                    }
                }
            }
            What::Group(kids) => kids.iter().for_each(|k| k.each_text(&to(format!("g{}", k.number.unwrap_or(0))), visit)),
            _ => {}
        }
    }
    pub fn text_at(&self, path: &str) -> Option<&Text> {
        if self.locked {
            return None;
        }
        let (step, rest) = path.split_once('/').unwrap_or((path, ""));
        match &self.what {
            _ if path.is_empty() => self.text.as_ref(),
            What::Table(t) => {
                let (r, c) = cell_of(step)?;
                Some(&t.rows.get(r)?.cells.get(c)?.as_ref()?.text)
            }
            What::Group(kids) => kids.iter().find(|k| format!("g{}", k.number.unwrap_or(0)) == step)?.text_at(rest),
            _ => None,
        }
    }
    pub fn text_mut(&mut self, path: &str) -> Option<&mut Text> {
        let (step, rest) = path.split_once('/').unwrap_or((path, ""));
        match &mut self.what {
            _ if path.is_empty() => self.text.as_mut(),
            What::Table(t) => {
                let (r, c) = cell_of(step)?;
                Some(&mut t.rows.get_mut(r)?.cells.get_mut(c)?.as_mut()?.text)
            }
            What::Group(kids) => Rc::make_mut(kids.iter_mut().find(|k| format!("g{}", k.number.unwrap_or(0)) == step)?).text_mut(rest),
            _ => None,
        }
    }

    /// Makes it another size; the columns and rows of a table go along.
    pub fn resize(&mut self, w: f64, h: f64) {
        if let What::Table(t) = &mut self.what {
            let (cw, ch): (f64, f64) = (t.columns.iter().sum(), t.rows.iter().map(|r| r.height).sum());
            for c in &mut t.columns {
                *c = (*c * w / cw.max(1.0)).round();
            }
            for r in &mut t.rows {
                r.height = (r.height * h / ch.max(1.0)).round();
            }
        }
        (self.w, self.h) = (w, h);
    }

    /// What the core needs to write it
    fn to_json(&self) -> Value {
        let n = |v: f64| v.round() as i64;
        let (x, y, w, h) = (n(self.x), n(self.y), n(self.w), n(self.h));
        if self.is_new {
            return match &self.what {
                What::Picture { key, .. } => json!({"new": true, "kind": "pic", "x": x, "y": y, "w": w, "h": h, "img": key}),
                _ => json!({"new": true, "kind": "text", "x": x, "y": y, "w": w, "h": h, "doc": self.text.as_ref().map(|t| t.doc.to_json())}),
            };
        }
        let mut texts = Vec::new();
        self.each_text("", &mut |path, text| {
            if text.changed {
                texts.push(json!({"path": path, "doc": text.doc.to_json()}));
            }
        });
        json!({"n": self.number, "piece": self.piece.as_deref(), "moved": self.moved, "x": x, "y": y, "w": w, "h": h, "texts": texts})
    }
}

fn cell_of(step: &str) -> Option<(usize, usize)> {
    let (r, c) = step.strip_prefix('c')?.split_once(',')?;
    Some((r.parse().ok()?, c.parse().ok()?))
}

fn parse_table(v: &Value) -> Table {
    let cell = |c: &Value| {
        if c["skip"] == true {
            return None;
        }
        let line = |i: usize| Line::parse(&c["lines"][i]);
        Some(Cell {
            text: Text::parse(&c["text"])?,
            fill: Fill::parse(&c["fill"]),
            lines: [line(0), line(1), line(2), line(3)],
            across: c["span"].as_u64().unwrap_or(1).max(1) as usize,
            down: c["rows"].as_u64().unwrap_or(1).max(1) as usize,
        })
    };
    Table {
        columns: v["cols"].as_array().into_iter().flatten().filter_map(Value::as_f64).collect(),
        rows: v["rows"].as_array().into_iter().flatten().map(|r| Row { height: r["h"].as_f64().unwrap_or(0.0), cells: r["cells"].as_array().into_iter().flatten().map(cell).collect() }).collect(),
    }
}

/// What is behind a slide
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Back {
    pub fill: Option<Fill>,
    pub picture: Option<String>,
}

impl Back {
    fn parse(v: &Value) -> Option<Back> {
        if v.is_null() {
            return None;
        }
        Some(Back { fill: Fill::parse(&v["color"]), picture: v["img"].as_str().map(str::to_string) })
    }
}

#[derive(Clone, Debug)]
pub struct Slide {
    pub key: String,
    pub layout: String,
    pub hidden: bool,
    pub back: Option<Back>,
    pub shapes: Vec<Rc<Shape>>,
}

impl Slide {
    pub fn parse(v: &Value) -> Slide {
        Slide {
            key: v["key"].as_str().unwrap_or("").into(),
            layout: v["layout"].as_str().unwrap_or("").into(),
            hidden: v["hidden"] == true,
            back: Back::parse(&v["bg"]),
            shapes: v["shapes"].as_array().into_iter().flatten().map(|s| Rc::new(Shape::parse(s))).collect(),
        }
    }
    fn to_json(&self) -> Value {
        json!({"key": self.key, "hidden": self.hidden, "shapes": self.shapes.iter().map(|s| s.to_json()).collect::<Vec<_>>()})
    }
}

/// What a slide can be based on
#[derive(Clone, Debug)]
pub struct Layout {
    pub key: String,
    pub name: String,
    /// Under the shapes of a slide
    pub under: Vec<Rc<Shape>>,
    pub back: Back,
}

/// What all slides have in common
#[derive(Clone, Debug)]
pub struct Common {
    /// In EMU
    pub width: f64,
    pub height: f64,
    pub link: Ink,
    pub fonts: Vec<String>,
    pub layouts: Vec<Layout>,
}

impl Common {
    /// In points
    pub fn size(&self) -> egui::Vec2 {
        egui::vec2((self.width / EMU) as f32, (self.height / EMU) as f32)
    }
    pub fn layout(&self, key: &str) -> Option<&Layout> {
        self.layouts.iter().find(|l| l.key == key)
    }
}

pub fn parse(model: &Value) -> (Common, Vec<Rc<Slide>>) {
    let theme = &model["theme"];
    let mut fonts: Vec<String> = Vec::new();
    for k in ["minorEa", "minor", "majorEa", "major"] {
        if let Some(f) = theme[k].as_str().filter(|f| !f.is_empty()) {
            if !fonts.iter().any(|x| x == f) {
                fonts.push(f.into());
            }
        }
    }
    let common = Common {
        width: model["size"]["cx"].as_f64().unwrap_or(12192000.0),
        height: model["size"]["cy"].as_f64().unwrap_or(6858000.0),
        link: theme["link"].as_str().and_then(Ink::parse).unwrap_or(Ink::rgb(0x0563c1)),
        fonts,
        layouts: model["layouts"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|l| Layout {
                key: l["key"].as_str().unwrap_or("").into(),
                name: l["name"].as_str().unwrap_or("").into(),
                under: l["under"].as_array().into_iter().flatten().map(|s| Rc::new(Shape::parse(s))).collect(),
                back: Back::parse(&l["bg"]).unwrap_or_default(),
            })
            .collect(),
    };
    (common, model["slides"].as_array().into_iter().flatten().map(|s| Rc::new(Slide::parse(s))).collect())
}

/// What the core needs to save
pub fn edits(slides: &[Rc<Slide>]) -> Value {
    json!({"slides": slides.iter().map(|s| s.to_json()).collect::<Vec<_>>()})
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_fills() {
        assert_eq!(Fill::parse(&json!("none")), None);
        assert_eq!(Fill::parse(&json!("FF000080")), Some(Fill::Solid(Ink([255, 0, 0, 128]))));
        let g = Fill::parse(&json!("linear-gradient(90deg,#FFFFFF 0%,#00000080 62.5%)"));
        assert_eq!(g, Some(Fill::Gradient { angle: Some(90.0), stops: vec![(0.0, Ink::WHITE), (0.625, Ink([0, 0, 0, 128]))] }));
        assert!(matches!(Fill::parse(&json!("radial-gradient(#FFFFFF 0%,#000000 100%)")), Some(Fill::Gradient { angle: None, stops }) if stops.len() == 2));
    }

    #[test]
    fn finds_texts() {
        let text = json!({"anchor": "t", "doc": {"content": [{"type": "paragraph"}]}});
        let table = json!({"kind": "table", "n": 1, "table": {"cols": [10, 30], "rows": [{"h": 5, "cells": [{"text": text}, {"skip": true}]}]}});
        let mut s = Shape::parse(&json!({"kind": "group", "children": [{"kind": "shape", "n": 0, "text": text}, table]}));
        assert_eq!(s.texts(), ["g0", "g1/c0,0"]);
        assert!(s.text_at("g1/c0,0").is_some() && s.text_at("g1/c0,1").is_none() && s.text_at("").is_none());
        s.text_mut("g1/c0,0").unwrap().changed = true;
        s.number = Some(3);
        let v = s.to_json();
        assert_eq!((v["n"].as_u64(), v["texts"][0]["path"].as_str(), v["texts"].as_array().unwrap().len()), (Some(3), Some("g1/c0,0"), 1));
        let mut t = Shape::parse(&table);
        t.resize(80.0, 10.0);
        let What::Table(t) = &t.what else { panic!() };
        assert_eq!((t.columns.clone(), t.rows[0].height), (vec![20.0, 60.0], 10.0));
    }
}
