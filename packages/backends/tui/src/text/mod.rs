//! Shared cell-grid grapheme width, line breaking, and [`CellTextMeasurer`].

pub mod measurer;
pub mod width;
pub mod wrap;

pub use measurer::{measure_cell_metrics, measure_single_line_cols, CellTextMeasurer};
pub use width::{grapheme_width, str_display_width, truncate_to_display_cols};
pub use wrap::{align_offset, for_each_cell_line, CellLine, WrapOptions};
