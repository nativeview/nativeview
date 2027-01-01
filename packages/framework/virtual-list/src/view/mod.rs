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
pub mod find;
pub mod grid;
pub mod grid2d;
pub mod list;
pub mod masonry;
pub mod minimap;
pub(crate) mod multi_column;
pub mod recycled;
pub mod rendering;
pub(crate) mod rows;
mod scroller;
pub mod sliver;
pub(crate) mod hold;
pub(crate) mod measure;
pub(crate) mod slot;
pub mod sticky;

pub use aria::AriaConfig;
pub use config::VirtualListControllerConfig;
pub use controller::VirtualListController;
pub use find::{
    VirtualFindController, VirtualFindInputFocusModifier, VirtualFindKeyModifier,
    handle_find_key_event, use_recycled_find_highlights, use_virtual_find_highlights,
};
pub use grid::{VirtualGrid, VirtualGridController};
pub use grid2d::{Grid2DControllerConfig, VirtualGrid2D, VirtualGrid2DController};
pub use minimap::{MinimapPreviewCallback, ScrollMinimap};
pub use recycled::{RecycledCell, RecycledSlot, use_recycling_state};
pub use rendering::{RowContent, ScrollEdge};
pub use list::VirtualList;
pub use masonry::{VirtualMasonry, VirtualMasonryController};
pub use sliver::{
    Sliver, SliverController, SliverControllerConfig, SliverCustomBuilder, SliverGridBuilder,
    SliverListBuilder, SliverMasonryBuilder, SliverScrollView,
};
pub use sticky::sticky_specs_from_indices;

use nativeview_reactive::{LocalSignal, StoredValue, untrack};
use nativeview_style::TypedStyle;
use nativeview_tables::tables::{Isolation, Position};

/// Engine hook for dispatching `ScrollEvent::Prepare` speculative overscan rects.
pub(crate) trait PrepareRectEngine<S> {
    fn prepare_rect(&mut self, signals: S, x: f32, y: f32, width: f32, height: f32, now_ms: u64);
}

#[inline]
pub(crate) fn dispatch_prepare_rect<E: PrepareRectEngine<S> + 'static, S: Copy>(
    engine: StoredValue<E>,
    signals: S,
    rect: [f32; 4],
    now_ms: u64,
) {
    engine.with_mut(|eng| eng.prepare_rect(signals, rect[0], rect[1], rect[2], rect[3], now_ms));
}

/// Gives a scroller the size that the app says, or that of its parent. Its scrollport fills it from the inside.
pub(crate) fn sized(style: TypedStyle, [width, height]: [Option<f32>; 2]) -> TypedStyle {
    let style = style.position(Position::Relative);
    let style = match width {
        Some(width) => style.width_px(width),
        None => style.width_pct(100.0),
    };
    match height {
        Some(height) => style.height_px(height),
        None => style.height_pct(100.0),
    }
}

/// For the box of the rows or cells that scroll: whatever is raised in one of them stays below what is pinned over them.
pub(crate) fn below_pinned(style: TypedStyle) -> TypedStyle {
    style.isolation(Isolation::Isolate)
}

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
