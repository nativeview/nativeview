//! Local-space retained [`CompositorScene`] and property trees for 120 Hz `COMPOSITE` updates
//! and dirty-only `PAINT` chunk rebuilds.
//!
//! - **120 Hz `COMPOSITE` fast path**: scrolling, `Visual::opacity`, `Transform`, and `z_index`
//!   updates mutate [`PropertyTrees`] / in-place child order in O(dirty) with **zero** paint-op
//!   re-emission and **zero** heap allocations.
//! - **Dirty-only `PAINT` path**: background, border, shadow, image, text, focus, and plugin edits
//!   re-emit only the affected node chunks, with `xxh64`-keyed inherited-typography & visibility
//!   stop-pruning and automatic `display: none` transition detection.
//! - **Structural `LAYOUT` path**: preserves unchanged node-local ops across pure `(x, y)` moves.

mod bridge;
pub mod chunks;
mod emit;
pub(crate) mod emit_helpers;
pub mod paragraph_arena;
pub mod property_tree;
pub mod replay;
mod replay_clips;
mod replay_display_list;
#[cfg(feature = "skia")]
mod replay_skia;
mod replay_software;
pub(crate) mod sync;
mod sync_dirty;

#[cfg(test)]
mod inset_shadow_parity_tests;
#[cfg(test)]
mod inset_shadow_tests;
#[cfg(test)]
mod oracle_edge_more_tests;
#[cfg(test)]
mod oracle_edge_tests;
#[cfg(test)]
mod oracle_lifecycle_tests;
#[cfg(test)]
mod oracle_tests;

use nve_abi::table::effect;
use nve_abi::{ColorRgba, EventBatchBuf, NodeId};
use nve_engine::Viewport;
use nve_layout::{InspectorHeatTracker, ScopeIdx, StackingPlan, StoreLayoutEngine};
use nve_store::{ChangeSet, NodeStore, NveTable};
use nve_tables::tables::{DebugId, Responsive, Scroll, Transform, Typography};

pub use chunks::{ChunkArenas, LocalPaintOp, NodeChunkMeta, ResolvedChunkText};
use emit::SceneSyncEnv;
pub use paragraph_arena::SceneParagraph;
pub use property_tree::{
    ChunkIdx, ClipNode, EffectNode, PropertyTrees, ScrollPropIdx, ScrollPropertyNode, TransformNode,
};
pub use replay_display_list::materialize_scene_display_list;
#[cfg(feature = "skia")]
pub(crate) use replay_skia::paint_scene_onto_skia_canvas;
pub(crate) use replay_software::rasterize_scene_inner;

use crate::frame_hook::SkiaFrameHooks;
use crate::raster::PixelBuffer;
use crate::table_system::SkiaTableRegistry;
use crate::text::CosmicTextEngine;
use crate::DisplayList;

pub use nve_layout::SceneDirtyKind;

/// Cumulative diagnostic counters recording which synchronization paths [`CompositorScene`] took.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SceneSyncStats {
    pub last_dirty_kind: Option<SceneDirtyKind>,
    pub composite_fast_paths: u64,
    pub paint_incremental_paths: u64,
    pub layout_tree_syncs: u64,
    pub chunks_emitted: u64,
    pub scroll_fast_paths: u64,
}

/// Local-space retained compositor scene owned by [`crate::SkiaBackend`].
#[derive(Debug, Clone, Default)]
pub struct CompositorScene {
    pub(crate) initialized: bool,
    pub(crate) root: Option<ChunkIdx>,
    pub(crate) viewport_width: f32,
    pub(crate) viewport_height: f32,
    pub(crate) scale_factor: f32,
    /// Direct dense lookup indexed by `NodeId::index()` (`ChunkIdx::NONE` if absent).
    /// All lookups verify `chunks[cidx].is_live() && chunks[cidx].node_id == id`.
    pub(crate) node_to_chunk: Vec<ChunkIdx>,
    pub(crate) chunks: Vec<NodeChunkMeta>,
    pub(crate) free_chunks: Vec<ChunkIdx>,
    pub(crate) props: PropertyTrees,
    pub(crate) arenas: ChunkArenas,
    pub(crate) stacking: StackingPlan,
    pub(crate) stacking_store_key: (u64, u64),
    pub(crate) stats: SceneSyncStats,
    pub(super) walk_scratch: Vec<(NodeId, ChunkIdx, bool, Option<ResolvedChunkText>)>,
    pub(super) dirty_nodes_scratch: Vec<NodeId>,
    pub(super) resort_scopes_scratch: Vec<ScopeIdx>,
    pub(super) live_epoch_marks: Vec<u64>,
    pub(super) live_epoch: u64,
    pub(super) touched_epoch_marks: Vec<u64>,
    pub(super) touched_epoch: u64,
    pub(super) dirty_queued_marks: Vec<u64>,
    pub(super) dirty_done_marks: Vec<u64>,
    pub(super) dirty_epoch: u64,
    pub(super) resort_scope_marks: Vec<u64>,
    pub(super) resort_scope_epoch: u64,
}

