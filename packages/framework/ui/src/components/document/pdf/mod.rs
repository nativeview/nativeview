//! Pure-Rust ISO 32000 / PDF 1.4 vector exporter ([`export_pdf`], [`export_pdf_with_options`],
//! [`export_document_pdf`], [`export_document_pdf_with_options`]) running identically on desktop,
//! mobile, server, and `wasm32`.
//!
//! Supports:
//! - Standard 14 Type 1 fonts (`WinAnsiEncoding`) for every role without an embeddable TrueType font.
//! - Full **Unicode TrueType font subsetting** (`Type0` / `CIDFontType2` / `Identity-H`,
//!   `/ToUnicode` CMap, real `hmtx` `/W` glyph advance widths, recursive composite glyph closure)
//!   when TrueType (`.ttf`) font bytes are configured via [`PdfFontSet`].
//! - **Embedded Image XObjects** ([`PdfImage`]): JPEG `DCTDecode` passthrough, turned upright by its
//!   EXIF orientation, and PNG (1/2/4/8/16-bit, Adam7, `PLTE`, `tRNS`) / raw RGB / RGBA `FlateDecode`
//!   with automatic `/SMask` alpha channel. An image shown several times is embedded once.
//! - ISO 32000-1 compliance: `/Pages /Count >= 1`, bounded finite coordinates, `/ExtGState` alpha
//!   transparency, UTF-16BE `/Info` metadata strings, `\nendstream` EOL separation, and exact
//!   10-digit `xref` byte offsets.

mod encode;
pub mod image;
mod jpeg;
mod png;
mod stream;
pub mod subset;
mod writer;

pub use image::{PdfImage, PdfImageFormat};
pub use subset::measure_ttf_text_width;

use std::sync::Arc;

use super::layout::paginate_document_with_fonts;
use super::types::{ByFont, DocumentSpec, PagePrimitive, PaginatedDocument, PdfFont};
use subset::{TrueType, subset_truetype};
use writer::write_pdf_document;

/// Optional TrueType (`.ttf`) font bytes bound to each [`PdfFont`] role for Unicode subsetting.
///
/// A font is checked when it is bound. One that cannot be embedded (OpenType/CFF outlines, a `.ttc`
/// collection, damaged tables) leaves its role unset, so the text is measured, wrapped and printed
/// in the same Standard 14 Type 1 font.
#[derive(Debug, Clone, Default)]
pub struct PdfFontSet(ByFont<Option<Arc<Vec<u8>>>>);

impl PdfFontSet {
    /// Creates an empty font set (all roles default to Standard 14 Type 1 fonts).
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the TrueType bytes that are embedded for `role`, if any.
    #[inline]
    pub fn bytes_for(&self, role: PdfFont) -> Option<&[u8]> {
        self.0.get(role).as_ref().map(|bytes| bytes.as_slice())
    }

    /// Binds TrueType `.ttf` bytes to a specific [`PdfFont`] role.
    pub fn with_font(mut self, role: PdfFont, ttf_bytes: impl Into<Vec<u8>>) -> Self {
        *self.0.get_mut(role) = embeddable(ttf_bytes.into());
        self
    }

    /// Binds TrueType `.ttf` bytes to [`PdfFont::Sans`].
    pub fn with_sans(self, ttf_bytes: impl Into<Vec<u8>>) -> Self {
        self.with_font(PdfFont::Sans, ttf_bytes)
    }

    /// Binds TrueType `.ttf` bytes to [`PdfFont::SansBold`].
    pub fn with_sans_bold(self, ttf_bytes: impl Into<Vec<u8>>) -> Self {
        self.with_font(PdfFont::SansBold, ttf_bytes)
    }

    /// Binds TrueType `.ttf` bytes to [`PdfFont::Mono`].
    pub fn with_mono(self, ttf_bytes: impl Into<Vec<u8>>) -> Self {
        self.with_font(PdfFont::Mono, ttf_bytes)
    }

