//! Zero-dependency pure-Rust ISO 32000 / PDF 1.4 vector exporter ([`export_pdf`],
//! [`export_document_pdf`]) running identically on desktop, mobile, server, and `wasm32`.
//!
//! Guarantees ISO 32000-1 compliance: `/Pages /Count >= 1`, bounded finite coordinates, PDF 1.4
//! `/ExtGState` alpha transparency (skipping `a == 0`), UTF-16BE `/Info` metadata strings for
//! non-ASCII text (§7.9.2.2), complete Windows-1252 `WinAnsiEncoding` mapping for content streams,
//! clean `\nendstream` EOL separation (§7.3.8.1), and exact byte-offset `xref` entries.

use std::fmt::Write as _;

use nativeview_abi::ColorRgba;

use super::layout::paginate_document;
use super::types::{
    finite_non_neg, finite_pos, DocumentSpec, PagePrimitive, PageSpec, PageTextAlign,
    PaginatedDocument, PaginatedPage,
};
use super::wrap::estimate_text_width;

/// ISO 32000-1 Annex C maximum user-space page dimension (14,400 pt = 200 in).
const MAX_PDF_PAGE_PT: f32 = 14_400.0;
const MAX_PDF_COORD: f32 = 1_000_000.0;
const MAX_PDF_FONT_PT: f32 = 1_000.0;

#[inline]
fn clamp_pdf(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(-MAX_PDF_COORD, MAX_PDF_COORD)
    } else {
        0.0
    }
}

#[inline]
fn clamp_pdf_pos(v: f32, fallback: f32, max_val: f32) -> f32 {
    finite_pos(v, fallback).min(max_val)
}

#[inline]
fn rgb_triplet(c: ColorRgba) -> (f32, f32, f32) {
    (
        f32::from(c.r) / 255.0,
        f32::from(c.g) / 255.0,
        f32::from(c.b) / 255.0,
    )
}

/// Encodes `s` as an ISO 32000-1 §7.9.2.2 PDF text string for `/Info` metadata: pure printable
/// ASCII uses escaped literal `(...)`; any non-ASCII text uses UTF-16BE hex `<FEFF...>`.
fn encode_pdf_text_string(s: &str, out: &mut Vec<u8>) {
    let is_plain_ascii = s
        .bytes()
        .all(|b| (0x20..=0x7E).contains(&b));
    if is_plain_ascii {
        encode_pdf_string(s, out);
        return;
    }
    out.extend_from_slice(b"<FEFF");
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    for unit in s.encode_utf16() {
        let hi = (unit >> 8) as u8;
        let lo = (unit & 0xFF) as u8;
        out.push(HEX[(hi >> 4) as usize]);
        out.push(HEX[(hi & 0x0F) as usize]);
        out.push(HEX[(lo >> 4) as usize]);
        out.push(HEX[(lo & 0x0F) as usize]);
    }
    out.push(b'>');
}

