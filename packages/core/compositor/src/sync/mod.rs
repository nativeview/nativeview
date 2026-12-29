//! Incremental `COMPOSITE` and structural `LAYOUT` sync passes for [`super::CompositorScene`]
//! backed by [`nativeview_layout::StackingPlan`]. Dirty-only `PAINT` sync lives in `dirty.rs`.

use nativeview_layout::{
    resolve_node_sc_state, InspectorHeatTracker, LaidOutScene, SceneStackingStyleSource,
    ScopeKind, StackingStyleSource, StoreLayoutEngine,
};
use nativeview_store::{ChangeSet, NodeId};
use nativeview_tables::tables::{is_closed_overlay, TextContent};

mod bands;
mod dirty;
mod fast_paths;
mod layout;
mod subtree;

use crate::chunks::{CHUNK_HAS_TEXT_SPLIT, CHUNK_IS_REAL_SC, CHUNK_LIVE};
use crate::damage::DamageRegion;
use crate::emit::helpers::get_or_alloc_chunk;
use crate::emit::{
    compute_inherit_hash, resolve_node_is_dark_color_scheme, resolve_node_is_rtl,
    resolve_top_layer_rtl_dark, SceneSyncEnv,
};
use crate::hooks::{
    is_node_display_contents_effective, is_node_display_none_effective, resolve_node_text_style,
    CompositorFrameHooks, CompositorPlugins, HookOverrides,
};
use crate::paragraph_arena::lift_inline_to_paragraph;
use crate::property_tree::{ChunkIdx, PropertyTrees};
use crate::{CompositorScene, SceneDirtyKind};

/// Constructor returning a [`SceneStackingStyleSource`] layering `StateRules` and live
/// [`CompositorFrameHooks`] (animated opacity & transforms) over `NodeStore`.
pub struct CompositorStackingStyleSource;

impl CompositorStackingStyleSource {
    /// Constructs a [`SceneStackingStyleSource`] combining `layout_scene`'s style cascade with `frame_hooks`.
    #[inline]
    #[allow(clippy::new_ret_no_self)]
    pub fn new<'a, L: StoreLayoutEngine, H: CompositorFrameHooks>(
        layout_scene: &'a LaidOutScene<L>,
        frame_hooks: &'a H,
    ) -> SceneStackingStyleSource<'a, HookOverrides<'a, H>, L> {
        SceneStackingStyleSource::new(layout_scene.style_cascade(), HookOverrides(frame_hooks))
    }
}

impl CompositorScene {
    /// Rebuilds [`Self::stacking`] in-place (0 steady-state allocations) and stamps
    /// `CHUNK_IS_REAL_SC` on every live chunk matching a `RealStackingContext` scope.
    pub(crate) fn rebuild_stacking_plan<
        L: StoreLayoutEngine,
        H: CompositorFrameHooks,
        P: CompositorPlugins,
    >(
        &mut self,
        env: &SceneSyncEnv<'_, L, H, P>,
    ) {
        self.stats.stacking_rebuilds += 1;
        let style_src = CompositorStackingStyleSource::new(env.layout_scene, env.frame_hooks);
        self.stacking.build(
            env.store,
            env.layout_scene.open_overlays(),
            &self.promoted,
            &style_src,
        );
        self.finish_stacking_plan();
    }

    fn finish_stacking_plan(&mut self) {
        for meta in &mut self.chunks {
            meta.flags &= !CHUNK_IS_REAL_SC;
        }
        for i in 0..self.stacking.scopes.len() {
            let sc = self.stacking.scopes[i];
            if sc.kind == ScopeKind::RealStackingContext
                && let Some(cidx) = self.live_chunk_idx(sc.node_id)
            {
                self.chunks[cidx.index()].flags |= CHUNK_IS_REAL_SC;
            }
        }
        // Pre-warm resort scratch so even the first COMPOSITE z-index reorder allocates 0 bytes.
        if self.resort_scope_marks.len() < self.stacking.scopes.len() {
            self.resort_scope_marks.resize(self.stacking.scopes.len(), 0);
        }
        if self.resort_scopes_scratch.capacity() < 4 {
            self.resort_scopes_scratch.reserve(4);
        }
        self.order_scrollbars();
        self.rebuild_scope_bands();
    }

