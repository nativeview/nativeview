//! Pure-Rust embedded PDF text extractor (cross-platform fallback when OS-native PDFKit
//! extraction is disabled or unavailable).
//!
//! Handles uncompressed and `/FlateDecode` streams (with decompression bounds), `ToUnicode`
//! CMap tables (`beginbfchar` / `beginbfrange`), literal strings, hex strings, UTF-16BE BOM,
//! WinAnsi encoding, and `Tj` / `TJ` / `'` / `"` text-showing operators without panicking on
//! malformed input.

mod tokens;

use std::collections::HashMap;
use std::io::Read;

use flate2::read::{DeflateDecoder, ZlibDecoder};

use crate::error::ExtractError;
use crate::text::{decode_win1252_byte, normalize_whitespace};
use tokens::{hex_to_bytes, parse_content_stream};

const MAX_STREAM_DECOMPRESSED_BYTES: u64 = 16 * 1024 * 1024;
const MAX_TOTAL_PDF_STREAM_BYTES: u64 = 32 * 1024 * 1024;
const MAX_STREAM_RATIO: u64 = 100;
const RATIO_MIN_BYTES: u64 = 64 * 1024;

pub(crate) struct PurePdfOutput {
    pub(crate) text: String,
    pub(crate) page_count: Option<u32>,
}

/// Extracts embedded text from a PDF buffer using a pure-Rust stream scanner.
pub(crate) fn extract_pdf_pure_rust(
    bytes: &[u8],
    warnings: &mut Vec<String>,
) -> Result<PurePdfOutput, ExtractError> {
    if !bytes[..bytes.len().min(1024)].windows(5).any(|w| w == b"%PDF-") {
        return Err(ExtractError::MalformedDocument(
            "input does not contain a %PDF- header".into(),
        ));
    }

    let page_count = count_pdf_pages(bytes);
    let streams = collect_decoded_streams(bytes, warnings)?;

    let mut cmap: HashMap<u32, String> = HashMap::new();
    for stream in &streams {
        if stream.windows(11).any(|w| w == b"beginbfchar")
            || stream.windows(12).any(|w| w == b"beginbfrange")
        {
            parse_tounicode_cmap(stream, &mut cmap);
        }
    }

    let mut out = String::new();
    for stream in &streams {
        if stream.windows(2).any(|w| w == b"BT") && stream.windows(2).any(|w| w == b"ET") {
            let chunk = parse_content_stream(stream, &cmap);
            if !chunk.is_empty() {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(&chunk);
            }
        }
    }

    Ok(PurePdfOutput {
        text: normalize_whitespace(&out),
        page_count,
    })
}

fn count_pdf_pages(bytes: &[u8]) -> Option<u32> {
    let mut count = 0u32;
    let mut i = 0usize;
    while i + 5 < bytes.len() {
        if &bytes[i..i + 5] == b"/Type" {
            let mut j = i + 5;
            while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                j += 1;
            }
            if j + 5 <= bytes.len() && &bytes[j..j + 5] == b"/Page" {
                let next = bytes.get(j + 5).copied().unwrap_or(b' ');
                if !next.is_ascii_alphabetic() {
                    count = count.saturating_add(1);
                }
            }
            i = j;
        } else {
            i += 1;
        }
    }
    (count > 0).then_some(count)
}

fn collect_decoded_streams(
    bytes: &[u8],
    warnings: &mut Vec<String>,
) -> Result<Vec<Vec<u8>>, ExtractError> {
    let mut streams = Vec::new();
    let mut total_decoded = 0u64;
    let mut pos = 0usize;

    while let Some(rel) = find_bytes(&bytes[pos..], b"stream") {
        let kw_pos = pos + rel;
        let before_ok = kw_pos == 0 || !bytes[kw_pos - 1].is_ascii_alphabetic();
        let after_kw = kw_pos + 6;
        if !before_ok || after_kw >= bytes.len() {
            pos = after_kw.min(bytes.len());
            continue;
        }

        let data_start = if bytes[after_kw..].starts_with(b"\r\n") {
            after_kw + 2
        } else if bytes[after_kw] == b'\n' {
            after_kw + 1
        } else {
            pos = after_kw;
            continue;
        };

        let Some(end_rel) = find_bytes(&bytes[data_start..], b"endstream") else {
            break;
        };
        let mut data_end = data_start + end_rel;
        if data_end > data_start && bytes[data_end - 1] == b'\n' {
            data_end -= 1;
            if data_end > data_start && bytes[data_end - 1] == b'\r' {
                data_end -= 1;
            }
        }

        let dict_start = kw_pos.saturating_sub(512);
        let dict_slice = &bytes[dict_start..kw_pos];
        let is_image = find_bytes(dict_slice, b"/Image").is_some();
        let is_flate = find_bytes(dict_slice, b"/FlateDecode").is_some();

        let raw_stream = &bytes[data_start..data_end];
        if !is_image && !raw_stream.is_empty() {
            let budget = MAX_TOTAL_PDF_STREAM_BYTES
                .saturating_sub(total_decoded)
                .min(MAX_STREAM_DECOMPRESSED_BYTES);
            if budget == 0 {
                warnings.push("PDF stream extraction stopped at total decompression budget".into());
                break;
            }
            if is_flate {
                match inflate_pdf_stream(raw_stream, budget) {
                    Ok(decoded) => {
                        total_decoded = total_decoded.saturating_add(decoded.len() as u64);
                        streams.push(decoded);
                    }
                    Err(ExtractError::ZipBomb(msg)) => return Err(ExtractError::ZipBomb(msg)),
                    Err(_) => {}
                }
            } else if (raw_stream.len() as u64) <= budget {
                total_decoded = total_decoded.saturating_add(raw_stream.len() as u64);
                streams.push(raw_stream.to_vec());
            }
        }

        pos = data_start + end_rel + 9;
    }

    Ok(streams)
}

