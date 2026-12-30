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

use std::sync::atomic::{AtomicU64, Ordering};

use nativeview_abi::table::effect;
use nativeview_abi::NodeId;
use nativeview_engine::Viewport;
use nativeview_layout::{InspectorHeatTracker, SceneDirtyKind, ScopeIdx, StackingPlan, StoreLayoutEngine};
use nativeview_store::{ChangeSet, NodeStore, NvTable};
use nativeview_tables::tables::{DebugId, Overlay, Responsive, Scroll, Transform, Typography};

use crate::chunks::{ChunkArenas, NodeChunkMeta, ResolvedChunkText};
use crate::damage::{DamageHistory, DamageRegion};
use crate::emit::SceneSyncEnv;
use crate::hooks::{CompositorFrameHooks, CompositorPlugins};
use crate::property_tree::{
    self, ChunkIdx, ClipNode, EffectNode, PropertyTrees, TransformNode,
};
use crate::replay::display_list::materialize_scene_display_list;
use crate::DisplayList;

static NEXT_SCENE_ID: AtomicU64 = AtomicU64::new(1);

#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub(crate) struct SceneId(pub u64);

/// Frame commit inputs passed to [`CompositorScene::sync_commit`].
#[derive(Debug, Clone, Copy)]
pub struct SyncCommitParams<'a> {
    /// Diff produced by the latest `NodeStore` transaction commit.
    pub changes: &'a ChangeSet,
    /// Active viewport dimensions and display scale factor.
    pub viewport: Viewport,
    /// `true` when viewport dimensions or scale factor changed since the previous sync.
    pub viewport_dirty: bool,
    /// `true` when layout ran on this commit (requiring transform/geometry synchronization).
    pub layout_ran: bool,
    /// Extra node IDs dirtied out-of-band by table-system paint plugins (e.g. async image decode).
    pub plugin_dirty_nodes: &'a [NodeId],
    /// `true` when the global plugin base epoch incremented (triggering plugin chunk refresh).
    pub plugin_base_epoch_changed: bool,
}

/// Cumulative diagnostic counters recording which synchronization paths [`CompositorScene`] took.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SceneSyncStats {
    /// Synchronization tier chosen on the most recent commit.
    pub last_dirty_kind: Option<SceneDirtyKind>,
    /// Number of commits handled via the zero-reemit `COMPOSITE` fast path.
    pub composite_fast_paths: u64,
    /// Number of commits handled via dirty-only incremental `PAINT` chunk rebuilds.
    pub paint_incremental_paths: u64,
    /// Number of commits handled via incremental structural `LAYOUT` updates.
    pub layout_incremental_paths: u64,
    /// Number of full layout-tree rebuilds performed.
    pub layout_tree_syncs: u64,
    /// Number of CSS 2.1 Appendix E stacking-plan rebuilds performed.
    pub stacking_rebuilds: u64,
    /// Total node paint chunks emitted across all commits.
    pub chunks_emitted: u64,
    /// Number of commits satisfied by O(dirty) scroll-offset fast paths.
    pub scroll_fast_paths: u64,
}

/// One pending node of the scene-sync tree walk: `(node, parent chunk, inherited hidden,
/// inherited RTL, inherited dark mode, ancestor changed, parent text)`.
pub(crate) type WalkFrame = (NodeId, ChunkIdx, bool, bool, bool, bool, Option<ResolvedChunkText>);

/// Renderer-agnostic local-space retained compositor scene.
#[derive(Debug, Clone)]
pub struct CompositorScene {
    pub(crate) scene_id: SceneId,
    pub(crate) damage_epoch: u64,
    pub(crate) damage_history: DamageHistory,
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
    pub(crate) scrollbar_order: crate::replay::ScrollbarOrder,
    /// Visible nodes promoted into the top layer by frame hooks, in document order (rebuilt by
    /// every full tree sync; the stacking plan paints them above every open overlay).
    pub(crate) promoted: Vec<NodeId>,
    pub(crate) stacking_store_key: (u64, u64),
    pub(crate) last_responsive_epoch: u64,
    /// The [`nativeview_layout::LaidOutScene::changed_epochs`] of the corners and the texts that this scene has.
    pub(crate) synced_changes: [u64; 2],
    pub(crate) last_top_layer_gen: u64,
    pub(crate) stats: SceneSyncStats,
    pub(crate) walk_scratch: Vec<WalkFrame>,
    pub(crate) dirty_nodes_scratch: Vec<NodeId>,
    pub(crate) resort_scopes_scratch: Vec<ScopeIdx>,
    pub(crate) live_epoch_marks: Vec<u64>,
    pub(crate) live_epoch: u64,
    pub(crate) touched_epoch_marks: Vec<u64>,
    pub(crate) touched_epoch: u64,
    pub(crate) dirty_queued_marks: Vec<u64>,
    pub(crate) dirty_done_marks: Vec<u64>,
    pub(crate) dirty_epoch: u64,
    pub(crate) resort_scope_marks: Vec<u64>,
    pub(crate) resort_scope_epoch: u64,
}

