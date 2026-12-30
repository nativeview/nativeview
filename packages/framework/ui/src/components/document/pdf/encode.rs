//! Low-level ISO 32000-1 encoding helpers: coordinate clamping, RGB conversion, PDF literal
//! (`WinAnsiEncoding`) and UTF-16BE `/Info` strings, hex glyph strings, deterministic `xxh64`
//! subset tags, and `FlateDecode` zlib compression.

use std::io::Write as _;

use flate2::Compression;
use flate2::write::ZlibEncoder;
use nativeview_abi::{ColorRgba, xxh64};

pub(crate) const MAX_PDF_COORD: f32 = 1_000_000.0;
/// Smallest strictly positive value representable by the writer's two decimal places.
pub(crate) const MIN_OPERAND: f32 = 0.01;

#[inline]
pub(crate) fn clamp_pdf(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(-MAX_PDF_COORD, MAX_PDF_COORD)
    } else {
        0.0
    }
}

#[inline]
pub(crate) fn clamp_pdf_pos(v: f32, fallback: f32, max_val: f32) -> f32 {
    super::super::types::finite_pos(v, fallback).clamp(MIN_OPERAND, max_val)
}

#[inline]
pub(crate) fn rgb_triplet(c: ColorRgba) -> (f32, f32, f32) {
    (
        f32::from(c.r) / 255.0,
        f32::from(c.g) / 255.0,
        f32::from(c.b) / 255.0,
    )
}

/// Encodes `s` as an ISO 32000-1 §7.9.2.2 PDF text string for `/Info` metadata: pure printable
/// ASCII uses escaped literal `(...)`; any non-ASCII text uses UTF-16BE hex `<FEFF...>`.
pub(crate) fn encode_pdf_text_string(s: &str, out: &mut Vec<u8>) {
    let is_plain_ascii = s.bytes().all(|b| (0x20..=0x7E).contains(&b));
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

/// Encodes `s` as a PDF literal string using full Windows-1252 `WinAnsiEncoding` and
/// `\` / `(` / `)` escaping.
pub(crate) fn encode_pdf_string(s: &str, out: &mut Vec<u8>) {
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
            '\n' | '\r' | '\t' | '\x08' | '\x0c' => {
                out.push(b'\\');
                out.push(match ch {
                    '\n' => b'n',
                    '\r' => b'r',
                    '\t' => b't',
                    '\x08' => b'b',
                    _ => b'f',
                });
                continue;
            }
            '\u{20AC}' => 0x80,
            '\u{201A}' => 0x82,
            '\u{0192}' => 0x83,
            '\u{201E}' => 0x84,
            '\u{2026}' => 0x85,
            '\u{2020}' => 0x86,
            '\u{2021}' => 0x87,
            '\u{02C6}' => 0x88,
            '\u{2030}' => 0x89,
            '\u{0160}' => 0x8A,
            '\u{2039}' => 0x8B,
            '\u{0152}' => 0x8C,
            '\u{017D}' => 0x8E,
            '\u{2018}' => 0x91,
            '\u{2019}' => 0x92,
            '\u{201C}' => 0x93,
            '\u{201D}' => 0x94,
            '\u{2022}' => 0x95,
            '\u{2013}' => 0x96,
            '\u{2014}' => 0x97,
            '\u{02DC}' => 0x98,
            '\u{2122}' => 0x99,
            '\u{0161}' => 0x9A,
            '\u{203A}' => 0x9B,
            '\u{0153}' => 0x9C,
            '\u{017E}' => 0x9E,
            '\u{0178}' => 0x9F,
            c if (0x20..=0x7E).contains(&(c as u32)) => c as u8,
            c if (0xA0..=0xFF).contains(&(c as u32)) => c as u8,
            _ => b'?',
        };
        if byte >= 0x80 {
            let oct = [
                b'\\',
                b'0' + ((byte >> 6) & 0x7),
                b'0' + ((byte >> 3) & 0x7),
                b'0' + (byte & 0x7),
            ];
            out.extend_from_slice(&oct);
        } else {
            out.push(byte);
        }
    }
    out.push(b')');
}

/// Writes 2-byte big-endian glyph IDs as a PDF hex string `<XXXX...>`.
pub(crate) fn encode_hex_u16(units: &[u16], out: &mut Vec<u8>) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.push(b'<');
    out.reserve(units.len() * 4 + 1);
    for &unit in units {
        out.push(HEX[((unit >> 12) & 0xF) as usize]);
        out.push(HEX[((unit >> 8) & 0xF) as usize]);
        out.push(HEX[((unit >> 4) & 0xF) as usize]);
        out.push(HEX[(unit & 0xF) as usize]);
    }
    out.push(b'>');
}

/// Generates a deterministic 6-letter uppercase subset tag (`A..=Z`) per ISO 32000-1 §9.6.4
/// using `xxh64`.
pub(crate) fn subset_tag(seed_bytes: &[u8]) -> [u8; 6] {
    let mut h = xxh64(seed_bytes, 0x5044_4653_5542_5345);
    let mut tag = [b'A'; 6];
    for slot in &mut tag {
        *slot = b'A' + (h % 26) as u8;
        h /= 26;
    }
    tag
}

/// Sanitizes a PostScript font name into a valid PDF name token (no delimiters or whitespace).
pub(crate) fn sanitize_ps_name(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(64));
    for ch in raw.chars() {
        let ok = ch.is_ascii_graphic()
            && !matches!(
                ch,
                '(' | ')' | '<' | '>' | '[' | ']' | '{' | '}' | '/' | '%' | '#'
            );
        if ok {
            out.push(ch);
            if out.len() >= 64 {
                break;
            }
        }
    }
    if out.is_empty() {
        "EmbeddedFont".to_owned()
    } else {
        out
    }
}

/// Compresses `data` with zlib (`FlateDecode`).
pub(crate) fn flate_compress(data: &[u8]) -> Option<Vec<u8>> {
    let mut enc = ZlibEncoder::new(
        Vec::with_capacity(data.len() / 2 + 16),
        Compression::default(),
    );
    enc.write_all(data).ok()?;
    enc.finish().ok()
}
