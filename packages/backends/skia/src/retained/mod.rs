//! Skia integration layer over the Skia-free [`nativeview_compositor::CompositorScene`].
//!
//! All core retained compositor data structures (`CompositorScene`, `PropertyTrees`,
//! `ChunkArenas`, `SceneParagraph`, `DisplayList`/`PaintOp`, `ReplaySink`) live in
//! `nativeview-compositor`; this module keeps only the `SkiaBackend` bridge, the Skia `Canvas`
//! `ReplaySink`, and the pixel-oracle test suites.

mod trait_impl;
mod bridge;
pub mod replay;

#[cfg(test)]
mod inset;
#[cfg(test)]
mod layout_delta_tests;
#[cfg(test)]
mod oracle;
#[cfg(test)]
mod overlay_fit_tests;
#[cfg(test)]
pub(crate) use oracle::tests as oracle_tests;

pub use bridge::{
    snapshot_subtree_from_store, snapshot_subtree_from_store_into, SubtreeCacheFingerprint,
    SubtreeScratch,
};
pub use nativeview_compositor::{
    chunks, emit, materialize_scene_display_list, paragraph_arena, property_tree, ChunkArenas,
    ChunkIdx, ClipNode, CompositorScene, CompositorStackingStyleSource, DamageHistory,
    DamageRegion, EffectNode, LocalPaintOp, NodeChunkMeta, PropertyTrees, ReplaySink,
    ResolvedChunkText, SceneDirtyKind, SceneParagraph, SceneSyncStats, ScrollPropIdx,
    ScrollPropertyNode, SyncCommitParams, TransformNode,
};
pub(crate) use trait_impl::rasterize_onto;
pub(crate) use replay::skia::{paint_scene_nested_onto_skia_target, paint_scene_onto_skia_canvas};
