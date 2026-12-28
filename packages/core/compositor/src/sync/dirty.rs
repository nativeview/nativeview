//! Incremental dirty-only `PAINT` sync, `display: contents` inheritance resolution,
//! `display: none` transition detection, in-place plugin epoch updates, and top-layer overlay
//! refresh for [`super::CompositorScene`].

use std::collections::HashSet;

use nativeview_layout::{
    resolve_node_sc_state, InspectorHeatTracker, StackingStyleSource,
    StoreLayoutEngine,
};
use nativeview_store::{ChangeSet, NodeId, NvTable, ResourceId};
use nativeview_tables::tables::{Interaction, Position, Responsive, TextContent, Typography, Visual};

use super::CompositorStackingStyleSource;
use crate::chunks::NodeChunkMeta;
use crate::damage::DamageRegion;
use crate::emit::{
    compute_inherit_hash, resolve_node_is_dark_color_scheme, resolve_node_is_rtl, SceneSyncEnv,
};
use crate::hooks::{
    is_node_display_contents_effective, resolve_node_text_style, CompositorFrameHooks,
    CompositorPlugins,
};
use crate::paragraph_arena::lift_inline_to_paragraph;
use crate::property_tree::{
    outline_outset_px_of, ring_outset_px_of, ChunkIdx, PropertyTrees, TF_IS_STICKY,
};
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
        if !self.initialized || (nodes.is_empty() && env.layout_scene.changed_concentric().is_empty()) {
            return;
        }
        let mut damage = DamageRegion::empty();
        self.begin_dirty_queue();
        for &id in nodes {
            if env.store.is_connected(id)
                && let Some(target) = lift_inline_to_paragraph(env, id)
            {
                self.enqueue_dirty_with_divide_children(env.store, target);
            }
        }
        for &id in env.layout_scene.changed_concentric() {
            if env.store.is_connected(id) { self.enqueue_dirty(id); }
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
            .chain(env.layout_scene.changed_concentric().iter().copied())
        {
            if env.store.is_connected(id)
                && let Some(target) = lift_inline_to_paragraph(env, id)
            {
                self.enqueue_dirty_with_divide_children(env.store, target);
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

            for slot in [Visual::slot(), Interaction::slot(), Responsive::slot(), Typography::slot()] {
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
                let prev_tf = self.props.transforms[cidx.index()];
                let subtree_affected = prev_tf.is_sticky()
                    || prev_tf.is_top_layer()
                    || prev_tf.has_transform()
                    || self.props.clips[cidx.index()].clips_children
                    || env.frame_hooks.resolve_clip_rect(id).is_some();
                if subtree_affected {
                    self.record_subtree_damage(env.store, id, damage);
                } else {
                    self.record_chunk_damage(cidx, damage);
                }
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
                if subtree_affected {
                    self.record_subtree_damage(env.store, id, damage);
                } else {
                    self.record_chunk_damage(cidx, damage);
                }
                self.mark_dirty_done(id);
                continue;
            }
            let ci = cidx.index();
            let prev_tf = self.props.transforms[ci];
            let prev_clip = self.props.clips[ci];
            let prev_eff = self.props.effects[ci];
            let mut meta = self.chunks[ci];
            let (parent_hidden, parent_rtl, parent_dark, parent_text) =
                self.resolve_parent_inheritance(env, id, meta.parent_chunk);

            let mut style = env.layout_scene.effective_visual(env.store, id);
            env.frame_hooks.apply_visual(id, &mut style);

            let mut new_tf = prev_tf;
            let (width, height, prev_size_eq) = if is_layout {
                let Some(base_rect) =
                    env.frame_hooks.resolve_rect(id, env.layout_scene.layout_of(id))
                else {
                    continue;
                };
                let top_layer_box = env.top_layer_box(id);
                let (w, h) = top_layer_box
                    .map_or((base_rect.width, base_rect.height), |tl| (tl.width, tl.height));
                let eq = prev_tf.width.to_bits() == w.to_bits()
                    && prev_tf.height.to_bits() == h.to_bits();
                new_tf.base_x = base_rect.x;
                new_tf.base_y = base_rect.y;
                new_tf.width = w;
                new_tf.height = h;
                if let Some(tl) = top_layer_box {
                    new_tf.sticky_x = tl.x - base_rect.x;
                    new_tf.sticky_y = tl.y - base_rect.y;
                } else if new_tf.is_sticky() {
                    let (sx, sy) = env.layout_scene.compute_sticky_delta(env.store, id);
                    new_tf.sticky_x = sx;
                    new_tf.sticky_y = sy;
                }
                (w, h, eq)
            } else {
                (prev_tf.width, prev_tf.height, true)
            };
            let was_has_tf = prev_tf.has_transform();
            let prev_local_tf = self.props.local_transform(&prev_tf);
            let is_top_layer = prev_tf.is_top_layer();
            let eff_tf = env
                .frame_hooks
                .resolve_transform(id, env.layout_scene.effective_transform(env.store, id))
                .filter(|t| !t.is_identity());
            if eff_tf.is_some() {
                new_tf.flags |= crate::property_tree::TF_HAS_TRANSFORM;
            } else {
                new_tf.flags &= !crate::property_tree::TF_HAS_TRANSFORM;
            }

            let is_contents = style_src.is_display_contents(env.store, id);
            let now_clips = if !is_layout {
                !is_contents && style_src.clips_overflow(env.store, id)
            } else {
                prev_clip.clips_children
            };
            let new_radius = style.border_radius.max(0.0);
            let new_curve = style.corner_curve;
            let update_clip_slot = !is_layout
                || was_touched
                || (!prev_size_eq && env.frame_hooks.resolve_clip_rect(id).is_some());
            let (prev_has_clip_path, prev_has_border_shape) =
                PropertyTrees::slot_flags(&self.props.clip_slots, prev_clip.clip_path_idx);
            let next_clip_shapes = update_clip_slot.then(|| {
                (
                    env.resolve_clip_shape(id, is_contents, width, height),
                    env.resolve_border_shape(id, is_contents),
                    style.border_width.max(0.0),
                )
            });
            let (now_has_clip_path, now_has_border_shape, clip_slot_changed) =
                if let Some((ref cs, ref bs, bw)) = next_clip_shapes {
                    let changed = if prev_clip.has_clip_slot() {
                        let old = &self.props.clip_slots[prev_clip.clip_path_idx as usize];
                        cs.as_ref().map_or(!old.clip_path.is_none(), |s| old.clip_path != *s)
                            || bs.as_ref().map_or(!old.border_shape.is_none(), |s| old.border_shape != *s)
                            || old.border_width.to_bits() != bw.to_bits()
                    } else {
                        cs.is_some() || bs.is_some()
                    };
                    (cs.is_some(), bs.is_some(), changed)
                } else {
                    (prev_has_clip_path, prev_has_border_shape, false)
                };
            let clip_path_toggled = prev_has_clip_path != now_has_clip_path
                || (now_clips && prev_has_border_shape != now_has_border_shape);

            let effective_hidden = style_src.visibility_hidden(env.store, id, parent_hidden);
            let (mut pos_disp_changed, mut z_reordered, mut sc_role_changed) = (false, false, false);
            let mut sc_z_update = None;
            if !is_layout {
                let cur_pos = style_src.position_of(env.store, id);
                let cur_disp = style_src.display_of(env.store, id);
                pos_disp_changed =
                    meta.pos_display_bits() != NodeChunkMeta::encode_pos_display(cur_pos, cur_disp);
                if pos_disp_changed {
                    meta.set_pos_display(cur_pos, cur_disp);
                    if !is_top_layer {
                        if cur_pos == Position::Sticky {
                            new_tf.flags |= TF_IS_STICKY;
                            let (sx, sy) = env.layout_scene.compute_sticky_delta(env.store, id);
                            new_tf.sticky_x = sx;
                            new_tf.sticky_y = sy;
                        } else {
                            new_tf.flags &= !TF_IS_STICKY;
                            new_tf.sticky_x = 0.0;
                            new_tf.sticky_y = 0.0;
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
                sc_role_changed = was_real_sc != is_real_sc
                    || was_has_tf != has_tf
                    || prev_clip.clips_children != now_clips
                    || clip_path_toggled
                    || prev_eff.effective_hidden != effective_hidden
                    || pos_disp_changed
                    || text_split_changed;
                if sc_role_changed {
                    needs_stacking_rebuild = true;
                } else if is_real_sc && self.stacking.sc_item_z_changed(id, sc_z) {
                    z_reordered = true;
                    sc_z_update = Some(sc_z);
                }
            }

            let tf_changed = prev_local_tf != eff_tf
                || was_has_tf != new_tf.has_transform()
                || prev_tf.sticky_x.to_bits() != new_tf.sticky_x.to_bits()
                || prev_tf.sticky_y.to_bits() != new_tf.sticky_y.to_bits()
                || ((!prev_size_eq
                    || prev_tf.base_x.to_bits() != new_tf.base_x.to_bits()
                    || prev_tf.base_y.to_bits() != new_tf.base_y.to_bits())
                    && (was_has_tf || new_tf.has_transform()));
            let clip_geom_changed = prev_clip.clips_children != now_clips
                || clip_slot_changed
                || ((prev_clip.clips_children || now_clips)
                    && (!prev_size_eq
                        || prev_clip.radius.to_bits() != new_radius.to_bits()
                        || prev_clip.corner_curve != new_curve));
            let next_filters = env.resolve_filters(id, is_contents);
            let next_mask = env.resolve_mask_image(id, is_contents);
            let filters_changed = super::layout::self_filters_differ(&self.props, &prev_eff, &next_filters);
            let masks_changed = super::layout::self_masks_differ(&self.props, &prev_eff, next_mask.as_ref());
            let subtree_affected = tf_changed || clip_geom_changed || filters_changed || masks_changed
                || prev_eff.effective_hidden != effective_hidden
                || prev_eff.opacity.to_bits() != style.opacity.to_bits()
                || prev_eff.mix_blend_mode != style.mix_blend_mode
                || pos_disp_changed || z_reordered || sc_role_changed;

            // Record pre-mutation bounds BEFORE overwriting transforms/clips/effects.
            if subtree_affected {
                self.record_subtree_damage(env.store, id, damage);
            } else {
                self.record_chunk_damage(cidx, damage);
            }

            PropertyTrees::set_transform_slot(
                &mut self.props.transform_slots,
                &mut self.props.free_transform_slots,
                &mut new_tf,
                eff_tf,
            );
            self.props.transforms[ci] = new_tf;
            let clip = &mut self.props.clips[ci];
            clip.radius = new_radius;
            clip.corner_curve = new_curve;
            clip.clips_children = now_clips;
            if let Some((clip_shape, border_shape, bw)) = next_clip_shapes {
                PropertyTrees::set_clip_slot(
                    &mut self.props.clip_slots,
                    &mut self.props.free_clip_slots,
                    clip,
                    clip_shape,
                    border_shape,
                    bw,
                );
            }
            if new_tf.scroll_idx.is_some()
                && let Some(sc) = self.props.scrolls.get_mut(new_tf.scroll_idx.index())
            {
                sc.fading_edge_length = env.layout_scene.effective_fading_edge_length(env.store, id);
            }
            let eff = &mut self.props.effects[ci];
            eff.opacity = style.opacity;
            eff.mix_blend_mode = style.mix_blend_mode;
            let ring_outset = ring_outset_px_of(env.store, env.layout_scene, id);
            eff.paint_outset_px = outline_outset_px_of(&style).max(ring_outset).saturating_add(next_filters.outset_px());
            eff.effective_hidden = effective_hidden;
            PropertyTrees::set_filter_slot(&mut self.props.filter_slots, &mut self.props.free_filter_slots, eff, next_filters);
            PropertyTrees::set_mask_slot(&mut self.props.mask_slots, &mut self.props.free_mask_slots, eff, next_mask);
            if filters_changed {
                // The filter's spill may have grown: damage the new bounds too.
                self.record_subtree_damage(env.store, id, damage);
            }
            if let Some(sc_z) = sc_z_update
                && let Some(owner_scope) = self.stacking.update_sc_item_z(id, sc_z)
            {
                self.enqueue_resort_scope(owner_scope);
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
            self.chunks[ci] = meta;
            if subtree_affected {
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
