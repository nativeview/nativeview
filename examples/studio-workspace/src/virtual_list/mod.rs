//! O(viewport) 100,000-row virtualized 120fps list engine for **Aether Workspace**.
//!
//! Combines:
//! - Deterministic zero-allocation 100,000-row dataset synthesis (Linear-style issues & stream
//!   events generated on demand for only the visible window).
//! - `nativeview_virtual_list::FenwickSizeTree` dual-accumulator geometry engine providing O(1)
//!   default-estimate total extent, O(log N) prefix-sum offset queries and binary-lifting viewport
//!   slicing, and O(log N) in-place row-height updates without uniform-to-variable rebuilds.

mod dataset;

pub use dataset::{
    deterministic_row_height, expanded_row_height, synthesize_stream_row, StreamHeights,
    StreamVirtualEngine, StreamWindow, VirtualRowMeta,
};

use nativeview_ui::nativeview_virtual_list::{FenwickSizeTree, Px16};

use crate::state::DensityMode;

/// Default virtual dataset size for the 100k Stream view.
pub const DEFAULT_STREAM_ROW_COUNT: usize = 100_000;

/// Default overscan row count rendered above and below the visible viewport.
pub const DEFAULT_OVERSCAN: usize = 3;

/// Fixed row height in logical pixels used in uniform (non-variable) stream mode.
#[inline]
pub const fn uniform_row_height(density: DensityMode) -> u32 {
    match density {
        DensityMode::Normal => 44,
        DensityMode::Compact => 34,
    }
}

/// Builds the deterministic 100,000-row Aether stream [`StreamHeights`] table backed by
/// [`FenwickSizeTree`] for the given density, variable-height mode, and expanded row indices.
pub fn stream_row_heights(
    count: usize,
    density: DensityMode,
    variable_heights: bool,
    expanded_rows: &[usize],
) -> StreamHeights {
    let uniform_h = uniform_row_height(density);
    let mut tree = FenwickSizeTree::new(count);
    if variable_heights {
        for idx in 0..count {
            let h = u32::from(deterministic_row_height(idx, density));
            let _ = tree.set_measured(idx, Px16::from_px_u32(h));
        }
    }
    let exp_h = Px16::from_px_u32(u32::from(expanded_row_height(density)));
    for &row_idx in expanded_rows {
        if row_idx < count {
            let _ = tree.set_measured(row_idx, exp_h);
        }
    }
    StreamHeights::new(tree, Px16::from_px_u32(uniform_h))
}
