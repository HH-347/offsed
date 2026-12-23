//! Finds the visible text inside an Office XML part and edits it in place.
//!
//! Office splits one line of text across many "runs" (each with its own
//! formatting), e.g. `<w:r><w:t>Hel</w:t></w:r><w:r><w:t>lo</w:t></w:r>`.
//! We group the text nodes of each paragraph, search the joined text, and
//! write the result back into the original runs. Every byte outside the
//! changed text nodes is left untouched, so formatting is preserved.

use anyhow::Result;
use quick_xml::events::Event;
use quick_xml::reader::Reader;

/// One `<x:t>` element inside a paragraph.
#[derive(Debug, Clone)]
pub struct Segment {
    /// Byte span of the start tag, e.g. `<w:t xml:space="preserve">`.
    pub tag: (usize, usize),
    /// Byte span of the escaped text content (may be empty).
    pub span: (usize, usize),
    /// Unescaped text.
    pub text: String,
    /// True when the element needs `xml:space="preserve"` to keep edge spaces.
    pub needs_preserve: bool,
    /// False if the text came from CDATA; such paragraphs are never edited.
    pub editable: bool,
}

/// A paragraph (or a shared-string item in Excel): segments that read as one line.
pub type Group = Vec<Segment>;

/// A match to replace: byte range in the joined paragraph text, and the new text.
pub type Hit = (usize, usize, String);

fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

fn is_container(l: &str) -> bool {
    matches!(l, "p" | "si" | "is")
}

fn is_break(l: &str) -> bool {
    matches!(l, "br" | "tab" | "cr")
}

