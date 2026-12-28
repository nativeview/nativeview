//! Zero-allocation publish-time shadow overlays folding both [`StyleCascade`]
//! (`@media` / `@container` / `StateRules` / `TokenTable`, `[INV:single-style-cascade]`) and
//! [`ScenePublishOverrides`] (motion `FrameTickHook`s) into published `NvSceneView`
//! `Visual`, `Transform`, and `Typography` slabs without mutating `NodeStore` or bumping the ABI.
//!
//! - **Zero-cost fast path**: when `Responsive`, `Interaction`, `TokenTable`, and motion have zero
//!   active/previous overrides, publishing returns raw `NodeStore` pointers with zero copies.
//! - **O(dirty) incremental steady state**: when global cascade epochs (`token_epoch`,
//!   `token_scope_epoch`, `responsive_epoch`, `interaction_epoch`, `a11y_epoch`,
//!   `interaction_table_epoch`, `ephemeral_resource_epoch`) are unchanged, only nodes touched in
//!   `changes` or active in motion overrides are re-evaluated and patched in place (zero full slab
//!   copies, zero binding-table scans, zero hash-list sorts, zero heap allocations once warm).
//! - **Precedence**: `base -> semantic tokens -> @media -> @container -> StateRules -> motion`.

mod full;
mod incremental;
mod sticky_layout;

use nativeview_abi::table::NvTableView;
use nativeview_abi::{slab_ptr, NodeId, NvLayoutRect, NvNodeRow, NvParamOverride};
use nativeview_engine::{LayoutRect, ScenePublishOverrides};
use nativeview_layout::{DynLayoutEngine, LaidOutScene};
use nativeview_store::{ChangeSet, NodeSlotTable, NodeStore, NvTable, TableSlot};
use nativeview_tables::tables::{
    Accessibility, Interaction, Layout, Responsive, Transform, Typography, Visual,
};

use super::cascade::{MASK_LAYOUT, MASK_TRANSFORM, MASK_TYPOGRAPHY, MASK_VISUAL};
use super::override_resources::OverrideResources;
use super::rect_shadow::RectShadow;
use super::shadow::{
    sort_and_dedup_tail, ChannelActiveMap, DenseVisualShadow, EpochStamp, SparseTableShadow,
};
use crate::delta::SceneDelta;

#[derive(Clone, Copy)]
pub(super) enum Channel {
    Visual,
    Transform,
    Typography,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct CascadeGlobalEpochs {
    store_id: u64,
    token_epoch: u64,
    token_scope_epoch: u64,
    responsive_epoch: u64,
    interaction_epoch: u64,
    ephemeral_resource_epoch: u64,
    a11y_epoch: u64,
    interaction_table_epoch: u64,
}

impl CascadeGlobalEpochs {
    #[inline]
    fn of(store: &NodeStore, scene: &LaidOutScene<DynLayoutEngine>) -> Self {
        Self {
            store_id: store.instance_id(),
            token_epoch: store.tokens().epoch(),
            token_scope_epoch: store.tokens().scope_epoch(),
            responsive_epoch: scene.responsive_epoch(),
            interaction_epoch: scene.interaction_global_epoch(),
            ephemeral_resource_epoch: store.ephemeral_resource_epoch(),
            a11y_epoch: store.table_epoch(Accessibility::slot()),
            interaction_table_epoch: store.table_epoch(Interaction::slot()),
        }
    }
}

/// Deferred pointer patch into `published_tables[table_idx]` applied once `dirty_buf` stops growing.
#[derive(Clone, Copy, Default)]
pub(super) struct DirtyPatch {
    pub(super) table_idx: usize,
    pub(super) dirty_start: usize,
    pub(super) dirty_len: usize,
    pub(super) detached_start: usize,
    pub(super) detached_len: usize,
}

/// Reusable grow-only publish-time override buffers owned by `SurfaceState`.
#[derive(Default)]
pub(crate) struct PublishOverrideBuffers {
    incremental_ready: bool,
    global_epochs: CascadeGlobalEpochs,
    pub(super) last_interaction_dirty_seq: u64,
    full_apply_count: u64,
    rows_active: bool,
    rows_hydrated_store: u64,
    rows_structure_epoch: u64,
    rows: Vec<NvNodeRow>,
    /// Per-node bitmask (`MASK_VISUAL | MASK_TRANSFORM | MASK_TYPOGRAPHY`) of synthetic table bits
    /// currently OR'd into `self.rows` for overridden nodes lacking a base row in `store`.
    pub(super) synthetic_bits: NodeSlotTable<u8>,
    pub(super) visual: DenseVisualShadow,
    pub(super) transform: SparseTableShadow,
    pub(super) typography: SparseTableShadow,
    layout_sticky: sticky_layout::LayoutStickyShadow,
    rects: RectShadow,
    dirty_buf: Vec<NodeId>,
    pub(super) override_stamp: EpochStamp,
    pub(super) visual_active: ChannelActiveMap,
    pub(super) transform_active: ChannelActiveMap,
    pub(super) typography_active: ChannelActiveMap,
    pub(super) cur_scratch: Vec<(NodeId, u64)>,
    pub(super) candidates: Vec<NodeId>,
    pub(super) cascade_nodes: Vec<(NodeId, u8)>,
    pub(super) dirty_nodes: Vec<NodeId>,
    pub(super) dirty_flags: Vec<u8>,
    pub(super) active_scratch: Vec<NodeId>,
    pub(super) changed_scratch: Vec<NodeId>,
    pub(super) settled_scratch: Vec<NodeId>,
    prev_param_overrides: Vec<NvParamOverride>,
    param_dirty_nodes: Vec<NodeId>,
}

/// Updates `synthetic_bits` for `(id, mask)` without requiring a whole-`PublishOverrideBuffers` borrow.
#[inline]
pub(super) fn set_synthetic_bit_in(
    synthetic_bits: &mut NodeSlotTable<u8>,
    id: NodeId,
    mask: u8,
    want: bool,
) {
    let cur = synthetic_bits.get(id).copied().unwrap_or(0);
    let next = if want { cur | mask } else { cur & !mask };
    if next == cur {
        return;
    }
    if next == 0 {
        synthetic_bits.remove(id);
    } else {
        synthetic_bits.insert(id, next);
    }
}

impl PublishOverrideBuffers {
    /// Clears published-view pointer bindings while preserving warm shadow caches across frames.
    #[inline]
    pub(crate) fn clear_published(&mut self) {
        self.rows_active = false;
        self.visual.clear_published();
        self.transform.clear_published();
        self.typography.clear_published();
        self.layout_sticky.clear_published();
        self.rects.clear_published();
        self.dirty_buf.clear();
    }

