//! Incremental `COMPOSITE`, dirty-only `PAINT` (with `xxh64` typography/visibility stop-pruning),
//! and structural `LAYOUT` sync passes for [`super::CompositorScene`].

use nve_components::tables::{TextInput, Visual};
use nve_engine::StoreLayoutEngine;
use nve_store::{ChangeSet, NodeId as StoreNodeId, ResourceId};

use super::chunks::{CHUNK_DISPLAY_NONE, CHUNK_LIVE};
use super::emit::{
    compute_inherit_hash, inherited_from_resolved, is_node_display_none_effective,
    resolve_node_text_style, SceneSyncEnv,
};
use super::emit_helpers::{get_or_alloc_chunk, rebuild_ordered_children_for};
use super::property_tree::{ChunkIdx, ClipId, EffectId, TransformId};
use super::CompositorScene;
use crate::display_list::InheritedTextStyle;

impl CompositorScene {
    pub(super) fn sync_composite_from_changes<L: StoreLayoutEngine>(
        &mut self,
        env: &SceneSyncEnv<'_, L>,
        changes: &ChangeSet,
    ) {
        self.z_parents_scratch.clear();
        for &id in &changes.touched {
            let Some(&cidx) = self.node_to_chunk.get(id.index()) else {
                continue;
            };
            if cidx.is_none() || !self.chunks[cidx.index()].is_live() {
                continue;
            }
            let meta = &mut self.chunks[cidx.index()];
            let new_z = env.store.try_row::<Visual>(id).map_or(0, |v| v.z_index());
            if new_z != meta.z_index {
                meta.z_index = new_z;
                if let Some(pid) = env.store.parent(id)
                    && !self.z_parents_scratch.contains(&pid)
                {
                    self.z_parents_scratch.push(pid);
                }
            }
            let eid = meta.effect_id;
            let tid = meta.transform_id;
            let mut style = env.layout_tree.effective_visual(env.store, id);
            env.motion.apply_animated_style(id.raw(), &mut style);
            self.props.effects[eid.index()].opacity = style.opacity;

            let eff_tf = env.motion.resolve_animated_transform(
                id.raw(),
                env.layout_tree.effective_transform(env.store, id),
            );
            self.props.transforms[tid.index()].set_transform(eff_tf);
        }
        if !self.z_parents_scratch.is_empty() {
            for i in 0..self.z_parents_scratch.len() {
                let pid = self.z_parents_scratch[i];
                if let Some(&pcidx) = self.node_to_chunk.get(pid.index())
                    && pcidx.is_some()
                    && self.chunks[pcidx.index()].is_live()
                {
                    rebuild_ordered_children_for(
                        env.store,
                        pid,
                        pcidx,
                        &self.node_to_chunk,
                        &mut self.chunks,
                        &mut self.arenas,
                        &mut self.sort_scratch,
                    );
                }
            }
            self.arenas.maybe_compact(&mut self.chunks);
        }
        self.props.bump_epoch();
    }

    pub(super) fn sync_paint_from_changes<L: StoreLayoutEngine>(
        &mut self,
        env: &SceneSyncEnv<'_, L>,
        changes: &ChangeSet,
        plugin_dirty_nodes: &[StoreNodeId],
    ) {
        self.dirty_nodes_scratch.clear();
        self.z_parents_scratch.clear();

        for &id in &changes.touched {
            if !env.store.is_live(id) {
                continue;
            }
            self.dirty_nodes_scratch.push(id);
        }
        for cmd in &changes.commands {
            if env.store.is_live(cmd.node) && !self.dirty_nodes_scratch.contains(&cmd.node) {
                self.dirty_nodes_scratch.push(cmd.node);
            }
        }
        for &id in plugin_dirty_nodes {
            if env.store.is_live(id) && !self.dirty_nodes_scratch.contains(&id) {
                self.dirty_nodes_scratch.push(id);
            }
        }

        if !changes.resources_defined.is_empty() || !changes.resources_released.is_empty() {
            let res_changed = |rid: ResourceId| -> bool {
                !rid.is_none()
                    && (changes.resources_defined.contains(&rid)
                        || changes.resources_released.contains(&rid))
            };
            for meta in &self.chunks {
                if !meta.is_live() || meta.is_display_none() {
                    continue;
                }
                let id = meta.node_id;
                let hits_visual = env.store.try_row::<Visual>(id).is_some_and(|v| {
                    res_changed(v.box_shadows()) || res_changed(v.background_fill())
                });
                let hits_image = env
                    .store
                    .try_row::<nve_components::tables::Image>(id)
                    .is_some_and(|im| res_changed(im.src()));
                if (hits_visual || hits_image) && !self.dirty_nodes_scratch.contains(&id) {
                    self.dirty_nodes_scratch.push(id);
                }
            }
        }

        self.reemit_dirty_nodes_with_inheritance(env);
    }

