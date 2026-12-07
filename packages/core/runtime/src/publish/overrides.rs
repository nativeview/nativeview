//! Zero-allocation publish-time shadow overlays patching [`ScenePublishOverrides`] into published
//! `NvSceneView` `Visual`, `Transform`, and `Typography` slabs without mutating `NodeStore`.
//!
//! When no `FrameTickHook` publishes overrides (`overrides.is_empty()`), this module is a single
//! predicted branch and `NvSceneView` borrows `NodeStore` slabs directly with zero copies. When
//! overrides stay active across frames without `NodeStore` mutations (same `(instance_id,
//! commit_epoch)`), shadow slabs restore only the previously patched slots in O(active) instead of
//! copying the full table.

use nativeview_abi::table::NvTableView;
use nativeview_abi::{slab_ptr, NodeId, NvNodeRow};
use nativeview_engine::{
    NodePublishOverride, ScenePublishOverrides, OVERRIDE_BACKGROUND, OVERRIDE_BORDER_COLOR,
    OVERRIDE_BORDER_RADIUS, OVERRIDE_OPACITY,
};
use nativeview_store::{NodeStore, NvTable, Rgba, TableSlot};
use nativeview_tables::tables::{Transform, Typography, Visual};

use super::shadow::{
    empty_table_view, patch_row_prop, reconcile_channel, sort_and_dedup_tail, SparseTableShadow,
};
use crate::delta::SceneDelta;

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum DenseShadowMode {
    #[default]
    Inactive,
    /// Synthetic empty `Visual` table published only to emit `detached_owners` on settle.
    EmptySynthetic,
    Active,
}

