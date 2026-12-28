//! 2D categorical brush-paint matrix primitive (`CellPaintGrid`): pointer click/drag-paint with
//! gap-free Bresenham interpolation, Shift-arrow rectangular keyboard selection, numeric brush
//! shortcuts (`0`–`9`), bounded undo/redo, ARIA grid roles & live announcements, and RTL support.

pub mod state;
pub mod view;

#[cfg(test)]
mod tests;

pub use state::{
    CellBrush, CellPaintAction, CellPaintCoord, CellPaintGridHandle, CellPaintGridState,
    CellPaintMode, CellPaintRange, CellPaintTone, use_cell_paint_grid,
};
pub use view::{CellPaintGrid, CellPaintRenderContext};
