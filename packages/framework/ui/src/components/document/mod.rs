//! Pure-Rust document pagination, print preview, and vector PDF 1.4 export with Unicode
//! TrueType font subsetting and embedded image XObjects ([`DocumentSpec`], [`DocumentBlock`],
//! [`PageSpec`], [`PageMargins`], [`paginate_document`], [`export_pdf`],
//! [`export_pdf_with_options`], [`export_document_pdf`], [`export_document_pdf_with_options`],
//! [`PdfExportOptions`], [`PdfFontSet`], [`PdfImage`], [`PdfImageFormat`], [`PrintPreview`]).

mod callout;
mod chars;
pub mod layout;
pub mod pdf;
pub mod preview;
mod table;
pub mod types;
mod winansi;
pub mod wrap;

pub use layout::{paginate_document, paginate_document_with_fonts};
pub use pdf::{
    PdfExportOptions, PdfFontSet, PdfImage, PdfImageFormat, export_document_pdf,
    export_document_pdf_with_options, export_pdf, export_pdf_with_options, measure_ttf_text_width,
};
pub use preview::PrintPreview;
pub use types::{
    DocumentBlock, DocumentSpec, PageMargins, PagePrimitive, PageSpec, PageTextAlign,
    PaginatedDocument, PaginatedPage, PdfFont,
};
pub use wrap::{estimate_text_width, wrap_text_lines, wrap_text_lines_with_ttf};

#[cfg(test)]
mod tests;
