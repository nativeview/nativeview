//! Pure, zero-allocation virtualized 2D grid state (`columns_for_width`, `VirtualGridSlice`,
//! `resolve_grid_row_heights`, `VirtualGridState`) and 2D keyboard navigation.

use std::ops::Range;

use super::engine::{clamp_scroll, sanitize_extent, RowHeights};
use super::state::{compute_scroll_to_index, ScrollAlign, VirtualSlice};

/// Computes responsive auto-fit column count (`>= 1`) for a grid viewport width, minimum item
/// width, and horizontal `column_gap`. Non-finite or non-positive widths safely return `1`.
#[inline]
pub fn columns_for_width(viewport_width: f32, min_item_width: f32, column_gap: f32) -> usize {
    if !viewport_width.is_finite()
        || !min_item_width.is_finite()
        || viewport_width <= 0.0
        || min_item_width <= 0.0
    {
        return 1;
    }
    let gap = if column_gap.is_finite() && column_gap > 0.0 {
        column_gap
    } else {
        0.0
    };
    let stride = min_item_width + gap;
    if stride <= 0.0 {
        return 1;
    }
    (((viewport_width + gap) / stride).floor() as usize).max(1)
}

/// Computed visible row + item window for a virtualized 2D grid.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VirtualGridSlice {
    /// Underlying row-level slice (`row_start..row_end`, exact `u64` spacers and total height).
    pub rows: VirtualSlice,
    /// Active column count (`>= 1`).
    pub columns: usize,
    /// Total number of items in the grid.
    pub item_count: usize,
    /// First mounted item index (`rows.start * columns`, clamped to `item_count`).
    pub item_start: usize,
    /// Exclusive end of mounted items (`(rows.end * columns).min(item_count)`).
    pub item_end: usize,
}

impl VirtualGridSlice {
    /// Empty grid slice returned for a zero-item grid.
    pub const EMPTY: Self = Self {
        rows: VirtualSlice::EMPTY,
        columns: 1,
        item_count: 0,
        item_start: 0,
        item_end: 0,
    };

    /// Item index range rendered inside `row_index` (empty if `row_index` is out of range).
    #[inline]
    pub fn row_item_range(&self, row_index: usize) -> Range<usize> {
        let cols = self.columns.max(1);
        let start = row_index.saturating_mul(cols).min(self.item_count);
        let end = start.saturating_add(cols).min(self.item_count);
        start..end
    }
}

/// Builds effective row heights for `item_count` across `columns` (`row_count = ceil(item_count / columns)`).
/// When `custom_row_heights` is provided and matches `row_count`, reuses it directly in O(1);
/// otherwise constructs a zero-alloc uniform [`RowHeights`].
#[inline]
pub fn resolve_grid_row_heights(
    item_count: usize,
    columns: usize,
    uniform_row_height: u32,
    custom_row_heights: Option<&RowHeights>,
) -> RowHeights {
    let cols = columns.max(1);
    let row_count = item_count.div_ceil(cols);
    if let Some(custom) = custom_row_heights
        && custom.len() == row_count
    {
        return custom.clone();
    }
    RowHeights::uniform(row_count, uniform_row_height.max(1))
}

/// Pure 2D grid keyboard navigation shared by [`VirtualGridState`] and [`super::VirtualGrid`].
pub(super) fn compute_grid_handle_key(
    row_heights: &RowHeights,
    item_count: usize,
    columns: usize,
    current_scroll: f64,
    viewport_height: f64,
    selected_item: Option<usize>,
    key: &str,
) -> Option<(usize, f64)> {
    if item_count == 0 || row_heights.is_empty() {
        return None;
    }
    let cols = columns.max(1);
    let last_item = item_count - 1;
    let vp = sanitize_extent(viewport_height);
    let cur = selected_item.unwrap_or(0).min(last_item);
    let cur_row = cur / cols;
    let cur_col = cur % cols;

    let next = match key {
        "ArrowRight" => {
            if selected_item.is_none() {
                0
            } else {
                (cur + 1).min(last_item)
            }
        }
        "ArrowLeft" => cur.saturating_sub(1),
        "ArrowDown" => {
            if selected_item.is_none() {
                0
            } else {
                cur.saturating_add(cols).min(last_item)
            }
        }
        "ArrowUp" => {
            if cur >= cols {
                cur - cols
            } else {
                cur
            }
        }
        "PageDown" => {
            let row_count = row_heights.len();
            if cur_row + 1 >= row_count {
                last_item
            } else {
                let target_px = (row_heights.offset_of(cur_row) as f64) + vp;
                let target_row = row_heights
                    .index_at_offset(target_px)
                    .max(cur_row + 1)
                    .min(row_count - 1);
                target_row
                    .saturating_mul(cols)
                    .saturating_add(cur_col)
                    .min(last_item)
            }
        }
        "PageUp" => {
            if cur_row == 0 {
                cur_col.min(last_item)
            } else {
                let target_px = ((row_heights.offset_of(cur_row) as f64) - vp).max(0.0);
                let target_row = row_heights.index_at_offset(target_px).min(cur_row - 1);
                target_row
                    .saturating_mul(cols)
                    .saturating_add(cur_col)
                    .min(last_item)
            }
        }
        "Home" => 0,
        "End" => last_item,
        _ => return None,
    };

    let next_row = next / cols;
    let next_scroll =
        compute_scroll_to_index(row_heights, current_scroll, vp, next_row, ScrollAlign::Nearest);
    Some((next, next_scroll))
}