    /// Binds the same TrueType `.ttf` bytes to all three roles (`Sans`, `SansBold`, `Mono`).
    pub fn with_all(ttf_bytes: &[u8]) -> Self {
        let font = embeddable(ttf_bytes.to_vec());
        Self(ByFont::new(|_| font.clone()))
    }

    /// The parsed font of every role, for the layout and for the export of a document.
    pub(crate) fn faces(&self) -> Faces<'_> {
        ByFont::new(|role| self.bytes_for(role).and_then(TrueType::parse))
    }
}

/// The fonts text is measured in. A role without one uses its built-in font.
pub(crate) type Faces<'a> = ByFont<Option<TrueType<'a>>>;

fn embeddable(ttf_bytes: Vec<u8>) -> Option<Arc<Vec<u8>>> {
    TrueType::parse(&ttf_bytes)
        .is_some_and(|font| font.is_sound())
        .then(|| Arc::new(ttf_bytes))
}

/// Configuration for [`export_pdf_with_options`] and [`export_document_pdf_with_options`].
#[derive(Debug, Clone, Default)]
pub struct PdfExportOptions {
    /// Embedded TrueType fonts for Unicode subsetting (`Type0` / `CIDFontType2` / `/ToUnicode`).
    pub fonts: PdfFontSet,
    /// When `true`, page content streams are compressed with `/Filter /FlateDecode`.
    pub compress_streams: bool,
}

impl PdfExportOptions {
    /// Creates default PDF export options (Standard 14 fonts, uncompressed page streams).
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the embedded TrueType font set.
    pub fn with_fonts(mut self, fonts: PdfFontSet) -> Self {
        self.fonts = fonts;
        self
    }

    /// Enables or disables `/Filter /FlateDecode` compression on page content streams.
    pub fn with_compress_streams(mut self, compress: bool) -> Self {
        self.compress_streams = compress;
        self
    }
}

/// The characters every embedded font has to draw.
fn collect_used_chars(doc: &PaginatedDocument, faces: &Faces<'_>) -> ByFont<Vec<char>> {
    let mut used = ByFont::<Vec<char>>::default();
    for prim in doc.pages.iter().flat_map(|page| &page.primitives) {
        if let PagePrimitive::Text {
            font, color, text, ..
        } = prim
            && color.a > 0
            && let Some(face) = faces.get(*font)
        {
            used.get_mut(*font).extend(face.chars(text));
        }
    }
    used
}

/// Exports a [`PaginatedDocument`] to valid vector PDF 1.4 bytes with Standard 14 Type 1 fonts,
/// embedded image XObjects, `/Info` metadata, per-page `/MediaBox`, optional `/ExtGState`
/// transparency, and exact byte-offset cross-reference (`xref`) table.
pub fn export_pdf(doc: &PaginatedDocument) -> Vec<u8> {
    export_pdf_with_options(doc, &PdfExportOptions::default())
}

/// Exports a [`PaginatedDocument`] to valid vector PDF 1.4 bytes using `options` (supporting
/// embedded Unicode TrueType font subsetting and optional content-stream compression).
pub fn export_pdf_with_options(doc: &PaginatedDocument, options: &PdfExportOptions) -> Vec<u8> {
    let faces = options.fonts.faces();
    let used = collect_used_chars(doc, &faces);
    let subsets = ByFont::new(|role| {
        let font = faces.get(role).as_ref()?;
        subset_truetype(font, used.get(role))
    });
    write_pdf_document(doc, &subsets, options.compress_streams)
}

/// Convenience helper paginating `spec` and immediately exporting vector PDF 1.4 bytes.
pub fn export_document_pdf(spec: &DocumentSpec) -> Vec<u8> {
    export_document_pdf_with_options(spec, &PdfExportOptions::default())
}

/// Convenience helper paginating `spec` with embedded font metrics and exporting vector PDF 1.4
/// bytes with `options`.
pub fn export_document_pdf_with_options(
    spec: &DocumentSpec,
    options: &PdfExportOptions,
) -> Vec<u8> {
    let paginated = paginate_document_with_fonts(spec, &options.fonts);
    export_pdf_with_options(&paginated, options)
}

#[cfg(test)]
mod image_tests;
