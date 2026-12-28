//! Text with formats as HTML: that is how it goes to other programs and comes from them.

use super::doc::*;
use super::lines::{Align, Dress, Shown, Under};
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::rc::Rc;

// ---------------------------------------------------------------- writing

fn escape(text: &str, out: &mut String) {
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("<br>"),
            '\t' => out.push_str("<span style=\"white-space:pre\">\t</span>"),
            '\u{a0}' => out.push_str("&nbsp;"),
            c => out.push(c),
        }
    }
}

/// The bytes of a picture by its key, for those that go along
pub type Media<'a> = &'a dyn Fn(&str) -> Option<Rc<Vec<u8>>>;

pub fn write(blocks: &Blocks, dress: &dyn Dress, media: Media) -> String {
    let mut out = String::from("<meta charset=\"utf-8\">");
    write_blocks(blocks, dress, media, &mut out);
    out
}

const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
/// Bytes as text, as pictures within HTML have them (base64)
fn encode(bytes: &[u8], out: &mut String) {
    for c in bytes.chunks(3) {
        let v = c.iter().fold(0u32, |v, b| v << 8 | u32::from(*b)) << (8 * (3 - c.len()));
        for i in 0..4 {
            out.push(if i <= c.len() { char::from(DIGITS[(v >> (18 - 6 * i) & 63) as usize]) } else { '=' });
        }
    }
}
/// The bytes of an address like `data:image/png;base64,iVBO...`
pub fn data_of(address: &str) -> Option<Vec<u8>> {
    let text = address.strip_prefix("data:")?.split_once(";base64,")?.1;
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut v, mut n) = (0u32, 0);
    for b in text.bytes().filter(|b| !b.is_ascii_whitespace() && *b != b'=') {
        v = v << 6 | DIGITS.iter().position(|d| *d == b)? as u32;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((v >> n) as u8);
            v &= (1 << n) - 1;
        }
    }
    Some(out)
}

fn write_blocks(blocks: &Blocks, dress: &dyn Dress, media: Media, out: &mut String) {
    for b in blocks {
        match &**b {
            Block::Para(p) => write_para(p, dress, media, out),
            Block::Table(t) => {
                out.push_str("<table style=\"border-collapse:collapse\" border=\"1\" cellpadding=\"5\">");
                for r in &t.rows {
                    out.push_str("<tr>");
                    for c in r.cells.iter().filter(|c| !c.is_continued() && !c.is_gap()) {
                        let _ = if c.columns() > 1 { write!(out, "<td colspan=\"{}\">", c.columns()) } else { write!(out, "<td>") };
                        write_blocks(&c.blocks, dress, media, out);
                        out.push_str("</td>");
                    }
                    out.push_str("</tr>");
                }
                out.push_str("</table>");
            }
            Block::Control { blocks, .. } => write_blocks(blocks, dress, media, out),
            Block::Raw { .. } => {}
        }
    }
}

