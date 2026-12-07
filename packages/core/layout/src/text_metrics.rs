//! Single-run text metrics ([`TextMetrics`]), caret geometry ([`CaretRect`]), and byte-offset
//! hit-test results ([`TextHitPosition`]), plus zero-allocation heuristic defaults shared by
//! [`crate::TextMeasurer`].

use crate::measure::{HeuristicTextMeasurer, TextMeasurer, TextStyle};

/// Detailed single-run text metrics returned by [`TextMeasurer::measure_metrics`], including
/// first/last alphabetic baselines and visual line count for baseline alignment and text editing.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TextMetrics {
    pub width: f32,
    pub height: f32,
    /// Distance from the top of the text box to the first line's alphabetic baseline (points).
    pub first_baseline: f32,
    /// Distance from the top of the text box to the last line's alphabetic baseline (points).
    pub last_baseline: f32,
    /// Number of laid-out visual lines (`0` for empty text).
    pub line_count: u32,
}

/// Visual caret box in content-box local coordinates returned by [`TextMeasurer::caret_rect`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct CaretRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// UTF-8 byte offset hit-test result returned by [`TextMeasurer::hit_test_offset`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TextHitPosition {
    /// UTF-8 byte offset clamped to a valid `char` boundary in `0..=text.len()`.
    pub byte_offset: usize,
    /// `true` when the point landed on the trailing half of the hit glyph or past line end.
    pub trailing: bool,
}

#[inline]
pub(crate) fn clamp_char_boundary(text: &str, byte_offset: usize) -> usize {
    let mut i = byte_offset.min(text.len());
    while i > 0 && !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}

#[inline]
fn heuristic_font_metrics(style: &TextStyle<&str>) -> (f32, f32, f32) {
    let fs = if style.font_size.is_finite() && style.font_size > 0.0 {
        style.font_size
    } else {
        HeuristicTextMeasurer::DEFAULT_FONT_SIZE
    };
    let sized = TextStyle { font_size: fs, ..*style };
    let char_w = (fs * HeuristicTextMeasurer::CHAR_WIDTH_FACTOR + style.letter_spacing).max(0.0);
    let line_h = sized
        .line_height_points()
        .unwrap_or(fs * HeuristicTextMeasurer::LINE_HEIGHT_FACTOR);
    (fs, char_w, line_h)
}

pub(crate) fn default_measure_metrics<M: TextMeasurer + ?Sized>(
    measurer: &M,
    text: &str,
    style: &TextStyle<&str>,
    max_width: Option<f32>,
) -> TextMetrics {
    let (width, height) = measurer.measure(text, style, max_width);
    if text.is_empty() || !height.is_finite() || height <= 0.0 {
        return TextMetrics {
            width,
            height,
            first_baseline: 0.0,
            last_baseline: 0.0,
            line_count: 0,
        };
    }
    let (fs, _, line_h) = heuristic_font_metrics(style);
    let mut line_count = (height / line_h).round().max(1.0) as u32;
    if style.max_lines > 0 {
        line_count = line_count.min(style.max_lines);
    }
    let baseline_in_line = ((line_h - fs) * 0.5 + fs * 0.80).clamp(0.0, line_h);
    let first_baseline = baseline_in_line.min(height);
    let last_baseline =
        (((line_count.saturating_sub(1)) as f32) * line_h + baseline_in_line).min(height);
    TextMetrics {
        width,
        height,
        first_baseline,
        last_baseline,
        line_count,
    }
}

pub(crate) fn heuristic_caret_rect(
    text: &str,
    style: &TextStyle<&str>,
    max_width: Option<f32>,
    byte_offset: usize,
) -> CaretRect {
    let (_, char_w, line_h) = heuristic_font_metrics(style);
    let target = clamp_char_boundary(text, byte_offset);
    let wrap_mw = max_width
        .filter(|mw| style.wraps() && mw.is_finite() && *mw > 0.0)
        .map(|mw| (mw, (mw * 1e-5).max(1e-5)));
    let mut line_idx = 0u32;
    let mut col_x = 0.0f32;
    for ch in text[..target].chars() {
        if ch == '\n' {
            line_idx = line_idx.saturating_add(1);
            col_x = 0.0;
        } else if let Some((mw, eps)) = wrap_mw
            && col_x > 0.0
            && col_x + char_w > mw + eps
        {
            line_idx = line_idx.saturating_add(1);
            col_x = char_w;
        } else {
            col_x += char_w;
        }
    }
    if style.max_lines > 0 {
        line_idx = line_idx.min(style.max_lines - 1);
    }
    CaretRect {
        x: col_x,
        y: line_idx as f32 * line_h,
        width: 1.0,
        height: line_h,
    }
}

pub(crate) fn heuristic_hit_test_offset(
    text: &str,
    style: &TextStyle<&str>,
    max_width: Option<f32>,
    local_x: f32,
    local_y: f32,
) -> TextHitPosition {
    if text.is_empty() || !local_x.is_finite() || !local_y.is_finite() {
        return TextHitPosition::default();
    }
    let (_, char_w, line_h) = heuristic_font_metrics(style);
    let mut target_line = if local_y <= 0.0 {
        0u32
    } else {
        (local_y / line_h).floor() as u32
    };
    if style.max_lines > 0 {
        target_line = target_line.min(style.max_lines - 1);
    }
    let wrap_mw = max_width
        .filter(|mw| style.wraps() && mw.is_finite() && *mw > 0.0)
        .map(|mw| (mw, (mw * 1e-5).max(1e-5)));

    let mut line_idx = 0u32;
    let mut col_x = 0.0f32;
    let mut target_line_end: Option<usize> = None;
    for (idx, ch) in text.char_indices() {
        if ch == '\n' {
            if line_idx == target_line {
                return TextHitPosition {
                    byte_offset: idx,
                    trailing: local_x > col_x,
                };
            }
            line_idx = line_idx.saturating_add(1);
            col_x = 0.0;
            continue;
        }
        if let Some((mw, eps)) = wrap_mw
            && col_x > 0.0
            && col_x + char_w > mw + eps
        {
            if line_idx == target_line {
                return TextHitPosition {
                    byte_offset: idx,
                    trailing: true,
                };
            }
            line_idx = line_idx.saturating_add(1);
            col_x = 0.0;
        }
        let next_idx = idx + ch.len_utf8();
        if line_idx == target_line {
            if local_x < col_x + char_w * 0.5 {
                return TextHitPosition {
                    byte_offset: idx,
                    trailing: false,
                };
            }
            if local_x < col_x + char_w {
                return TextHitPosition {
                    byte_offset: next_idx,
                    trailing: true,
                };
            }
            target_line_end = Some(next_idx);
        }
        col_x += char_w;
    }
    TextHitPosition {
        byte_offset: target_line_end.unwrap_or(text.len()),
        trailing: local_x > 0.0,
    }
}