/// Encodes `s` as a PDF literal string using full Windows-1252 `WinAnsiEncoding` and `\` / `(` / `)` escaping.
fn encode_pdf_string(s: &str, out: &mut Vec<u8>) {
    out.push(b'(');
    for ch in s.chars() {
        let byte: u8 = match ch {
            '\\' => {
                out.extend_from_slice(b"\\\\");
                continue;
            }
            '(' => {
                out.extend_from_slice(b"\\(");
                continue;
            }
            ')' => {
                out.extend_from_slice(b"\\)");
                continue;
            }
            '\n' | '\r' => b' ',
            '\u{20AC}' => 0x80, // euro sign
            '\u{201A}' => 0x82, // single low-9 quote
            '\u{0192}' => 0x83, // florin
            '\u{201E}' => 0x84, // double low-9 quote
            '\u{2026}' => 0x85, // ellipsis
            '\u{2020}' => 0x86, // dagger
            '\u{2021}' => 0x87, // double dagger
            '\u{02C6}' => 0x88, // circumflex
            '\u{2030}' => 0x89, // per mille
            '\u{0160}' => 0x8A, // S caron
            '\u{2039}' => 0x8B, // single left guillemet
            '\u{0152}' => 0x8C, // OE ligature
            '\u{017D}' => 0x8E, // Z caron
            '\u{2018}' => 0x91, // left single quote
            '\u{2019}' => 0x92, // right single quote
            '\u{201C}' => 0x93, // left double quote
            '\u{201D}' => 0x94, // right double quote
            '\u{2022}' => 0x95, // bullet
            '\u{2013}' => 0x96, // en dash
            '\u{2014}' => 0x97, // em dash
            '\u{02DC}' => 0x98, // small tilde
            '\u{2122}' => 0x99, // trademark
            '\u{0161}' => 0x9A, // s caron
            '\u{203A}' => 0x9B, // single right guillemet
            '\u{0153}' => 0x9C, // oe ligature
            '\u{017E}' => 0x9E, // z caron
            '\u{0178}' => 0x9F, // Y diaeresis
            c if (0x20..=0x7E).contains(&(c as u32)) => c as u8,
            c if (0xA0..=0xFF).contains(&(c as u32)) => c as u8,
            _ => b'?',
        };
        if byte >= 0x80 {
            let mut oct = [0u8; 4];
            oct[0] = b'\\';
            oct[1] = b'0' + ((byte >> 6) & 0x7);
            oct[2] = b'0' + ((byte >> 3) & 0x7);
            oct[3] = b'0' + (byte & 0x7);
            out.extend_from_slice(&oct);
        } else {
            out.push(byte);
        }
    }
    out.push(b')');
}

struct PageStream {
    bytes: Vec<u8>,
    alphas: Vec<u8>,
}

fn ensure_alpha(
    alpha: u8,
    current_alpha: &mut u8,
    alphas: &mut Vec<u8>,
    stream: &mut Vec<u8>,
    tmp: &mut String,
) {
    if alpha == *current_alpha {
        return;
    }
    if !alphas.contains(&alpha) {
        alphas.push(alpha);
    }
    if !alphas.contains(&255) {
        alphas.push(255);
    }
    tmp.clear();
    let _ = writeln!(tmp, "/GS{alpha} gs");
    stream.extend_from_slice(tmp.as_bytes());
    *current_alpha = alpha;
}