fn write_para(p: &Para, dress: &dyn Dress, media: Media, out: &mut String) {
    let align = match p.attr("align").and_then(Value::as_str) {
        Some("center") => " style=\"text-align:center;margin:0\"",
        Some("right") => " style=\"text-align:right;margin:0\"",
        Some("both") => " style=\"text-align:justify;margin:0\"",
        _ => " style=\"margin:0\"",
    };
    let _ = write!(out, "<p{align}>");
    let mut at = 0;
    for r in &p.content.runs {
        let piece = p.content.slice(at..at + r.len);
        at += r.len;
        let look = dress.look(p, &r.marks);
        let link = find(&r.marks, Kind::Link).and_then(|m| m.attrs["href"].as_str()).filter(|h| !h.is_empty());
        if let Some(h) = link {
            out.push_str("<a href=\"");
            escape(h, out);
            out.push_str("\">");
        }
        // (the first name is the font, the others stand in for it)
        let font = look.font.split(',').next().unwrap_or("").replace('"', "");
        let _ = write!(out, "<span style=\"font-family:{font};font-size:{}pt;color:#{}", (look.size * 100.0).round() / 100.0, look.color.hex());
        for (on, css) in [(look.bold, ";font-weight:bold"), (look.italic, ";font-style:italic"), (look.under != Under::None, ";text-decoration:underline"), (look.strike > 0, ";text-decoration:line-through"), (look.rise > 0.0, ";vertical-align:super"), (look.rise < 0.0, ";vertical-align:sub")] {
            if on {
                out.push_str(css);
            }
        }
        if !look.back.is_none() {
            let _ = write!(out, ";background-color:#{}", look.back.hex());
        }
        out.push_str("\">");
        let mut atoms = piece.atoms.iter();
        for part in piece.text.split_inclusive(OBJECT) {
            escape(part.trim_end_matches(OBJECT), out);
            if part.ends_with(OBJECT) {
                let Some(a) = atoms.next() else { continue };
                match dress.atom(p, a, &r.marks) {
                    Shown::Text(label, _) => escape(&label, out),
                    Shown::Picture { size, name, key } => {
                        let Some(bytes) = media(&key) else { continue };
                        let kind = image::guess_format(&bytes).map_or("image/png", |f| f.to_mime_type());
                        let _ = write!(out, "<img width=\"{}\" height=\"{}\" alt=\"", (size.x * 4.0 / 3.0).round(), (size.y * 4.0 / 3.0).round());
                        escape(&name, out);
                        let _ = write!(out, "\" src=\"data:{kind};base64,");
                        encode(&bytes, out);
                        out.push_str("\">");
                    }
                    _ => {}
                }
            }
        }
        out.push_str("</span>");
        if link.is_some() {
            out.push_str("</a>");
        }
    }
    if p.content.is_empty() {
        out.push_str("&nbsp;");
    }
    out.push_str("</p>");
}

// ---------------------------------------------------------------- reading

struct Tag<'h> {
    name: String,
    end: bool,
    attrs: &'h str,
}

impl Tag<'_> {
    fn attr(&self, name: &str) -> Option<String> {
        let mut rest = self.attrs;
        loop {
            rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
            let end = rest.find(|c: char| c.is_whitespace() || c == '=')?;
            let (key, after) = rest.split_at(end);
            let after = after.trim_start();
            let Some(after) = after.strip_prefix('=') else {
                rest = after;
                continue;
            };
            let after = after.trim_start();
            let (value, next) = match after.chars().next()? {
                q @ ('"' | '\'') => {
                    let to = after[1..].find(q).map_or(after.len(), |i| i + 1);
                    (&after[1..to], after.get(to + 1..).unwrap_or(""))
                }
                _ => after.split_at(after.find(char::is_whitespace).unwrap_or(after.len())),
            };
            if key.eq_ignore_ascii_case(name) {
                let mut text = String::new();
                unescape(value, &mut text);
                return Some(text);
            }
            rest = next;
        }
    }
}

fn unescape(text: &str, out: &mut String) {
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        let end = rest.char_indices().take(12).find(|(_, c)| *c == ';').map(|(i, _)| i);
        let found = end.and_then(|end| {
            let name = &rest[1..end];
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => '\u{a0}',
                "ensp" => '\u{2002}',
                "emsp" => '\u{2003}',
                "ldquo" => '“',
                "rdquo" => '”',
                "lsquo" => '‘',
                "rsquo" => '’',
                "hellip" => '…',
                "mdash" => '—',
                "ndash" => '–',
                "middot" => '·',
                "bull" => '•',
                "copy" => '©',
                "reg" => '®',
                "trade" => '™',
                "times" => '×',
                "deg" => '°',
                "yen" => '¥',
                "euro" => '€',
                _ => {
                    let n = name.strip_prefix('#')?;
                    let v = match n.strip_prefix(['x', 'X']) {
                        Some(h) => u32::from_str_radix(h, 16).ok()?,
                        None => n.parse().ok()?,
                    };
                    char::from_u32(v)?
                }
            };
            Some((c, end + 1))
        });
        let (c, len) = found.unwrap_or(('&', 1));
        out.push(c);
        rest = &rest[len..];
    }
    out.push_str(rest);
}

