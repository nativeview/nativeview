//! Cross-platform document text extraction (PDF, DOCX, HTML, RTF, Markdown, plain text) and
//! pluggable OCR with bounded decompression and output limits.
//!
//! # Quickstart
//!
//! ```rust
//! use nativeview_document_extract::{extract_bytes, DocumentKind, ExtractError, ExtractOptions};
//!
//! fn main() -> Result<(), ExtractError> {
//!     let html = b"<p>Lease notice: 1,500 &euro; &amp; utilities.</p>";
//!     let doc = extract_bytes("notice.html", html, &ExtractOptions::default())?;
//!
//!     assert_eq!(doc.kind, DocumentKind::Html);
//!     assert!(doc.text.contains("1,500 € & utilities."));
//!     Ok(())
//! }
//! ```
//!
//! # Platforms & Features
//!
//! - **Default (pure Rust, all targets including `wasm32`)**: plain text, Markdown, HTML, RTF,
//!   DOCX (bounded ZIP + XML), and embedded-text PDFs (single reader shared across all platforms).
//! - **Feature `native` (macOS 10.15+ / iOS 13.0+)**: adds `NativeDocumentOcr` backed by Apple
//!   `Vision` (`VNRecognizeTextRequest`) for scanned/unreadable PDF pages and raster images. Leave
//!   disabled on `wasm32` and hot-reloadable app dylibs.
//! - **Custom & headless OCR**: implement [`DocumentOcrBackend`] or use [`MemoryOcrBackend`] and
//!   [`NoopOcrBackend`] with [`extract_bytes_with_ocr`].
//!
//! See the guides in `docs/` (`index.mdx`, `getting-started.mdx`, `pipelines-and-limits.mdx`,
//! `testing-and-platforms.mdx`) for format pipelines, safety limits, and UI recipes.

#![warn(missing_docs)]

#[macro_use]
pub mod spec;

pub mod direct;
mod docx;
mod error;
mod kind;
#[cfg(feature = "native")]
pub mod native;
mod ocr;
mod pdf;
pub mod runtime_service;
mod text;
mod zip;

#[cfg(all(feature = "cdylib", nv_runtime_module))]
mod cdylib_exports;

use std::fs;
use std::path::Path;

pub use direct::{extract_error_to_status, to_wire_options, DirectDocumentExtractEngine};
pub use error::ExtractError;
pub use kind::{detect_kind, detect_mime, DocumentKind};
#[cfg(feature = "native")]
pub use native::NativeDocumentOcr;
pub use ocr::{DocumentOcrBackend, MemoryOcrBackend, NoopOcrBackend, OcrResult};
pub use runtime_service::{
    document_extract_runtime_service, register_document_extract_direct_service,
    unregister_document_extract_direct_service, wire_to_direct_document_extract_service,
    DocumentExtractRuntimeServiceHandle, DocumentExtractRuntimeServiceOps,
};

/// Default maximum input file size accepted by [`ExtractOptions`] (32 MiB).
pub const DEFAULT_MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;

/// Default maximum extracted text length in Unicode scalar values (500 000 chars).
pub const DEFAULT_MAX_OUTPUT_CHARS: usize = 500_000;

/// Extraction and OCR configuration passed to [`extract_file`], [`extract_bytes`], and
/// [`extract_bytes_with_ocr`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractOptions {
    /// Maximum accepted input size in bytes. Files or buffers larger than this fail with
    /// [`ExtractError::FileTooLarge`]. Set to `0` to disable the byte cap.
    pub max_file_bytes: u64,
    /// Maximum extracted output text length in Unicode scalar values (`char`s). Longer text is
    /// truncated safely at a UTF-8 character boundary and sets [`ExtractedDocument::truncated`]
    /// to `true`. Set to `0` to disable truncation.
    pub max_output_chars: usize,
    /// Preferred BCP-47 OCR language tags in priority order (for example `["de-DE", "en-US"]`).
    pub ocr_languages: Vec<String>,
    /// Whether raster OCR is enabled for scanned PDFs and image files.
    pub enable_ocr: bool,
}

