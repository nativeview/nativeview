//! Zero-dependency pure-Rust ISO 32000 / PDF 1.4 vector exporter ([`export_pdf`],
//! [`export_document_pdf`]) running identically on desktop, mobile, server, and `wasm32`.

use std::fmt::Write as _;

use nativeview_abi::ColorRgba;

use super::layout::{estimate_text_width, paginate_document};
use super::types::{
    finite_non_neg, finite_pos, DocumentSpec, PagePrimitive, PageTextAlign, PaginatedDocument,
    PaginatedPage,
};

#[inline]
fn clean_coord(v: f32) -> f32 {
    if v.is_finite() { v } else { 0.0 }
}

#[inline]
fn rgb_triplet(c: ColorRgba) -> (f32, f32, f32) {
    (
        f32::from(c.r) / 255.0,
        f32::from(c.g) / 255.0,
        f32::from(c.b) / 255.0,
    )
}

/// Encodes `s` as a PDF literal string using WinAnsiEncoding and proper `\` / `(` / `)` escaping.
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
            '\u{2014}' => 0x97, // em dash
            '\u{2013}' => 0x96, // en dash
            '\u{2022}' => 0x95, // bullet
            '\u{2026}' => 0x85, // ellipsis
            '\u{2018}' => 0x91, // left single quote
            '\u{2019}' => 0x92, // right single quote
            '\u{201C}' => 0x93, // left double quote
            '\u{201D}' => 0x94, // right double quote
            '\u{20AC}' => 0x80, // euro sign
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

fn build_page_stream(page: &PaginatedPage) -> Vec<u8> {
    let mut s: Vec<u8> = Vec::with_capacity(page.primitives.len() * 48);
    let mut tmp = String::with_capacity(128);
    let ph = finite_pos(page.height_pt, 841.89);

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
                let rx = clean_coord(*x);
                let rw = finite_non_neg(*width, 0.0);
                let rh = finite_non_neg(*height, 0.0);
                let ry = ph - clean_coord(*y) - rh;
                if let Some(fc) = fill {
                    let (r, g, b) = rgb_triplet(*fc);
                    tmp.clear();
                    let _ = writeln!(tmp, "{r:.4} {g:.4} {b:.4} rg {rx:.2} {ry:.2} {rw:.2} {rh:.2} re f");
                    s.extend_from_slice(tmp.as_bytes());
                }
                if let Some((sc, sw)) = stroke {
                    let (r, g, b) = rgb_triplet(*sc);
                    let w = finite_pos(*sw, 0.5);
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
                let (r, g, b) = rgb_triplet(*color);
                let w = finite_pos(*thickness, 0.5);
                let px1 = clean_coord(*x1);
                let py1 = ph - clean_coord(*y1);
                let px2 = clean_coord(*x2);
                let py2 = ph - clean_coord(*y2);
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
                if text.is_empty() {
                    continue;
                }
                let fs = finite_pos(*font_size, 10.5);
                let box_w = finite_non_neg(*width, 0.0);
                let text_w = estimate_text_width(text, *font, fs);
                let px = match align {
                    PageTextAlign::Left => clean_coord(*x),
                    PageTextAlign::Center => clean_coord(*x) + ((box_w - text_w) * 0.5).max(0.0),
                    PageTextAlign::Right => clean_coord(*x) + (box_w - text_w).max(0.0),
                };
                // PDF text origin is baseline (roughly 0.8 * font_size below top).
                let py = ph - clean_coord(*y) - fs * 0.8;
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
    s
}

/// Exports a [`PaginatedDocument`] to valid vector PDF 1.4 bytes with Standard 14 Type 1 fonts,
/// `/Info` metadata, per-page `/MediaBox`, and exact byte-offset cross-reference (`xref`) table.
pub fn export_pdf(doc: &PaginatedDocument) -> Vec<u8> {
    let page_count = doc.pages.len();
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

    // 2: Pages tree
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

    // 6: Document Info
    let mut info = Vec::with_capacity(128);
    info.extend_from_slice(b"<< /Title ");
    encode_pdf_string(&doc.title, &mut info);
    if !doc.author.is_empty() {
        info.extend_from_slice(b" /Author ");
        encode_pdf_string(&doc.author, &mut info);
    }
    info.extend_from_slice(b" /Creator (Native View Engine) >>");
    push_obj(&mut out, &mut offsets, 6, &info);

    // 7..: Page + Contents pairs
    for (i, page) in doc.pages.iter().enumerate() {
        let page_obj = 7 + i * 2;
        let stream_obj = 8 + i * 2;
        let pw = finite_pos(page.width_pt, 595.28);
        let ph = finite_pos(page.height_pt, 841.89);
        let page_dict = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] /Resources << /Font << /F1 3 0 R /F2 4 0 R /F3 5 0 R >> >> /Contents {stream_obj} 0 R >>"
        );
        push_obj(&mut out, &mut offsets, page_obj, page_dict.as_bytes());

        let stream = build_page_stream(page);
        let mut stream_body = Vec::with_capacity(stream.len() + 64);
        let head = format!("<< /Length {} >>\nstream\n", stream.len());
        stream_body.extend_from_slice(head.as_bytes());
        stream_body.extend_from_slice(&stream);
        stream_body.extend_from_slice(b"endstream");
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
