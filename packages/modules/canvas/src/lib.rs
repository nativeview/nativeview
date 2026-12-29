//! Cross-platform 2D vector canvas module for **Native View Engine** (`packages/modules/canvas`).
//!
//! Pure-spec root crate with zero backend dependencies: defines the [`Canvas`] node table
//! (`nv.canvas`), the object-safe [`CanvasPainter`] / [`CanvasSink`] / [`GuardedPainter`]
//! pipeline, in-process [`DirectCanvasRegistry`] + [`write_canvas`], the immutable 4-byte-aligned
//! [`DrawList`] (`nv.res.draw_list`), [`paint_sparkline`], and [`DRAW_LIST_CODEC_DESC`] for
//! cross-language host decoder codegen.
//!
//! ## Quick Start
//!
//! Record a flat [`DrawList`] with [`DrawListRecorder`] and attach it to a [`Canvas`] node:
//!
//! ```rust
//! use nativeview_abi::ColorRgba;
//! use nativeview_canvas::{Canvas, DrawList, DrawListRecorder};
//! use nativeview_store::{ChangeSet, FlatResource, NodeId, NodeStore};
//!
//! fn main() {
//!     let mut rec = DrawListRecorder::new();
//!     rec.clear(ColorRgba::rgb(15, 23, 42))
//!         .fill_rounded_rect(8.0, 8.0, 144.0, 64.0, 10.0, ColorRgba::rgb(30, 41, 59))
//!         .stroke_polyline(&[(20.0, 56.0), (80.0, 28.0), (140.0, 20.0)], 2.5, ColorRgba::WHITE);
//!     let draw_list = rec.finish();
//!
//!     let mut store = NodeStore::new();
//!     let mut tx = store.tx();
//!     let node = tx.create();
//!     tx.set_children(NodeId::ROOT, &[node]);
//!     tx.edit::<Canvas>(node)
//!         .draw_list_ephemeral(&draw_list)
//!         .generation(1);
//!     tx.commit_into(&mut ChangeSet::default());
//!
//!     let row = store.try_row::<Canvas>(node).expect("canvas row");
//!     let stored = store.resource::<DrawList>(row.draw_list()).expect("draw list");
//!     assert_eq!(stored.len(), 3);
//!     assert!(DrawList::validate(stored.words()));
//! }
//! ```
//!
//! ## Platforms
//!
//! - **In-process direct + recorded**: Desktop Skia (`nativeview-canvas-skia`) and Web WASM/SSR
//!   (`nativeview-canvas-web`).
//! - **Recorded `DrawList` native hosts**: macOS/iOS CoreGraphics (`apple/`) & SwiftUI (`swiftui/`),
//!   Android Views (`android/`) & Jetpack Compose (`compose/`), Windows Direct2D (`windows/`),
//!   Linux GTK4/Cairo (`gtk/`), Qt 6 (`qt/`), and Flutter/Dart (`flutter/`, `dart/`).
//! - **Headless / CI**: Custom [`CanvasSink`] mocks, [`DrawList::try_from_words`], and the 96×96
//!   [`parity`] reference fixture.
//!
//! ## Documentation & Example
//!
//! - Full module guides: [Canvas Docs](https://nativeview.org/docs/modules/canvas) (colocated in
//!   `packages/modules/canvas/docs/`)
//! - Runnable showcase app: `packages/modules/canvas/example/`

mod desc;
mod direct;
mod draw_list;
mod flat;
mod painter;
pub mod parity;
mod polyline;
pub mod readback;
mod types;

pub use desc::{ClipDepthTracker, DRAW_LIST_CODEC_DESC};
pub use direct::{write_canvas, DirectCanvasRegistry, DirectPaintFn};
pub use draw_list::{DrawList, DrawListRecorder};
pub use flat::{CanvasOpRef, DrawListOpsIter, DrawListView};
pub use painter::{CanvasPaintSize, CanvasPainter, CanvasSink, GuardedPainter};
pub use polyline::{PolylinePoints, PolylinePointsIter};
pub use readback::{
    rasterize_draw_list_rgba, resolve_readback_size, CanvasReadbackBackend, CanvasReadbackError,
    CanvasReadbackFormat, CanvasReadbackOptions, CanvasReadbackResult, MAX_CANVAS_READBACK_DIM,
};
pub use types::{
    paint_sparkline, CanvasOp, ImageResizeMode, MAX_CLIP_DEPTH, MAX_DRAW_OPS, MAX_POLYLINE_POINTS,
};

use nativeview_store::{NvTable, Res};

/// Vector canvas node table (`nv.canvas`).
#[derive(NvTable)]
#[nv_table(name = "nv.canvas", storage = "sparse", flags = "publish", priority = 115)]
pub struct Canvas {
    #[effect(realize, paint)]
    pub draw_list: Res<DrawList>,
    /// Monotonic repaint counter (increment for ephemeral in-place draw-list or direct updates).
    #[effect(paint)]
    pub generation: u32,
}

#[cfg(doctest)]
mod mdx_doctests {
    #[doc = include_str!("../docs/index.mdx")]
    mod index {}
    #[doc = include_str!("../docs/getting-started.mdx")]
    mod getting_started {}
    #[doc = include_str!("../docs/direct-and-draw-lists.mdx")]
    mod direct_and_draw_lists {}
    #[doc = include_str!("../docs/testing-and-platforms.mdx")]
    mod testing_and_platforms {}
}

#[cfg(test)]
mod tests;
