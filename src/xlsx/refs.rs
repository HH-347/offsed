//! Cell references: finding them in formulas and ranges, and moving them when
//! rows, columns or sheets change.

pub const MAX_ROW: u32 = 1_048_576;
pub const MAX_COL: u32 = 16_384;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    Row,
    Col,
}

/// A change to the rows or columns of one sheet. Positions count from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edit {
    Insert {
        axis: Axis,
        at: u32,
        count: u32,
    },
    Delete {
        axis: Axis,
        at: u32,
        count: u32,
    },
    /// `count` rows starting at `at` move `delta` rows down, or up if negative
    Move {
        axis: Axis,
        at: u32,
        count: u32,
        delta: i64,
    },
}

fn max_of(axis: Axis) -> u32 {
    match axis {
        Axis::Row => MAX_ROW,
        Axis::Col => MAX_COL,
    }
}

impl Edit {
    pub fn axis(&self) -> Axis {
        match *self {
            Edit::Insert { axis, .. } | Edit::Delete { axis, .. } | Edit::Move { axis, .. } => axis,
        }
    }

    /// Where a row or column is after the change; `None` if it was deleted.
    pub fn map(&self, axis: Axis, n: u32) -> Option<u32> {
        if axis != self.axis() {
            return Some(n);
        }
        match *self {
            Edit::Insert { at, count, .. } => {
                let m = if n >= at { n + count } else { n };
                (m <= max_of(axis)).then_some(m)
            }
            Edit::Delete { at, count, .. } => {
                if n < at {
                    Some(n)
                } else if n < at + count {
                    None
                } else {
                    Some(n - count)
                }
            }
            Edit::Move {
                at, count, delta, ..
            } => {
                let (n, at, count) = (n as i64, at as i64, count as i64);
                let m = if n >= at && n < at + count {
                    n + delta
                } else if delta > 0 && n >= at + count && n < at + count + delta {
                    n - count
                } else if delta < 0 && n >= at + delta && n < at {
                    n + count
                } else {
                    n
                };
                (m >= 1 && m <= max_of(axis) as i64).then_some(m as u32)
            }
        }
    }

    /// Where a row or column was before the change; `None` if it is new.
    pub fn unmap(&self, axis: Axis, n: u32) -> Option<u32> {
        if axis != self.axis() {
            return Some(n);
        }
        match *self {
            Edit::Insert { at, count, .. } => {
                if n < at {
                    Some(n)
                } else if n < at + count {
                    None
                } else {
                    Some(n - count)
                }
            }
            Edit::Delete { at, count, .. } => Some(if n >= at { n + count } else { n }),
            Edit::Move {
                axis,
                at,
                count,
                delta,
            } => Edit::Move {
                axis,
                at: (at as i64 + delta) as u32,
                count,
                delta: -delta,
            }
            .map(axis, n),
        }
    }

    /// The pieces a run of rows or columns ends up in. (Moving rows out of the
    /// middle of a run, or into it, can split it.)
    pub fn map_runs(&self, axis: Axis, a: u32, b: u32) -> Vec<(u32, u32)> {
        // whole rows and columns stay whole
        if axis != self.axis() || (a == 1 && b >= max_of(axis)) {
            return vec![(a, b)];
        }
        match *self {
            Edit::Insert { at, count, .. } => {
                let a2 = if a >= at { a + count } else { a };
                let b2 = if b >= at { b + count } else { b };
                if a2 > max_of(axis) {
                    return vec![];
                }
                vec![(a2, b2.min(max_of(axis)))]
            }
            Edit::Delete { at, count, .. } => {
                let last = at + count - 1;
                let a2 = if a < at {
                    a
                } else if a <= last {
                    at
                } else {
                    a - count
                };
                let b2 = if b < at {
                    b
                } else if b <= last {
                    at - 1
                } else {
                    b - count
                };
                if b2 < a2 { vec![] } else { vec![(a2, b2)] }
            }
            Edit::Move {
                at, count, delta, ..
            } => {
                // cut the run where the pieces of the move begin and end
                let (s, e) = (at as i64, (at + count) as i64);
                let (lo, hi) = if delta > 0 {
                    (s, e + delta)
                } else {
                    (s + delta, e)
                };
                let mut cuts = vec![a as i64, b as i64 + 1];
                for c in [lo, s, e, hi] {
                    if c > a as i64 && c <= b as i64 {
                        cuts.push(c);
                    }
                }
                cuts.sort_unstable();
                cuts.dedup();
                let mut runs: Vec<(u32, u32)> = cuts
                    .windows(2)
                    .filter_map(|w| {
                        let x = self.map(axis, w[0] as u32)?;
                        Some((x, x + (w[1] - w[0]) as u32 - 1))
                    })
                    .collect();
                runs.sort_unstable();
                let mut out: Vec<(u32, u32)> = Vec::new();
                for r in runs {
                    match out.last_mut() {
                        Some(l) if l.1 + 1 == r.0 => l.1 = r.1,
                        _ => out.push(r),
                    }
                }
                out
            }
        }
    }

