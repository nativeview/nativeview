//! Shared text-input geometry re-exports plus Skia BiDi selection rectangle computation.

use nativeview_backend_skia::CosmicTextEngine;
use nativeview_engine::editing::{clamp_grapheme_boundary, grapheme_count};
use nativeview_engine::LayoutRect;

pub use nativeview_text_input::editing::geometry::{
    compute_caret_raw_rect, compute_ime_cursor_rect, compute_text_input_inner_rect,
    compute_text_input_scroll_x, cursor_byte_index_at_local_x, is_multiline_node,
    is_read_only_node, is_secure_node, is_text_input_node, max_length_of, measure_caret_advance,
    raw_text_input_value, resolved_font_family, resolved_font_size, resolved_typography,
    sanitize_scale, snap_caret_rect, CARET_WIDTH, DEFAULT_TEXT_INPUT_FONT_SIZE,
};

/// Computes BiDi-aware selection highlight rectangles for UTF-8 range `start..end`, clipped to `text_rect`.
#[allow(clippy::too_many_arguments)]
pub fn selection_rects_for_range(
    text_engine: &CosmicTextEngine,
    committed: &str,
    start: usize,
    end: usize,
    font_size: f32,
    font_weight: u16,
    is_secure: bool,
    text_rect: LayoutRect,
    scroll_x: f32,
) -> Vec<LayoutRect> {
    if committed.is_empty() || start >= end {
        return Vec::new();
    }
    let s = clamp_grapheme_boundary(committed, start);
    let e = clamp_grapheme_boundary(committed, end);
    if s >= e {
        return Vec::new();
    }
    let spans: Vec<(f32, f32)> = if is_secure {
        let bullets = "•".repeat(grapheme_count(committed));
        let bs = "•".repeat(grapheme_count(&committed[..s])).len();
        let be = "•".repeat(grapheme_count(&committed[..e])).len();
        let shaped = text_engine.shape_single_line(&bullets, font_size, font_weight);
        shaped.selection_spans_for_range(&bullets, bs, be)
    } else {
        let shaped = text_engine.shape_single_line(committed, font_size, font_weight);
        shaped.selection_spans_for_range(committed, s, e)
    };
    let line_h = (font_size * 1.35).min(text_rect.height);
    spans
        .into_iter()
        .filter_map(|(x_left, width)| {
            let sx0 = (text_rect.x + x_left - scroll_x).max(text_rect.x);
            let sx1 =
                (text_rect.x + x_left + width - scroll_x).min(text_rect.x + text_rect.width);
            (sx1 > sx0).then_some(LayoutRect {
                x: sx0,
                y: text_rect.y,
                width: sx1 - sx0,
                height: line_h,
            })
        })
        .collect()
}
