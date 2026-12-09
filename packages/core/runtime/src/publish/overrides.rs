//! Zero-allocation publish-time shadow overlays folding both [`StyleCascade`]
//! (`@media` / `@container` / `StateRules`, `[INV:single-style-cascade]`) and
//! [`ScenePublishOverrides`] (motion `FrameTickHook`s) into published `NvSceneView`
//! `Visual`, `Transform`, and `Typography` slabs without mutating `NodeStore` or bumping the ABI.
//!
//! - **Zero-cost fast path**: when `Responsive` and `Interaction` have 0 owners, no motion
//!   overrides are present, and no previous overrides exist, publishing is one predicted branch
//!   returning raw `NodeStore` pointers with zero copies and zero allocations.
//! - **Precedence**: `base -> @media -> @container -> StateRules -> FrameTickHook motion`. When
//!   motion settles while a cascade rule remains active, the node cleanly settles back to the
//!   cascaded value rather than raw base store.
//! - **Zero-churn steady-state dirty tracking**: per-channel `(NodeId, xxh64)` shadow-row hashes
//!   ensure nodes that remain overridden with identical final row words stay patched in the shadow
//!   slab without spuriously re-entering `SceneDelta::dirty` or `NvTableView::dirty_owners`.

use nativeview_abi::table::NvTableView;
use nativeview_abi::{slab_ptr, xxh64_words, NodeId, NvLayoutRect, NvNodeRow};
use nativeview_engine::{LayoutRect, NodePublishOverride, ScenePublishOverrides};
use nativeview_layout::{DynLayoutEngine, LaidOutScene, StyleCascade};
use nativeview_store::{NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::{Interaction, Responsive, Transform, Typography, Visual};

use super::cascade::{
    apply_cascade_transform_row, apply_cascade_typography_row, apply_cascade_visual_row,
    collect_cascade_nodes, patch_transform_motion, patch_typography_motion, patch_visual_motion,
    MASK_TRANSFORM, MASK_TYPOGRAPHY, MASK_VISUAL,
};
use super::rect_shadow::RectShadow;
use super::shadow::{
    advance_epoch, diff_channel, empty_table_view, find_table_idx, sort_and_dedup_tail,
    DenseShadowMode, DenseVisualShadow, SparseTableShadow,
};
use crate::delta::SceneDelta;

#[derive(Clone, Copy)]
enum Channel {
    Visual,
    Transform,
    Typography,
}

/// Reusable grow-only publish-time override buffers owned by `SurfaceState`.
#[derive(Default)]
pub(crate) struct PublishOverrideBuffers {
    rows_active: bool,
    rows_key: (u64, u64),
    rows: Vec<NvNodeRow>,
    rows_dirty_indices: Vec<usize>,
    visual: DenseVisualShadow,
    transform: SparseTableShadow,
    typography: SparseTableShadow,
    rects: RectShadow,
    dirty_buf: Vec<NodeId>,
    override_stamp: Vec<u32>,
    override_epoch: u32,
    prev_visual: Vec<(NodeId, u64)>,
    prev_transform: Vec<(NodeId, u64)>,
    prev_typography: Vec<(NodeId, u64)>,
    cur_scratch: Vec<(NodeId, u64)>,
    candidates: Vec<NodeId>,
    cascade_nodes: Vec<(NodeId, u8)>,
    active_scratch: Vec<NodeId>,
    changed_scratch: Vec<NodeId>,
    settled_scratch: Vec<NodeId>,
}

/// Deferred pointer patch into `published_tables[table_idx]` applied once `dirty_buf` stops growing.
#[derive(Clone, Copy)]
struct DirtyPatch {
    table_idx: usize,
    dirty_start: usize,
    dirty_len: usize,
    detached_start: usize,
    detached_len: usize,
}

impl PublishOverrideBuffers {
    /// Clears published-view pointer bindings while preserving warm shadow caches across frames.
    #[inline]
    pub(crate) fn clear_published(&mut self) {
        self.rows_active = false;
        self.visual.clear_published();
        self.transform.clear_published();
        self.typography.clear_published();
        self.rects.clear_published();
        self.dirty_buf.clear();
    }

    /// Discards all cached shadow snapshots (scene epoch reset or store replacement).
    #[inline]
    pub(crate) fn reset_cache(&mut self) {
        self.clear_published();
        self.rows_key = (0, 0);
        self.rows.clear();
        self.rows_dirty_indices.clear();
        self.visual.reset_cache();
        self.transform.reset_cache();
        self.typography.reset_cache();
        self.rects.reset_cache();
        self.prev_visual.clear();
        self.prev_transform.clear();
        self.prev_typography.clear();
        self.cur_scratch.clear();
    }

    #[inline]
    pub(crate) fn has_prev_overrides(&self) -> bool {
        !self.prev_visual.is_empty()
            || !self.prev_transform.is_empty()
            || !self.prev_typography.is_empty()
            || self.rects.has_prev()
    }

    #[inline]
    pub(crate) fn dirty_buf(&self) -> &[NodeId] {
        &self.dirty_buf
    }

    #[inline]
    pub(crate) fn matches_rows(&self, ptr: *const NvNodeRow, cap: u32) -> bool {
        self.rows_active && cap as usize == self.rows.len() && ptr == slab_ptr(&self.rows)
    }

    #[inline]
    pub(crate) fn matches_rects(&self, ptr: *const NvLayoutRect, cap: u32) -> bool {
        self.rects.matches_rects(ptr, cap)
    }

    #[inline]
    pub(crate) fn rects_active(&self) -> bool {
        self.rects.is_active()
    }

    #[inline]
    pub(crate) fn resolve_rect(&self, id: NodeId, base: Option<LayoutRect>) -> Option<LayoutRect> {
        self.rects.resolve_rect(id, base)
    }

    /// Returns `Some(matches)` when `tv` points at one of our active shadow tables, or `None` if
    /// `tv` is an unshadowed `NodeStore` table.
    pub(crate) fn matches_table(&self, tv: &NvTableView) -> Option<bool> {
        if tv.slot == Visual::slot().0 as u32
            && let Some(ok) = self.visual.matches_view(tv)
        {
            return Some(ok);
        }
        if self.transform.active && tv.slot == Transform::slot().0 as u32 {
            return Some(self.transform.matches_view(tv));
        }
        if self.typography.active && tv.slot == Typography::slot().0 as u32 {
            return Some(self.typography.matches_view(tv));
        }
        None
    }

    fn set_node_table_bit(&mut self, store: &NodeStore, node_idx: usize, slot: TableSlot) {
        if !self.rows_active {
            let src = store.node_rows();
            // SAFETY: `NodeRow` and `NvNodeRow` are layout-locked bit-for-bit equal.
            let src_nv = unsafe {
                core::slice::from_raw_parts(src.as_ptr().cast::<NvNodeRow>(), src.len())
            };
            let key = (store.instance_id(), store.commit_epoch());
            if self.rows_key == key && key.0 != 0 && self.rows.len() == src_nv.len() {
                for prev_idx in self.rows_dirty_indices.drain(..) {
                    self.rows[prev_idx] = src_nv[prev_idx];
                }
            } else {
                self.rows.clear();
                self.rows.extend_from_slice(src_nv);
                self.rows_dirty_indices.clear();
                self.rows_key = key;
            }
            self.rows_active = true;
        }
        if let Some(row) = self.rows.get_mut(node_idx) {
            let s = slot.0 as usize;
            row.table_set[s >> 5] |= 1u32 << (s & 31);
            self.rows_dirty_indices.push(node_idx);
        }
    }

    /// Applies `StyleCascade` overrides first and motion `overrides` on top onto `published_tables`
    /// and `delta`, returning `(published_rows_ptr, published_rects_ptr)` (raw `NodeStore` /
    /// `SceneDelta` pointers unless a synthetic table row or rect override is active).
    pub(crate) fn apply(
        &mut self,
        store: &NodeStore,
        scene: &LaidOutScene<DynLayoutEngine>,
        overrides: &ScenePublishOverrides,
        published_tables: &mut Vec<NvTableView>,
        delta: &mut SceneDelta,
    ) -> (*const NvNodeRow, *const NvLayoutRect) {
        let raw_rows = slab_ptr(store.node_rows()).cast::<NvNodeRow>();
        let raw_rects = slab_ptr(&delta.rects);
        self.clear_published();

        let resp_owners = store.row_owners::<Responsive>();
        let inter_owners = store.row_owners::<Interaction>();
        let has_tokens = store.tokens().has_any_palette() && store.tokens().has_bindings();
        if resp_owners.is_empty()
            && inter_owners.is_empty()
            && !has_tokens
            && overrides.is_empty()
            && !self.has_prev_overrides()
        {
            return (raw_rows, raw_rects);
        }

        let cascade_mask = collect_cascade_nodes(
            store,
            scene,
            resp_owners,
            inter_owners,
            &mut self.override_stamp,
            &mut self.override_epoch,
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
            }
            if entry.has_transform() {
                motion_mask |= MASK_TRANSFORM;
            }
            if entry.has_text_color() {
                motion_mask |= MASK_TYPOGRAPHY;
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
            return (raw_rows, raw_rects);
        }

        let mut patches = [DirtyPatch { table_idx: 0, dirty_start: 0, dirty_len: 0, detached_start: 0, detached_len: 0 }; 3];
        let mut patch_count = 0usize;

        let any_visual = (active_mask & MASK_VISUAL) != 0;
        if (any_visual || !self.prev_visual.is_empty() || !overrides.settled_visual.is_empty())
            && let Some(p) =
                self.apply_visual(store, scene, overrides, published_tables, delta, any_visual)
        {
            patches[patch_count] = p;
            patch_count += 1;
        }

        let any_transform = (active_mask & MASK_TRANSFORM) != 0;
        if (any_transform
            || !self.prev_transform.is_empty()
            || !overrides.settled_transform.is_empty())
            && let Some(p) = self.apply_sparse::<Transform>(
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
            patches[patch_count] = p;
            patch_count += 1;
        }

        let any_typography = (active_mask & MASK_TYPOGRAPHY) != 0;
        if (any_typography
            || !self.prev_typography.is_empty()
            || !overrides.settled_typography.is_empty())
            && let Some(p) = self.apply_sparse::<Typography>(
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
            patches[patch_count] = p;
            patch_count += 1;
        }

        for p in &patches[..patch_count] {
            let tv = &mut published_tables[p.table_idx];
            tv.dirty_count = p.dirty_len as u32;
            tv.dirty_owners = slab_ptr(&self.dirty_buf[p.dirty_start..p.dirty_start + p.dirty_len]);
            tv.detached_count = p.detached_len as u32;
            tv.detached_owners =
                slab_ptr(&self.dirty_buf[p.detached_start..p.detached_start + p.detached_len]);
        }

        let published_rects_ptr = self.rects.apply(
            store, scene, overrides, delta, any_rect,
            &mut self.override_stamp, &mut self.override_epoch,
            &mut self.active_scratch, &mut self.cur_scratch,
            &mut self.changed_scratch, &mut self.settled_scratch,
        );
        (if self.rows_active { slab_ptr(&self.rows) } else { raw_rows }, published_rects_ptr)
    }

    fn apply_visual(
        &mut self,
        store: &NodeStore,
        scene: &LaidOutScene<DynLayoutEngine>,
        overrides: &ScenePublishOverrides,
        published_tables: &mut Vec<NvTableView>,
        delta: &mut SceneDelta,
        any_active: bool,
    ) -> Option<DirtyPatch> {
        let slot = Visual::slot();
        let w = Visual::DESC.words();
        let cap = store.capacity();
        self.cur_scratch.clear();

        if any_active {
            self.visual.prepare_from_store(store);
            let epoch = advance_epoch(&mut self.override_stamp, &mut self.override_epoch, cap);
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
                    self.set_node_table_bit(store, idx, slot);
                }
                self.override_stamp[idx] = epoch;
                self.visual.dirty_indices.push(idx);
                self.active_scratch.push(id);
                let row = &mut self.visual.rows[idx * w..(idx + 1) * w];
                if need_init {
                    row.copy_from_slice(Visual::DESC.defaults);
                }
                apply_cascade_visual_row(cascade, store, id, row);
            }

            for entry in &overrides.entries {
                if !entry.has_visual() || !store.is_live(entry.node) || entry.node.index() >= cap {
                    continue;
                }
                let idx = entry.node.index();
                let first_touch = self.override_stamp[idx] != epoch;
                let need_init = first_touch && !store.has::<Visual>(entry.node);
                if need_init {
                    self.set_node_table_bit(store, idx, slot);
                }
                if first_touch {
                    self.override_stamp[idx] = epoch;
                    self.visual.dirty_indices.push(idx);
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
        }

        diff_channel(
            store,
            &mut self.prev_visual,
            &mut self.cur_scratch,
            &overrides.settled_visual,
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
        Some(self.build_dirty_patch(store, &published_tables[table_idx], table_idx, slot, Channel::Visual))
    }

    #[allow(clippy::too_many_arguments)]
    fn apply_sparse<T: NvTable>(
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
                Channel::Transform => self.transform.prepare_from_store::<T>(store),
                Channel::Typography => self.typography.prepare_from_store::<T>(store),
                Channel::Visual => unreachable!(),
            }
            let epoch = advance_epoch(&mut self.override_stamp, &mut self.override_epoch, cap);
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
                    self.set_node_table_bit(store, id.index(), slot);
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
                        self.set_node_table_bit(store, idx, slot);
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
        }

        let (prev, ext_settled) = match channel {
            Channel::Transform => (&mut self.prev_transform, overrides.settled_transform.as_slice()),
            Channel::Typography => (&mut self.prev_typography, overrides.settled_typography.as_slice()),
            Channel::Visual => unreachable!(),
        };
        diff_channel(
            store,
            prev,
            &mut self.cur_scratch,
            ext_settled,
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
            shadow.prepare_from_store::<T>(store);
        }
        if any_active || need_synthetic {
            shadow.write_into_view::<T>(&mut published_tables[table_idx]);
        }
        Some(self.build_dirty_patch(store, &published_tables[table_idx], table_idx, slot, channel))
    }

    fn build_dirty_patch(
        &mut self,
        store: &NodeStore,
        tv: &NvTableView,
        table_idx: usize,
        slot: TableSlot,
        channel: Channel,
    ) -> DirtyPatch {
        let cap = store.capacity();
        let active = match channel {
            Channel::Visual => &self.prev_visual,
            Channel::Transform => &self.prev_transform,
            Channel::Typography => &self.prev_typography,
        };
        let epoch = advance_epoch(&mut self.override_stamp, &mut self.override_epoch, cap);
        for &(id, _) in active {
            let idx = id.index();
            if idx < self.override_stamp.len() {
                self.override_stamp[idx] = epoch;
            }
        }

        let dirty_start = self.dirty_buf.len();
        if tv.dirty_count > 0 && !tv.dirty_owners.is_null() {
            // SAFETY: `tv.dirty_owners` borrows `SurfaceState::published_dirty_buf` for `dirty_count`.
            let existing =
                unsafe { core::slice::from_raw_parts(tv.dirty_owners, tv.dirty_count as usize) };
            self.dirty_buf.extend_from_slice(existing);
        }
        for &id in &self.changed_scratch {
            if store.is_live(id) {
                self.dirty_buf.push(id);
            }
        }
        for &id in &self.settled_scratch {
            if store.is_live(id) && store.has_slot(id, slot) {
                self.dirty_buf.push(id);
            }
        }
        let dirty_len = sort_and_dedup_tail(&mut self.dirty_buf, dirty_start);

        let detached_start = self.dirty_buf.len();
        if tv.detached_count > 0 && !tv.detached_owners.is_null() {
            // SAFETY: `tv.detached_owners` borrows `SurfaceState::published_dirty_buf` for `detached_count`.
            let existing = unsafe {
                core::slice::from_raw_parts(tv.detached_owners, tv.detached_count as usize)
            };
            for &id in existing {
                let idx = id.index();
                let overridden = store.is_live(id)
                    && idx < self.override_stamp.len()
                    && self.override_stamp[idx] == epoch;
                if !overridden {
                    self.dirty_buf.push(id);
                }
            }
        }
        for &id in &self.settled_scratch {
            if store.is_live(id) && !store.has_slot(id, slot) {
                let idx = id.index();
                let overridden =
                    idx < self.override_stamp.len() && self.override_stamp[idx] == epoch;
                if !overridden {
                    self.dirty_buf.push(id);
                }
            }
        }
        let detached_len = sort_and_dedup_tail(&mut self.dirty_buf, detached_start);

        DirtyPatch { table_idx, dirty_start, dirty_len, detached_start, detached_len }
    }
}
