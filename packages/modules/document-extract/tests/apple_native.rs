//! End-to-end macOS tests exercising Apple `PDFKit` and `Vision` (`VNRecognizeTextRequest`)
//! through `NativeDocumentOcr` and `extract_bytes`.

#![cfg(all(feature = "native", target_os = "macos"))]

use std::io::Write;

use flate2::write::ZlibEncoder;
use flate2::Compression;
use nativeview_document_extract::{
    extract_bytes, DocumentKind, DocumentOcrBackend, ExtractError, ExtractOptions,
    NativeDocumentOcr,
};

/// Minimal 5x7 uppercase bitmap font glyphs for crisp synthetic OCR test fixtures.
fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch {
        'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        'C' => [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
        'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'G' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110],
        'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '0' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '6' => [0b01110, 0b10000, 0b10000, 0b11110, 0b10001, 0b10001, 0b01110],
        _ => [0; 7],
    }
}

/// Renders crisp black text onto a white grayscale pixel buffer (`width x height`).
fn render_text_bitmap(text: &str, scale: usize) -> (usize, usize, Vec<u8>) {
    let margin = 48usize;
    let char_advance = 7 * scale;
    let width = margin * 2 + text.chars().count() * char_advance;
    let height = margin * 2 + 7 * scale;
    let mut pixels = vec![255u8; width * height];

    for (idx, ch) in text.chars().enumerate() {
        let rows = glyph_5x7(ch);
        let x0 = margin + idx * char_advance;
        for (ry, &bits) in rows.iter().enumerate() {
            for rx in 0..5usize {
                if (bits & (1 << (4 - rx))) != 0 {
                    for sy in 0..scale {
                        for sx in 0..scale {
                            let px = x0 + rx * scale + sx;
                            let py = margin + ry * scale + sy;
                            pixels[py * width + px] = 0;
                        }
                    }
                }
            }
        }
    }
    (width, height, pixels)
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if (crc & 1) != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn push_png_chunk(out: &mut Vec<u8>, kind: &[u8; 4], payload: &[u8]) {
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    let crc_start = out.len();
    out.extend_from_slice(kind);
    out.extend_from_slice(payload);
    let checksum = crc32(&out[crc_start..]);
    out.extend_from_slice(&checksum.to_be_bytes());
}

fn encode_grayscale_png(width: usize, height: usize, pixels: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]);

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(width as u32).to_be_bytes());
    ihdr.extend_from_slice(&(height as u32).to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(0); // grayscale
    ihdr.push(0); // compression
    ihdr.push(0); // filter
    ihdr.push(0); // interlace
    push_png_chunk(&mut out, b"IHDR", &ihdr);

    let mut raw = Vec::with_capacity(height * (width + 1));
    for y in 0..height {
        raw.push(0); // filter type 0 (None)
        raw.extend_from_slice(&pixels[y * width..(y + 1) * width]);
    }
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
    let _ = enc.write_all(&raw);
    let idat = enc.finish().unwrap_or_default();
    push_png_chunk(&mut out, b"IDAT", &idat);
    push_png_chunk(&mut out, b"IEND", &[]);
    out
}

fn build_text_pdf(text: &str) -> Vec<u8> {
    let content = format!("BT /F1 18 Tf 72 700 Td ({text}) Tj ET");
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
    let stream_obj = format!(
        "<< /Length {} >>\nstream\n{content}\nendstream",
        content.len()
    );
    push_obj(&mut pdf, &mut offsets, 4, stream_obj.as_bytes());
    push_obj(
        &mut pdf,
        &mut offsets,
        5,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    );

    let xref = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes());
    for off in &offsets {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            offsets.len() + 1
        )
        .as_bytes(),
    );
    pdf
}

/// Builds a valid image-only (scanned) PDF with zero text operators so PDFKit finds no embedded
/// text and triggers Vision OCR fallback.
fn build_scanned_image_pdf(width: usize, height: usize, pixels: &[u8]) -> Vec<u8> {
    let mut enc = ZlibEncoder::new(Vec::new(), Compression::fast());
    let _ = enc.write_all(pixels);
    let compressed = enc.finish().unwrap_or_default();

    let page_w = width as f64 * 0.75;
    let page_h = height as f64 * 0.75;
    let content = format!("q {page_w:.2} 0 0 {page_h:.2} 0 0 cm /Im0 Do Q");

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
    let page_dict = format!(
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {page_w:.2} {page_h:.2}] /Resources << /XObject << /Im0 5 0 R >> >> /Contents 4 0 R >>"
    );
    push_obj(&mut pdf, &mut offsets, 3, page_dict.as_bytes());
    let content_obj = format!(
        "<< /Length {} >>\nstream\n{content}\nendstream",
        content.len()
    );
    push_obj(&mut pdf, &mut offsets, 4, content_obj.as_bytes());

    let mut img_obj = Vec::new();
    img_obj.extend_from_slice(
        format!(
            "<< /Type /XObject /Subtype /Image /Width {width} /Height {height} /ColorSpace /DeviceGray /BitsPerComponent 8 /Filter /FlateDecode /Length {} >>\nstream\n",
            compressed.len()
        )
        .as_bytes(),
    );
    img_obj.extend_from_slice(&compressed);
    img_obj.extend_from_slice(b"\nendstream");
    push_obj(&mut pdf, &mut offsets, 5, &img_obj);

    let xref = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes());
    for off in &offsets {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            offsets.len() + 1
        )
        .as_bytes(),
    );
    pdf
}

