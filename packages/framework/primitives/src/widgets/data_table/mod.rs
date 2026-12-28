//! Headless, zero-visual-opinion production data table engines (`nativeview_primitives::data_table`).
//!
//! Composes orthogonal, zero-allocation steady-state primitives:
//! - [`sort`]: Multi-column sorting (primary/secondary/tertiary shift-click & keyboard cycling,
//!   stable tie-breaking, WAI-ARIA `aria-sort` & priority indicators).
//! - [`columns`]: Column management (pointer + keyboard `Alt+Arrow` drag-to-reorder with LTR/RTL,
//!   visibility toggles, container-width priority auto-hiding, double-click resize reset).
//! - [`hierarchy`]: Arena-backed collapsible row groups & nested tree sub-rows with **O(visible)**
//!   flat virtualized projection (`aria-expanded`, `aria-level`, `aria-posinset`, `aria-setsize`).
//! - [`facets`]: Incremental disjunctive faceted filter state & live per-facet counts without
//!   quadratic rescans.
//! - [`selection`]: Non-contiguous toggle, `Shift`-range selection, and filter-aware indeterminate
//!   select-all checkbox state.
//! - [`edit`]: Inline cell edit lifecycle (`Enter`/`F2`/double-click, `Escape` cancel,
//!   `Enter`/`Tab`/blur commit, sync & async validation with stale-token guard).
//! - [`csv`]: Spreadsheet-safe RFC 4180 CSV/TSV export with UTF-8 BOM, locale delimiters, and
//!   OWASP formula-injection neutralization.
//! - [`responsive`]: Responsive table ↔ card switching, 1:1 top horizontal scrollbar geometry,
//!   hover guideline fade state, and row drag-out tracker.

pub mod columns;
pub mod csv;
pub mod edit;
pub mod facets;
pub mod hierarchy;
pub mod responsive;
pub mod selection;
pub mod sort;

pub use columns::{
    ColumnManager, ColumnReorderKeyAction, ColumnSpec, DEFAULT_COLUMN_WIDTH_PX,
    DEFAULT_MAX_COLUMN_WIDTH_PX, DEFAULT_MIN_COLUMN_WIDTH_PX,
};
pub use csv::{
    CsvDelimiter, CsvExportOptions, CsvLineEnding, FormulaGuard, encode_delimited_cells,
    export_csv, needs_formula_neutralization, parse_delimited_cells, sanitize_csv_cell,
};
pub use edit::{
    ActiveCellEdit, CellEditCommitOutcome, CellEditCommitRequest, CellEditKeyAction, CellEditPhase,
    CellEditState,
};
pub use facets::{FacetDef, FacetFilterEngine};
pub use hierarchy::{
    HierarchyKeyAction, HierarchyNode, HierarchyProjection, HierarchyTree, ProjectedRow, RowKind,
};
pub use responsive::{
    DEFAULT_CARD_BREAKPOINT_PX, DEFAULT_CARD_HYSTERESIS_PX, DEFAULT_MIN_SCROLL_THUMB_PX,
    DEFAULT_ROW_DRAG_SLOP_PX, ResponsiveSwitchState, RowDragPayload, RowDragTracker, RowHoverState,
    TableLayoutMode, TopScrollbarMetrics,
};
pub use selection::{RowSelectionState, SelectAllState};
pub use sort::{DEFAULT_MAX_SORT_KEYS, MultiSortState, SortDirection, SortKey};

/// Leading selection checkbox column width in logical pixels (included in horizontal content
/// width when [`DataTableState::selectable`] is enabled).
pub const SELECT_COLUMN_WIDTH_PX: u32 = 40;

/// Unified headless data table controller composing [`ColumnManager`], [`MultiSortState`],
/// [`RowSelectionState`], [`CellEditState`], [`ResponsiveSwitchState`], and [`RowHoverState`].
#[derive(Debug, Clone)]
pub struct DataTableState {
    /// Column ordering, widths, visibility, and priority auto-hiding.
    pub columns: ColumnManager,
    /// Multi-column sort keys and stable tie-breaking comparator.
    pub sort: MultiSortState,
    /// Row selection state keyed by stable row ID strings.
    pub selection: RowSelectionState<String>,
    /// Inline cell edit lifecycle state.
    pub edit: CellEditState,
    /// Responsive table ↔ card mode switch state.
    pub responsive: ResponsiveSwitchState,
    /// Active row hover state for fading divider guidelines.
    pub hover: RowHoverState,
    /// Row drag-out pointer slop tracker.
    pub row_drag: RowDragTracker,
    /// Whether interactive row selection checkboxes are enabled.
    pub selectable: bool,
    /// Whether cells can enter inline edit mode.
    pub editable: bool,
    /// Whether rows support drag-out gestures.
    pub draggable_rows: bool,
    /// Whether the top horizontal scrollbar thumb is enabled.
    pub top_scrollbar: bool,
    /// Horizontal scroll offset in logical pixels (synced 1:1 with top scrollbar).
    pub scroll_x: f64,
    /// Vertical scroll offset in logical pixels.
    pub scroll_y: f64,
    /// Current measured container width in logical pixels.
    pub viewport_width: f64,
    /// Current measured container height in logical pixels.
    pub viewport_height: f64,
}