    /// Applies 120 Hz `COMPOSITE` property updates (`opacity`, `Transform`, `z_index`, `isolation`)
    /// to `nodes` with zero op emission and zero steady-state allocations, updating or rebuilding
    /// `StackingPlan` on SC/transform transitions.
    fn apply_composite_nodes_inner<
        L: StoreLayoutEngine,
        H: CompositorFrameHooks,
        P: CompositorPlugins,
    >(
        &mut self,
        env: &SceneSyncEnv<'_, L, H, P>,
        nodes: &[NodeId],
        damage: &mut DamageRegion,
    ) {
        self.begin_resort_scopes();
        let style_src = CompositorStackingStyleSource::new(env.layout_scene, env.frame_hooks);
        let mut needs_stacking_rebuild = false;
        let mut opacity_changed = false;
        for &id in nodes {
            let Some(cidx) = self.live_chunk_idx(id) else {
                continue;
            };
            self.record_subtree_damage(env.store, id, damage);
            let mut style = env.layout_scene.effective_visual(env.store, id);
            env.frame_hooks.apply_visual(id, &mut style);
            let eff_mut = &mut self.props.effects[cidx.index()];
            opacity_changed |= eff_mut.update_opacity(style.opacity);
            eff_mut.mix_blend_mode = style.mix_blend_mode;

            let tf = &mut self.props.transforms[cidx.index()];
            let was_has_tf = tf.has_transform();
            let is_top_layer = tf.is_top_layer();
            let eff_tf = env.frame_hooks.resolve_transform(
                id,
                env.layout_scene.effective_transform(env.store, id),
            );
            PropertyTrees::set_transform_slot(
                &mut self.props.transform_slots,
                &mut self.props.free_transform_slots,
                tf,
                eff_tf,
            );

            let was_real_sc = self.chunks[cidx.index()].is_real_sc();
            let (is_real_sc, sc_z, has_tf) =
                resolve_node_sc_state(env.store, &style_src, id, is_top_layer);
            if was_real_sc != is_real_sc || was_has_tf != has_tf {
                needs_stacking_rebuild = true;
            } else if is_real_sc
                && let Some(owner_scope) = self.stacking.update_sc_item_z(id, sc_z)
            {
                self.enqueue_resort_scope(owner_scope);
            }
            self.record_subtree_damage(env.store, id, damage);
        }
        if needs_stacking_rebuild {
            self.rebuild_stacking_plan(env);
        } else {
            self.flush_resort_scopes(opacity_changed);
        }
    }

    pub(crate) fn sync_composite_from_changes<
        L: StoreLayoutEngine,
        H: CompositorFrameHooks,
        P: CompositorPlugins,
    >(
        &mut self,
        env: &SceneSyncEnv<'_, L, H, P>,
        changes: &ChangeSet,
        damage: &mut DamageRegion,
    ) {
        self.apply_composite_nodes_inner(env, &changes.touched, damage);
    }

    /// O(dirty) 120 Hz property update for opacity/transform animations (zero op emission, 0 alloc),
    /// maintaining exact `StackingPlan` parity across SC/transform transitions.
    pub fn update_composite_nodes<
        L: StoreLayoutEngine,
        H: CompositorFrameHooks,
        P: CompositorPlugins,
    >(
        &mut self,
        env: &SceneSyncEnv<'_, L, H, P>,
        nodes: &[NodeId],
        refresh_overlays: bool,
    ) {
        if !self.initialized || nodes.is_empty() {
            return;
        }
        let mut damage = DamageRegion::empty();
        self.apply_composite_nodes_inner(env, nodes, &mut damage);
        if refresh_overlays {
            let _ = self.refresh_top_layer_overlays(env, None, &mut damage);
        }
        self.push_damage(damage);
        self.stacking_store_key = (env.store.instance_id(), env.store.commit_epoch());
        self.stats.last_dirty_kind = Some(SceneDirtyKind::CompositeOnly);
        self.stats.composite_fast_paths += 1;
    }

