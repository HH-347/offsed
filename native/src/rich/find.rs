//! Finding words in a text.

use super::doc::{Doc, Path};

/// Where the text occurs: the paragraph, and from where to where in it
pub fn matches(doc: &Doc, wanted: &str, match_case: bool) -> Vec<(Path, usize, usize)> {
    let mut out = Vec::new();
    if wanted.is_empty() {
        return out;
    }
    doc.each_para(&mut |path, _, p| {
        out.extend(in_line(p.text(), wanted, match_case).into_iter().map(|(a, b)| (path.clone(), a, b)));
        true
    });
    out
}

/// The same in one line. Large and small letters are the same if they are not to be told
/// apart, also where they do not have the same length.
pub fn in_line(text: &str, wanted: &str, match_case: bool) -> Vec<(usize, usize)> {
    if match_case {
        return text.match_indices(wanted).map(|(i, m)| (i, i + m.len())).collect();
    }
    let small = |c: char| c.to_lowercase();
    let wanted: Vec<char> = wanted.chars().flat_map(small).collect();
    // every small letter with the place of the one it comes from
    let all: Vec<(char, usize, usize)> = text.char_indices().flat_map(|(i, c)| small(c).map(move |s| (s, i, i + c.len_utf8()))).collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i + wanted.len() <= all.len() {
        // (one large letter can be two small ones: only whole letters count)
        let n = i + wanted.len();
        let whole = (i == 0 || all[i - 1].1 != all[i].1) && all.get(n).is_none_or(|next| next.1 != all[n - 1].1);
        if whole && all[i..].iter().zip(&wanted).all(|(a, b)| a.0 == *b) {
            out.push((all[i].1, all[i + wanted.len() - 1].2));
            i += wanted.len();
        } else {
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds() {
        assert_eq!(in_line("Aba aBA", "aba", false), [(0, 3), (4, 7)]);
        assert_eq!(in_line("Aba aBA", "aBA", true), [(4, 7)]);
        assert_eq!(in_line("aaaa", "aa", false), [(0, 2), (2, 4)]);
        assert_eq!(in_line("中文İ中文", "文i", false), []);
        assert_eq!(in_line("中文 中文", "文", false), [(3, 6), (10, 13)]);
    }
}