    /// A run as a formula means it: `SUM(A1:A9)` stays one range whatever moves in
    /// or out of it. `None` if nothing is left.
    pub fn map_run(&self, axis: Axis, a: u32, b: u32) -> Option<(u32, u32)> {
        if axis != self.axis() || (a == 1 && b >= max_of(axis)) {
            return Some((a, b));
        }
        match *self {
            Edit::Move {
                axis,
                at,
                count,
                delta,
            } => {
                let to = (at as i64 + delta) as u32;
                if a >= at && b < at + count {
                    return Some(((a as i64 + delta) as u32, (b as i64 + delta) as u32));
                }
                // taken out here, put back there
                let (a, b) = Edit::Delete { axis, at, count }.map_run(axis, a, b)?;
                Edit::Insert {
                    axis,
                    at: to,
                    count,
                }
                .map_run(axis, a, b)
            }
            _ => self.map_runs(axis, a, b).first().copied(),
        }
    }
}

// ---------------------------------------------------------------- A1 notation

pub fn col_name(mut c: u32) -> String {
    let mut s = Vec::new();
    while c > 0 {
        s.push(b'A' + ((c - 1) % 26) as u8);
        c = (c - 1) / 26;
    }
    s.reverse();
    String::from_utf8(s).unwrap()
}

fn col_number(s: &[u8]) -> Option<u32> {
    if s.is_empty() || s.len() > 3 {
        return None;
    }
    let mut n = 0u32;
    for b in s {
        if !b.is_ascii_alphabetic() {
            return None;
        }
        n = n * 26 + (b.to_ascii_uppercase() - b'A') as u32 + 1;
    }
    (n <= MAX_COL).then_some(n)
}

/// "B12" as (row, column).
pub fn parse_cell(s: &str) -> Option<(u32, u32)> {
    let b = s.as_bytes();
    let n = b.iter().take_while(|c| c.is_ascii_alphabetic()).count();
    let col = col_number(&b[..n])?;
    let d = &b[n..];
    if d.is_empty() || d.len() > 7 || !d.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let row = d.iter().fold(0u32, |r, c| r * 10 + (c - b'0') as u32);
    (1..=MAX_ROW).contains(&row).then_some((row, col))
}

pub fn cell_name(row: u32, col: u32) -> String {
    format!("{}{row}", col_name(col))
}

/// One edge of an area with its `$` signs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pos {
    pub n: u32,
    pub abs: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Cell,
    Range,
    Cols,
    Rows,
}

/// An area as written in a formula: `A1`, `$A$1:B7`, `A:C` or `3:$9`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub shape: Shape,
    pub r1: Pos,
    pub c1: Pos,
    pub r2: Pos,
    pub c2: Pos,
}

struct End {
    col: Option<Pos>,
    row: Option<Pos>,
}

/// One end of an area: `$A$1`, `A` or `$3`.
fn parse_end(s: &str) -> Option<End> {
    let b = s.as_bytes();
    let mut i = 0;
    let mut dollar = false;
    if b.first() == Some(&b'$') {
        dollar = true;
        i = 1;
    }
    let letters = b[i..]
        .iter()
        .take_while(|c| c.is_ascii_alphabetic())
        .count();
    let col = if letters > 0 {
        let n = col_number(&b[i..i + letters])?;
        i += letters;
        let p = Pos { n, abs: dollar };
        dollar = false;
        if b.get(i) == Some(&b'$') {
            dollar = true;
            i += 1;
        }
        Some(p)
    } else {
        None
    };
    let digits = &b[i..];
    let row = if digits.is_empty() {
        if dollar {
            return None;
        }
        None
    } else {
        if digits.len() > 7 || !digits.iter().all(u8::is_ascii_digit) {
            return None;
        }
        let n = digits.iter().fold(0u32, |r, c| r * 10 + (c - b'0') as u32);
        if !(1..=MAX_ROW).contains(&n) {
            return None;
        }
        Some(Pos { n, abs: dollar })
    };
    if col.is_none() && row.is_none() {
        return None;
    }
    Some(End { col, row })
}