impl DataTableState {
    /// Constructs a [`DataTableState`] with `columns` and sensible production defaults.
    pub fn new(columns: Vec<ColumnSpec>) -> Self {
        Self {
            columns: ColumnManager::new(columns),
            sort: MultiSortState::new(),
            selection: RowSelectionState::new(),
            edit: CellEditState::new(),
            responsive: ResponsiveSwitchState::default(),
            hover: RowHoverState::new(),
            row_drag: RowDragTracker::default(),
            selectable: false,
            editable: false,
            draggable_rows: false,
            top_scrollbar: true,
            scroll_x: 0.0,
            scroll_y: 0.0,
            viewport_width: 0.0,
            viewport_height: 0.0,
        }
    }

    /// Enables or disables row selection checkboxes and bulk actions.
    #[inline]
    pub const fn with_selectable(mut self, selectable: bool) -> Self {
        self.selectable = selectable;
        self
    }

    /// Enables or disables inline cell editing.
    #[inline]
    pub const fn with_editable(mut self, editable: bool) -> Self {
        self.editable = editable;
        self
    }

    /// Enables or disables row drag-out hooks.
    #[inline]
    pub const fn with_draggable_rows(mut self, draggable: bool) -> Self {
        self.draggable_rows = draggable;
        self
    }

    /// Enables or disables the synced top horizontal scrollbar.
    #[inline]
    pub const fn with_top_scrollbar(mut self, enabled: bool) -> Self {
        self.top_scrollbar = enabled;
        self
    }

    /// Configures the responsive card breakpoint in logical pixels (`0.0` disables card mode).
    #[inline]
    pub const fn with_card_breakpoint(mut self, breakpoint_px: f32) -> Self {
        self.responsive = ResponsiveSwitchState::new(breakpoint_px);
        self
    }

    /// Configures maximum simultaneous multi-sort keys.
    pub fn with_max_sort_keys(mut self, max_keys: usize) -> Self {
        self.sort = self.sort.with_max_keys(max_keys);
        self
    }

    /// Updates measured container dimensions, resolving responsive card mode and container-width
    /// priority column auto-hiding in one zero-allocation pass.
    ///
    /// Returns `(layout_mode_changed, columns_changed)`.
    pub fn on_container_resize(
        &mut self,
        width_px: f32,
        height_px: f32,
        auto_hide_columns: bool,
    ) -> (bool, bool) {
        if width_px.is_finite() && width_px > 0.0 {
            self.viewport_width = f64::from(width_px);
        }
        if height_px.is_finite() && height_px > 0.0 {
            self.viewport_height = f64::from(height_px);
        }
        let prev_mode = self.responsive.mode();
        let next_mode = self.responsive.update(width_px);
        let cols_changed = if auto_hide_columns && width_px.is_finite() && width_px > 0.0 {
            let avail = (width_px.floor() as u32).saturating_sub(if self.selectable {
                SELECT_COLUMN_WIDTH_PX
            } else {
                0
            });
            self.columns.update_container_width(Some(avail))
        } else {
            self.columns.update_container_width(None)
        };
        let _ = self.clamp_scroll_x();
        (prev_mode != next_mode, cols_changed)
    }

    /// Clamps `self.scroll_x` to `[0.0, max(0, content_width - viewport_width)]`. Returns `true`
    /// if `self.scroll_x` changed. Zero allocations.
    #[inline]
    pub fn clamp_scroll_x(&mut self) -> bool {
        let select_w = if self.selectable {
            u64::from(SELECT_COLUMN_WIDTH_PX)
        } else {
            0
        };
        let content_width = (self.columns.visible_total_width_px() + select_w) as f64;
        let max_scroll = (content_width - self.viewport_width.max(0.0)).max(0.0);
        let clamped = if self.scroll_x.is_finite() {
            self.scroll_x.clamp(0.0, max_scroll)
        } else {
            0.0
        };
        if !self.scroll_x.is_finite() || (clamped - self.scroll_x).abs() > 1e-4 {
            self.scroll_x = clamped;
            true
        } else {
            false
        }
    }

    /// Computes live [`TopScrollbarMetrics`] synchronized 1:1 with `self.scroll_x`, accounting
    /// for the leading selection column when `selectable` is enabled. Zero allocs.
    #[inline]
    pub fn top_scrollbar_metrics(&self, track_width: f32, is_rtl: bool) -> TopScrollbarMetrics {
        if !self.top_scrollbar {
            return TopScrollbarMetrics::default();
        }
        let select_w = if self.selectable {
            u64::from(SELECT_COLUMN_WIDTH_PX)
        } else {
            0
        };
        let content_width = (self.columns.visible_total_width_px() + select_w) as f64;
        TopScrollbarMetrics::compute(
            self.scroll_x,
            content_width,
            self.viewport_width,
            track_width,
            DEFAULT_MIN_SCROLL_THUMB_PX,
            is_rtl,
        )
    }

    /// Exports the currently visible ordered columns and `row_count` rows using `opts`.
    pub fn export_visible_csv(
        &self,
        row_count: usize,
        mut cell_text: impl FnMut(usize, usize) -> String,
        opts: &CsvExportOptions,
    ) -> String {
        let vis = self.columns.visible_spec_indices();
        let headers: Vec<&str> = vis
            .iter()
            .map(|&idx| self.columns.specs()[idx].title.as_str())
            .collect();
        export_csv(
            &headers,
            row_count,
            vis.len(),
            |r, vis_c| cell_text(r, vis[vis_c]),
            opts,
        )
    }
}
