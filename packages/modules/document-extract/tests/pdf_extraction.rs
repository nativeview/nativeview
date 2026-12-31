//! Comprehensive pure-Rust PDF text extraction tests covering encodings, German/European
//! punctuation, ligatures, hyphenation, multi-column reading order, footnotes, running headers,
//! Form XObjects, `/ActualText`, `/ASCII85Decode`, unmapped-font rejection, encrypted PDFs,
//! corrupted PDFs, image-only PDFs, and decompression-bomb protection.

use std::io::Write;

use flate2::Compression;
use flate2::write::ZlibEncoder;
use nativeview_abi::NvModStatus;
use nativeview_document_extract::{
    DocumentKind, ExtractError, ExtractOptions, NoopOcrBackend, extract_bytes_with_ocr,
    extract_error_to_status,
};

struct PdfBuilder {
    objects: Vec<Vec<u8>>,
}

impl PdfBuilder {
    fn new() -> Self {
        Self {
            objects: Vec::new(),
        }
    }

    fn add_obj(&mut self, body: impl Into<Vec<u8>>) -> usize {
        self.objects.push(body.into());
        self.objects.len()
    }

    fn add_stream(&mut self, extra_dict: &str, data: &[u8]) -> usize {
        let mut body = Vec::new();
        let space = if extra_dict.is_empty() { "" } else { " " };
        body.extend_from_slice(
            format!("<< {extra_dict}{space}/Length {} >>\nstream\n", data.len()).as_bytes(),
        );
        body.extend_from_slice(data);
        body.extend_from_slice(b"\nendstream");
        self.add_obj(body)
    }

    fn finish(self, root_id: usize, extra_trailer: &str) -> Vec<u8> {
        let mut pdf = Vec::new();
        pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
        let mut offsets = Vec::with_capacity(self.objects.len());
        for (idx, body) in self.objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend_from_slice(format!("{} 0 obj\n", idx + 1).as_bytes());
            pdf.extend_from_slice(body);
            pdf.extend_from_slice(b"\nendobj\n");
        }
        let xref_offset = pdf.len();
        pdf.extend_from_slice(
            format!("xref\n0 {}\n0000000000 65535 f \n", self.objects.len() + 1).as_bytes(),
        );
        for off in &offsets {
            pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        let sep = if extra_trailer.is_empty() { "" } else { " " };
        pdf.extend_from_slice(
            format!(
                "trailer\n<< /Size {} /Root {root_id} 0 R{sep}{extra_trailer} >>\nstartxref\n{xref_offset}\n%%EOF\n",
                self.objects.len() + 1
            )
            .as_bytes(),
        );
        pdf
    }
}

fn build_single_page_pdf(font_dict: &[u8], content: &[u8]) -> Vec<u8> {
    let mut b = PdfBuilder::new();
    let content_id = b.add_stream("", content);
    let font_id = b.add_obj(font_dict.to_vec());
    let page_id = b.add_obj(
        format!(
            "<< /Type /Page /Parent 4 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 {font_id} 0 R >> >> /Contents {content_id} 0 R >>"
        )
        .into_bytes(),
    );
    let pages_id = b.add_obj(
        format!("<< /Type /Pages /Kids [{page_id} 0 R] /Count 1 >>").into_bytes(),
    );
    let catalog_id = b.add_obj(format!("<< /Type /Catalog /Pages {pages_id} 0 R >>").into_bytes());
    b.finish(catalog_id, "")
}

