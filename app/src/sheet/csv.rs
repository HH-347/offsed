//! CSV files: text with a value between commas (or semicolons, or tabs). They come
//! without saying how they are encoded; Excel in China writes GBK.

/// How a text was written into its file
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Encoding {
    Utf8,
    Utf16 { little: bool },
    Gbk,
    Western,
}

pub struct Decoded {
    pub text: String,
    pub encoding: Encoding,
    /// It started with a mark that says how it is encoded
    pub mark: bool,
}

pub fn decode(bytes: &[u8]) -> Decoded {
    let wide = |little: bool| {
        let units = bytes[2..].chunks(2).map(|b| {
            let b = [b[0], b.get(1).copied().unwrap_or(0)];
            if little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) }
        });
        char::decode_utf16(units).map(|c| c.unwrap_or('\u{fffd}')).collect()
    };
    if let Some(rest) = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]) {
        return Decoded { text: String::from_utf8_lossy(rest).into_owned(), encoding: Encoding::Utf8, mark: true };
    }
    if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        let little = bytes[0] == 0xff;
        return Decoded { text: wide(little), encoding: Encoding::Utf16 { little }, mark: true };
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        return Decoded { text: text.into(), encoding: Encoding::Utf8, mark: false };
    }
    // (nearly any text in a western language can be read as GBK, into rare characters)
    if let Some(text) = system::from_gb(bytes).filter(|t| looks_chinese(t)) {
        return Decoded { text, encoding: Encoding::Gbk, mark: false };
    }
    Decoded { text: bytes.iter().map(|b| western(*b)).collect(), encoding: Encoding::Western, mark: false }
}

/// What the bytes 0x80 to 0x9f are in Windows' western encoding
const HIGH: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}', '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}',
    'ž', 'Ÿ',
];
fn western(b: u8) -> char {
    if (0x80..0xa0).contains(&b) { HIGH[usize::from(b) - 0x80] } else { char::from(b) }
}

/// Real Chinese text is mostly made of the characters at the start of the GB2312
/// list, which are sorted by how they sound; the others are sorted by how they look.
fn looks_chinese(text: &str) -> bool {
    let list: Vec<u8> = (0xb0..=0xd7u8).flat_map(|a| (0xa1..=0xfeu8).flat_map(move |b| [a, b])).collect();
    let common: std::collections::HashSet<char> = system::from_gb(&list).unwrap_or_default().chars().collect();
    let han = |c: &char| ('\u{3400}'..='\u{9fff}').contains(c);
    let (mut known, mut all) = (0, 0);
    for c in text.chars().take(20_000).filter(han) {
        all += 1;
        known += usize::from(common.contains(&c));
    }
    all > 0 && known * 10 > all * 8
}

/// What separates the values: what the first lines have most of, outside quotes
pub fn separator(text: &str) -> char {
    let mut lines = vec![[0usize; 3]];
    let mut quoted = false;
    for c in text.chars().take(20_000) {
        match c {
            '"' => quoted = !quoted,
            '\n' if !quoted => {
                if lines.len() == 20 {
                    break;
                }
                lines.push([0; 3]);
            }
            _ if quoted => {}
            ',' | '\t' | ';' => {
                let i = [',', '\t', ';'].iter().position(|s| *s == c).unwrap_or(0);
                if let Some(last) = lines.last_mut() {
                    last[i] += 1;
                }
            }
            _ => {}
        }
    }
    let used: Vec<_> = lines.iter().filter(|l| l.iter().any(|n| *n > 0)).collect();
    let score = |i: usize| used.iter().map(|l| l[i]).min().unwrap_or(0) * 1000 + used.iter().map(|l| l[i]).sum::<usize>();
    let mut best = (',', 0);
    for (i, s) in [',', '\t', ';'].into_iter().enumerate() {
        if score(i) > best.1 {
            best = (s, score(i));
        }
    }
    best.0
}

/// The values, row by row
pub fn parse(text: &str, sep: char) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut rest = text;
    let end = |c: char| c == sep || c == '\n' || c == '\r';
    loop {
        let mut value = String::new();
        if let Some(mut inside) = rest.strip_prefix('"') {
            loop {
                match inside.split_once('"') {
                    None => {
                        value.push_str(inside);
                        inside = "";
                        break;
                    }
                    Some((before, after)) => {
                        value.push_str(before);
                        inside = after;
                        match after.strip_prefix('"') {
                            Some(after) => {
                                value.push('"');
                                inside = after;
                            }
                            None => break,
                        }
                    }
                }
            }
            rest = inside;
        }
        // (what comes between a quote and the separator does not belong there; it is kept)
        let to = rest.find(end).unwrap_or(rest.len());
        value.push_str(&rest[..to]);
        rest = &rest[to..];
        row.push(value);
        if let Some(after) = rest.strip_prefix(sep) {
            rest = after;
            if rest.is_empty() {
                row.push(String::new());
                rows.push(row);
                break;
            }
            continue;
        }
        rows.push(std::mem::take(&mut row));
        rest = rest.strip_prefix("\r\n").or_else(|| rest.strip_prefix(['\n', '\r'])).unwrap_or("");
        if rest.is_empty() {
            break; // the last line ends with a line break
        }
    }
    rows
}

