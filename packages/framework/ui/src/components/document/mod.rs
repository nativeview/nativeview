//! Pure-Rust document pagination, print preview, and vector PDF 1.4 export
//! ([`DocumentSpec`], [`DocumentBlock`], [`PageSpec`], [`PageMargins`], [`paginate_document`],
//! [`export_pdf`], [`export_document_pdf`], [`PrintPreview`]).

pub mod layout;
pub mod pdf;
pub mod preview;
pub mod types;

pub use layout::{estimate_text_width, paginate_document, wrap_text_lines};
pub use pdf::{export_document_pdf, export_pdf};
pub use preview::PrintPreview;
pub use types::{
    DocumentBlock, DocumentSpec, PageMargins, PagePrimitive, PageSpec, PageTextAlign,
    PaginatedDocument, PaginatedPage, PdfFont,
};