fn build_tounicode_font_pdf(bfchar_entries: &str, content: &[u8]) -> Vec<u8> {
    let cmap = format!(
        "/CIDInit /ProcSet findresource begin\n\
         12 dict begin\n\
         begincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n\
         /CMapName /Adobe-Identity-UCS def\n\
         /CMapType 2 def\n\
         1 begincodespacerange\n\
         <00> <FF>\n\
         endcodespacerange\n\
         {bfchar_entries}\n\
         endcmap\n\
         CMapName currentdict /CMap defineresource pop\n\
         end\n\
         end\n"
    );
    let mut b = PdfBuilder::new();
    let cmap_id = b.add_stream("", cmap.as_bytes());
    let content_id = b.add_stream("", content);
    let font_id = b.add_obj(
        format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding /ToUnicode {cmap_id} 0 R >>"
        )
        .into_bytes(),
    );
    let page_id = b.add_obj(
        format!(
            "<< /Type /Page /Parent 5 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 {font_id} 0 R >> >> /Contents {content_id} 0 R >>"
        )
        .into_bytes(),
    );
    let pages_id = b.add_obj(
        format!("<< /Type /Pages /Kids [{page_id} 0 R] /Count 1 >>").into_bytes(),
    );
    let catalog_id = b.add_obj(format!("<< /Type /Catalog /Pages {pages_id} 0 R >>").into_bytes());
    b.finish(catalog_id, "")
}

fn extract_pure(name: &str, bytes: &[u8]) -> Result<nativeview_document_extract::ExtractedDocument, ExtractError> {
    let opts = ExtractOptions {
        enable_ocr: false,
        ..ExtractOptions::default()
    };
    extract_bytes_with_ocr(name, bytes, &opts, &NoopOcrBackend::new())
}

fn encode_ascii85(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    for chunk in data.chunks(4) {
        if chunk.len() == 4 && chunk == [0, 0, 0, 0] {
            out.push(b'z');
            continue;
        }
        let mut padded = [0u8; 4];
        padded[..chunk.len()].copy_from_slice(chunk);
        let mut val = u32::from_be_bytes(padded);
        let mut digits = [0u8; 5];
        for i in (0..5).rev() {
            digits[i] = (val % 85) as u8 + b'!';
            val /= 85;
        }
        out.extend_from_slice(&digits[..chunk.len() + 1]);
    }
    out.extend_from_slice(b"~>");
    out
}

#[test]
fn extracts_umlauts_from_winansi_macroman_and_tounicode_pdfs() {
    // 1. WinAnsiEncoding: Ä(0xC4) Ö(0xD6) Ü(0xDC) ä(0xE4) ö(0xF6) ü(0xFC)
    let winansi = build_single_page_pdf(
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        b"BT /F1 12 Tf 72 720 Td <C4D6DCE4F6FC> Tj ET",
    );
    let doc = extract_pure("umlauts_winansi.pdf", &winansi).expect("winansi umlauts");
    assert_eq!(doc.text, "ÄÖÜäöü");

    // 2. MacRomanEncoding: Ä(0x80) Ö(0x85) Ü(0x86) ä(0x8A) ö(0x9A) ü(0x9F)
    let macroman = build_single_page_pdf(
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /MacRomanEncoding >>",
        b"BT /F1 12 Tf 72 720 Td <4D8A727A209F626572208566666E756E67> Tj ET",
    );
    let doc_mac = extract_pure("umlauts_macroman.pdf", &macroman).expect("macroman umlauts");
    assert_eq!(doc_mac.text, "März über Öffnung");

    // 3. Custom ToUnicode CMap overriding arbitrary character codes
    let tounicode = build_tounicode_font_pdf(
        "3 beginbfchar\n<01> <00E4>\n<02> <00F6>\n<03> <00FC>\nendbfchar",
        b"BT /F1 12 Tf 72 720 Td <010203> Tj ET",
    );
    let doc_tu = extract_pure("umlauts_tounicode.pdf", &tounicode).expect("tounicode umlauts");
    assert_eq!(doc_tu.text, "äöü");
}

#[test]
fn extracts_eszett_sharp_s() {
    // WinAnsi 0xDF = ß; MacRoman 0xA7 = ß
    let winansi = build_single_page_pdf(
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        b"BT /F1 12 Tf 72 720 Td (Stra\\337e und Ma\\337nahme) Tj ET",
    );
    let doc = extract_pure("eszett_win.pdf", &winansi).expect("winansi eszett");
    assert_eq!(doc.text, "Straße und Maßnahme");

    let macroman = build_single_page_pdf(
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /MacRomanEncoding >>",
        b"BT /F1 12 Tf 72 720 Td <67729A6173204D61A7> Tj ET",
    );
    let doc_mac = extract_pure("eszett_mac.pdf", &macroman).expect("macroman eszett");
    assert_eq!(doc_mac.text, "gröas Maß");
}