#[test]
fn apple_native_uses_pure_rust_for_embedded_text_without_ocr() {
    let native = NativeDocumentOcr::new();
    assert!(native.is_available());

    let pdf = build_text_pdf("CONTRACT BGB 433 BUYER SELLER 2026");
    let opts = ExtractOptions::default();
    let doc = extract_bytes("contract.pdf", &pdf, &opts).expect("apple embedded pdf");

    assert_eq!(doc.kind, DocumentKind::Pdf);
    assert_eq!(doc.page_count, Some(1));
    assert!(!doc.used_ocr, "embedded text page must use Rust reader, not OCR");
    assert!(
        doc.text.contains("CONTRACT") && doc.text.contains("433"),
        "unexpected extracted text: {:?}",
        doc.text
    );
}

#[test]
fn apple_native_decodes_macroman_embedded_text_via_rust_reader() {
    // MacRoman bytes for "Aufsätze für Straßenblockaden": ä=0x8A, ü=0x9F, ß=0xA7
    let content = b"BT /F1 12 Tf 72 720 Td <417566738A747A6520669F722053747261A7656E626C6F636B6164656E> Tj ET";
    let mut pdf = Vec::new();
    pdf.extend_from_slice(b"%PDF-1.4\n");
    let mut offsets = Vec::new();
    let mut push_obj = |num: usize, body: &[u8]| {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{num} 0 obj\n").as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    };
    push_obj(1, b"<< /Type /Catalog /Pages 2 0 R >>");
    push_obj(2, b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>");
    push_obj(
        3,
        b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>",
    );
    let mut st = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
    st.extend_from_slice(content);
    st.extend_from_slice(b"\nendstream");
    push_obj(4, &st);
    push_obj(
        5,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /MacRomanEncoding >>",
    );
    let xref = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes());
    for off in &offsets {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            offsets.len() + 1
        )
        .as_bytes(),
    );

    let doc = extract_bytes("macroman.pdf", &pdf, &ExtractOptions::default()).expect("macroman");
    assert!(!doc.used_ocr);
    assert_eq!(doc.text, "Aufsätze für Straßenblockaden");
}

/// Builds a valid PDF whose glyphs use unmapped Type3 names (`/g0`..`/gN`) with real vector
/// strokes drawing `text` so the pure-Rust reader detects unmapped fonts and Apple Vision OCR
/// can still read the rendered page when `enable_ocr = true`.
fn build_unmapped_type3_pdf(text: &str) -> Vec<u8> {
    let mut pdf = Vec::new();
    pdf.extend_from_slice(b"%PDF-1.4\n");
    let mut offsets = Vec::new();
    let mut add_obj = |body: &[u8]| -> usize {
        offsets.push(pdf.len());
        let id = offsets.len();
        pdf.extend_from_slice(format!("{id} 0 obj\n").as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
        id
    };

    // Build one Type3 CharProc stream per unique character using crisp filled rectangles from our
    // 5x7 bitmap font (scaled into 1000-unit glyph space).
    let mut char_procs = String::new();
    let mut diffs = String::from("1");
    let mut widths = String::new();
    let mut encoded = String::new();

    for (idx, ch) in text.chars().enumerate() {
        let code = idx + 1;
        let gname = format!("g{code}");
        let rows = glyph_5x7(ch);
        let mut proc = String::from("700 0 d0\n0 g\n");
        for (ry, &bits) in rows.iter().enumerate() {
            for rx in 0..5usize {
                if (bits & (1 << (4 - rx))) != 0 {
                    let x = rx * 100;
                    let y = (6 - ry) * 100;
                    proc.push_str(&format!("{x} {y} 100 100 re f\n"));
                }
            }
        }
        let mut st = format!("<< /Length {} >>\nstream\n", proc.len()).into_bytes();
        st.extend_from_slice(proc.as_bytes());
        st.extend_from_slice(b"\nendstream");
        let proc_id = add_obj(&st);
        char_procs.push_str(&format!("/{gname} {proc_id} 0 R "));
        diffs.push_str(&format!(" /{gname}"));
        widths.push_str("700 ");
        encoded.push_str(&format!("{code:02X}"));
    }

    let font_body = format!(
        "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 700 700] /FontMatrix [0.001 0 0 0.001 0 0] \
         /CharProcs << {char_procs} >> \
         /Encoding << /Type /Encoding /Differences [{diffs}] >> \
         /FirstChar 1 /LastChar {} /Widths [{widths}] >>",
        text.chars().count()
    );
    let font_id = add_obj(font_body.as_bytes());

    let content = format!("BT /F1 36 Tf 48 400 Td <{encoded}> Tj ET");
    let mut content_st = format!("<< /Length {} >>\nstream\n", content.len()).into_bytes();
    content_st.extend_from_slice(content.as_bytes());
    content_st.extend_from_slice(b"\nendstream");
    let content_id = add_obj(&content_st);

    let page_id = content_id + 1;
    let pages_id = page_id + 1;
    let page_body = format!(
        "<< /Type /Page /Parent {pages_id} 0 R /MediaBox [0 0 612 792] /Resources << /Font << /F1 {font_id} 0 R >> >> /Contents {content_id} 0 R >>"
    );
    let _ = add_obj(page_body.as_bytes());
    let pages_body = format!("<< /Type /Pages /Kids [{page_id} 0 R] /Count 1 >>");
    let _ = add_obj(pages_body.as_bytes());
    let catalog_id = add_obj(format!("<< /Type /Catalog /Pages {pages_id} 0 R >>").as_bytes());

    let xref = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len() + 1).as_bytes());
    for off in &offsets {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root {catalog_id} 0 R >>\nstartxref\n{xref}\n%%EOF\n",
            offsets.len() + 1
        )
        .as_bytes(),
    );
    pdf
}

