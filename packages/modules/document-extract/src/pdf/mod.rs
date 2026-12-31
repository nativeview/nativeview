//! Pure-Rust embedded PDF text extractor backed by `hayro-syntax` and `hayro-font`.
//!
//! Resolves cross-reference tables, object streams, stream filters (`FlateDecode` with PNG/TIFF
//! predictors, `ASCII85Decode`, `ASCIIHexDecode`, `LZWDecode`, `RunLengthDecode`), Form XObjects,
//! per-page font resources, `ToUnicode` CMaps, standard/custom encodings (`WinAnsi`, `MacRoman`,
//! `/Differences`), Type0/CIDFont/Type1/TrueType/Type3 fonts, `/ActualText` marked content,
//! multi-column reading order, and line-end hyphenation — without native C libraries or
//! `wasm-bindgen` JS glue.

mod interpreter;
mod layout;

use std::io::Read;
use std::sync::Arc;

use flate2::read::{DeflateDecoder, ZlibDecoder};
use hayro_font::{CMapResolverFn, FontCache, FontQuery, FontResolverFn};
use hayro_syntax::{LoadPdfError, Pdf};

use crate::error::ExtractError;
use crate::text::normalize_whitespace;
use interpreter::{PageStats, extract_page_glyphs};
use layout::assemble_page_text;

const MAX_STREAM_DECOMPRESSED_BYTES: u64 = 16 * 1024 * 1024;
const MAX_TOTAL_PDF_STREAM_BYTES: u64 = 64 * 1024 * 1024;
const MAX_STREAM_RATIO: u64 = 100;
const RATIO_MIN_BYTES: u64 = 64 * 1024;
const MAX_PAGES: usize = 2_000;
const MAX_TOTAL_GLYPHS: usize = 2_000_000;

pub(crate) struct PurePdfOutput {
    pub(crate) text: String,
    pub(crate) page_count: Option<u32>,
}

/// Extracts embedded UTF-8 text from a PDF buffer using `hayro-syntax` and `hayro-font`.
pub(crate) fn extract_pdf_pure_rust(
    bytes: &[u8],
    warnings: &mut Vec<String>,
) -> Result<PurePdfOutput, ExtractError> {
    if bytes.is_empty() || !bytes[..bytes.len().min(1024)].windows(5).any(|w| w == b"%PDF-") {
        return Err(ExtractError::MalformedDocument(
            "input does not contain a %PDF- header".into(),
        ));
    }

    guard_pdf_flate_bombs(bytes)?;

    let data = Arc::new(bytes.to_vec());
    let pdf = match Pdf::new(data) {
        Ok(pdf) => pdf,
        Err(LoadPdfError::Decryption(err)) => {
            return Err(ExtractError::EncryptedDocument(format!(
                "PDF is encrypted and cannot be opened without credentials ({err:?})"
            )));
        }
        Err(LoadPdfError::Invalid) => {
            return Err(ExtractError::MalformedDocument(
                "PDF structure is malformed or damaged".into(),
            ));
        }
    };

    let pages = pdf.pages();
    let total_pages = pages.len();
    let page_count = (total_pages > 0).then_some(u32::try_from(total_pages).unwrap_or(u32::MAX));

    let font_cache = FontCache::new();
    let font_resolver: FontResolverFn = Arc::new(|query: &FontQuery| match query {
        FontQuery::Standard(std_font) => Some(std_font.get_font_data()),
        FontQuery::Fallback(fallback) => Some(fallback.pick_standard_font().get_font_data()),
    });
    let cmap_resolver: CMapResolverFn = Arc::new(|_| None);

    let mut out = String::new();
    let mut total_stats = PageStats::default();
    let mut glyph_budget = MAX_TOTAL_GLYPHS;

    for (idx, page) in pages.iter().enumerate() {
        if idx >= MAX_PAGES {
            warnings.push(format!("PDF extraction stopped at {MAX_PAGES} page limit"));
            break;
        }
        if glyph_budget == 0 {
            warnings.push("PDF extraction stopped at maximum glyph limit".into());
            break;
        }

        let (glyphs, stats) = extract_page_glyphs(
            page,
            &font_cache,
            &font_resolver,
            &cmap_resolver,
            glyph_budget,
        );
        glyph_budget = glyph_budget.saturating_sub(stats.total_glyphs);
        total_stats.merge(stats);

        let page_text = assemble_page_text(glyphs);
        if !page_text.is_empty() {
            if !out.is_empty() {
                out.push_str("\n\n");
            }
            out.push_str(&page_text);
        }
    }

    let normalized = normalize_whitespace(&out);
    validate_unicode_reliability(&total_stats, &normalized, warnings)?;

    Ok(PurePdfOutput {
        text: normalized,
        page_count,
    })
}