impl Default for CompositorScene {
    fn default() -> Self {
        Self::new()
    }
}

impl CompositorScene {
    /// Creates an empty, uninitialized [`CompositorScene`].
    pub fn new() -> Self {
        Self {
            scene_id: SceneId(NEXT_SCENE_ID.fetch_add(1, Ordering::Relaxed)),
            damage_epoch: 0,
            damage_history: DamageHistory::new(),
            initialized: false,
            root: None,
            viewport_width: 0.0,
            viewport_height: 0.0,
            scale_factor: 0.0,
            node_to_chunk: Vec::new(),
            chunks: Vec::new(),
            free_chunks: Vec::new(),
            props: PropertyTrees::default(),
            arenas: ChunkArenas::default(),
            stacking: StackingPlan::default(),
            scrollbar_order: Default::default(),
            promoted: Vec::new(),
            stacking_store_key: (0, 0),
            last_responsive_epoch: 0,
            synced_changes: [0; 2],
            last_top_layer_gen: 0,
            stats: SceneSyncStats::default(),
            walk_scratch: Vec::new(),
            dirty_nodes_scratch: Vec::new(),
            resort_scopes_scratch: Vec::new(),
            live_epoch_marks: Vec::new(),
            live_epoch: 0,
            touched_epoch_marks: Vec::new(),
            touched_epoch: 0,
            dirty_queued_marks: Vec::new(),
            dirty_done_marks: Vec::new(),
            dirty_epoch: 0,
            resort_scope_marks: Vec::new(),
            resort_scope_epoch: 0,
        }
    }

    /// Returns the process-unique identifier for this [`CompositorScene`] instance.
    #[inline]
    pub fn scene_id(&self) -> u64 {
        self.scene_id.0
    }

    /// Returns the monotonic damage commit counter incremented on every scene sync or mutation.
    #[inline]
    pub fn damage_epoch(&self) -> u64 {
        self.damage_epoch
    }

    /// Returns the [`DamageRegion`] produced by the most recent commit or incremental update.
    #[inline]
    pub fn last_damage(&self) -> DamageRegion {
        self.damage_history.last()
    }

    /// Returns the unioned [`DamageRegion`] covering the last `age` commits (`age == 0` or
    /// `age > history_len` returns full-viewport damage).
    #[inline]
    pub fn damage_for_buffer_age(&self, age: u8) -> DamageRegion {
        self.damage_history
            .damage_for_buffer_age(age, self.viewport_rect())
    }

    #[inline]
    pub(crate) fn push_damage(&mut self, region: DamageRegion) {
        self.damage_epoch = self.damage_epoch.wrapping_add(1);
        self.damage_history.push(region);
    }

    /// Returns `true` after the scene has completed at least one full layout/paint sync.
    #[inline]
    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    /// Returns cumulative synchronization statistics for profiling and tests.
    #[inline]
    pub fn stats(&self) -> SceneSyncStats {
        self.stats
    }

    /// Returns the slice of all retained [`NodeChunkMeta`] slots.
    #[inline]
    pub fn chunks(&self) -> &[NodeChunkMeta] {
        &self.chunks
    }

    /// Returns the backing [`ChunkArenas`] holding ops, strings, gradients, and paragraphs.
    #[inline]
    pub fn arenas(&self) -> &ChunkArenas {
        &self.arenas
    }

    /// Returns the SoA [`PropertyTrees`] aligned 1:1 with `self.chunks()`.
    #[inline]
    pub fn props(&self) -> &PropertyTrees {
        &self.props
    }

