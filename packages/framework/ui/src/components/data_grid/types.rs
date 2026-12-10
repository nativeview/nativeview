//! Typed coordinates, selection ranges, column specs, sort state, viewport slices, and actions
//! for [`super::DataGridState`] and [`super::DataGrid`].

use nativeview_accessibility::TableSortDirection;

/// Default data row height in logical pixels.
pub const DEFAULT_DATA_GRID_ROW_HEIGHT: u32 = 32;
/// Default column width in logical pixels.
pub const DEFAULT_DATA_GRID_COL_WIDTH: u32 = 120;
/// Minimum resizable column width in logical pixels.
pub const MIN_DATA_GRID_COL_WIDTH: u32 = 40;
/// Maximum resizable column width in logical pixels.
pub const MAX_DATA_GRID_COL_WIDTH: u32 = 1_600;

/// Zero-based `(row, col)` cell coordinate in a [`super::DataGridState`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct CellCoord {
    /// Zero-based body row index.
    pub row: usize,
    /// Zero-based column index.
    pub col: usize,
}

impl CellCoord {
    /// Creates a [`CellCoord`] at `(row, col)`.
    #[inline]
    pub const fn new(row: usize, col: usize) -> Self {
        Self { row, col }
    }
}

/// Rectangular multi-cell selection bounded by an `anchor` cell and a live `focus` cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CellRange {
    /// Selection origin cell (where drag or `Shift` range started).
    pub anchor: CellCoord,
    /// Active cursor cell (where keyboard navigation or drag currently sits).
    pub focus: CellCoord,
}

impl CellRange {
    /// Single-cell selection at `coord`.
    #[inline]
    pub const fn single(coord: CellCoord) -> Self {
        Self {
            anchor: coord,
            focus: coord,
        }
    }

    /// Returns `(top_left, bottom_right)` inclusive bounds of this rectangular range.
    #[inline]
    pub const fn normalized(self) -> (CellCoord, CellCoord) {
        let min_r = if self.anchor.row <= self.focus.row {
            self.anchor.row
        } else {
            self.focus.row
        };
        let max_r = if self.anchor.row >= self.focus.row {
            self.anchor.row
        } else {
            self.focus.row
        };
        let min_c = if self.anchor.col <= self.focus.col {
            self.anchor.col
        } else {
            self.focus.col
        };
        let max_c = if self.anchor.col >= self.focus.col {
            self.anchor.col
        } else {
            self.focus.col
        };
        (CellCoord::new(min_r, min_c), CellCoord::new(max_r, max_c))
    }

    /// Returns `true` when `(row, col)` falls inside this inclusive selection rectangle.
    #[inline]
    pub const fn contains(self, row: usize, col: usize) -> bool {
        let (a, b) = self.normalized();
        row >= a.row && row <= b.row && col >= a.col && col <= b.col
    }

    /// Number of selected rows (`>= 1`).
    #[inline]
    pub const fn row_count(self) -> usize {
        let (a, b) = self.normalized();
        (b.row - a.row).saturating_add(1)
    }

    /// Number of selected columns (`>= 1`).
    #[inline]
    pub const fn col_count(self) -> usize {
        let (a, b) = self.normalized();
        (b.col - a.col).saturating_add(1)
    }

    /// Total number of cells in this selection.
    #[inline]
    pub const fn cell_count(self) -> usize {
        self.row_count().saturating_mul(self.col_count())
    }

    /// Returns `true` when `anchor == focus`.
    #[inline]
    pub const fn is_single_cell(self) -> bool {
        self.anchor.row == self.focus.row && self.anchor.col == self.focus.col
    }
}

/// Column definition for [`super::DataGridState`] and [`super::DataGrid`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataGridColumn {
    /// Stable column identifier.
    pub id: String,
    /// Header label text.
    pub title: String,
    /// Current column width in logical pixels (normalized in [`super::DataGridState::new`]).
    pub width_px: u32,
    /// Minimum column width during interactive resize.
    pub min_width_px: u32,
    /// Maximum column width during interactive resize.
    pub max_width_px: u32,
    /// Whether clicking or activating the header toggles sort direction.
    pub sortable: bool,
    /// Whether the column header exposes an interactive resize handle.
    pub resizable: bool,
}