impl CompositorScene {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    #[inline]
    pub fn stats(&self) -> SceneSyncStats {
        self.stats
    }

    #[inline]
    pub fn reset_stats(&mut self) {
        self.stats = SceneSyncStats::default();
    }

    #[inline]
    pub fn live_op_count(&self) -> usize {
        self.arenas.live_op_count
    }

    #[inline]
    pub fn arena_compactions(&self) -> u64 {
        self.arenas.compactions
    }

    #[inline]
    pub fn stacking_plan(&self) -> &StackingPlan {
        &self.stacking
    }

    #[inline]
    pub(crate) fn matches_store(&self, store: &NodeStore) -> bool {
        self.stacking_store_key == (store.instance_id(), store.commit_epoch())
    }

    #[inline]
    pub fn ordered_items_len(&self) -> usize {
        self.stacking.ordered_items.len()
    }

    #[inline]
    pub fn viewport_size(&self) -> (f32, f32) {
        (self.viewport_width, self.viewport_height)
    }

    /// Generation-checked lookup returning the live [`ChunkIdx`] for `id`, or `None` if absent,
    /// retired, or occupied by a different generation at the recycled slot index.
    #[inline]
    pub fn live_chunk_idx(&self, id: NodeId) -> Option<ChunkIdx> {
        let &cidx = self.node_to_chunk.get(id.index())?;
        if cidx.is_none() {
            return None;
        }
        let meta = self.chunks.get(cidx.index())?;
        (meta.is_live() && meta.node_id == id).then_some(cidx)
    }

    #[inline]
    pub fn chunk_for_node(&self, id: NodeId) -> Option<&NodeChunkMeta> {
        let cidx = self.live_chunk_idx(id)?;
        self.chunks.get(cidx.index())
    }

    #[inline]
    pub fn transform_for_node(&self, id: NodeId) -> Option<&TransformNode> {
        let cidx = self.live_chunk_idx(id)?;
        self.props.transforms.get(cidx.index())
    }

    #[inline]
    pub fn effect_for_node(&self, id: NodeId) -> Option<&EffectNode> {
        let cidx = self.live_chunk_idx(id)?;
        self.props.effects.get(cidx.index())
    }

    #[inline]
    pub fn clip_for_node(&self, id: NodeId) -> Option<&ClipNode> {
        let cidx = self.live_chunk_idx(id)?;
        self.props.clips.get(cidx.index())
    }

    /// O(1) cached `(viewport_w, viewport_h, content_w, content_h)` for a live `Scroll` container.
    #[inline]
    pub(crate) fn cached_scroll_bounds(&self, id: NodeId) -> Option<(f32, f32, f32, f32)> {
        if !self.initialized {
            return None;
        }
        let cidx = self.live_chunk_idx(id)?;
        let tf = self.props.transforms.get(cidx.index())?;
        if tf.scroll_idx.is_none() {
            return None;
        }
        let sc = self.props.scrolls.get(tf.scroll_idx.index())?;
        Some((tf.width, tf.height, sc.content_w, sc.content_h))
    }

    pub fn clear(&mut self) {
        self.initialized = false;
        self.root = None;
        self.node_to_chunk.clear();
        self.chunks.clear();
        self.free_chunks.clear();
        self.props.clear();
        self.arenas.clear();
        self.stacking.clear();
        self.stacking_store_key = (0, 0);
        self.walk_scratch.clear();
        self.dirty_nodes_scratch.clear();
        self.resort_scopes_scratch.clear();
        self.live_epoch_marks.clear();
        self.live_epoch = 0;
        self.touched_epoch_marks.clear();
        self.touched_epoch = 0;
        self.dirty_queued_marks.clear();
        self.dirty_done_marks.clear();
        self.dirty_epoch = 0;
        self.resort_scope_marks.clear();
        self.resort_scope_epoch = 0;
    }

    /// Flattens this retained scene into `out` at `scale_factor`.
    pub fn materialize_display_list(&self, scale_factor: f32, out: &mut DisplayList) {
        materialize_scene_display_list(self, scale_factor, out);
    }

    /// Software-rasterizes this scene directly into `buffer` using `text_engine`.
    pub fn rasterize_with_text_engine(
        &self,
        buffer: &mut PixelBuffer,
        scale_factor: f32,
        clear_color: ColorRgba,
        text_engine: &CosmicTextEngine,
    ) {
        rasterize_scene_inner(
            self,
            buffer,
            scale_factor,
            clear_color,
            Some(text_engine),
            None,
            None,
        );
    }

