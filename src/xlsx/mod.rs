//! Excel workbooks: saving one without losing what offsed does not know about.
//!
//! The spreadsheet engine (IronCalc) reads a workbook and can write one, but it
//! writes only what it knows: charts, pictures, drop-down lists, print settings
//! and much more would be gone. So the file as it was opened is kept, and saving
//! puts into it what changed. What changed is the difference between two files
//! the engine writes: one from the file as it was opened, one from the workbook
//! as it is now. Everything else is copied from the original byte for byte.

mod around;
mod book;
mod filters;
pub mod refs;
mod scan;
mod sheet;
mod styles;

pub use book::{Info, PageSetup, for_engine, info, merge};
pub use filters::Filter;

pub const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";

/// The prefix a part gives its elements: none in files from Excel, `x:` in
/// files made with some libraries.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Px(String);

impl Px {
    pub const EMPTY: Px = Px(String::new());

    pub fn of(root: &str) -> Px {
        Px(split_prefix(root).0.to_string())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn name(&self, n: &str) -> String {
        format!("{}{n}", self.0)
    }

    pub fn strip<'a>(&self, n: &'a str) -> &'a str {
        n.strip_prefix(&self.0).unwrap_or(n)
    }
}

/// `x:sheet` as `x:` and `sheet`.
pub fn split_prefix(name: &str) -> (&str, &str) {
    match name.find(':') {
        Some(p) => name.split_at(p + 1),
        None => ("", name),
    }
}

/// Text with its entities resolved.
pub fn unescape(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    quick_xml::escape::unescape(s).map_or_else(|_| s.to_string(), |s| s.into_owned())
}
