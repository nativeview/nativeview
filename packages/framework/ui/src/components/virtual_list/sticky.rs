//! Pure, zero-allocation sticky pushing section headers for [`RowHeights`] lists and grids.
//!
//! Given a sorted slice of section-header row indices `header_rows` (e.g. `[0, 12, 47, ...]`)
//! and the current `scroll_offset`, [`compute_sticky_header`] finds the active section header
//! in **O(log S)** (`S = header_rows.len()`) and computes the exact `translate_y_px` push-out
//! offset as the next section header collides with its bottom edge (matching iOS
//! `UITableViewStylePlain` / CSS sticky section push).

use super::engine::{clamp_scroll, RowHeights};

/// Active sticky section header geometry at the current scroll offset.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StickyHeaderState {
    /// Zero-based index into `header_rows`.
    pub section_index: usize,
    /// Row index of the active section header inside [`RowHeights`].
    pub row_index: usize,
    /// Height of the active section header row in logical pixels.
    pub header_height_px: u32,
    /// Vertical translation in logical pixels (`0.0` while pinned at the top edge, negative
    /// `[-header_height_px, 0.0)` while being smoothly pushed upward by the next section header).
    pub translate_y_px: f32,
}

/// Computes the active sticky pushing section header for `scroll_offset` in **O(log S)** time
/// and **zero heap allocations**.
///
/// `header_rows` must be sorted in strictly ascending order; out-of-range row indices
/// (`>= heights.len()`) are ignored cleanly.
///
/// Returns `None` when `heights` or `header_rows` is empty, or when `scroll_offset` is still
/// strictly above the first section header (`header_rows[0] > 0` and
/// `scroll_offset < heights.offset_of(header_rows[0])`).
pub fn compute_sticky_header(
    heights: &RowHeights,
    header_rows: &[usize],
    scroll_offset: f64,
    viewport_height: f64,
) -> Option<StickyHeaderState> {
    let row_len = heights.len();
    if row_len == 0 || header_rows.is_empty() {
        return None;
    }
    // Trim any out-of-range trailing header indices cleanly.
    let valid_end = header_rows.partition_point(|&r| r < row_len);
    let headers = &header_rows[..valid_end];
    if headers.is_empty() {
        return None;
    }

    let scroll = clamp_scroll(scroll_offset, heights.total_height(), viewport_height);
    let first_top = heights.offset_of(headers[0]) as f64;
    if scroll + f64::EPSILON < first_top {
        return None;
    }

    // Last header whose top offset is `<= scroll`.
    let past = headers.partition_point(|&r| (heights.offset_of(r) as f64) <= scroll + f64::EPSILON);
    let section_index = past.saturating_sub(1);
    let row_index = headers[section_index];
    let header_height_px = heights.row_height(row_index);
    let header_h = f64::from(header_height_px);

    let translate_y_px = if let Some(&next_row) = headers.get(section_index + 1) {
        let next_top = heights.offset_of(next_row) as f64;
        let gap = next_top - scroll;
        if gap < header_h {
            (gap - header_h).clamp(-header_h, 0.0) as f32
        } else {
            0.0
        }
    } else {
        0.0
    };

    Some(StickyHeaderState {
        section_index,
        row_index,
        header_height_px,
        translate_y_px,
    })
}
