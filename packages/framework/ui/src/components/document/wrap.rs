//! O(N) text advance estimation and word/character wrapping for paginated documents
//! ([`estimate_text_width`], [`wrap_text_lines`]).
//!
//! Preserves leading and internal spaces for [`PdfFont::Mono`] code blocks, keeps whitespace-only
//! lines as empty lines, and hard-breaks overly long single tokens at valid UTF-8 character
//! boundaries with zero per-word `format!` allocations.

use super::types::{finite_pos, PdfFont};

#[inline]
pub(crate) fn estimate_char_width(ch: char, font: PdfFont, font_size: f32) -> f32 {
    if matches!(font, PdfFont::Mono) {
        return font_size * 0.60;
    }
    let scale = if matches!(font, PdfFont::SansBold) { 1.05 } else { 1.0 };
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

/// Estimates rendered horizontal advance width (in points) of `text` in `font` at `font_size`.
#[inline]
pub fn estimate_text_width(text: &str, font: PdfFont, font_size: f32) -> f32 {
    let size = finite_pos(font_size, 10.5);
    if matches!(font, PdfFont::Mono) {
        return text.chars().count() as f32 * size * 0.60;
    }
    let mut width = 0.0_f32;
    for ch in text.chars() {
        width += estimate_char_width(ch, font, size);
    }
    width
}

fn push_hard_wrapped(
    token: &str,
    font: PdfFont,
    size: f32,
    limit: f32,
    out: &mut Vec<String>,
) -> (String, f32) {
    let mut chunk = String::new();
    let mut chunk_w = 0.0_f32;
    for ch in token.chars() {
        let cw = estimate_char_width(ch, font, size);
        if chunk_w + cw > limit && !chunk.is_empty() {
            out.push(std::mem::take(&mut chunk));
            chunk_w = 0.0;
        }
        chunk.push(ch);
        chunk_w += cw;
    }
    (chunk, chunk_w)
}

fn wrap_mono_line(line: &str, size: f32, limit: f32, out: &mut Vec<String>) {
    let ch_w = size * 0.60;
    let max_chars = ((limit / ch_w).floor().max(1.0)) as usize;
    let mut current = String::new();
    let mut count = 0usize;
    for ch in line.chars() {
        let expanded = if ch == '\t' { "    " } else { "" };
        if !expanded.is_empty() {
            for sp in expanded.chars() {
                if count >= max_chars && !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                    count = 0;
                }
                current.push(sp);
                count += 1;
            }
        } else {
            if count >= max_chars && !current.is_empty() {
                out.push(std::mem::take(&mut current));
                count = 0;
            }
            current.push(ch);
            count += 1;
        }
    }
    out.push(current);
}

/// Word-wraps `text` in O(N) into lines fitting within `max_width` points, preserving explicit `\n`
/// newlines, preserving leading/internal whitespace for [`PdfFont::Mono`] code blocks, emitting
/// empty strings for whitespace-only lines, and safely splitting overly long single words at UTF-8
/// character boundaries.
pub fn wrap_text_lines(text: &str, font: PdfFont, font_size: f32, max_width: f32) -> Vec<String> {
    let size = finite_pos(font_size, 10.5);
    let limit = finite_pos(max_width, 72.0);
    let space_w = estimate_char_width(' ', font, size);
    let mut out = Vec::new();

    for raw_line in text.split('\n') {
        let trimmed_cr = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if trimmed_cr.is_empty() {
            out.push(String::new());
            continue;
        }
        if matches!(font, PdfFont::Mono) {
            wrap_mono_line(trimmed_cr, size, limit, &mut out);
            continue;
        }
        let mut current = String::new();
        let mut cur_w = 0.0_f32;
        let mut saw_word = false;

        for word in trimmed_cr.split_whitespace() {
            saw_word = true;
            let word_w = estimate_text_width(word, font, size);
            if current.is_empty() {
                if word_w <= limit {
                    current.push_str(word);
                    cur_w = word_w;
                } else {
                    let (rem, rw) = push_hard_wrapped(word, font, size, limit, &mut out);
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
                    let (rem, rw) = push_hard_wrapped(word, font, size, limit, &mut out);
                    current = rem;
                    cur_w = rw;
                }
            }
        }
        if !saw_word {
            // Preserve whitespace-only line as a blank line instead of dropping it.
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