fn inflate_pdf_stream(raw: &[u8], max_bytes: u64) -> Result<Vec<u8>, ExtractError> {
    let mut out = Vec::new();
    let mut dec = ZlibDecoder::new(raw).take(max_bytes + 1);
    if dec.read_to_end(&mut out).is_err() {
        out.clear();
        let mut raw_dec = DeflateDecoder::new(raw).take(max_bytes + 1);
        raw_dec.read_to_end(&mut out).map_err(|e| {
            ExtractError::MalformedDocument(format!("PDF FlateDecode error: {e}"))
        })?;
    }
    if (out.len() as u64) > max_bytes {
        return Err(ExtractError::ZipBomb(format!(
            "PDF FlateDecode stream exceeded {max_bytes} bytes"
        )));
    }
    if (out.len() as u64) > RATIO_MIN_BYTES {
        let denom = (raw.len() as u64).max(1);
        if (out.len() as u64) / denom > MAX_STREAM_RATIO {
            return Err(ExtractError::ZipBomb(format!(
                "PDF FlateDecode stream exceeded {MAX_STREAM_RATIO}x compression ratio"
            )));
        }
    }
    Ok(out)
}

fn parse_tounicode_cmap(stream: &[u8], cmap: &mut HashMap<u32, String>) {
    let text = String::from_utf8_lossy(stream);
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let trimmed = line.trim();
        if trimmed.ends_with("beginbfchar") {
            for entry in lines.by_ref() {
                let t = entry.trim();
                if t.starts_with("endbfchar") {
                    break;
                }
                let hexes = extract_hex_tokens(t);
                if hexes.len() >= 2
                    && let Ok(code) = u32::from_str_radix(&hexes[0], 16)
                    && let Some(decoded) = decode_utf16be_hex(&hexes[1])
                {
                    cmap.insert(code, decoded);
                }
            }
        } else if trimmed.ends_with("beginbfrange") {
            for entry in lines.by_ref() {
                let t = entry.trim();
                if t.starts_with("endbfrange") {
                    break;
                }
                let hexes = extract_hex_tokens(t);
                if hexes.len() >= 3
                    && let (Ok(start), Ok(end), Ok(dst_start)) = (
                        u32::from_str_radix(&hexes[0], 16),
                        u32::from_str_radix(&hexes[1], 16),
                        u32::from_str_radix(&hexes[2], 16),
                    )
                    && end >= start
                    && (end - start) <= 1024
                {
                    for offset in 0..=(end - start) {
                        if let Some(ch) = char::from_u32(dst_start.saturating_add(offset)) {
                            cmap.insert(start + offset, ch.to_string());
                        }
                    }
                }
            }
        }
    }
}

fn extract_hex_tokens(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = line;
    while let Some(open) = rest.find('<') {
        let after = &rest[open + 1..];
        let Some(close) = after.find('>') else {
            break;
        };
        let hex: String = after[..close]
            .chars()
            .filter(|c| c.is_ascii_hexdigit())
            .collect();
        if !hex.is_empty() {
            out.push(hex);
        }
        rest = &after[close + 1..];
    }
    out
}

fn decode_utf16be_hex(hex: &str) -> Option<String> {
    let bytes = hex_to_bytes(hex);
    if bytes.is_empty() {
        return None;
    }
    if bytes.len() == 1 {
        return Some(decode_win1252_byte(bytes[0]).to_string());
    }
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&p| u16::from_be_bytes(p))
        .collect();
    Some(String::from_utf16_lossy(&units))
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}