/// `#rgb`, `#rrggbb`, `rgb(…)` or one of the common names, as six digits
fn color(css: &str) -> Option<String> {
    let v = css.trim().to_lowercase();
    if let Some(h) = v.strip_prefix('#') {
        return match h.len() {
            3 if h.is_ascii() => Some(h.chars().flat_map(|c| [c, c]).collect::<String>().to_uppercase()),
            6 | 8 if h.is_ascii() => Some(h[..6].to_uppercase()),
            _ => None,
        };
    }
    if let Some(n) = v.strip_prefix("rgb").map(|r| r.trim_start_matches('a')).and_then(|r| r.strip_prefix('(')) {
        let n: Vec<f32> = n.trim_end_matches(')').split([',', ' ', '/']).filter(|s| !s.is_empty()).filter_map(|s| s.trim().parse().ok()).collect();
        if n.len() < 3 || n.get(3) == Some(&0.0) {
            return None;
        }
        return Some(format!("{:02X}{:02X}{:02X}", n[0] as u8, n[1] as u8, n[2] as u8));
    }
    Some(match v.as_str() {
        "black" | "windowtext" => "000000",
        "white" => "FFFFFF",
        "red" => "FF0000",
        "green" => "008000",
        "blue" => "0000FF",
        "yellow" => "FFFF00",
        "gray" | "grey" => "808080",
        "orange" => "FFA500",
        "purple" => "800080",
        "navy" => "000080",
        "teal" => "008080",
        "maroon" => "800000",
        "silver" => "C0C0C0",
        _ => return None,
    }
    .into())
}

fn points(css: &str) -> Option<f64> {
    let v = css.trim();
    let number = |end: &str| v.strip_suffix(end)?.trim().parse::<f64>().ok();
    let pt = number("pt").or_else(|| number("px").map(|n| n * 0.75))?;
    (pt > 0.5).then(|| (pt * 2.0).round() / 2.0)
}

/// What the elements around the text say about it
#[derive(Clone)]
struct Around {
    name: String,
    marks: Marks,
    align: Option<&'static str>,
    pre: bool,
    list: Option<(bool, u64)>,
    style: Option<&'static str>,
    /// How many blocks there were before it
    from: usize,
}

#[derive(Default)]
struct Reader {
    blocks: Blocks,
    now: Option<Para>,
    /// The tables around, each with its rows so far and the blocks before it
    tables: Vec<(Blocks, Vec<Row>)>,
    space: bool,
}

impl Reader {
    fn end_para(&mut self) {
        if let Some(mut p) = self.now.take() {
            while p.text().ends_with(' ') {
                let n = p.text().len();
                p.content.replace(n - 1..n, Content::default());
            }
            self.blocks.push(para(p));
        }
        self.space = false;
    }
    fn para(&mut self, around: &Around) -> &mut Para {
        self.now.get_or_insert_with(|| {
            let mut p = Para::default();
            if let Some(a) = around.align {
                p.set("align", json!(a));
            }
            if let Some((numbered, level)) = around.list {
                p.set("num", json!({"id": if numbered { "__decimal" } else { "__bullet" }, "lvl": level.min(8)}));
            }
            if let Some(s) = around.style {
                p.set("style", json!(s));
            }
            p
        })
    }
    fn text(&mut self, raw: &str, around: &Around) {
        let mut text = String::new();
        unescape(raw, &mut text);
        if !around.pre {
            // white space of any length is one space, and none at the beginning of a line
            let mut one = String::new();
            for c in text.chars() {
                if matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}') {
                    self.space = true;
                } else {
                    if std::mem::take(&mut self.space) && (!one.is_empty() || self.now.as_ref().is_some_and(|p| !p.content.is_empty() && !p.text().ends_with([' ', '\n']))) {
                        one.push(' ');
                    }
                    one.push(c);
                }
            }
            text = one;
        } else {
            text = text.replace("\r\n", "\n");
        }
        if !text.is_empty() {
            self.para(around).content.append(Content::plain(&text, &around.marks));
        }
        if self.space && !around.pre && self.now.as_ref().is_some_and(|p| !p.content.is_empty()) {
            // (it may come before the next piece; at the end it is taken away)
            if let Some(p) = self.now.as_mut().filter(|p| !p.text().ends_with([' ', '\n'])) {
                p.content.append(Content::plain(" ", &around.marks));
            }
            self.space = false;
        }
    }
    fn end_cell(&mut self) {
        self.end_para();
        if let Some(cell) = self.tables.last_mut().and_then(|t| t.1.last_mut()).and_then(|r| r.cells.last_mut()) {
            if cell.blocks.is_empty() {
                cell.blocks = std::mem::take(&mut self.blocks);
                if cell.blocks.last().is_none_or(|b| b.para().is_none()) {
                    cell.blocks.push(para(Para::default()));
                }
            }
        }
        self.blocks.clear();
    }
    fn end_table(&mut self) {
        self.end_cell();
        let Some((before, mut rows)) = self.tables.pop() else { return };
        self.blocks = before;
        rows.retain(|r| !r.cells.is_empty());
        let widest = rows.iter().map(|r| r.cells.iter().map(Cell::columns).sum::<usize>()).max().unwrap_or(0);
        for r in &mut rows {
            for _ in r.cells.iter().map(Cell::columns).sum::<usize>()..widest {
                r.cells.push(Cell { attrs: Attrs::new(), blocks: vec![para(Para::default())] });
            }
        }
        if !rows.is_empty() {
            self.blocks.push(Rc::new(Block::Table(Table { attrs: Attrs::new(), rows: rows.into_iter().map(Rc::new).collect() })));
        }
    }
}

