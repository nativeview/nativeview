//! Reactive `nativeview-view` layer for [`crate`], gated behind the `view` Cargo feature.
//!
//! This layer is headless and unstyled by construction: it has zero dependency on `nativeview-ui`
//! or any theme system, exposes `nv_style`, `with`, and optional [`AriaConfig`] (`SetSemantics`),
//! auto-measures viewport and items via `.on_resize(...)`, and mounts items into reused wrapper
//! nodes ([`RowContent`], [`ScrollEdge`]).

pub mod aria;
pub mod config;
pub(crate) mod container;
pub mod controller;
pub(crate) mod engine;
pub mod grid;
pub mod grid2d;
pub mod list;
pub mod masonry;
pub mod recycled;
pub mod rendering;
pub(crate) mod rows;
pub mod sliver;
pub(crate) mod hold;
pub(crate) mod measure;
pub(crate) mod slot;
pub mod sticky;

pub use aria::AriaConfig;
pub use config::VirtualListControllerConfig;
pub use controller::VirtualListController;
pub use grid::{VirtualGrid, VirtualGridController};
pub use grid2d::{Grid2DControllerConfig, VirtualGrid2D, VirtualGrid2DController};
pub use recycled::{RecycledSlot, use_recycling_state};
pub use rendering::{RowContent, ScrollEdge};
pub use list::VirtualList;
pub use masonry::{VirtualMasonry, VirtualMasonryController};
pub use sliver::{
    Sliver, SliverController, SliverControllerConfig, SliverCustomBuilder, SliverGridBuilder,
    SliverListBuilder, SliverMasonryBuilder, SliverScrollView,
};
pub use sticky::sticky_specs_from_indices;

use nativeview_reactive::{LocalSignal, untrack};

/// Filters an optional `f32` dimension to strictly positive, finite values.
#[inline]
pub(crate) fn pos_finite(v: Option<f32>) -> Option<f32> {
    v.filter(|x| x.is_finite() && *x > 0.0)
}

/// Replaces `sig`'s vector contents in place only when `next` differs, preserving capacity.
#[inline]
pub(crate) fn sync_signal_vec<T: Copy + PartialEq + 'static>(
    sig: LocalSignal<Vec<T>>,
    next: &[T],
) {
    let changed = untrack(|| sig.with(|cur| cur.as_slice() != next));
    if changed {
        sig.with_mut(|cur| {
            cur.clear();
            cur.extend_from_slice(next);
        });
    }
}
