//! Pure-Rust document pagination, print preview, and vector PDF 1.4 export
//! ([`DocumentSpec`], [`DocumentBlock`], [`PageSpec`], [`PageMargins`], [`paginate_document`],
//! [`export_pdf`], [`export_document_pdf`], [`PrintPreview`]).

pub mod layout;
pub mod pdf;
pub mod preview;
mod table;
pub mod types;
pub mod wrap;

pub use layout::paginate_document;
pub use pdf::{export_document_pdf, export_pdf};
pub use preview::PrintPreview;
pub use types::{
    DocumentBlock, DocumentSpec, PageMargins, PagePrimitive, PageSpec, PageTextAlign,
    PaginatedDocument, PaginatedPage, PdfFont,
};
pub use wrap::{estimate_text_width, wrap_text_lines};