    /// Discards all cached shadow snapshots (scene epoch reset or store replacement).
    #[inline]
    pub(crate) fn full_apply_count(&self) -> u64 {
        self.full_apply_count
    }

    pub(crate) fn reset_cache(&mut self) {
        self.clear_published();
        self.incremental_ready = false;
        self.global_epochs = CascadeGlobalEpochs::default();
        self.last_interaction_dirty_seq = 0;
        self.rows_hydrated_store = 0;
        self.rows_structure_epoch = 0;
        self.rows.clear();
        self.synthetic_bits.clear();
        self.visual.reset_cache();
        self.transform.reset_cache();
        self.typography.reset_cache();
        self.layout_sticky.reset_cache();
        self.rects.reset_cache();
        self.visual_active.clear();
        self.transform_active.clear();
        self.typography_active.clear();
        self.cur_scratch.clear();
        self.prev_param_overrides.clear();
        self.param_dirty_nodes.clear();
    }

    #[inline]
    pub(crate) fn has_prev_overrides(&self) -> bool {
        !self.visual_active.is_empty()
            || !self.transform_active.is_empty()
            || !self.typography_active.is_empty()
            || self.layout_sticky.has_prev()
            || self.rects.has_prev()
    }

    #[inline]
    pub(crate) fn has_prev_param_overrides(&self) -> bool {
        !self.prev_param_overrides.is_empty()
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
        if tv.slot == Layout::slot().0 as u32
            && let Some(ok) = self.layout_sticky.matches_view(tv)
        {
            return Some(ok);
        }
        None
    }

    /// Updates `synthetic_bits` for `(id, mask)`.
    #[inline]
    pub(super) fn set_synthetic_bit(&mut self, id: NodeId, mask: u8, want: bool) {
        set_synthetic_bit_in(&mut self.synthetic_bits, id, mask, want);
    }

    #[inline]
    fn apply_synthetic_bits_to_row(row: &mut NvNodeRow, bits: u8) {
        if (bits & MASK_VISUAL) != 0 {
            let s = Visual::slot().0 as usize;
            row.table_set[s >> 5] |= 1u32 << (s & 31);
        }
        if (bits & MASK_TRANSFORM) != 0 {
            let s = Transform::slot().0 as usize;
            row.table_set[s >> 5] |= 1u32 << (s & 31);
        }
        if (bits & MASK_TYPOGRAPHY) != 0 {
            let s = Typography::slot().0 as usize;
            row.table_set[s >> 5] |= 1u32 << (s & 31);
        }
        if (bits & MASK_LAYOUT) != 0 {
            let s = Layout::slot().0 as usize;
            row.table_set[s >> 5] |= 1u32 << (s & 31);
        }
    }

