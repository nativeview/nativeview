//! Local-space retained [`CompositorScene`] and property trees for 120 Hz `COMPOSITE` updates
//! and dirty-only `PAINT` chunk rebuilds.
//!
//! - **120 Hz `COMPOSITE` fast path**: scrolling, `Visual::opacity`, and `Transform` updates
//!   mutate [`PropertyTrees`] in O(dirty) with **zero** paint-op re-emission and **zero** heap
//!   allocations.
//! - **Dirty-only `PAINT` path**: background, border, shadow, image, text, focus, and plugin edits
//!   re-emit only the affected node chunks, with `xxh64`-keyed inherited-typography & visibility
//!   stop-pruning.
//! - **Structural `LAYOUT` path**: preserves unchanged node-local ops across pure `(x, y)` moves.

mod bridge;
pub mod chunks;
mod emit;
mod emit_helpers;
pub mod property_tree;
pub mod replay;
#[cfg(feature = "skia")]
mod replay_skia;
mod replay_software;
mod sync;

#[cfg(test)]
mod oracle_tests;

use nve_abi::table::effect;
use nve_abi::{ColorRgba, NodeId};
use nve_components::tables::{Motion, Responsive, Scroll, TextInput, Typography};
use nve_engine::{StoreLayoutEngine, Viewport};
use nve_store::{ChangeSet, NodeId as StoreNodeId, NodeStore, NveTable, TableEventBus};

pub use chunks::{ChunkArenas, LocalPaintOp, NodeChunkMeta, ResolvedChunkText};
use emit::{is_node_display_none_effective, SceneSyncEnv};
pub use property_tree::{
    ChunkIdx, ClipId, ClipNode, EffectId, EffectNode, PropertyTrees, TransformId, TransformNode,
};
pub use replay::materialize_scene_display_list;
#[cfg(feature = "skia")]
pub(crate) use replay_skia::paint_scene_onto_skia_canvas;
pub(crate) use replay_software::rasterize_scene_inner;

use crate::display_list::{scroll_shift_for, InheritedTextStyle};
use crate::raster::PixelBuffer;
use crate::table_system::SkiaTableRegistry;
use crate::text::CosmicTextEngine;
use crate::DisplayList;

