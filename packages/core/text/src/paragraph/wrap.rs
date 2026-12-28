//! CSS `text-wrap: balance | pretty` line-width optimization for `cosmic-text` paragraphs.
//!
//! - `TextWrap::Balance`: binary-searches the tightest wrap width in `[0.25 * max_w, max_w]` that
//!   preserves the natural line count (for 2..=6 lines, matching Chromium/WebKit heading balance).
//! - `TextWrap::Pretty`: when a multi-line paragraph ends with a short orphan line (`< 35%` of
//!   the preceding line width), narrows the wrap width gently without adding lines so the last
//!   two lines rebalance cleanly.

use cosmic_text::Buffer;
use nativeview_abi::NvTextParagraphView;
use nativeview_tables::tables::TextWrap;

use crate::fallback::FontSystemSlot;

/// Maximum lines eligible for `text-wrap: balance` (matches CSS Text 4 / browser cap).
const MAX_BALANCE_LINES: usize = 6;
/// Maximum lines eligible for `text-wrap: pretty` multi-pass orphan reduction.
const MAX_PRETTY_LINES: usize = 128;
/// Binary search iterations for `text-wrap: balance` (`<= 0.4%` width resolution).
const BALANCE_ITERS: usize = 8;

#[inline]
fn count_buffer_lines_unclamped(buffer: &Buffer) -> (usize, f32, f32) {
    let mut lines = 0usize;
    let mut prev_w = 0.0f32;
    let mut last_w = 0.0f32;
    for lr in buffer.layout_runs() {
        prev_w = last_w;
        last_w = if lr.line_w.is_finite() { lr.line_w } else { 0.0 };
        lines += 1;
    }
    (lines, prev_w, last_w)
}

/// Applies CSS `text-wrap: balance | pretty` refinement to an already-shaped `buffer` when
/// `wrap_width` is definite and finite. Always measures true unclamped line counts during probes
/// so `max_lines` clamping never collapses balance width toward 25%.
pub(super) fn refine_buffer_text_wrap(
    font_system: &mut FontSystemSlot,
    buffer: &mut Buffer,
    view: &NvTextParagraphView,
    wrap_width: Option<f32>,
    max_height: Option<f32>,
) {
    let Some(mw) = wrap_width.filter(|w| w.is_finite() && *w > 1.0) else {
        return;
    };
    let mode = TextWrap::from_word(u32::from(view.text_wrap));
    if !matches!(mode, TextWrap::Balance | TextWrap::Pretty) {
        return;
    }

    // Temporarily lift `max_height` if clamped so we observe the true unclamped line count.
    if max_height.is_some() {
        buffer.set_size(Some(mw), None);
        buffer.shape_until_scroll(&mut font_system.fs, false);
    }
    let (base_lines, prev_w, last_w) = count_buffer_lines_unclamped(buffer);
    if base_lines < 2 {
        if max_height.is_some() {
            buffer.set_size(Some(mw), max_height);
            buffer.shape_until_scroll(&mut font_system.fs, false);
        }
        return;
    }

    match mode {
        TextWrap::Balance => {
            if base_lines > MAX_BALANCE_LINES {
                if max_height.is_some() {
                    buffer.set_size(Some(mw), max_height);
                    buffer.shape_until_scroll(&mut font_system.fs, false);
                }
                return;
            }
            let mut lo = (mw * 0.25).max(1.0);
            let mut hi = mw;
            for _ in 0..BALANCE_ITERS {
                let mid = 0.5 * (lo + hi);
                buffer.set_size(Some(mid), None);
                buffer.shape_until_scroll(&mut font_system.fs, false);
                let (lines, _, _) = count_buffer_lines_unclamped(buffer);
                if lines <= base_lines {
                    hi = mid;
                } else {
                    lo = mid;
                }
            }
            buffer.set_size(Some(hi), max_height);
            buffer.shape_until_scroll(&mut font_system.fs, false);
        }
        TextWrap::Pretty => {
            if base_lines > MAX_PRETTY_LINES || prev_w <= 1.0 || last_w >= prev_w * 0.35 {
                if max_height.is_some() {
                    buffer.set_size(Some(mw), max_height);
                    buffer.shape_until_scroll(&mut font_system.fs, false);
                }
                return;
            }
            // Deterministic monotonic scan over gentle width reductions (never binary-searching
            // a non-monotonic orphan predicate): pick the widest width preserving `base_lines`
            // that pulls at least one word onto the final line and maximizes orphan fill.
            let mut best_w = mw;
            let mut best_last = last_w;
            for frac in [0.95f32, 0.90, 0.85, 0.80, 0.75, 0.70] {
                let cand = (mw * frac).max(1.0);
                buffer.set_size(Some(cand), None);
                buffer.shape_until_scroll(&mut font_system.fs, false);
                let (lines, pw, lw) = count_buffer_lines_unclamped(buffer);
                if lines < 2 || lines > base_lines {
                    break;
                }
                if pw > 0.0 && lw > best_last {
                    best_last = lw;
                    best_w = cand;
                    if lw >= pw * 0.35 {
                        break;
                    }
                }
            }
            buffer.set_size(Some(best_w), max_height);
            buffer.shape_until_scroll(&mut font_system.fs, false);
        }
        _ => {}
    }
}