const BLOCKS: [&str; 22] = ["p", "div", "h1", "h2", "h3", "h4", "h5", "h6", "li", "ul", "ol", "blockquote", "pre", "section", "article", "header", "footer", "dt", "dd", "body", "center", "main"];
const EMPTY: [&str; 8] = ["br", "img", "meta", "link", "hr", "input", "col", "wbr"];

/// The paragraphs and tables of a web page or a piece of one. Pictures come as atoms
/// of the kind "image" with their address in `src`.
pub fn read(html: &str) -> Blocks {
    // what programs put on the clipboard says which part of it is meant
    let html = html.split_once("<!--StartFragment-->").map_or(html, |(_, r)| r.split_once("<!--EndFragment-->").map_or(r, |(r, _)| r));
    let mut r = Reader::default();
    let mut stack = vec![Around { name: String::new(), marks: no_marks(), align: None, pre: false, list: None, style: None, from: 0 }];
    let mut rest = html;
    while !rest.is_empty() {
        let top = stack.last().cloned().unwrap_or_else(|| stack[0].clone());
        let Some(at) = rest.find('<') else {
            r.text(rest, &top);
            break;
        };
        if at > 0 {
            r.text(&rest[..at], &top);
            rest = &rest[at..];
        }
        if rest.starts_with("<!--") {
            rest = rest.find("-->").map_or("", |i| &rest[i + 3..]);
            continue;
        }
        if rest.starts_with("<!") || rest.starts_with("<?") {
            let end = rest.find('>').map_or(rest.len(), |i| i + 1);
            if rest[..end].contains("!supportLists") {
                // Word writes the mark of a list as text; the paragraph is made one of a list
                let inside = rest[end..].find("<![endif]>").map_or("", |i| &rest[end..end + i]);
                let mut mark = String::new();
                let mut open = false;
                for c in inside.chars() {
                    match c {
                        '<' => open = true,
                        '>' => open = false,
                        c if !open && mark.len() < 8 => mark.push(c),
                        _ => {}
                    }
                }
                let numbered = mark.trim_start().starts_with(|c: char| c.is_alphanumeric() && c != 'o' && c != 'l' && c != 'n') || mark.trim_start().starts_with(['(', '（']);
                let p = r.para(&top);
                p.set("num", json!({"id": if numbered { "__decimal" } else { "__bullet" }, "lvl": 0}));
                rest = &rest[end + inside.len()..];
                continue;
            }
            rest = &rest[end..];
            continue;
        }
        let is_tag = rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/');
        // (a ">" in the value of an attribute does not end the tag)
        let mut quote = None;
        let end = rest.char_indices().skip(1).find(|(_, c)| {
            match (quote, c) {
                (None, '"' | '\'') => quote = Some(*c),
                (Some(q), c) if q == *c => quote = None,
                (None, '>') => return true,
                _ => {}
            }
            false
        });
        let Some((end, _)) = end.filter(|_| is_tag) else {
            r.text("&lt;", &top);
            rest = &rest[1..];
            continue;
        };
        let inside = &rest[1..end];
        rest = &rest[end + 1..];
        let (is_end, inside) = match inside.strip_prefix('/') {
            Some(i) => (true, i),
            None => (false, inside),
        };
        let cut = inside.find(|c: char| c.is_whitespace() || c == '/').unwrap_or(inside.len());
        let tag = Tag { name: inside[..cut].to_ascii_lowercase(), end: is_end, attrs: &inside[cut..] };
        let name = tag.name.as_str();
        if matches!(name, "style" | "script" | "title" | "head" | "xml") && !tag.end && !inside.ends_with('/') {
            let close = format!("</{name}");
            let small = rest.to_ascii_lowercase();
            rest = small.find(&close).map_or("", |i| rest[i..].find('>').map_or("", |j| &rest[i + j + 1..]));
            continue;
        }
        match (name, tag.end) {
            ("br", _) => {
                r.space = false;
                let marks = top.marks.clone();
                r.para(&top).content.append(Content::plain("\n", &marks));
                continue;
            }
            ("img", false) => {
                let src = tag.attr("src").unwrap_or_default();
                let size = |k: &str| tag.attr(k).and_then(|v| v.trim_end_matches("px").parse::<f64>().ok());
                let atom = Atom::new("image", json!({"src": src, "alt": tag.attr("alt").unwrap_or_default(), "width": size("width"), "height": size("height")}));
                let marks = top.marks.clone();
                r.para(&top).content.append(Content::atom(atom, &marks));
                continue;
            }
            ("table", false) => {
                r.end_para();
                let before = std::mem::take(&mut r.blocks);
                r.tables.push((before, Vec::new()));
            }
            ("table", true) => r.end_table(),
            ("tr", false) if !r.tables.is_empty() => {
                r.end_cell();
                if let Some(t) = r.tables.last_mut() {
                    t.1.push(Row { attrs: Attrs::new(), cells: Vec::new() });
                }
            }
            ("td" | "th", false) if !r.tables.is_empty() => {
                r.end_cell();
                let mut attrs = Attrs::new();
                if let Some(n) = tag.attr("colspan").and_then(|v| v.parse::<u64>().ok()).filter(|n| (2..=63).contains(n)) {
                    attrs.insert("colspan".into(), json!(n));
                }
                if let Some(t) = r.tables.last_mut() {
                    if t.1.is_empty() {
                        t.1.push(Row { attrs: Attrs::new(), cells: Vec::new() });
                    }
                    if let Some(row) = t.1.last_mut() {
                        row.cells.push(Cell { attrs, blocks: Vec::new() });
                    }
                }
            }
            ("td" | "th", true) if !r.tables.is_empty() => r.end_cell(),
            (n, end) if BLOCKS.contains(&n) => {
                let empty = r.now.is_none();
                r.end_para();
                if end && empty && matches!(n, "p" | "li") && stack.last().is_some_and(|t| t.name == n && t.from == r.blocks.len()) {
                    r.para(&top); // an empty line
                    r.end_para();
                }
            }
            _ => {}
        }
        if tag.end {
            if let Some(i) = stack.iter().rposition(|a| a.name == name).filter(|i| *i > 0) {
                stack.truncate(i);
            }
            continue;
        }
        if EMPTY.contains(&name) || inside.ends_with('/') && !BLOCKS.contains(&name) {
            continue;
        }
        let mut a = top.clone();
        (a.name, a.from) = (name.to_string(), r.blocks.len());
        style_of(&tag, &mut a);
        stack.push(a);
    }
    while !r.tables.is_empty() {
        r.end_table();
    }
    r.end_para();
    r.blocks
}