pub fn write(rows: &[Vec<String>], sep: char, newline: &str) -> String {
    let mut out = String::new();
    for row in rows {
        write_row(&mut out, row, 0, sep, newline);
    }
    out
}

/// Adds a row; empty values follow if it has fewer than `width`.
pub fn write_row(out: &mut String, row: &[String], width: usize, sep: char, newline: &str) {
    for (i, v) in row.iter().enumerate() {
        if i > 0 {
            out.push(sep);
        }
        let special = v.contains(['"', '\r', '\n', sep]) || v.starts_with(char::is_whitespace) || v.ends_with(char::is_whitespace);
        if special {
            out.push('"');
            out.push_str(&v.replace('"', "\"\""));
            out.push('"');
        } else {
            out.push_str(v);
        }
    }
    out.extend((row.len().max(1)..width).map(|_| sep));
    out.push_str(newline);
}

/// The bytes of a text, encoded as it was. Characters that the old encoding does
/// not have make it UTF-8 with a mark, which Excel understands.
pub fn encode(text: &str, encoding: Encoding, mark: bool) -> Vec<u8> {
    let utf8 = |mark: bool| {
        let mut b = if mark { vec![0xef, 0xbb, 0xbf] } else { Vec::new() };
        b.extend_from_slice(text.as_bytes());
        b
    };
    match encoding {
        Encoding::Utf8 => utf8(mark),
        Encoding::Utf16 { little } => {
            let units = std::iter::once(0xfeff).chain(text.encode_utf16());
            units.flat_map(|u: u16| if little { u.to_le_bytes() } else { u.to_be_bytes() }).collect()
        }
        Encoding::Gbk => system::to_gbk(text).unwrap_or_else(|| utf8(true)),
        Encoding::Western => {
            let byte = |c: char| match c as u32 {
                n @ (0..=0x7f | 0xa0..=0xff) => Some(n as u8),
                _ => HIGH.iter().position(|h| *h == c).map(|i| i as u8 + 0x80),
            };
            text.chars().map(byte).collect::<Option<Vec<u8>>>().unwrap_or_else(|| utf8(true))
        }
    }
}

/// How a value is typed into a cell so that it stays what it is: numbers become
/// numbers, but not those that would lose digits, and nothing becomes a formula.
pub fn typed(value: &str) -> String {
    let sign = value.starts_with(['+', '-']);
    let after = if sign { &value[1..] } else { value };
    let second = after.chars().next();
    let zero = after.starts_with('0') && after[1..].starts_with(|c: char| c.is_ascii_digit());
    let formula = sign && !second.is_some_and(|c| c.is_ascii_digit() || c == '.');
    if value.starts_with(['=', '@', '\'']) || formula || zero { format!("'{value}") } else { value.into() }
}

/// The Chinese encodings come with the system.
#[cfg(windows)]
mod system {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn MultiByteToWideChar(page: u32, flags: u32, from: *const u8, len: i32, to: *mut u16, room: i32) -> i32;
        fn WideCharToMultiByte(page: u32, flags: u32, from: *const u16, len: i32, to: *mut u8, room: i32, other: *const u8, used: *mut i32) -> i32;
    }
    /// Nothing if it is not GB18030
    pub fn from_gb(bytes: &[u8]) -> Option<String> {
        const STRICT: u32 = 8;
        let mut wide = vec![0u16; bytes.len() + 1];
        let n = unsafe { MultiByteToWideChar(54936, STRICT, bytes.as_ptr(), bytes.len() as i32, wide.as_mut_ptr(), wide.len() as i32) };
        (n > 0).then(|| String::from_utf16_lossy(&wide[..n as usize]))
    }
    /// Nothing if it has characters that GBK does not have
    pub fn to_gbk(text: &str) -> Option<Vec<u8>> {
        const NOT_SIMILAR: u32 = 0x400;
        let wide: Vec<u16> = text.encode_utf16().collect();
        if wide.is_empty() {
            return Some(Vec::new());
        }
        let mut bytes = vec![0u8; wide.len() * 2 + 1];
        let mut used = 0;
        let n = unsafe { WideCharToMultiByte(936, NOT_SIMILAR, wide.as_ptr(), wide.len() as i32, bytes.as_mut_ptr(), bytes.len() as i32, std::ptr::null(), &mut used) };
        (n > 0 && used == 0).then(|| {
            bytes.truncate(n as usize);
            bytes
        })
    }
}

