//! WebAssembly bindings for the offsed web app. Everything runs in the
//! browser: files are read, changed and zipped here and never uploaded.

use offsed::{Bundle, Package};
use serde_json::{Value, json};
use std::collections::HashMap;
use wasm_bindgen::prelude::*;

fn err(e: anyhow::Error) -> JsError {
    JsError::new(&format!("{e:#}"))
}

/// Byte offset in `s` -> UTF-16 offset, which is how JavaScript indexes strings.
fn u16_at(s: &str, byte: usize) -> usize {
    s[..byte].encode_utf16().count()
}

/// An opened Word, PowerPoint or Excel file.
#[wasm_bindgen]
pub struct Doc {
    pkg: Package,
}

/// The result of a replace: the new file and how many replacements were made.
#[wasm_bindgen]
pub struct Edited {
    bytes: Vec<u8>,
    count: usize,
}

#[wasm_bindgen]
impl Edited {
    #[wasm_bindgen(getter)]
    pub fn bytes(&self) -> Vec<u8> {
        self.bytes.clone()
    }

    #[wasm_bindgen(getter)]
    pub fn count(&self) -> usize {
        self.count
    }
}

#[wasm_bindgen]
impl Doc {
    #[wasm_bindgen(constructor)]
    pub fn new(data: Vec<u8>) -> Result<Doc, JsError> {
        Ok(Doc {
            pkg: Package::from_bytes(data).map_err(err)?,
        })
    }

    /// "word", "powerpoint" or "excel".
    #[wasm_bindgen(getter)]
    pub fn kind(&self) -> String {
        self.pkg.kind.name().to_string()
    }

    /// All visible text as JSON: `[{"at": "slide1", "text": "..."}]`.
    pub fn dump(&self, masters: bool) -> Result<String, JsError> {
        let items = offsed::dump(&self.pkg, masters).map_err(err)?;
        let v: Vec<Value> = items
            .into_iter()
            .map(|i| json!({ "at": i.at, "text": i.text }))
            .collect();
        Ok(Value::Array(v).to_string())
    }

    /// What a replace would change, as JSON:
    /// `{"count": n, "items": [{"at", "before", "after", "del": [[s,e]], "ins": [[s,e]]}], "more": n}`.
    /// `del` marks the matches in `before`, `ins` the new text in `after` (UTF-16 offsets).
    pub fn preview(
        &self,
        find: &str,
        replace: &str,
        regex: bool,
        ignore_case: bool,
        masters: bool,
        limit: usize,
    ) -> Result<String, JsError> {
        let finder = offsed::replace_finder(find, replace, regex, ignore_case).map_err(err)?;
        self.preview_with(&finder, masters, limit)
    }

    /// What filling this template from one row would change (same JSON as `preview`).
    pub fn preview_fill(&self, row: &str, masters: bool, limit: usize) -> Result<String, JsError> {
        let row: HashMap<String, String> =
            serde_json::from_str(row).map_err(|e| JsError::new(&format!("bad row: {e}")))?;
        let finder = offsed::fill_finder(&row);
        self.preview_with(&finder, masters, limit)
    }

    /// Replace text everywhere in the file and return the new file.
    pub fn replace(
        &self,
        find: &str,
        replace: &str,
        regex: bool,
        ignore_case: bool,
        masters: bool,
    ) -> Result<Edited, JsError> {
        let finder = offsed::replace_finder(find, replace, regex, ignore_case).map_err(err)?;
        let (bytes, count) = offsed::edit_to_bytes(&self.pkg, masters, &finder).map_err(err)?;
        Ok(Edited { bytes, count })
    }

    /// Placeholder names in this template as JSON, e.g. `["date","name"]`.
    pub fn placeholders(&self, masters: bool) -> Result<String, JsError> {
        let found = offsed::placeholders(&self.pkg, masters).map_err(err)?;
        Ok(json!(found).to_string())
    }

    /// Fill this template from one row, given as a JSON object of column -> value.
    pub fn fill(&self, row: &str, masters: bool) -> Result<Vec<u8>, JsError> {
        let row: HashMap<String, String> =
            serde_json::from_str(row).map_err(|e| JsError::new(&format!("bad row: {e}")))?;
        let finder = offsed::fill_finder(&row);
        let (bytes, _) = offsed::edit_to_bytes(&self.pkg, masters, &finder).map_err(err)?;
        Ok(bytes)
    }
}