/// What an element says about the text in it
fn style_of(tag: &Tag, a: &mut Around) {
    let on = json!({"on": true});
    let mut set = |kind: Kind, v: Option<Value>| a.marks = with(&a.marks, kind, v);
    match tag.name.as_str() {
        "b" | "strong" | "th" => set(Kind::Bold, Some(on)),
        "i" | "em" | "cite" => set(Kind::Italic, Some(on)),
        "u" | "ins" => set(Kind::Underline, Some(json!({"val": "single"}))),
        "s" | "strike" | "del" => set(Kind::Strike, Some(on)),
        "sup" => set(Kind::Sup, Some(Value::Null)),
        "sub" => set(Kind::Sub, Some(Value::Null)),
        "a" => {
            if let Some(h) = tag.attr("href").filter(|h| h.contains(':') && !h.starts_with("javascript") && !h.starts_with("file:")) {
                set(Kind::Link, Some(json!({"href": h})));
            }
        }
        "font" => {
            if let Some(c) = tag.attr("color").and_then(|c| color(&c)) {
                set(Kind::Color, Some(json!({"map": {"w:val": c}})));
            }
        }
        "h1" => a.style = Some("Heading1"),
        "h2" => a.style = Some("Heading2"),
        "h3" | "h4" | "h5" | "h6" => a.style = Some("Heading3"),
        "p" | "div" => a.style = None,
        "ul" | "ol" => a.list = Some((tag.name == "ol", a.list.map_or(0, |l| l.1 + 1))),
        "pre" => a.pre = true,
        "center" => a.align = Some("center"),
        _ => {}
    }
    if let Some(v) = tag.attr("align") {
        a.align = align_of(&v).or(a.align);
    }
    let Some(css) = tag.attr("style") else { return };
    let mut set = |kind: Kind, v: Option<Value>| a.marks = with(&a.marks, kind, v);
    for rule in css.split(';') {
        let Some((key, value)) = rule.split_once(':') else { continue };
        let (key, value) = (key.trim().to_ascii_lowercase(), value.trim().trim_end_matches("!important").trim());
        match key.as_str() {
            "font-weight" => {
                let bold = value.starts_with("bold") || value.parse::<u32>().is_ok_and(|n| n >= 600);
                set(Kind::Bold, bold.then(|| json!({"on": true})));
            }
            "font-style" => set(Kind::Italic, value.starts_with("italic").then(|| json!({"on": true}))),
            "text-decoration" | "text-decoration-line" => {
                if value.contains("underline") {
                    set(Kind::Underline, Some(json!({"val": "single"})));
                }
                if value.contains("line-through") {
                    set(Kind::Strike, Some(json!({"on": true})));
                }
            }
            "vertical-align" if value == "super" => set(Kind::Sup, Some(Value::Null)),
            "vertical-align" if value == "sub" => set(Kind::Sub, Some(Value::Null)),
            "font-size" => {
                if let Some(pt) = points(value) {
                    set(Kind::Size, Some(json!({"pt": pt})));
                }
            }
            "color" => {
                if let Some(c) = color(value) {
                    set(Kind::Color, Some(json!({"map": {"w:val": c}})));
                }
            }
            "font-family" => {
                let name = value.split(',').next().unwrap_or("").trim().trim_matches(['"', '\'']);
                let generic = matches!(name, "" | "inherit" | "initial" | "serif" | "sans-serif" | "monospace" | "system-ui" | "cursive") || name.starts_with(['-', '.']);
                if !generic && name.len() < 64 {
                    set(Kind::Font, Some(json!({"map": {"w:ascii": name, "w:hAnsi": name, "w:eastAsia": name, "w:cs": name}})));
                }
            }
            "text-align" => a.align = align_of(value).or(a.align),
            "white-space" | "white-space-collapse" => a.pre = value.starts_with("pre"),
            _ => {}
        }
    }
}

