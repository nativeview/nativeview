//! Incremental dirty-only `PAINT` sync, `display: contents` inheritance resolution,
//! `display: none` transition detection, in-place plugin epoch updates, and top-layer overlay
//! refresh for [`super::CompositorScene`].

use std::collections::HashSet;

use nativeview_layout::{
    resolve_node_sc_state, InspectorHeatTracker, StackingStyleSource,
    StoreLayoutEngine,
};
use nativeview_store::{ChangeSet, NodeId, NvTable, ResourceId};
use nativeview_tables::semantics::is_subtree_closed_overlay;
use nativeview_tables::tables::{Interaction, Position, TextContent, Typography, Visual};

use super::CompositorStackingStyleSource;
use crate::chunks::{NodeChunkMeta, ResolvedChunkText};
use crate::damage::DamageRegion;
use crate::emit::{
    compute_inherit_hash, resolve_node_is_dark_color_scheme, resolve_node_is_rtl,
    resolve_top_layer_rtl_dark, SceneSyncEnv,
};
use crate::hooks::{
    is_node_display_contents_effective, is_subtree_display_none_effective, resolve_node_text_style,
    CompositorFrameHooks, CompositorPlugins,
};
use crate::paragraph_arena::lift_inline_to_paragraph;
use crate::property_tree::{outline_outset_px_of, ChunkIdx, PropertyTrees, TF_IS_STICKY};
use crate::{CompositorScene, SceneDirtyKind};
use nativeview_store::lru::FastBuildHasher;

