//! Publish-time dense `Layout` shadow for cascaded `Position::Sticky` rules and container-relative
//! (`cqw`/`cqh`/`cqi`/`cqb`) sticky insets (`[INV:single-style-cascade]`), so every native host
//! observes exact cascaded sticky membership and resolved pixel thresholds with zero ABI changes.
//!
//! - **Zero-cost fast path**: no copy or allocation when no sticky cascade or `cq*` inset exists.
//! - **O(1) scroll-only steady state**: when epochs match, rebinds `tv.rows` in O(1) (0 loops/allocs).
//! - **Incremental in-place patching**: unrelated `Layout`/interaction edits and container resizes
//!   update only dirty/candidate slots in place without reseeding the dense `Layout` slab.

use nativeview_abi::table::NvTableView;
use nativeview_abi::{slab_ptr, xxh64_words, NodeId};
use nativeview_layout::{DynLayoutEngine, LaidOutScene, StoreLayoutEngine};
use nativeview_store::{ChangeSet, Length, NodeSlotTable, NodeStore, NvTable};
use nativeview_tables::interaction::style_rules_of;
use nativeview_tables::rules::RuleSummaryMask;
use nativeview_tables::tables::{Layout, Position, Responsive};

use super::{set_synthetic_bit_in, DirtyPatch};
use crate::delta::SceneDelta;
use crate::publish::cascade::MASK_LAYOUT;
use crate::publish::shadow::{
    empty_table_view, find_table_idx, patch_row_prop, sort_and_dedup_tail, DenseShadowMode,
    EpochStamp,
};

const LAYOUT_WORDS: usize = Layout::DESC.words();

#[inline]
fn has_cq_inset(t: Length, r: Length, b: Length, lf: Length) -> bool {
    t.container_unit().is_some()
        || r.container_unit().is_some()
        || b.container_unit().is_some()
        || lf.container_unit().is_some()
}

#[inline]
fn is_base_cq_sticky(store: &NodeStore, id: NodeId) -> bool {
    store.is_live(id)
        && store.try_row::<Layout>(id).is_some_and(|l| {
            l.position() == Position::Sticky
                && has_cq_inset(l.inset_top(), l.inset_right(), l.inset_bottom(), l.inset_left())
        })
}

