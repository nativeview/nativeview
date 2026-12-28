//! Spreadsheet-grade dual-axis virtualized [`DataGrid`] component with frozen leading columns,
//! sticky column headers, interactive column resizing, sorting, multi-cell range selection, and
//! TSV/CSV clipboard codecs.

pub mod clipboard;
pub mod handle;
mod header;
pub mod state;
pub mod types;
pub mod view;

pub use clipboard::{
    encode_range_csv, encode_range_delimited, encode_range_tsv, export_range_csv_safe,
    parse_csv_grid, parse_delimited_grid, parse_tsv_grid,
};
pub use handle::{DataGridHandle, use_data_grid};
pub use state::DataGridState;
pub use types::{
    CellCoord, CellRange, DEFAULT_DATA_GRID_COL_WIDTH, DEFAULT_DATA_GRID_ROW_HEIGHT,
    DataGridAction, DataGridColumn, DataGridSort, DataGridViewportSlice, MAX_DATA_GRID_COL_WIDTH,
    MIN_DATA_GRID_COL_WIDTH,
};
pub use view::{DataGrid, DataGridCellRenderer};
