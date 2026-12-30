//! O(N) text advance estimation and word/character wrapping for paginated documents
//! ([`estimate_text_width`], [`wrap_text_lines`], [`wrap_text_lines_with_ttf`]).
//!
//! Uses real TrueType `hmtx` glyph advances when embedded font bytes are provided, and falls back
//! to a CJK/Fullwidth/Emoji-aware width model (`~1.0em` for East Asian Wide & Emoji characters)
//! so non-ASCII lines wrap cleanly inside the page content box.

use nativeview_engine::editing::grapheme_indices;
use ttf_parser::{Face, GlyphId};

use super::pdf::subset::metrics_face;
use super::types::{PdfFont, finite_pos};

/// Returns `true` for East Asian Wide / Fullwidth ideographs, Kana, Hangul, CJK punctuation, and
/// pictographic Emoji that occupy ~1.0 em rather than narrow Latin advance widths.
#[inline]
pub(crate) fn is_wide_char(ch: char) -> bool {
    let cp = ch as u32;
    matches!(
        cp,
        0x1100..=0x115F
            | 0x231A..=0x231B
            | 0x2329..=0x232A
            | 0x2600..=0x27BF
            | 0x2E80..=0x303E
            | 0x3041..=0x33FF
            | 0x3400..=0x4DBF
            | 0x4E00..=0xA4CF
            | 0xAC00..=0xD7A3
            | 0xF900..=0xFAFF
            | 0xFE10..=0xFE19
            | 0xFE30..=0xFE6F
            | 0xFF01..=0xFF60
            | 0xFFE0..=0xFFE6
            | 0x1F300..=0x1FAFF
            | 0x20000..=0x3FFFD
    )
}

#[inline]
pub(crate) fn estimate_char_width(ch: char, font: PdfFont, font_size: f32) -> f32 {
    if is_wide_char(ch) {
        return font_size * 1.00;
    }
    if matches!(font, PdfFont::Mono) {
        return font_size * 0.60;
    }
    let scale = if matches!(font, PdfFont::SansBold) {
        1.05
    } else {
        1.0
    };
    let adv = match ch {
        ' ' => 0.28,
        'i' | 'l' | 'I' | '!' | '|' | '.' | ',' | ':' | ';' | '\'' => 0.28,
        'f' | 'j' | 'r' | 't' | '(' | ')' | '[' | ']' | '-' => 0.36,
        'm' | 'w' | 'M' | 'W' | '@' | '%' => 0.80,
        'A'..='Z' => 0.64,
        _ if !ch.is_ascii() => 0.62,
        _ => 0.52,
    };
    adv * font_size * scale
}

#[inline]
fn char_width(ch: char, font: PdfFont, size: f32, face: Option<&Face<'_>>) -> f32 {
    if let Some(f) = face {
        let upem = f32::from(f.units_per_em());
        if upem > 0.0 {
            let gid = f.glyph_index(ch).unwrap_or(GlyphId(0));
            let adv = f.glyph_hor_advance(gid).unwrap_or(0);
            return (f32::from(adv) / upem) * size;
        }
    }
    estimate_char_width(ch, font, size)
}

/// Estimates rendered horizontal advance width (in points) of `text` in `font` at `font_size`.
#[inline]
pub fn estimate_text_width(text: &str, font: PdfFont, font_size: f32) -> f32 {
    let size = finite_pos(font_size, 10.5);
    text_width(text, font, size, None)
}

fn cluster_width(cluster: &str, font: PdfFont, size: f32, face: Option<&Face<'_>>) -> f32 {
    if face.is_some() {
        cluster
            .chars()
            .map(|ch| char_width(ch, font, size, face))
            .sum()
    } else {
        cluster
            .chars()
            .next()
            .filter(|ch| !nativeview_abi::is_zero_width_or_invisible_format(*ch))
            .map_or(0., |ch| estimate_char_width(ch, font, size))
    }
}

fn text_width(text: &str, font: PdfFont, size: f32, face: Option<&Face<'_>>) -> f32 {
    grapheme_indices(text)
        .map(|(_, cluster)| cluster_width(cluster, font, size, face))
        .sum()
}

