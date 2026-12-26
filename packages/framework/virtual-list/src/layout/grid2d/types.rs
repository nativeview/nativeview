//! Geometry, configuration, and slice summary types for [`super::Grid2DLayout`].

use crate::layout::InlineDirection;
use crate::px::{Px16, Px16Sum};

/// Logical `(row, col)` cell coordinate in a [`super::Grid2DLayout`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct CellCoord {
    /// Zero-based row index.
    pub row: usize,
    /// Zero-based column index.
    pub col: usize,
}

impl CellCoord {
    /// Creates a [`CellCoord`].
    #[inline(always)]
    pub const fn new(row: usize, col: usize) -> Self {
        Self { row, col }
    }
}

/// Pinning category of a placed 2D grid cell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CellPin {
    /// Regular body cell that scrolls along both axes.
    #[default]
    Scrollable,
    /// Pinned leading row cell (fixed vertically, scrolls horizontally).
    FrozenRow,
    /// Pinned leading column cell (fixed horizontally, scrolls vertically).
    FrozenCol,
    /// Intersection of frozen leading rows and frozen leading columns (fixed on both axes).
    FrozenCorner,
}

/// Computed geometric placement of a visible or frozen 2D grid cell.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PlacedCell {
    /// Logical `(row, col)` coordinate.
    pub coord: CellCoord,
    /// Pinning band for this cell.
    pub pin: CellPin,
    /// Natural unpinned X offset in content space (mirrored from the right edge when
    /// `direction == InlineDirection::Rtl`).
    pub x_px16: Px16Sum,
    /// Natural unpinned Y offset from content top.
    pub y_px16: Px16Sum,
    /// Effective X offset in content space after applying column pinning (mirrored when
    /// `direction == InlineDirection::Rtl`).
    pub pinned_x_px16: Px16Sum,
    /// Effective Y offset in content space after applying row pinning.
    pub pinned_y_px16: Px16Sum,
    /// Column width in `px16`.
    pub width_px16: Px16,
    /// Row height in `px16`.
    pub height_px16: Px16,
    /// Whether the row height comes from an explicit measurement.
    pub row_measured: bool,
    /// Whether the column width comes from an explicit measurement.
    pub col_measured: bool,
}

impl PlacedCell {
    /// Physical right edge in content space (`x_px16 + width_px16`).
    #[inline(always)]
    pub const fn right_px16(&self) -> Px16Sum {
        self.x_px16.saturating_add_px16(self.width_px16)
    }

    /// Natural logical bottom edge (`y_px16 + height_px16`).
    #[inline(always)]
    pub const fn bottom_px16(&self) -> Px16Sum {
        self.y_px16.saturating_add_px16(self.height_px16)
    }
}

/// Dual-axis viewport and overscan parameters for [`super::Grid2DLayout::compute_visible`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Viewport2D {
    /// Logical horizontal scroll offset in `px16`.
    pub scroll_x_px16: Px16Sum,
    /// Logical vertical scroll offset in `px16`.
    pub scroll_y_px16: Px16Sum,
    /// Visible viewport width in `px16`.
    pub viewport_width_px16: Px16,
    /// Visible viewport height in `px16`.
    pub viewport_height_px16: Px16,
    /// Extra scrollable rows to include before and after the visible row band.
    pub overscan_rows: usize,
    /// Extra scrollable columns to include before and after the visible column band.
    pub overscan_cols: usize,
    /// Optional directional pixel overscan before the visible row band.
    pub extra_rows_before_px16: Px16,
    /// Optional directional pixel overscan after the visible row band.
    pub extra_rows_after_px16: Px16,
    /// Optional directional pixel overscan before the visible column band.
    pub extra_cols_before_px16: Px16,
    /// Optional directional pixel overscan after the visible column band.
    pub extra_cols_after_px16: Px16,
}

impl Viewport2D {
    /// Constructs a [`Viewport2D`] with symmetric track-count overscan and zero directional pixel
    /// overscan.
    #[inline(always)]
    pub const fn new(
        scroll_x_px16: Px16Sum,
        scroll_y_px16: Px16Sum,
        viewport_width_px16: Px16,
        viewport_height_px16: Px16,
        overscan_rows: usize,
        overscan_cols: usize,
    ) -> Self {
        Self {
            scroll_x_px16,
            scroll_y_px16,
            viewport_width_px16,
            viewport_height_px16,
            overscan_rows,
            overscan_cols,
            extra_rows_before_px16: Px16::ZERO,
            extra_rows_after_px16: Px16::ZERO,
            extra_cols_before_px16: Px16::ZERO,
            extra_cols_after_px16: Px16::ZERO,
        }
    }