/// Reusable grow-only publish-time override buffers owned by `SurfaceState`.
#[derive(Default)]
pub(crate) struct PublishOverrideBuffers {
    rows_active: bool,
    rows_key: (u64, u64),
    rows: Vec<NvNodeRow>,
    rows_dirty_indices: Vec<usize>,
    visual_mode: DenseShadowMode,
    visual_key: (u64, u64),
    visual_rows: Vec<u32>,
    visual_row_count: usize,
    visual_dirty_indices: Vec<usize>,
    transform: SparseTableShadow,
    typography: SparseTableShadow,
    /// Merged `dirty_owners` / `detached_owners` slices for tables touched by publish overrides.
    dirty_buf: Vec<NodeId>,
    /// Epoch-stamped node slot membership set for O(1) active-override lookup in `build_dirty_patch`.
    override_stamp: Vec<u32>,
    override_epoch: u32,
    /// Previously published overridden nodes per channel, used to synthesize settle/dirty entries
    /// if a hook is removed mid-animation or drops an override without emitting `settled_*`.
    prev_visual_nodes: Vec<NodeId>,
    prev_transform_nodes: Vec<NodeId>,
    prev_typography_nodes: Vec<NodeId>,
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
        self.visual_mode = DenseShadowMode::Inactive;
        self.transform.clear_published();
        self.typography.clear_published();
        self.dirty_buf.clear();
    }

    /// Discards all cached shadow snapshots (scene epoch reset or store replacement).
    #[inline]
    pub(crate) fn reset_cache(&mut self) {
        self.clear_published();
        self.rows_key = (0, 0);
        self.rows.clear();
        self.rows_dirty_indices.clear();
        self.visual_key = (0, 0);
        self.visual_rows.clear();
        self.visual_row_count = 0;
        self.visual_dirty_indices.clear();
        self.transform.reset_cache();
        self.typography.reset_cache();
        self.prev_visual_nodes.clear();
        self.prev_transform_nodes.clear();
        self.prev_typography_nodes.clear();
    }

    #[inline]
    pub(crate) fn has_prev_overrides(&self) -> bool {
        !self.prev_visual_nodes.is_empty()
            || !self.prev_transform_nodes.is_empty()
            || !self.prev_typography_nodes.is_empty()
    }

    /// Synthesizes `settled_*` entries for any node whose override disappeared since the previous
    /// published frame (e.g. a tick hook removed mid-animation), then updates `prev_*_nodes`
    /// in place (0-alloc once warm).
    pub(crate) fn reconcile_orphaned_overrides(
        &mut self,
        store: &NodeStore,
        overrides: &mut ScenePublishOverrides,
    ) {
        if overrides.entries.is_empty() && !self.has_prev_overrides() {
            return;
        }
        let cap = store.node_rows().len();
        if self.override_stamp.len() < cap {
            self.override_stamp.resize(cap, 0);
        }
        reconcile_channel(
            store,
            &overrides.entries,
            NodePublishOverride::has_visual,
            &mut overrides.settled_visual,
            &mut self.prev_visual_nodes,
            &mut self.override_stamp,
            &mut self.override_epoch,
        );
        reconcile_channel(
            store,
            &overrides.entries,
            NodePublishOverride::has_transform,
            &mut overrides.settled_transform,
            &mut self.prev_transform_nodes,
            &mut self.override_stamp,
            &mut self.override_epoch,
        );
        reconcile_channel(
            store,
            &overrides.entries,
            NodePublishOverride::has_text_color,
            &mut overrides.settled_typography,
            &mut self.prev_typography_nodes,
            &mut self.override_stamp,
            &mut self.override_epoch,
        );
    }

    #[inline]
    pub(crate) fn dirty_buf(&self) -> &[NodeId] {
        &self.dirty_buf
    }

    #[inline]
    pub(crate) fn matches_rows(&self, ptr: *const NvNodeRow, cap: u32) -> bool {
        self.rows_active && cap as usize == self.rows.len() && ptr == slab_ptr(&self.rows)
    }

    /// Returns `Some(matches)` when `tv` points at one of our active shadow tables, or `None` if
    /// `tv` is an unshadowed `NodeStore` table.
    pub(crate) fn matches_table(&self, tv: &NvTableView) -> Option<bool> {
        if tv.slot == Visual::slot().0 as u32 {
            match self.visual_mode {
                DenseShadowMode::Inactive => {}
                DenseShadowMode::EmptySynthetic => {
                    return Some(
                        tv.row_count == 0
                            && tv.rows.is_null()
                            && tv.owners.is_null()
                            && tv.row_index_dir_len == 0
                            && tv.row_index_dir.is_null()
                            && tv.row_index_page_count == 0
                            && tv.row_index_pages.is_null(),
                    );
                }
                DenseShadowMode::Active => {
                    return Some(
                        tv.row_count as usize == self.visual_row_count
                            && tv.rows == slab_ptr(&self.visual_rows)
                            && tv.owners.is_null()
                            && tv.row_index_dir_len == 0
                            && tv.row_index_dir.is_null()
                            && tv.row_index_page_count == 0
                            && tv.row_index_pages.is_null(),
                    );
                }
            }
        }
        if self.transform.active && tv.slot == Transform::slot().0 as u32 {
            return Some(self.transform.matches_view(tv));
        }
        if self.typography.active && tv.slot == Typography::slot().0 as u32 {
            return Some(self.typography.matches_view(tv));
        }
        None
    }

    /// Ensures `self.rows` mirrors `store.node_rows()` (O(prev_synthetic) restore when the store
    /// key matches) and sets `slot`'s bit in `table_set` for `node_idx`.
    fn set_node_table_bit(&mut self, store: &NodeStore, node_idx: usize, slot: TableSlot) {
        if !self.rows_active {
            let src = store.node_rows();
            // SAFETY: `NodeRow` and `NvNodeRow` are compile-time layout-locked bit-for-bit equal
            // in `crate::state` and `nativeview_store::node_row`.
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

    /// Applies `overrides` onto `published_tables` and `delta`, returning the published `rows`
    /// pointer (raw `store.node_rows()` unless a synthetic table row needed a `table_set` bit).
    pub(crate) fn apply(
        &mut self,
        store: &NodeStore,
        overrides: &ScenePublishOverrides,
        published_tables: &mut Vec<NvTableView>,
        delta: &mut SceneDelta,
    ) -> *const NvNodeRow {
        let raw_rows = slab_ptr(store.node_rows()).cast::<NvNodeRow>();
        self.clear_published();
        if overrides.is_empty() {
            return raw_rows;
        }

        // 1. Mark all active and newly-settled nodes dirty in `SceneDelta` (promoting any node
        //    previously stamped `moved` into `dirty` while keeping the sets disjoint).
        let mut any_visual = false;
        let mut any_transform = false;
        let mut any_typography = false;
        for entry in &overrides.entries {
            if !store.is_live(entry.node) {
                continue;
            }
            if entry.has_visual() {
                any_visual = true;
                delta.mark_dirty_node(store, entry.node);
            }
            if entry.has_transform() {
                any_transform = true;
                delta.mark_dirty_node(store, entry.node);
            }
            if entry.has_text_color() {
                any_typography = true;
                delta.mark_inherited_typography_node(store, entry.node);
            }
        }
        for &id in &overrides.settled_visual {
            delta.mark_dirty_node(store, id);
        }
        for &id in &overrides.settled_transform {
            delta.mark_dirty_node(store, id);
        }
        for &id in &overrides.settled_typography {
            delta.mark_inherited_typography_node(store, id);
        }

        let mut patches = [DirtyPatch {
            table_idx: 0,
            dirty_start: 0,
            dirty_len: 0,
            detached_start: 0,
            detached_len: 0,
        }; 3];
        let mut patch_count = 0usize;

        // 2. Patch `Visual` (dense table).
        if (any_visual || !overrides.settled_visual.is_empty())
            && let Some(p) = self.apply_visual(store, overrides, published_tables, any_visual)
        {
            patches[patch_count] = p;
            patch_count += 1;
        }

        // 3. Patch `Transform` (sparse table).
        if (any_transform || !overrides.settled_transform.is_empty())
            && let Some(p) =
                self.apply_transform(store, overrides, published_tables, any_transform)
        {
            patches[patch_count] = p;
            patch_count += 1;
        }

        // 4. Patch `Typography` (sparse + inherited table).
        if (any_typography || !overrides.settled_typography.is_empty())
            && let Some(p) =
                self.apply_typography(store, overrides, published_tables, any_typography)
        {
            patches[patch_count] = p;
            patch_count += 1;
        }

        // 5. Bind final `dirty_owners` / `detached_owners` pointers after `dirty_buf` stops growing.
        for p in &patches[..patch_count] {
            let tv = &mut published_tables[p.table_idx];
            tv.dirty_count = p.dirty_len as u32;
            tv.dirty_owners = slab_ptr(&self.dirty_buf[p.dirty_start..p.dirty_start + p.dirty_len]);
            tv.detached_count = p.detached_len as u32;
            tv.detached_owners =
                slab_ptr(&self.dirty_buf[p.detached_start..p.detached_start + p.detached_len]);
        }

        if self.rows_active {
            slab_ptr(&self.rows)
        } else {
            raw_rows
        }
    }

    fn apply_visual(
        &mut self,
        store: &NodeStore,
        overrides: &ScenePublishOverrides,
        published_tables: &mut Vec<NvTableView>,
        any_active: bool,
    ) -> Option<DirtyPatch> {
        let slot = Visual::slot();
        let w = Visual::DESC.words();
        let cap = store.capacity();

        let mut need_synthetic = false;
        let table_idx = if let Some(i) = find_table_idx(published_tables, slot) {
            i
        } else {
            need_synthetic = true;
            published_tables.push(empty_table_view::<Visual>());
            published_tables.len() - 1
        };

        if any_active {
            let key = (store.instance_id(), store.commit_epoch());
            if self.visual_key == key
                && key.0 != 0
                && self.visual_row_count == cap
                && self.visual_rows.len() == cap * w
            {
                let live_rows = store.table_storage(slot).map(|t| t.rows);
                for prev_idx in self.visual_dirty_indices.drain(..) {
                    let start = prev_idx * w;
                    let end = start + w;
                    if let Some(src) = live_rows
                        && end <= src.len()
                    {
                        self.visual_rows[start..end].copy_from_slice(&src[start..end]);
                    } else {
                        self.visual_rows[start..end].copy_from_slice(Visual::DESC.defaults);
                    }
                }
            } else {
                self.visual_rows.clear();
                if let Some(t) = store.table_storage(slot) {
                    self.visual_rows.extend_from_slice(t.rows);
                    let have_rows = self.visual_rows.len() / w;
                    for _ in have_rows..cap {
                        self.visual_rows.extend_from_slice(Visual::DESC.defaults);
                    }
                } else {
                    for _ in 0..cap {
                        self.visual_rows.extend_from_slice(Visual::DESC.defaults);
                    }
                }
                self.visual_row_count = cap;
                self.visual_dirty_indices.clear();
                self.visual_key = key;
            }
            self.visual_mode = DenseShadowMode::Active;

            for entry in &overrides.entries {
                if !entry.has_visual() || !store.is_live(entry.node) {
                    continue;
                }
                let idx = entry.node.index();
                if idx >= cap {
                    continue;
                }
                let need_init = !store.has::<Visual>(entry.node);
                if need_init {
                    self.set_node_table_bit(store, idx, slot);
                }
                self.visual_dirty_indices.push(idx);
                let row = &mut self.visual_rows[idx * w..(idx + 1) * w];
                if need_init {
                    row.copy_from_slice(Visual::DESC.defaults);
                }
                patch_visual_entry(row, entry);
            }

            let tv = &mut published_tables[table_idx];
            tv.row_count = self.visual_row_count as u32;
            tv.rows = slab_ptr(&self.visual_rows);
        } else if need_synthetic {
            self.visual_mode = DenseShadowMode::EmptySynthetic;
        }

        Some(self.build_dirty_patch(
            store,
            &published_tables[table_idx],
            table_idx,
            slot,
            overrides,
            NodePublishOverride::has_visual,
            &overrides.settled_visual,
        ))
    }

    fn apply_transform(
        &mut self,
        store: &NodeStore,
        overrides: &ScenePublishOverrides,
        published_tables: &mut Vec<NvTableView>,
        any_active: bool,
    ) -> Option<DirtyPatch> {
        let slot = Transform::slot();
        let mut need_synthetic = false;
        let table_idx = if let Some(i) = find_table_idx(published_tables, slot) {
            i
        } else {
            need_synthetic = true;
            published_tables.push(empty_table_view::<Transform>());
            published_tables.len() - 1
        };

        if any_active || need_synthetic {
            self.transform.prepare_from_store::<Transform>(store);
            if any_active {
                for entry in &overrides.entries {
                    if !entry.has_transform() || !store.is_live(entry.node) {
                        continue;
                    }
                    let (row, inserted) = self.transform.ensure_row::<Transform>(entry.node);
                    let tf = entry.transform;
                    patch_row_prop(row, Transform::TRANSLATE_X, tf.translate_x);
                    patch_row_prop(row, Transform::TRANSLATE_Y, tf.translate_y);
                    patch_row_prop(row, Transform::SCALE_X, tf.scale_x);
                    patch_row_prop(row, Transform::SCALE_Y, tf.scale_y);
                    patch_row_prop(row, Transform::ROTATE_DEG, tf.rotate_deg);
                    patch_row_prop(row, Transform::ORIGIN_X, tf.origin_x);
                    patch_row_prop(row, Transform::ORIGIN_Y, tf.origin_y);
                    if inserted || !store.has::<Transform>(entry.node) {
                        self.set_node_table_bit(store, entry.node.index(), slot);
                    }
                }
            }
            self.transform
                .write_into_view::<Transform>(&mut published_tables[table_idx]);
        }

        Some(self.build_dirty_patch(
            store,
            &published_tables[table_idx],
            table_idx,
            slot,
            overrides,
            NodePublishOverride::has_transform,
            &overrides.settled_transform,
        ))
    }

    fn apply_typography(
        &mut self,
        store: &NodeStore,
        overrides: &ScenePublishOverrides,
        published_tables: &mut Vec<NvTableView>,
        any_active: bool,
    ) -> Option<DirtyPatch> {
        let slot = Typography::slot();
        let mut need_synthetic = false;
        let table_idx = if let Some(i) = find_table_idx(published_tables, slot) {
            i
        } else {
            need_synthetic = true;
            published_tables.push(empty_table_view::<Typography>());
            published_tables.len() - 1
        };

        if any_active || need_synthetic {
            self.typography.prepare_from_store::<Typography>(store);
            if any_active {
                for entry in &overrides.entries {
                    if !entry.has_text_color() || !store.is_live(entry.node) {
                        continue;
                    }
                    let (row, inserted) = self.typography.ensure_row::<Typography>(entry.node);
                    patch_row_prop(row, Typography::COLOR, Rgba::from(entry.text_color));
                    if inserted || !store.has::<Typography>(entry.node) {
                        self.set_node_table_bit(store, entry.node.index(), slot);
                    }
                }
            }
            self.typography
                .write_into_view::<Typography>(&mut published_tables[table_idx]);
        }

        Some(self.build_dirty_patch(
            store,
            &published_tables[table_idx],
            table_idx,
            slot,
            overrides,
            NodePublishOverride::has_text_color,
            &overrides.settled_typography,
        ))
    }

    #[allow(clippy::too_many_arguments)]
    fn build_dirty_patch(
        &mut self,
        store: &NodeStore,
        tv: &NvTableView,
        table_idx: usize,
        slot: TableSlot,
        overrides: &ScenePublishOverrides,
        matches_entry: fn(&NodePublishOverride) -> bool,
        settled: &[NodeId],
    ) -> DirtyPatch {
        let cap = store.capacity();
        if self.override_stamp.len() < cap {
            self.override_stamp.resize(cap, 0);
        }
        self.override_epoch = self.override_epoch.wrapping_add(1);
        if self.override_epoch == 0 {
            self.override_stamp.fill(0);
            self.override_epoch = 1;
        }
        let epoch = self.override_epoch;

        // 1. Merged `dirty_owners`: existing + live active overrides + live settled attached nodes.
        let dirty_start = self.dirty_buf.len();
        if tv.dirty_count > 0 && !tv.dirty_owners.is_null() {
            // SAFETY: `tv.dirty_owners` borrows `SurfaceState::published_dirty_buf` for `dirty_count`.
            let existing =
                unsafe { core::slice::from_raw_parts(tv.dirty_owners, tv.dirty_count as usize) };
            self.dirty_buf.extend_from_slice(existing);
        }
        for entry in &overrides.entries {
            if matches_entry(entry) && store.is_live(entry.node) {
                self.dirty_buf.push(entry.node);
                let idx = entry.node.index();
                if idx < self.override_stamp.len() {
                    self.override_stamp[idx] = epoch;
                }
            }
        }
        for &id in settled {
            if store.is_live(id) && store.has_slot(id, slot) {
                self.dirty_buf.push(id);
            }
        }
        let dirty_len = sort_and_dedup_tail(&mut self.dirty_buf, dirty_start);

        // 2. Merged `detached_owners`: existing (minus actively overridden) + live settled absent.
        let detached_start = self.dirty_buf.len();
        if tv.detached_count > 0 && !tv.detached_owners.is_null() {
            // SAFETY: `tv.detached_owners` borrows `SurfaceState::published_dirty_buf` for `detached_count`.
            let existing = unsafe {
                core::slice::from_raw_parts(tv.detached_owners, tv.detached_count as usize)
            };
            for &id in existing {
                let idx = id.index();
                let overridden =
                    store.is_live(id) && idx < self.override_stamp.len() && self.override_stamp[idx] == epoch;
                if !overridden {
                    self.dirty_buf.push(id);
                }
            }
        }
        for &id in settled {
            if store.is_live(id) && !store.has_slot(id, slot) {
                let idx = id.index();
                let overridden = idx < self.override_stamp.len() && self.override_stamp[idx] == epoch;
                if !overridden {
                    self.dirty_buf.push(id);
                }
            }
        }
        let detached_len = sort_and_dedup_tail(&mut self.dirty_buf, detached_start);

        DirtyPatch {
            table_idx,
            dirty_start,
            dirty_len,
            detached_start,
            detached_len,
        }
    }
}

#[inline]
fn patch_visual_entry(row: &mut [u32], entry: &NodePublishOverride) {
    if (entry.mask & OVERRIDE_BACKGROUND) != 0 {
        patch_row_prop(row, Visual::BACKGROUND, Rgba::from(entry.background));
    }
    if (entry.mask & OVERRIDE_BORDER_COLOR) != 0 {
        patch_row_prop(row, Visual::BORDER_COLOR, Rgba::from(entry.border_color));
    }
    if (entry.mask & OVERRIDE_BORDER_RADIUS) != 0 {
        patch_row_prop(row, Visual::BORDER_RADIUS, entry.border_radius.max(0.0));
    }
    if (entry.mask & OVERRIDE_OPACITY) != 0 {
        patch_row_prop(row, Visual::OPACITY, entry.opacity.clamp(0.0, 1.0));
    }
}

#[inline]
fn find_table_idx(tables: &[NvTableView], slot: TableSlot) -> Option<usize> {
    let raw = slot.0 as u32;
    tables.iter().position(|tv| tv.slot == raw)
}
