//! Pure-Rust ISO 32000 / PDF 1.4 vector exporter ([`export_pdf`], [`export_pdf_with_options`],
//! [`export_document_pdf`], [`export_document_pdf_with_options`]) running identically on desktop,
//! mobile, server, and `wasm32`.
//!
//! Supports:
//! - Standard 14 Type 1 fonts (`WinAnsiEncoding`) when no custom TrueType bytes are supplied.
//! - Full **Unicode TrueType font subsetting** (`Type0` / `CIDFontType2` / `Identity-H`,
//!   `/ToUnicode` CMap, real `hmtx` `/W` glyph advance widths, recursive composite glyph closure)
//!   when TrueType (`.ttf`) font bytes are configured via [`PdfFontSet`].
//! - **Embedded Image XObjects** ([`PdfImage`]): JPEG `DCTDecode` passthrough
//!   and upright EXIF baseline JPEG / PNG (1/2/4/8/16-bit, Adam7, `PLTE`, `tRNS`) / raw RGB / RGBA `FlateDecode` with automatic
//!   `/SMask` alpha channel and `xxh64` deduplication across pages.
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

use super::layout::paginate_document_with_fonts;
use super::types::{DocumentSpec, PagePrimitive, PaginatedDocument, PdfFont};
use stream::ResolvedSubsets;
use subset::subset_truetype;
use writer::write_pdf_document;

/// Optional TrueType (`.ttf`) font bytes bound to each [`PdfFont`] role for Unicode subsetting.
///
/// Any unset or malformed font role safely falls back to the Standard 14 Type 1 font without
/// panicking.
#[derive(Debug, Clone, Default)]
pub struct PdfFontSet {
    /// TrueType bytes for [`PdfFont::Sans`].
    pub sans: Option<Vec<u8>>,
    /// TrueType bytes for [`PdfFont::SansBold`].
    pub sans_bold: Option<Vec<u8>>,
    /// TrueType bytes for [`PdfFont::Mono`].
    pub mono: Option<Vec<u8>>,
}

impl PdfFontSet {
    /// Creates an empty font set (all roles default to Standard 14 Type 1 fonts).
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the raw TrueType bytes configured for `role`, if any.
    #[inline]
    pub fn bytes_for(&self, role: PdfFont) -> Option<&[u8]> {
        match role {
            PdfFont::Sans => self.sans.as_deref(),
            PdfFont::SansBold => self.sans_bold.as_deref(),
            PdfFont::Mono => self.mono.as_deref(),
        }
    }

    /// Binds TrueType `.ttf` bytes to a specific [`PdfFont`] role.
    pub fn with_font(mut self, role: PdfFont, ttf_bytes: impl Into<Vec<u8>>) -> Self {
        let data = Some(ttf_bytes.into());
        match role {
            PdfFont::Sans => self.sans = data,
            PdfFont::SansBold => self.sans_bold = data,
            PdfFont::Mono => self.mono = data,
        }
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
        Self {
            sans: Some(ttf_bytes.to_vec()),
            sans_bold: Some(ttf_bytes.to_vec()),
            mono: Some(ttf_bytes.to_vec()),
        }
    }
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

fn collect_used_chars(doc: &PaginatedDocument) -> (Vec<char>, Vec<char>, Vec<char>) {
    let mut sans = Vec::new();
    let mut bold = Vec::new();
    let mut mono = Vec::new();
    for page in &doc.pages {
        for prim in &page.primitives {
            if let PagePrimitive::Text {
                font, color, text, ..
            } = prim
                && color.a > 0
                && !text.is_empty()
            {
                let dst = match font {
                    PdfFont::Sans => &mut sans,
                    PdfFont::SansBold => &mut bold,
                    PdfFont::Mono => &mut mono,
                };
                dst.extend(text.chars());
            }
        }
    }
    (sans, bold, mono)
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
    let (sans_chars, bold_chars, mono_chars) = collect_used_chars(doc);
    let subsets = ResolvedSubsets {
        sans: options
            .fonts
            .sans
            .as_deref()
            .and_then(|b| subset_truetype(b, &sans_chars)),
        sans_bold: options
            .fonts
            .sans_bold
            .as_deref()
            .and_then(|b| subset_truetype(b, &bold_chars)),
        mono: options
            .fonts
            .mono
            .as_deref()
            .and_then(|b| subset_truetype(b, &mono_chars)),
    };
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
