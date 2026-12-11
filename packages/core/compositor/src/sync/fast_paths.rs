//! O(dirty) fast paths for [`crate::CompositorScene`]: top-layer overlay anchor/resize refresh
//! and zero-allocation in-place plugin epoch patching.

use nativeview_abi::NodeId;
use nativeview_layout::{InspectorHeatTracker, StoreLayoutEngine};
use nativeview_store::ChangeSet;

use crate::chunks::LocalPaintOp;
use crate::damage::DamageRegion;
use crate::emit::SceneSyncEnv;
use crate::hooks::{CompositorFrameHooks, CompositorPlugins, PluginPaintPhase};
use crate::{CompositorScene, SceneDirtyKind};

impl CompositorScene {
    /// Updates top-layer overlay positions after scroll, `DebugId`, or `Transform` changes, and
    /// re-emits any overlay chunk whose `AUTO_SIZE` bounds (`width`/`height`) changed. Returns
    /// `true` when any overlay moved or resized.
    pub(crate) fn refresh_top_layer_overlays<
        L: StoreLayoutEngine,
        H: CompositorFrameHooks,
        P: CompositorPlugins,
    >(
        &mut self,
        env: &SceneSyncEnv<'_, L, H, P>,
        inspector_heat: Option<&mut InspectorHeatTracker>,
        damage: &mut DamageRegion,
    ) -> bool {
        if self.props.top_layer_chunks.is_empty() {
            return false;
        }
        let mut moved = false;
        let mut resized = false;
        for i in 0..self.props.top_layer_chunks.len() {
            let tcidx = self.props.top_layer_chunks[i];
            let Some(node_id) = self
                .chunks
                .get(tcidx.index())
                .filter(|m| m.is_live())
                .map(|m| m.node_id)
            else {
                continue;
            };
            if let Some(base) =
                env.frame_hooks.resolve_rect(node_id, env.layout_scene.layout_of(node_id))
                && let Some(ro) = env.top_layer_box(node_id)
            {
                let nx = ro.x - base.x;
                let ny = ro.y - base.y;
                let prev_tf = self.props.transforms[tcidx.index()];
                let pos_changed = prev_tf.sticky_x.to_bits() != nx.to_bits()
                    || prev_tf.sticky_y.to_bits() != ny.to_bits();
                let size_changed = prev_tf.width.to_bits() != ro.width.to_bits()
                    || prev_tf.height.to_bits() != ro.height.to_bits();
                if pos_changed || size_changed {
                    self.record_subtree_damage(env.store, node_id, damage);
                }
                if pos_changed {
                    let tf = &mut self.props.transforms[tcidx.index()];
                    tf.sticky_x = nx;
                    tf.sticky_y = ny;
                    moved = true;
                }
                if size_changed {
                    let tf = &mut self.props.transforms[tcidx.index()];
                    tf.width = ro.width;
                    tf.height = ro.height;
                    let scroll_idx = tf.scroll_idx;
                    if scroll_idx.is_some()
                        && let Some(sc) = self.props.scrolls.get_mut(scroll_idx.index())
                    {
                        *sc = env.build_scroll_property_node(node_id, ro.width, ro.height);
                    }
                    moved = true;
                    if !resized {
                        self.begin_dirty_queue();
                        resized = true;
                    }
                    self.enqueue_dirty(node_id);
                }
                if pos_changed || size_changed {
                    self.record_subtree_damage(env.store, node_id, damage);
                }
            }
        }
        if resized {
            self.reemit_dirty_nodes_with_inheritance(env, inspector_heat, damage);
        }
        moved
    }

    /// O(dirty) in-place geometry patch for live rect overrides (e.g. 120 Hz `anchor-fill` glide).
    /// Updates `TransformNode` bounds directly with zero relayout, re-emitting local paint ops
    /// only when a node's width or height changed, and refreshes affected scroll scope bands.
    pub fn update_rect_override_nodes<
        L: StoreLayoutEngine,
        H: CompositorFrameHooks,
        P: CompositorPlugins,
    >(
        &mut self,
        env: &SceneSyncEnv<'_, L, H, P>,
        nodes: &[NodeId],
    ) {
        if !self.initialized || nodes.is_empty() {
            return;
        }
        let mut damage = DamageRegion::empty();
        self.begin_dirty_queue();
        let mut any_resized = false;
        for &id in nodes {
            let Some(cidx) = self.live_chunk_idx(id) else {
                continue;
            };
            self.record_chunk_damage(cidx, &mut damage);
            let Some((w, h, prev_size_eq)) = self.apply_layout_geometry(env, id, cidx) else {
                continue;
            };
            if !prev_size_eq {
                let scroll_idx = self.props.transforms[cidx.index()].scroll_idx;
                if scroll_idx.is_some()
                    && let Some(sc) = self.props.scrolls.get_mut(scroll_idx.index())
                {
                    *sc = env.build_scroll_property_node(id, w, h);
                }
                self.enqueue_dirty(id);
                any_resized = true;
            }
            self.record_chunk_damage(cidx, &mut damage);
        }
        if any_resized {
            self.reemit_dirty_nodes_with_inheritance(env, None, &mut damage);
        }
        self.begin_dirty_queue();
        for &id in nodes {
            self.enqueue_dirty(id);
        }
        let len = self.dirty_nodes_scratch.len();
        self.refresh_scope_bands_for_dirty(env.store, len);
        if !self.props.top_layer_chunks.is_empty() {
            let _ = self.refresh_top_layer_overlays(env, None, &mut damage);
        }
        self.push_damage(damage);
        self.stacking_store_key = (env.store.instance_id(), env.store.commit_epoch());
        self.stats.last_dirty_kind = Some(SceneDirtyKind::CompositeOnly);
        self.stats.composite_fast_paths += 1;
    }