fn push_hard_wrapped(
    token: &str,
    font: PdfFont,
    size: f32,
    limit: f32,
    face: Option<&Face<'_>>,
    out: &mut Vec<String>,
) -> (String, f32) {
    let mut chunk = String::new();
    let mut chunk_w = 0.0_f32;
    for (_, cluster) in grapheme_indices(token) {
        let cw = cluster_width(cluster, font, size, face);
        if chunk_w + cw > limit && !chunk.is_empty() {
            out.push(std::mem::take(&mut chunk));
            chunk_w = 0.0;
        }
        chunk.push_str(cluster);
        chunk_w += cw;
    }
    (chunk, chunk_w)
}

fn wrap_mono_line(
    line: &str,
    size: f32,
    limit: f32,
    face: Option<&Face<'_>>,
    out: &mut Vec<String>,
) {
    let mut current = String::new();
    let mut cur_w = 0.0_f32;
    for (_, cluster) in grapheme_indices(line) {
        let (piece, count) = if cluster == "\t" {
            (" ", 4)
        } else {
            (cluster, 1)
        };
        let cw = cluster_width(piece, PdfFont::Mono, size, face);
        for _ in 0..count {
            if cur_w + cw > limit + 1e-3 && !current.is_empty() {
                out.push(std::mem::take(&mut current));
                cur_w = 0.;
            }
            current.push_str(piece);
            cur_w += cw;
        }
    }
    out.push(current);
}

/// Word-wraps `text` in O(N) into lines fitting within `max_width` points, preserving explicit `\n`
/// newlines, preserving leading/internal whitespace for [`PdfFont::Mono`] code blocks, emitting
/// empty strings for whitespace-only lines, and safely splitting overly long single words or wide
/// CJK/emoji runs at extended grapheme boundaries.
pub fn wrap_text_lines(text: &str, font: PdfFont, font_size: f32, max_width: f32) -> Vec<String> {
    wrap_text_lines_with_ttf(text, font, font_size, max_width, None)
}

/// Word-wraps `text` using actual TrueType `hmtx` advance widths from `ttf_bytes` when valid,
/// falling back cleanly to the CJK/emoji-aware estimator otherwise.
pub fn wrap_text_lines_with_ttf(
    text: &str,
    font: PdfFont,
    font_size: f32,
    max_width: f32,
    ttf_bytes: Option<&[u8]>,
) -> Vec<String> {
    let size = finite_pos(font_size, 10.5);
    let limit = finite_pos(max_width, 72.0);
    let face = ttf_bytes.and_then(metrics_face);
    let space_w = char_width(' ', font, size, face.as_ref());
    let mut out = Vec::new();

    for raw_line in text.split('\n') {
        let trimmed_cr = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if trimmed_cr.is_empty() {
            out.push(String::new());
            continue;
        }
        if matches!(font, PdfFont::Mono) {
            wrap_mono_line(trimmed_cr, size, limit, face.as_ref(), &mut out);
            continue;
        }
        let mut current = String::new();
        let mut cur_w = 0.0_f32;
        let mut saw_word = false;

        for word in trimmed_cr.split_whitespace() {
            saw_word = true;
            let word_w = text_width(word, font, size, face.as_ref());
            if current.is_empty() {
                if word_w <= limit {
                    current.push_str(word);
                    cur_w = word_w;
                } else {
                    let (rem, rw) =
                        push_hard_wrapped(word, font, size, limit, face.as_ref(), &mut out);
                    current = rem;
                    cur_w = rw;
                }
            } else if cur_w + space_w + word_w <= limit {
                current.push(' ');
                current.push_str(word);
                cur_w += space_w + word_w;
            } else {
                out.push(std::mem::take(&mut current));
                if word_w <= limit {
                    current.push_str(word);
                    cur_w = word_w;
                } else {
                    let (rem, rw) =
                        push_hard_wrapped(word, font, size, limit, face.as_ref(), &mut out);
                    current = rem;
                    cur_w = rw;
                }
            }
        }
        if !saw_word {
            out.push(String::new());
        } else if !current.is_empty() {
            out.push(current);
        }
    }

    if out.is_empty() {
        out.push(String::new());
    }
    out
}