    /// Synchronizes `self.rows` with `store.node_rows()` and `self.synthetic_bits`:
    /// - 0 work when `synthetic_bits` is empty (returns raw `store.node_rows()`).
    /// - O(|touched| + |dirty_nodes|) when already hydrated and `structure_epoch` is unchanged.
    /// - Full copy only on first hydration or structural mutations while synthetic rows exist.
    fn finalize_shadow_rows(&mut self, store: &NodeStore, changes: &ChangeSet, full: bool) {
        if self.synthetic_bits.is_empty() {
            self.rows_active = false;
            self.rows_hydrated_store = 0;
            return;
        }
        let src = store.node_rows();
        // SAFETY: `NodeRow` and `NvNodeRow` are layout-locked bit-for-bit equal.
        let src_nv = unsafe {
            core::slice::from_raw_parts(src.as_ptr().cast::<NvNodeRow>(), src.len())
        };
        let sid = store.instance_id();
        let struct_ep = store.structure_epoch();
        if !full
            && self.rows_hydrated_store == sid
            && sid != 0
            && self.rows_structure_epoch == struct_ep
            && self.rows.len() <= src_nv.len()
        {
            if self.rows.len() < src_nv.len() {
                self.rows.extend_from_slice(&src_nv[self.rows.len()..]);
            }
            let table_nodes = changes
                .tables()
                .iter()
                .flat_map(|tc| tc.nodes.iter().chain(&tc.detached));
            for &id in changes
                .touched
                .iter()
                .chain(&changes.removed)
                .chain(&self.dirty_nodes)
                .chain(table_nodes)
            {
                let idx = id.index();
                if idx < self.rows.len() {
                    let mut row = src_nv[idx];
                    if let Some(&bits) = self.synthetic_bits.get(id) {
                        Self::apply_synthetic_bits_to_row(&mut row, bits);
                    }
                    self.rows[idx] = row;
                }
            }
        } else {
            self.rows.clear();
            self.rows.extend_from_slice(src_nv);
            for (id, &bits) in self.synthetic_bits.iter() {
                let idx = id.index();
                if idx < self.rows.len() && store.is_live(id) {
                    Self::apply_synthetic_bits_to_row(&mut self.rows[idx], bits);
                }
            }
            self.rows_hydrated_store = sid;
            self.rows_structure_epoch = struct_ep;
        }
        self.rows_active = true;
    }

