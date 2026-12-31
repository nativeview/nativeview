<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-document-extract`

[![crates.io](https://img.shields.io/crates/v/nativeview-document-extract.svg)](https://crates.io/crates/nativeview-document-extract)
[![docs.rs](https://docs.rs/nativeview-document-extract/badge.svg)](https://docs.rs/nativeview-document-extract)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs/modules/document-extract) · [API Reference](https://docs.rs/nativeview-document-extract) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/document-extract)

Cross-platform document text extraction (PDF, DOCX, HTML, RTF, Markdown, plain text) and
pluggable OCR with bounded decompression and output limits.

# Quickstart

```rust
use nativeview_document_extract::{extract_bytes, DocumentKind, ExtractError, ExtractOptions};

fn main() -> Result<(), ExtractError> {
    let html = b"<p>Lease notice: 1,500 &euro; &amp; utilities.</p>";
    let doc = extract_bytes("notice.html", html, &ExtractOptions::default())?;

    assert_eq!(doc.kind, DocumentKind::Html);
    assert!(doc.text.contains("1,500 € & utilities."));
    Ok(())
}
```

# Platforms & Features

- **Default (pure Rust, all targets including `wasm32`)**: plain text, Markdown, HTML, RTF,
  DOCX (bounded ZIP + XML), and embedded-text PDFs (single reader shared across all platforms).
- **Feature `native` (macOS 10.15+ / iOS 13.0+)**: adds `NativeDocumentOcr` backed by Apple
  `Vision` (`VNRecognizeTextRequest`) for scanned/unreadable PDF pages and raster images. Leave
  disabled on `wasm32` and hot-reloadable app dylibs.
- **Custom & headless OCR**: implement [`DocumentOcrBackend`](https://docs.rs/nativeview-document-extract/latest/nativeview_document_extract/?search=DocumentOcrBackend) or use [`MemoryOcrBackend`](https://docs.rs/nativeview-document-extract/latest/nativeview_document_extract/?search=MemoryOcrBackend) and
  [`NoopOcrBackend`](https://docs.rs/nativeview-document-extract/latest/nativeview_document_extract/?search=NoopOcrBackend) with [`extract_bytes_with_ocr`](https://docs.rs/nativeview-document-extract/latest/nativeview_document_extract/?search=extract_bytes_with_ocr).

See the guides in `docs/` (`index.mdx`, `getting-started.mdx`, `pipelines-and-limits.mdx`,
`testing-and-platforms.mdx`) for format pipelines, safety limits, and UI recipes.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