fn validate_unicode_reliability(
    stats: &PageStats,
    extracted: &str,
    warnings: &mut Vec<String>,
) -> Result<(), ExtractError> {
    if stats.total_glyphs == 0 || stats.unmapped_glyphs == 0 {
        return Ok(());
    }

    let unmapped = stats.unmapped_glyphs;
    let total = stats.total_glyphs;

    // Reject documents whose fonts predominantly lack Unicode mappings rather than returning
    // silently broken or partial gibberish.
    let mostly_unmapped = (stats.mapped_non_ws_glyphs == 0 && unmapped >= 5)
        || (total >= 20 && unmapped.saturating_mul(2) > total)
        || (extracted.is_empty() && unmapped >= 10);
    if mostly_unmapped {
        return Err(ExtractError::MalformedDocument(format!(
            "PDF uses fonts without valid Unicode character mappings ({unmapped} of {total} glyphs unmapped); text cannot be reliably extracted"
        )));
    }

    if unmapped >= 20 && unmapped.saturating_mul(20) >= total {
        warnings.push(format!(
            "PDF contained {unmapped} of {total} glyphs without Unicode mappings that were omitted"
        ));
    }
    Ok(())
}

/// Pre-checks raw `/FlateDecode` streams with bounded inflation before `hayro-syntax` decodes
/// them so adversarial compression bombs fail with [`ExtractError::ZipBomb`] instead of OOM.
fn guard_pdf_flate_bombs(bytes: &[u8]) -> Result<(), ExtractError> {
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
        let has_other_filter = find_bytes(dict_slice, b"/ASCII85Decode").is_some()
            || find_bytes(dict_slice, b"/ASCIIHexDecode").is_some();

        let raw_stream = &bytes[data_start..data_end];
        if !is_image && is_flate && !has_other_filter && !raw_stream.is_empty() {
            let budget = MAX_TOTAL_PDF_STREAM_BYTES
                .saturating_sub(total_decoded)
                .min(MAX_STREAM_DECOMPRESSED_BYTES);
            if budget == 0 {
                return Err(ExtractError::ZipBomb(
                    "PDF FlateDecode streams exceeded total decompression budget".into(),
                ));
            }
            if let Some(inflated_len) = probe_flate_size(raw_stream, budget)? {
                total_decoded = total_decoded.saturating_add(inflated_len);
            }
        }

        pos = data_start + end_rel + 9;
    }

    Ok(())
}

fn probe_flate_size(raw: &[u8], max_bytes: u64) -> Result<Option<u64>, ExtractError> {
    let mut sink = [0u8; 8192];
    let mut dec = ZlibDecoder::new(raw).take(max_bytes + 1);
    let mut count = 0u64;
    let mut ok = true;
    loop {
        match dec.read(&mut sink) {
            Ok(0) => break,
            Ok(n) => count = count.saturating_add(n as u64),
            Err(_) => {
                ok = false;
                break;
            }
        }
    }
    if !ok {
        let mut raw_dec = DeflateDecoder::new(raw).take(max_bytes + 1);
        count = 0;
        loop {
            match raw_dec.read(&mut sink) {
                Ok(0) => {
                    ok = true;
                    break;
                }
                Ok(n) => count = count.saturating_add(n as u64),
                Err(_) => break,
            }
        }
    }
    if !ok {
        return Ok(None);
    }
    if count > max_bytes {
        return Err(ExtractError::ZipBomb(format!(
            "PDF FlateDecode stream exceeded {max_bytes} bytes"
        )));
    }
    if count > RATIO_MIN_BYTES {
        let denom = (raw.len() as u64).max(1);
        if count / denom > MAX_STREAM_RATIO {
            return Err(ExtractError::ZipBomb(format!(
                "PDF FlateDecode stream exceeded {MAX_STREAM_RATIO}x compression ratio"
            )));
        }
    }
    Ok(Some(count))
}

fn find_bytes(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || needle.len() > haystack.len() {
        return None;
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}
