//! O(dirty) incremental publish-time shadow patching for [`PublishOverrideBuffers`].

use nativeview_abi::table::NvTableView;
use nativeview_abi::{slab_ptr, xxh64_words, NodeId};
use nativeview_engine::{NodePublishOverride, ScenePublishOverrides};
use nativeview_layout::{DynLayoutEngine, LaidOutScene, StyleCascade};
use nativeview_store::{ChangeSet, NodeStore, NvTable};
use nativeview_tables::tables::{Responsive, Transform, Typography, Visual};

use super::{Channel, DirtyPatch, PublishOverrideBuffers};
use crate::delta::SceneDelta;
use crate::publish::cascade::{
    apply_cascade_transform_row, apply_cascade_typography_row, apply_cascade_visual_row,
    node_cascade_mask, patch_transform_motion, patch_typography_motion, patch_visual_motion,
    MASK_TRANSFORM, MASK_TYPOGRAPHY, MASK_VISUAL,
};
use crate::publish::shadow::{
    advance_epoch, empty_table_view, find_table_idx, DenseShadowMode,
};

impl PublishOverrideBuffers {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn apply_incremental(
        &mut self,
        store: &NodeStore,
        scene: &LaidOutScene<DynLayoutEngine>,
        changes: &ChangeSet,
        overrides: &ScenePublishOverrides,
        has_tokens: bool,
        published_tables: &mut Vec<NvTableView>,
        delta: &mut SceneDelta,
        patches: &mut [DirtyPatch; 3],
        patch_count: &mut usize,
    ) -> bool {
        let cap = store.capacity();

        // 1. Evict removed nodes FIRST (before live dirty collection) so same-frame slot recycling
        //    never aliases dead generation entries against newly created nodes at the same index.
        if !changes.removed.is_empty() {
            let visual_cached = self.visual.is_cached_for(store);
            for &rid in &changes.removed {
                if store.is_live(rid) {
                    continue;
                }
                self.visual_active.hashes.remove(rid);
                self.synthetic_bits.remove(rid);
                if visual_cached {
                    self.visual.reset_slot_defaults(rid.index());
                }
            }
        }

        // 2. Collect deduplicated live dirty nodes (O(|changes| + |motion|)).
        self.dirty_nodes.clear();
        let epoch = advance_epoch(&mut self.override_stamp, &mut self.override_epoch, cap);
        let push_live = |id: NodeId, stamp: &mut [u32], out: &mut Vec<NodeId>| {
            let idx = id.index();
            if idx < cap && stamp[idx] != epoch && store.is_live(id) {
                stamp[idx] = epoch;
                out.push(id);
            }
        };
        for &id in changes.created.iter().chain(&changes.touched) {
            push_live(id, &mut self.override_stamp, &mut self.dirty_nodes);
        }
        for slot in [Visual::slot(), Transform::slot(), Typography::slot(), Responsive::slot()] {
            if let Some(tc) = changes.table(slot) {
                for &id in tc.nodes.iter().chain(&tc.detached) {
                    push_live(id, &mut self.override_stamp, &mut self.dirty_nodes);
                }
            }
        }
        for &id in self
            .visual_active
            .prev_motion
            .iter()
            .chain(&self.transform_active.prev_motion)
            .chain(&self.typography_active.prev_motion)
            .chain(&overrides.settled_visual)
            .chain(&overrides.settled_transform)
            .chain(&overrides.settled_typography)
        {
            push_live(id, &mut self.override_stamp, &mut self.dirty_nodes);
        }

        let mut any_rect = false;
        let mut motion_mask = 0u8;
        self.visual_active.cur_motion.clear();
        self.transform_active.cur_motion.clear();
        self.typography_active.cur_motion.clear();
        for entry in &overrides.entries {
            if !store.is_live(entry.node) {
                continue;
            }
            push_live(entry.node, &mut self.override_stamp, &mut self.dirty_nodes);
            if entry.has_visual() {
                motion_mask |= MASK_VISUAL;
                self.visual_active.cur_motion.push(entry.node);
            }
            if entry.has_transform() {
                motion_mask |= MASK_TRANSFORM;
                self.transform_active.cur_motion.push(entry.node);
            }
            if entry.has_text_color() {
                motion_mask |= MASK_TYPOGRAPHY;
                self.typography_active.cur_motion.push(entry.node);
            }
            if entry.has_rect() {
                any_rect = true;
            }
        }

        // 3. Compute cascade masks for ONLY `self.dirty_nodes` (O(|dirty|)).
        let cascade = scene.style_cascade();
        self.dirty_flags.clear();
        let mut dirty_cascade_mask = 0u8;
        for &id in &self.dirty_nodes {
            let m = node_cascade_mask(store, cascade, has_tokens, id);
            self.dirty_flags.push(m);
            dirty_cascade_mask |= m;
        }

        // 4. Patch each channel incrementally in O(|dirty|).
        let need_visual = !self.visual_active.is_empty()
            || ((dirty_cascade_mask | motion_mask) & MASK_VISUAL) != 0
            || !overrides.settled_visual.is_empty();
        if need_visual
            && let Some(p) =
                self.apply_visual_incremental(store, cascade, overrides, published_tables, delta)
        {
            patches[*patch_count] = p;
            *patch_count += 1;
        }
        self.visual_active.swap_motion();

        let need_transform = !self.transform_active.is_empty()
            || ((dirty_cascade_mask | motion_mask) & MASK_TRANSFORM) != 0
            || !overrides.settled_transform.is_empty();
        if need_transform
            && let Some(p) = self.apply_sparse_incremental::<Transform>(
                store,
                cascade,
                overrides,
                published_tables,
                delta,
                Channel::Transform,
                MASK_TRANSFORM,
                apply_cascade_transform_row,
                NodePublishOverride::has_transform,
                patch_transform_motion,
            )
        {
            patches[*patch_count] = p;
            *patch_count += 1;
        }
        self.transform_active.swap_motion();

        let need_typography = !self.typography_active.is_empty()
            || ((dirty_cascade_mask | motion_mask) & MASK_TYPOGRAPHY) != 0
            || !overrides.settled_typography.is_empty();
        if need_typography
            && let Some(p) = self.apply_sparse_incremental::<Typography>(
                store,
                cascade,
                overrides,
                published_tables,
                delta,
                Channel::Typography,
                MASK_TYPOGRAPHY,
                apply_cascade_typography_row,
                NodePublishOverride::has_text_color,
                patch_typography_motion,
            )
        {
            patches[*patch_count] = p;
            *patch_count += 1;
        }
        self.typography_active.swap_motion();

        any_rect
    }

