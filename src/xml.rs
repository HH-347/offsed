//! A small XML tree, enough to read an Office part, change it and write it back.
//! Element and attribute names keep their prefixes (`w:p`), exactly as in the file.

use anyhow::{Result, bail};
use quick_xml::events::{BytesStart, Event};
use quick_xml::reader::Reader;

#[derive(Debug, Clone, PartialEq)]
pub enum Node {
    El(El),
    Text(String),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct El {
    pub name: String,
    pub attrs: Vec<(String, String)>,
    pub children: Vec<Node>,
}

/// A parsed part: the XML declaration (if any) and the root element.
#[derive(Debug, Clone)]
pub struct Doc {
    pub decl: Option<String>,
    pub root: El,
}

fn start_el(e: &BytesStart) -> Result<El> {
    let mut el = El {
        name: String::from_utf8_lossy(e.name().as_ref()).into_owned(),
        ..Default::default()
    };
    for a in e.attributes() {
        let a = a?;
        let key = String::from_utf8_lossy(a.key.as_ref()).into_owned();
        let value = a.unescape_value()?.into_owned();
        el.attrs.push((key, value));
    }
    Ok(el)
}

pub fn parse(xml: &[u8]) -> Result<Doc> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);
    let mut decl = None;
    let mut stack: Vec<El> = Vec::new();
    let mut root: Option<El> = None;
    loop {
        match reader.read_event()? {
            Event::Decl(d) => {
                decl = Some(format!("<?{}?>", String::from_utf8_lossy(&d)));
            }
            Event::Start(e) => stack.push(start_el(&e)?),
            Event::Empty(e) => {
                let el = start_el(&e)?;
                match stack.last_mut() {
                    Some(p) => p.children.push(Node::El(el)),
                    None => root = Some(el),
                }
            }
            Event::End(_) => {
                let Some(el) = stack.pop() else {
                    bail!("unbalanced XML")
                };
                match stack.last_mut() {
                    Some(p) => p.children.push(Node::El(el)),
                    None => root = Some(el),
                }
            }
            Event::Text(t) => {
                if let Some(p) = stack.last_mut() {
                    let s = t.unescape()?.into_owned();
                    if let Some(Node::Text(prev)) = p.children.last_mut() {
                        prev.push_str(&s);
                    } else {
                        p.children.push(Node::Text(s));
                    }
                }
            }
            Event::CData(c) => {
                if let Some(p) = stack.last_mut() {
                    p.children
                        .push(Node::Text(String::from_utf8_lossy(&c).into_owned()));
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    let Some(root) = root else { bail!("empty XML") };
    Ok(Doc { decl, root })
}

impl Doc {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut s = String::with_capacity(4096);
        if let Some(d) = &self.decl {
            s.push_str(d);
            s.push_str("\r\n");
        }
        self.root.write(&mut s);
        s.into_bytes()
    }
}

/// Escape text for XML (also drops characters XML 1.0 cannot hold).
pub fn esc_text(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\t' | '\n' | '\r' => out.push(c),
            c if (c as u32) < 0x20 || c == '\u{FFFE}' || c == '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
}

pub fn esc_attr(s: &str, out: &mut String) {
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#10;"),
            '\r' => out.push_str("&#13;"),
            '\t' => out.push_str("&#9;"),
            c if (c as u32) < 0x20 => {}
            c => out.push(c),
        }
    }
}

impl El {
    pub fn new(name: &str) -> El {
        El {
            name: name.to_string(),
            ..Default::default()
        }
    }

    pub fn with_attr(mut self, k: &str, v: &str) -> El {
        self.set_attr(k, v);
        self
    }

    pub fn with_child(mut self, c: El) -> El {
        self.children.push(Node::El(c));
        self
    }

    pub fn attr(&self, name: &str) -> Option<&str> {
        self.attrs
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    pub fn set_attr(&mut self, name: &str, value: &str) {
        if let Some(a) = self.attrs.iter_mut().find(|(k, _)| k == name) {
            a.1 = value.to_string();
        } else {
            self.attrs.push((name.to_string(), value.to_string()));
        }
    }

    pub fn remove_attr(&mut self, name: &str) {
        self.attrs.retain(|(k, _)| k != name);
    }

    pub fn elements(&self) -> impl Iterator<Item = &El> {
        self.children.iter().filter_map(|n| match n {
            Node::El(e) => Some(e),
            _ => None,
        })
    }

    pub fn child(&self, name: &str) -> Option<&El> {
        self.elements().find(|e| e.name == name)
    }

    pub fn child_mut(&mut self, name: &str) -> Option<&mut El> {
        self.children.iter_mut().find_map(|n| match n {
            Node::El(e) if e.name == name => Some(e),
            _ => None,
        })
    }

    pub fn remove_children(&mut self, name: &str) {
        self.children
            .retain(|n| !matches!(n, Node::El(e) if e.name == name));
    }

    /// Concatenated text of all descendants.
    pub fn text(&self) -> String {
        let mut s = String::new();
        self.collect_text(&mut s);
        s
    }

    fn collect_text(&self, s: &mut String) {
        for n in &self.children {
            match n {
                Node::Text(t) => s.push_str(t),
                Node::El(e) => e.collect_text(s),
            }
        }
    }

    /// Text of `w:t` / `a:t` descendants only (what a reader sees).
    pub fn visible_text(&self) -> String {
        let mut s = String::new();
        self.collect_visible(&mut s);
        s
    }

    fn collect_visible(&self, s: &mut String) {
        for e in self.elements() {
            match e.name.as_str() {
                "w:t" | "a:t" | "m:t" => s.push_str(&e.text()),
                "w:tab" => s.push('\t'),
                "w:br" | "w:cr" => s.push(' '),
                "w:delText" | "w:instrText" => {}
                _ => e.collect_visible(s),
            }
        }
    }

    /// First descendant with this name (depth first).
    pub fn find(&self, name: &str) -> Option<&El> {
        for e in self.elements() {
            if e.name == name {
                return Some(e);
            }
            if let Some(f) = e.find(name) {
                return Some(f);
            }
        }
        None
    }

    pub fn write(&self, out: &mut String) {
        out.push('<');
        out.push_str(&self.name);
        for (k, v) in &self.attrs {
            out.push(' ');
            out.push_str(k);
            out.push_str("=\"");
            esc_attr(v, out);
            out.push('"');
        }
        if self.children.is_empty() {
            out.push_str("/>");
            return;
        }
        out.push('>');
        for n in &self.children {
            match n {
                Node::Text(t) => esc_text(t, out),
                Node::El(e) => e.write(out),
            }
        }
        out.push_str("</");
        out.push_str(&self.name);
        out.push('>');
    }

    pub fn to_xml(&self) -> String {
        let mut s = String::new();
        self.write(&mut s);
        s
    }
}

/// Parse a fragment such as `<w:pPr>...</w:pPr>` whose prefixes are declared elsewhere.
pub fn parse_fragment(xml: &str) -> Result<El> {
    Ok(parse(xml.as_bytes())?.root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip() {
        let src = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="x"><w:body><w:p><w:r><w:t xml:space="preserve"> a &amp; b </w:t></w:r></w:p><w:sectPr/></w:body></w:document>"#;
        let d = parse(src.as_bytes()).unwrap();
        let out = String::from_utf8(d.to_bytes()).unwrap();
        assert!(out.contains(r#"<w:t xml:space="preserve"> a &amp; b </w:t>"#));
        assert!(out.contains("<w:sectPr/>"));
        assert_eq!(d.root.find("w:t").unwrap().text(), " a & b ");
    }
}