/// Scan an XML part and return its text, grouped by paragraph.
pub fn scan(xml: &[u8]) -> Result<Vec<Group>> {
    let mut reader = Reader::from_reader(xml);
    reader.config_mut().trim_text(false);

    let mut groups: Vec<Group> = Vec::new();
    let mut stack: Vec<Group> = Vec::new();
    let mut current: Option<Segment> = None; // open <t> element
    let mut rph_depth = 0usize; // Excel phonetic hints: not visible text

    loop {
        let pos = reader.buffer_position() as usize;
        let ev = reader.read_event()?;
        let end = reader.buffer_position() as usize;
        match ev {
            Event::Start(e) => {
                let name = e.name();
                let l = local(name.as_ref());
                if l == "rPh" {
                    rph_depth += 1;
                } else if is_container(l) {
                    stack.push(Vec::new());
                } else if l == "t" && rph_depth == 0 && !stack.is_empty() {
                    current = Some(Segment {
                        tag: (pos, end),
                        span: (end, end),
                        text: String::new(),
                        needs_preserve: name.as_ref() != "a:t",
                        editable: true,
                    });
                } else if is_break(l) {
                    flush_top(&mut stack, &mut groups);
                }
            }
            Event::Empty(e) => {
                if is_break(local(e.name().as_ref())) {
                    flush_top(&mut stack, &mut groups);
                }
            }
            Event::Text(t) => {
                if let Some(seg) = current.as_mut() {
                    if seg.text.is_empty() {
                        seg.span.0 = pos;
                    }
                    seg.span.1 = end;
                    seg.text.push_str(&t);
                }
            }
            Event::GeneralRef(r) => {
                if let Some(seg) = current.as_mut() {
                    if seg.text.is_empty() {
                        seg.span.0 = pos;
                    }
                    seg.span.1 = end;
                    seg.text.push_str(&crate::xml::entity(&r)?);
                }
            }
            Event::CData(c) => {
                if let Some(seg) = current.as_mut() {
                    // Rare in Office files: visible to dump, never edited.
                    seg.text.push_str(&c);
                    seg.editable = false;
                }
            }
            Event::End(e) => {
                let name = e.name();
                let l = local(name.as_ref());
                if l == "rPh" {
                    rph_depth = rph_depth.saturating_sub(1);
                } else if l == "t" {
                    if let (Some(seg), Some(top)) = (current.take(), stack.last_mut()) {
                        top.push(seg);
                    }
                } else if is_container(l)
                    && let Some(g) = stack.pop()
                    && !g.is_empty()
                {
                    groups.push(g);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }
    // Keep document order (nested text boxes close before their parent).
    groups.sort_by_key(|g| g[0].tag.0);
    Ok(groups)
}

fn flush_top(stack: &mut [Group], groups: &mut Vec<Group>) {
    if let Some(top) = stack.last_mut()
        && !top.is_empty()
    {
        groups.push(std::mem::take(top));
    }
}

pub fn joined(g: &Group) -> String {
    g.iter().map(|s| s.text.as_str()).collect()
}

/// Spread the replacements over the original segments.
/// New text goes into the run where each match starts, so it keeps that run's formatting.
fn distribute(g: &Group, full: &str, hits: &[Hit]) -> Vec<String> {
    let mut bounds = Vec::with_capacity(g.len());
    let mut acc = 0;
    for s in g {
        bounds.push((acc, acc + s.text.len()));
        acc += s.text.len();
    }
    let mut out = vec![String::new(); g.len()];
    let copy = |out: &mut Vec<String>, from: usize, to: usize| {
        for (i, &(a, b)) in bounds.iter().enumerate() {
            let (lo, hi) = (from.max(a), to.min(b));
            if lo < hi {
                out[i].push_str(&full[lo..hi]);
            }
        }
    };
    let mut cur = 0;
    for (ms, me, rep) in hits {
        copy(&mut out, cur, *ms);
        let owner = bounds
            .iter()
            .position(|&(a, b)| a <= *ms && *ms < b)
            .unwrap_or(0);
        out[owner].push_str(rep);
        cur = *me;
    }
    copy(&mut out, cur, full.len());
    out
}

/// Apply `find` to every paragraph of an XML part.
/// Returns the new XML (None if nothing changed) and the number of replacements.
pub fn rewrite<F>(xml: &[u8], find: F) -> Result<(Option<Vec<u8>>, usize)>
where
    F: Fn(&str) -> Vec<Hit>,
{
    let groups = scan(xml)?;
    let mut edits: Vec<(usize, usize, Vec<u8>)> = Vec::new();
    let mut count = 0;

    for g in &groups {
        if g.iter().any(|s| !s.editable) {
            continue;
        }
        let full = joined(g);
        let hits: Vec<Hit> = find(&full).into_iter().filter(|h| h.0 < h.1).collect();
        if hits.is_empty() {
            continue;
        }
        count += hits.len();
        let new_texts = distribute(g, &full, &hits);
        for (seg, new) in g.iter().zip(new_texts) {
            if new == seg.text {
                continue;
            }
            let edge_space =
                new.starts_with(char::is_whitespace) || new.ends_with(char::is_whitespace);
            let tag = &xml[seg.tag.0..seg.tag.1];
            if seg.needs_preserve && edge_space && !contains(tag, b"xml:space") {
                let mut t = tag[..tag.len() - 1].to_vec();
                t.extend_from_slice(b" xml:space=\"preserve\">");
                edits.push((seg.tag.0, seg.tag.1, t));
            }
            let esc = quick_xml::escape::partial_escape(&new);
            edits.push((seg.span.0, seg.span.1, esc.as_bytes().to_vec()));
        }
    }
    if edits.is_empty() {
        return Ok((None, count));
    }
    edits.sort_by_key(|e| e.0);
    let mut out = Vec::with_capacity(xml.len() + 64);
    let mut cur = 0;
    for (a, b, bytes) in edits {
        out.extend_from_slice(&xml[cur..a]);
        out.extend_from_slice(&bytes);
        cur = b;
    }
    out.extend_from_slice(&xml[cur..]);
    Ok((Some(out), count))
}

fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lit(find: &'static str, rep: &'static str) -> impl Fn(&str) -> Vec<Hit> {
        move |s: &str| {
            s.match_indices(find)
                .map(|(i, m)| (i, i + m.len(), rep.to_string()))
                .collect()
        }
    }

    #[test]
    fn replaces_across_runs_and_keeps_tags() {
        let xml = br#"<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Hel</w:t></w:r><w:r><w:t>lo world</w:t></w:r></w:p>"#;
        let (out, n) = rewrite(xml, lit("Hello", "Bye")).unwrap();
        assert_eq!(n, 1);
        let out = String::from_utf8(out.unwrap()).unwrap();
        assert_eq!(
            out,
            r#"<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>Bye</w:t></w:r><w:r><w:t xml:space="preserve"> world</w:t></w:r></w:p>"#
        );
    }

    #[test]
    fn escapes_and_unescapes() {
        let xml = br#"<a:p><a:r><a:t>A &amp; B</a:t></a:r></a:p>"#;
        let (out, _) = rewrite(xml, lit("A & B", "<C>")).unwrap();
        assert_eq!(
            String::from_utf8(out.unwrap()).unwrap(),
            r#"<a:p><a:r><a:t>&lt;C&gt;</a:t></a:r></a:p>"#
        );
    }

    #[test]
    fn breaks_split_paragraphs() {
        let xml = br#"<a:p><a:r><a:t>ab</a:t></a:r><a:br/><a:r><a:t>cd</a:t></a:r></a:p>"#;
        let g = scan(xml).unwrap();
        assert_eq!(g.len(), 2);
    }

    #[test]
    fn text_box_inside_paragraph_is_its_own_group() {
        let xml = br#"<w:p><w:r><w:t>outer</w:t></w:r><w:r><w:txbxContent><w:p><w:r><w:t>inner</w:t></w:r></w:p></w:txbxContent></w:r><w:r><w:t> tail</w:t></w:r></w:p>"#;
        let texts: Vec<String> = scan(xml).unwrap().iter().map(joined).collect();
        assert_eq!(texts, vec!["outer tail", "inner"]);
    }

    #[test]
    fn excel_phonetic_hints_are_ignored() {
        let xml = r#"<si><t>漢字</t><rPh sb="0" eb="2"><t>かんじ</t></rPh></si>"#;
        let texts: Vec<String> = scan(xml.as_bytes()).unwrap().iter().map(joined).collect();
        assert_eq!(texts, vec!["漢字"]);
    }

    #[test]
    fn no_change_returns_none() {
        let xml = br#"<si><t>hello</t></si>"#;
        let (out, n) = rewrite(xml, lit("zzz", "y")).unwrap();
        assert!(out.is_none());
        assert_eq!(n, 0);
    }
}
