# `nativeview-document-extract`

Cross-platform document text extraction and OS-native OCR capability module (`packages/modules/document-extract`).

## Supported Formats

- **Plain text & structured text**: `.txt`, `.md`, `.csv`, `.tsv`, `.json`, `.eml` (UTF-8, UTF-8/UTF-16 BOM, Windows-1252 / Latin-1 fallback).
- **HTML & RTF**: tag/script/style stripping with entity decoding (HTML) and control-word/hex/Unicode decoding (RTF).
- **DOCX**: pure-Rust bounded ZIP + XML extraction (`word/header*.xml`, `word/document.xml`, `word/footer*.xml`, paragraphs, tables, line breaks) with zip-bomb ratio and size limits.
- **PDF**:
  - On Apple (macOS/iOS, feature `native`): `PDFKit` per-page embedded text extraction with automatic `Vision` (`VNRecognizeTextRequest`) OCR fallback on scanned pages.
  - On non-Apple targets or without `native`: pure-Rust PDF embedded text extractor (uncompressed and FlateDecode streams, `ToUnicode` CMap, UTF-16BE, WinAnsi) plus pluggable `DocumentOcrBackend`.
- **Images** (PNG, JPEG, TIFF, HEIC, BMP, WebP): `Vision` OCR on Apple (`native`), or any custom `DocumentOcrBackend` (such as `MemoryOcrBackend` in tests).

## Key Public API

- `DocumentKind`, `ExtractOptions`, `ExtractedDocument`, `ExtractError`
- `extract_file`, `extract_bytes`, `extract_bytes_with_ocr`
- `DocumentOcrBackend`, `OcrResult`, `MemoryOcrBackend`, `NoopOcrBackend`, `NativeDocumentOcr` (behind feature `native`)

```rust
use nativeview_document_extract::{extract_bytes, DocumentKind, ExtractOptions};

let doc = extract_bytes("notice.html", b"<p>K&uuml;ndigung &sect; 573 BGB</p>", &ExtractOptions::default())?;
assert_eq!(doc.kind, DocumentKind::Html);
assert!(doc.text.contains("Kündigung § 573 BGB"));
# Ok::<(), nativeview_document_extract::ExtractError>(())
```

## Verification

```bash
cargo test -p nativeview-document-extract --features native
```
