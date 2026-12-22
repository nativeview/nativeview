//! Full cascade/token rebuild path for [`PublishOverrideBuffers`] (initial frame, palette/theme
//! switch, responsive/interaction epoch bump, scoped reparenting, or sparse table attach/remove).

use nativeview_abi::table::NvTableView;
use nativeview_abi::{slab_ptr, xxh64_words, NodeId};
use nativeview_engine::{NodePublishOverride, ScenePublishOverrides};
use nativeview_layout::{DynLayoutEngine, LaidOutScene, StyleCascade};
use nativeview_store::{NodeStore, NvTable};
use nativeview_tables::tables::{Transform, Typography, Visual};

use super::{Channel, DirtyPatch, PublishOverrideBuffers};
use crate::delta::SceneDelta;
use crate::publish::cascade::{
    apply_cascade_transform_row, apply_cascade_typography_row, apply_cascade_visual_row,
    collect_cascade_nodes, patch_transform_motion, patch_typography_motion, patch_visual_motion,
    MASK_TRANSFORM, MASK_TYPOGRAPHY, MASK_VISUAL,
};
use crate::publish::override_resources::OverrideResources;
use crate::publish::shadow::{
    empty_table_view, find_table_idx, DenseShadowMode,
};

impl PublishOverrideBuffers {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn apply_full(
        &mut self,
        store: &NodeStore,
        scene: &LaidOutScene<DynLayoutEngine>,
        resp_owners: &[NodeId],
        overrides: &ScenePublishOverrides,
        override_resources: &mut OverrideResources,
        published_tables: &mut Vec<NvTableView>,
        delta: &mut SceneDelta,
        patches: &mut [DirtyPatch; 3],
        patch_count: &mut usize,
    ) -> bool {
        self.synthetic_bits.clear();
        self.visual_active.cur_motion.clear();
        self.transform_active.cur_motion.clear();
        self.typography_active.cur_motion.clear();
        override_resources.clear_all_cascade();

        let cascade_mask = collect_cascade_nodes(
            store,
            scene,
            resp_owners,
            &mut self.override_stamp,
            &mut self.candidates,
            &mut self.cascade_nodes,
        );
        let mut motion_mask = 0u8;
        let mut any_rect = false;
        for entry in &overrides.entries {
            if !store.is_live(entry.node) {
                continue;
            }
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
        let active_mask = cascade_mask | motion_mask;
        if active_mask == 0
            && !any_rect
            && !self.has_prev_overrides()
            && overrides.settled_visual.is_empty()
            && overrides.settled_transform.is_empty()
            && overrides.settled_typography.is_empty()
            && overrides.settled_rect.is_empty()
        {
            self.visual.invalidate_cache();
            self.transform.invalidate_cache();
            self.typography.invalidate_cache();
            self.visual_active.swap_motion();
            self.transform_active.swap_motion();
            self.typography_active.swap_motion();
            return false;
        }

        let any_visual = (active_mask & MASK_VISUAL) != 0;
        if (any_visual || !self.visual_active.is_empty() || !overrides.settled_visual.is_empty())
            && let Some(p) = self.apply_visual_full(
                store,
                scene,
                overrides,
                override_resources,
                published_tables,
                delta,
                any_visual,
            )
        {
            patches[*patch_count] = p;
            *patch_count += 1;
        } else {
            self.visual.invalidate_cache();
        }
        self.visual_active.swap_motion();

        let any_transform = (active_mask & MASK_TRANSFORM) != 0;
        if (any_transform
            || !self.transform_active.is_empty()
            || !overrides.settled_transform.is_empty())
            && let Some(p) = self.apply_sparse_full::<Transform>(
                store,
                scene,
                overrides,
                published_tables,
                delta,
                any_transform,
                Channel::Transform,
                MASK_TRANSFORM,
                apply_cascade_transform_row,
                NodePublishOverride::has_transform,
                patch_transform_motion,
            )
        {
            patches[*patch_count] = p;
            *patch_count += 1;
        } else {
            self.transform.invalidate_cache();
        }
        self.transform_active.swap_motion();

        let any_typography = (active_mask & MASK_TYPOGRAPHY) != 0;
        if (any_typography
            || !self.typography_active.is_empty()
            || !overrides.settled_typography.is_empty())
            && let Some(p) = self.apply_sparse_full::<Typography>(
                store,
                scene,
                overrides,
                published_tables,
                delta,
                any_typography,
                Channel::Typography,
                MASK_TYPOGRAPHY,
                apply_cascade_typography_row,
                NodePublishOverride::has_text_color,
                patch_typography_motion,
            )
        {
            patches[*patch_count] = p;
            *patch_count += 1;
        } else {
            self.typography.invalidate_cache();
        }
        self.typography_active.swap_motion();

        any_rect
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_visual_full(
        &mut self,
        store: &NodeStore,
        scene: &LaidOutScene<DynLayoutEngine>,
        overrides: &ScenePublishOverrides,
        override_resources: &mut OverrideResources,
        published_tables: &mut Vec<NvTableView>,
        delta: &mut SceneDelta,
        any_active: bool,
    ) -> Option<DirtyPatch> {
        let slot = Visual::slot();
        let w = Visual::DESC.words();
        let cap = store.capacity();
        self.cur_scratch.clear();

        if any_active {
            self.visual.seed_from_store(store);
            let epoch = self.override_stamp.advance(cap);
            self.active_scratch.clear();
            let cascade = scene.style_cascade();

            for i in 0..self.cascade_nodes.len() {
                let (id, mask) = self.cascade_nodes[i];
                if (mask & MASK_VISUAL) == 0 || id.index() >= cap {
                    continue;
                }
                let idx = id.index();
                let need_init = !store.has::<Visual>(id);
                if need_init {
                    self.set_synthetic_bit(id, MASK_VISUAL, true);
                }
                self.override_stamp[idx] = epoch;
                self.active_scratch.push(id);
                let row = &mut self.visual.rows[idx * w..(idx + 1) * w];
                if need_init {
                    row.copy_from_slice(Visual::DESC.defaults);
                }
                apply_cascade_visual_row(cascade, store, id, row, override_resources);
            }

            for entry in &overrides.entries {
                if !entry.has_visual() || !store.is_live(entry.node) || entry.node.index() >= cap {
                    continue;
                }
                let idx = entry.node.index();
                let first_touch = self.override_stamp[idx] != epoch;
                let need_init = first_touch && !store.has::<Visual>(entry.node);
                if need_init {
                    self.set_synthetic_bit(entry.node, MASK_VISUAL, true);
                }
                if first_touch {
                    self.override_stamp[idx] = epoch;
                    self.active_scratch.push(entry.node);
                }
                let row = &mut self.visual.rows[idx * w..(idx + 1) * w];
                if need_init {
                    row.copy_from_slice(Visual::DESC.defaults);
                }
                patch_visual_motion(row, entry);
            }

            for &id in &self.active_scratch {
                let idx = id.index();
                self.cur_scratch
                    .push((id, xxh64_words(&self.visual.rows[idx * w..(idx + 1) * w], 0)));
            }
        } else {
            self.visual.invalidate_cache();
        }

        self.visual_active.replace_full(
            store,
            &self.cur_scratch,
            &overrides.settled_visual,
            &mut self.override_stamp,
            &mut self.changed_scratch,
            &mut self.settled_scratch,
        );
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
    fn apply_sparse_full<T: NvTable>(
        &mut self,
        store: &NodeStore,
        scene: &LaidOutScene<DynLayoutEngine>,
        overrides: &ScenePublishOverrides,
        published_tables: &mut Vec<NvTableView>,
        delta: &mut SceneDelta,
        any_active: bool,
        channel: Channel,
        chan_mask: u8,
        apply_cascade: fn(StyleCascade<'_, DynLayoutEngine>, &NodeStore, NodeId, &mut [u32]),
        has_motion: fn(&NodePublishOverride) -> bool,
        apply_motion: fn(&mut [u32], &NodePublishOverride),
    ) -> Option<DirtyPatch> {
        let slot = T::slot();
        let cap = store.capacity();
        self.cur_scratch.clear();

        if any_active {
            match channel {
                Channel::Transform => self.transform.seed_from_store::<T>(store),
                Channel::Typography => self.typography.seed_from_store::<T>(store),
                Channel::Visual => unreachable!(),
            }
            let epoch = self.override_stamp.advance(cap);
            self.active_scratch.clear();
            let cascade = scene.style_cascade();

            for i in 0..self.cascade_nodes.len() {
                let (id, mask) = self.cascade_nodes[i];
                if (mask & chan_mask) == 0 {
                    continue;
                }
                let inserted = {
                    let shadow = match channel {
                        Channel::Transform => &mut self.transform,
                        Channel::Typography => &mut self.typography,
                        Channel::Visual => unreachable!(),
                    };
                    let (row, ins) = shadow.ensure_row::<T>(id);
                    apply_cascade(cascade, store, id, row);
                    ins
                };
                if inserted || !store.has::<T>(id) {
                    self.set_synthetic_bit(id, chan_mask, true);
                }
                self.override_stamp[id.index()] = epoch;
                self.active_scratch.push(id);
            }

            for entry in &overrides.entries {
                if !has_motion(entry) || !store.is_live(entry.node) {
                    continue;
                }
                let inserted = {
                    let shadow = match channel {
                        Channel::Transform => &mut self.transform,
                        Channel::Typography => &mut self.typography,
                        Channel::Visual => unreachable!(),
                    };
                    let (row, ins) = shadow.ensure_row::<T>(entry.node);
                    apply_motion(row, entry);
                    ins
                };
                let idx = entry.node.index();
                if self.override_stamp[idx] != epoch {
                    if inserted || !store.has::<T>(entry.node) {
                        self.set_synthetic_bit(entry.node, chan_mask, true);
                    }
                    self.override_stamp[idx] = epoch;
                    self.active_scratch.push(entry.node);
                }
            }

            let shadow = match channel {
                Channel::Transform => &self.transform,
                Channel::Typography => &self.typography,
                Channel::Visual => unreachable!(),
            };
            for &id in &self.active_scratch {
                if let Some(words) = shadow.row_words::<T>(id) {
                    self.cur_scratch.push((id, xxh64_words(words, 0)));
                }
            }
        } else {
            match channel {
                Channel::Transform => self.transform.invalidate_cache(),
                Channel::Typography => self.typography.invalidate_cache(),
                Channel::Visual => unreachable!(),
            }
        }

        let (active_map, ext_settled) = match channel {
            Channel::Transform => (
                &mut self.transform_active,
                overrides.settled_transform.as_slice(),
            ),
            Channel::Typography => (
                &mut self.typography_active,
                overrides.settled_typography.as_slice(),
            ),
            Channel::Visual => unreachable!(),
        };
        active_map.replace_full(
            store,
            &self.cur_scratch,
            ext_settled,
            &mut self.override_stamp,
            &mut self.changed_scratch,
            &mut self.settled_scratch,
        );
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