/// Pure, testable virtualized 2D grid state with O(1)/O(log R) slicing and 2D keyboard navigation.
#[derive(Debug, Clone, PartialEq)]
pub struct VirtualGridState {
    /// Total number of logical items in the grid.
    pub item_count: usize,
    /// Active column count (`>= 1`).
    pub columns: usize,
    /// Per-row height table (`row_heights.len() == item_count.div_ceil(columns)`).
    pub row_heights: RowHeights,
    /// Visible viewport height in logical pixels.
    pub viewport_height: f64,
    /// Current clamped vertical scroll offset in logical pixels.
    pub scroll_offset: f64,
    /// Number of extra rows mounted above and below the visible window.
    pub overscan: usize,
    /// Currently selected item index for 2D keyboard navigation, if any.
    pub selected_item: Option<usize>,
}

impl VirtualGridState {
    /// Creates a uniform-row virtualized grid state scrolled to `0.0`.
    pub fn uniform(
        item_count: usize,
        columns: usize,
        row_height: u32,
        viewport_height: f64,
        overscan: usize,
    ) -> Self {
        let cols = columns.max(1);
        let row_heights = RowHeights::uniform(item_count.div_ceil(cols), row_height.max(1));
        Self {
            item_count,
            columns: cols,
            row_heights,
            viewport_height: sanitize_extent(viewport_height),
            scroll_offset: 0.0,
            overscan,
            selected_item: None,
        }
    }

    /// Creates a variable-row virtualized grid state backed by an explicit per-row [`RowHeights`].
    pub fn with_row_heights(
        item_count: usize,
        columns: usize,
        row_heights: RowHeights,
        viewport_height: f64,
        overscan: usize,
    ) -> Self {
        let cols = columns.max(1);
        Self {
            item_count,
            columns: cols,
            row_heights,
            viewport_height: sanitize_extent(viewport_height),
            scroll_offset: 0.0,
            overscan,
            selected_item: None,
        }
    }

    /// Clamps and stores a raw scroll offset.
    pub fn set_scroll_offset(&mut self, raw_offset: f64) -> f64 {
        let clamped = clamp_scroll(
            raw_offset,
            self.row_heights.total_height(),
            self.viewport_height,
        );
        self.scroll_offset = clamped;
        clamped
    }

    /// Computes the O(viewport) visible row and item slice in **zero heap allocations**.
    #[inline]
    pub fn slice(&self) -> VirtualGridSlice {
        if self.item_count == 0 {
            return VirtualGridSlice::EMPTY;
        }
        let cols = self.columns.max(1);
        let rows = self
            .row_heights
            .slice(self.scroll_offset, self.viewport_height, self.overscan);
        let item_start = rows.start.saturating_mul(cols).min(self.item_count);
        let item_end = rows.end.saturating_mul(cols).min(self.item_count);
        VirtualGridSlice {
            rows,
            columns: cols,
            item_count: self.item_count,
            item_start,
            item_end,
        }
    }

    /// Scrolls the viewport so `item_index`'s row satisfies `align`.
    pub fn scroll_to_item(&mut self, item_index: usize, align: ScrollAlign) -> f64 {
        if self.item_count == 0 {
            self.scroll_offset = 0.0;
            return 0.0;
        }
        let cols = self.columns.max(1);
        let row = item_index.min(self.item_count - 1) / cols;
        let next = compute_scroll_to_index(
            &self.row_heights,
            self.scroll_offset,
            self.viewport_height,
            row,
            align,
        );
        self.scroll_offset = next;
        next
    }

    /// Processes 2D keyboard navigation (`ArrowLeft`/`ArrowRight`/`ArrowUp`/`ArrowDown`/
    /// `PageUp`/`PageDown`/`Home`/`End`), updating `selected_item` and scrolling its row into view.
    pub fn handle_key(&mut self, key: &str) -> Option<usize> {
        if self.item_count == 0 {
            self.selected_item = None;
            return None;
        }
        let (next, next_scroll) = compute_grid_handle_key(
            &self.row_heights,
            self.item_count,
            self.columns,
            self.scroll_offset,
            self.viewport_height,
            self.selected_item,
            key,
        )?;
        self.selected_item = Some(next);
        self.scroll_offset = next_scroll;
        Some(next)
    }
}