#[test]
fn extracts_euro_sign() {
    // 1. WinAnsiEncoding: 0x80 = €
    let winansi = build_single_page_pdf(
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        b"BT /F1 12 Tf 72 720 Td (14.500 \\200) Tj ET",
    );
    let doc = extract_pure("euro_win.pdf", &winansi).expect("winansi euro");
    assert_eq!(doc.text, "14.500 €");

    // 2. Custom /Differences mapping code 0x21 to /Euro (the exact pattern where naive readers
    //    mistakenly output '!' instead of '€').
    let diff = build_single_page_pdf(
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding << /Type /Encoding /BaseEncoding /WinAnsiEncoding /Differences [33 /Euro] >> >>",
        b"BT /F1 12 Tf 72 720 Td (Summe: 14.500 !) Tj ET",
    );
    let doc_diff = extract_pure("euro_diff.pdf", &diff).expect("differences euro");
    assert_eq!(doc_diff.text, "Summe: 14.500 €");

    // 3. ToUnicode mapping to U+20AC
    let tu = build_tounicode_font_pdf(
        "1 beginbfchar\n<21> <20AC>\nendbfchar",
        b"BT /F1 12 Tf 72 720 Td (250 ) Tj <21> Tj ET",
    );
    let doc_tu = extract_pure("euro_tu.pdf", &tu).expect("tounicode euro");
    assert_eq!(doc_tu.text, "250 €");
}

#[test]
fn extracts_section_sign_paragraph() {
    // WinAnsi 0xA7 = §; MacRoman 0xA4 = §
    let winansi = build_single_page_pdf(
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        b"BT /F1 12 Tf 72 720 Td (\\247 12 Abs. 1 und \\247\\247 14-16) Tj ET",
    );
    let doc = extract_pure("section_win.pdf", &winansi).expect("winansi section");
    assert_eq!(doc.text, "§ 12 Abs. 1 und §§ 14-16");

    let macroman = build_single_page_pdf(
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /MacRomanEncoding >>",
        b"BT /F1 12 Tf 72 720 Td <A420343333> Tj ET",
    );
    let doc_mac = extract_pure("section_mac.pdf", &macroman).expect("macroman section");
    assert_eq!(doc_mac.text, "§ 433");
}

#[test]
fn extracts_typographic_quotation_marks() {
    // WinAnsi: 0x84 = „, 0x93 = “, 0x82 = ‚, 0x91 = ‘, 0xAB = «, 0xBB = »
    let pdf = build_single_page_pdf(
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        b"BT /F1 12 Tf 72 720 Td <8448616C6C6F93208257656C749120AB5A69746174BB> Tj ET",
    );
    let doc = extract_pure("quotes.pdf", &pdf).expect("quotes");
    assert_eq!(doc.text, "„Hallo“ ‚Welt‘ «Zitat»");
}

#[test]
fn rejoins_line_end_hyphens_and_preserves_compounds() {
    let content = b"BT /F1 12 Tf 14 TL 72 720 Td \
        (Die vereinbarte Liefer-) Tj T* \
        (frist beginnt morgen.) Tj T* \
        (Ein Kauf-) Tj T* \
        (und Werkvertrag gilt.) Tj T* \
        (Der Vor-) Tj T* \
        (Ort-Service hilft.) Tj ET";
    let pdf = build_single_page_pdf(
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        content,
    );
    let doc = extract_pure("hyphens.pdf", &pdf).expect("hyphens");
    assert!(
        doc.text.contains("Lieferfrist beginnt morgen."),
        "expected line-end hyphenated word to rejoin, got: {:?}",
        doc.text
    );
    assert!(
        doc.text.contains("Kauf-\nund Werkvertrag"),
        "expected German suspended compound to keep hyphen, got: {:?}",
        doc.text
    );
    assert!(
        doc.text.contains("Vor-\nOrt-Service"),
        "expected uppercase compound to keep hyphen, got: {:?}",
        doc.text
    );
}

