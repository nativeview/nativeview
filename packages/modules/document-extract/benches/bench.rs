//! Criterion micro-benchmark for pure-Rust extraction paths in `nativeview-document-extract`.

#[cfg(target_arch = "wasm32")]
fn main() {}

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::hint::black_box;
    use std::io::Write;

    use criterion::{criterion_group, Criterion};
    use flate2::write::DeflateEncoder;
    use flate2::Compression;
    use nativeview_document_extract::{extract_bytes_with_ocr, ExtractOptions, NoopOcrBackend};

    fn build_minimal_docx() -> Vec<u8> {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p><w:r><w:t>Kaufvertrag nach § 433 BGB über eine Sache.</w:t></w:r></w:p>
    <w:tbl><w:tr><w:tc><w:p><w:r><w:t>Käufer</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>Max Mustermann</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
  </w:body>
</w:document>"#
            .as_bytes();

        let name = b"word/document.xml";
        let mut enc = DeflateEncoder::new(Vec::new(), Compression::fast());
        let _ = enc.write_all(xml);
        let compressed = enc.finish().unwrap_or_default();

        let mut buf = Vec::new();
        // Local file header
        buf.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        buf.extend_from_slice(&20u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&8u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(xml.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(name.len() as u16).to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(name);
        buf.extend_from_slice(&compressed);

        let cd_offset = buf.len() as u32;
        // Central directory header
        buf.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        buf.extend_from_slice(&20u16.to_le_bytes());
        buf.extend_from_slice(&20u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&8u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&(compressed.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(xml.len() as u32).to_le_bytes());
        buf.extend_from_slice(&(name.len() as u16).to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(&0u32.to_le_bytes());
        buf.extend_from_slice(name);

        let cd_size = (buf.len() as u32) - cd_offset;
        // EOCD
        buf.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&1u16.to_le_bytes());
        buf.extend_from_slice(&cd_size.to_le_bytes());
        buf.extend_from_slice(&cd_offset.to_le_bytes());
        buf.extend_from_slice(&0u16.to_le_bytes());
        buf
    }

    fn bench_document_extract(c: &mut Criterion) {
        let opts = ExtractOptions::default();
        let noop = NoopOcrBackend::new();
        let html = b"<!DOCTYPE html><html><head><style>p{color:red}</style></head><body><h1>Vertrag &sect; 433 BGB</h1><p>K&auml;ufer und Verk&auml;ufer vereinbaren 1.200 &euro;.</p></body></html>";
        let rtf = br#"{\rtf1\ansi {\fonttbl {\f0 Arial;}} \par M\u228?ngelr\u252?ge nach \'a7 437 BGB.}"#;
        let docx = build_minimal_docx();

        let mut g = c.benchmark_group("document_extract");
        g.bench_function("html", |b| {
            b.iter(|| {
                black_box(
                    extract_bytes_with_ocr(
                        black_box("contract.html"),
                        black_box(html),
                        &opts,
                        &noop,
                    )
                    .ok(),
                )
            });
        });
        g.bench_function("rtf", |b| {
            b.iter(|| {
                black_box(
                    extract_bytes_with_ocr(black_box("notice.rtf"), black_box(rtf), &opts, &noop)
                        .ok(),
                )
            });
        });
        g.bench_function("docx", |b| {
            b.iter(|| {
                black_box(
                    extract_bytes_with_ocr(
                        black_box("contract.docx"),
                        black_box(&docx),
                        &opts,
                        &noop,
                    )
                    .ok(),
                )
            });
        });
        g.finish();
    }

    criterion_group!(benches, bench_document_extract);
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {
    native::benches();
    criterion::Criterion::default()
        .configure_from_args()
        .final_summary();
}