    pub(super) fn reemit_dirty_nodes_with_inheritance<L: StoreLayoutEngine>(
        &mut self,
        env: &SceneSyncEnv<'_, L>,
    ) {
        self.z_parents_scratch.clear();
        let mut cursor = 0usize;
        while cursor < self.dirty_nodes_scratch.len() {
            let id = self.dirty_nodes_scratch[cursor];
            cursor += 1;

            let Some(&cidx) = self.node_to_chunk.get(id.index()) else {
                continue;
            };
            if cidx.is_none() {
                continue;
            }
            let mut meta = self.chunks[cidx.index()];
            if !meta.is_live() || meta.is_display_none() {
                continue;
            }

            let (parent_hidden, parent_text) = if meta.parent_chunk.is_some() {
                let pmeta = self.chunks[meta.parent_chunk.index()];
                let peff = self.props.effects[pmeta.effect_id.index()];
                (
                    peff.effective_hidden,
                    inherited_from_resolved(pmeta.resolved_text),
                )
            } else {
                (false, InheritedTextStyle::default())
            };

            let mut style = env.layout_tree.effective_visual(env.store, id);
            env.motion.apply_animated_style(id.raw(), &mut style);

            let new_z = env.store.try_row::<Visual>(id).map_or(0, |v| v.z_index());
            if new_z != meta.z_index {
                meta.z_index = new_z;
                if let Some(pid) = env.store.parent(id)
                    && !self.z_parents_scratch.contains(&pid)
                {
                    self.z_parents_scratch.push(pid);
                }
            }

            let tf = &mut self.props.transforms[meta.transform_id.index()];
            let width = tf.width;
            let height = tf.height;
            let eff_tf = env.motion.resolve_animated_transform(
                id.raw(),
                env.layout_tree.effective_transform(env.store, id),
            );
            tf.set_transform(eff_tf);

            let clip = &mut self.props.clips[meta.clip_id.index()];
            clip.radius = style.border_radius.max(0.0);
            clip.clips_children = crate::display_list::should_clip_children(env.store, id);

            let effective_hidden = env
                .store
                .try_row::<Visual>(id)
                .map_or(parent_hidden, |v| v.visibility().resolve(parent_hidden));
            let eff = &mut self.props.effects[meta.effect_id.index()];
            eff.opacity = style.opacity;
            eff.effective_hidden = effective_hidden;

            let resolved_text = resolve_node_text_style(
                env.store,
                env.layout_tree,
                env.motion,
                id,
                &style,
                parent_text,
            );
            let new_inherit_hash = compute_inherit_hash(resolved_text, effective_hidden);
            let inherit_changed = new_inherit_hash != meta.child_inherit_hash;
            meta.resolved_text = resolved_text;
            meta.child_inherit_hash = new_inherit_hash;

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
            self.chunks[cidx.index()] = meta;

            // Inherited typography & visibility stop-pruning: propagate to direct children ONLY
            // when the resolved inherited hash actually changed.
            if inherit_changed {
                let start = meta.children_start as usize;
                let end = start + meta.children_len as usize;
                for ci in start..end {
                    let child_cidx = self.arenas.ordered_children[ci];
                    let child_id = self.chunks[child_cidx.index()].node_id;
                    self.dirty_nodes_scratch.push(child_id);
                }
            }
        }

        if !self.z_parents_scratch.is_empty() {
            for i in 0..self.z_parents_scratch.len() {
                let pid = self.z_parents_scratch[i];
                if let Some(&pcidx) = self.node_to_chunk.get(pid.index())
                    && pcidx.is_some()
                    && self.chunks[pcidx.index()].is_live()
                {
                    rebuild_ordered_children_for(
                        env.store,
                        pid,
                        pcidx,
                        &self.node_to_chunk,
                        &mut self.chunks,
                        &mut self.arenas,
                        &mut self.sort_scratch,
                    );
                }
            }
        }

        self.arenas.maybe_compact(&mut self.chunks);
        self.props.bump_epoch();
    }

