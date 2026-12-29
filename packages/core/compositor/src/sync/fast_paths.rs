//! O(dirty) fast paths for [`crate::CompositorScene`]: top-layer overlay anchor/resize refresh
//! and zero-allocation in-place plugin epoch patching.

use nativeview_abi::NodeId;
use nativeview_layout::{InspectorHeatTracker, ScopeIdx, StackingStyleSource, StoreLayoutEngine};
use nativeview_store::ChangeSet;
use nativeview_engine::semantics::is_subtree_closed_overlay;

use super::CompositorStackingStyleSource;
use crate::chunks::{LocalPaintOp, ResolvedChunkText};
use crate::damage::DamageRegion;
use crate::emit::{
    resolve_node_is_dark_color_scheme, resolve_node_is_rtl, resolve_top_layer_rtl_dark,
    SceneSyncEnv,
};
use crate::hooks::{
    is_node_display_contents_effective, is_subtree_display_none_effective, resolve_node_text_style,
    CompositorFrameHooks, CompositorPlugins, PluginPaintPhase,
};
use crate::property_tree::ChunkIdx;
use crate::{CompositorScene, SceneDirtyKind};

impl CompositorScene {
    #[inline]
    pub(super) fn begin_dirty_queue(&mut self) {
        self.dirty_nodes_scratch.clear();
        self.dirty_epoch = self.dirty_epoch.wrapping_add(1).max(1);
    }

    #[inline]
    pub(super) fn enqueue_dirty(&mut self, id: NodeId) {
        let idx = id.index();
        if idx >= self.dirty_queued_marks.len() {
            self.dirty_queued_marks.resize(idx + 1, 0);
        }
        if self.dirty_queued_marks[idx] != self.dirty_epoch {
            self.dirty_queued_marks[idx] = self.dirty_epoch;
            self.dirty_nodes_scratch.push(id);
        }
    }

    #[inline]
    pub(super) fn mark_dirty_done(&mut self, id: NodeId) {
        let idx = id.index();
        if idx >= self.dirty_done_marks.len() {
            self.dirty_done_marks.resize(idx + 1, 0);
        }
        self.dirty_done_marks[idx] = self.dirty_epoch;
    }

    #[inline]
    pub(super) fn enqueue_dirty_child(&mut self, child_id: NodeId) {
        let idx = child_id.index();
        if idx >= self.dirty_queued_marks.len() {
            self.dirty_queued_marks.resize(idx + 1, 0);
        }
        let queued = self.dirty_queued_marks[idx] == self.dirty_epoch;
        let done = self.dirty_done_marks.get(idx).copied().unwrap_or(0) == self.dirty_epoch;
        if !queued || done {
            self.dirty_queued_marks[idx] = self.dirty_epoch;
            if idx < self.dirty_done_marks.len() {
                self.dirty_done_marks[idx] = 0;
            }
            self.dirty_nodes_scratch.push(child_id);
        }
    }

    #[inline]
    pub(super) fn begin_resort_scopes(&mut self) {
        self.resort_scopes_scratch.clear();
        self.resort_scope_epoch = self.resort_scope_epoch.wrapping_add(1).max(1);
    }

    #[inline]
    pub(super) fn enqueue_resort_scope(&mut self, scope: ScopeIdx) {
        let idx = scope.index();
        if idx >= self.resort_scope_marks.len() {
            self.resort_scope_marks.resize(idx + 1, 0);
        }
        if self.resort_scope_marks[idx] != self.resort_scope_epoch {
            self.resort_scope_marks[idx] = self.resort_scope_epoch;
            self.resort_scopes_scratch.push(scope);
        }
    }

    #[inline]
    pub(super) fn flush_resort_scopes(&mut self, opacity_changed: bool) {
        for i in 0..self.resort_scopes_scratch.len() {
            let scope = self.resort_scopes_scratch[i];
            self.stacking.resort_scope_in_place(scope);
        }
        if opacity_changed || !self.resort_scopes_scratch.is_empty() {
            self.order_scrollbars();
        }
    }

