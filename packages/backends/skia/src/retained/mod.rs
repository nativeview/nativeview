//! Skia integration layer over the Skia-free [`nativeview_compositor::CompositorScene`].
//!
//! All core retained compositor data structures (`CompositorScene`, `PropertyTrees`,
//! `ChunkArenas`, `SceneParagraph`, `DisplayList`/`PaintOp`, `ReplaySink`) live in
//! `nativeview-compositor`; this module keeps only the `SkiaBackend` bridge, the Skia `Canvas`
//! `ReplaySink`, and the pixel-oracle test suites.

mod bridge;
pub mod replay;

#[cfg(test)]
mod inset;
#[cfg(test)]
mod layout_delta_tests;
#[cfg(test)]
mod oracle;
#[cfg(test)]
pub(crate) use oracle::tests as oracle_tests;

use nativeview_backend_headless::HeadlessBackend;
use nativeview_layout::{SceneStackingStyleSource, StoreLayoutEngine};

pub use nativeview_compositor::{
    chunks, emit, materialize_scene_display_list, paragraph_arena, property_tree, ChunkArenas,
    ChunkIdx, ClipNode, CompositorScene, EffectNode, LocalPaintOp, NodeChunkMeta, PropertyTrees,
    ReplaySink, ResolvedChunkText, SceneDirtyKind, SceneParagraph, SceneSyncStats, ScrollPropIdx,
    ScrollPropertyNode, TransformNode,
};
pub(crate) use replay::skia::paint_scene_onto_skia_canvas;

use crate::frame_hook::SkiaFrameHooks;

/// Constructor returning a [`SceneStackingStyleSource`] layering `StateRules` and live
/// [`SkiaFrameHooks`] (animated opacity & transforms) over `NodeStore`.
pub struct SkiaStackingStyleSource;

impl SkiaStackingStyleSource {
    #[inline]
    #[allow(clippy::new_ret_no_self)]
    pub fn new<'a, L: StoreLayoutEngine>(
        layout_tree: &'a HeadlessBackend<L>,
        frame_hooks: &'a SkiaFrameHooks,
    ) -> SceneStackingStyleSource<'a, &'a SkiaFrameHooks, L> {
        SceneStackingStyleSource::new(layout_tree.scene().style_cascade(), frame_hooks)
    }
}