impl CompositorScene {
    /// O(dirty) incremental paint update (focus, caret, IME, interaction hover/active, color anims).
    pub fn update_dirty_paint_nodes<
        L: StoreLayoutEngine,
        H: CompositorFrameHooks,
        P: CompositorPlugins,
    >(
        &mut self,
        env: &SceneSyncEnv<'_, L, H, P>,
        nodes: &[NodeId],
        mut inspector_heat: Option<&mut InspectorHeatTracker>,
    ) {
        if !self.initialized || nodes.is_empty() {
            return;
        }
        let mut damage = DamageRegion::empty();
        self.begin_dirty_queue();
        for &id in nodes {
            if env.store.is_connected(id)
                && let Some(target) = lift_inline_to_paragraph(env, id)
            {
                self.enqueue_dirty(target);
            }
        }
        if self.has_display_none_transition(env) {
            self.stats.last_dirty_kind = Some(SceneDirtyKind::LayoutOrTree);
            self.stats.layout_tree_syncs += 1;
            self.sync_full_tree(
                env,
                &ChangeSet::default(),
                &[],
                false,
                true,
                inspector_heat.as_deref_mut(),
                &mut damage,
            );
            self.push_damage(damage);
            return;
        }
        self.stats.last_dirty_kind = Some(SceneDirtyKind::PaintOnly);
        self.stats.paint_incremental_paths += 1;
        if self.try_update_paragraphs_in_place(env) {
            for i in 0..self.dirty_nodes_scratch.len() {
                let id = self.dirty_nodes_scratch[i];
                if let Some(cidx) = self.live_chunk_idx(id) {
                    self.record_chunk_damage(cidx, &mut damage);
                }
                if let Some(heat) = inspector_heat.as_deref_mut() {
                    heat.record_paint_reemit(id, SceneDirtyKind::PaintOnly);
                }
            }
            self.push_damage(damage);
            return;
        }
        self.reemit_dirty_nodes_with_inheritance(env, inspector_heat, &mut damage);
        self.push_damage(damage);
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

    pub(crate) fn sync_paint_from_changes<
        L: StoreLayoutEngine,
        H: CompositorFrameHooks,
        P: CompositorPlugins,
    >(
        &mut self,
        env: &SceneSyncEnv<'_, L, H, P>,
        changes: &ChangeSet,
        plugin_dirty_nodes: &[NodeId],
        mut inspector_heat: Option<&mut InspectorHeatTracker>,
        damage: &mut DamageRegion,
    ) {
        self.begin_dirty_queue();

        for id in changes
            .touched
            .iter()
            .copied()
            .chain(plugin_dirty_nodes.iter().copied())
        {
            if env.store.is_connected(id)
                && let Some(target) = lift_inline_to_paragraph(env, id)
            {
                self.enqueue_dirty(target);
            }
        }
        if let Some(paras) = env.layout_scene.paragraphs() {
            for &pid in paras.dirty_paint_paragraphs() {
                if env.store.is_connected(pid) {
                    self.enqueue_dirty(pid);
                }
            }
        }

        let total_res_changed =
            changes.resources_defined.len() + changes.resources_released.len();
        if total_res_changed > 0 {
            let res_set = (total_res_changed > 4).then(|| {
                let mut set =
                    HashSet::with_capacity_and_hasher(total_res_changed, FastBuildHasher);
                set.extend(changes.resources_defined.iter().copied());
                set.extend(changes.resources_released.iter().copied());
                set
            });
            let res_changed = |rid: ResourceId| -> bool {
                if rid.is_none() {
                    return false;
                }
                if let Some(ref set) = res_set {
                    set.contains(&rid)
                } else {
                    changes.resources_defined.contains(&rid)
                        || changes.resources_released.contains(&rid)
                }
            };

            for slot in [Visual::slot(), Interaction::slot(), Typography::slot()] {
                env.store
                    .for_each_owner_referencing_resources(slot, res_changed, |id| {
                        if env.store.is_connected(id)
                            && let Some(target) = lift_inline_to_paragraph(env, id)
                        {
                            self.enqueue_dirty(target);
                        }
                    });
            }
        }

        if self.has_display_none_transition(env) {
            self.stats.last_dirty_kind = Some(SceneDirtyKind::LayoutOrTree);
            self.stats.layout_tree_syncs += 1;
            self.sync_full_tree(
                env,
                changes,
                plugin_dirty_nodes,
                false,
                true,
                inspector_heat.as_deref_mut(),
                damage,
            );
            return;
        }

        self.stats.paint_incremental_paths += 1;
        if self.try_update_plugin_epochs_in_place(env, changes)
            || self.try_update_paragraphs_in_place(env)
        {
            for i in 0..self.dirty_nodes_scratch.len() {
                let id = self.dirty_nodes_scratch[i];
                if let Some(cidx) = self.live_chunk_idx(id) {
                    self.record_chunk_damage(cidx, damage);
                }
                if let Some(heat) = inspector_heat.as_deref_mut() {
                    heat.record_paint_reemit(id, SceneDirtyKind::PaintOnly);
                }
            }
            return;
        }
        self.reemit_dirty_nodes_with_inheritance(env, inspector_heat, damage);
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

    pub(super) fn reemit_dirty_nodes_with_inheritance<
        L: StoreLayoutEngine,
        H: CompositorFrameHooks,
        P: CompositorPlugins,
    >(
        &mut self,
        env: &SceneSyncEnv<'_, L, H, P>,
        inspector_heat: Option<&mut InspectorHeatTracker>,
        damage: &mut DamageRegion,
    ) {
        self.reemit_dirty_nodes(env, None, inspector_heat, damage);
    }

    /// Updates a chunk's transform/sticky geometry from the current layout pass and returns
    /// `(width, height, prev_size_eq)`.
    #[inline]
    pub(super) fn apply_layout_geometry<
        L: StoreLayoutEngine,
        H: CompositorFrameHooks,
        P: CompositorPlugins,
    >(
        &mut self,
        env: &SceneSyncEnv<'_, L, H, P>,
        id: NodeId,
        cidx: ChunkIdx,
    ) -> Option<(f32, f32, bool)> {
        let base_rect = env.frame_hooks.resolve_rect(id, env.layout_scene.layout_of(id))?;
        let top_layer_box = env.top_layer_box(id);
        let (w, h) = top_layer_box
            .map_or((base_rect.width, base_rect.height), |tl| (tl.width, tl.height));
        let tf = &mut self.props.transforms[cidx.index()];
        let prev_size_eq = tf.width.to_bits() == w.to_bits() && tf.height.to_bits() == h.to_bits();
        tf.base_x = base_rect.x;
        tf.base_y = base_rect.y;
        tf.width = w;
        tf.height = h;
        if let Some(tl) = top_layer_box {
            tf.sticky_x = tl.x - base_rect.x;
            tf.sticky_y = tl.y - base_rect.y;
        } else if tf.is_sticky() {
            let (sx, sy) = env.layout_scene.compute_sticky_delta(env.store, id);
            tf.sticky_x = sx;
            tf.sticky_y = sy;
        }
        Some((w, h, prev_size_eq))
    }

    #[inline]
    fn enqueue_inherited_children<
        L: StoreLayoutEngine,
        H: CompositorFrameHooks,
        P: CompositorPlugins,
    >(
        &mut self,
        env: &SceneSyncEnv<'_, L, H, P>,
        parent: NodeId,
        layout_delta: Option<(u64, usize)>,
    ) {
        for &cid in env.store.children(parent) {
            if env.layout_scene.resolved_overlay(cid).is_none() {
                if let Some((cur_touched, _)) = layout_delta {
                    let ci = cid.index();
                    if ci >= self.touched_epoch_marks.len() {
                        self.touched_epoch_marks.resize(ci + 1, 0);
                    }
                    self.touched_epoch_marks[ci] = cur_touched;
                }
                self.enqueue_dirty_child(cid);
            }
        }
    }

    pub(super) fn reemit_dirty_nodes<
        L: StoreLayoutEngine,
        H: CompositorFrameHooks,
        P: CompositorPlugins,
    >(
        &mut self,
        env: &SceneSyncEnv<'_, L, H, P>,
        layout_delta: Option<(u64, usize)>,
        mut inspector_heat: Option<&mut InspectorHeatTracker>,
        damage: &mut DamageRegion,
    ) {
        let is_layout = layout_delta.is_some();
        if !is_layout {
            self.begin_resort_scopes();
        }
        let style_src = CompositorStackingStyleSource::new(env.layout_scene, env.frame_hooks);
        let mut needs_stacking_rebuild = false;
        let mut cursor = 0usize;
        while cursor < self.dirty_nodes_scratch.len() {
            let id = self.dirty_nodes_scratch[cursor];
            let propagated = layout_delta.is_some_and(|(_, initial_len)| cursor >= initial_len);
            cursor += 1;

            let Some(cidx) = self.live_chunk_idx(id) else {
                if (!is_layout || propagated)
                    && env.store.is_connected(id)
                    && is_node_display_contents_effective(env.store, env.layout_scene, id)
                {
                    self.enqueue_inherited_children(env, id, layout_delta);
                    if !is_layout {
                        needs_stacking_rebuild = true;
                    }
                }
                continue;
            };
            let was_touched = layout_delta.is_none_or(|(cur_touched, _)| {
                self.touched_epoch_marks
                    .get(id.index())
                    .copied()
                    .unwrap_or(0)
                    == cur_touched
            });
            if is_layout && !was_touched && !propagated {
                self.record_chunk_damage(cidx, damage);
                let Some((w, h, prev_size_eq)) = self.apply_layout_geometry(env, id, cidx) else {
                    continue;
                };
                if !prev_size_eq && env.frame_hooks.resolve_clip_rect(id).is_some() {
                    let is_contents = style_src.is_display_contents(env.store, id);
                    let shape = env.resolve_clip_shape(id, is_contents, w, h);
                    PropertyTrees::update_clip_path(
                        &mut self.props.clip_slots,
                        &mut self.props.free_clip_slots,
                        &mut self.props.clips[cidx.index()],
                        shape,
                    );
                }
                let mut meta = self.chunks[cidx.index()];
                if !prev_size_eq || meta.plugin_epoch != env.plugin_epoch_of(id) {
                    let mut style = env.layout_scene.effective_visual(env.store, id);
                    env.frame_hooks.apply_visual(id, &mut style);
                    let eff_hidden = self.props.effects[cidx.index()].effective_hidden;
                    env.emit_chunk_local_ops(
                        id,
                        w,
                        h,
                        &style,
                        meta.resolved_text,
                        eff_hidden,
                        &mut self.arenas,
                        &mut meta,
                    );
                    self.chunks[cidx.index()] = meta;
                    self.stats.chunks_emitted += 1;
                    if let Some(heat) = inspector_heat.as_deref_mut() {
                        heat.record_paint_reemit(id, SceneDirtyKind::LayoutOrTree);
                    }
                }
                self.record_chunk_damage(cidx, damage);
                self.mark_dirty_done(id);
                continue;
            }
            self.record_chunk_damage(cidx, damage);
            let prev_opacity = self.props.effects[cidx.index()].opacity;
            let prev_local_tf = self.props.transforms[cidx.index()].local_transform;
            let mut meta = self.chunks[cidx.index()];
            let (parent_hidden, parent_rtl, parent_dark, parent_text) =
                self.resolve_parent_inheritance(env, id, meta.parent_chunk);

            let mut style = env.layout_scene.effective_visual(env.store, id);
            env.frame_hooks.apply_visual(id, &mut style);

            let (width, height, prev_size_eq) = if is_layout {
                let Some(geom) = self.apply_layout_geometry(env, id, cidx) else {
                    continue;
                };
                geom
            } else {
                let tf = &self.props.transforms[cidx.index()];
                (tf.width, tf.height, true)
            };
            let tf = &mut self.props.transforms[cidx.index()];
            let was_has_tf = tf.has_transform();
            let is_top_layer = tf.is_top_layer();
            let eff_tf = env.frame_hooks.resolve_transform(
                id,
                env.layout_scene.effective_transform(env.store, id),
            );
            tf.set_transform(eff_tf);

            let clip = &mut self.props.clips[cidx.index()];
            let prev_clips = clip.clips_children;
            let (prev_has_clip_path, prev_has_border_shape) =
                PropertyTrees::slot_flags(&self.props.clip_slots, clip.clip_path_idx);
            clip.radius = style.border_radius.max(0.0);
            clip.corner_curve = style.corner_curve;
            let is_contents = style_src.is_display_contents(env.store, id);
            if !is_layout {
                clip.clips_children = !is_contents && style_src.clips_overflow(env.store, id);
            }
            // A clip override is a rect in the border box: a resize re-derives its insets.
            if !is_layout
                || was_touched
                || (!prev_size_eq && env.frame_hooks.resolve_clip_rect(id).is_some())
            {
                let clip_shape = env.resolve_clip_shape(id, is_contents, width, height);
                let border_shape = env.resolve_border_shape(id, is_contents);
                PropertyTrees::set_clip_slot(
                    &mut self.props.clip_slots,
                    &mut self.props.free_clip_slots,
                    clip,
                    clip_shape,
                    border_shape,
                    style.border_width.max(0.0),
                );
            }
            let now_clips = clip.clips_children;
            let now_clip_idx = clip.clip_path_idx;
            if tf.scroll_idx.is_some()
                && let Some(sc) = self.props.scrolls.get_mut(tf.scroll_idx.index())
            {
                sc.fading_edge_length = env.layout_scene.effective_fading_edge_length(env.store, id);
            }
            let (now_has_clip_path, now_has_border_shape) =
                PropertyTrees::slot_flags(&self.props.clip_slots, now_clip_idx);
            let clip_path_toggled = prev_has_clip_path != now_has_clip_path
                || (now_clips && prev_has_border_shape != now_has_border_shape);

            let effective_hidden = style_src.visibility_hidden(env.store, id, parent_hidden);
            let eff = &mut self.props.effects[cidx.index()];
            let prev_hidden = eff.effective_hidden;
            eff.opacity = style.opacity;
            eff.outline_outset_px = outline_outset_px_of(&style);
            eff.effective_hidden = effective_hidden;

            if !is_layout {
                let cur_pos = style_src.position_of(env.store, id);
                let cur_disp = style_src.display_of(env.store, id);
                let pos_disp_changed =
                    meta.pos_display_bits() != NodeChunkMeta::encode_pos_display(cur_pos, cur_disp);
                if pos_disp_changed {
                    meta.set_pos_display(cur_pos, cur_disp);
                    if !is_top_layer {
                        if cur_pos == Position::Sticky {
                            tf.flags |= TF_IS_STICKY;
                            let (sx, sy) = env.layout_scene.compute_sticky_delta(env.store, id);
                            tf.sticky_x = sx;
                            tf.sticky_y = sy;
                        } else {
                            tf.flags &= !TF_IS_STICKY;
                            tf.sticky_x = 0.0;
                            tf.sticky_y = 0.0;
                        }
                    }
                }
                let now_text_split = env.store.has::<TextContent>(id)
                    || env.plugins.has_foreground_on(env.store, id);
                let text_split_changed = meta.has_text_split() != now_text_split;
                if text_split_changed {
                    meta.set_has_text_split(now_text_split);
                }
                let was_real_sc = meta.is_real_sc();
                let (is_real_sc, sc_z, has_tf) =
                    resolve_node_sc_state(env.store, &style_src, id, is_top_layer);
                if was_real_sc != is_real_sc
                    || was_has_tf != has_tf
                    || prev_clips != now_clips
                    || clip_path_toggled
                    || prev_hidden != effective_hidden
                    || pos_disp_changed
                    || text_split_changed
                {
                    needs_stacking_rebuild = true;
                } else if is_real_sc
                    && let Some(owner_scope) = self.stacking.update_sc_item_z(id, sc_z)
                {
                    self.enqueue_resort_scope(owner_scope);
                }
            }

            let resolved_text = resolve_node_text_style(
                env.store,
                env.layout_scene,
                env.frame_hooks,
                id,
                &style,
                parent_text,
            );
            let is_rtl = resolve_node_is_rtl(env.store, env.layout_scene, id, parent_rtl);
            let is_dark = resolve_node_is_dark_color_scheme(&style, parent_dark);
            let new_inherit_hash =
                compute_inherit_hash(resolved_text, effective_hidden, is_rtl, is_dark);
            let inherit_changed = new_inherit_hash != meta.child_inherit_hash;
            let node_needs_emit = !is_layout
                || !prev_size_eq
                || inherit_changed
                || meta.plugin_epoch != env.plugin_epoch_of(id)
                || was_touched
                || propagated;
            meta.set_is_rtl(is_rtl);
            meta.set_is_dark_color_scheme(is_dark);
            meta.resolved_text = resolved_text;
            meta.child_inherit_hash = new_inherit_hash;

            if node_needs_emit {
                env.emit_chunk_local_ops(
                    id,
                    width,
                    height,
                    &style,
                    resolved_text,
                    effective_hidden,
                    &mut self.arenas,
                    &mut meta,
                );
                self.stats.chunks_emitted += 1;
                if let Some(heat) = inspector_heat.as_deref_mut() {
                    heat.record_paint_reemit(
                        id,
                        if is_layout {
                            SceneDirtyKind::LayoutOrTree
                        } else {
                            SceneDirtyKind::PaintOnly
                        },
                    );
                }
            }
            self.chunks[cidx.index()] = meta;
            if prev_clips != now_clips
                || clip_path_toggled
                || prev_hidden != effective_hidden
                || prev_opacity.to_bits() != style.opacity.to_bits()
                || prev_local_tf != self.props.transforms[cidx.index()].local_transform
            {
                self.record_subtree_damage(env.store, id, damage);
            } else {
                self.record_chunk_damage(cidx, damage);
            }
            if !is_layout && node_needs_emit {
                self.expand_enclosing_bands_for_paint(id);
            }
            self.mark_dirty_done(id);

            if inherit_changed && !env.store.is_inline_context_root(id) {
                self.enqueue_inherited_children(env, id, layout_delta);
            }
        }

        if !is_layout {
            if needs_stacking_rebuild {
                self.rebuild_stacking_plan(env);
            } else {
                self.flush_resort_scopes();
            }
        }
        self.arenas.maybe_compact(&mut self.chunks);
    }
}
