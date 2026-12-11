//! Terminal cell-grid rendering backend for Native View Engine.
//!
//! Provides a fixed-size `Copy` double-buffered [`CellBuffer`], U1 logical-point to terminal-cell
//! mapping ([`CellMetrics`], [`CellRect`]), perceptual RGB->256/16 color quantization
//! ([`ColorDepth`], [`TermColor`]), and a zero-allocation ANSI flusher ([`AnsiFlusher`]).

#![warn(missing_docs)]

pub mod cell;
pub mod color;
pub mod flush;
pub mod units;

pub use cell::{
    Cell, CellAttrs, CellBuffer, CellDiffIter, CellFlags, CellGrid, CellUpdate, GlyphRef,
    GraphemeArena, UriTable, INLINE_GLYPH_MAX_BYTES,
};
pub use color::{
    ansi16_to_rgb, apply_opacity, blend_over, rgb_to_ansi16, rgb_to_xterm256, xterm256_to_rgb,
    ColorDepth, TermColor,
};
pub use flush::{AnsiFlusher, CursorShape, HardwareCursor};
pub use units::{CellMetrics, CellRect, DEFAULT_CELL_HEIGHT, DEFAULT_CELL_WIDTH};