impl Area {
    pub fn parse(s: &str) -> Option<Area> {
        let (a, b) = match s.split_once(':') {
            Some((a, b)) => (parse_end(a)?, Some(parse_end(b)?)),
            None => (parse_end(s)?, None),
        };
        let free = |n| Pos { n, abs: false };
        match (a, b) {
            (
                End {
                    col: Some(c),
                    row: Some(r),
                },
                None,
            ) => Some(Area {
                shape: Shape::Cell,
                r1: r,
                c1: c,
                r2: r,
                c2: c,
            }),
            (
                End {
                    col: Some(c1),
                    row: Some(r1),
                },
                Some(End {
                    col: Some(c2),
                    row: Some(r2),
                }),
            ) => {
                // corners in any order name the same area
                let (r1, r2) = if r1.n <= r2.n { (r1, r2) } else { (r2, r1) };
                let (c1, c2) = if c1.n <= c2.n { (c1, c2) } else { (c2, c1) };
                Some(Area {
                    shape: Shape::Range,
                    r1,
                    c1,
                    r2,
                    c2,
                })
            }
            (
                End {
                    col: Some(c1),
                    row: None,
                },
                Some(End {
                    col: Some(c2),
                    row: None,
                }),
            ) => {
                let (c1, c2) = if c1.n <= c2.n { (c1, c2) } else { (c2, c1) };
                Some(Area {
                    shape: Shape::Cols,
                    r1: free(1),
                    c1,
                    r2: free(MAX_ROW),
                    c2,
                })
            }
            (
                End {
                    col: None,
                    row: Some(r1),
                },
                Some(End {
                    col: None,
                    row: Some(r2),
                }),
            ) => {
                let (r1, r2) = if r1.n <= r2.n { (r1, r2) } else { (r2, r1) };
                Some(Area {
                    shape: Shape::Rows,
                    r1,
                    c1: free(1),
                    r2,
                    c2: free(MAX_COL),
                })
            }
            _ => None,
        }
    }

    pub fn text(&self) -> String {
        let d = |p: Pos| if p.abs { "$" } else { "" };
        let cell = |r: Pos, c: Pos| format!("{}{}{}{}", d(c), col_name(c.n), d(r), r.n);
        match self.shape {
            Shape::Cell => cell(self.r1, self.c1),
            Shape::Range => format!("{}:{}", cell(self.r1, self.c1), cell(self.r2, self.c2)),
            Shape::Cols => format!(
                "{}{}:{}{}",
                d(self.c1),
                col_name(self.c1.n),
                d(self.c2),
                col_name(self.c2.n)
            ),
            Shape::Rows => format!("{}{}:{}{}", d(self.r1), self.r1.n, d(self.r2), self.r2.n),
        }
    }

    /// The area after a change; `None` if nothing of it is left.
    pub fn edit(&self, e: &Edit) -> Option<Area> {
        let mut a = *self;
        match e.axis() {
            Axis::Row => {
                if self.shape == Shape::Cols {
                    return Some(a);
                }
                (a.r1.n, a.r2.n) = e.map_run(Axis::Row, a.r1.n, a.r2.n)?;
            }
            Axis::Col => {
                if self.shape == Shape::Rows {
                    return Some(a);
                }
                (a.c1.n, a.c2.n) = e.map_run(Axis::Col, a.c1.n, a.c2.n)?;
            }
        }
        Some(a)
    }

    /// The area seen from a cell `dr` rows down and `dc` columns right: what is
    /// not fixed with `$` moves along (and wraps around the edges, as in Excel).
    pub fn translate(&self, dr: i64, dc: i64) -> Area {
        let go = |p: Pos, d: i64, max: u32| {
            if p.abs {
                p
            } else {
                let n = (p.n as i64 - 1 + d).rem_euclid(max as i64) as u32 + 1;
                Pos { n, abs: false }
            }
        };
        let mut a = *self;
        if self.shape != Shape::Cols {
            a.r1 = go(a.r1, dr, MAX_ROW);
            a.r2 = go(a.r2, dr, MAX_ROW);
        }
        if self.shape != Shape::Rows {
            a.c1 = go(a.c1, dc, MAX_COL);
            a.c2 = go(a.c2, dc, MAX_COL);
        }
        a
    }
}

// ---------------------------------------------------------------- formulas

/// The sheet a reference names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SheetName {
    pub name: String,
    /// the last sheet of `First:Last!A1`
    pub to: Option<String>,
}

/// What `rewrite` hands over: the sheet (if the reference names one) and the
/// area, or no area for `Sheet1!name` and `Sheet1!#REF!`.
pub struct Found<'a> {
    pub sheet: Option<&'a SheetName>,
    pub area: Option<Area>,
}

/// What to put in its place.
pub enum Put {
    Keep,
    Ref(Option<SheetName>, Option<Area>),
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '.' | '\\' | '?' | '$')
}

