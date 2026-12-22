//! Reading and writing Office Open XML packages (.docx / .pptx / .xlsx).
//! A package is a zip of XML parts; we only rewrite the parts we changed
//! and copy every other entry byte-for-byte.

use anyhow::{Context, Result, bail};
use regex::Regex;
use std::collections::HashMap;
use std::io::{Cursor, Read, Write};
use std::path::Path;
use std::sync::LazyLock;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Word,
    PowerPoint,
    Excel,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Word => "word",
            Kind::PowerPoint => "powerpoint",
            Kind::Excel => "excel",
        }
    }
}

pub struct Package {
    pub kind: Kind,
    /// Entry names in their original order.
    pub names: Vec<String>,
    bytes: Vec<u8>,
}

static NUM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(\d+)\.xml$").unwrap());

fn part_rank(name: &str) -> (u8, u64) {
    let n = NUM
        .captures(name)
        .and_then(|c| c[1].parse().ok())
        .unwrap_or(0);
    let group = [
        "word/document",
        "word/header",
        "word/footer",
        "word/footnotes",
        "word/endnotes",
        "word/comments",
        "ppt/slides/",
        "ppt/notesSlides/",
        "ppt/slideLayouts/",
        "ppt/slideMasters/",
        "xl/sharedStrings",
        "xl/worksheets/",
        "xl/drawings/",
    ]
    .iter()
    .position(|p| name.starts_with(p))
    .unwrap_or(99) as u8;
    (group, n)
}

/// True if the bytes look like a zip file (every Office Open XML file is one).
pub fn is_zip(data: &[u8]) -> bool {
    data.starts_with(b"PK\x03\x04")
}

impl Package {
    /// Read a package from a file on disk.
    pub fn open(path: &Path) -> Result<Self> {
        let bytes =
            std::fs::read(path).with_context(|| format!("cannot open {}", path.display()))?;
        Self::from_bytes(bytes).with_context(|| path.display().to_string())
    }

