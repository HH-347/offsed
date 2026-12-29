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

use crate::xml::{self, El, Node};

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
        const TYPES: &str = "[Content_Types].xml";
        let types = match changed.get(TYPES) {
            Some(types) => Some(types.clone()),
            None => self.read(TYPES).ok(),
        };
        let types = types.and_then(|types| tidy_types(&types, added, removed));
        let mut archive = ZipArchive::new(Cursor::new(&self.bytes))?;
        let mut w = ZipWriter::new(Cursor::new(Vec::with_capacity(self.bytes.len() + 4096)));
        let opts = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        for i in 0..archive.len() {
            let name = archive.by_index_raw(i)?.name()?.into_owned();
            if removed.contains(&name) {
                continue;
            }
            let types = types.as_ref().filter(|_| name == TYPES);
            if let Some(data) = types.or_else(|| changed.get(&name)) {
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

/// Some programs name the type of each part, also of the lists of relationships, instead of
/// one for all of a kind. New lists need a type then as well, and parts that are gone none.
/// Returns nothing if all is well.
fn tidy_types(
    types: &[u8],
    added: &[(String, Vec<u8>)],
    removed: &std::collections::HashSet<String>,
) -> Option<Vec<u8>> {
    let mut doc = xml::parse(types).ok()?;
    let before = doc.root.children.len();
    doc.root.children.retain(|n| {
        !matches!(n, Node::El(e) if e.attr("PartName").is_some_and(|p| removed.contains(p.trim_start_matches('/'))))
    });
    let mut changed = doc.root.children.len() != before;
    let known = |e: &El| {
        e.attr("Extension")
            .is_some_and(|x| x.eq_ignore_ascii_case("rels"))
    };
    if added.iter().any(|(name, _)| name.ends_with(".rels")) && !doc.root.elements().any(known) {
        let typ = "application/vnd.openxmlformats-package.relationships+xml";
        let rels = El::new("Default").with_attr("Extension", "rels");
        doc.root
            .children
            .insert(0, Node::El(rels.with_attr("ContentType", typ)));
        changed = true;
    }
    changed.then(|| doc.to_bytes())
}

/// The content type of the main part, by the end of the file's name.
fn main_type(ext: &str) -> Option<&'static str> {
    Some(match ext.to_ascii_lowercase().as_str() {
        "docx" => {
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"
        }
        "docm" => "application/vnd.ms-word.document.macroEnabled.main+xml",
        "dotx" => {
            "application/vnd.openxmlformats-officedocument.wordprocessingml.template.main+xml"
        }
        "dotm" => "application/vnd.ms-word.template.macroEnabledTemplate.main+xml",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml",
        "xlsm" => "application/vnd.ms-excel.sheet.macroEnabled.main+xml",
        "xltx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.template.main+xml",
        "xltm" => "application/vnd.ms-excel.template.macroEnabled.main+xml",
        "pptx" => {
            "application/vnd.openxmlformats-officedocument.presentationml.presentation.main+xml"
        }
        "pptm" => "application/vnd.ms-powerpoint.presentation.macroEnabled.main+xml",
        "ppsx" => "application/vnd.openxmlformats-officedocument.presentationml.slideshow.main+xml",
        "ppsm" => "application/vnd.ms-powerpoint.slideshow.macroEnabled.main+xml",
        "potx" => "application/vnd.openxmlformats-officedocument.presentationml.template.main+xml",
        "potm" => "application/vnd.ms-powerpoint.template.macroEnabled.main+xml",
        _ => return None,
    })
}

/// Makes a file the kind its name says. Office refuses an .xlsx that says it
/// is an .xlsm inside, and the other way round; and macros can only be in files
/// whose name ends in `m`.
pub fn retarget(bytes: Vec<u8>, ext: &str) -> Result<Vec<u8>> {
    use crate::docx::{Rels, rels_path, resolve};
    let Some(want) = main_type(ext) else {
        return Ok(bytes);
    };
    let pkg = Package::from_bytes(bytes)?;
    let macros = ext.to_ascii_lowercase().ends_with('m');
    let root = Rels::parse(pkg.read("_rels/.rels").ok())?;
    let main = root
        .of_type("/officeDocument")
        .map(|r| resolve("", &r.target))
        .context("the file has no main part")?;
    let mut types = crate::xml::parse(&pkg.read("[Content_Types].xml")?)?;
    let mut rels = Rels::parse(pkg.read(&rels_path(&main)).ok())?;
    let name = format!("/{main}").to_lowercase();
    let mut changed = HashMap::new();
    let mut removed = std::collections::HashSet::new();
    let mut found = false;
    let mut touched = false;
    for n in &mut types.root.children {
        if let crate::xml::Node::El(e) = n
            && e.attr("PartName").is_some_and(|p| p.to_lowercase() == name)
        {
            found = true;
            if e.attr("ContentType") != Some(want) {
                e.set_attr("ContentType", want);
                touched = true;
            }
        }
    }
    let end = main.rsplit_once('.').map_or("", |p| p.1);
    let by_end = types.root.elements().any(|e| {
        e.attr("Extension")
            .is_some_and(|x| x.eq_ignore_ascii_case(end))
            && e.attr("ContentType") == Some(want)
    });
    if !found && !by_end {
        let e = crate::xml::El::new("Override")
            .with_attr("PartName", &format!("/{main}"))
            .with_attr("ContentType", want);
        types.root.children.push(crate::xml::Node::El(e));
        touched = true;
    }
    if !macros && let Some(r) = rels.of_type("/vbaProject").cloned() {
        let dir = main.rsplit_once('/').map_or("", |p| p.0);
        let vba = resolve(dir, &r.target);
        let own = rels_path(&vba);
        for r in Rels::parse(pkg.read(&own).ok())?.list {
            removed.insert(resolve(dir, &r.target));
        }
        removed.insert(own);
        removed.insert(vba);
        rels.list.retain(|x| x.id != r.id);
        changed.insert(
            rels_path(&main),
            rels.to_bytes_without(&std::collections::BTreeSet::new()),
        );
        let gone = |p: &str| {
            removed
                .iter()
                .any(|r| format!("/{r}").eq_ignore_ascii_case(p))
        };
        types.root.children.retain(
            |n| !matches!(n, crate::xml::Node::El(e) if e.attr("PartName").is_some_and(gone)),
        );
        touched = true;
    }
    if !touched {
        return Ok(pkg.bytes);
    }
    changed.insert("[Content_Types].xml".into(), types.to_bytes());
    pkg.rebuild(&changed, &[], &removed)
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