    /// Resolves inherited `(effective_hidden, is_rtl, is_dark_color_scheme, parent_text)` for `id`,
    /// folding through any intermediate `display: contents` ancestors back to `meta.parent_chunk`.
    pub(super) fn resolve_parent_inheritance<
        L: StoreLayoutEngine,
        H: CompositorFrameHooks,
        P: CompositorPlugins,
    >(
        &self,
        env: &SceneSyncEnv<'_, L, H, P>,
        id: NodeId,
        parent_chunk: ChunkIdx,
    ) -> (bool, bool, bool, Option<ResolvedChunkText>) {
        if parent_chunk.is_none() {
            let (parent_rtl, parent_dark) =
                resolve_top_layer_rtl_dark(env.store, env.layout_scene, env.frame_hooks, id);
            return (false, parent_rtl, parent_dark, None);
        }
        let pmeta = self.chunks[parent_chunk.index()];
        let peff = self.props.effects[parent_chunk.index()];
        let mut hidden = peff.effective_hidden;
        let mut is_rtl = pmeta.is_rtl();
        let mut is_dark = pmeta.is_dark_color_scheme();
        let mut text = Some(pmeta.resolved_text);

        let Some(direct_parent) = env.store.parent(id) else {
            return (hidden, is_rtl, is_dark, text);
        };
        if direct_parent == pmeta.node_id {
            return (hidden, is_rtl, is_dark, text);
        }

        let mut chain = [NodeId::NULL; 32];
        let mut len = 0usize;
        let mut cur = Some(direct_parent);
        while let Some(anc) = cur {
            if anc == pmeta.node_id || len >= chain.len() {
                break;
            }
            chain[len] = anc;
            len += 1;
            cur = env.store.parent(anc).filter(|&p| p != anc);
        }
        let style_src = CompositorStackingStyleSource::new(env.layout_scene, env.frame_hooks);
        for &anc in chain[..len].iter().rev() {
            let mut style = env.layout_scene.effective_visual(env.store, anc);
            env.frame_hooks.apply_visual(anc, &mut style);
            hidden = style_src.visibility_hidden(env.store, anc, hidden);
            is_rtl = resolve_node_is_rtl(env.store, env.layout_scene, anc, is_rtl);
            is_dark = resolve_node_is_dark_color_scheme(&style, is_dark);
            text = Some(resolve_node_text_style(
                env.store,
                env.layout_scene,
                env.frame_hooks,
                anc,
                &style,
                text,
            ));
        }
        (hidden, is_rtl, is_dark, text)
    }
    /// Returns `true` if any queued dirty node changed its box inclusion state (`display: none`,
    /// `display: contents`, closed overlay, or missing layout rect) relative to whether it holds
    /// a live retained chunk.
    pub(super) fn has_display_none_transition<
        L: StoreLayoutEngine,
        H: CompositorFrameHooks,
        P: CompositorPlugins,
    >(
        &self,
        env: &SceneSyncEnv<'_, L, H, P>,
    ) -> bool {
        let style_src = CompositorStackingStyleSource::new(env.layout_scene, env.frame_hooks);
        for &id in &self.dirty_nodes_scratch {
            let is_top_layer = env.layout_scene.resolved_overlay(id).is_some();
            let now_absent = is_subtree_display_none_effective(env.store, env.layout_scene, id)
                || is_subtree_closed_overlay(env.store, id)
                || (!is_top_layer
                    && is_node_display_contents_effective(env.store, env.layout_scene, id))
                || env.layout_scene.layout_of(id).is_none();
            let live = self.live_chunk_idx(id);
            let prev_absent = live.is_none();
            if now_absent != prev_absent {
                return true;
            }
            if let Some(cidx) = live {
                let now_scrollable = style_src.is_scrollable(env.store, id);
                let prev_scrollable = self.props.transforms[cidx.index()].scroll_idx.is_some();
                if now_scrollable != prev_scrollable {
                    return true;
                }
            }
        }
        false
    }

