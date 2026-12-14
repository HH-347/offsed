//! Reading and writing Office Open XML packages (.docx / .pptx / .xlsx).
//! A package is a zip of XML parts; we only rewrite the parts we changed
//! and copy every other entry byte-for-byte.

use anyhow::{Context, Result, bail};
use regex::Regex;
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write};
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

impl Package {
    pub fn open(path: &Path) -> Result<Self> {
        let mut bytes = Vec::new();
        File::open(path)
            .with_context(|| format!("cannot open {}", path.display()))?
            .read_to_end(&mut bytes)?;
        let archive = ZipArchive::new(std::io::Cursor::new(&bytes)).with_context(|| {
            format!(
                "{} is not an Office file (.docx/.pptx/.xlsx)",
                path.display()
            )
        })?;
        let names: Vec<String> = archive.file_names().map(str::to_string).collect();
        let has = |n: &str| names.iter().any(|x| x == n);
        let kind = if has("word/document.xml") {
            Kind::Word
        } else if has("ppt/presentation.xml") {
            Kind::PowerPoint
        } else if has("xl/workbook.xml") {
            Kind::Excel
        } else {
            bail!("{} is not a Word, PowerPoint or Excel file", path.display());
        };
        Ok(Self { kind, names, bytes })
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
        let mut archive = ZipArchive::new(std::io::Cursor::new(&self.bytes))?;
        let mut f = archive.by_name(name)?;
        let mut out = Vec::with_capacity(f.size() as usize);
        f.read_to_end(&mut out)?;
        Ok(out)
    }

    /// Write a copy of the package with some parts replaced.
    pub fn save(&self, path: &Path, changed: &HashMap<String, Vec<u8>>) -> Result<()> {
        let mut archive = ZipArchive::new(std::io::Cursor::new(&self.bytes))?;
        // Write to a temp file first so a failure never leaves a broken file behind.
        let tmp = path.with_extension("offsed-tmp");
        {
            let mut w = ZipWriter::new(
                File::create(&tmp).with_context(|| format!("cannot write {}", tmp.display()))?,
            );
            let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
            for i in 0..archive.len() {
                let name = archive.by_index_raw(i)?.name().to_string();
                if let Some(data) = changed.get(&name) {
                    w.start_file(name, opts)?;
                    w.write_all(data)?;
                } else {
                    let f = archive.by_index_raw(i)?;
                    w.raw_copy_file(f)?;
                }
            }
            w.finish()?;
        }
        if let Err(e) = std::fs::rename(&tmp, path) {
            let _ = std::fs::remove_file(&tmp);
            return Err(e).with_context(|| {
                format!("cannot write {} (is it open in Office?)", path.display())
            });
        }
        Ok(())
    }
}