#[test]
fn reads_two_column_layout_in_column_order() {
    // Full-width title at y=740, followed by two columns (left x=60..240, right x=320..520)
    // emitted in interleaved row order inside the PDF content stream.
    let content = b"BT /F1 14 Tf 140 740 Td (Jahresbericht Gesamttitel Ueber Beide Spalten) Tj ET\n\
        BT /F1 10 Tf \
        1 0 0 1 60 700 Tm (Linke Spalte Zeile eins.) Tj \
        1 0 0 1 320 700 Tm (Rechte Spalte Zeile eins.) Tj \
        1 0 0 1 60 686 Tm (Linke Spalte Zeile zwei.) Tj \
        1 0 0 1 320 686 Tm (Rechte Spalte Zeile zwei.) Tj \
        1 0 0 1 60 672 Tm (Linke Spalte Zeile drei.) Tj \
        1 0 0 1 320 672 Tm (Rechte Spalte Zeile drei.) Tj \
        1 0 0 1 60 658 Tm (Linke Spalte Zeile vier.) Tj \
        1 0 0 1 320 658 Tm (Rechte Spalte Zeile vier.) Tj ET";
    let pdf = build_single_page_pdf(
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        content,
    );
    let doc = extract_pure("two_columns.pdf", &pdf).expect("two columns");

    let pos_title = doc.text.find("Jahresbericht").expect("title");
    let pos_l1 = doc.text.find("Linke Spalte Zeile eins.").expect("L1");
    let pos_l4 = doc.text.find("Linke Spalte Zeile vier.").expect("L4");
    let pos_r1 = doc.text.find("Rechte Spalte Zeile eins.").expect("R1");
    let pos_r4 = doc.text.find("Rechte Spalte Zeile vier.").expect("R4");

    assert!(
        pos_title < pos_l1 && pos_l1 < pos_l4 && pos_l4 < pos_r1 && pos_r1 < pos_r4,
        "expected title -> full left column -> full right column, got:\n{}",
        doc.text
    );
}

#[test]
fn extracts_footnotes_with_superscript_markers() {
    let content = b"BT \
        /F1 12 Tf 1 0 0 1 72 700 Tm (Der Anspruch besteht sofort.) Tj \
        /F1 7 Tf 1 0 0 1 226 704 Tm (1) Tj \
        /F1 9 Tf 1 0 0 1 72 90 Tm (1 Siehe Erlaeuterung im Anhang.) Tj \
        ET";
    let pdf = build_single_page_pdf(
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
        content,
    );
    let doc = extract_pure("footnotes.pdf", &pdf).expect("footnotes");
    let body_pos = doc
        .text
        .find("Der Anspruch besteht sofort.")
        .expect("body text");
    let fn_pos = doc
        .text
        .find("1 Siehe Erlaeuterung im Anhang.")
        .expect("footnote text");
    assert!(body_pos < fn_pos, "body should precede footnote:\n{}", doc.text);
}