    /// Returns `id`'s retained visual/damage bounds rect (border box inflated outward by any
    /// positive outline extent `ceil(max(0, outline_offset + outline_width))`).
    #[inline]
    pub fn chunk_visual_bounds(&self, id: NodeId) -> Option<nativeview_engine::LayoutRect> {
        let cidx = self.live_chunk_idx(id)?;
        let tf = self.props.transforms[cidx.index()];
        let pad = f32::from(self.props.effects[cidx.index()].paint_outset_px);
        Some(nativeview_engine::LayoutRect {
            x: tf.base_x - pad,
            y: tf.base_y - pad,
            width: tf.width + pad * 2.0,
            height: tf.height + pad * 2.0,
        })
    }

    /// Zeroes all cumulative [`SceneSyncStats`] counters.
    #[inline]
    pub fn reset_stats(&mut self) {
        self.stats = SceneSyncStats::default();
    }

    /// Returns the number of live paint ops across all active node chunks.
    #[inline]
    pub fn live_op_count(&self) -> usize {
        self.arenas.live_op_count
    }

    /// Returns the total number of arena compactions performed so far.
    #[inline]
    pub fn arena_compactions(&self) -> u64 {
        self.arenas.compactions
    }

    /// Returns the embedded CSS 2.1 Appendix E [`StackingPlan`].
    #[inline]
    pub fn stacking_plan(&self) -> &StackingPlan {
        &self.stacking
    }

    /// Returns `true` iff at least one live descendant of `id` clips overflow (O(1) flat bitset).
    #[inline]
    pub fn has_clipping_descendant(&self, id: NodeId) -> bool {
        self.stacking.has_clipping_descendant(id)
    }

    /// Returns `true` iff `id` itself or any live descendant clips overflow (O(1) flat bitset).
    #[inline]
    pub fn subtree_clips(&self, id: NodeId) -> bool {
        self.stacking.subtree_has_clip(id)
    }

    /// Returns `true` if this scene's stacking plan matches `store`'s instance ID and commit epoch.
    #[inline]
    pub fn matches_store(&self, store: &NodeStore) -> bool {
        self.stacking_store_key == (store.instance_id(), store.commit_epoch())
    }

    /// Returns the number of ordered items in the embedded [`StackingPlan`].
    #[inline]
    pub fn ordered_items_len(&self) -> usize {
        self.stacking.ordered_items.len()
    }

    /// Returns the last synchronized `(viewport_width, viewport_height)` in logical pixels.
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

    /// Returns the live [`NodeChunkMeta`] for `id`, or `None` if not present.
    #[inline]
    pub fn chunk_for_node(&self, id: NodeId) -> Option<&NodeChunkMeta> {
        let cidx = self.live_chunk_idx(id)?;
        self.chunks.get(cidx.index())
    }

    /// Returns the live [`TransformNode`] for `id`, or `None` if not present.
    #[inline]
    pub fn transform_for_node(&self, id: NodeId) -> Option<&TransformNode> {
        let cidx = self.live_chunk_idx(id)?;
        self.props.transforms.get(cidx.index())
    }

    /// Returns the non-identity local [`Transform2D`] for `id`, or `None` when absent or identity.
    #[inline]
    pub fn local_transform_for_node(&self, id: NodeId) -> Option<nativeview_tables::transform::Transform2D> {
        let tf = self.transform_for_node(id)?;
        self.props.local_transform(tf)
    }

    /// Returns the live [`EffectNode`] for `id`, or `None` if not present.
    #[inline]
    pub fn effect_for_node(&self, id: NodeId) -> Option<&EffectNode> {
        let cidx = self.live_chunk_idx(id)?;
        self.props.effects.get(cidx.index())
    }

    /// Returns the live [`ClipNode`] for `id`, or `None` if not present.
    #[inline]
    pub fn clip_for_node(&self, id: NodeId) -> Option<&ClipNode> {
        let cidx = self.live_chunk_idx(id)?;
        self.props.clips.get(cidx.index())
    }