/// Classification of the minimal work required to synchronize [`CompositorScene`] for a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneDirtyKind {
    /// No visible scene changes occurred.
    None,
    /// Only property-tree inputs (`opacity`, `transform`, `scroll`, or `z_index`) changed.
    CompositeOnly,
    /// One or more nodes need local paint-chunk re-emission (no layout/tree changes).
    PaintOnly,
    /// Tree topology, layout, viewport, or `display: none` changed.
    LayoutOrTree,
}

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
    /// Direct dense lookup indexed by `StoreNodeId::index()` (`ChunkIdx::NONE` if absent).
    pub(crate) node_to_chunk: Vec<ChunkIdx>,
    pub(crate) chunks: Vec<NodeChunkMeta>,
    pub(crate) free_chunks: Vec<ChunkIdx>,
    pub(crate) props: PropertyTrees,
    pub(crate) arenas: ChunkArenas,
    pub(crate) stats: SceneSyncStats,
    pub(super) walk_scratch: Vec<(StoreNodeId, ChunkIdx, bool, InheritedTextStyle)>,
    pub(super) dirty_nodes_scratch: Vec<StoreNodeId>,
    pub(super) z_parents_scratch: Vec<StoreNodeId>,
    pub(super) sort_scratch: Vec<StoreNodeId>,
    pub(super) live_epoch_marks: Vec<u64>,
    pub(super) live_epoch: u64,
    pub(super) touched_epoch_marks: Vec<u64>,
    pub(super) touched_epoch: u64,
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
    pub fn property_epoch(&self) -> u64 {
        self.props.epoch
    }

    #[inline]
    pub fn viewport_size(&self) -> (f32, f32) {
        (self.viewport_width, self.viewport_height)
    }

    #[inline]
    pub fn chunk_for_node(&self, id: StoreNodeId) -> Option<&NodeChunkMeta> {
        let &cidx = self.node_to_chunk.get(id.index())?;
        if cidx.is_none() {
            return None;
        }
        let meta = self.chunks.get(cidx.index())?;
        meta.is_live().then_some(meta)
    }

    pub fn clear(&mut self) {
        self.initialized = false;
        self.root = None;
        self.node_to_chunk.clear();
        self.chunks.clear();
        self.free_chunks.clear();
        self.props.clear();
        self.arenas.clear();
        self.walk_scratch.clear();
        self.dirty_nodes_scratch.clear();
        self.z_parents_scratch.clear();
        self.sort_scratch.clear();
        self.live_epoch_marks.clear();
        self.live_epoch = 0;
        self.touched_epoch_marks.clear();
        self.touched_epoch = 0;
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
        rasterize_scene_inner(self, buffer, scale_factor, clear_color, Some(text_engine), None);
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
        events: &mut TableEventBus,
    ) {
        rasterize_scene_inner(
            self,
            buffer,
            scale_factor,
            clear_color,
            Some(text_engine),
            Some((store, registry, events)),
        );
    }

    /// Software-rasterizes this scene using the deterministic 5x7 bitmap font.
    pub fn rasterize_bitmap(
        &self,
        buffer: &mut PixelBuffer,
        scale_factor: f32,
        clear_color: ColorRgba,
    ) {
        rasterize_scene_inner(self, buffer, scale_factor, clear_color, None, None);
    }

    /// Classifies the minimal sync tier needed for `changes`.
    pub(crate) fn classify_commit(
        &self,
        changes: &ChangeSet,
        viewport: Viewport,
        viewport_dirty: bool,
        has_plugins: bool,
    ) -> SceneDirtyKind {
        let vp_changed = viewport_dirty
            || (self.viewport_width - viewport.width).abs() > f32::EPSILON
            || (self.viewport_height - viewport.height).abs() > f32::EPSILON
            || (self.scale_factor - viewport.scale_factor).abs() > f32::EPSILON;

        if !self.initialized
            || vp_changed
            || !changes.created.is_empty()
            || !changes.removed.is_empty()
            || !changes.children.is_empty()
            || changes.effects_union() & (effect::LAYOUT | effect::MEASURE) != 0
            || changes.table(Responsive::slot()).is_some()
            || changes.table(Scroll::slot()).is_some()
            || changes.table(TextInput::slot()).is_some()
        {
            return SceneDirtyKind::LayoutOrTree;
        }

        if changes.is_empty() {
            return SceneDirtyKind::None;
        }

        let fx_union = changes.effects_union();
        let has_paint = (fx_union & effect::PAINT) != 0
            || !changes.commands.is_empty()
            || !changes.resources_defined.is_empty()
            || !changes.resources_released.is_empty()
            || changes.table(Motion::slot()).is_some()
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
    pub(crate) fn sync_commit<L: StoreLayoutEngine>(
        &mut self,
        env: &SceneSyncEnv<'_, L>,
        changes: &ChangeSet,
        viewport: Viewport,
        viewport_dirty: bool,
        plugin_dirty_nodes: &[StoreNodeId],
        plugin_base_epoch_changed: bool,
    ) -> SceneDirtyKind {
        let vp_changed = viewport_dirty
            || (self.viewport_width - viewport.width).abs() > f32::EPSILON
            || (self.viewport_height - viewport.height).abs() > f32::EPSILON
            || (self.scale_factor - viewport.scale_factor).abs() > f32::EPSILON;

        let mut kind = self.classify_commit(
            changes,
            viewport,
            viewport_dirty,
            !env.table_registry.iter().is_empty(),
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

        match kind {
            SceneDirtyKind::None => {}
            SceneDirtyKind::CompositeOnly => {
                self.stats.composite_fast_paths += 1;
                self.sync_composite_from_changes(env, changes);
            }
            SceneDirtyKind::PaintOnly => {
                self.stats.paint_incremental_paths += 1;
                self.sync_paint_from_changes(env, changes, plugin_dirty_nodes);
            }
            SceneDirtyKind::LayoutOrTree => {
                self.stats.layout_tree_syncs += 1;
                self.sync_full_tree(
                    env,
                    changes,
                    plugin_dirty_nodes,
                    vp_changed || plugin_base_epoch_changed,
                );
            }
        }
        kind
    }

    /// O(1) 120 Hz scroll update: mutates the scroll container's property node (plus any sticky
    /// nodes in O(#sticky)) with zero paint-op re-emission and zero allocations.
    pub(crate) fn update_scroll<L: StoreLayoutEngine>(
        &mut self,
        env: &SceneSyncEnv<'_, L>,
        scroll_id: StoreNodeId,
        clamped_x: f32,
        clamped_y: f32,
    ) -> bool {
        if !self.initialized {
            return false;
        }
        let Some(&cidx) = self.node_to_chunk.get(scroll_id.index()) else {
            return false;
        };
        if cidx.is_none() || !self.chunks[cidx.index()].is_live() {
            return false;
        }
        let tid = self.chunks[cidx.index()].transform_id;
        let (shift_x, shift_y) = scroll_shift_for(env.store, env.scroll_offsets, scroll_id);
        let tf = &mut self.props.transforms[tid.index()];
        tf.scroll_raw_x = clamped_x;
        tf.scroll_raw_y = clamped_y;
        tf.scroll_shift_x = shift_x;
        tf.scroll_shift_y = shift_y;

        for i in 0..self.props.sticky_chunks.len() {
            let (sid, scidx) = self.props.sticky_chunks[i];
            if scidx.is_some()
                && scidx.index() < self.chunks.len()
                && self.chunks[scidx.index()].is_live()
            {
                let (stx, sty) = env.layout_tree.compute_sticky_delta(env.store, sid);
                let stid = self.chunks[scidx.index()].transform_id;
                self.props.transforms[stid.index()].sticky_x = stx;
                self.props.transforms[stid.index()].sticky_y = sty;
            }
        }
        self.props.bump_epoch();
        self.stats.scroll_fast_paths += 1;
        true
    }

    /// O(dirty) 120 Hz property update for opacity/transform animations (zero op emission, 0 alloc).
    pub(crate) fn update_composite_nodes<L: StoreLayoutEngine>(
        &mut self,
        env: &SceneSyncEnv<'_, L>,
        nodes: &[NodeId],
    ) {
        if !self.initialized || nodes.is_empty() {
            return;
        }
        for &raw in nodes {
            let id = StoreNodeId(raw);
            let Some(&cidx) = self.node_to_chunk.get(id.index()) else {
                continue;
            };
            if cidx.is_none() || !self.chunks[cidx.index()].is_live() {
                continue;
            }
            let meta = self.chunks[cidx.index()];
            let mut style = env.layout_tree.effective_visual(env.store, id);
            env.motion.apply_animated_style(raw, &mut style);
            self.props.effects[meta.effect_id.index()].opacity = style.opacity;

            let eff_tf = env.motion.resolve_animated_transform(
                raw,
                env.layout_tree.effective_transform(env.store, id),
            );
            self.props.transforms[meta.transform_id.index()].set_transform(eff_tf);
        }
        self.props.bump_epoch();
        self.stats.composite_fast_paths += 1;
    }

    /// O(dirty) incremental paint update (focus, caret, IME, interaction hover/active, color anims).
    pub(crate) fn update_dirty_paint_nodes<L: StoreLayoutEngine>(
        &mut self,
        env: &SceneSyncEnv<'_, L>,
        nodes: &[NodeId],
    ) {
        if !self.initialized || nodes.is_empty() {
            return;
        }
        self.dirty_nodes_scratch.clear();
        for &raw in nodes {
            let id = StoreNodeId(raw);
            if env.store.is_live(id) {
                let now_none = is_node_display_none_effective(env.store, env.layout_tree, id);
                let prev_none = self
                    .node_to_chunk
                    .get(id.index())
                    .copied()
                    .filter(|c| c.is_some())
                    .is_none_or(|c| {
                        let m = self.chunks[c.index()];
                        !m.is_live() || m.is_display_none()
                    });
                if now_none != prev_none {
                    self.stats.layout_tree_syncs += 1;
                    self.sync_full_tree(env, &ChangeSet::default(), &[], true);
                    return;
                }
                self.dirty_nodes_scratch.push(id);
            }
        }
        self.stats.paint_incremental_paths += 1;
        self.reemit_dirty_nodes_with_inheritance(env);
    }
}