#[test]
fn extracts_running_headers_across_pages() {
    let mut b = PdfBuilder::new();
    let font_id = b.add_obj(
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_vec(),
    );
    let c1 = b.add_stream(
        "",
        b"BT /F1 9 Tf 72 760 Td (Kopfzeile - Bericht Seite 1) Tj /F1 12 Tf 0 -40 Td (Erster Abschnitt.) Tj ET",
    );
    let c2 = b.add_stream(
        "",
        b"BT /F1 9 Tf 72 760 Td (Kopfzeile - Bericht Seite 2) Tj /F1 12 Tf 0 -40 Td (Zweiter Abschnitt.) Tj ET",
    );
    let p1 = b.add_obj(
        format!(
            "<< /Type /Page /Parent 6 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 {font_id} 0 R >> >> /Contents {c1} 0 R >>"
        )
        .into_bytes(),
    );
    let p2 = b.add_obj(
        format!(
            "<< /Type /Page /Parent 6 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 {font_id} 0 R >> >> /Contents {c2} 0 R >>"
        )
        .into_bytes(),
    );
    let pages = b.add_obj(
        format!("<< /Type /Pages /Kids [{p1} 0 R {p2} 0 R] /Count 2 >>").into_bytes(),
    );
    let catalog = b.add_obj(format!("<< /Type /Catalog /Pages {pages} 0 R >>").into_bytes());
    let pdf = b.finish(catalog, "");

    let doc = extract_pure("headers.pdf", &pdf).expect("headers");
    assert_eq!(doc.page_count, Some(2));
    let h1 = doc.text.find("Kopfzeile - Bericht Seite 1").expect("h1");
    let b1 = doc.text.find("Erster Abschnitt.").expect("b1");
    let h2 = doc.text.find("Kopfzeile - Bericht Seite 2").expect("h2");
    let b2 = doc.text.find("Zweiter Abschnitt.").expect("b2");
    assert!(h1 < b1 && b1 < h2 && h2 < b2, "unexpected order:\n{}", doc.text);
}