fn build_page_stream(page: &PaginatedPage) -> PageStream {
    let mut s: Vec<u8> = Vec::with_capacity(page.primitives.len() * 48);
    let mut tmp = String::with_capacity(128);
    let mut alphas: Vec<u8> = Vec::new();
    let mut current_alpha = 255u8;
    let ph = clamp_pdf_pos(page.height_pt, 841.89, MAX_PDF_PAGE_PT);

    for prim in &page.primitives {
        match prim {
            PagePrimitive::Rect {
                x,
                y,
                width,
                height,
                fill,
                stroke,
            } => {
                let rx = clamp_pdf(*x);
                let rw = clamp_pdf(finite_non_neg(*width, 0.0));
                let rh = clamp_pdf(finite_non_neg(*height, 0.0));
                let ry = clamp_pdf(ph - clamp_pdf(*y) - rh);
                if let Some(fc) = fill
                    && fc.a > 0
                {
                    ensure_alpha(fc.a, &mut current_alpha, &mut alphas, &mut s, &mut tmp);
                    let (r, g, b) = rgb_triplet(*fc);
                    tmp.clear();
                    let _ = writeln!(tmp, "{r:.4} {g:.4} {b:.4} rg {rx:.2} {ry:.2} {rw:.2} {rh:.2} re f");
                    s.extend_from_slice(tmp.as_bytes());
                }
                if let Some((sc, sw)) = stroke
                    && sc.a > 0
                {
                    ensure_alpha(sc.a, &mut current_alpha, &mut alphas, &mut s, &mut tmp);
                    let (r, g, b) = rgb_triplet(*sc);
                    let w = clamp_pdf_pos(*sw, 0.5, MAX_PDF_PAGE_PT);
                    tmp.clear();
                    let _ = writeln!(
                        tmp,
                        "{w:.2} w {r:.4} {g:.4} {b:.4} RG {rx:.2} {ry:.2} {rw:.2} {rh:.2} re S"
                    );
                    s.extend_from_slice(tmp.as_bytes());
                }
            }
            PagePrimitive::Line {
                x1,
                y1,
                x2,
                y2,
                color,
                thickness,
            } => {
                if color.a == 0 {
                    continue;
                }
                ensure_alpha(color.a, &mut current_alpha, &mut alphas, &mut s, &mut tmp);
                let (r, g, b) = rgb_triplet(*color);
                let w = clamp_pdf_pos(*thickness, 0.5, MAX_PDF_PAGE_PT);
                let px1 = clamp_pdf(*x1);
                let py1 = clamp_pdf(ph - clamp_pdf(*y1));
                let px2 = clamp_pdf(*x2);
                let py2 = clamp_pdf(ph - clamp_pdf(*y2));
                tmp.clear();
                let _ = writeln!(
                    tmp,
                    "{w:.2} w {r:.4} {g:.4} {b:.4} RG {px1:.2} {py1:.2} m {px2:.2} {py2:.2} l S"
                );
                s.extend_from_slice(tmp.as_bytes());
            }
            PagePrimitive::Text {
                x,
                y,
                width,
                font,
                font_size,
                color,
                align,
                text,
            } => {
                if text.is_empty() || color.a == 0 {
                    continue;
                }
                ensure_alpha(color.a, &mut current_alpha, &mut alphas, &mut s, &mut tmp);
                let fs = clamp_pdf_pos(*font_size, 10.5, MAX_PDF_FONT_PT);
                let box_w = clamp_pdf(finite_non_neg(*width, 0.0));
                let text_w = clamp_pdf(estimate_text_width(text, *font, fs));
                let base_x = clamp_pdf(*x);
                let px = clamp_pdf(match align {
                    PageTextAlign::Left => base_x,
                    PageTextAlign::Center => base_x + ((box_w - text_w) * 0.5).max(0.0),
                    PageTextAlign::Right => base_x + (box_w - text_w).max(0.0),
                });
                // PDF text origin is baseline (roughly 0.8 * font_size below top).
                let py = clamp_pdf(ph - clamp_pdf(*y) - fs * 0.8);
                let (r, g, b) = rgb_triplet(*color);
                tmp.clear();
                let _ = write!(
                    tmp,
                    "BT {} {fs:.2} Tf {r:.4} {g:.4} {b:.4} rg 1 0 0 1 {px:.2} {py:.2} Tm ",
                    font.pdf_resource_name()
                );
                s.extend_from_slice(tmp.as_bytes());
                encode_pdf_string(text, &mut s);
                s.extend_from_slice(b" Tj ET\n");
            }
        }
    }
    alphas.sort_unstable();
    PageStream { bytes: s, alphas }
}