    pub(crate) fn refresh_sticky_chunks<
        L: StoreLayoutEngine,
        H: CompositorFrameHooks,
        P: CompositorPlugins,
    >(
        &mut self,
        env: &SceneSyncEnv<'_, L, H, P>,
        damage: &mut DamageRegion,
    ) {
        for i in 0..self.props.sticky_chunks.len() {
            let (sid, scidx) = self.props.sticky_chunks[i];
            if scidx.is_some()
                && let Some(meta) = self.chunks.get(scidx.index())
                && meta.is_live()
                && meta.node_id == sid
            {
                let (stx, sty) = env.layout_scene.compute_sticky_delta(env.store, sid);
                let prev = self.props.transforms[scidx.index()];
                if prev.sticky_x.to_bits() != stx.to_bits()
                    || prev.sticky_y.to_bits() != sty.to_bits()
                {
                    self.record_subtree_damage(env.store, sid, damage);
                    let stf = &mut self.props.transforms[scidx.index()];
                    stf.sticky_x = stx;
                    stf.sticky_y = sty;
                    self.record_subtree_damage(env.store, sid, damage);
                }
            }
        }
    }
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
            self.record_subtree_damage(env.store, id, &mut damage);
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
            self.record_subtree_damage(env.store, id, &mut damage);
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

    /// Zero-allocation O(dirty) fast path for per-node parameter override updates: patches
    /// `NodeChunkMeta::plugin_epoch` and every matching `LocalPaintOp::Plugin { plugin_epoch, .. }`
    /// in-place and records chunk damage without retiring arena ops or allocating. Falls back to
    /// incremental dirty paint re-emission only for nodes that lack an existing
    /// `LocalPaintOp::Plugin` op.
    pub fn update_plugin_epoch_nodes<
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
        let mut any_patched = false;
        for &id in nodes {
            let Some(cidx) = self.live_chunk_idx(id) else {
                if env.store.is_connected(id) {
                    self.enqueue_dirty(id);
                }
                continue;
            };
            let meta = self.chunks[cidx.index()];
            let start = meta.op_start as usize;
            let end = start.saturating_add(meta.op_len.as_usize());
            let epoch = env.plugin_epoch_of(id);
            let mut patched_node = false;
            if let Some(ops) = self.arenas.ops.get_mut(start..end) {
                for op in ops {
                    if let LocalPaintOp::Plugin { node_id, plugin_epoch, .. } = op
                        && *node_id == id
                    {
                        *plugin_epoch = epoch;
                        patched_node = true;
                    }
                }
            }
            if patched_node {
                self.chunks[cidx.index()].plugin_epoch = epoch;
                self.record_chunk_damage(cidx, &mut damage);
                self.stats.chunks_emitted += 1;
                any_patched = true;
            } else if env.store.is_connected(id) {
                self.enqueue_dirty(id);
            }
        }
        if any_patched {
            self.push_damage(damage);
            self.stats.last_dirty_kind = Some(SceneDirtyKind::PaintOnly);
            self.stats.paint_incremental_paths += 1;
        }
        if !self.dirty_nodes_scratch.is_empty() {
            let mut fb_damage = DamageRegion::empty();
            if self.has_display_none_transition(env) {
                self.stats.last_dirty_kind = Some(SceneDirtyKind::LayoutOrTree);
                self.stats.layout_tree_syncs += 1;
                self.sync_full_tree(env, &ChangeSet::default(), &[], false, true, None, &mut fb_damage);
            } else {
                self.stats.last_dirty_kind = Some(SceneDirtyKind::PaintOnly);
                self.stats.paint_incremental_paths += 1;
                self.reemit_dirty_nodes_with_inheritance(env, None, &mut fb_damage);
            }
            self.push_damage(fb_damage);
        }
    }
}
