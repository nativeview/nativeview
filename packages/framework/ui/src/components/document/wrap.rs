//! O(N) text advance widths and word/character wrapping for paginated documents
//! ([`estimate_text_width`], [`wrap_text_lines`], [`wrap_text_lines_with_ttf`]).
//!
//! Uses the glyph advances of the embedded TrueType font, or the exact widths of the built-in fonts
//! (`winansi`). A wide character the built-in fonts lack takes one em, so that CJK and
//! emoji have the room a preview needs to show them.

use nativeview_engine::editing::grapheme_indices;

use super::chars::{is_breaking_space, is_wide_char};
use super::pdf::subset::TrueType;
use super::types::{PdfFont, finite_pos};
use super::winansi::printed_width;

/// Returns the horizontal advance width (in points) of `text` in the built-in `font` at `font_size`.
#[inline]
pub fn estimate_text_width(text: &str, font: PdfFont, font_size: f32) -> f32 {
    let size = finite_pos(font_size, 10.5);
    text_width(text, font, size, None)
}

fn text_width(text: &str, font: PdfFont, size: f32, face: Option<&TrueType<'_>>) -> f32 {
    if let Some(face) = face {
        return face.text_width(text, size);
    }
    grapheme_indices(text)
        .map(|(_, cluster)| {
            let printed = printed_width(cluster, font, size);
            if cluster.starts_with(is_wide_char) {
                printed.max(size)
            } else {
                printed
            }
        })
        .sum()
}

fn push_hard_wrapped(
    token: &str,
    font: PdfFont,
    size: f32,
    limit: f32,
    face: Option<&TrueType<'_>>,
    out: &mut Vec<String>,
) -> (String, f32) {
    let mut chunk = String::new();
    let mut chunk_w = 0.0_f32;
    for (_, cluster) in grapheme_indices(token) {
        let cw = text_width(cluster, font, size, face);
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
    face: Option<&TrueType<'_>>,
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
        let cw = text_width(piece, PdfFont::Mono, size, face);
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
/// empty strings for whitespace-only lines, keeping words joined by no-break spaces together, and
/// safely splitting overly long single words or wide CJK/emoji runs at extended grapheme boundaries.
pub fn wrap_text_lines(text: &str, font: PdfFont, font_size: f32, max_width: f32) -> Vec<String> {
    wrap_lines(text, font, font_size, max_width, None)
}

/// Word-wraps `text` using actual TrueType `hmtx` advance widths from `ttf_bytes`, or the built-in
/// font's widths when the exporter could not embed that font either.
pub fn wrap_text_lines_with_ttf(
    text: &str,
    font: PdfFont,
    font_size: f32,
    max_width: f32,
    ttf_bytes: Option<&[u8]>,
) -> Vec<String> {
    let face = ttf_bytes.and_then(TrueType::parse);
    wrap_lines(text, font, font_size, max_width, face.as_ref())
}

pub(crate) fn wrap_lines(
    text: &str,
    font: PdfFont,
    font_size: f32,
    max_width: f32,
    face: Option<&TrueType<'_>>,
) -> Vec<String> {
    let size = finite_pos(font_size, 10.5);
    let limit = finite_pos(max_width, 72.0);
    let space_w = text_width(" ", font, size, face);
    let mut out = Vec::new();

    for raw_line in text.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if matches!(font, PdfFont::Mono) {
            wrap_mono_line(line, size, limit, face, &mut out);
            continue;
        }
        let mut current = String::new();
        let mut cur_w = 0.0_f32;
        for word in line
            .split(is_breaking_space)
            .filter(|word| !word.is_empty())
        {
            let word_w = text_width(word, font, size, face);
            if !current.is_empty() {
                if cur_w + space_w + word_w <= limit {
                    current.push(' ');
                    current.push_str(word);
                    cur_w += space_w + word_w;
                    continue;
                }
                out.push(std::mem::take(&mut current));
            }
            (current, cur_w) = if word_w <= limit {
                (word.to_owned(), word_w)
            } else {
                push_hard_wrapped(word, font, size, limit, face, &mut out)
            };
        }
        out.push(current);
    }
    out
}
