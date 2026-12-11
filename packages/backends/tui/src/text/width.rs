//! Unicode grapheme display width helpers (`unicode-width 0.2` + `unicode-segmentation`) with
//! Mode 2027 grapheme-cluster awareness and terminal-accurate edge cases (CJK, emoji ZWJ, VS16,
//! combining marks, halfwidth katakana voiced marks `U+FF9E`/`U+FF9F`).

use unicode_segmentation::UnicodeSegmentation;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// Returns the terminal cell width (`0`, `1`, or `2`) of a single extended grapheme cluster `g`.
///
/// When `mode_2027` is enabled (DEC private mode `?2027`), ZWJ emoji clusters and VS16 sequences
/// are treated as single grapheme clusters of width 2; otherwise legacy `wcwidth` heuristics apply
/// while still clamping VS16 emoji presentation and fixing `U+FF9E`/`U+FF9F` katakana marks.
#[inline]
pub fn grapheme_width(g: &str, mode_2027: bool) -> u8 {
    if g.is_empty() {
        return 0;
    }
    // Single-byte ASCII fast path (covers >95% of UI text in 2 instructions).
    if g.len() == 1 {
        let b = g.as_bytes()[0];
        return if b < 0x20 || b == 0x7F { 0 } else { 1 };
    }

    let mut chars = g.chars();
    let Some(first) = chars.next() else {
        return 0;
    };
    if first.is_control() {
        return 0;
    }

    // Halfwidth katakana voiced/semi-voiced marks (`U+FF9E`/`U+FF9F`) occupy 1 column on real
    // terminals even when clustered with a base halfwidth katakana character.
    if g.ends_with('\u{FF9E}') || g.ends_with('\u{FF9F}') {
        let base_w = first.width().unwrap_or(0);
        return if g.chars().count() == 1 {
            1
        } else {
            (base_w.saturating_add(1)).min(2) as u8
        };
    }

    // ZWJ emoji sequences (e.g. family emoji, skin-tone professions): 2 cells under Mode 2027.
    if g.contains('\u{200D}') {
        let w = UnicodeWidthStr::width(g);
        if mode_2027 {
            return if w == 0 { 0 } else { 2 };
        }
        return w.min(2) as u8;
    }

    // Variation Selector-16 (`U+FE0F`) promotes text-default pictographs (e.g. ❤️, ⚡️) to 2-cell
    // emoji presentation on modern terminals.
    if g.contains('\u{FE0F}') {
        let base_w = first.width().unwrap_or(0);
        if base_w > 0 {
            return 2;
        }
    }

    // Variation Selector-15 (`U+FE0E`) forces narrow text presentation (1 cell).
    if g.contains('\u{FE0E}') {
        let base_w = first.width().unwrap_or(0);
        return if base_w == 0 { 0 } else { 1 };
    }

    let w = UnicodeWidthStr::width(g);
    w.min(2) as u8
}

/// Returns the total terminal cell column width of `text`.
#[inline]
pub fn str_display_width(text: &str, mode_2027: bool) -> usize {
    if text.is_ascii() {
        return text
            .bytes()
            .filter(|&b| b >= 0x20 && b != 0x7F)
            .count();
    }
    text.graphemes(true)
        .map(|g| usize::from(grapheme_width(g, mode_2027)))
        .sum()
}

/// Truncates `text` to at most `max_cols` terminal display columns, appending `…` (1 column) when
/// truncated so wide CJK/emoji grapheme clusters never split or overflow their column budget.
pub fn truncate_to_display_cols(text: &str, max_cols: usize, mode_2027: bool) -> String {
    if max_cols == 0 {
        return String::new();
    }
    if str_display_width(text, mode_2027) <= max_cols {
        return text.to_owned();
    }
    if max_cols == 1 {
        return "…".to_owned();
    }
    let budget = max_cols - 1;
    let mut out = String::with_capacity(text.len().min(max_cols * 4));
    let mut used = 0usize;
    for g in text.graphemes(true) {
        let w = usize::from(grapheme_width(g, mode_2027));
        if used + w > budget {
            break;
        }
        out.push_str(g);
        used += w;
    }
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn width_edge_cases_cjk_zwj_vs16_combining_and_katakana() {
        // ASCII & control
        assert_eq!(grapheme_width("A", true), 1);
        assert_eq!(grapheme_width("\n", true), 0);
        assert_eq!(grapheme_width("\x1b", true), 0);

        // CJK wide chars
        assert_eq!(grapheme_width("界", true), 2);
        assert_eq!(str_display_width("hello世界", true), 9);

        // Combining marks: standalone = 0, attached to base = base width (1)
        assert_eq!(grapheme_width("\u{0301}", true), 0);
        assert_eq!(grapheme_width("e\u{0301}", true), 1);
        assert_eq!(str_display_width("cafe\u{0301}", true), 4);

        // Emoji ZWJ sequence
        let family = "👩\u{200D}👩\u{200D}👧\u{200D}👦";
        assert_eq!(grapheme_width(family, true), 2);
        assert_eq!(str_display_width(family, true), 2);

        // VS16 emoji presentation vs VS15 text presentation
        assert_eq!(grapheme_width("\u{2764}\u{FE0F}", true), 2);
        assert_eq!(grapheme_width("\u{2764}\u{FE0E}", true), 1);

        // Halfwidth katakana voiced mark
        assert_eq!(grapheme_width("\u{FF9E}", true), 1);
        assert_eq!(grapheme_width("\u{FF76}\u{FF9E}", true), 2);
    }
}