    /// Attaches directional pixel overscan margins `(rows_before, rows_after, cols_before, cols_after)`
    /// without expanding the opposite direction on either axis.
    #[inline(always)]
    pub const fn with_extra_overscan_px(
        mut self,
        rows_before: Px16,
        rows_after: Px16,
        cols_before: Px16,
        cols_after: Px16,
    ) -> Self {
        self.extra_rows_before_px16 = rows_before;
        self.extra_rows_after_px16 = rows_after;
        self.extra_cols_before_px16 = cols_before;
        self.extra_cols_after_px16 = cols_after;
        self
    }
}

/// Conserved single-axis slice summary inside [`VisibleWindow2D`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AxisSlice {
    /// Inclusive start index of visible scrollable tracks.
    pub start_index: usize,
    /// Exclusive end index of visible scrollable tracks.
    pub end_index: usize,
    /// Leading spacer before `start_index` (includes padding and frozen tracks).
    pub leading_spacer_px16: Px16Sum,
    /// Exact extent spanned from `start_index` through `end_index - 1`.
    pub rendered_extent_px16: Px16Sum,
    /// Trailing spacer after `end_index - 1` (includes trailing padding).
    pub trailing_spacer_px16: Px16Sum,
    /// Total scrollable content extent along this axis.
    pub total_extent_px16: Px16Sum,
}

impl AxisSlice {
    /// Returns `true` when exact fixed-point conservation holds on this axis.
    #[inline(always)]
    pub const fn is_conserved(&self) -> bool {
        crate::layout::extent_is_conserved(
            self.leading_spacer_px16,
            self.rendered_extent_px16,
            self.trailing_spacer_px16,
            self.total_extent_px16,
        )
    }
}

/// Dual-axis summary returned by [`super::Grid2DLayout::compute_window`] and
/// [`super::Grid2DLayout::compute_visible`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VisibleWindow2D {
    /// Vertical (row) slice with exact conservation.
    pub rows: AxisSlice,
    /// Horizontal (column) slice with exact conservation.
    pub cols: AxisSlice,
    /// Active count of frozen leading rows (`0..frozen_rows`).
    pub frozen_rows: usize,
    /// Active count of frozen leading columns (`0..frozen_cols`).
    pub frozen_cols: usize,
    /// Combined vertical extent of all frozen leading rows (including trailing gap when followed by body rows).
    pub frozen_rows_extent_px16: Px16Sum,
    /// Combined horizontal extent of all frozen leading columns (including trailing gap when followed by body columns).
    pub frozen_cols_extent_px16: Px16Sum,
}

/// Alias for [`VisibleWindow2D`] returned by [`super::Grid2DLayout::compute_window`].
pub type Grid2DWindow = VisibleWindow2D;

impl VisibleWindow2D {
    /// Returns `true` when exact fixed-point conservation holds on both axes.
    #[inline(always)]
    pub const fn is_conserved(&self) -> bool {
        self.rows.is_conserved() && self.cols.is_conserved()
    }
}

/// Configuration for [`super::Grid2DLayout`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grid2DConfig {
    /// Default height for unmeasured rows.
    pub default_row_height_px16: Px16,
    /// Default width for unmeasured columns.
    pub default_col_width_px16: Px16,
    /// Vertical gap between consecutive rows.
    pub row_gap_px16: Px16,
    /// Horizontal gap between consecutive columns.
    pub col_gap_px16: Px16,
    /// Top content padding before row `0`.
    pub padding_top_px16: Px16,
    /// Bottom content padding after the final row.
    pub padding_bottom_px16: Px16,
    /// Left (leading) content padding before column `0`.
    pub padding_left_px16: Px16,
    /// Right (trailing) content padding after the final column.
    pub padding_right_px16: Px16,
    /// Number of leading rows pinned at the top edge (`0..frozen_rows`).
    pub frozen_rows: usize,
    /// Number of leading columns pinned at the start edge (`0..frozen_cols`).
    pub frozen_cols: usize,
    /// Inline direction (`Ltr` or `Rtl`).
    pub direction: InlineDirection,
}

impl Default for Grid2DConfig {
    fn default() -> Self {
        Self {
            default_row_height_px16: Px16::from_px_u32(36),
            default_col_width_px16: Px16::from_px_u32(120),
            row_gap_px16: Px16::ZERO,
            col_gap_px16: Px16::ZERO,
            padding_top_px16: Px16::ZERO,
            padding_bottom_px16: Px16::ZERO,
            padding_left_px16: Px16::ZERO,
            padding_right_px16: Px16::ZERO,
            frozen_rows: 0,
            frozen_cols: 0,
            direction: InlineDirection::Ltr,
        }
    }
}