#[test]
fn apple_vision_ocrs_unmapped_font_pdf_when_ocr_enabled_and_rejects_when_disabled() {
    let pdf = build_unmapped_type3_pdf("CONTRACT 2026");

    // Without OCR, unmapped custom fonts are rejected cleanly rather than emitting garbage.
    let no_ocr = ExtractOptions {
        enable_ocr: false,
        ..ExtractOptions::default()
    };
    let err = extract_bytes("unmapped.pdf", &pdf, &no_ocr).expect_err("unmapped without ocr");
    assert!(
        matches!(err, ExtractError::MalformedDocument(_)),
        "expected MalformedDocument when OCR disabled, got {err:?}"
    );

    // With OCR enabled on macOS, Vision reads the rasterized unmapped-font page cleanly.
    let with_ocr = ExtractOptions {
        ocr_languages: vec!["en-US".into()],
        enable_ocr: true,
        ..ExtractOptions::default()
    };
    let doc = extract_bytes("unmapped.pdf", &pdf, &with_ocr).expect("vision ocr on unmapped font");
    assert!(doc.used_ocr, "unmapped-font PDF must fall back to Vision OCR");
    let upper = doc.text.to_ascii_uppercase();
    assert!(
        upper.contains("CONTRACT") && upper.contains("2026"),
        "Vision OCR missed unmapped-font text, got: {:?}",
        doc.text
    );
}

#[test]
fn apple_vision_ocrs_synthetic_png_and_scanned_pdf_end_to_end() {
    let (w, h, pixels) = render_text_bitmap("CONTRACT 2026 BGB 433", 8);
    let png = encode_grayscale_png(w, h, &pixels);
    let opts = ExtractOptions {
        ocr_languages: vec!["en-US".into(), "de-DE".into()],
        enable_ocr: true,
        ..ExtractOptions::default()
    };

    // 1. Direct PNG OCR via Vision
    let img_doc = extract_bytes("scan.png", &png, &opts).expect("vision png ocr");
    assert_eq!(img_doc.kind, DocumentKind::Image);
    assert_eq!(img_doc.mime, "image/png");
    assert!(img_doc.used_ocr);
    let upper = img_doc.text.to_ascii_uppercase();
    assert!(
        upper.contains("CONTRACT") && upper.contains("2026"),
        "Vision PNG OCR missed expected text, got: {:?}",
        img_doc.text
    );

    // 2. Scanned image-only PDF triggers PDFKit -> Vision OCR fallback
    let scanned_pdf = build_scanned_image_pdf(w, h, &pixels);
    let pdf_doc = extract_bytes("scanned.pdf", &scanned_pdf, &opts).expect("vision pdf ocr");
    assert_eq!(pdf_doc.kind, DocumentKind::Pdf);
    assert_eq!(pdf_doc.page_count, Some(1));
    assert!(pdf_doc.used_ocr, "scanned PDF must invoke Vision OCR fallback");
    let pdf_upper = pdf_doc.text.to_ascii_uppercase();
    assert!(
        pdf_upper.contains("CONTRACT") && pdf_upper.contains("2026"),
        "Vision PDF OCR fallback missed expected text, got: {:?}",
        pdf_doc.text
    );
}

#[test]
fn apple_native_rejects_malformed_pdf_and_png_cleanly() {
    let opts = ExtractOptions::default();
    let bad_pdf = extract_bytes("bad.pdf", b"%PDF-1.4\ncorrupt-payload", &opts)
        .expect_err("corrupt pdf");
    assert!(matches!(bad_pdf, ExtractError::MalformedDocument(_)), "got {bad_pdf:?}");

    let bad_png = extract_bytes(
        "bad.png",
        &[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0xFF, 0x00],
        &opts,
    )
    .expect_err("corrupt png");
    assert!(matches!(bad_png, ExtractError::MalformedDocument(_)), "got {bad_png:?}");
}