fn align_of(v: &str) -> Option<&'static str> {
    match v.trim() {
        "center" => Some("center"),
        "right" | "end" => Some("right"),
        "justify" => Some("both"),
        "left" | "start" => Some("left"),
        _ => None,
    }
}
/// The name the files have for an alignment
pub fn align_name(a: Align) -> &'static str {
    match a {
        Align::Left => "left",
        Align::Center => "center",
        Align::Right => "right",
        Align::Justify => "both",
        Align::Distribute => "distribute",
    }
}

#[cfg(test)]
mod tests {
    use super::super::lines::Look;
    use super::*;

    fn plain(html: &str) -> String {
        Doc { blocks: read(html), page: None }.plain()
    }
    fn mark(b: &Blocks, block: usize, run: usize, kind: Kind) -> Option<Value> {
        find(&b[block].para()?.content.runs.get(run)?.marks, kind).map(|m| m.attrs.clone())
    }

    #[test]
    fn reads_text_and_formats() {
        let b = read("<html><head><title>x</title><style>p{a:b}</style></head><body>\n<!--StartFragment--><p style='text-align: center; color: rgb(255, 0, 0)'>One  <b>two</b>\n three</p><div>four<br>five</div><h1>Six &amp; &#19971;</h1><!--EndFragment--></body></html>");
        let d = Doc { blocks: b.clone(), page: None };
        assert_eq!(d.plain(), "One two three\nfour\nfive\nSix & 七");
        assert_eq!(b[0].para().unwrap().attrs["align"], "center");
        assert_eq!(mark(&b, 0, 1, Kind::Bold), Some(json!({"on": true})));
        assert_eq!(mark(&b, 0, 1, Kind::Color), Some(json!({"map": {"w:val": "FF0000"}})));
        assert_eq!(b[2].para().unwrap().attrs["style"], "Heading1");
        assert_eq!(plain("a < b <notatag> c"), "a < b  c".replace("  ", " "));
        assert_eq!(plain("<p>a</p><p></p><p>b</p>"), "a\n\nb");
        assert_eq!(plain("<pre>a  b\nc</pre>"), "a  b\nc");
        assert_eq!(plain("<span>a </span><span>b</span>"), "a b");
    }