    /// Zero-allocation fast path for plugin-only repaints (e.g. 120 Hz direct `Canvas::generation`
    /// invalidations): patches `NodeChunkMeta::plugin_epoch` and its trailing `LocalPaintOp::Plugin`
    /// in-place instead of retiring and re-appending arena ops every frame.
    pub(super) fn try_update_plugin_epochs_in_place<
        L: StoreLayoutEngine,
        H: CompositorFrameHooks,
        P: CompositorPlugins,
    >(
        &mut self,
        env: &SceneSyncEnv<'_, L, H, P>,
        changes: &ChangeSet,
    ) -> bool {
        if !changes.resources_defined.is_empty()
            || !changes.resources_released.is_empty()
            || env.frame_hooks.watches_changes(changes)
            || !changes
                .tables()
                .iter()
                .all(|tc| tc.detached.is_empty() && env.plugins.has_slot(tc.slot))
        {
            return false;
        }
        let has_pre_fg = (env.plugins.before_background_mask() | env.plugins.before_borders_mask()) != 0;
        for &id in &self.dirty_nodes_scratch {
            let Some(cidx) = self.live_chunk_idx(id) else { return false };
            let meta = self.chunks[cidx.index()];
            let found = if !has_pre_fg {
                meta.op_len
                    .get()
                    .checked_sub(1)
                    .and_then(|d| self.arenas.ops.get(meta.op_start as usize + d as usize))
                    .is_some_and(|op| matches!(*op, LocalPaintOp::Plugin { node_id, .. } if node_id == id))
            } else {
                let want_bg = env.plugins.has_before_background_on(env.store, id);
                let want_bb = env.plugins.has_before_borders_on(env.store, id);
                let want_fg = env.plugins.has_foreground_on(env.store, id);
                let (s, e) = (
                    meta.op_start as usize,
                    (meta.op_start as usize).saturating_add(meta.op_len.as_usize()),
                );
                self.arenas.ops.get(s..e).is_some_and(|ops| {
                    let (mut have_bg, mut have_bb, mut have_fg) = (false, false, false);
                    for op in ops {
                        if let LocalPaintOp::Plugin { node_id, phase, .. } = *op
                            && node_id == id
                        {
                            match phase {
                                PluginPaintPhase::BeforeBackground => have_bg = true,
                                PluginPaintPhase::BeforeBorders => have_bb = true,
                                PluginPaintPhase::Foreground => have_fg = true,
                            }
                        }
                    }
                    have_bg == want_bg
                        && have_bb == want_bb
                        && have_fg == want_fg
                        && (have_bg || have_bb || have_fg)
                })
            };
            if !found { return false; }
        }
        for i in 0..self.dirty_nodes_scratch.len() {
            let id = self.dirty_nodes_scratch[i];
            let Some(cidx) = self.live_chunk_idx(id) else { continue };
            let epoch = env.plugin_epoch_of(id);
            let meta = &mut self.chunks[cidx.index()];
            meta.plugin_epoch = epoch;
            if !has_pre_fg {
                if let LocalPaintOp::Plugin { plugin_epoch, .. } = &mut self.arenas.ops[meta.op_start as usize + meta.op_len.as_usize() - 1] {
                    *plugin_epoch = epoch;
                }
            } else if let Some(ops) = self.arenas.ops.get_mut(meta.op_start as usize..(meta.op_start as usize).saturating_add(meta.op_len.as_usize())) {
                for op in ops {
                    if let LocalPaintOp::Plugin { node_id, plugin_epoch, .. } = op && *node_id == id { *plugin_epoch = epoch; }
                }
            }
            self.stats.chunks_emitted += 1;
        }
        true
    }
}