impl Doc {
    fn preview_with(
        &self,
        finder: &dyn Fn(&str) -> Vec<offsed::Hit>,
        masters: bool,
        limit: usize,
    ) -> Result<String, JsError> {
        let mut count = 0;
        let mut items = Vec::new();
        let mut more = 0;
        for p in offsed::paragraphs(&self.pkg, masters).map_err(err)? {
            let hits: Vec<_> = finder(&p.text).into_iter().filter(|h| h.0 < h.1).collect();
            if hits.is_empty() {
                continue;
            }
            count += hits.len();
            if items.len() >= limit {
                more += 1;
                continue;
            }
            let mut after = String::new();
            let mut del = Vec::new();
            let mut ins = Vec::new();
            let mut cur = 0;
            for (s, e, rep) in &hits {
                after.push_str(&p.text[cur..*s]);
                del.push(json!([u16_at(&p.text, *s), u16_at(&p.text, *e)]));
                let a = after.len();
                after.push_str(rep);
                ins.push(json!([u16_at(&after, a), u16_at(&after, after.len())]));
                cur = *e;
            }
            after.push_str(&p.text[cur..]);
            items.push(json!({
                "at": p.at, "before": p.text, "after": after, "del": del, "ins": ins,
            }));
        }
        Ok(json!({ "count": count, "items": items, "more": more }).to_string())
    }
}

/// Read mail-merge data (CSV, tab-separated text, or an Excel workbook) as JSON:
/// `{"headers": [...], "rows": [[...]]}`.
#[wasm_bindgen]
pub fn read_table(data: &[u8]) -> Result<String, JsError> {
    let t = offsed::read_table(data).map_err(err)?;
    Ok(json!({ "headers": t.headers, "rows": t.rows }).to_string())
}

/// Fill `{{column}}` placeholders in a file-name pattern and make it safe to save.
#[wasm_bindgen]
pub fn file_name(pattern: &str, row: &str) -> Result<String, JsError> {
    let row: HashMap<String, String> =
        serde_json::from_str(row).map_err(|e| JsError::new(&format!("bad row: {e}")))?;
    Ok(offsed::safe_name(&offsed::fill_text(pattern, &row)))
}

/// Collects files into one zip for a single download.
#[wasm_bindgen]
pub struct ZipBuilder {
    inner: Option<Bundle>,
}

impl Default for ZipBuilder {
    fn default() -> Self {
        Self::new()
    }
}

#[wasm_bindgen]
impl ZipBuilder {
    #[wasm_bindgen(constructor)]
    pub fn new() -> ZipBuilder {
        ZipBuilder {
            inner: Some(Bundle::new()),
        }
    }

    pub fn add(&mut self, name: &str, data: &[u8]) -> Result<(), JsError> {
        let b = self
            .inner
            .as_mut()
            .ok_or_else(|| JsError::new("zip already finished"))?;
        b.add(name, data).map_err(err)
    }

    pub fn finish(&mut self) -> Result<Vec<u8>, JsError> {
        let b = self
            .inner
            .take()
            .ok_or_else(|| JsError::new("zip already finished"))?;
        b.finish().map_err(err)
    }
}

/// The offsed version, e.g. "0.1.0".
#[wasm_bindgen]
pub fn version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// A Word document open in the editor.
#[wasm_bindgen]
pub struct WordEditor {
    doc: offsed::docx::WordDoc,
}

#[wasm_bindgen]
impl WordEditor {
    /// Open a .docx file.
    #[wasm_bindgen(constructor)]
    pub fn new(data: Vec<u8>) -> Result<WordEditor, JsError> {
        Ok(WordEditor {
            doc: offsed::docx::WordDoc::open(data).map_err(err)?,
        })
    }

    /// A new, empty document.
    pub fn blank() -> Result<WordEditor, JsError> {
        Ok(WordEditor {
            doc: offsed::docx::WordDoc::blank().map_err(err)?,
        })
    }

    /// The document for the editor, as JSON.
    pub fn model(&self) -> Result<String, JsError> {
        Ok(self.doc.model().map_err(err)?.to_string())
    }

    /// The bytes of a picture, by relationship id (empty if not found).
    pub fn media(&self, rid: &str) -> Vec<u8> {
        self.doc.media(rid).map(|m| m.0).unwrap_or_default()
    }

    /// The MIME type of a picture, by relationship id.
    pub fn media_type(&self, rid: &str) -> String {
        self.doc.media(rid).map(|m| m.1).unwrap_or_default()
    }

    /// Add a picture to the document; returns the id to put in an image node.
    pub fn add_image(&mut self, data: Vec<u8>, ext: &str) -> String {
        self.doc.add_image(data, ext)
    }

    /// A new list that starts again at 1; returns its id for paragraphs.
    pub fn new_list(&mut self, bullet: bool) -> String {
        self.doc.new_list(bullet)
    }

    /// Build the .docx from the edited document JSON.
    pub fn save(&mut self, doc: &str) -> Result<Vec<u8>, JsError> {
        let v: serde_json::Value =
            serde_json::from_str(doc).map_err(|e| JsError::new(&format!("bad document: {e}")))?;
        self.doc.save(&v).map_err(err)
    }
}

/// Fill in a control of a Word form: its XML and `{"text"}`, `{"on"}` or
/// `{"text", "date"}`. Gives its new node as JSON.
#[wasm_bindgen(js_name = setControl)]
pub fn set_control(xml: &str, value: &str) -> Result<String, JsError> {
    let v: serde_json::Value =
        serde_json::from_str(value).map_err(|e| JsError::new(&format!("bad value: {e}")))?;
    let new = offsed::docx::controls::set(xml, &v).map_err(err)?;
    Ok(new.to_string())
}

