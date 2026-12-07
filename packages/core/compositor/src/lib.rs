//! Skia-free, `wasm32`-clean local-space retained compositor scene ([`CompositorScene`]), flat
//! `Copy` property trees ([`PropertyTrees`]), chunk arenas ([`ChunkArenas`]), flat
//! [`DisplayList`]/[`PaintOp`], and zero-allocation CSS 2.1 Appendix E [`ReplaySink`] traversal
//! ([`replay_scene_into`]).

#![cfg_attr(doctest, doc = include_str!("../README.md"))]

pub mod chunks;
pub mod emit;
pub mod hooks;
pub mod paint_op;
pub mod paragraph_arena;
pub mod property_tree;
pub mod replay;
mod scene;
pub mod sync;

pub use chunks::{ChunkArenas, LocalPaintOp, NodeChunkMeta, ResolvedChunkText};
pub use emit::{compute_inherit_hash, resolve_plugin_epoch, SceneSyncEnv};
pub use hooks::{
    canonical_f32, for_each_scrollbar_thumb, is_node_display_contents_effective,
    is_node_display_none_effective, is_subtree_display_none_effective, normalize_text_align,
    resolve_node_text_style, sanitize_scale, CompositorFrameHooks, CompositorPlugins,
    NoFrameHooks, NoPlugins, PluginPaintPhase,
};
pub use nativeview_layout::SceneDirtyKind;
pub use paint_op::{DisplayList, PaintOp};
pub use paragraph_arena::SceneParagraph;
pub use property_tree::{
    outline_outset_px_of, ChunkIdx, ClipNode, EffectNode, PropertyTrees, ScrollPropIdx,
    ScrollPropertyNode, TransformNode,
};
pub use replay::display_list::materialize_scene_display_list;
pub use replay::{replay_scene_into, snap_world_rect, translate_rect, ReplaySink};
pub use scene::{CompositorScene, SceneSyncStats, SyncCommitParams};
pub use sync::CompositorStackingStyleSource;