impl DataGridColumn {
    /// Creates a sortable, resizable column with default `120px` width.
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            width_px: DEFAULT_DATA_GRID_COL_WIDTH,
            min_width_px: MIN_DATA_GRID_COL_WIDTH,
            max_width_px: MAX_DATA_GRID_COL_WIDTH,
            sortable: true,
            resizable: true,
        }
    }

    /// Sets the desired initial width in logical pixels. Clamping against
    /// `[min_width_px, max_width_px]` happens in [`super::DataGridState::new`] so builder call
    /// order between `.width(...)` and `.width_bounds(...)` never matters.
    #[inline]
    pub const fn width(mut self, width_px: u32) -> Self {
        self.width_px = width_px;
        self
    }

    /// Configures resize width bounds `(min_px, max_px)`.
    #[inline]
    pub const fn width_bounds(mut self, min_px: u32, max_px: u32) -> Self {
        let lo = if min_px > 0 { min_px } else { 1 };
        let hi = if max_px >= lo { max_px } else { lo };
        self.min_width_px = lo;
        self.max_width_px = hi;
        self
    }

    /// Configures whether clicking or activating the column header toggles sorting.
    #[inline]
    pub const fn sortable(mut self, sortable: bool) -> Self {
        self.sortable = sortable;
        self
    }

    /// Configures whether the column can be resized via header drag handles.
    #[inline]
    pub const fn resizable(mut self, resizable: bool) -> Self {
        self.resizable = resizable;
        self
    }

    /// Normalizes bounds and width in place (`1 <= min_width_px <= width_px <= max_width_px`).
    #[inline]
    pub(crate) fn normalize(&mut self) {
        let lo = self.min_width_px.max(1);
        let hi = self.max_width_px.max(lo);
        self.min_width_px = lo;
        self.max_width_px = hi;
        self.width_px = self.width_px.clamp(lo, hi);
    }
}

/// Active sort column and direction (`Ascending` / `Descending`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataGridSort {
    /// Zero-based sorted column index.
    pub col: usize,
    /// Sort direction mapped directly to `aria-sort`.
    pub direction: TableSortDirection,
}

/// Computed dual-axis visible window and exact pixel spacers for a [`super::DataGridState`].
///
/// Spacer totals are computed in exact `u64` pixels. When rendered into `f32` layout coordinates by
/// [`super::DataGrid`], pixel positions remain exact up to `2^24 = 16,777,216 px` (~524,288 rows
/// at `32 px` height); beyond that ceiling, `f32` spacer rounding applies at the layout layer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DataGridViewportSlice {
    /// Number of frozen leading body rows (`0..frozen_rows`, always mounted).
    pub frozen_rows: usize,
    /// First rendered scrollable body row index (`>= frozen_rows`, inclusive).
    pub row_start: usize,
    /// Past-the-end rendered scrollable body row index (exclusive).
    pub row_end: usize,
    /// Number of frozen leading columns (`0..frozen_cols`, always mounted).
    pub frozen_cols: usize,
    /// First rendered scrollable column index (`>= frozen_cols`, inclusive).
    pub col_start: usize,
    /// Past-the-end rendered scrollable column index (exclusive).
    pub col_end: usize,
    /// Pixel spacer above `row_start` (after frozen rows).
    pub top_spacer_px: u64,
    /// Pixel spacer below `row_end`.
    pub bottom_spacer_px: u64,
    /// Pixel spacer to the left of `col_start` (after frozen columns).
    pub left_spacer_px: u64,
    /// Pixel spacer to the right of `col_end`.
    pub right_spacer_px: u64,
    /// Total height of all body rows in pixels (frozen + scrollable).
    pub total_height_px: u64,
    /// Total width of all columns in pixels (frozen + scrollable).
    pub total_width_px: u64,
    /// Total height of frozen leading body rows in pixels.
    pub frozen_rows_height_px: u64,
    /// Total width of frozen leading columns in pixels.
    pub frozen_width_px: u64,
}

/// User action emitted by [`super::DataGridState::handle_key`] and [`super::DataGrid`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataGridAction {
    /// Active cell or rectangular range selection changed.
    Selected(CellRange),
    /// User requested inline edit on `CellCoord` (`Enter` / `F2`).
    EditRequested(CellCoord),
    /// Active column sort toggled.
    Sorted(Option<DataGridSort>),
    /// Column width updated interactively.
    ColumnResized {
        /// Zero-based resized column index.
        col: usize,
        /// New clamped width in logical pixels.
        width_px: u32,
    },
    /// User pressed `Cmd/Ctrl+C` with an active selection.
    CopyRequested(CellRange),
    /// User pressed `Cmd/Ctrl+V` at the active cell.
    PasteRequested(CellCoord),
}