    /// Applies `StyleCascade` overrides first and motion `overrides` on top onto `published_tables`
    /// and `delta`, returning `(published_rows_ptr, published_rects_ptr)` (raw `NodeStore` /
    /// `SceneDelta` pointers unless a synthetic table row or rect override is active).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn apply(
        &mut self,
        store: &NodeStore,
        scene: &LaidOutScene<DynLayoutEngine>,
        changes: &ChangeSet,
        carried_concentric: &[NodeId],
        overrides: &ScenePublishOverrides,
        override_resources: &mut OverrideResources,
        published_tables: &mut Vec<NvTableView>,
        delta: &mut SceneDelta,
    ) -> (*const NvNodeRow, *const NvLayoutRect) {
        let raw_rows = slab_ptr(store.node_rows()).cast::<NvNodeRow>();
        let raw_rects = slab_ptr(&delta.rects);
        self.clear_published();

        let resp_owners = store.row_owners::<Responsive>();
        let has_tokens = store.tokens().has_any_palette();
        let has_token_bindings = has_tokens && store.tokens().has_bindings();
        let cur_epochs = CascadeGlobalEpochs::of(store, scene);
        let tokens_changed = changes.tokens_changed
            || (has_tokens && self.global_epochs.token_epoch != cur_epochs.token_epoch);
        let visual_may_synthesize = changes.table(Visual::slot()).is_some_and(|tc| {
            tc.nodes
                .iter()
                .any(|&id| super::cascade::visual_needs_base_synthesis(store, has_tokens, id))
        });
        let layout_sticky_may_activate = sticky_layout::layout_changes_may_need_sticky(store, changes);
        if resp_owners.is_empty()
            && !has_token_bindings
            && !tokens_changed
            && !visual_may_synthesize
            && !layout_sticky_may_activate
            && scene.changed_concentric().is_empty()
            && scene.pending_concentric_dirty().is_empty()
            && carried_concentric.is_empty()
            && !overrides.has_visual_or_layout_overrides()
            && !self.has_prev_overrides()
        {
            self.global_epochs = cur_epochs;
            self.incremental_ready = false;
            return (raw_rows, raw_rects);
        }

        let reparent_affects_cascade = !changes.children.is_empty()
            && (store.tokens().has_scoped_nodes() || !resp_owners.is_empty());
        let sparse_invalidated = (!self.transform_active.is_empty()
            && (!changes.removed.is_empty() || !self.transform.is_cached_for::<Transform>(store)))
            || (!self.typography_active.is_empty()
                && (!changes.removed.is_empty()
                    || !self.typography.is_cached_for::<Typography>(store)));

        let can_incremental = self.incremental_ready
            && cur_epochs.store_id != 0
            && self.global_epochs == cur_epochs
            && !reparent_affects_cascade
            && !sparse_invalidated;

        let mut patches = [DirtyPatch::default(); 3];
        let mut patch_count = 0usize;

        self.dirty_nodes.clear();
        let any_rect = if can_incremental {
            self.apply_incremental(
                store,
                scene,
                changes,
                carried_concentric,
                overrides,
                override_resources,
                has_tokens,
                published_tables,
                delta,
                &mut patches,
                &mut patch_count,
            )
        } else {
            self.full_apply_count = self.full_apply_count.wrapping_add(1);
            let r = self.apply_full(
                store,
                scene,
                resp_owners,
                overrides,
                override_resources,
                published_tables,
                delta,
                &mut patches,
                &mut patch_count,
            );
            self.global_epochs = cur_epochs;
            self.last_interaction_dirty_seq = scene.interaction_dirty_seq();
            self.incremental_ready = cur_epochs.store_id != 0;
            r
        };

        let layout_sticky_patch = self.layout_sticky.apply(
            store,
            scene,
            changes,
            published_tables,
            delta,
            &mut self.synthetic_bits,
            &mut self.dirty_nodes,
            &mut self.dirty_buf,
            &mut self.override_stamp,
            !can_incremental,
            can_incremental,
        );
        self.finalize_shadow_rows(store, changes, !can_incremental);

        for p in patches[..patch_count].iter().chain(layout_sticky_patch.iter()) {
            let tv = &mut published_tables[p.table_idx];
            tv.dirty_count = p.dirty_len as u32;
            tv.dirty_owners = slab_ptr(&self.dirty_buf[p.dirty_start..p.dirty_start + p.dirty_len]);
            tv.detached_count = p.detached_len as u32;
            tv.detached_owners =
                slab_ptr(&self.dirty_buf[p.detached_start..p.detached_start + p.detached_len]);
        }

        let published_rects_ptr = self.rects.apply(
            store,
            scene,
            overrides,
            delta,
            any_rect,
            &mut self.override_stamp,
            &mut self.active_scratch,
            &mut self.cur_scratch,
            &mut self.changed_scratch,
            &mut self.settled_scratch,
        );
        (if self.rows_active { slab_ptr(&self.rows) } else { raw_rows }, published_rects_ptr)
    }

    /// Merges store-emitted and override-emitted `dirty_owners` / `detached_owners` in
    /// O(|dirty| + |detached|) with O(1) active-override membership checks.
    pub(super) fn build_dirty_patch(
        &mut self,
        store: &NodeStore,
        tv: &NvTableView,
        table_idx: usize,
        slot: TableSlot,
        channel: Channel,
    ) -> DirtyPatch {
        let active = match channel {
            Channel::Visual => &self.visual_active.hashes,
            Channel::Transform => &self.transform_active.hashes,
            Channel::Typography => &self.typography_active.hashes,
        };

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
                if !(store.is_live(id) && active.contains_key(id)) {
                    self.dirty_buf.push(id);
                }
            }
        }
        for &id in &self.settled_scratch {
            if store.is_live(id) && !store.has_slot(id, slot) && !active.contains_key(id) {
                self.dirty_buf.push(id);
            }
        }
        let detached_len = sort_and_dedup_tail(&mut self.dirty_buf, detached_start);

        DirtyPatch { table_idx, dirty_start, dirty_len, detached_start, detached_len }
    }

    /// Diffs finalized `param_overrides` + `settled_params` against the previous published frame,
    /// marks every affected node content-dirty on `delta` without mutating `NodeStore`, and
    /// copies the active sorted slab into `prev_param_overrides` (0 allocations once warm).
    pub(crate) fn apply_param_overrides(
        &mut self,
        store: &NodeStore,
        overrides: &ScenePublishOverrides,
        delta: &mut SceneDelta,
    ) {
        if self.prev_param_overrides.is_empty()
            && overrides.param_overrides.is_empty()
            && overrides.settled_params.is_empty()
        {
            return;
        }
        nativeview_engine::diff_param_overrides(
            &self.prev_param_overrides,
            &overrides.param_overrides,
            &overrides.settled_params,
            &mut self.param_dirty_nodes,
        );
        for &id in &self.param_dirty_nodes {
            delta.mark_dirty_node(store, id);
        }
        self.prev_param_overrides.clear();
        self.prev_param_overrides
            .extend_from_slice(&overrides.param_overrides);
    }
}
