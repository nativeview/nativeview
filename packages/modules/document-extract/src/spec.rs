//! Declarative Hybrid FFI specification for `nativeview-document-extract`.
//!
//! Stateless document format detection and bounded UTF-8 text extraction (PDF, DOCX, HTML,
//! RTF, Markdown, plain text, and optional platform OCR) shared across Rust, C++20, Swift 6,
//! Kotlin, Dart, and TypeScript via a single Rust implementation.

#![allow(missing_docs)]

#[nativeview_hybrid_macros::nativeview_hybrid_spec(namespace = "document_extract")]
pub mod ffi {
    /// Detected logical document format.
    #[nv_hybrid_enum]
    pub enum DocumentKind {
        /// Plain text, CSV, TSV, JSON, EML, or other unformatted text files.
        PlainText = 0,
        /// Markdown document (`.md`, `.markdown`, `.mdx`).
        Markdown = 1,
        /// HTML document (`.html`, `.htm`, `.xhtml`).
        Html = 2,
        /// Rich Text Format (`.rtf`).
        Rtf = 3,
        /// Portable Document Format (`.pdf`).
        Pdf = 4,
        /// Office Open XML Word document (`.docx`).
        Docx = 5,
        /// Raster image suitable for OCR (PNG, JPEG, TIFF, HEIC, BMP, WebP, GIF).
        Image = 6,
        /// Unrecognized binary or unsupported format.
        Unknown = 7,
    }

    /// Extraction and OCR safety limits passed to extraction methods.
    #[nv_hybrid_struct]
    pub struct ExtractOptions {
        /// Maximum accepted input size in bytes. Set to `0` to disable the byte limit.
        pub max_file_bytes: u64,
        /// Maximum extracted output length in Unicode scalar values. Set to `0` to disable truncation.
        pub max_output_chars: u32,
        /// Preferred BCP-47 OCR language tags in priority order (for example `["en-US", "de-DE"]`).
        pub ocr_languages: Vec<String>,
        /// Whether raster OCR is enabled for scanned PDF pages and image files.
        pub enable_ocr: bool,
    }

    /// Extracted UTF-8 document text alongside detected format metadata and diagnostics.
    #[nv_hybrid_struct]
    pub struct ExtractedDocument {
        /// Display filename or basename of the extracted document.
        pub name: String,
        /// Detected document format.
        pub kind: DocumentKind,
        /// Inferred MIME type string.
        pub mime: String,
        /// Normalized extracted UTF-8 text content.
        pub text: String,
        /// Page count when available (for example, PDF documents).
        pub page_count: Option<u32>,
        /// True when raster OCR was invoked on the document or any of its pages.
        pub used_ocr: bool,
        /// True when extracted text was truncated to `max_output_chars`.
        pub truncated: bool,
        /// Non-fatal diagnostics recorded during extraction (such as encoding fallbacks).
        pub warnings: Vec<String>,
    }

    /// Stateless document format detection and bounded UTF-8 text extraction service.
    #[nv_hybrid_module(
        name = "DocumentExtract",
        binding = "direct",
        impl = "rust",
        stateless = true
    )]
    pub trait DocumentExtractSpec {
        /// Detects the document format from magic bytes first, falling back to filename extension
        /// and text heuristics.
        fn detect_kind(name: String, bytes: Vec<u8>) -> DocumentKind;

        /// Infers a best-effort MIME type from the detected kind, filename extension, and magic bytes.
        fn detect_mime(kind: DocumentKind, name: String, bytes: Vec<u8>) -> String;

        /// Synchronously extracts normalized UTF-8 text and metadata from an in-memory document buffer.
        fn extract_bytes(
            name: String,
            bytes: Vec<u8>,
            opts: ExtractOptions,
        ) -> Result<ExtractedDocument, NvModStatus>;

        /// Asynchronously extracts normalized UTF-8 text and metadata from an in-memory document
        /// buffer off the caller thread (with cancellation support).
        async fn extract_bytes_async(
            name: String,
            bytes: Vec<u8>,
            opts: ExtractOptions,
        ) -> Result<ExtractedDocument, NvModStatus>;

        /// Asynchronously reads a document from disk (enforcing `max_file_bytes` before loading)
        /// and extracts normalized UTF-8 text off the caller thread. Returns unsupported in browser
        /// WebAssembly environments without local filesystem access.
        async fn extract_file_async(
            path: String,
            opts: ExtractOptions,
        ) -> Result<ExtractedDocument, NvModStatus>;
    }
}

pub use ffi::*;