impl Default for ExtractOptions {
    fn default() -> Self {
        Self {
            max_file_bytes: DEFAULT_MAX_FILE_BYTES,
            max_output_chars: DEFAULT_MAX_OUTPUT_CHARS,
            ocr_languages: vec!["de-DE".into(), "en-US".into()],
            enable_ocr: true,
        }
    }
}

/// Extracted document text and metadata returned by [`extract_file`] and [`extract_bytes`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedDocument {
    /// Display filename (basename when read via [`extract_file`]).
    pub name: String,
    /// Detected document format.
    pub kind: DocumentKind,
    /// Inferred MIME type string.
    pub mime: String,
    /// Extracted UTF-8 text content.
    pub text: String,
    /// Page count when available (for example, PDF documents).
    pub page_count: Option<u32>,
    /// `true` when raster OCR was invoked on the document or any of its pages.
    pub used_ocr: bool,
    /// `true` when `text` was truncated to [`ExtractOptions::max_output_chars`].
    pub truncated: bool,
    /// Non-fatal diagnostics (for example encoding fallback or skipped malformed DOCX parts).
    pub warnings: Vec<String>,
}

/// Reads `path` from disk (checking [`ExtractOptions::max_file_bytes`] before allocating) and
/// extracts its text using the default platform OCR backend (`NativeDocumentOcr` when feature
/// `native` is enabled, otherwise [`NoopOcrBackend`]).
pub fn extract_file(
    path: impl AsRef<Path>,
    opts: &ExtractOptions,
) -> Result<ExtractedDocument, ExtractError> {
    let path = path.as_ref();
    let meta = fs::metadata(path)?;
    let file_len = meta.len();
    if opts.max_file_bytes > 0 && file_len > opts.max_file_bytes {
        return Err(ExtractError::FileTooLarge {
            size_bytes: file_len,
            limit_bytes: opts.max_file_bytes,
        });
    }
    let bytes = fs::read(path)?;
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("document");
    extract_bytes(name, &bytes, opts)
}

/// Extracts text from an in-memory document buffer using the default platform OCR backend
/// (`NativeDocumentOcr` when feature `native` is enabled, otherwise [`NoopOcrBackend`]).
pub fn extract_bytes(
    name: &str,
    bytes: &[u8],
    opts: &ExtractOptions,
) -> Result<ExtractedDocument, ExtractError> {
    #[cfg(feature = "native")]
    {
        let native = NativeDocumentOcr::new();
        extract_bytes_with_ocr(name, bytes, opts, &native)
    }
    #[cfg(not(feature = "native"))]
    {
        let noop = NoopOcrBackend::new();
        extract_bytes_with_ocr(name, bytes, opts, &noop)
    }
}