    pub(crate) fn sync_reconciled_scrolls<
        L: StoreLayoutEngine,
        H: CompositorFrameHooks,
        P: CompositorPlugins,
    >(
        &mut self,
        env: &SceneSyncEnv<'_, L, H, P>,
        damage: &mut DamageRegion,
    ) {
        let changed = env.layout_scene.last_reconciled_scroll_nodes();
        for &sid in changed {
            let (sx, sy) = env.layout_scene.scroll_offset(sid);
            let _ = self.update_scroll_inner(env, sid, sx, sy, damage);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn sync_full_tree<
        L: StoreLayoutEngine,
        H: CompositorFrameHooks,
        P: CompositorPlugins,
    >(
        &mut self,
        env: &SceneSyncEnv<'_, L, H, P>,
        changes: &ChangeSet,
        plugin_dirty_nodes: &[NodeId],
        force_reemit: bool,
        include_dirty_scratch: bool,
        mut inspector_heat: Option<&mut InspectorHeatTracker>,
        damage: &mut DamageRegion,
    ) {
        self.live_epoch = self.live_epoch.wrapping_add(1).max(1);
        let cur_epoch = self.live_epoch;
        self.touched_epoch = self.touched_epoch.wrapping_add(1).max(1);
        let cur_touched = self.touched_epoch;

        let mark_touched = |marks: &mut Vec<u64>, id: NodeId, epoch: u64| {
            let idx = id.index();
            if idx >= marks.len() {
                marks.resize(idx + 1, 0);
            }
            marks[idx] = epoch;
        };
        for id in changes
            .touched
            .iter()
            .copied()
            .chain(changes.created.iter().copied())
            .chain(plugin_dirty_nodes.iter().copied())
            .chain(env.layout_scene.changed_concentric().iter().copied())
        {
            if let Some(t) = lift_inline_to_paragraph(env, id) {
                mark_touched(&mut self.touched_epoch_marks, t, cur_touched);
            }
        }
        if let Some(paras) = env.layout_scene.paragraphs() {
            for &pid in paras
                .dirty_layout_paragraphs()
                .iter()
                .chain(paras.dirty_paint_paragraphs())
            {
                mark_touched(&mut self.touched_epoch_marks, pid, cur_touched);
            }
        }
        if include_dirty_scratch {
            for i in 0..self.dirty_nodes_scratch.len() {
                let id = self.dirty_nodes_scratch[i];
                mark_touched(&mut self.touched_epoch_marks, id, cur_touched);
            }
        }

        let force_reemit_all = force_reemit
            || !self.initialized
            || !changes.resources_defined.is_empty()
            || !changes.resources_released.is_empty();
        if force_reemit_all
            || !self.props.scrolls.is_empty()
            || env.layout_scene.top_layer().generation() != self.last_top_layer_gen
        {
            damage.mark_full(self.viewport_rect());
        }

        self.props.sticky_chunks.clear();
        self.props.top_layer_chunks.clear();
        self.props.scrolls.clear();
        self.promoted.clear();
        self.walk_scratch.clear();
        self.resort_scopes_scratch.clear();

        if !env.store.is_live(NodeId::ROOT)
            || is_node_display_none_effective(env.store, env.layout_scene, NodeId::ROOT)
            || env.layout_scene.layout_of(NodeId::ROOT).is_none()
        {
            damage.mark_full(self.viewport_rect());
            self.clear();
            self.last_responsive_epoch = env.layout_scene.responsive_epoch();
            self.last_top_layer_gen = env.layout_scene.top_layer().generation();
            self.initialized = true;
            return;
        }

        if force_reemit_all {
            self.arenas.clear();
            for meta in &mut self.chunks {
                meta.clear_ops();
            }
        }

        let root_dark = env.layout_scene.media_env().dark_mode;
        self.walk_scratch
            .push((NodeId::ROOT, ChunkIdx::NONE, false, false, root_dark, false, None));

        let mut root_chunk = ChunkIdx::NONE;
        let style_src = CompositorStackingStyleSource::new(env.layout_scene, env.frame_hooks);

        while let Some((
            id,
            mut parent_chunk,
            mut inherited_hidden,
            mut inherited_rtl,
            mut inherited_dark,
            mut ancestor_changed,
            mut parent_text,
        )) = self.walk_scratch.pop()
        {
            if env.store.is_inline(id)
                || is_node_display_none_effective(env.store, env.layout_scene, id)
                || is_closed_overlay(env.store, id)
            {
                continue;
            }
            let is_top_layer = env.layout_scene.resolved_overlay(id).is_some();
            if is_top_layer {
                parent_chunk = ChunkIdx::NONE;
                inherited_hidden = false;
                ancestor_changed = false;
                parent_text = None;
                // Direction and color scheme still fold every DOM ancestor, including the inline
                // runs `for_each_box_child_rev` passed through (same as the dirty walk).
                (inherited_rtl, inherited_dark) =
                    resolve_top_layer_rtl_dark(env.store, env.layout_scene, env.frame_hooks, id);
            }

            if !is_top_layer && is_node_display_contents_effective(env.store, env.layout_scene, id) {
                let mut style = env.layout_scene.effective_visual(env.store, id);
                env.frame_hooks.apply_visual(id, &mut style);
                let effective_hidden =
                    style_src.visibility_hidden(env.store, id, inherited_hidden);
                let is_rtl = resolve_node_is_rtl(env.store, env.layout_scene, id, inherited_rtl);
                let is_dark = resolve_node_is_dark_color_scheme(&style, inherited_dark);
                let resolved_text = resolve_node_text_style(
                    env.store,
                    env.layout_scene,
                    env.frame_hooks,
                    id,
                    &style,
                    parent_text,
                );
                for &child_id in env.store.children(id).iter().rev() {
                    self.walk_scratch.push((
                        child_id,
                        parent_chunk,
                        effective_hidden,
                        is_rtl,
                        is_dark,
                        ancestor_changed,
                        Some(resolved_text),
                    ));
                }
                continue;
            }

            let Some(base_rect) =
                env.frame_hooks.resolve_rect(id, env.layout_scene.layout_of(id))
            else {
                continue;
            };
            // A promoted node keeps its inherited visibility and typography: it only escapes
            // ancestor clips and stacking contexts.
            if !is_top_layer && id != NodeId::ROOT && env.is_promoted(id) {
                self.promoted.push(id);
            }

            let (cidx, is_new) = get_or_alloc_chunk(
                id,
                parent_chunk,
                &mut self.node_to_chunk,
                &mut self.chunks,
                &mut self.free_chunks,
                &mut self.props,
                &mut self.arenas,
            );
            if id == NodeId::ROOT {
                root_chunk = cidx;
            }

            if cidx.index() >= self.live_epoch_marks.len() {
                self.live_epoch_marks.resize(cidx.index() + 1, 0);
            }
            self.live_epoch_marks[cidx.index()] = cur_epoch;

            let mut meta = self.chunks[cidx.index()];
            let was_live = meta.is_live();
            meta.flags |= CHUNK_LIVE;
            meta.set_pos_display(
                style_src.position_of(env.store, id),
                style_src.display_of(env.store, id),
            );
            meta.set_has_text_split(
                env.store.has::<TextContent>(id)
                    || env.plugins.has_foreground_on(env.store, id),
            );

            let prev_tf = self.props.transforms[cidx.index()];
            let prev_clip = self.props.clips[cidx.index()];
            let prev_eff = self.props.effects[cidx.index()];
            let prev_hidden = prev_eff.effective_hidden;
            let prev_bounds = if was_live && !ancestor_changed && !damage.is_full() {
                self.chunk_world_visual_bounds(cidx)
            } else {
                None
            };
            let prev_clip_slot = if was_live && !damage.is_full() && prev_clip.has_clip_slot() {
                Some(self.props.clip_slots[prev_clip.clip_path_idx as usize].clone())
            } else {
                None
            };

            let mut style = env.layout_scene.effective_visual(env.store, id);
            env.frame_hooks.apply_visual(id, &mut style);

            let prev_filters = self.props.filters(&prev_eff).copied();
            let prev_mask = if was_live && !damage.is_full() {
                self.props.mask_image(&prev_eff).cloned()
            } else {
                None
            };
            let prev_local_tf = self.props.local_transform(&prev_tf);
            let mut tf_node = prev_tf;
            let mut clip_node = prev_clip;
            let mut effect_node = prev_eff;
            let next_local_tf = env.fill_property_nodes(
                id,
                base_rect,
                inherited_hidden,
                &style,
                &mut tf_node,
                &mut clip_node,
                &mut effect_node,
                &mut self.props,
            );
            let filters_changed = was_live
                && !damage.is_full()
                && (prev_filters != self.props.filters(&effect_node).copied()
                    || prev_eff.paint_outset_px != effect_node.paint_outset_px);
            let mask_changed = was_live
                && !damage.is_full()
                && prev_mask.as_ref() != self.props.mask_image(&effect_node);
            let prev_size_eq = was_live
                && prev_tf.width.to_bits() == tf_node.width.to_bits()
                && prev_tf.height.to_bits() == tf_node.height.to_bits();
            let clip_slot_changed = was_live
                && !damage.is_full()
                && (prev_clip_slot.as_ref()
                    != clip_node
                        .has_clip_slot()
                        .then(|| &self.props.clip_slots[clip_node.clip_path_idx as usize]));
            let parent_tf_changed = was_live
                && (prev_local_tf != next_local_tf
                    || prev_tf.has_transform() != tf_node.has_transform()
                    || prev_tf.sticky_x.to_bits() != tf_node.sticky_x.to_bits()
                    || prev_tf.sticky_y.to_bits() != tf_node.sticky_y.to_bits()
                    || ((!prev_size_eq
                        || prev_tf.base_x.to_bits() != tf_node.base_x.to_bits()
                        || prev_tf.base_y.to_bits() != tf_node.base_y.to_bits())
                        && (prev_tf.has_transform() || tf_node.has_transform())));
            let self_subtree_changed = was_live
                && (parent_tf_changed
                    || prev_hidden != effect_node.effective_hidden
                    || prev_eff.opacity.to_bits() != effect_node.opacity.to_bits()
                    || prev_eff.mix_blend_mode != effect_node.mix_blend_mode
                    || mask_changed
                    || prev_clip.clips_children != clip_node.clips_children
                    || clip_slot_changed
                    || filters_changed
                    || ((prev_clip.clips_children || clip_node.clips_children)
                        && (!prev_size_eq
                            || prev_clip.radius.to_bits() != clip_node.radius.to_bits()
                            || prev_clip.corner_curve != clip_node.corner_curve)));
            // Record descendants' OLD world bounds BEFORE overwriting this parent's transform/clip.
            if !damage.is_full() && self_subtree_changed && !ancestor_changed {
                if parent_tf_changed && !changes.removed.is_empty() {
                    damage.mark_full(self.viewport_rect());
                } else {
                    self.record_subtree_damage(env.store, id, damage);
                }
            }
            PropertyTrees::set_transform_slot(
                &mut self.props.transform_slots,
                &mut self.props.free_transform_slots,
                &mut tf_node,
                next_local_tf,
            );
            if tf_node.is_sticky() {
                self.props.sticky_chunks.push((id, cidx));
            }
            if tf_node.is_top_layer() {
                self.props.top_layer_chunks.push(cidx);
            }
            self.props.transforms[cidx.index()] = tf_node;
            self.props.clips[cidx.index()] = clip_node;
            self.props.effects[cidx.index()] = effect_node;

            let resolved_text = resolve_node_text_style(
                env.store,
                env.layout_scene,
                env.frame_hooks,
                id,
                &style,
                parent_text,
            );
            let is_rtl = resolve_node_is_rtl(env.store, env.layout_scene, id, inherited_rtl);
            let is_dark = resolve_node_is_dark_color_scheme(&style, inherited_dark);
            let new_inherit_hash =
                compute_inherit_hash(resolved_text, effect_node.effective_hidden, is_rtl, is_dark);
            let cur_plugin_epoch = env.plugin_epoch_of(id);
            let was_touched = self
                .touched_epoch_marks
                .get(id.index())
                .copied()
                .unwrap_or(0)
                == cur_touched;

            let node_needs_emit = force_reemit_all
                || is_new
                || !was_live
                || !prev_size_eq
                || prev_hidden != effect_node.effective_hidden
                || meta.child_inherit_hash != new_inherit_hash
                || meta.plugin_epoch != cur_plugin_epoch
                || env.focused_node == Some(id)
                || (changes.is_empty() && !include_dirty_scratch)
                || was_touched;

            meta.set_is_rtl(is_rtl);
            meta.set_is_dark_color_scheme(is_dark);
            meta.resolved_text = resolved_text;
            meta.child_inherit_hash = new_inherit_hash;

            if node_needs_emit {
                env.emit_chunk_local_ops(
                    id,
                    tf_node.width,
                    tf_node.height,
                    &style,
                    resolved_text,
                    effect_node.effective_hidden,
                    &mut self.arenas,
                    &mut meta,
                );
                self.stats.chunks_emitted += 1;
                if let Some(heat) = inspector_heat.as_deref_mut() {
                    heat.record_paint_reemit(id, SceneDirtyKind::LayoutOrTree);
                }
            }
            self.chunks[cidx.index()] = meta;
            if !damage.is_full() {
                let geom_or_style_changed = ancestor_changed
                    || self_subtree_changed
                    || !was_live
                    || is_new
                    || node_needs_emit
                    || !prev_size_eq
                    || prev_tf.base_x.to_bits() != tf_node.base_x.to_bits()
                    || prev_tf.base_y.to_bits() != tf_node.base_y.to_bits()
                    || prev_tf.flags != tf_node.flags
                    || prev_eff.paint_outset_px != effect_node.paint_outset_px;
                if geom_or_style_changed {
                    if was_live && !ancestor_changed && !self_subtree_changed {
                        match prev_bounds {
                            Some(r) => damage.add_rect(r, self.viewport_rect()),
                            None => damage.mark_full(self.viewport_rect()),
                        }
                    }
                    self.record_chunk_damage(cidx, damage);
                }
            }

            // Paragraph roots yield the open overlays nested in their runs: they paint as
            // top-layer chunks even though their DOM parent is an inline run.
            let stack = &mut self.walk_scratch;
            let hidden = effect_node.effective_hidden;
            let child_anc_changed = ancestor_changed || self_subtree_changed;
            env.store.for_each_box_child_rev(id, |child_id| {
                stack.push((
                    child_id,
                    cidx,
                    hidden,
                    is_rtl,
                    is_dark,
                    child_anc_changed,
                    Some(resolved_text),
                ));
            });
        }

        // Pass 1: record world bounds for ALL retired chunks BEFORE resetting any slot so a
        // retired parent with lower `ChunkIdx` never zeroes its transform before its retired child.
        if !damage.is_full() {
            for idx in 0..self.chunks.len() {
                let visited = self.live_epoch_marks.get(idx).copied().unwrap_or(0) == cur_epoch;
                if !visited && self.chunks[idx].is_live() {
                    self.record_chunk_damage(ChunkIdx(idx as u32), damage);
                }
            }
        }
        // Pass 2: retire ops, clear chunk metadata, and reset property slots.
        for idx in 0..self.chunks.len() {
            let visited = self.live_epoch_marks.get(idx).copied().unwrap_or(0) == cur_epoch;
            if !visited && self.chunks[idx].is_live() {
                let mut meta = self.chunks[idx];
                self.arenas.retire_chunk_ops(&mut meta);
                meta.flags &= !(CHUNK_LIVE | CHUNK_IS_REAL_SC | CHUNK_HAS_TEXT_SPLIT);
                let nid = meta.node_id;
                if nid.index() < self.node_to_chunk.len()
                    && self.node_to_chunk[nid.index()] == ChunkIdx(idx as u32)
                {
                    self.node_to_chunk[nid.index()] = ChunkIdx::NONE;
                }
                self.chunks[idx] = meta;
                self.props.reset_slot(ChunkIdx(idx as u32));
                self.free_chunks.push(ChunkIdx(idx as u32));
            }
        }

        if !changes.children.is_empty() && !damage.is_full() {
            for &pid in &changes.children {
                self.record_subtree_damage(env.store, pid, damage);
            }
        }
        self.rebuild_stacking_plan(env);
        self.arenas.maybe_compact(&mut self.chunks);
        self.root = root_chunk.is_some().then_some(root_chunk);
        self.last_responsive_epoch = env.layout_scene.responsive_epoch();
        self.last_top_layer_gen = env.layout_scene.top_layer().generation();
        self.initialized = true;
    }
}
