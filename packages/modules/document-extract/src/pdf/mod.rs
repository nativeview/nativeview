//! Pure-Rust embedded PDF text extractor backed by `hayro-syntax` and `hayro-font`.
//!
//! Used as the single PDF text reader on every platform (Web, Android, macOS, iOS, Windows,
//! Linux). Resolves cross-reference tables, object streams, stream filters (`FlateDecode` with
//! PNG/TIFF predictors, `ASCII85Decode`, `ASCIIHexDecode`, `LZWDecode`, `RunLengthDecode`), Form
//! XObjects, per-page font resources, `ToUnicode` CMaps, standard/custom encodings (`WinAnsi`,
//! `MacRoman`, `/Differences`), Type0/CIDFont/Type1/TrueType/Type3 fonts, `/ActualText` marked
//! content, multi-column reading order, and line-end hyphenation — without native C libraries or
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
/// Minimum non-whitespace characters before a page is considered to have usable embedded text
/// rather than needing raster OCR fallback.
const MIN_EMBEDDED_CHARS_PER_PAGE: usize = 16;

/// Extracted text and reliability metadata for a single PDF page.
pub(crate) struct PurePdfPage {
    pub(crate) page_index: u32,
    pub(crate) text: String,
    pub(crate) non_ws_chars: usize,
    pub(crate) stats: PageStats,
    pub(crate) unmapped_unreliable: bool,
}

impl PurePdfPage {
    /// Returns `true` when this page lacks reliable embedded text (scanned image page or custom
    /// font without Unicode mappings) and should be handed to raster OCR if available.
    pub(crate) fn needs_ocr(&self) -> bool {
        self.unmapped_unreliable || self.non_ws_chars < MIN_EMBEDDED_CHARS_PER_PAGE
    }
}

/// Per-page extraction output of the pure-Rust PDF reader before optional per-page OCR fallback.
pub(crate) struct PurePdfDocument {
    pub(crate) page_count: Option<u32>,
    pub(crate) pages: Vec<PurePdfPage>,
}

/// Extracts per-page embedded UTF-8 text from a PDF buffer using `hayro-syntax` and `hayro-font`.
pub(crate) fn extract_pdf_pages(
    bytes: &[u8],
    warnings: &mut Vec<String>,
) -> Result<PurePdfDocument, ExtractError> {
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

    let pdf_pages = pdf.pages();
    let total_pages = pdf_pages.len();
    let page_count = (total_pages > 0).then_some(u32::try_from(total_pages).unwrap_or(u32::MAX));

    let font_cache = FontCache::new();
    let font_resolver: FontResolverFn = Arc::new(|query: &FontQuery| match query {
        FontQuery::Standard(std_font) => Some(std_font.get_font_data()),
        FontQuery::Fallback(fallback) => Some(fallback.pick_standard_font().get_font_data()),
    });
    let cmap_resolver: CMapResolverFn = Arc::new(|_| None);

    let mut pages = Vec::with_capacity(total_pages.min(MAX_PAGES));
    let mut glyph_budget = MAX_TOTAL_GLYPHS;

    for (idx, page) in pdf_pages.iter().enumerate() {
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

        let text = assemble_page_text(glyphs);
        let non_ws_chars = text.chars().filter(|c| !c.is_whitespace()).count();
        let unmapped_unreliable = is_page_unmapped(&stats, non_ws_chars);

        pages.push(PurePdfPage {
            page_index: u32::try_from(idx).unwrap_or(u32::MAX),
            text: if unmapped_unreliable {
                String::new()
            } else {
                text
            },
            non_ws_chars: if unmapped_unreliable { 0 } else { non_ws_chars },
            stats,
            unmapped_unreliable,
        });
    }

    Ok(PurePdfDocument { page_count, pages })
}

/// Validates remaining unmapped-font pages (after any OCR pass) and joins all pages into one
/// normalized UTF-8 string.
pub(crate) fn finalize_pdf_pages(
    pages: &[PurePdfPage],
    warnings: &mut Vec<String>,
) -> Result<String, ExtractError> {
    let mut unresolved_total_glyphs = 0usize;
    let mut unresolved_unmapped_glyphs = 0usize;
    let mut unresolved_mapped_non_ws = 0usize;
    let mut unresolved_unmapped_pages = 0usize;

    let mut out = String::new();
    for page in pages {
        if page.unmapped_unreliable {
            unresolved_unmapped_pages += 1;
            unresolved_total_glyphs = unresolved_total_glyphs.saturating_add(page.stats.total_glyphs);
            unresolved_unmapped_glyphs =
                unresolved_unmapped_glyphs.saturating_add(page.stats.unmapped_glyphs);
            unresolved_mapped_non_ws =
                unresolved_mapped_non_ws.saturating_add(page.stats.mapped_non_ws_glyphs);
            continue;
        }
        unresolved_total_glyphs = unresolved_total_glyphs.saturating_add(page.stats.total_glyphs);
        unresolved_unmapped_glyphs =
            unresolved_unmapped_glyphs.saturating_add(page.stats.unmapped_glyphs);
        unresolved_mapped_non_ws =
            unresolved_mapped_non_ws.saturating_add(page.stats.mapped_non_ws_glyphs);

        if !page.text.is_empty() {
            if !out.is_empty() {
                out.push_str("\n\n");
            }
            out.push_str(&page.text);
        }
    }

    let normalized = normalize_whitespace(&out);

    if unresolved_unmapped_pages > 0 {
        let predominantly_unmapped = (unresolved_mapped_non_ws == 0 && unresolved_unmapped_glyphs >= 5)
            || (unresolved_total_glyphs >= 20
                && unresolved_unmapped_glyphs.saturating_mul(2) > unresolved_total_glyphs)
            || (normalized.is_empty() && unresolved_unmapped_glyphs >= 5);
        if predominantly_unmapped {
            return Err(ExtractError::MalformedDocument(format!(
                "PDF uses fonts without valid Unicode character mappings ({unresolved_unmapped_glyphs} of {unresolved_total_glyphs} glyphs unmapped); text cannot be reliably extracted"
            )));
        }
        warnings.push(format!(
            "PDF had {unresolved_unmapped_pages} page(s) with fonts lacking Unicode mappings that could not be extracted without OCR"
        ));
    } else if unresolved_unmapped_glyphs >= 20
        && unresolved_unmapped_glyphs.saturating_mul(20) >= unresolved_total_glyphs
    {
        warnings.push(format!(
            "PDF contained {unresolved_unmapped_glyphs} of {unresolved_total_glyphs} glyphs without Unicode mappings that were omitted"
        ));
    }

    Ok(normalized)
}

fn is_page_unmapped(stats: &PageStats, non_ws_chars: usize) -> bool {
    if stats.total_glyphs == 0 || stats.unmapped_glyphs == 0 {
        return false;
    }
    (stats.mapped_non_ws_glyphs == 0 && stats.unmapped_glyphs >= 5)
        || (stats.total_glyphs >= 20 && stats.unmapped_glyphs.saturating_mul(2) > stats.total_glyphs)
        || (non_ws_chars == 0 && stats.unmapped_glyphs >= 5)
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