/// Extracts text from an in-memory document buffer with an explicit [`DocumentOcrBackend`].
pub fn extract_bytes_with_ocr(
    name: &str,
    bytes: &[u8],
    opts: &ExtractOptions,
    ocr: &dyn DocumentOcrBackend,
) -> Result<ExtractedDocument, ExtractError> {
    let size_bytes = bytes.len() as u64;
    if opts.max_file_bytes > 0 && size_bytes > opts.max_file_bytes {
        return Err(ExtractError::FileTooLarge {
            size_bytes,
            limit_bytes: opts.max_file_bytes,
        });
    }

    let kind = detect_kind(name, bytes);
    let mime = detect_mime(kind, name, bytes).to_owned();
    let mut warnings = Vec::new();
    let mut page_count = None;
    let mut used_ocr = false;

    let raw_text = match kind {
        DocumentKind::PlainText | DocumentKind::Markdown => {
            text::normalize_whitespace(&text::decode_text_bytes(bytes, &mut warnings))
        }
        DocumentKind::Html => {
            let decoded = text::decode_text_bytes(bytes, &mut warnings);
            text::extract_html_text(&decoded)
        }
        DocumentKind::Rtf => {
            let decoded = text::decode_text_bytes(bytes, &mut warnings);
            text::extract_rtf_text(&decoded)
        }
        DocumentKind::Docx => docx::extract_docx(bytes, &mut warnings)?,
        DocumentKind::Pdf => {
            extract_pdf_with_fallback(bytes, opts, ocr, &mut page_count, &mut used_ocr, &mut warnings)?
        }
        DocumentKind::Image => {
            if !opts.enable_ocr {
                return Err(ExtractError::UnsupportedFormat(
                    "image text extraction requires ExtractOptions::enable_ocr = true".into(),
                ));
            }
            let res = ocr.ocr_image(bytes, opts)?;
            page_count = res.page_count;
            used_ocr = res.used_ocr;
            warnings.extend(res.warnings);
            text::normalize_whitespace(&res.text)
        }
        DocumentKind::Unknown => {
            return Err(ExtractError::UnsupportedFormat(format!(
                "unrecognized binary or unsupported format for `{name}`"
            )));
        }
    };

    let (final_text, truncated) = text::truncate_chars(raw_text, opts.max_output_chars);
    Ok(ExtractedDocument {
        name: name.to_owned(),
        kind,
        mime,
        text: final_text,
        page_count,
        used_ocr,
        truncated,
        warnings,
    })
}

fn extract_pdf_with_fallback(
    bytes: &[u8],
    opts: &ExtractOptions,
    ocr: &dyn DocumentOcrBackend,
    page_count: &mut Option<u32>,
    used_ocr: &mut bool,
    warnings: &mut Vec<String>,
) -> Result<String, ExtractError> {
    // Always extract embedded PDF text with the single cross-platform Rust reader first.
    let mut doc = pdf::extract_pdf_pages(bytes, warnings)?;
    *page_count = doc.page_count;

    let ocr_targets: Vec<u32> = doc
        .pages
        .iter()
        .filter(|p| p.needs_ocr())
        .map(|p| p.page_index)
        .collect();

    if !ocr_targets.is_empty() && opts.enable_ocr && ocr.is_available() {
        match ocr.ocr_pdf_pages(bytes, &ocr_targets, opts) {
            Ok(recognized) => {
                for (page_idx, ocr_text) in recognized {
                    let trimmed = ocr_text.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    let ocr_non_ws = trimmed.chars().filter(|c| !c.is_whitespace()).count();
                    if let Some(page) = doc.pages.iter_mut().find(|p| p.page_index == page_idx)
                        && (page.unmapped_unreliable || ocr_non_ws > page.non_ws_chars)
                    {
                        page.text = trimmed.to_owned();
                        page.non_ws_chars = ocr_non_ws;
                        page.unmapped_unreliable = false;
                        // Resolved via raster OCR: clear unmapped glyph counts on this page.
                        page.stats.unmapped_glyphs = 0;
                        *used_ocr = true;
                    }
                }
            }
            Err(ExtractError::UnsupportedFormat(_)) => {
                // Backend does not support PDF OCR; proceed with pure-Rust result.
            }
            Err(err) => return Err(err),
        }
    }

    let text = pdf::finalize_pdf_pages(&doc.pages, warnings)?;
    if text.is_empty() {
        if opts.enable_ocr && !ocr.is_available() {
            warnings.push(
                "PDF has no extractable embedded text and no native OCR backend is available"
                    .into(),
            );
        } else if warnings.is_empty() {
            warnings.push(
                "PDF contains no extractable embedded text (image-only or scanned document)".into(),
            );
        }
    }
    Ok(text)
}

#[cfg(doctest)]
#[allow(rustdoc::invalid_codeblock_attributes)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}

    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}

    #[doc = include_str!("../docs/pipelines-and-limits.mdx")]
    mod pipelines_and_limits {}

    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    mod testing_and_platforms {}
}
