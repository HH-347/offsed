//! Printing, and pages as PDF files.

pub mod pdf;

use crate::app::Document;
use crate::canvas::Canvas;
use crate::text::TextEngine;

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