#[inline]
pub(super) fn layout_changes_may_need_sticky(store: &NodeStore, changes: &ChangeSet) -> bool {
    changes.table(Layout::slot()).is_some_and(|tc| {
        tc.nodes.iter().any(|&id| is_base_cq_sticky(store, id))
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
struct StickyEpochs {
    store_id: u64,
    layout_epoch: u64,
    responsive_epoch: u64,
    interaction_epoch: u64,
    interaction_dirty_seq: u64,
    rects_epoch: u64,
    structure_epoch: u64,
}

impl StickyEpochs {
    #[inline]
    fn of(store: &NodeStore, scene: &LaidOutScene<DynLayoutEngine>, rects_epoch: u64) -> Self {
        Self {
            store_id: store.instance_id(),
            layout_epoch: store.table_epoch(Layout::slot()),
            responsive_epoch: scene.responsive_epoch(),
            interaction_epoch: scene.interaction_global_epoch(),
            interaction_dirty_seq: scene.interaction_dirty_seq(),
            rects_epoch,
            structure_epoch: store.structure_epoch(),
        }
    }
}

type EvalResult = (Position, Length, Length, Length, Length, bool);

#[inline]
fn restore_slot_in(shadow: &mut [u32], store: &NodeStore, id: NodeId) {
    let (s, e) = (id.index() * LAYOUT_WORDS, (id.index() + 1) * LAYOUT_WORDS);
    if e > shadow.len() { return; }
    if store.is_live(id) && store.has_slot(id, Layout::slot())
        && let Some(t) = store.table_storage(Layout::slot())
        && e <= t.rows.len()
    {
        shadow[s..e].copy_from_slice(&t.rows[s..e]);
    } else {
        shadow[s..e].copy_from_slice(Layout::DESC.defaults);
    }
}

#[inline]
fn sync_synth_bit(
    synthetic_bits: &mut NodeSlotTable<u8>,
    dirty_nodes: &mut Vec<NodeId>,
    id: NodeId,
    want: bool,
    record_dirty_nodes: bool,
) -> bool {
    let had = (synthetic_bits.get(id).copied().unwrap_or(0) & MASK_LAYOUT) != 0;
    if want == had { return false; }
    set_synthetic_bit_in(synthetic_bits, id, MASK_LAYOUT, want);
    if record_dirty_nodes { dirty_nodes.push(id); }
    true
}

#[derive(Default)]
pub(super) struct LayoutStickyShadow {
    mode: DenseShadowMode,
    shadow: Vec<u32>,
    row_count: usize,
    seeded_store: u64,
    full_seed_count: u64,
    active_hashes: NodeSlotTable<u64>,
    synthetic_nodes: Vec<NodeId>,
    base_cq_candidates: NodeSlotTable<()>,
    candidates_seeded_store: u64,
    last_epochs: StickyEpochs,
    cached_valid: bool,
    has_any_active: bool,
    cand_scratch: Vec<NodeId>,
    cur_scratch: Vec<(NodeId, u64)>,
    changed_scratch: Vec<NodeId>,
    settled_scratch: Vec<NodeId>,
}

impl LayoutStickyShadow {
    #[inline]
    pub(super) fn clear_published(&mut self) { self.mode = DenseShadowMode::Inactive; }

    pub(super) fn reset_cache(&mut self) {
        self.mode = DenseShadowMode::Inactive;
        self.shadow.clear();
        self.row_count = 0;
        self.seeded_store = 0;
        self.active_hashes.clear();
        self.synthetic_nodes.clear();
        self.base_cq_candidates.clear();
        self.candidates_seeded_store = 0;
        self.last_epochs = StickyEpochs::default();
        self.cached_valid = false;
        self.has_any_active = false;
        self.cand_scratch.clear();
        self.cur_scratch.clear();
        self.changed_scratch.clear();
        self.settled_scratch.clear();
    }

    #[inline]
    pub(super) fn has_prev(&self) -> bool { !self.active_hashes.is_empty() }

    #[cfg(test)]
    pub(super) fn full_seed_count(&self) -> u64 { self.full_seed_count }

    pub(super) fn matches_view(&self, tv: &NvTableView) -> Option<bool> {
        let dense_empty_meta = tv.owners.is_null()
            && tv.row_index_dir_len == 0
            && tv.row_index_dir.is_null()
            && tv.row_index_page_count == 0
            && tv.row_index_pages.is_null();
        match self.mode {
            DenseShadowMode::Inactive => None,
            DenseShadowMode::EmptySynthetic => Some(tv.row_count == 0 && tv.rows.is_null() && dense_empty_meta),
            DenseShadowMode::Active => Some(
                tv.row_count as usize == self.row_count && tv.rows == slab_ptr(&self.shadow) && dense_empty_meta,
            ),
        }
    }

    fn seed_from_store(&mut self, store: &NodeStore) {
        let cap = store.capacity();
        self.shadow.clear();
        if let Some(t) = store.table_storage(Layout::slot()) {
            let n = t.rows.len().min(cap * LAYOUT_WORDS);
            self.shadow.extend_from_slice(&t.rows[..n]);
        }
        for _ in (self.shadow.len() / LAYOUT_WORDS)..cap {
            self.shadow.extend_from_slice(Layout::DESC.defaults);
        }
        self.row_count = cap;
        self.seeded_store = store.instance_id();
        self.full_seed_count = self.full_seed_count.wrapping_add(1);
    }

    fn sync_capacity_from_store(&mut self, store: &NodeStore) {
        let cap = store.capacity();
        if cap == self.row_count { return; }
        if cap < self.row_count {
            self.shadow.truncate(cap * LAYOUT_WORDS);
            self.row_count = cap;
            return;
        }
        if let Some(t) = store.table_storage(Layout::slot()) {
            let (s, e) = (self.row_count * LAYOUT_WORDS, (cap * LAYOUT_WORDS).min(t.rows.len()));
            if s < e { self.shadow.extend_from_slice(&t.rows[s..e]); }
        }
        for _ in (self.shadow.len() / LAYOUT_WORDS)..cap {
            self.shadow.extend_from_slice(Layout::DESC.defaults);
        }
        self.row_count = cap;
    }

    #[inline]
    fn restore_slot_from_store(&mut self, store: &NodeStore, id: NodeId) {
        restore_slot_in(&mut self.shadow, store, id);
    }

    #[inline]
    fn write_eval(&mut self, id: NodeId, (pos, t, r, b, lf, _): EvalResult) -> u64 {
        let row = &mut self.shadow[id.index() * LAYOUT_WORDS..(id.index() + 1) * LAYOUT_WORDS];
        patch_row_prop(row, Layout::POSITION, pos);
        patch_row_prop(row, Layout::INSET_TOP, t);
        patch_row_prop(row, Layout::INSET_RIGHT, r);
        patch_row_prop(row, Layout::INSET_BOTTOM, b);
        patch_row_prop(row, Layout::INSET_LEFT, lf);
        xxh64_words(row, 0)
    }

    fn sync_base_cq_candidates(&mut self, store: &NodeStore, changes: &ChangeSet) {
        let sid = store.instance_id();
        if sid != 0 && self.candidates_seeded_store == sid {
            for &rid in &changes.removed { self.base_cq_candidates.remove(rid); }
            if let Some(tc) = changes.table(Layout::slot()) {
                for &id in &tc.detached { self.base_cq_candidates.remove(id); }
                for &id in &tc.nodes {
                    if is_base_cq_sticky(store, id) { self.base_cq_candidates.insert(id, ()); }
                    else { self.base_cq_candidates.remove(id); }
                }
            }
            return;
        }
        self.base_cq_candidates.clear();
        if store.table_storage(Layout::slot()).is_some() {
            for i in 1..store.capacity() {
                if let Some(id) = store.id_at(i) && is_base_cq_sticky(store, id) {
                    self.base_cq_candidates.insert(id, ());
                }
            }
        }
        self.candidates_seeded_store = sid;
    }

    fn evaluate_node(store: &NodeStore, scene: &LaidOutScene<DynLayoutEngine>, id: NodeId) -> Option<EvalResult> {
        let has_base = store.has_slot(id, Layout::slot());
        let (bp, bt, br, bb, bl) = if let Some(base) = store.try_row::<Layout>(id) {
            (base.position(), base.inset_top(), base.inset_right(), base.inset_bottom(), base.inset_left())
        } else {
            let d = Layout::DESC.defaults;
            (Layout::POSITION.get(d), Layout::INSET_TOP.get(d), Layout::INSET_RIGHT.get(d),
             Layout::INSET_BOTTOM.get(d), Layout::INSET_LEFT.get(d))
        };
        let (mut pos, mut t, mut r, mut b, mut lf) = (bp, bt, br, bb, bl);
        if style_rules_of(store, id).is_some_and(|sr| sr.has_any(RuleSummaryMask::AFFECTS_LAYOUT)) {
            scene.style_cascade().visit(store, id, |_, pv| {
                pos = pv.get_prop(Layout::POSITION).unwrap_or(pos);
                t = pv.get_prop(Layout::INSET_TOP).unwrap_or(t);
                r = pv.get_prop(Layout::INSET_RIGHT).unwrap_or(r);
                b = pv.get_prop(Layout::INSET_BOTTOM).unwrap_or(b);
                lf = pv.get_prop(Layout::INSET_LEFT).unwrap_or(lf);
            });
        }
        if pos == Position::Sticky {
            let (cq_w, cq_h) = scene.layout_engine().committed_cq_basis(id);
            let res = |len: Length| if len.container_unit().is_some() {
                len.resolve_with_container(0.0, cq_w, cq_h).map_or(len, Length::points)
            } else { len };
            (t, r, b, lf) = (res(t), res(r), res(b), res(lf));
        }
        let diff = pos != bp || t != bt || r != br || b != bb || lf != bl;
        (diff || (!has_base && pos == Position::Sticky)).then_some((pos, t, r, b, lf, has_base))
    }

    fn build_dirty_patch(
        &self,
        store: &NodeStore,
        tv: &NvTableView,
        table_idx: usize,
        dirty_buf: &mut Vec<NodeId>,
    ) -> DirtyPatch {
        let slot = Layout::slot();
        let dirty_start = dirty_buf.len();
        if tv.dirty_count > 0 && !tv.dirty_owners.is_null() {
            // SAFETY: `tv.dirty_owners` borrows `SurfaceState::published_dirty_buf` for `dirty_count`.
            dirty_buf.extend_from_slice(unsafe { core::slice::from_raw_parts(tv.dirty_owners, tv.dirty_count as usize) });
        }
        for &id in &self.changed_scratch {
            if store.is_live(id) { dirty_buf.push(id); }
        }
        for &id in &self.settled_scratch {
            if store.is_live(id) && store.has_slot(id, slot) { dirty_buf.push(id); }
        }
        let dirty_len = sort_and_dedup_tail(dirty_buf, dirty_start);

        let detached_start = dirty_buf.len();
        if tv.detached_count > 0 && !tv.detached_owners.is_null() {
            // SAFETY: `tv.detached_owners` borrows `SurfaceState::published_dirty_buf` for `detached_count`.
            let existing = unsafe { core::slice::from_raw_parts(tv.detached_owners, tv.detached_count as usize) };
            for &id in existing {
                if !(store.is_live(id) && self.active_hashes.contains_key(id)) { dirty_buf.push(id); }
            }
        }
        for &id in &self.settled_scratch {
            if store.is_live(id) && !store.has_slot(id, slot) && !self.active_hashes.contains_key(id) {
                dirty_buf.push(id);
            }
        }
        let detached_len = sort_and_dedup_tail(dirty_buf, detached_start);
        DirtyPatch { table_idx, dirty_start, dirty_len, detached_start, detached_len }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn apply(
        &mut self,
        store: &NodeStore,
        scene: &LaidOutScene<DynLayoutEngine>,
        changes: &ChangeSet,
        published_tables: &mut Vec<NvTableView>,
        delta: &mut SceneDelta,
        synthetic_bits: &mut NodeSlotTable<u8>,
        dirty_nodes: &mut Vec<NodeId>,
        dirty_buf: &mut Vec<NodeId>,
        stamp: &mut EpochStamp,
        synthetic_bits_cleared: bool,
        record_dirty_nodes: bool,
    ) -> Option<DirtyPatch> {
        let slot = Layout::slot();
        let cur_epochs = StickyEpochs::of(store, scene, delta.rects_epoch);
        let cap = store.capacity();

        // Truly O(1) scroll-only steady-state fast path: zero loops, zero scans, zero copies, zero allocs.
        if self.cached_valid
            && cur_epochs.store_id != 0
            && self.last_epochs == cur_epochs
            && (!self.has_any_active || self.row_count == cap)
        {
            if !self.has_any_active {
                self.mode = DenseShadowMode::Inactive;
                return None;
            }
            let table_idx = find_table_idx(published_tables, slot).unwrap_or_else(|| {
                published_tables.push(empty_table_view::<Layout>());
                published_tables.len() - 1
            });
            let tv = &mut published_tables[table_idx];
            tv.row_count = self.row_count as u32;
            tv.rows = slab_ptr(&self.shadow);
            self.mode = DenseShadowMode::Active;
            if synthetic_bits_cleared {
                for &id in &self.synthetic_nodes {
                    if store.is_live(id) && !store.has_slot(id, slot) {
                        set_synthetic_bit_in(synthetic_bits, id, MASK_LAYOUT, true);
                    }
                }
            }
            return None;
        }

        self.sync_base_cq_candidates(store, changes);
        self.changed_scratch.clear();
        self.settled_scratch.clear();

        let shadow_cached = self.seeded_store != 0
            && self.seeded_store == cur_epochs.store_id
            && self.shadow.len() == self.row_count * LAYOUT_WORDS;
        let local_only = shadow_cached
            && self.cached_valid
            && self.last_epochs.store_id == cur_epochs.store_id
            && self.last_epochs.responsive_epoch == cur_epochs.responsive_epoch
            && self.last_epochs.interaction_epoch == cur_epochs.interaction_epoch
            && self.last_epochs.rects_epoch == cur_epochs.rects_epoch
            && self.last_epochs.structure_epoch == cur_epochs.structure_epoch;

        let mut any_active = false;
        if local_only {
            self.sync_capacity_from_store(store);
            self.cand_scratch.clear();
            let tag = stamp.advance(cap);
            let push_cand = |id: NodeId, st: &mut EpochStamp, out: &mut Vec<NodeId>| {
                let idx = id.index();
                if idx < cap && st[idx] != tag && store.is_live(id) { st[idx] = tag; out.push(id); }
            };
            if let Some(tc) = changes.table(slot) {
                for &id in tc.nodes.iter().chain(&tc.detached) {
                    self.restore_slot_from_store(store, id);
                    push_cand(id, stamp, &mut self.cand_scratch);
                }
            }
            if let Some(tc) = changes.table(Responsive::slot()) {
                for &id in tc.nodes.iter().chain(&tc.detached) { push_cand(id, stamp, &mut self.cand_scratch); }
            }
            for &id in scene.pending_interaction_dirty() { push_cand(id, stamp, &mut self.cand_scratch); }

            let mut synth_dirty = synthetic_bits_cleared;
            for i in 0..self.cand_scratch.len() {
                let id = self.cand_scratch[i];
                if let Some(eval) = Self::evaluate_node(store, scene, id) {
                    self.restore_slot_from_store(store, id);
                    let h = self.write_eval(id, eval);
                    if self.active_hashes.get(id).copied() != Some(h) {
                        self.active_hashes.insert(id, h);
                        self.changed_scratch.push(id);
                    }
                    if sync_synth_bit(synthetic_bits, dirty_nodes, id, !eval.5, record_dirty_nodes) {
                        synth_dirty = true;
                    }
                } else if self.active_hashes.remove(id).is_some() {
                    self.restore_slot_from_store(store, id);
                    self.settled_scratch.push(id);
                    if sync_synth_bit(synthetic_bits, dirty_nodes, id, false, record_dirty_nodes) {
                        synth_dirty = true;
                    }
                } else if sync_synth_bit(synthetic_bits, dirty_nodes, id, false, record_dirty_nodes) {
                    synth_dirty = true;
                }
            }
            any_active = !self.active_hashes.is_empty();
            if synth_dirty {
                self.synthetic_nodes.clear();
                for (id, _) in self.active_hashes.iter() {
                    if store.is_live(id) && !store.has_slot(id, slot) {
                        self.synthetic_nodes.push(id);
                        if synthetic_bits_cleared { set_synthetic_bit_in(synthetic_bits, id, MASK_LAYOUT, true); }
                    }
                }
            }
        } else {
            self.cand_scratch.clear();
            self.cur_scratch.clear();
            let tag = stamp.advance(cap);
            let push_cand = |id: NodeId, st: &mut EpochStamp, out: &mut Vec<NodeId>| {
                let idx = id.index();
                if idx < cap && st[idx] != tag && store.is_live(id) { st[idx] = tag; out.push(id); }
            };
            for &id in store.row_owners::<Responsive>() {
                if style_rules_of(store, id).is_some_and(|r| r.has_any(RuleSummaryMask::AFFECTS_LAYOUT)) {
                    push_cand(id, stamp, &mut self.cand_scratch);
                }
            }
            for (id, _) in self.base_cq_candidates.iter() { push_cand(id, stamp, &mut self.cand_scratch); }
            for (id, _) in self.active_hashes.iter() { push_cand(id, stamp, &mut self.cand_scratch); }

            let mut shadow_ready = false;
            if shadow_cached {
                self.sync_capacity_from_store(store);
                for &rid in &changes.removed {
                    if !store.is_live(rid) { self.restore_slot_from_store(store, rid); }
                }
                if let Some(tc) = changes.table(slot) {
                    for &id in tc.nodes.iter().chain(&tc.detached) { self.restore_slot_from_store(store, id); }
                }
                shadow_ready = true;
            }

            self.synthetic_nodes.clear();
            for i in 0..self.cand_scratch.len() {
                let id = self.cand_scratch[i];
                let Some(eval) = Self::evaluate_node(store, scene, id) else {
                    if shadow_ready && self.active_hashes.contains_key(id) { self.restore_slot_from_store(store, id); }
                    continue;
                };
                if !shadow_ready { self.seed_from_store(store); shadow_ready = true; }
                else { self.restore_slot_from_store(store, id); }
                let h = self.write_eval(id, eval);
                self.cur_scratch.push((id, h));
                if !eval.5 { self.synthetic_nodes.push(id); }
                let _ = sync_synth_bit(synthetic_bits, dirty_nodes, id, !eval.5, record_dirty_nodes);
                any_active = true;
            }

            let diff_tag = stamp.advance(cap);
            for &(id, new_hash) in &self.cur_scratch {
                if id.index() < cap { stamp[id.index()] = diff_tag; }
                if self.active_hashes.get(id).copied() != Some(new_hash) { self.changed_scratch.push(id); }
            }
            for (prev_id, _) in self.active_hashes.iter() {
                let still_active = prev_id.index() < cap && stamp[prev_id.index()] == diff_tag;
                if !still_active && store.is_live(prev_id) {
                    if shadow_ready { restore_slot_in(&mut self.shadow, store, prev_id); }
                    self.settled_scratch.push(prev_id);
                    let _ = sync_synth_bit(synthetic_bits, dirty_nodes, prev_id, false, record_dirty_nodes);
                }
            }
            self.active_hashes.clear();
            for &(id, h) in &self.cur_scratch { self.active_hashes.insert(id, h); }
        }

        self.last_epochs = cur_epochs;
        self.cached_valid = cur_epochs.store_id != 0;
        self.has_any_active = any_active;
        if !any_active { self.seeded_store = 0; }
        if !any_active && self.settled_scratch.is_empty() {
            self.mode = DenseShadowMode::Inactive;
            return None;
        }
        for &id in self.changed_scratch.iter().chain(&self.settled_scratch) {
            delta.mark_dirty_node(store, id);
        }

        let mut need_synthetic = false;
        let table_idx = find_table_idx(published_tables, slot).unwrap_or_else(|| {
            need_synthetic = true;
            published_tables.push(empty_table_view::<Layout>());
            published_tables.len() - 1
        });
        if any_active {
            let tv = &mut published_tables[table_idx];
            tv.row_count = self.row_count as u32;
            tv.rows = slab_ptr(&self.shadow);
            self.mode = DenseShadowMode::Active;
        } else {
            self.mode = if need_synthetic { DenseShadowMode::EmptySynthetic } else { DenseShadowMode::Inactive };
        }
        let tv = &published_tables[table_idx];
        let detaches_active = any_active
            && tv.detached_count > 0
            && !tv.detached_owners.is_null()
            // SAFETY: `tv.detached_owners` borrows `SurfaceState::published_dirty_buf` for `detached_count`.
            && unsafe { core::slice::from_raw_parts(tv.detached_owners, tv.detached_count as usize) }
                .iter()
                .any(|&id| store.is_live(id) && self.active_hashes.contains_key(id));
        if self.changed_scratch.is_empty() && self.settled_scratch.is_empty() && !detaches_active {
            return None;
        }
        Some(self.build_dirty_patch(store, tv, table_idx, dirty_buf))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nativeview_engine::Viewport;
    use nativeview_layout::TaffyStoreLayout;
    use nativeview_store::RowPatch;
    use nativeview_tables::media::MediaQuery;
    use nativeview_tables::rules::{RulePredicate, StyleRule, StyleRules};
    use nativeview_tables::tables::{ContainerType, FlexDirection, register_core_tables};

    struct TestHarness {
        shadow: LayoutStickyShadow, delta: SceneDelta, synth: NodeSlotTable<u8>,
        dn: Vec<NodeId>, db: Vec<NodeId>, stamp: EpochStamp, tables: Vec<NvTableView>, raw: Vec<NodeId>,
    }
    impl TestHarness {
        fn new() -> Self {
            Self {
                shadow: LayoutStickyShadow::default(), delta: SceneDelta::default(), synth: NodeSlotTable::default(),
                dn: Vec::new(), db: Vec::new(), stamp: EpochStamp::default(), tables: Vec::new(), raw: Vec::new(),
            }
        }
        fn step(&mut self, store: &NodeStore, scene: &LaidOutScene<DynLayoutEngine>, changes: &ChangeSet, rec: bool) -> Vec<NodeId> {
            self.db.clear();
            store.publish_table_views(changes, &mut self.tables, &mut self.raw);
            if let Some(p) = self.shadow.apply(store, scene, changes, &mut self.tables, &mut self.delta, &mut self.synth, &mut self.dn, &mut self.db, &mut self.stamp, false, rec) {
                let tv = &mut self.tables[p.table_idx];
                tv.detached_count = p.detached_len as u32;
                tv.detached_owners = slab_ptr(&self.db[p.detached_start..p.detached_start + p.detached_len]);
            }
            let tv = &self.tables[find_table_idx(&self.tables, Layout::slot()).expect("layout table")];
            if tv.detached_count == 0 || tv.detached_owners.is_null() { return Vec::new(); }
            // SAFETY: `tv.detached_owners` points into `self.db` or `self.raw` for `detached_count` elements.
            unsafe { core::slice::from_raw_parts(tv.detached_owners, tv.detached_count as usize) }.to_vec()
        }
    }

    #[test]
    fn sticky_shadow_seeds_once_and_patches_incrementally_without_reseed() {
        register_core_tables();
        let (mut store, mut changes, mut h) = (NodeStore::new(), ChangeSet::default(), TestHarness::new());
        let (container, hdr, sibling) = {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT).width(Length::points(500.0)).height(Length::points(400.0));
            let c = tx.create();
            tx.edit::<Layout>(c).width(Length::points(400.0)).height(Length::points(300.0))
                .flex_direction(FlexDirection::Column).container_type(ContainerType::Size);
            let hdr = tx.create();
            tx.edit::<Layout>(hdr).position(Position::Sticky).inset_top(Length::cqw(10.0))
                .width(Length::points(400.0)).height(Length::points(40.0));
            let sib = tx.create();
            tx.edit::<Layout>(sib).width(Length::points(100.0)).height(Length::points(40.0));
            tx.set_children(c, &[hdr, sib]); tx.set_children(NodeId::ROOT, &[c]);
            tx.commit_into(&mut changes);
            (c, hdr, sib)
        };
        let mut scene = LaidOutScene::new(Box::new(TaffyStoreLayout::new()) as DynLayoutEngine);
        scene.set_viewport(Viewport { width: 500.0, height: 400.0, scale_factor: 1.0 });
        scene.commit_frame(&store, &changes);
        h.delta.rects_epoch = 1;
        h.step(&store, &scene, &changes, false);
        assert_eq!(h.shadow.full_seed_count(), 1);

        { let mut tx = store.tx(); tx.edit::<Layout>(sibling).width(Length::points(150.0)); tx.commit_into(&mut changes); }
        scene.commit_frame(&store, &changes);
        h.step(&store, &scene, &changes, true);
        assert_eq!(h.shadow.full_seed_count(), 1);

        { let mut tx = store.tx(); tx.edit::<Layout>(container).width(Length::points(200.0)); tx.commit_into(&mut changes); }
        scene.commit_frame(&store, &changes);
        h.delta.rects_epoch = 2;
        h.step(&store, &scene, &changes, true);
        assert_eq!(h.shadow.full_seed_count(), 1);
        let row = &h.shadow.shadow[hdr.index() * LAYOUT_WORDS..(hdr.index() + 1) * LAYOUT_WORDS];
        assert_eq!(Layout::INSET_TOP.get(row), Length::points(20.0));
    }

    #[test]
    fn base_to_responsive_to_detached_reconciles_mask_and_detached_owners() {
        register_core_tables();
        let (mut store, mut changes, mut h) = (NodeStore::new(), ChangeSet::default(), TestHarness::new());
        let node = {
            let mut tx = store.tx();
            tx.edit::<Layout>(NodeId::ROOT).width(Length::points(500.0)).height(Length::points(400.0));
            let n = tx.create();
            tx.edit::<Layout>(n).inset_top(Length::points(5.0));
            let mut patch = RowPatch::new();
            patch.set(Layout::POSITION, Position::Sticky); patch.set(Layout::INSET_TOP, Length::points(10.0));
            tx.edit::<Responsive>(n).style_rules(Some(&StyleRules::new(vec![
                StyleRule::new(RulePredicate::media(MediaQuery::min_width(300)), patch),
            ])));
            tx.set_children(NodeId::ROOT, &[n]); tx.commit_into(&mut changes);
            n
        };
        let mut scene = LaidOutScene::new(Box::new(TaffyStoreLayout::new()) as DynLayoutEngine);
        scene.set_viewport(Viewport { width: 500.0, height: 400.0, scale_factor: 1.0 });
        scene.commit_frame(&store, &changes);
        h.delta.rects_epoch = 1;
        let det1 = h.step(&store, &scene, &changes, true);
        assert_eq!(h.synth.get(node).copied().unwrap_or(0) & MASK_LAYOUT, 0);
        assert!(!det1.contains(&node));

        // Detach base Layout while effective shadow row stays identical (Sticky, top=10):
        // MASK_LAYOUT attaches AND `node` is stripped from published `detached_owners`.
        { let mut tx = store.tx(); tx.detach::<Layout>(node); tx.commit_into(&mut changes); }
        scene.commit_frame(&store, &changes);
        let det2 = h.step(&store, &scene, &changes, true);
        assert_eq!(h.synth.get(node).copied().unwrap_or(0) & MASK_LAYOUT, MASK_LAYOUT);
        assert!(!det2.contains(&node), "active synthetic sticky node must not leak into detached_owners");

        // Disable responsive rule -> MASK_LAYOUT clears AND `node` detaches cleanly once.
        scene.set_viewport(Viewport { width: 200.0, height: 400.0, scale_factor: 1.0 });
        let empty = ChangeSet::default();
        scene.commit_frame(&store, &empty);
        h.delta.rects_epoch = 2;
        let det3 = h.step(&store, &scene, &empty, true);
        assert_eq!(h.synth.get(node).copied().unwrap_or(0) & MASK_LAYOUT, 0);
        assert_eq!(det3, vec![node]);
    }
}