    #[test]
    fn reads_lists_and_tables() {
        let b = read("<ul><li>a<ol><li>b</li></ol></li><li>c</li></ul>");
        let num = |i: usize| b[i].para().unwrap().attrs["num"].clone();
        assert_eq!((b.len(), num(0), num(1), num(2)), (3, json!({"id": "__bullet", "lvl": 0}), json!({"id": "__decimal", "lvl": 1}), json!({"id": "__bullet", "lvl": 0})));
        let b = read("x<table><tr><td colspan=2>a</td></tr><tr><td>b<td>c<table><tr><td>d</table></table>y");
        assert_eq!(Doc { blocks: b.clone(), page: None }.plain(), "x\na\nb\nc\nd\n\ny");
        let Block::Table(t) = &*b[1] else { panic!() };
        assert_eq!((t.rows.len(), t.rows[0].cells.len(), t.rows[1].cells.len()), (2, 1, 2));
        // from Word
        let b = read("<p class=MsoListParagraph><![if !supportLists]><span>1.<span>&nbsp;</span></span><![endif]>text</p>");
        assert_eq!((b[0].para().unwrap().text(), num_of(&b[0])), ("text", "__decimal".to_string()));
    }
    fn num_of(b: &Rc<Block>) -> String {
        b.para().unwrap().attrs["num"]["id"].as_str().unwrap().into()
    }

    #[test]
    fn writes_what_it_reads() {
        struct Plain;
        impl Dress for Plain {
            fn look(&self, _: &Para, marks: &Marks) -> Look {
                Look { bold: find(marks, Kind::Bold).is_some(), ..Look::new("Arial", 11.0) }
            }
            fn atom(&self, _: &Para, a: &Atom, _: &Marks) -> Shown {
                Shown::Text(a.text("label").into(), Look::new("Arial", 11.0))
            }
        }
        let b = read("<p align=right>a &lt;b&gt; <b>bold</b></p><table><tr><td>1</td><td>2</td></tr></table><p>end</p>");
        let again = read(&write(&b, &Plain, &|_| None));
        assert_eq!(Doc { blocks: again.clone(), page: None }.plain(), Doc { blocks: b.clone(), page: None }.plain());
        assert_eq!(again[0].para().unwrap().attrs["align"], "right");
        assert!(mark(&again, 0, 1, Kind::Bold).is_some());
        assert!(mark(&again, 0, 0, Kind::Bold).is_none());
    }
}
