//! Production composable [`DataTable`] component and chrome subcomponents backed by
//! [`nativeview_primitives::data_table`] and [`nativeview_virtual_list::VirtualGrid2D`].

pub mod cards;
pub mod cells;
pub mod chrome;
pub mod editor;
pub mod handle;
pub use handle::{cols as handle_cols, rows as handle_rows};
pub mod header;
pub mod projection;
pub mod scrollbar;
pub mod selection;
pub mod view;

pub use cards::{DataTableCardContext, DataTableCardRenderer};
pub use cells::{
    DataTableCellContext, DataTableCellRenderer, DataTableEditContext, DataTableEditValidator,
    DataTableEditValueGetter, DataTableEditorRenderer,
};
pub use chrome::{DataTableBulkActionBar, DataTableColumnControls, DataTableFacetBar};
pub use handle::{DataTableAction, DataTableHandle, DisplayedRow, use_data_table};
pub use nativeview_primitives::data_table::{
    ActiveCellEdit, CellEditCommitOutcome, CellEditCommitRequest, CellEditKeyAction, CellEditPhase,
    CellEditState, ColumnManager, ColumnReorderKeyAction, ColumnSpec, CsvDelimiter,
    CsvExportOptions, CsvLineEnding, DEFAULT_CARD_BREAKPOINT_PX, DEFAULT_CARD_HYSTERESIS_PX,
    DEFAULT_COLUMN_WIDTH_PX, DEFAULT_MAX_COLUMN_WIDTH_PX, DEFAULT_MAX_SORT_KEYS,
    DEFAULT_MIN_COLUMN_WIDTH_PX, DEFAULT_MIN_SCROLL_THUMB_PX, DEFAULT_ROW_DRAG_SLOP_PX,
    DataTableState, FacetDef, FacetFilterEngine, FormulaGuard, HierarchyKeyAction, HierarchyNode,
    HierarchyProjection, HierarchyTree, MultiSortState, ProjectedRow, ResponsiveSwitchState,
    RowDragPayload, RowDragTracker, RowHoverState, RowKind, RowSelectionState, SelectAllState,
    SortDirection, SortKey, TableLayoutMode, TopScrollbarMetrics, encode_delimited_cells,
    export_csv, needs_formula_neutralization, parse_delimited_cells, sanitize_csv_cell,
};
pub use scrollbar::DataTableTopScrollbar;
pub use view::DataTable;
