<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-document-extract`

[![Workspace Module](https://img.shields.io/badge/nativeview-capability%20module-2563eb.svg)](https://nativeview.org/docs/modules)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Standalone opt-in capability module for **[Native View Engine](https://nativeview.org)**.

[Module Docs](https://nativeview.org/docs/modules/document-extract) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/modules/document-extract)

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
  DOCX (bounded ZIP + XML), and embedded-text PDFs.
- **Feature `native` (macOS 10.15+ / iOS 13.0+)**: adds `NativeDocumentOcr` backed by Apple
  `PDFKit` and `Vision` (`VNRecognizeTextRequest`) for scanned PDFs and raster images. Leave
  disabled on `wasm32` and hot-reloadable app dylibs.
- **Custom & headless OCR**: implement `DocumentOcrBackend` or use `MemoryOcrBackend` and
  `NoopOcrBackend` with `extract_bytes_with_ocr`.

See the guides in `docs/` (`index.mdx`, `getting-started.mdx`, `pipelines-and-limits.mdx`,
`testing-and-platforms.mdx`) for format pipelines, safety limits, and UI recipes.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