    /// Read a package from memory.
    pub fn from_bytes(bytes: Vec<u8>) -> Result<Self> {
        if bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0]) {
            bail!(
                "this is an old binary Office file (.doc/.ppt/.xls); save it as .docx/.pptx/.xlsx first"
            );
        }
        let archive = ZipArchive::new(Cursor::new(&bytes))
            .context("not an Office file (.docx/.pptx/.xlsx)")?;
        let names = archive
            .file_names()
            .map(|n| n.map(|n| n.into_owned()))
            .collect::<Result<Vec<String>, _>>()?;
        let has = |n: &str| names.iter().any(|x| x == n);
        let kind = if has("word/document.xml") {
            Kind::Word
        } else if has("ppt/presentation.xml") {
            Kind::PowerPoint
        } else if has("xl/workbook.xml") {
            Kind::Excel
        } else {
            bail!("not a Word, PowerPoint or Excel file");
        };
        Ok(Self { kind, names, bytes })
    }

    /// The original file bytes.
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// The XML parts that hold visible text, in reading order.
    pub fn text_parts(&self, masters: bool) -> Vec<String> {
        let pats: &[&str] = match self.kind {
            Kind::Word => &[
                r"^word/(document|footnotes|endnotes|comments)\.xml$",
                r"^word/(header|footer)\d+\.xml$",
                r"^word/charts/chart\d+\.xml$",
                r"^word/diagrams/(data|drawing)\d+\.xml$",
            ],
            Kind::PowerPoint => &[
                r"^ppt/slides/slide\d+\.xml$",
                r"^ppt/notesSlides/notesSlide\d+\.xml$",
                r"^ppt/charts/chart\d+\.xml$",
                r"^ppt/diagrams/(data|drawing)\d+\.xml$",
            ],
            Kind::Excel => &[
                r"^xl/sharedStrings\.xml$",
                r"^xl/worksheets/sheet\d+\.xml$",
                r"^xl/drawings/drawing\d+\.xml$",
                r"^xl/charts/chart\d+\.xml$",
            ],
        };
        let mut res: Vec<Regex> = pats.iter().map(|p| Regex::new(p).unwrap()).collect();
        if masters && self.kind == Kind::PowerPoint {
            res.push(
                Regex::new(r"^ppt/(slideLayouts/slideLayout|slideMasters/slideMaster)\d+\.xml$")
                    .unwrap(),
            );
        }
        let mut parts: Vec<String> = self
            .names
            .iter()
            .filter(|n| res.iter().any(|r| r.is_match(n)))
            .cloned()
            .collect();
        parts.sort_by_key(|n| part_rank(n));
        parts
    }

    pub fn read(&self, name: &str) -> Result<Vec<u8>> {
        let mut archive = ZipArchive::new(Cursor::new(&self.bytes))?;
        let mut f = archive.by_name(name)?;
        let mut out = Vec::with_capacity(f.size() as usize);
        f.read_to_end(&mut out)?;
        Ok(out)
    }

    /// A copy of the package with some parts replaced, as bytes.
    pub fn to_bytes(&self, changed: &HashMap<String, Vec<u8>>) -> Result<Vec<u8>> {
        if changed.is_empty() {
            return Ok(self.bytes.clone());
        }
        let mut archive = ZipArchive::new(Cursor::new(&self.bytes))?;
        let mut w = ZipWriter::new(Cursor::new(Vec::with_capacity(self.bytes.len() + 1024)));
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for i in 0..archive.len() {
            let name = archive.by_index_raw(i)?.name()?.into_owned();
            if let Some(data) = changed.get(&name) {
                w.start_file(name, opts)?;
                w.write_all(data)?;
            } else {
                let f = archive.by_index_raw(i)?;
                w.raw_copy_file(f)?;
            }
        }
        Ok(w.finish()?.into_inner())
    }

    /// Like [`Package::to_bytes`], and also add new parts at the end.
    pub fn to_bytes_with(
        &self,
        changed: &HashMap<String, Vec<u8>>,
        added: &[(String, Vec<u8>)],
    ) -> Result<Vec<u8>> {
        if added.is_empty() {
            return self.to_bytes(changed);
        }
        self.rebuild(changed, added, &std::collections::HashSet::new())
    }

    /// A copy of the package with parts replaced, added and left out.
    pub fn rebuild(
        &self,
        changed: &HashMap<String, Vec<u8>>,
        added: &[(String, Vec<u8>)],
        removed: &std::collections::HashSet<String>,
    ) -> Result<Vec<u8>> {
        let mut archive = ZipArchive::new(Cursor::new(&self.bytes))?;
        let mut w = ZipWriter::new(Cursor::new(Vec::with_capacity(self.bytes.len() + 4096)));
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for i in 0..archive.len() {
            let name = archive.by_index_raw(i)?.name()?.into_owned();
            if removed.contains(&name) {
                continue;
            }
            if let Some(data) = changed.get(&name) {
                w.start_file(name, opts)?;
                w.write_all(data)?;
            } else {
                let f = archive.by_index_raw(i)?;
                w.raw_copy_file(f)?;
            }
        }
        for (name, data) in added {
            w.start_file(name.as_str(), opts)?;
            w.write_all(data)?;
        }
        Ok(w.finish()?.into_inner())
    }

    /// Write a copy of the package with some parts replaced to a file.
    pub fn save(&self, path: &Path, changed: &HashMap<String, Vec<u8>>) -> Result<()> {
        let data = self.to_bytes(changed)?;
        // Write to a temp file first so a failure never leaves a broken file behind.
        let tmp = path.with_extension("offsed-tmp");
        std::fs::write(&tmp, data).with_context(|| format!("cannot write {}", tmp.display()))?;
        if let Err(e) = std::fs::rename(&tmp, path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e).with_context(|| {
                format!("cannot write {} (is it open in Office?)", path.display())
            });
        }
        Ok(())
    }
}

/// Builds a zip file in memory, e.g. to download many results at once.
pub struct Bundle {
    w: ZipWriter<Cursor<Vec<u8>>>,
}

impl Default for Bundle {
    fn default() -> Self {
        Self::new()
    }
}

impl Bundle {
    pub fn new() -> Self {
        Self {
            w: ZipWriter::new(Cursor::new(Vec::new())),
        }
    }

    pub fn add(&mut self, name: &str, data: &[u8]) -> Result<()> {
        // Office files are already compressed, so storing them is fast and loses nothing.
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        self.w.start_file(name, opts)?;
        self.w.write_all(data)?;
        Ok(())
    }

    /// Add a file compressed (for XML and other text).
    pub fn add_deflated(&mut self, name: &str, data: &[u8]) -> Result<()> {
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        self.w.start_file(name, opts)?;
        self.w.write_all(data)?;
        Ok(())
    }

    pub fn finish(self) -> Result<Vec<u8>> {
        Ok(self.w.finish()?.into_inner())
    }
}
