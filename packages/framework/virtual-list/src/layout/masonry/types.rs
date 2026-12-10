//! Configuration and placement types for [`super::MasonryLayout`].

use crate::layout::grid::GridColumns;
use crate::layout::{Axis, InlineDirection, MultiColumnSync, resolve_column_count};
use crate::px::{Px16, Px16Sum};
use crate::size_model::SizeModel;

/// Column assignment policy for [`super::MasonryLayout`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum MasonryPlacement {
    /// Places each item in the column (or contiguous span window) with the smallest current end
    /// offset, balancing column heights.
    #[default]
    ShortestColumn,
    /// Places items sequentially across columns in round-robin order.
    Sequential,
}

/// Configuration for [`super::MasonryLayout`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MasonryLayoutConfig {
    /// Primary scroll axis (`Vertical` or `Horizontal`).
    pub axis: Axis,
    /// Inline direction (`Ltr` or `Rtl`).
    pub direction: InlineDirection,
    /// Fixed or responsive column specification.
    pub columns: GridColumns,
    /// Column assignment algorithm (`ShortestColumn` or `Sequential`).
    pub placement: MasonryPlacement,
    /// Main-axis gap between consecutive items in the same column.
    pub main_gap_px16: Px16,
    /// Cross-axis gap between adjacent columns.
    pub cross_gap_px16: Px16,
    /// Leading main-axis padding.
    pub padding_start_px16: Px16,
    /// Trailing main-axis padding.
    pub padding_end_px16: Px16,
    /// Leading cross-axis padding.
    pub cross_padding_start_px16: Px16,
    /// Trailing cross-axis padding.
    pub cross_padding_end_px16: Px16,
}

impl Default for MasonryLayoutConfig {
    fn default() -> Self {
        Self {
            axis: Axis::Vertical,
            direction: InlineDirection::Ltr,
            columns: GridColumns::Fixed(2),
            placement: MasonryPlacement::ShortestColumn,
            main_gap_px16: Px16::ZERO,
            cross_gap_px16: Px16::ZERO,
            padding_start_px16: Px16::ZERO,
            padding_end_px16: Px16::ZERO,
            cross_padding_start_px16: Px16::ZERO,
            cross_padding_end_px16: Px16::ZERO,
        }
    }
}

impl MasonryLayoutConfig {
    /// Resolves the active column count (`>= 1`) for `viewport_cross_px16`.
    #[inline]
    pub fn resolve_columns(&self, viewport_cross_px16: Px16) -> usize {
        resolve_column_count(
            self.columns,
            viewport_cross_px16,
            self.cross_padding_start_px16,
            self.cross_padding_end_px16,
            self.cross_gap_px16,
        )
    }
}

/// O(1)-indexed geometric placement of a single item in [`super::MasonryLayout`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MasonryItemRect {
    /// Logical main-axis start offset from content start.
    pub main_offset_px16: Px16Sum,
    /// Main-axis extent of this item.
    pub main_size_px16: Px16,
    /// Starting column track (`0..active_columns`).
    pub col_start: u16,
    /// Number of spanned column tracks (`1..=active_columns`).
    pub col_span: u16,
}

impl MasonryItemRect {
    /// Logical main-axis end offset (`main_offset_px16 + main_size_px16`).
    #[inline(always)]
    pub const fn main_end_px16(&self) -> Px16Sum {
        self.main_offset_px16.saturating_add_px16(self.main_size_px16)
    }
}

impl MultiColumnSync for super::MasonryLayout {
    #[inline(always)]
    fn active_columns_val(&self) -> usize {
        self.active_columns
    }

    #[inline(always)]
    fn set_active_columns_val(&mut self, cols: usize) {
        self.active_columns = cols;
    }

    #[inline]
    fn resolve_columns_for(&self, viewport_cross_px16: Px16) -> usize {
        self.resolve_columns(viewport_cross_px16)
    }

    #[inline]
    fn sync_to_sizes(&mut self, sizes: &SizeModel) {
        self.sync(sizes);
    }

    #[inline]
    fn set_columns_for_viewport(&mut self, viewport_cross_px16: Px16, sizes: &SizeModel) -> bool {
        self.set_columns_for_width(viewport_cross_px16, sizes)
    }

    #[inline]
    fn resize_cross_axis_anchored(
        &mut self,
        new_cross_px16: Px16,
        sizes: &SizeModel,
        anchor_index: usize,
        anchor_edge_offset_px16: i64,
        viewport_main_px16: Px16,
    ) -> Option<Px16Sum> {
        self.resize_cross_axis(
            new_cross_px16,
            sizes,
            anchor_index,
            anchor_edge_offset_px16,
            viewport_main_px16,
        )
    }
}
