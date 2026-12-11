//! Cell-grid [`nativeview_compositor::ReplaySink`] and box-drawing border renderer.

pub mod border;
pub mod sink;

pub use border::{stroke_box_border, BorderGlyphs};
pub use sink::CellReplaySink;
