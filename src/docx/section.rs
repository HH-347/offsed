//! Pages: what a section (`w:sectPr`) says about paper, margins and which
//! header and footer go with it, and changing that.

use super::{Rels, resolve};
use crate::xml::{El, Node};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

const ORDER: [&str; 21] = [
    "w:headerReference",
    "w:footerReference",
    "w:footnotePr",
    "w:endnotePr",
    "w:type",
    "w:pgSz",
    "w:pgMar",
    "w:paperSrc",
    "w:pgBorders",
    "w:lnNumType",
    "w:pgNumType",
    "w:cols",
    "w:formProt",
    "w:vAlign",
    "w:noEndnote",
    "w:titlePg",
    "w:textDirection",
    "w:bidi",
    "w:rtlGutter",
    "w:docGrid",
    "w:printerSettings",
];

/// The page of a section: sizes in twentieths of a point.
pub(super) fn page_of(sect: Option<&El>) -> Value {
    let part = |name: &str| sect.and_then(|s| s.child(name));
    let n = |name: &str, k: &str| {
        let v = part(name)?.attr(k)?;
        // Word also writes "21cm" and the like in strict files
        v.parse::<f64>().ok().map(|v| v.round() as i64)
    };
    let grid = part("w:docGrid")
        .and_then(|g| g.attr("w:type"))
        .is_some_and(|t| t.starts_with("lines") || t == "snapToChars");
    json!({
        "w": n("w:pgSz", "w:w").filter(|v| *v > 0).unwrap_or(11906),
        "h": n("w:pgSz", "w:h").filter(|v| *v > 0).unwrap_or(16838),
        // a negative margin is one the header may not push away
        "top": n("w:pgMar", "w:top").unwrap_or(1440).abs(),
        "bottom": n("w:pgMar", "w:bottom").unwrap_or(1440).abs(),
        "left": n("w:pgMar", "w:left").unwrap_or(1440),
        "right": n("w:pgMar", "w:right").unwrap_or(1440),
        "header": n("w:pgMar", "w:header").unwrap_or(720),
        "footer": n("w:pgMar", "w:footer").unwrap_or(720),
        "gutter": n("w:pgMar", "w:gutter").unwrap_or(0),
        "grid": if grid { n("w:docGrid", "w:linePitch").unwrap_or(0) } else { 0 },
        "first": part("w:titlePg").is_some_and(super::on),
        "start": n("w:pgNumType", "w:start"),
        "numbers": part("w:pgNumType").and_then(|t| t.attr("w:fmt")),
        "kind": part("w:type").and_then(|t| t.attr("w:val")).unwrap_or("nextPage"),
    })
}

/// Give a section the page the editor has. Only what differs is written.
pub(super) fn apply(sect: &mut El, page: &Value) {
    let was = page_of(Some(sect));
    let new = |k: &str| page[k].as_i64().filter(|v| Some(*v) != was[k].as_i64());
    let mut sizes: Vec<(&str, &str, i64)> = Vec::new();
    for (k, name, attr) in [
        ("w", "w:pgSz", "w:w"),
        ("h", "w:pgSz", "w:h"),
        ("top", "w:pgMar", "w:top"),
        ("bottom", "w:pgMar", "w:bottom"),
        ("left", "w:pgMar", "w:left"),
        ("right", "w:pgMar", "w:right"),
    ] {
        if let Some(v) = new(k) {
            sizes.push((name, attr, v));
        }
    }
    let turned = sizes.iter().any(|(n, ..)| *n == "w:pgSz");
    // an element that was not there gets all it needs
    for name in ["w:pgSz", "w:pgMar"] {
        if sizes.iter().any(|(n, ..)| *n == name) && sect.child(name).is_none() {
            let keys: &[(&str, &str)] = if name == "w:pgSz" {
                &[("w:w", "w"), ("w:h", "h")]
            } else {
                &[
                    ("w:top", "top"),
                    ("w:right", "right"),
                    ("w:bottom", "bottom"),
                    ("w:left", "left"),
                    ("w:header", "header"),
                    ("w:footer", "footer"),
                    ("w:gutter", "gutter"),
                ]
            };
            let mut e = El::new(name);
            for (attr, k) in keys {
                e.set_attr(attr, &was[*k].as_i64().unwrap_or(0).to_string());
            }
            insert(sect, e);
        }
    }
    for (name, attr, v) in sizes {
        if let Some(e) = sect.child_mut(name) {
            e.set_attr(attr, &v.to_string());
        }
    }
    if turned && let Some(e) = sect.child_mut("w:pgSz") {
        e.remove_attr("w:code");
        if page["w"].as_i64() > page["h"].as_i64() {
            e.set_attr("w:orient", "landscape");
        } else {
            e.remove_attr("w:orient");
        }
    }
}

