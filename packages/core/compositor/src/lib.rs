//! Skia-free, `wasm32`-clean local-space retained compositor scene, flat `Copy` property trees,
//! display lists, and zero-allocation CSS 2.1 Appendix E replay traversal for Native View Engine.
//!
//! ![Backends & Compositor Pipeline](https://nativeview.org/assets/docs/backends-pipeline.svg)
//!
//! Most applications depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella
//! crate. Depend on `nativeview-compositor` directly when building custom 2D renderers (Skia GPU,
//! software rasterizers, WebGL/WebGPU, or test oracles) that consume a [`CompositorScene`] through
//! [`ReplaySink`] or materialized [`DisplayList`]s.
//!
//! ## Quick Start
//!
//! Synchronize a [`nativeview_store::NodeStore`] + [`nativeview_layout::LaidOutScene`] into a
//! retained [`CompositorScene`] and materialize its CSS 2.1 Appendix E [`DisplayList`]:
//!
//! ```rust
//! use nativeview_compositor::{
//!     CompositorScene, DisplayList, SceneSyncEnv, SyncCommitParams,
//! };
//! use nativeview_engine::Viewport;
//! use nativeview_layout::{LaidOutScene, TaffyStoreLayout};
//! use nativeview_store::{ChangeSet, Length, NodeId, NodeStore, Rgba};
//! use nativeview_tables::tables::{Layout, Visual};
//!
//! let mut store = NodeStore::new();
//! let mut changes = ChangeSet::default();
//! {
//!     let mut tx = store.tx();
//!     let root = NodeId::ROOT;
//!     tx.edit::<Layout>(root)
//!         .width(Length::points(200.0))
//!         .height(Length::points(100.0));
//!     tx.edit::<Visual>(root).background(Rgba::rgb(30, 64, 175));
//!     tx.commit_into(&mut changes);
//! }
//!
//! let viewport = Viewport { width: 200.0, height: 100.0, scale_factor: 1.0 };
//! let mut layout_scene = LaidOutScene::new(TaffyStoreLayout::new());
//! layout_scene.set_viewport(viewport);
//! layout_scene.commit_frame(&store, &changes);
//!
//! let mut scene = CompositorScene::new();
//! let env = SceneSyncEnv::minimal(&store, &layout_scene, None);
//! let params = SyncCommitParams {
//!     changes: &changes,
//!     viewport,
//!     viewport_dirty: true,
//!     layout_ran: true,
//!     plugin_dirty_nodes: &[],
//!     plugin_base_epoch_changed: false,
//! };
//! scene.sync_commit(&env, params, None);
//!
//! let mut dl = DisplayList::default();
//! scene.materialize_display_list(1.0, &mut dl);
//! assert!(!dl.ops.is_empty());
//! ```
//!
//! ## Architecture & Key Modules
//!
//! - [`CompositorScene`] — Retained local-space compositor supporting 120 Hz zero-alloc `COMPOSITE`
//!   updates (scroll, opacity, transform, z-index) and dirty-only `PAINT` chunk rebuilds.
//! - [`property_tree`] — Flat `Copy` SoA [`PropertyTrees`] (`TransformNode`, `ClipNode`,
//!   `EffectNode`, sparse `ScrollPropertyNode`).
//! - [`chunks`] — Node-local [`LocalPaintOp`] chunks and compacted [`ChunkArenas`].
//! - [`replay`] — Zero-allocation iterative CSS 2.1 Appendix E [`replay_scene_into`] driver and
//!   [`ReplaySink`] trait.
//! - [`paint_op`] — Materialized [`DisplayList`] and [`PaintOp`] sequence.
//! - [`hooks`] — Static-dispatch [`CompositorFrameHooks`] and [`CompositorPlugins`] seams.

#![cfg_attr(docsrs, feature(doc_cfg))]
#![doc(html_logo_url = "https://nativeview.org/assets/docs/logo.svg")]
#![doc(html_favicon_url = "https://nativeview.org/assets/docs/favicon.svg")]
#![warn(missing_docs)]

pub mod app_tick_hooks;
pub mod chunks;
pub mod damage;
#[cfg(feature = "devtools")]
pub mod devtools;
pub mod edit_host;
pub mod emit;
pub mod frame_hook;
mod frame_ring;
pub mod hooks;
pub mod paint_op;
pub mod paragraph_arena;
pub mod preedit_measure;
pub mod property_tree;
pub mod replay;
mod scene;
pub mod sync;
pub mod table_registry;

pub use app_tick_hooks::AppTickHooksCompositorHook;
pub use chunks::{ChunkArenas, LocalPaintOp, NodeChunkMeta, ResolvedChunkText};
pub use damage::{DamageHistory, DamageRegion, DAMAGE_HISTORY_LEN, MAX_DAMAGE_RECTS};
pub use frame_ring::BufferAgeRing;
#[cfg(feature = "devtools")]
pub use devtools::{
    compositor_devtools_plugin, CompositorDebugFlags, CompositorDevToolsCollector,
    CompositorStatsSnapshot, COMPOSITOR_HISTORY_CAPACITY, COMPOSITOR_PLUGIN_ID,
};
pub use emit::{
    compute_inherit_hash, resolve_border_shape, resolve_clip_shape, resolve_filters,
    resolve_mask_image,
    resolve_effective_is_dark_color_scheme, resolve_plugin_epoch, SceneSyncEnv,
};
pub use frame_hook::{
    node_targets, scene_layout_offsets, CompositorFrameHook, CompositorFrameHookList,
    FrameCommitHooks, LayoutOffsets, NodeTargets, TargetsOf,
};
pub use nativeview_layout::StyleCascade;
pub use hooks::{
    for_each_scrollbar_thumb, is_node_display_contents_effective,
    is_node_display_none_effective, is_subtree_display_none_effective, normalize_text_align,
    resolve_node_text_style, sanitize_scale, CompositorFrameHooks, CompositorPlugins,
    HookOverrides, NoFrameHooks, NoPlugins, PluginPaintPhase,
};
pub use nativeview_layout::SceneDirtyKind;
pub use paint_op::{DisplayList, PaintOp};
pub use paragraph_arena::SceneParagraph;
pub use property_tree::{
    node_outset_px_of, outline_outset_px_of, ChunkIdx, ClipNode, ClipSlot, EffectNode, FilterSlot,
    PropertyTrees,
    ScrollPropIdx, FILTER_SLOT_NONE, MASK_SLOT_NONE,
    ScrollPropertyNode, TransformNode,
};
pub use replay::display_list::materialize_scene_display_list;
pub use replay::{DeferredScope, DeferredScopes, PoppedScope};
pub use replay::{
    replay_scene_into, replay_scene_into_clipped, replay_scene_into_filtered, snap_world_rect,
    translate_rect, ReplayFilter, ReplaySink, SdfBatchSink, SdfQuadInstance, SDF_KIND_RECT,
    SDF_KIND_SHADOW, UNCLIPPED_RECT,
};
pub use scene::{CompositorScene, SceneSyncStats, SyncCommitParams};
pub use sync::CompositorStackingStyleSource;
pub use nativeview_tables::tables::{
    default_control_watched_slots, interactive_watched_slots, is_node_rtl, resolve_node_rtl,
};
pub use edit_host::{EditHostBackend, RetainedEditHost};
pub use preedit_measure::{
    relayout_preedit_in_scene, shift_styled_ranges, splice_preedit_text, PreeditMeasureHook,
    PreeditMeasureState,
};
pub use table_registry::{
    bump_plugin_epoch, next_plugin_epoch, CompositorTableSystem, RetainedTableRegistry,
};