    pub(super) fn sync_full_tree<L: StoreLayoutEngine>(
        &mut self,
        env: &SceneSyncEnv<'_, L>,
        changes: &ChangeSet,
        plugin_dirty_nodes: &[StoreNodeId],
        force_reemit: bool,
    ) {
        self.live_epoch = self.live_epoch.wrapping_add(1).max(1);
        let cur_epoch = self.live_epoch;
        self.touched_epoch = self.touched_epoch.wrapping_add(1).max(1);
        let cur_touched = self.touched_epoch;

        let mark_touched = |marks: &mut Vec<u64>, id: StoreNodeId, epoch: u64| {
            let idx = id.index();
            if idx >= marks.len() {
                marks.resize(idx + 1, 0);
            }
            marks[idx] = epoch;
        };
        for &id in &changes.touched {
            mark_touched(&mut self.touched_epoch_marks, id, cur_touched);
        }
        for &id in &changes.created {
            mark_touched(&mut self.touched_epoch_marks, id, cur_touched);
        }
        for cmd in &changes.commands {
            mark_touched(&mut self.touched_epoch_marks, cmd.node, cur_touched);
        }
        for &id in plugin_dirty_nodes {
            mark_touched(&mut self.touched_epoch_marks, id, cur_touched);
        }

        self.props.sticky_chunks.clear();
        self.walk_scratch.clear();
        self.z_parents_scratch.clear();

        if !env.store.is_live(StoreNodeId::ROOT)
            || is_node_display_none_effective(env.store, env.layout_tree, StoreNodeId::ROOT)
            || env.layout_tree.layout_of(StoreNodeId::ROOT.raw()).is_none()
        {
            self.clear();
            self.initialized = true;
            return;
        }

        self.walk_scratch.push((
            StoreNodeId::ROOT,
            ChunkIdx::NONE,
            false,
            InheritedTextStyle::default(),
        ));

        let mut root_chunk = ChunkIdx::NONE;
        let force_reemit_all = force_reemit
            || !self.initialized
            || !changes.resources_defined.is_empty()
            || !changes.resources_released.is_empty();

        while let Some((id, parent_chunk, inherited_hidden, inherited_text)) =
            self.walk_scratch.pop()
        {
            if is_node_display_none_effective(env.store, env.layout_tree, id) {
                continue;
            }
            let Some(base_rect) = env.layout_tree.layout_of(id.raw()) else {
                continue;
            };

            let (cidx, is_new) = get_or_alloc_chunk(
                id,
                parent_chunk,
                &mut self.node_to_chunk,
                &mut self.chunks,
                &mut self.free_chunks,
                &mut self.props,
            );
            if parent_chunk.is_none() {
                root_chunk = cidx;
            }

            if cidx.index() >= self.live_epoch_marks.len() {
                self.live_epoch_marks.resize(cidx.index() + 1, 0);
            }
            self.live_epoch_marks[cidx.index()] = cur_epoch;

            let mut meta = self.chunks[cidx.index()];
            let was_live = meta.is_live();
            meta.flags |= CHUNK_LIVE;
            meta.flags &= !CHUNK_DISPLAY_NONE;
            meta.z_index = env.store.try_row::<Visual>(id).map_or(0, |v| v.z_index());

            let tid = meta.transform_id;
            let cid = meta.clip_id;
            let eid = meta.effect_id;

            let prev_size_eq = was_live && self.props.transforms[tid.index()].size_eq(base_rect);
            let prev_hidden = self.props.effects[eid.index()].effective_hidden;

            let mut style = env.layout_tree.effective_visual(env.store, id);
            env.motion.apply_animated_style(id.raw(), &mut style);

            let mut tf_node = self.props.transforms[tid.index()];
            let mut clip_node = self.props.clips[cid.index()];
            let mut effect_node = self.props.effects[eid.index()];
            tf_node.parent = if parent_chunk.is_some() {
                self.chunks[parent_chunk.index()].transform_id
            } else {
                TransformId::NONE
            };
            clip_node.parent = if parent_chunk.is_some() {
                self.chunks[parent_chunk.index()].clip_id
            } else {
                ClipId::NONE
            };
            effect_node.parent = if parent_chunk.is_some() {
                self.chunks[parent_chunk.index()].effect_id
            } else {
                EffectId::NONE
            };
            env.fill_property_nodes(
                id,
                base_rect,
                inherited_hidden,
                &style,
                &mut tf_node,
                &mut clip_node,
                &mut effect_node,
            );
            if tf_node.is_sticky() {
                self.props.sticky_chunks.push((id, cidx));
            }
            self.props.transforms[tid.index()] = tf_node;
            self.props.clips[cid.index()] = clip_node;
            self.props.effects[eid.index()] = effect_node;

            let resolved_text = resolve_node_text_style(
                env.store,
                env.layout_tree,
                env.motion,
                id,
                &style,
                inherited_text,
            );
            let new_inherit_hash =
                compute_inherit_hash(resolved_text, effect_node.effective_hidden);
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
                || env.focus.focused_node == Some(id.raw())
                || env.store.has::<TextInput>(id)
                || changes.is_empty()
                || was_touched;

            meta.resolved_text = resolved_text;
            meta.child_inherit_hash = new_inherit_hash;

            if node_needs_emit {
                env.emit_chunk_local_ops(
                    id,
                    base_rect.width,
                    base_rect.height,
                    &style,
                    resolved_text,
                    effect_node.effective_hidden,
                    &mut self.arenas,
                    &mut meta,
                );
                self.stats.chunks_emitted += 1;
            }
            self.chunks[cidx.index()] = meta;

            let raw_children = env.store.children(id);
            self.z_parents_scratch.push(id);
            if !raw_children.is_empty() {
                let child_inherited = inherited_from_resolved(resolved_text);
                for &child_id in raw_children.iter().rev() {
                    self.walk_scratch.push((
                        child_id,
                        cidx,
                        effect_node.effective_hidden,
                        child_inherited,
                    ));
                }
            }
        }

        // Retire chunks not visited in this epoch (removed or became `display: none`).
        for idx in 0..self.chunks.len() {
            let visited = self.live_epoch_marks.get(idx).copied().unwrap_or(0) == cur_epoch;
            if !visited && self.chunks[idx].is_live() {
                let mut meta = self.chunks[idx];
                self.arenas.retire_chunk_ops(&mut meta);
                self.arenas.retire_children_span(&mut meta);
                meta.flags &= !CHUNK_LIVE;
                meta.flags |= CHUNK_DISPLAY_NONE;
                let nid = meta.node_id;
                if nid.index() < self.node_to_chunk.len()
                    && self.node_to_chunk[nid.index()] == ChunkIdx(idx as u32)
                {
                    self.node_to_chunk[nid.index()] = ChunkIdx::NONE;
                }
                self.chunks[idx] = meta;
                self.free_chunks.push(ChunkIdx(idx as u32));
            }
        }

        // Populate ordered children spans for all live visited nodes.
        for i in 0..self.z_parents_scratch.len() {
            let pid = self.z_parents_scratch[i];
            if let Some(&pcidx) = self.node_to_chunk.get(pid.index())
                && pcidx.is_some()
                && self.chunks[pcidx.index()].is_live()
            {
                rebuild_ordered_children_for(
                    env.store,
                    pid,
                    pcidx,
                    &self.node_to_chunk,
                    &mut self.chunks,
                    &mut self.arenas,
                    &mut self.sort_scratch,
                );
            }
        }

        self.arenas.maybe_compact(&mut self.chunks);
        self.root = root_chunk.is_some().then_some(root_chunk);
        self.initialized = true;
        self.props.bump_epoch();
    }
}