    /// O(1) cached `(viewport_w, viewport_h, content_w, content_h)` for a live `Scroll` container.
    #[inline]
    pub fn cached_scroll_bounds(&self, id: NodeId) -> Option<(f32, f32, f32, f32)> {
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

    /// Resets the scene to an empty uninitialized state while retaining backing buffer capacities.
    pub fn clear(&mut self) {
        self.initialized = false;
        self.root = None;
        self.node_to_chunk.clear();
        self.chunks.clear();
        self.free_chunks.clear();
        self.props.clear();
        self.arenas.clear();
        self.stacking.clear();
        self.scrollbar_order.clear();
        self.promoted.clear();
        self.stacking_store_key = (0, 0);
        self.last_responsive_epoch = 0;
        self.last_top_layer_gen = 0;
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
        self.damage_history.clear();
        self.damage_epoch = self.damage_epoch.wrapping_add(1);
    }

    /// Flattens this retained scene into `out` at `scale_factor`.
    pub fn materialize_display_list(&self, scale_factor: f32, out: &mut DisplayList) {
        materialize_scene_display_list(self, scale_factor, out);
    }

    /// Classifies the minimal sync tier needed for `changes`.
    pub fn classify_commit<H: CompositorFrameHooks>(
        &self,
        store: &NodeStore,
        changes: &ChangeSet,
        vp_changed: bool,
        has_plugins: bool,
        frame_hooks: &H,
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
                            || store.has::<Responsive>(id)
                            || ((tf.flags & property_tree::TF_SHOW_SCROLLBARS) != 0)
                                != nativeview_layout::shows_scrollbars(store, id)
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
    pub fn sync_commit<L: StoreLayoutEngine, H: CompositorFrameHooks, P: CompositorPlugins>(
        &mut self,
        env: &SceneSyncEnv<'_, L, H, P>,
        params: SyncCommitParams<'_>,
        mut inspector_heat: Option<&mut InspectorHeatTracker>,
    ) -> SceneDirtyKind {
        let SyncCommitParams {
            changes,
            viewport,
            viewport_dirty,
            layout_ran,
            plugin_dirty_nodes,
            plugin_base_epoch_changed,
        } = params;
        let vp_changed = viewport_dirty
            || (self.viewport_width - viewport.width).abs() > f32::EPSILON
            || (self.viewport_height - viewport.height).abs() > f32::EPSILON
            || (self.scale_factor - viewport.scale_factor).abs() > f32::EPSILON;

        let mut kind = self.classify_commit(
            env.store,
            changes,
            vp_changed || layout_ran,
            !env.plugins.is_empty(),
            env.frame_hooks,
        );
        let top_layer_changed = env.layout_scene.top_layer().generation() != self.last_top_layer_gen;
        if (plugin_base_epoch_changed || changes.tokens_changed || top_layer_changed)
            && kind != SceneDirtyKind::LayoutOrTree
        {
            kind = SceneDirtyKind::LayoutOrTree;
        } else if (!plugin_dirty_nodes.is_empty()
            || env.layout_scene.changed_epochs()[0] != self.synced_changes[0])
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

        let mut damage = DamageRegion::empty();
        if !self.initialized
            || vp_changed
            || plugin_base_epoch_changed
            || changes.tokens_changed
            || top_layer_changed
        {
            damage.mark_full(self.viewport_rect());
        }

        match kind {
            SceneDirtyKind::None => {
                let mut moved = false;
                if !env.layout_scene.last_reconciled_scroll_nodes().is_empty() {
                    self.sync_reconciled_scrolls(env, &mut damage);
                    moved = true;
                }
                if overlay_anchor_changed
                    && self.refresh_top_layer_overlays(
                        env,
                        inspector_heat.as_deref_mut(),
                        &mut damage,
                    )
                {
                    moved = true;
                }
                if moved {
                    self.stats.last_dirty_kind = Some(SceneDirtyKind::CompositeOnly);
                }
            }
            SceneDirtyKind::CompositeOnly => {
                self.stats.composite_fast_paths += 1;
                self.sync_composite_from_changes(env, changes, &mut damage);
                self.sync_reconciled_scrolls(env, &mut damage);
                if overlay_anchor_changed {
                    let _ = self.refresh_top_layer_overlays(
                        env,
                        inspector_heat.as_deref_mut(),
                        &mut damage,
                    );
                }
            }
            SceneDirtyKind::PaintOnly => {
                self.sync_paint_from_changes(
                    env,
                    changes,
                    plugin_dirty_nodes,
                    inspector_heat.as_deref_mut(),
                    &mut damage,
                );
                if self.stats.last_dirty_kind != Some(SceneDirtyKind::LayoutOrTree) {
                    self.sync_reconciled_scrolls(env, &mut damage);
                    if overlay_anchor_changed {
                        let _ = self.refresh_top_layer_overlays(
                            env,
                            inspector_heat.as_deref_mut(),
                            &mut damage,
                        );
                    }
                }
            }
            SceneDirtyKind::LayoutOrTree => {
                let can_inc = self.initialized && !vp_changed && !plugin_base_epoch_changed
                    && !changes.tokens_changed
                    && changes.created.is_empty() && changes.removed.is_empty()
                    && changes.children.is_empty() && changes.resources_defined.is_empty()
                    && changes.resources_released.is_empty() && changes.table(Overlay::slot()).is_none()
                    && changes.table(Responsive::slot()).is_none() && env.layout_scene.changed_rects().is_some();
                if !(can_inc && self.try_sync_layout_delta_commit(env, changes, plugin_dirty_nodes, inspector_heat.as_deref_mut(), &mut damage)) {
                    let resp_changed = env.layout_scene.responsive_epoch() != self.last_responsive_epoch;
                    self.stats.layout_tree_syncs += 1;
                    self.sync_full_tree(env, changes, plugin_dirty_nodes, vp_changed || plugin_base_epoch_changed || resp_changed || changes.tokens_changed, false, inspector_heat, &mut damage);
                }
            }
        }
        self.push_damage(damage);
        self.stacking_store_key = (env.store.instance_id(), env.store.commit_epoch());
        self.stats.last_dirty_kind.unwrap_or(kind)
    }

    pub(crate) fn update_scroll_inner<L: StoreLayoutEngine, H: CompositorFrameHooks, P: CompositorPlugins>(
        &mut self,
        env: &SceneSyncEnv<'_, L, H, P>,
        scroll_id: NodeId,
        clamped_x: f32,
        clamped_y: f32,
        damage: &mut DamageRegion,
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
            .layout_scene
            .compositor_scroll_shift(env.store, scroll_id);
        let (overscroll_x, overscroll_y) = env.layout_scene.scroll_overscroll(scroll_id);
        let sc = &mut self.props.scrolls[scroll_idx.index()];
        let changed = sc.scroll_raw_x.to_bits() != clamped_x.to_bits()
            || sc.scroll_raw_y.to_bits() != clamped_y.to_bits()
            || sc.scroll_shift_x.to_bits() != shift_x.to_bits()
            || sc.scroll_shift_y.to_bits() != shift_y.to_bits()
            || sc.overscroll_x.to_bits() != overscroll_x.to_bits()
            || sc.overscroll_y.to_bits() != overscroll_y.to_bits();
        sc.scroll_raw_x = clamped_x;
        sc.scroll_raw_y = clamped_y;
        sc.scroll_shift_x = shift_x;
        sc.scroll_shift_y = shift_y;
        sc.overscroll_x = overscroll_x;
        sc.overscroll_y = overscroll_y;
        if changed {
            self.record_scroll_container_damage(cidx, damage);
        }

        self.refresh_sticky_chunks(env, damage);
        let _ = self.refresh_top_layer_overlays(env, None, damage);
        self.stats.last_dirty_kind = Some(SceneDirtyKind::CompositeOnly);
        self.stats.scroll_fast_paths += 1;
        true
    }

    /// O(1) 120 Hz scroll update: mutates the scroll container's sparse scroll property node
    /// (plus any sticky nodes in O(#sticky)) with zero paint-op re-emission and zero allocations.
    pub fn update_scroll<L: StoreLayoutEngine, H: CompositorFrameHooks, P: CompositorPlugins>(
        &mut self,
        env: &SceneSyncEnv<'_, L, H, P>,
        scroll_id: NodeId,
        clamped_x: f32,
        clamped_y: f32,
    ) -> bool {
        let mut damage = DamageRegion::empty();
        let ok = self.update_scroll_inner(env, scroll_id, clamped_x, clamped_y, &mut damage);
        if ok {
            self.push_damage(damage);
        }
        ok
    }
}