#[test]
fn rejects_corrupted_pdf_without_panicking() {
    for (name, bytes) in [
        ("empty.pdf", b"".as_slice()),
        ("not_pdf.pdf", b"plain garbage bytes without header"),
        ("truncated.pdf", b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog"),
        (
            "broken_xref.pdf",
            b"%PDF-1.4\n1 0 obj\n<< /Broken >>\nendobj\nstartxref\n999999\n%%EOF\n",
        ),
    ] {
        let err = extract_pure(name, bytes).expect_err(name);
        assert!(
            matches!(err, ExtractError::MalformedDocument(_)),
            "{name}: expected MalformedDocument, got {err:?}"
        );
    }
}

#[test]
fn rejects_password_encrypted_pdf_cleanly() {
    // Minimal PDF with a Standard V=2 R=3 128-bit encryption dictionary and non-empty password
    // digests, so opening with the empty password fails decryption cleanly.
    let mut b = PdfBuilder::new();
    let content_id = b.add_stream("", b"BT /F1 12 Tf 72 720 Td (Secret) Tj ET");
    let font_id = b.add_obj(
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>"
            .to_vec(),
    );
    let page_id = b.add_obj(
        format!(
            "<< /Type /Page /Parent 4 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 {font_id} 0 R >> >> /Contents {content_id} 0 R >>"
        )
        .into_bytes(),
    );
    let pages_id = b.add_obj(
        format!("<< /Type /Pages /Kids [{page_id} 0 R] /Count 1 >>").into_bytes(),
    );
    let catalog_id = b.add_obj(format!("<< /Type /Catalog /Pages {pages_id} 0 R >>").into_bytes());
    let encrypt_id = b.add_obj(
        b"<< /Filter /Standard /V 2 /R 3 /Length 128 /P -4 /O <0102030405060708090A0B0C0D0E0F101112131415161718191A1B1C1D1E1F20> /U <2122232425262728292A2B2C2D2E2F303132333435363738393A3B3C3D3E3F40> >>"
            .to_vec(),
    );
    let pdf = b.finish(
        catalog_id,
        &format!(
            "/Encrypt {encrypt_id} 0 R /ID [<00112233445566778899AABBCCDDEEFF> <00112233445566778899AABBCCDDEEFF>]"
        ),
    );

    let err = extract_pure("encrypted.pdf", &pdf).expect_err("encrypted pdf");
    assert!(
        matches!(err, ExtractError::EncryptedDocument(_)),
        "expected EncryptedDocument, got {err:?}"
    );
    assert_eq!(extract_error_to_status(&err), NvModStatus::PermissionDenied);
}

#[test]
fn handles_image_only_pdf_with_warning_and_no_crash() {
    let mut b = PdfBuilder::new();
    let img_id = b.add_stream(
        "/Type /XObject /Subtype /Image /Width 2 /Height 2 /ColorSpace /DeviceGray /BitsPerComponent 8",
        &[255, 0, 0, 255],
    );
    let content_id = b.add_stream("", b"q 100 0 0 100 0 0 cm /Im0 Do Q");
    let page_id = b.add_obj(
        format!(
            "<< /Type /Page /Parent 4 0 R /MediaBox [0 0 612 792] /Resources << /XObject << /Im0 {img_id} 0 R >> >> /Contents {content_id} 0 R >>"
        )
        .into_bytes(),
    );
    let pages_id = b.add_obj(
        format!("<< /Type /Pages /Kids [{page_id} 0 R] /Count 1 >>").into_bytes(),
    );
    let catalog_id = b.add_obj(format!("<< /Type /Catalog /Pages {pages_id} 0 R >>").into_bytes());
    let pdf = b.finish(catalog_id, "");

    let doc_no_ocr = extract_pure("scan.pdf", &pdf).expect("image-only pdf");
    assert_eq!(doc_no_ocr.kind, DocumentKind::Pdf);
    assert_eq!(doc_no_ocr.page_count, Some(1));
    assert!(doc_no_ocr.text.is_empty());
    assert!(
        !doc_no_ocr.warnings.is_empty(),
        "image-only PDF must emit a diagnostic warning"
    );

    let doc_ocr_unavailable = extract_bytes_with_ocr(
        "scan.pdf",
        &pdf,
        &ExtractOptions {
            enable_ocr: true,
            ..ExtractOptions::default()
        },
        &NoopOcrBackend::new(),
    )
    .expect("image-only pdf with ocr enabled");
    assert!(doc_ocr_unavailable.text.is_empty());
    assert!(!doc_ocr_unavailable.warnings.is_empty());
}

#[test]
fn rejects_unmapped_custom_font_instead_of_emitting_garbage() {
    // Type3 font whose glyphs use non-standard custom names (/g1../g6) without a ToUnicode CMap.
    let mut b = PdfBuilder::new();
    let glyph_proc = b.add_stream("", b"500 0 d0 0 0 400 600 re f");
    let content_id = b.add_stream("", b"BT /F1 12 Tf 72 720 Td <01020304050601020304> Tj ET");
    let font_id = b.add_obj(
        format!(
            "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 500 700] /FontMatrix [0.001 0 0 0.001 0 0] \
             /CharProcs << /g1 {glyph_proc} 0 R /g2 {glyph_proc} 0 R /g3 {glyph_proc} 0 R /g4 {glyph_proc} 0 R /g5 {glyph_proc} 0 R /g6 {glyph_proc} 0 R >> \
             /Encoding << /Type /Encoding /Differences [1 /g1 /g2 /g3 /g4 /g5 /g6] >> \
             /FirstChar 1 /LastChar 6 /Widths [500 500 500 500 500 500] >>"
        )
        .into_bytes(),
    );
    let page_id = b.add_obj(
        format!(
            "<< /Type /Page /Parent 5 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 {font_id} 0 R >> >> /Contents {content_id} 0 R >>"
        )
        .into_bytes(),
    );
    let pages_id = b.add_obj(
        format!("<< /Type /Pages /Kids [{page_id} 0 R] /Count 1 >>").into_bytes(),
    );
    let catalog_id = b.add_obj(format!("<< /Type /Catalog /Pages {pages_id} 0 R >>").into_bytes());
    let pdf = b.finish(catalog_id, "");

    let err = extract_pure("unmapped_type3.pdf", &pdf).expect_err("unmapped glyphs must fail");
    assert!(
        matches!(err, ExtractError::MalformedDocument(ref msg) if msg.contains("Unicode")),
        "expected unmapped-Unicode MalformedDocument error, got {err:?}"
    );
}

#[test]
fn extracts_ascii85_flate_form_xobject_actual_text_and_ligatures() {
    // Content stream compressed with FlateDecode + ASCII85Decode, invoking a Form XObject and
    // using /ActualText plus a ToUnicode fi-ligature (U+FB01 -> "fi").
    let raw_form = b"BT /F1 12 Tf 10 10 Td (Aus Form XObject) Tj ET";
    let mut b = PdfBuilder::new();
    let cmap_id = b.add_stream(
        "",
        b"/CIDInit /ProcSet findresource begin 12 dict begin begincmap \
          1 begincodespacerange <00> <FF> endcodespacerange \
          1 beginbfchar <01> <FB01> endbfchar \
          endcmap CMapName currentdict /CMap defineresource pop end end",
    );
    let font_id = b.add_obj(
        format!(
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding /ToUnicode {cmap_id} 0 R >>"
        )
        .into_bytes(),
    );
    let form_id = b.add_stream(
        &format!(
            "/Type /XObject /Subtype /Form /BBox [0 0 200 50] /Matrix [1 0 0 1 72 680] /Resources << /Font << /F1 {font_id} 0 R >> >>"
        ),
        raw_form,
    );

    let page_ops = b"BT /F1 12 Tf 72 720 Td (modi) Tj <01> Tj (ed ) Tj \
        /Span << /ActualText <FEFF00450072007300610074007A> >> BDC (XXXX) Tj EMC ET\n\
        /Fm1 Do";
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
    enc.write_all(page_ops).expect("zlib");
    let compressed = enc.finish().expect("finish");
    let a85 = encode_ascii85(&compressed);

    let content_id = b.add_stream("/Filter [/ASCII85Decode /FlateDecode]", &a85);
    let page_id = b.add_obj(
        format!(
            "<< /Type /Page /Parent 6 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 {font_id} 0 R >> /XObject << /Fm1 {form_id} 0 R >> >> /Contents {content_id} 0 R >>"
        )
        .into_bytes(),
    );
    let pages_id = b.add_obj(
        format!("<< /Type /Pages /Kids [{page_id} 0 R] /Count 1 >>").into_bytes(),
    );
    let catalog_id = b.add_obj(format!("<< /Type /Catalog /Pages {pages_id} 0 R >>").into_bytes());
    let pdf = b.finish(catalog_id, "");

    let doc = extract_pure("advanced.pdf", &pdf).expect("advanced pdf");
    assert!(
        doc.text.contains("modified"),
        "expected decomposed fi-ligature 'modified', got: {:?}",
        doc.text
    );
    assert!(
        doc.text.contains("Ersatz") && !doc.text.contains("XXXX"),
        "expected /ActualText replacement 'Ersatz', got: {:?}",
        doc.text
    );
    assert!(
        doc.text.contains("Aus Form XObject"),
        "expected Form XObject text, got: {:?}",
        doc.text
    );
}

#[test]
fn rejects_pdf_flate_zip_bomb() {
    let payload = vec![b' '; 2 * 1024 * 1024];
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::best());
    enc.write_all(&payload).expect("zlib");
    let compressed = enc.finish().expect("finish");
    assert!(compressed.len() < 16 * 1024);

    let mut b = PdfBuilder::new();
    let content_id = b.add_stream("/Filter /FlateDecode", &compressed);
    let page_id = b.add_obj(
        format!("<< /Type /Page /Parent 3 0 R /MediaBox [0 0 612 792] /Contents {content_id} 0 R >>")
            .into_bytes(),
    );
    let pages_id = b.add_obj(
        format!("<< /Type /Pages /Kids [{page_id} 0 R] /Count 1 >>").into_bytes(),
    );
    let catalog_id = b.add_obj(format!("<< /Type /Catalog /Pages {pages_id} 0 R >>").into_bytes());
    let pdf = b.finish(catalog_id, "");

    let err = extract_pure("bomb.pdf", &pdf).expect_err("zip bomb");
    assert!(
        matches!(err, ExtractError::ZipBomb(_)),
        "expected ZipBomb, got {err:?}"
    );
}
