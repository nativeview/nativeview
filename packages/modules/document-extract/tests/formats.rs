//! Comprehensive and adversarial tests for `nativeview-document-extract` formats, limits,
//! and pluggable OCR backends.

use std::io::Write;

use flate2::write::{DeflateEncoder, ZlibEncoder};
use flate2::Compression;
use nativeview_document_extract::{
    detect_kind, extract_bytes_with_ocr, extract_file, DocumentKind, ExtractError, ExtractOptions,
    MemoryOcrBackend, NoopOcrBackend, OcrResult,
};

fn build_zip(entries: &[(&str, &[u8], bool)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();

    for &(name, content, deflate) in entries {
        let local_offset = out.len() as u32;
        let (method, payload) = if deflate {
            let mut enc = DeflateEncoder::new(Vec::new(), Compression::default());
            let _ = enc.write_all(content);
            (8u16, enc.finish().unwrap_or_default())
        } else {
            (0u16, content.to_vec())
        };
        let name_bytes = name.as_bytes();

        // Local file header
        out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&(content.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(&payload);

        // Central directory entry
        central.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        central.extend_from_slice(&(content.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&local_offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }

    let cd_offset = out.len() as u32;
    let cd_size = central.len() as u32;
    out.extend_from_slice(&central);

    // End of central directory
    out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

fn build_pdf_with_stream(content: &[u8], flate: bool) -> Vec<u8> {
    let (filter_entry, stream_bytes) = if flate {
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        let _ = enc.write_all(content);
        ("/Filter /FlateDecode ", enc.finish().unwrap_or_default())
    } else {
        ("", content.to_vec())
    };

    let mut pdf = Vec::new();
    pdf.extend_from_slice(b"%PDF-1.4\n");
    let mut offsets = Vec::new();

    let push_obj = |pdf: &mut Vec<u8>, offsets: &mut Vec<usize>, num: usize, body: &[u8]| {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{num} 0 obj\n").as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    };

    push_obj(&mut pdf, &mut offsets, 1, b"<< /Type /Catalog /Pages 2 0 R >>");
    push_obj(&mut pdf, &mut offsets, 2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
    push_obj(
        &mut pdf,
        &mut offsets,
        3,
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>",
    );

    let mut stream_obj = Vec::new();
    stream_obj.extend_from_slice(
        format!("<< {filter_entry}/Length {} >>\nstream\n", stream_bytes.len()).as_bytes(),
    );
    stream_obj.extend_from_slice(&stream_bytes);
    stream_obj.extend_from_slice(b"\nendstream");
    push_obj(&mut pdf, &mut offsets, 4, &stream_obj);
    push_obj(
        &mut pdf,
        &mut offsets,
        5,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
    );

    let xref_offset = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes());
    for off in &offsets {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
            offsets.len() + 1
        )
        .as_bytes(),
    );
    pdf
}

#[test]
fn detects_magic_before_extension() {
    let png_magic = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0, 0];
    assert_eq!(detect_kind("misnamed.txt", &png_magic), DocumentKind::Image);
    assert_eq!(detect_kind("misnamed.txt", b"%PDF-1.7\n"), DocumentKind::Pdf);
    assert_eq!(detect_kind("misnamed.txt", b"{\\rtf1 hello}"), DocumentKind::Rtf);
    assert_eq!(detect_kind("misnamed.txt", b"<!DOCTYPE html><html></html>"), DocumentKind::Html);
    assert_eq!(detect_kind("notes.md", b"# Heading\n"), DocumentKind::Markdown);
    assert_eq!(detect_kind("scan.heic", b"\x00\x00\x00\x18ftypheic\x00\x00"), DocumentKind::Image);
    assert_eq!(detect_kind("blob.bin", &[0x00, 0x01, 0x02, 0x03]), DocumentKind::Unknown);
}

#[test]
fn extracts_utf8_utf16_latin1_empty_and_nul_bytes() {
    let opts = ExtractOptions::default();
    let noop = NoopOcrBackend::new();

    // Empty input
    let empty = extract_bytes_with_ocr("empty.txt", b"", &opts, &noop).expect("empty txt");
    assert_eq!(empty.kind, DocumentKind::PlainText);
    assert_eq!(empty.text, "");

    // UTF-8 with BOM and German umlauts
    let mut utf8_bom = vec![0xEF, 0xBB, 0xBF];
    utf8_bom.extend_from_slice("Mietvertrag § 535 BGB: äöüß".as_bytes());
    let doc = extract_bytes_with_ocr("mietvertrag.txt", &utf8_bom, &opts, &noop).expect("utf8");
    assert_eq!(doc.text, "Mietvertrag § 535 BGB: äöüß");
    assert!(doc.warnings.is_empty());

    // UTF-16LE BOM
    let mut utf16le = vec![0xFF, 0xFE];
    for unit in "§ 433 BGB Kauf".encode_utf16() {
        utf16le.extend_from_slice(&unit.to_le_bytes());
    }
    let doc16 = extract_bytes_with_ocr("kauf.txt", &utf16le, &opts, &noop).expect("utf16le");
    assert_eq!(doc16.text, "§ 433 BGB Kauf");

    // Windows-1252 / Latin-1 bytes: § (0xA7), ä (0xE4), ö (0xF6), ü (0xFC), ß (0xDF), € (0x80)
    let latin1 = [0xA7, b' ', b'4', b'3', b'3', b':', b' ', 0xE4, 0xF6, 0xFC, 0xDF, b' ', 0x80];
    let doc_l1 = extract_bytes_with_ocr("legacy.txt", &latin1, &opts, &noop).expect("latin1");
    assert_eq!(doc_l1.text, "§ 433: äöüß €");
    assert!(!doc_l1.warnings.is_empty());

    // Embedded NUL bytes stripped cleanly
    let with_nul = b"Zeile 1\0Zeile 2";
    let doc_nul = extract_bytes_with_ocr("nul.txt", with_nul, &opts, &noop).expect("nul");
    assert_eq!(doc_nul.text, "Zeile 1Zeile 2");
    assert!(doc_nul.warnings.iter().any(|w| w.contains("NUL")));
}

#[test]
fn extracts_html_and_rtf_with_german_entities_and_escapes() {
    let opts = ExtractOptions::default();
    let noop = NoopOcrBackend::new();

    let html = br#"<!DOCTYPE html>
<html>
  <head><title>Ignored</title><style>body { color: #000; }</style></head>
  <body>
    <!-- hidden comment -->
    <script>alert('x')</script>
    <h1>K&uuml;ndigung &sect; 573 BGB</h1>
    <p>Betrag: 1.500 &euro; &amp; Nebenkosten&#33;</p>
    <ul><li>Frist: 3 Monate</li><li>Gr&uuml;&szlig;e</li></ul>
  </body>
</html>"#;
    let hdoc = extract_bytes_with_ocr("letter.html", html, &opts, &noop).expect("html");
    assert_eq!(hdoc.kind, DocumentKind::Html);
    assert!(hdoc.text.contains("Kündigung § 573 BGB"));
    assert!(hdoc.text.contains("Betrag: 1.500 € & Nebenkosten!"));
    assert!(hdoc.text.contains("- Frist: 3 Monate"));
    assert!(hdoc.text.contains("- Grüße"));
    assert!(!hdoc.text.contains("alert"));
    assert!(!hdoc.text.contains("color:"));
    assert!(!hdoc.text.contains("hidden comment"));

    let page = "<p>&frac12; l Milch&nbsp;&oslash;</p><p>R&D &ääääääää; &unknown; &#x1F600;</p>";
    let page = extract_bytes_with_ocr("page.html", page.as_bytes(), &opts, &noop).expect("html");
    assert_eq!(page.text, "½ l Milch ø\nR&D &ääääääää; &unknown; 😀");

    let rtf = br#"{\rtf1\ansi\deff0 {\fonttbl {\f0 Times New Roman;}} {\*\generator TestApp;}
\par M\u228?ngelr\u252?ge nach \'a7 437 BGB\par Betrag:\tab 250 \'80 \{netto\}}"#;
    let rdoc = extract_bytes_with_ocr("claim.rtf", rtf, &opts, &noop).expect("rtf");
    assert_eq!(rdoc.kind, DocumentKind::Rtf);
    assert!(rdoc.text.contains("Mängelrüge nach § 437 BGB"));
    assert!(rdoc.text.contains("Betrag:\t250 € {netto}"));
    assert!(!rdoc.text.contains("Times New Roman"));
    assert!(!rdoc.text.contains("TestApp"));
}

#[test]
fn extracts_docx_paragraphs_tables_headers_footers_and_german_umlauts() {
    let header_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:p><w:r><w:t>Kanzlei Muster &amp; Partner</w:t></w:r></w:p>
</w:hdr>"#;

    let document_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:body>
    <w:p>
      <w:r><w:t>Kaufvertrag gem. § 433 BGB</w:t><w:br/><w:t>Übergabe der Sache (äöüß)</w:t></w:r>
      <w:del><w:r><w:delText>GELÖSCHTER TEXT</w:delText></w:r></w:del>
    </w:p>
    <w:tbl>
      <w:tr>
        <w:tc><w:p><w:r><w:t>Partei</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>Name</w:t></w:r></w:p></w:tc>
      </w:tr>
      <w:tr>
        <w:tc><w:p><w:r><w:t>Verkäufer</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>Erika Müller</w:t></w:r></w:p></w:tc>
      </w:tr>
    </w:tbl>
  </w:body>
</w:document>"#
        .as_bytes();

    let footer_xml = br#"<?xml version="1.0" encoding="UTF-8"?>
<w:ftr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
  <w:p><w:r><w:t>Seite 1 von 1</w:t></w:r></w:p>
</w:ftr>"#;

    let docx = build_zip(&[
        ("[Content_Types].xml", b"<Types/>", false),
        ("word/header1.xml", header_xml, true),
        ("word/document.xml", document_xml, true),
        ("word/footer1.xml", footer_xml, false),
    ]);

    let opts = ExtractOptions::default();
    let noop = NoopOcrBackend::new();
    let doc = extract_bytes_with_ocr("vertrag.docx", &docx, &opts, &noop).expect("docx");
    assert_eq!(doc.kind, DocumentKind::Docx);
    assert!(doc.text.contains("Kanzlei Muster & Partner"));
    assert!(doc.text.contains("Kaufvertrag gem. § 433 BGB"));
    assert!(doc.text.contains("Übergabe der Sache (äöüß)"));
    assert!(doc.text.contains("Partei\tName"));
    assert!(doc.text.contains("Verkäufer\tErika Müller"));
    assert!(doc.text.contains("Seite 1 von 1"));
    assert!(!doc.text.contains("GELÖSCHTER TEXT"));
}

#[test]
fn rejects_corrupted_docx_and_zip_bomb() {
    let opts = ExtractOptions::default();
    let noop = NoopOcrBackend::new();

    // Corrupted/truncated ZIP with `.docx` extension
    let bad_zip = b"PK\x03\x04truncated-garbage-bytes";
    let err = extract_bytes_with_ocr("broken.docx", bad_zip, &opts, &noop).expect_err("bad zip");
    assert!(matches!(err, ExtractError::MalformedArchive(_)), "got {err:?}");

    // Real zip-bomb: 2 MiB of zeros compresses to ~2 KiB (> 900x ratio, well above 100x cap).
    let huge_zeros = vec![b'A'; 2 * 1024 * 1024];
    let bomb = build_zip(&[("word/document.xml", &huge_zeros, true)]);
    assert!(bomb.len() < 16 * 1024, "bomb should compress tiny");
    let bomb_err = extract_bytes_with_ocr("bomb.docx", &bomb, &opts, &noop).expect_err("zip bomb");
    assert!(matches!(bomb_err, ExtractError::ZipBomb(_)), "got {bomb_err:?}");
}

#[test]
fn extracts_pure_rust_pdf_uncompressed_and_flate() {
    let opts = ExtractOptions::default();
    let noop = NoopOcrBackend::new();

    let stream = b"BT /F1 12 Tf 72 720 Td (Kaufvertrag \\(Entwurf\\)) Tj T* [(Paragraph ) -200 (433 BGB)] TJ ET";
    let pdf_raw = build_pdf_with_stream(stream, false);
    let doc_raw = extract_bytes_with_ocr("raw.pdf", &pdf_raw, &opts, &noop).expect("raw pdf");
    assert_eq!(doc_raw.kind, DocumentKind::Pdf);
    assert_eq!(doc_raw.page_count, Some(1));
    assert!(!doc_raw.used_ocr);
    assert!(doc_raw.text.contains("Kaufvertrag (Entwurf)"));
    assert!(doc_raw.text.contains("Paragraph 433 BGB"));

    let pdf_flate = build_pdf_with_stream(stream, true);
    let doc_flate = extract_bytes_with_ocr("flate.pdf", &pdf_flate, &opts, &noop).expect("flate pdf");
    assert_eq!(doc_flate.page_count, Some(1));
    assert!(doc_flate.text.contains("Kaufvertrag (Entwurf)"));
    assert!(doc_flate.text.contains("Paragraph 433 BGB"));

    // Malformed PDF
    let err = extract_bytes_with_ocr("bad.pdf", b"not a pdf at all", &opts, &noop)
        .expect_err("malformed pdf");
    assert!(matches!(err, ExtractError::MalformedDocument(_)), "got {err:?}");
}

#[test]
fn enforces_file_size_cap_truncation_and_memory_ocr_backend() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file_path = dir.path().join("oversized.txt");
    std::fs::write(&file_path, "äöüß§".repeat(200)).expect("write");

    let small_cap = ExtractOptions {
        max_file_bytes: 64,
        ..ExtractOptions::default()
    };
    let err = extract_file(&file_path, &small_cap).expect_err("too large");
    assert!(matches!(err, ExtractError::FileTooLarge { limit_bytes: 64, .. }));

    let trunc_opts = ExtractOptions {
        max_output_chars: 7,
        ..ExtractOptions::default()
    };
    let doc = extract_file(&file_path, &trunc_opts).expect("truncated");
    assert!(doc.truncated);
    assert_eq!(doc.text.chars().count(), 7);
    assert_eq!(doc.text, "äöüß§äö");

    // MemoryOcrBackend for image OCR & language forwarding
    let mem_ocr = MemoryOcrBackend::new();
    mem_ocr.set_image_result(Ok(OcrResult {
        text: "Rechnung Nr. 42".into(),
        page_count: None,
        used_ocr: true,
        warnings: Vec::new(),
    }));
    let png_magic = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0x00];
    let img_opts = ExtractOptions {
        ocr_languages: vec!["de-DE".into()],
        enable_ocr: true,
        ..ExtractOptions::default()
    };
    let img_doc = extract_bytes_with_ocr("scan.png", &png_magic, &img_opts, &mem_ocr).expect("ocr");
    assert_eq!(img_doc.kind, DocumentKind::Image);
    assert_eq!(img_doc.mime, "image/png");
    assert!(img_doc.used_ocr);
    assert_eq!(img_doc.text, "Rechnung Nr. 42");
    assert_eq!(mem_ocr.image_calls(), 1);
    assert_eq!(mem_ocr.last_languages(), vec!["de-DE".to_owned()]);

    // Disabling OCR rejects image cleanly
    let no_ocr = ExtractOptions {
        enable_ocr: false,
        ..ExtractOptions::default()
    };
    let dis_err = extract_bytes_with_ocr("scan.png", &png_magic, &no_ocr, &mem_ocr)
        .expect_err("ocr disabled");
    assert!(matches!(dis_err, ExtractError::UnsupportedFormat(_)));
}
