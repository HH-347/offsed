//! Printing, and pages as PDF files.

pub mod dots;
#[cfg(windows)]
pub mod gdi;
pub mod pdf;

use crate::app::Document;
use crate::canvas::Canvas;
use crate::text::TextEngine;

/// Sizes of paper: the number Windows gives them, their names, width and height in points
pub const PAPERS: [(u32, &str, f32, f32); 7] = [
    (9, "A4", 595.3, 841.9),
    (8, "A3", 841.9, 1190.6),
    (11, "A5", 419.5, 595.3),
    (13, "B5", 515.9, 728.5),
    (1, "Letter", 612.0, 792.0),
    (5, "Legal", 612.0, 1008.0),
    (3, "Tabloid", 792.0, 1224.0),
];

/// All sheets of a document as a PDF file
pub fn to_pdf(doc: &mut dyn Document, engine: &mut TextEngine, title: &str) -> Vec<u8> {
    let mut pdf = pdf::Pdf::new(title);
    for (i, size) in doc.sheets(engine).into_iter().enumerate() {
        pdf.begin(size);
        doc.paint_sheet(i, &mut Canvas::on_paper(&mut pdf), engine);
        pdf.end_page();
    }
    doc.end_sheets();
    pdf.finish()
}