    /// Software-rasterizes this scene including registered [`SkiaTableRegistry`] plugins.
    #[allow(clippy::too_many_arguments)]
    pub fn rasterize_with_plugins(
        &self,
        buffer: &mut PixelBuffer,
        scale_factor: f32,
        clear_color: ColorRgba,
        text_engine: &CosmicTextEngine,
        store: &NodeStore,
        registry: &SkiaTableRegistry,
        events: &mut EventBatchBuf,
    ) {
        rasterize_scene_inner(
            self,
            buffer,
            scale_factor,
            clear_color,
            Some(text_engine),
            Some((store, registry, events)),
            None,
        );
    }

    /// Software-rasterizes this scene with registered plugins reusing a caller-owned RGBA scratch
    /// buffer (zero allocations on steady-state frames).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn rasterize_with_plugins_and_scratch(
        &self,
        buffer: &mut PixelBuffer,
        scale_factor: f32,
        clear_color: ColorRgba,
        text_engine: &CosmicTextEngine,
        store: &NodeStore,
        registry: &SkiaTableRegistry,
        events: &mut EventBatchBuf,
        plugin_scratch: &mut PixelBuffer,
    ) {
        rasterize_scene_inner(
            self,
            buffer,
            scale_factor,
            clear_color,
            Some(text_engine),
            Some((store, registry, events)),
            Some(plugin_scratch),
        );
    }

    /// Software-rasterizes this scene using the deterministic 5x7 bitmap font.
    pub fn rasterize_bitmap(
        &self,
        buffer: &mut PixelBuffer,
        scale_factor: f32,
        clear_color: ColorRgba,
    ) {
        rasterize_scene_inner(self, buffer, scale_factor, clear_color, None, None, None);
    }

    /// Classifies the minimal sync tier needed for `changes`.
    pub(crate) fn classify_commit(
        &self,
        changes: &ChangeSet,
        vp_changed: bool,
        has_plugins: bool,
        frame_hooks: &SkiaFrameHooks,
    ) -> SceneDirtyKind {
        if !self.initialized
            || vp_changed
            || !changes.created.is_empty()
            || !changes.removed.is_empty()
            || !changes.children.is_empty()
            || changes.effects_union() & (effect::LAYOUT | effect::MEASURE | effect::REALIZE) != 0
            || changes.table(Responsive::slot()).is_some()
        {
            return SceneDirtyKind::LayoutOrTree;
        }
        if let Some(tc) = changes.table(Scroll::slot()) {
            let needs_tree_rebuild = !tc.detached.is_empty()
                || tc.nodes.iter().any(|&id| {
                    self.live_chunk_idx(id).is_none_or(|cidx| {
                        let tf = &self.props.transforms[cidx.index()];
                        tf.scroll_idx.is_none()
                            || (tf.flags & property_tree::TF_SHOW_SCROLLBARS) == 0
                    })
                });
            if needs_tree_rebuild {
                return SceneDirtyKind::LayoutOrTree;
            }
        }

        if changes.is_empty() {
            return SceneDirtyKind::None;
        }

        let fx_union = changes.effects_union();
        let has_paint = (fx_union & effect::PAINT) != 0
            || !changes.commands.is_empty()
            || !changes.resources_defined.is_empty()
            || !changes.resources_released.is_empty()
            || frame_hooks.watches_changes(changes)
            || changes.table(Typography::slot()).is_some();

        if has_paint || (has_plugins && !changes.tables().is_empty() && fx_union == 0) {
            return SceneDirtyKind::PaintOnly;
        }

        if (fx_union & effect::COMPOSITE) != 0 {
            return SceneDirtyKind::CompositeOnly;
        }

        SceneDirtyKind::None
    }

    /// Synchronizes this retained scene for a committed frame using the cheapest valid path.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sync_commit<L: StoreLayoutEngine>(
        &mut self,
        env: &SceneSyncEnv<'_, L>,
        changes: &ChangeSet,
        viewport: Viewport,
        viewport_dirty: bool,
        plugin_dirty_nodes: &[NodeId],
        plugin_base_epoch_changed: bool,
        mut inspector_heat: Option<&mut InspectorHeatTracker>,
    ) -> SceneDirtyKind {
        let vp_changed = viewport_dirty
            || (self.viewport_width - viewport.width).abs() > f32::EPSILON
            || (self.viewport_height - viewport.height).abs() > f32::EPSILON
            || (self.scale_factor - viewport.scale_factor).abs() > f32::EPSILON;

        let mut kind = self.classify_commit(
            changes,
            vp_changed,
            !env.table_registry.iter().is_empty(),
            env.frame_hooks,
        );
        if plugin_base_epoch_changed && kind != SceneDirtyKind::LayoutOrTree {
            kind = SceneDirtyKind::LayoutOrTree;
        } else if !plugin_dirty_nodes.is_empty()
            && matches!(kind, SceneDirtyKind::None | SceneDirtyKind::CompositeOnly)
        {
            kind = SceneDirtyKind::PaintOnly;
        }

        self.viewport_width = viewport.width;
        self.viewport_height = viewport.height;
        self.scale_factor = viewport.scale_factor;
        self.stats.last_dirty_kind = Some(kind);

        let overlay_anchor_changed = !self.props.top_layer_chunks.is_empty()
            && (changes.table(Transform::slot()).is_some()
                || changes.table(DebugId::slot()).is_some());

        match kind {
            SceneDirtyKind::None => {
                let mut moved = false;
                if !env.layout_tree.scene().last_reconciled_scroll_nodes().is_empty() {
                    self.sync_reconciled_scrolls(env);
                    moved = true;
                }
                if overlay_anchor_changed && self.refresh_top_layer_overlays(env) {
                    moved = true;
                }
                if moved {
                    self.stats.last_dirty_kind = Some(SceneDirtyKind::CompositeOnly);
                }
            }
            SceneDirtyKind::CompositeOnly => {
                self.stats.composite_fast_paths += 1;
                self.sync_composite_from_changes(env, changes);
                self.sync_reconciled_scrolls(env);
                if overlay_anchor_changed {
                    let _ = self.refresh_top_layer_overlays(env);
                }
            }
            SceneDirtyKind::PaintOnly => {
                self.sync_paint_from_changes(
                    env,
                    changes,
                    plugin_dirty_nodes,
                    inspector_heat.as_deref_mut(),
                );
                if self.stats.last_dirty_kind != Some(SceneDirtyKind::LayoutOrTree) {
                    self.sync_reconciled_scrolls(env);
                    if overlay_anchor_changed {
                        let _ = self.refresh_top_layer_overlays(env);
                    }
                }
            }
            SceneDirtyKind::LayoutOrTree => {
                self.stats.layout_tree_syncs += 1;
                self.sync_full_tree(
                    env,
                    changes,
                    plugin_dirty_nodes,
                    vp_changed || plugin_base_epoch_changed,
                    false,
                    inspector_heat,
                );
            }
        }
        self.stacking_store_key = (env.store.instance_id(), env.store.commit_epoch());
        self.stats.last_dirty_kind.unwrap_or(kind)
    }

    /// O(1) 120 Hz scroll update: mutates the scroll container's sparse scroll property node
    /// (plus any sticky nodes in O(#sticky)) with zero paint-op re-emission and zero allocations.
    pub(crate) fn update_scroll<L: StoreLayoutEngine>(
        &mut self,
        env: &SceneSyncEnv<'_, L>,
        scroll_id: NodeId,
        clamped_x: f32,
        clamped_y: f32,
    ) -> bool {
        if !self.initialized {
            return false;
        }
        let Some(cidx) = self.live_chunk_idx(scroll_id) else {
            return false;
        };
        let scroll_idx = self.props.transforms[cidx.index()].scroll_idx;
        if scroll_idx.is_none() {
            return false;
        }
        let (shift_x, shift_y) = env
            .layout_tree
            .scene()
            .compositor_scroll_shift(env.store, scroll_id);
        let (overscroll_x, overscroll_y) = env.layout_tree.scene().scroll_overscroll(scroll_id);
        let sc = &mut self.props.scrolls[scroll_idx.index()];
        sc.scroll_raw_x = clamped_x;
        sc.scroll_raw_y = clamped_y;
        sc.scroll_shift_x = shift_x;
        sc.scroll_shift_y = shift_y;
        sc.overscroll_x = overscroll_x;
        sc.overscroll_y = overscroll_y;

        for i in 0..self.props.sticky_chunks.len() {
            let (sid, scidx) = self.props.sticky_chunks[i];
            if scidx.is_some()
                && let Some(meta) = self.chunks.get(scidx.index())
                && meta.is_live()
                && meta.node_id == sid
            {
                let (stx, sty) = env.layout_tree.compute_sticky_delta(env.store, sid);
                let stf = &mut self.props.transforms[scidx.index()];
                stf.sticky_x = stx;
                stf.sticky_y = sty;
            }
        }
        let _ = self.refresh_top_layer_overlays(env);
        self.stats.last_dirty_kind = Some(SceneDirtyKind::CompositeOnly);
        self.stats.scroll_fast_paths += 1;
        true
    }
}
