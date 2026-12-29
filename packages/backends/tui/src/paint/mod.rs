//! Cell-grid [`ReplaySink`](nativeview_compositor::ReplaySink) and box-drawing border painter.

pub(crate) mod border;
mod compact;
mod enclosing;
mod helpers;
mod mask;
mod replay;
mod sink;
mod text;
#[cfg(test)]
mod tests;

pub use border::{stroke_box_border, BorderGlyphs};
pub use sink::CellReplaySink;