#[cfg(not(windows))]
mod system {
    use std::ffi::{c_char, c_int, c_void};
    unsafe extern "C" {
        fn iconv_open(to: *const c_char, from: *const c_char) -> *mut c_void;
        fn iconv(cd: *mut c_void, from: *mut *mut c_char, left: *mut usize, to: *mut *mut c_char, room: *mut usize) -> usize;
        fn iconv_close(cd: *mut c_void) -> c_int;
    }
    fn convert(to: &std::ffi::CStr, from: &std::ffi::CStr, bytes: &[u8]) -> Option<Vec<u8>> {
        let mut out = vec![0u8; bytes.len() * 4 + 16];
        unsafe {
            let cd = iconv_open(to.as_ptr(), from.as_ptr());
            if cd as isize == -1 {
                return None;
            }
            let (mut a, mut left) = (bytes.as_ptr() as *mut c_char, bytes.len());
            let (mut b, mut room) = (out.as_mut_ptr() as *mut c_char, out.len());
            let result = iconv(cd, &mut a, &mut left, &mut b, &mut room);
            iconv_close(cd);
            if result == usize::MAX || left > 0 {
                return None;
            }
            let used = out.len() - room;
            out.truncate(used);
        }
        Some(out)
    }
    pub fn from_gb(bytes: &[u8]) -> Option<String> {
        String::from_utf8(convert(c"UTF-8", c"GB18030", bytes)?).ok()
    }
    pub fn to_gbk(text: &str) -> Option<Vec<u8>> {
        convert(c"GBK", c"UTF-8", text.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(text: &str) -> Vec<Vec<String>> {
        parse(text, ',')
    }
    fn list(rows: &[&[&str]]) -> Vec<Vec<String>> {
        rows.iter().map(|r| r.iter().map(|v| v.to_string()).collect()).collect()
    }

    #[test]
    fn reads_values() {
        assert_eq!(rows("a,b\r\nc,\"d,\"\"e\"\"\nf\"\n"), list(&[&["a", "b"], &["c", "d,\"e\"\nf"]]));
        assert_eq!(rows("a,\n,b"), list(&[&["a", ""], &["", "b"]]));
        assert_eq!(rows("a,b,"), list(&[&["a", "b", ""]]));
        assert_eq!(rows("\n\nx\n"), list(&[&[""], &[""], &["x"]]));
        assert_eq!(rows("\"a\"b,c"), list(&[&["ab", "c"]]));
        assert_eq!(rows("\"never closed, it goes on"), list(&[&["never closed, it goes on"]]));
    }

    #[test]
    fn writes_what_it_read() {
        for text in ["a,b\r\n1,\"x, y\"\r\n", "a,\"say \"\"hi\"\"\"\r\n\"two\nlines\",\" space \"\r\n"] {
            assert_eq!(write(&rows(text), ',', "\r\n"), text);
        }
    }

    #[test]
    fn finds_the_separator() {
        assert_eq!(separator("a;b;c\n1,5;2,5;3\n"), ';');
        assert_eq!(separator("a\tb\n1\t2\n"), '\t');
        assert_eq!(separator("\"x;y;z\",b\n1,2\n"), ',');
        assert_eq!(separator("one\ntwo\n"), ',');
    }

    #[test]
    fn keeps_the_encoding() {
        let gbk = [0xd6, 0xd0, 0xce, 0xc4, b',', b'1', b'\n']; // 中文,1
        let d = decode(&gbk);
        assert_eq!((d.text.as_str(), d.encoding, d.mark), ("中文,1\n", Encoding::Gbk, false));
        assert_eq!(encode(&d.text, d.encoding, d.mark), gbk);
        // a character GBK does not have
        assert_eq!(encode("😀", Encoding::Gbk, false), "\u{feff}😀".as_bytes());
        let west = [b'c', b'a', b'f', 0xe9, b' ', 0x80, b'5'];
        let d = decode(&west);
        assert_eq!((d.text.as_str(), d.encoding), ("café €5", Encoding::Western));
        assert_eq!(encode(&d.text, d.encoding, d.mark), west);
        let wide = [0xff, 0xfe, 0x2d, 0x4e, 0x0a, 0x00];
        let d = decode(&wide);
        assert_eq!(d.text, "中\n");
        assert_eq!(encode(&d.text, d.encoding, d.mark), wide);
        assert_eq!(decode("\u{feff}a".as_bytes()).text, "a");
    }

    #[test]
    fn values_stay_what_they_are() {
        assert_eq!(["007", "=1+1", "-x", "-5", "0.5", "+86 123", "'a", "@me", "0"].map(typed), ["'007", "'=1+1", "'-x", "-5", "0.5", "+86 123", "''a", "'@me", "0"]);
    }
}