/// Exports a [`PaginatedDocument`] to valid vector PDF 1.4 bytes with Standard 14 Type 1 fonts,
/// `/Info` metadata, per-page `/MediaBox`, optional `/ExtGState` transparency, and exact
/// byte-offset cross-reference (`xref`) table.
pub fn export_pdf(doc: &PaginatedDocument) -> Vec<u8> {
    let fallback_page;
    let pages: &[PaginatedPage] = if doc.pages.is_empty() {
        fallback_page = [PaginatedPage {
            index: 0,
            width_pt: PageSpec::A4.width_pt,
            height_pt: PageSpec::A4.height_pt,
            primitives: Vec::new(),
        }];
        &fallback_page
    } else {
        &doc.pages
    };
    let page_count = pages.len();
    // Objects:
    // 1: Catalog, 2: Pages, 3: F1 Helvetica, 4: F2 Helvetica-Bold, 5: F3 Courier, 6: Info
    // For each page i: (7 + 2*i) = Page, (8 + 2*i) = Contents stream
    let total_objects = 6 + page_count * 2;
    let mut out: Vec<u8> = Vec::with_capacity(2048 + page_count * 1024);
    let mut offsets: Vec<usize> = Vec::with_capacity(total_objects + 1);
    offsets.push(0); // Object 0 (free head)

    // PDF 1.4 header + binary comment marker (> 0x80 bytes per ISO 32000 §7.5.2).
    out.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");

    let push_obj = |buf: &mut Vec<u8>, offs: &mut Vec<usize>, id: usize, body: &[u8]| {
        offs.push(buf.len());
        let header = format!("{id} 0 obj\n");
        buf.extend_from_slice(header.as_bytes());
        buf.extend_from_slice(body);
        if !body.ends_with(b"\n") {
            buf.push(b'\n');
        }
        buf.extend_from_slice(b"endobj\n");
    };

    // 1: Catalog
    push_obj(&mut out, &mut offsets, 1, b"<< /Type /Catalog /Pages 2 0 R >>");

    // 2: Pages tree (always `/Count >= 1` per ISO 32000-1 §7.7.3.2)
    let mut kids = String::new();
    for i in 0..page_count {
        let page_obj = 7 + i * 2;
        let _ = write!(kids, "{page_obj} 0 R ");
    }
    let pages_dict = format!("<< /Type /Pages /Kids [ {kids}] /Count {page_count} >>");
    push_obj(&mut out, &mut offsets, 2, pages_dict.as_bytes());

    // 3..=5: Standard 14 Type 1 fonts
    push_obj(
        &mut out,
        &mut offsets,
        3,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
    );
    push_obj(
        &mut out,
        &mut offsets,
        4,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica-Bold /Encoding /WinAnsiEncoding >>",
    );
    push_obj(
        &mut out,
        &mut offsets,
        5,
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Courier /Encoding /WinAnsiEncoding >>",
    );

    // 6: Document Info (UTF-16BE hex for non-ASCII per ISO 32000-1 §7.9.2.2)
    let mut info = Vec::with_capacity(128);
    info.extend_from_slice(b"<< /Title ");
    encode_pdf_text_string(&doc.title, &mut info);
    if !doc.author.is_empty() {
        info.extend_from_slice(b" /Author ");
        encode_pdf_text_string(&doc.author, &mut info);
    }
    info.extend_from_slice(b" /Creator (Native View Engine) >>");
    push_obj(&mut out, &mut offsets, 6, &info);

    // 7..: Page + Contents pairs
    for (i, page) in pages.iter().enumerate() {
        let page_obj = 7 + i * 2;
        let stream_obj = 8 + i * 2;
        let pw = clamp_pdf_pos(page.width_pt, 595.28, MAX_PDF_PAGE_PT);
        let ph = clamp_pdf_pos(page.height_pt, 841.89, MAX_PDF_PAGE_PT);
        let stream = build_page_stream(page);

        let ext_gstate = if stream.alphas.is_empty() {
            String::new()
        } else {
            let mut gs = String::from(" /ExtGState << ");
            for &a in &stream.alphas {
                let af = f32::from(a) / 255.0;
                let _ = write!(gs, "/GS{a} << /Type /ExtGState /ca {af:.4} /CA {af:.4} >> ");
            }
            gs.push_str(">>");
            gs
        };
        let page_dict = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] /Resources << /Font << /F1 3 0 R /F2 4 0 R /F3 5 0 R >>{ext_gstate} >> /Contents {stream_obj} 0 R >>"
        );
        push_obj(&mut out, &mut offsets, page_obj, page_dict.as_bytes());

        // Per ISO 32000-1 §7.3.8.1: emit `\nendstream` after stream bytes (excluding that EOL from `/Length`).
        let mut stream_body = Vec::with_capacity(stream.bytes.len() + 64);
        let head = format!("<< /Length {} >>\nstream\n", stream.bytes.len());
        stream_body.extend_from_slice(head.as_bytes());
        stream_body.extend_from_slice(&stream.bytes);
        stream_body.extend_from_slice(b"\nendstream");
        push_obj(&mut out, &mut offsets, stream_obj, &stream_body);
    }

    // Cross-reference table
    let xref_offset = out.len();
    let xref_head = format!("xref\n0 {}\n0000000000 65535 f \n", offsets.len());
    out.extend_from_slice(xref_head.as_bytes());
    for &off in offsets.iter().skip(1) {
        let line = format!("{off:010} 00000 n \n");
        out.extend_from_slice(line.as_bytes());
    }

    // Trailer + EOF
    let trailer = format!(
        "trailer\n<< /Size {} /Root 1 0 R /Info 6 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
        offsets.len()
    );
    out.extend_from_slice(trailer.as_bytes());
    out
}

/// Convenience helper paginating `spec` and immediately exporting vector PDF 1.4 bytes.
pub fn export_document_pdf(spec: &DocumentSpec) -> Vec<u8> {
    let paginated = paginate_document(spec);
    export_pdf(&paginated)
}