/// A sheet name as it is written in front of `!`.
pub fn quote_sheet(name: &str, to: Option<&str>) -> String {
    let plain = |n: &str| {
        let mut ch = n.chars();
        ch.next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && ch.all(|c| c.is_ascii_alphanumeric() || c == '_')
            && parse_end(n).is_none()
            && !matches!(n.to_ascii_uppercase().as_str(), "R" | "C" | "RC")
            && !looks_r1c1(n)
    };
    match to {
        None if plain(name) => name.to_string(),
        Some(t) if plain(name) && plain(t) => format!("{name}:{t}"),
        None => format!("'{}'", name.replace('\'', "''")),
        Some(t) => format!("'{}:{}'", name.replace('\'', "''"), t.replace('\'', "''")),
    }
}

fn looks_r1c1(n: &str) -> bool {
    let b = n.as_bytes();
    let mut i = 0;
    let mut any = false;
    for k in *b"RC" {
        if b.get(i).is_some_and(|c| c.to_ascii_uppercase() == k) {
            i += 1;
            any = true;
            while b.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
            }
        }
    }
    any && i == b.len()
}

/// Goes through every reference in a formula. Text in quotes, function names,
/// other names, references into other files and `Table[column]` are left alone.
pub fn rewrite(formula: &str, f: &mut dyn FnMut(&Found) -> Put) -> String {
    let s = formula;
    let b = s.as_bytes();
    let mut out = String::with_capacity(s.len() + 8);
    let mut i = 0;
    let mut put =
        |out: &mut String, raw: &str, sheet: Option<&SheetName>, area: Option<Area>| match f(
            &Found { sheet, area },
        ) {
            Put::Keep => out.push_str(raw),
            Put::Ref(sh, ar) => {
                if let Some(sh) = sh {
                    out.push_str(&quote_sheet(&sh.name, sh.to.as_deref()));
                    out.push('!');
                }
                match ar {
                    Some(a) => out.push_str(&a.text()),
                    None => out.push_str("#REF!"),
                }
            }
        };
    while i < b.len() {
        let c = b[i];
        // text
        if c == b'"' {
            let e = end_quoted(b, i, b'"');
            out.push_str(&s[i..e]);
            i = e;
            continue;
        }
        // '#REF!' and the like
        if c == b'#' {
            let e = i
                + 1
                + b[i + 1..]
                    .iter()
                    .take_while(|c| c.is_ascii_alphanumeric() || **c == b'/' || **c == b'_')
                    .count();
            let e = if e > i + 1 && matches!(b.get(e), Some(b'!' | b'?')) {
                e + 1
            } else {
                e
            };
            out.push_str(&s[i..e]);
            i = e;
            continue;
        }
        // [1]Sheet1!A1 (another file) or [column]
        if c == b'[' {
            let e = end_bracket(b, i);
            let word = s[e..]
                .chars()
                .take_while(|c| is_word(*c))
                .map(char::len_utf8)
                .sum::<usize>();
            if b.get(e + word) == Some(&b'!') {
                let after = e + word + 1;
                let e2 = after + area_len(&s[after..]).unwrap_or(0);
                out.push_str(&s[i..e2]);
                i = e2;
            } else {
                out.push_str(&s[i..e]);
                i = e;
            }
            continue;
        }
        // 'My sheet'!A1
        if c == b'\'' {
            let e = end_quoted(b, i, b'\'');
            if b.get(e) == Some(&b'!') {
                let name = s[i + 1..e - 1].replace("''", "'");
                let n = area_len(&s[e + 1..]);
                let end = e + 1 + n.unwrap_or(0);
                if name.contains('[') {
                    out.push_str(&s[i..end]); // another file
                } else {
                    let sheet = match name.split_once(':') {
                        Some((a, z)) => SheetName {
                            name: a.to_string(),
                            to: Some(z.to_string()),
                        },
                        None => SheetName { name, to: None },
                    };
                    named(&mut out, s, i, e + 1, end, &sheet, &mut put);
                }
                i = end;
            } else {
                out.push_str(&s[i..e]);
                i = e;
            }
            continue;
        }
        let ch = s[i..].chars().next().unwrap();
        if is_word(ch) {
            let e = i + s[i..]
                .chars()
                .take_while(|c| is_word(*c))
                .map(char::len_utf8)
                .sum::<usize>();
            let word = &s[i..e];
            match b.get(e) {
                // Sheet1!A1
                Some(b'!') => {
                    let end = e + 1 + area_len(&s[e + 1..]).unwrap_or(0);
                    let sheet = SheetName {
                        name: word.to_string(),
                        to: None,
                    };
                    named(&mut out, s, i, e + 1, end, &sheet, &mut put);
                    i = end;
                    continue;
                }
                // Sheet1:Sheet3!A1
                Some(b':') => {
                    let n = s[e + 1..]
                        .chars()
                        .take_while(|c| is_word(*c))
                        .map(char::len_utf8)
                        .sum::<usize>();
                    let e2 = e + 1 + n;
                    if n > 0 && b.get(e2) == Some(&b'!') && Area::parse(&s[i..e2]).is_none() {
                        let end = e2 + 1 + area_len(&s[e2 + 1..]).unwrap_or(0);
                        let sheet = SheetName {
                            name: word.to_string(),
                            to: Some(s[e + 1..e2].to_string()),
                        };
                        named(&mut out, s, i, e2 + 1, end, &sheet, &mut put);
                        i = end;
                        continue;
                    }
                }
                // SUM(, Table1[
                Some(b'(') => {
                    out.push_str(word);
                    i = e;
                    continue;
                }
                Some(b'[') => {
                    let e2 = end_bracket(b, e);
                    out.push_str(&s[i..e2]);
                    i = e2;
                    continue;
                }
                _ => {}
            }
            match area_len(&s[i..]) {
                Some(n) => {
                    let raw = &s[i..i + n];
                    put(&mut out, raw, None, Area::parse(raw));
                    i += n;
                }
                None => {
                    out.push_str(word);
                    i = e;
                    // 1.5E+10: the sign belongs to the number
                    if word.as_bytes()[0].is_ascii_digit()
                        && word.ends_with(['E', 'e'])
                        && matches!(b.get(i), Some(b'+' | b'-'))
                    {
                        out.push(b[i] as char);
                        i += 1;
                    }
                }
            }
            continue;
        }
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

type PutFn<'a> = dyn FnMut(&mut String, &str, Option<&SheetName>, Option<Area>) + 'a;

/// A reference with a sheet name: `s[start..body]` is the name with its `!`.
fn named(
    out: &mut String,
    s: &str,
    start: usize,
    body: usize,
    end: usize,
    sheet: &SheetName,
    put: &mut PutFn,
) {
    let area = Area::parse(&s[body..end]);
    if area.is_some() {
        put(out, &s[start..end], Some(sheet), area);
        return;
    }
    // Sheet1!name: only the sheet's name can change
    let mut piece = String::new();
    put(&mut piece, "", Some(sheet), None);
    match piece.strip_suffix("#REF!") {
        Some(p) => out.push_str(p),
        None => out.push_str(&s[start..body]),
    }
    out.push_str(&s[body..end]);
}

/// The length of the area at the start of `s`, if there is one.
fn area_len(s: &str) -> Option<usize> {
    let word = |t: &str| {
        t.bytes()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == b'$')
            .count()
    };
    let ends = |t: &str, n: usize| {
        // A1B, A1.x and A1( are not cells
        !t[n..]
            .chars()
            .next()
            .is_some_and(|c| (is_word(c) && c != '$') || c == '(' || c == '!' || c == '[')
    };
    let n = word(s);
    if n == 0 {
        return None;
    }
    if s.as_bytes().get(n) == Some(&b':') {
        let m = word(&s[n + 1..]);
        let e = n + 1 + m;
        if m > 0 && ends(s, e) && Area::parse(&s[..e]).is_some() {
            return Some(e);
        }
    }
    let one = Area::parse(&s[..n])?;
    (one.shape == Shape::Cell && ends(s, n)).then_some(n)
}

fn end_quoted(b: &[u8], start: usize, q: u8) -> usize {
    let mut i = start + 1;
    while i < b.len() {
        if b[i] == q {
            if b.get(i + 1) == Some(&q) {
                i += 2;
                continue;
            }
            return i + 1;
        }
        i += 1;
    }
    b.len()
}

fn end_bracket(b: &[u8], start: usize) -> usize {
    let mut depth = 0;
    let mut i = start;
    while i < b.len() {
        match b[i] {
            b'\'' => i += 1, // the next character is escaped
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    b.len()
}

/// A formula with every reference written the same way, to compare two of them.
pub fn normal(formula: &str) -> String {
    rewrite(formula, &mut |f| match f.area {
        Some(a) => Put::Ref(f.sheet.cloned(), Some(a)),
        None => Put::Keep,
    })
}

/// A formula without references to sheets that are not there; Excel refuses a
/// file with those. `None` if there are none in it.
pub fn drop_unknown_sheets(formula: &str, known: &dyn Fn(&str) -> bool) -> Option<String> {
    let mut changed = false;
    let out = rewrite(formula, &mut |f| match f.sheet {
        Some(s) if !known(&s.name) || s.to.as_ref().is_some_and(|t| !known(t)) => {
            changed = true;
            Put::Ref(None, None)
        }
        _ => Put::Keep,
    });
    changed.then_some(out)
}

/// A shared formula, written for the cell `dr` rows down and `dc` columns right.
pub fn translate(formula: &str, dr: i64, dc: i64) -> String {
    if dr == 0 && dc == 0 {
        return formula.to_string();
    }
    rewrite(formula, &mut |f| match f.area {
        Some(a) => Put::Ref(f.sheet.cloned(), Some(a.translate(dr, dc))),
        None => Put::Keep,
    })
}

// ---------------------------------------------------------------- moving references

/// One change to the workbook, with the sheet it happened to by its name at that time.
#[derive(Clone, Debug)]
pub struct Shift {
    pub sheet: String,
    pub what: What,
}

#[derive(Clone, Debug)]
pub enum What {
    Edit(Edit),
    Rename(String),
    Delete,
}

fn same(a: &str, b: &str) -> bool {
    a == b || a.to_lowercase() == b.to_lowercase()
}

/// A formula after the changes. `own` says which of them happened to the sheet
/// the formula is on (references without a sheet name mean that sheet).
/// `None` if the formula stays as it is.
pub fn adjust(formula: &str, shifts: &[Shift], own: &dyn Fn(usize) -> bool) -> Option<String> {
    if shifts.is_empty() {
        return None;
    }
    let mut changed = false;
    let out = rewrite(formula, &mut |f| {
        let mut sheet = f.sheet.cloned();
        let mut area = f.area;
        let mut touched = false;
        for (n, s) in shifts.iter().enumerate() {
            match (&mut sheet, &s.what) {
                (Some(sh), What::Rename(to)) => {
                    if same(&sh.name, &s.sheet) {
                        sh.name = to.clone();
                        touched = true;
                    }
                    if let Some(t) = sh.to.as_mut().filter(|t| same(t, &s.sheet)) {
                        *t = to.clone();
                        touched = true;
                    }
                }
                (Some(sh), What::Delete) => {
                    if sh.to.is_none() && same(&sh.name, &s.sheet) {
                        return Put::Ref(None, None);
                    }
                }
                (sh, What::Edit(e)) => {
                    let here = match sh {
                        Some(sh) => sh.to.is_none() && same(&sh.name, &s.sheet),
                        None => own(n),
                    };
                    let Some(a) = area.filter(|_| here) else {
                        continue;
                    };
                    match a.edit(e) {
                        Some(b) => {
                            touched |= a != b;
                            area = Some(b);
                        }
                        None => {
                            changed = true;
                            return Put::Ref(None, None);
                        }
                    }
                }
                (None, _) => {}
            }
        }
        if !touched {
            return Put::Keep;
        }
        changed = true;
        Put::Ref(sheet, area)
    });
    (changed || out != formula).then_some(out)
}

/// A list of ranges such as `B2:B10 D2` after the changes; empty if nothing is left.
pub fn adjust_ranges(list: &str, edits: &[Edit]) -> String {
    let mut out: Vec<String> = Vec::new();
    for part in list.split_ascii_whitespace() {
        let Some(area) = Area::parse(part) else {
            out.push(part.to_string());
            continue;
        };
        let mut areas = vec![area];
        for e in edits {
            areas = areas
                .into_iter()
                .flat_map(|a| {
                    let (axis, x, y) = match e.axis() {
                        Axis::Row => (Axis::Row, a.r1.n, a.r2.n),
                        Axis::Col => (Axis::Col, a.c1.n, a.c2.n),
                    };
                    e.map_runs(axis, x, y).into_iter().map(move |(p, q)| {
                        let mut a = a;
                        match axis {
                            Axis::Row => (a.r1.n, a.r2.n) = (p, q),
                            Axis::Col => (a.c1.n, a.c2.n) = (p, q),
                        }
                        a
                    })
                })
                .collect();
        }
        for mut a in areas {
            let one = a.r1.n == a.r2.n && a.c1.n == a.c2.n;
            match a.shape {
                Shape::Cell if !one => a.shape = Shape::Range,
                Shape::Range if one => a.shape = Shape::Cell,
                _ => {}
            }
            out.push(a.text());
        }
    }
    out.join(" ")
}

/// The rows of an area that were put in another order, as sorting does it.
#[derive(Clone, Debug, PartialEq)]
pub struct Order {
    /// how many of the edits came before it
    pub after: usize,
    pub row: u32,
    pub cols: (u32, u32),
    /// where the rows of the area went, from 0
    pub to: Vec<u32>,
}

impl Order {
    fn map(&self, (r, c): (u32, u32)) -> (u32, u32) {
        let place = r
            .checked_sub(self.row)
            .filter(|_| (self.cols.0..=self.cols.1).contains(&c))
            .and_then(|i| self.to.get(i as usize));
        (place.map_or(r, |to| self.row + to), c)
    }
}

/// Where a cell is after the changes.
pub fn map_cell(row: u32, col: u32, edits: &[Edit], orders: &[Order]) -> Option<(u32, u32)> {
    let mut p = (row, col);
    for n in 0..=edits.len() {
        for o in orders.iter().filter(|o| o.after == n) {
            p = o.map(p);
        }
        if let Some(e) = edits.get(n) {
            p = (e.map(Axis::Row, p.0)?, e.map(Axis::Col, p.1)?);
        }
    }
    Some(p)
}

/// Where a row or column was before the changes.
pub fn unmap(axis: Axis, n: u32, edits: &[Edit]) -> Option<u32> {
    edits.iter().rev().try_fold(n, |n, e| e.unmap(axis, n))
}

pub fn map(axis: Axis, n: u32, edits: &[Edit]) -> Option<u32> {
    edits.iter().try_fold(n, |n, e| e.map(axis, n))
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: Axis = Axis::Row;

    fn ins(at: u32, count: u32) -> Edit {
        Edit::Insert { axis: R, at, count }
    }
    fn del(at: u32, count: u32) -> Edit {
        Edit::Delete { axis: R, at, count }
    }
    fn mv(at: u32, count: u32, delta: i64) -> Edit {
        Edit::Move {
            axis: R,
            at,
            count,
            delta,
        }
    }

    #[test]
    fn rows_and_back() {
        for e in [ins(3, 2), del(3, 2), mv(3, 2, 4), mv(8, 3, -5)] {
            for n in 1..30 {
                if let Some(m) = e.map(R, n) {
                    assert_eq!(e.unmap(R, m), Some(n), "{e:?} {n}");
                }
            }
        }
        assert_eq!(mv(3, 2, 4).map(R, 3), Some(7));
        assert_eq!(mv(3, 2, 4).map(R, 5), Some(3));
        assert_eq!(mv(3, 2, 4).map(R, 8), Some(6));
        assert_eq!(mv(3, 2, 4).map(R, 9), Some(9));
        assert_eq!(mv(8, 1, -5).map(R, 8), Some(3));
        assert_eq!(mv(8, 1, -5).map(R, 3), Some(4));
    }

    #[test]
    fn runs() {
        assert_eq!(ins(3, 2).map_run(R, 1, 5), Some((1, 7)));
        assert_eq!(ins(1, 2).map_run(R, 1, 5), Some((3, 7)));
        assert_eq!(ins(6, 2).map_run(R, 1, 5), Some((1, 5)));
        assert_eq!(del(1, 2).map_run(R, 1, 5), Some((1, 3)));
        assert_eq!(del(4, 9).map_run(R, 1, 5), Some((1, 3)));
        assert_eq!(del(1, 9).map_run(R, 1, 5), None);
        assert_eq!(ins(1, 5).map_run(R, 1, MAX_ROW), Some((1, MAX_ROW)));
        // moving inside a run keeps it; moving out of it leaves two pieces
        assert_eq!(mv(3, 1, 2).map_runs(R, 1, 10), vec![(1, 10)]);
        assert_eq!(mv(3, 1, 20).map_runs(R, 1, 10), vec![(1, 9), (23, 23)]);
        // but a formula means one range
        assert_eq!(mv(3, 1, 20).map_run(R, 1, 10), Some((1, 9)));
        assert_eq!(mv(1, 1, 5).map_run(R, 1, 10), Some((1, 10)));
        assert_eq!(mv(20, 2, -15).map_run(R, 1, 10), Some((1, 12)));
        assert_eq!(mv(5, 2, 3).map_run(R, 5, 6), Some((8, 9)));
    }

    #[test]
    fn finds_references() {
        let mut seen = Vec::new();
        let f = "SUM(A1:B2,Sheet2!$C$3)+LOG10(5)+\"A1\"+'My ''x'' sheet'!D:E+[1]Ext!A9+Table1[A1]+A1B+TRUE+1.5E+3+3:4+Q1+中文!B2+#REF!+Sheet1!name+ABC1234567+XFE1+A1.b";
        let out = rewrite(f, &mut |r| {
            seen.push(format!(
                "{}{}",
                r.sheet.map(|s| format!("{}!", s.name)).unwrap_or_default(),
                r.area.map(|a| a.text()).unwrap_or("-".into())
            ));
            Put::Keep
        });
        assert_eq!(out, f);
        assert_eq!(
            seen,
            [
                "A1:B2",
                "Sheet2!$C$3",
                "My 'x' sheet!D:E",
                "3:4",
                "Q1",
                "中文!B2",
                "Sheet1!-"
            ]
        );
    }

    #[test]
    fn translates_shared_formulas() {
        assert_eq!(translate("A1+$B$1+C$1+$D1", 2, 1), "B3+$B$1+D$1+$D3");
        assert_eq!(
            translate("SUM(Sheet2!A1:A5)*LOG10(A1)", 1, 0),
            "SUM(Sheet2!A2:A6)*LOG10(A2)"
        );
        assert_eq!(translate("A:A+1:1+\"A1\"", 1, 1), "B:B+2:2+\"A1\"");
    }

    #[test]
    fn moves_references() {
        let sh = |name: &str, what| Shift {
            sheet: name.into(),
            what,
        };
        let one = [sh("Sheet1", What::Edit(ins(2, 1)))];
        let yes = |_: usize| true;
        let no = |_: usize| false;
        assert_eq!(adjust("A1+A2", &one, &yes).unwrap(), "A1+A3");
        assert_eq!(adjust("A1+A2", &one, &no), None);
        assert_eq!(
            adjust("Sheet1!$A$1:$A$9+Sheet2!A2+A2", &one, &no).unwrap(),
            "Sheet1!$A$1:$A$10+Sheet2!A2+A2"
        );
        assert_eq!(adjust("[1]Sheet1!A2", &one, &no), None);
        let gone = [sh("Sheet1", What::Edit(del(2, 1)))];
        assert_eq!(
            adjust("A2+A3+Sheet1!A2", &gone, &yes).unwrap(),
            "#REF!+A2+#REF!"
        );
        let ren = [
            sh("Sheet1", What::Rename("My data".into())),
            sh("My data", What::Edit(ins(1, 1))),
        ];
        assert_eq!(
            adjust("sheet1!A1+Sheet1!total+Sheet1:Sheet3!B1", &ren, &no).unwrap(),
            "'My data'!A2+'My data'!total+'My data:Sheet3'!B1"
        );
        assert_eq!(
            adjust("Sheet1!A1", &[sh("Sheet1", What::Delete)], &no).unwrap(),
            "#REF!"
        );
    }

    #[test]
    fn drops_references_to_missing_sheets() {
        let known = |n: &str| n.eq_ignore_ascii_case("data");
        assert_eq!(
            drop_unknown_sheets("SUM('Old one'!B2:B9)+Data!A1", &known).unwrap(),
            "SUM(#REF!)+Data!A1"
        );
        assert_eq!(drop_unknown_sheets("Data!A1+B2", &known), None);
    }

    #[test]
    fn sorted_rows_take_their_cells_along() {
        // rows 2 to 4 of columns 1 to 3: the first became the last
        let o = Order {
            after: 1,
            row: 2,
            cols: (1, 3),
            to: vec![2, 0, 1],
        };
        let go = |r, c| map_cell(r, c, &[ins(1, 1)], std::slice::from_ref(&o));
        assert_eq!(go(1, 1), Some((4, 1)));
        assert_eq!(go(2, 3), Some((2, 3)));
        assert_eq!(go(3, 4), Some((4, 4))); // beside the area
        assert_eq!(go(9, 1), Some((10, 1)));
        // sorted before the row was inserted
        let first = Order { after: 0, ..o };
        assert_eq!(map_cell(2, 1, &[ins(1, 1)], &[first]), Some((5, 1)));
    }

    #[test]
    fn moves_range_lists() {
        assert_eq!(adjust_ranges("B2:B10 D2", &[ins(5, 3)]), "B2:B13 D2");
        assert_eq!(adjust_ranges("B2:B10 D2", &[del(2, 1)]), "B2:B9");
        assert_eq!(adjust_ranges("D2", &[del(2, 1)]), "");
        assert_eq!(adjust_ranges("A1:A1048576", &[ins(5, 3)]), "A1:A1048576");
        assert_eq!(adjust_ranges("A1:A10", &[mv(3, 1, 20)]), "A1:A9 A23");
    }

    #[test]
    fn quotes_sheet_names() {
        for (n, q) in [
            ("Sheet1", "Sheet1"),
            ("A1", "'A1'"),
            ("R1C1", "'R1C1'"),
            ("My x", "'My x'"),
            ("it's", "'it''s'"),
            ("2024", "'2024'"),
            ("数据", "'数据'"),
        ] {
            assert_eq!(quote_sheet(n, None), q);
        }
    }
}