/// Put an element where the schema wants it.
pub(super) fn insert(sect: &mut El, e: El) {
    let rank = |n: &str| ORDER.iter().position(|o| *o == n).unwrap_or(ORDER.len());
    let at = sect
        .children
        .iter()
        .position(|n| matches!(n, Node::El(c) if rank(&c.name) > rank(&e.name)))
        .unwrap_or(sect.children.len());
    sect.children.insert(at, Node::El(e));
}

/// The parts a section's headers and footers are in, by kind ("header",
/// "footer") and page ("default", "first", "even"). A section without one has
/// that of the section before it, which is what `refs` holds when it comes in.
pub(super) fn references(sect: Option<&El>, rels: &Rels, dir: &str, refs: &mut Refs) {
    for e in sect.into_iter().flat_map(|s| s.elements()) {
        let kind = match e.name.as_str() {
            "w:headerReference" => "header",
            "w:footerReference" => "footer",
            _ => continue,
        };
        let page = e.attr("w:type").unwrap_or("default");
        if let Some(r) = e.attr("r:id").and_then(|id| rels.get(id)) {
            refs.0.insert(
                (kind.to_string(), page.to_string()),
                resolve(dir, &r.target),
            );
        }
    }
}

#[derive(Default, Clone)]
pub(super) struct Refs(BTreeMap<(String, String), String>);

impl Refs {
    pub(super) fn json(&self) -> Value {
        let mut m = Map::new();
        for kind in ["header", "footer"] {
            let mut pages = Map::new();
            for ((k, page), part) in &self.0 {
                if k == kind {
                    pages.insert(page.clone(), json!(part));
                }
            }
            m.insert(kind.to_string(), Value::Object(pages));
        }
        Value::Object(m)
    }

    pub(super) fn parts(&self) -> impl Iterator<Item = &String> {
        self.0.values()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::xml::parse_fragment;

    #[test]
    fn only_what_differs_is_written() {
        let x = r#"<w:sectPr><w:headerReference w:type="default" r:id="rId7"/><w:pgSz w:w="11906" w:h="16838" w:code="9"/><w:pgMar w:top="-1440" w:right="1800" w:bottom="1440" w:left="1800" w:header="851" w:footer="992" w:gutter="0"/><w:cols w:space="425"/><w:docGrid w:type="lines" w:linePitch="312"/></w:sectPr>"#;
        let mut s = parse_fragment(x).unwrap();
        let mut p = page_of(Some(&s));
        assert_eq!(
            (p["top"].as_i64(), p["grid"].as_i64()),
            (Some(1440), Some(312))
        );
        apply(&mut s, &p);
        assert_eq!(s.to_xml(), x);
        p["left"] = json!(720);
        (p["w"], p["h"]) = (p["h"].clone(), p["w"].clone());
        apply(&mut s, &p);
        let now = s.to_xml();
        assert!(
            now.contains(r#"<w:pgSz w:w="16838" w:h="11906" w:orient="landscape"/>"#),
            "{now}"
        );
        assert!(
            now.contains(r#"w:top="-1440" w:right="1800" w:bottom="1440" w:left="720""#),
            "{now}"
        );
        // a section that says nothing
        let mut s = parse_fragment("<w:sectPr><w:cols/></w:sectPr>").unwrap();
        let mut p = page_of(Some(&s));
        p["top"] = json!(1000);
        apply(&mut s, &p);
        assert_eq!(
            s.to_xml(),
            r#"<w:sectPr><w:pgMar w:top="1000" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/><w:cols/></w:sectPr>"#
        );
    }
}