    fn apply_visual_incremental(
        &mut self,
        store: &NodeStore,
        cascade: StyleCascade<'_, DynLayoutEngine>,
        overrides: &ScenePublishOverrides,
        published_tables: &mut Vec<NvTableView>,
        delta: &mut SceneDelta,
    ) -> Option<DirtyPatch> {
        let slot = Visual::slot();
        let w = Visual::DESC.words();
        let cap = store.capacity();
        self.changed_scratch.clear();
        self.settled_scratch.clear();

        let was_cached = self.visual.is_cached_for(store);
        if was_cached {
            self.visual.sync_capacity_from_store(store);
        }

        let any_new_override = self.dirty_flags.iter().any(|&m| (m & MASK_VISUAL) != 0)
            || !self.visual_active.cur_motion.is_empty();
        if !was_cached && any_new_override {
            self.visual.seed_from_store(store);
        }

        if self.visual.is_cached_for(store) {
            for i in 0..self.dirty_nodes.len() {
                let id = self.dirty_nodes[i];
                let idx = id.index();
                self.visual.restore_slot_from_store(store, id);
                if (self.dirty_flags[i] & MASK_VISUAL) != 0 {
                    let row = &mut self.visual.rows[idx * w..(idx + 1) * w];
                    apply_cascade_visual_row(cascade, store, id, row);
                }
            }
            let motion_epoch =
                advance_epoch(&mut self.override_stamp, &mut self.override_epoch, cap);
            for entry in &overrides.entries {
                if !entry.has_visual() || !store.is_live(entry.node) || entry.node.index() >= cap {
                    continue;
                }
                let idx = entry.node.index();
                self.override_stamp[idx] = motion_epoch;
                let row = &mut self.visual.rows[idx * w..(idx + 1) * w];
                patch_visual_motion(row, entry);
            }
            for i in 0..self.dirty_nodes.len() {
                let id = self.dirty_nodes[i];
                let idx = id.index();
                let active_now = (self.dirty_flags[i] & MASK_VISUAL) != 0
                    || self.override_stamp[idx] == motion_epoch;
                if active_now {
                    let new_hash = xxh64_words(&self.visual.rows[idx * w..(idx + 1) * w], 0);
                    if self.visual_active.hashes.insert(id, new_hash) != Some(new_hash) {
                        self.changed_scratch.push(id);
                    }
                    self.set_synthetic_bit(id, MASK_VISUAL, !store.has::<Visual>(id));
                } else {
                    self.set_synthetic_bit(id, MASK_VISUAL, false);
                    if self.visual_active.hashes.remove(id).is_some() {
                        self.settled_scratch.push(id);
                    }
                }
            }
        }

        for &id in &overrides.settled_visual {
            if store.is_live(id)
                && !self.visual_active.hashes.contains_key(id)
                && !self.settled_scratch.contains(&id)
            {
                self.settled_scratch.push(id);
            }
        }

        let any_active = !self.visual_active.is_empty();
        if !any_active {
            self.visual.invalidate_cache();
        }
        if !any_active && self.settled_scratch.is_empty() {
            return None;
        }
        for &id in self.changed_scratch.iter().chain(&self.settled_scratch) {
            delta.mark_dirty_node(store, id);
        }

        let mut need_synthetic = false;
        let table_idx = if let Some(i) = find_table_idx(published_tables, slot) {
            i
        } else {
            need_synthetic = true;
            published_tables.push(empty_table_view::<Visual>());
            published_tables.len() - 1
        };
        if any_active {
            self.visual.mode = DenseShadowMode::Active;
            let tv = &mut published_tables[table_idx];
            tv.row_count = self.visual.row_count as u32;
            tv.rows = slab_ptr(&self.visual.rows);
        } else if need_synthetic {
            self.visual.mode = DenseShadowMode::EmptySynthetic;
        }
        Some(self.build_dirty_patch(
            store,
            &published_tables[table_idx],
            table_idx,
            slot,
            Channel::Visual,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_sparse_incremental<T: NvTable>(
        &mut self,
        store: &NodeStore,
        cascade: StyleCascade<'_, DynLayoutEngine>,
        overrides: &ScenePublishOverrides,
        published_tables: &mut Vec<NvTableView>,
        delta: &mut SceneDelta,
        channel: Channel,
        chan_mask: u8,
        apply_cascade: fn(StyleCascade<'_, DynLayoutEngine>, &NodeStore, NodeId, &mut [u32]),
        has_motion: fn(&NodePublishOverride) -> bool,
        apply_motion: fn(&mut [u32], &NodePublishOverride),
    ) -> Option<DirtyPatch> {
        let slot = T::slot();
        let cap = store.capacity();
        self.changed_scratch.clear();
        self.settled_scratch.clear();

        let (has_cur_motion, ext_settled) = match channel {
            Channel::Transform => (
                !self.transform_active.cur_motion.is_empty(),
                overrides.settled_transform.as_slice(),
            ),
            Channel::Typography => (
                !self.typography_active.cur_motion.is_empty(),
                overrides.settled_typography.as_slice(),
            ),
            Channel::Visual => unreachable!(),
        };
        let any_new_override =
            self.dirty_flags.iter().any(|&m| (m & chan_mask) != 0) || has_cur_motion;
        let cached = match channel {
            Channel::Transform => {
                if !self.transform.is_cached_for::<T>(store) && any_new_override {
                    self.transform.seed_from_store::<T>(store);
                }
                self.transform.is_cached_for::<T>(store)
            }
            Channel::Typography => {
                if !self.typography.is_cached_for::<T>(store) && any_new_override {
                    self.typography.seed_from_store::<T>(store);
                }
                self.typography.is_cached_for::<T>(store)
            }
            Channel::Visual => unreachable!(),
        };

        if cached {
            let motion_epoch =
                advance_epoch(&mut self.override_stamp, &mut self.override_epoch, cap);
            for i in 0..self.dirty_nodes.len() {
                let id = self.dirty_nodes[i];
                let shadow = match channel {
                    Channel::Transform => &mut self.transform,
                    Channel::Typography => &mut self.typography,
                    Channel::Visual => unreachable!(),
                };
                shadow.restore_row_from_store::<T>(store, id);
                if (self.dirty_flags[i] & chan_mask) != 0 {
                    let (row, _) = shadow.ensure_row::<T>(id);
                    apply_cascade(cascade, store, id, row);
                }
            }
            for entry in &overrides.entries {
                if !has_motion(entry) || !store.is_live(entry.node) || entry.node.index() >= cap {
                    continue;
                }
                self.override_stamp[entry.node.index()] = motion_epoch;
                let shadow = match channel {
                    Channel::Transform => &mut self.transform,
                    Channel::Typography => &mut self.typography,
                    Channel::Visual => unreachable!(),
                };
                let (row, _) = shadow.ensure_row::<T>(entry.node);
                apply_motion(row, entry);
            }
            for i in 0..self.dirty_nodes.len() {
                let id = self.dirty_nodes[i];
                let idx = id.index();
                let active_now = (self.dirty_flags[i] & chan_mask) != 0
                    || self.override_stamp[idx] == motion_epoch;
                if active_now {
                    let hash = match channel {
                        Channel::Transform => self.transform.row_words::<T>(id),
                        Channel::Typography => self.typography.row_words::<T>(id),
                        Channel::Visual => unreachable!(),
                    }
                    .map(|words| xxh64_words(words, 0));
                    if let Some(new_hash) = hash {
                        let prev = match channel {
                            Channel::Transform => self.transform_active.hashes.insert(id, new_hash),
                            Channel::Typography => {
                                self.typography_active.hashes.insert(id, new_hash)
                            }
                            Channel::Visual => unreachable!(),
                        };
                        if prev != Some(new_hash) {
                            self.changed_scratch.push(id);
                        }
                    }
                    self.set_synthetic_bit(id, chan_mask, !store.has::<T>(id));
                } else {
                    match channel {
                        Channel::Transform => self.transform.remove_synthetic_row::<T>(idx),
                        Channel::Typography => self.typography.remove_synthetic_row::<T>(idx),
                        Channel::Visual => unreachable!(),
                    }
                    self.set_synthetic_bit(id, chan_mask, false);
                    let was_active = match channel {
                        Channel::Transform => self.transform_active.hashes.remove(id).is_some(),
                        Channel::Typography => self.typography_active.hashes.remove(id).is_some(),
                        Channel::Visual => unreachable!(),
                    };
                    if was_active {
                        self.settled_scratch.push(id);
                    }
                }
            }
        }

        for &id in ext_settled {
            let still_active = match channel {
                Channel::Transform => self.transform_active.hashes.contains_key(id),
                Channel::Typography => self.typography_active.hashes.contains_key(id),
                Channel::Visual => unreachable!(),
            };
            if store.is_live(id) && !still_active && !self.settled_scratch.contains(&id) {
                self.settled_scratch.push(id);
            }
        }

        let any_active = match channel {
            Channel::Transform => !self.transform_active.is_empty(),
            Channel::Typography => !self.typography_active.is_empty(),
            Channel::Visual => unreachable!(),
        };
        if !any_active {
            match channel {
                Channel::Transform => self.transform.invalidate_cache(),
                Channel::Typography => self.typography.invalidate_cache(),
                Channel::Visual => unreachable!(),
            }
        }
        if !any_active && self.settled_scratch.is_empty() {
            return None;
        }
        for &id in self.changed_scratch.iter().chain(&self.settled_scratch) {
            if matches!(channel, Channel::Typography) {
                delta.mark_inherited_typography_node(store, id);
            } else {
                delta.mark_dirty_node(store, id);
            }
        }

        let mut need_synthetic = false;
        let table_idx = if let Some(i) = find_table_idx(published_tables, slot) {
            i
        } else {
            need_synthetic = true;
            published_tables.push(empty_table_view::<T>());
            published_tables.len() - 1
        };
        let shadow = match channel {
            Channel::Transform => &mut self.transform,
            Channel::Typography => &mut self.typography,
            Channel::Visual => unreachable!(),
        };
        if !any_active && need_synthetic {
            shadow.seed_from_store::<T>(store);
            shadow.invalidate_cache();
        }
        if any_active || need_synthetic {
            shadow.active = true;
            shadow.write_into_view::<T>(&mut published_tables[table_idx]);
        }
        Some(self.build_dirty_patch(store, &published_tables[table_idx], table_idx, slot, channel))
    }
}
