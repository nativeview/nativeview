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
    encode_range_csv, encode_range_delimited, encode_range_tsv, parse_csv_grid,
    parse_delimited_grid, parse_tsv_grid,
};
pub use handle::{use_data_grid, DataGridHandle};
pub use state::DataGridState;
pub use types::{
    CellCoord, CellRange, DataGridAction, DataGridColumn, DataGridSort, DataGridViewportSlice,
    DEFAULT_DATA_GRID_COL_WIDTH, DEFAULT_DATA_GRID_ROW_HEIGHT, MAX_DATA_GRID_COL_WIDTH,
    MIN_DATA_GRID_COL_WIDTH,
};
pub use view::{DataGrid, DataGridCellRenderer};