/// A shape that was copied from a slide, with everything it needs.
#[wasm_bindgen]
pub struct Piece {
    piece: offsed::pptx::Piece,
}

/// A PowerPoint file being edited.
#[wasm_bindgen]
pub struct SlideEditor {
    doc: offsed::pptx::PptDoc,
}

#[wasm_bindgen]
impl SlideEditor {
    #[wasm_bindgen(constructor)]
    pub fn new(bytes: Vec<u8>) -> Result<SlideEditor, JsError> {
        Ok(SlideEditor {
            doc: offsed::pptx::PptDoc::open(bytes).map_err(err)?,
        })
    }

    pub fn blank() -> Result<SlideEditor, JsError> {
        Ok(SlideEditor {
            doc: offsed::pptx::PptDoc::blank().map_err(err)?,
        })
    }

    pub fn model(&self) -> Result<String, JsError> {
        Ok(self.doc.model().map_err(err)?.to_string())
    }

    pub fn media(&self, key: &str) -> Vec<u8> {
        self.doc.media(key).map(|m| m.0).unwrap_or_default()
    }

    pub fn media_type(&self, key: &str) -> String {
        self.doc
            .media(key)
            .map(|m| m.1.to_string())
            .unwrap_or_default()
    }

    pub fn add_image(&mut self, bytes: Vec<u8>, ext: &str) -> String {
        self.doc.add_image(bytes, ext)
    }

    pub fn new_slide(&mut self, layout: &str) -> Result<String, JsError> {
        Ok(self.doc.new_slide(layout).map_err(err)?.to_string())
    }

    pub fn duplicate_slide(&mut self, key: &str) -> Result<String, JsError> {
        self.doc.duplicate_slide(key).map_err(err)
    }

    /// Takes a shape out of a slide, by its number, to put it on another one.
    pub fn copy_shape(&self, slide: &str, n: usize) -> Option<Piece> {
        let piece = self.doc.copy_shape(slide, n)?;
        Some(Piece { piece })
    }

    /// The same for one that is a copy itself.
    pub fn copy_piece(&self, key: &str) -> Option<Piece> {
        let piece = self.doc.copy_piece(key)?;
        Some(Piece { piece })
    }

    /// Makes it known here; returns the `piece` by which a shape is drawn and saved.
    pub fn add_piece(&mut self, piece: &Piece) -> String {
        self.doc.add_piece(&piece.piece).0
    }

    /// How a piece looks on a slide with this layout, as JSON (`null` if it is not known).
    pub fn piece_model(&self, key: &str, layout: &str) -> String {
        serde_json::json!(self.doc.piece_model(key, layout)).to_string()
    }

    /// The attributes of a paragraph at another level, as JSON: see `PptDoc::at_level`.
    pub fn at_level(&self, place: &str, attrs: &str, level: usize) -> Result<String, JsError> {
        let read = |s| serde_json::from_str(s).map_err(|e| JsError::new(&format!("{e}")));
        let new = self.doc.at_level(&read(place)?, &read(attrs)?, level);
        Ok(serde_json::json!(new).to_string())
    }

    pub fn save(&mut self, edit: &str) -> Result<Vec<u8>, JsError> {
        let v: serde_json::Value =
            serde_json::from_str(edit).map_err(|e| JsError::new(&e.to_string()))?;
        self.doc.save(&v).map_err(err)
    }
}

// ---------------------------------------------------------------- spreadsheets
//
// The spreadsheet engine works on the cells; these functions keep everything
// else that is in the file.

/// A copy of a workbook that the engine can read.
#[wasm_bindgen(js_name = sheetForEngine)]
pub fn sheet_for_engine(bytes: &[u8]) -> Result<Vec<u8>, JsError> {
    offsed::xlsx::for_engine(bytes).map_err(err)
}

/// What the page needs to know about a workbook, as JSON: the sheet to show,
/// whether its dates count from 1904, its filters, and how its sheets are printed.
#[wasm_bindgen(js_name = sheetInfo)]
pub fn sheet_info(bytes: &[u8]) -> Result<String, JsError> {
    let i = offsed::xlsx::info(bytes).map_err(err)?;
    Ok(json!({"active": i.active, "filters": i.filters, "pages": i.pages}).to_string())
}

/// The workbook as it was opened, with what changed between `before` and `after`
/// (both written by the engine) put into it.
#[wasm_bindgen(js_name = sheetMerge)]
pub fn sheet_merge(
    original: &[u8],
    before: &[u8],
    after: &[u8],
    info: &str,
    ext: &str,
) -> Result<Vec<u8>, JsError> {
    offsed::xlsx::merge(original, before, after, info, ext).map_err(err)
}

/// Makes a file the kind its name ends in (`.docx`, `.dotm`, `.xlsm` ...).
#[wasm_bindgen(js_name = setFileType)]
pub fn set_file_type(bytes: Vec<u8>, ext: &str) -> Result<Vec<u8>, JsError> {
    offsed::ooxml::retarget(bytes, ext).map_err(err)
}
