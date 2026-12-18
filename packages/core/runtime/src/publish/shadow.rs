//! Reusable incremental shadow storage and row-patching helpers for [`super::overrides`].

use nativeview_abi::table::{
    NvTableView, NV_ROW_INDEX_NO_PAGE, NV_ROW_INDEX_PAGE_BITS, NV_ROW_INDEX_PAGE_LEN,
};
use nativeview_abi::{slab_ptr, NodeId};
use nativeview_store::{NodeSlotTable, NodeStore, NvTable, Prop, ScalarField};
use nativeview_tables::tables::Visual;

pub(super) const PAGE_LEN: usize = NV_ROW_INDEX_PAGE_LEN as usize;
const PAGE_MASK: usize = PAGE_LEN - 1;

/// Patches one scalar/wide-opt `Prop` into a raw table row word slice using the table's canonical
/// `#[derive(NvTable)]` field metadata (also setting word-0 `__explicit` on inherited tables).
#[inline]
pub(super) fn patch_row_prop<T: NvTable, V: ScalarField>(row: &mut [u32], prop: Prop<T, V>, value: V) {
    V::encode_patch_ops(
        value,
        prop.word() as usize,
        prop.shift() as u32,
        prop.mask(),
        prop.val_word() as usize,
        &mut |w, clear, set| {
            row[w] = (row[w] & !clear) | set;
        },
    );
    let explicit = prop.explicit_mask();
    if explicit != 0 {
        row[0] |= explicit;
    }
}

/// Generation-checked per-channel active override map (`NodeId -> published row hash`) plus the
/// small list of motion-overridden nodes from the previous frame.
#[derive(Default)]
pub(super) struct ChannelActiveMap {
    pub(super) hashes: NodeSlotTable<u64>,
    pub(super) prev_motion: Vec<NodeId>,
    pub(super) cur_motion: Vec<NodeId>,
}

impl ChannelActiveMap {
    #[inline]
    pub(super) fn clear(&mut self) {
        self.hashes.clear();
        self.prev_motion.clear();
        self.cur_motion.clear();
    }

    #[inline]
    pub(super) fn is_empty(&self) -> bool {
        self.hashes.is_empty()
    }

    #[inline]
    pub(super) fn swap_motion(&mut self) {
        core::mem::swap(&mut self.prev_motion, &mut self.cur_motion);
        self.cur_motion.clear();
    }

    /// Replaces `self.hashes` with `cur` during a full rebuild while emitting exact `changed_out`
    /// and `settled_out` sets in `O(|prev| + |cur|)` without sorting (`0` allocs once warm).
    pub(super) fn replace_full(
        &mut self,
        store: &NodeStore,
        cur: &[(NodeId, u64)],
        external_settled: &[NodeId],
        stamp: &mut EpochStamp,
        changed_out: &mut Vec<NodeId>,
        settled_out: &mut Vec<NodeId>,
    ) {
        changed_out.clear();
        settled_out.clear();
        let cap = store.capacity();
        let tag = stamp.advance(cap);

        for &(id, new_hash) in cur {
            let idx = id.index();
            if idx < cap {
                stamp[idx] = tag;
            }
            if self.hashes.get(id).copied() != Some(new_hash) {
                changed_out.push(id);
            }
        }
        for (prev_id, _) in self.hashes.iter() {
            let idx = prev_id.index();
            let still_active = idx < cap && stamp[idx] == tag;
            if !still_active && store.is_live(prev_id) {
                if idx < cap {
                    stamp[idx] = tag;
                }
                settled_out.push(prev_id);
            }
        }
        for &id in external_settled {
            let idx = id.index();
            if idx < cap && stamp[idx] != tag && store.is_live(id) {
                stamp[idx] = tag;
                settled_out.push(id);
            }
        }
        self.hashes.clear();
        for &(id, new_hash) in cur {
            self.hashes.insert(id, new_hash);
        }
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum DenseShadowMode {
    #[default]
    Inactive,
    /// Synthetic empty `Visual` table published only to emit `detached_owners` on settle.
    EmptySynthetic,
    Active,
}

/// Reusable grow-only shadow storage for the dense `Visual` table supporting both O(1)
/// per-node incremental patching and full seed rebuilds.
#[derive(Default)]
pub(super) struct DenseVisualShadow {
    pub(super) mode: DenseShadowMode,
    cached_store: u64,
    pub(super) rows: Vec<u32>,
    pub(super) row_count: usize,
}

impl DenseVisualShadow {
    #[inline]
    pub(super) fn clear_published(&mut self) {
        self.mode = DenseShadowMode::Inactive;
    }

    #[inline]
    pub(super) fn invalidate_cache(&mut self) {
        self.cached_store = 0;
    }

    #[inline]
    pub(super) fn reset_cache(&mut self) {
        self.mode = DenseShadowMode::Inactive;
        self.cached_store = 0;
        self.rows.clear();
        self.row_count = 0;
    }

    #[inline]
    pub(super) fn is_cached_for(&self, store: &NodeStore) -> bool {
        let sid = store.instance_id();
        sid != 0 && self.cached_store == sid && self.rows.len() == self.row_count * Visual::DESC.words()
    }

    /// Full copy from `store`'s live dense `Visual` column into `self.rows`.
    pub(super) fn seed_from_store(&mut self, store: &NodeStore) {
        let slot = Visual::slot();
        let w = Visual::DESC.words();
        let cap = store.capacity();
        self.rows.clear();
        if let Some(t) = store.table_storage(slot) {
            let copy_len = t.rows.len().min(cap * w);
            self.rows.extend_from_slice(&t.rows[..copy_len]);
            for _ in (self.rows.len() / w)..cap {
                self.rows.extend_from_slice(Visual::DESC.defaults);
            }
        } else {
            for _ in 0..cap {
                self.rows.extend_from_slice(Visual::DESC.defaults);
            }
        }
        self.row_count = cap;
        self.cached_store = store.instance_id();
        self.mode = DenseShadowMode::Active;
    }

    /// Grows (or shrinks) `self.rows` to `store.capacity()` by copying ONLY newly added tail
    /// slots `old_cap..cap` without touching already-synced slots `0..old_cap`.
    pub(super) fn sync_capacity_from_store(&mut self, store: &NodeStore) {
        let w = Visual::DESC.words();
        let cap = store.capacity();
        if cap == self.row_count {
            return;
        }
        if cap < self.row_count {
            self.rows.truncate(cap * w);
            self.row_count = cap;
            return;
        }
        let old_cap = self.row_count;
        if let Some(t) = store.table_storage(Visual::slot()) {
            let start_word = old_cap * w;
            let end_word = (cap * w).min(t.rows.len());
            if start_word < end_word {
                self.rows.extend_from_slice(&t.rows[start_word..end_word]);
            }
            for _ in (self.rows.len() / w)..cap {
                self.rows.extend_from_slice(Visual::DESC.defaults);
            }
        } else {
            for _ in old_cap..cap {
                self.rows.extend_from_slice(Visual::DESC.defaults);
            }
        }
        self.row_count = cap;
    }

    /// Copies one slot's base `Visual` row from `store` (or `Visual::DESC.defaults` if detached /
    /// absent / dead) into `self.rows[idx]`. O(1), zero allocations.
    #[inline]
    pub(super) fn restore_slot_from_store(&mut self, store: &NodeStore, id: NodeId) {
        let w = Visual::DESC.words();
        let idx = id.index();
        let start = idx * w;
        let end = start + w;
        if end > self.rows.len() {
            return;
        }
        if store.is_live(id)
            && store.has::<Visual>(id)
            && let Some(t) = store.table_storage(Visual::slot())
            && end <= t.rows.len()
        {
            self.rows[start..end].copy_from_slice(&t.rows[start..end]);
        } else {
            self.rows[start..end].copy_from_slice(Visual::DESC.defaults);
        }
    }

    /// Resets a removed/dead slot back to default `Visual` words.
    #[inline]
    pub(super) fn reset_slot_defaults(&mut self, idx: usize) {
        let w = Visual::DESC.words();
        let start = idx * w;
        let end = start + w;
        if end <= self.rows.len() {
            self.rows[start..end].copy_from_slice(Visual::DESC.defaults);
        }
    }

    pub(super) fn matches_view(&self, tv: &NvTableView) -> Option<bool> {
        match self.mode {
            DenseShadowMode::Inactive => None,
            DenseShadowMode::EmptySynthetic => Some(
                tv.row_count == 0
                    && tv.rows.is_null()
                    && tv.owners.is_null()
                    && tv.row_index_dir_len == 0
                    && tv.row_index_dir.is_null()
                    && tv.row_index_page_count == 0
                    && tv.row_index_pages.is_null(),
            ),
            DenseShadowMode::Active => Some(
                tv.row_count as usize == self.row_count
                    && tv.rows == slab_ptr(&self.rows)
                    && tv.owners.is_null()
                    && tv.row_index_dir_len == 0
                    && tv.row_index_dir.is_null()
                    && tv.row_index_page_count == 0
                    && tv.row_index_pages.is_null(),
            ),
        }
    }
}

/// Reusable grow-only shadow storage for one sparse table (`Transform` or `Typography`) with
/// O(1) incremental row patching, O(1) synthetic-row swap-remove, and clean full seeding.
#[derive(Default)]
pub(super) struct SparseTableShadow {
    pub(super) active: bool,
    cached_store: u64,
    cached_attach_epoch: u64,
    base_row_count: usize,
    rows: Vec<u32>,
    owners: Vec<NodeId>,
    dir: Vec<u32>,
    pages: Vec<u32>,
}

impl SparseTableShadow {
    #[inline]
    pub(super) fn clear_published(&mut self) {
        self.active = false;
    }

    #[inline]
    pub(super) fn invalidate_cache(&mut self) {
        self.cached_store = 0;
        self.cached_attach_epoch = 0;
    }

    #[inline]
    pub(super) fn reset_cache(&mut self) {
        self.active = false;
        self.cached_store = 0;
        self.cached_attach_epoch = 0;
        self.base_row_count = 0;
        self.rows.clear();
        self.owners.clear();
        self.dir.clear();
        self.pages.clear();
    }

    #[inline]
    pub(super) fn is_cached_for<T: NvTable>(&self, store: &NodeStore) -> bool {
        let sid = store.instance_id();
        sid != 0
            && self.cached_store == sid
            && self.cached_attach_epoch == store.table_attach_epoch(T::slot())
    }

    /// Full copy from `store`'s live sparse column into this shadow buffer.
    pub(super) fn seed_from_store<T: NvTable>(&mut self, store: &NodeStore) {
        self.rows.clear();
        self.owners.clear();
        self.dir.clear();
        self.pages.clear();
        if let Some(t) = store.table_storage(T::slot()) {
            self.rows.extend_from_slice(t.rows);
            self.owners.extend_from_slice(t.owners);
            self.dir.extend_from_slice(t.row_index_dir);
            self.pages.extend_from_slice(t.row_index_pages);
            self.base_row_count = t.row_count;
        } else {
            self.base_row_count = 0;
        }
        self.cached_store = store.instance_id();
        self.cached_attach_epoch = store.table_attach_epoch(T::slot());
        self.active = true;
    }

    #[inline]
    fn find_row(&self, node_idx: usize) -> Option<usize> {
        let dir_slot = node_idx >> NV_ROW_INDEX_PAGE_BITS;
        let page = *self.dir.get(dir_slot)?;
        if page == NV_ROW_INDEX_NO_PAGE {
            return None;
        }
        let off = (page as usize) * PAGE_LEN + (node_idx & PAGE_MASK);
        let row_plus_one = *self.pages.get(off)?;
        row_plus_one.checked_sub(1).map(|r| r as usize)
    }

    fn set_index(&mut self, node_idx: usize, row_plus_one: u32) {
        let dir_slot = node_idx >> NV_ROW_INDEX_PAGE_BITS;
        if self.dir.len() <= dir_slot {
            self.dir.resize(dir_slot + 1, NV_ROW_INDEX_NO_PAGE);
        }
        if self.dir[dir_slot] == NV_ROW_INDEX_NO_PAGE {
            let page_idx = (self.pages.len() / PAGE_LEN) as u32;
            self.dir[dir_slot] = page_idx;
            self.pages.resize(self.pages.len() + PAGE_LEN, 0);
        }
        let page = self.dir[dir_slot] as usize;
        self.pages[page * PAGE_LEN + (node_idx & PAGE_MASK)] = row_plus_one;
    }

    #[inline]
    fn clear_index(&mut self, node_idx: usize) {
        let dir_slot = node_idx >> NV_ROW_INDEX_PAGE_BITS;
        if let Some(&page) = self.dir.get(dir_slot)
            && page != NV_ROW_INDEX_NO_PAGE
        {
            let off = (page as usize) * PAGE_LEN + (node_idx & PAGE_MASK);
            if let Some(slot) = self.pages.get_mut(off) {
                *slot = 0;
            }
        }
    }

    /// Restores `node`'s shadow row back to its base `store` row words (if `r < base_row_count`)
    /// or `T::DESC.defaults` (if synthetic). No-op if `node` has no row in this shadow.
    #[inline]
    pub(super) fn restore_row_from_store<T: NvTable>(&mut self, store: &NodeStore, node: NodeId) {
        let Some(r) = self.find_row(node.index()) else {
            return;
        };
        let w = T::DESC.words();
        let start = r * w;
        let end = start + w;
        if r < self.base_row_count {
            if let Some(t) = store.table_storage(T::slot())
                && end <= t.rows.len()
            {
                self.rows[start..end].copy_from_slice(&t.rows[start..end]);
            }
        } else if end <= self.rows.len() {
            self.rows[start..end].copy_from_slice(T::DESC.defaults);
        }
    }

    /// Removes a synthetic row (`r >= base_row_count`) for `node_idx` in O(1) via swap-remove
    /// within the synthetic tail, leaving all base rows `0..base_row_count` untouched.
    pub(super) fn remove_synthetic_row<T: NvTable>(&mut self, node_idx: usize) {
        let Some(r) = self.find_row(node_idx) else {
            return;
        };
        if r < self.base_row_count {
            return;
        }
        let w = T::DESC.words();
        let last = self.owners.len() - 1;
        if r != last {
            let moved_node = self.owners[last];
            self.owners[r] = moved_node;
            let (dst_start, src_start) = (r * w, last * w);
            self.rows.copy_within(src_start..src_start + w, dst_start);
            self.set_index(moved_node.index(), (r + 1) as u32);
        }
        self.owners.pop();
        self.rows.truncate(last * w);
        self.clear_index(node_idx);
    }

    /// Returns the raw word slice for `node`'s row in this shadow table, if present.
    #[inline]
    pub(super) fn row_words<T: NvTable>(&self, node: NodeId) -> Option<&[u32]> {
        let w = T::DESC.words();
        let r = self.find_row(node.index())?;
        self.rows.get(r * w..(r + 1) * w)
    }

    /// Returns `(row_words_mut, inserted_synthetic)` for `node`, appending a default row and
    /// updating the paged row index if `node` had no row in this shadow.
    pub(super) fn ensure_row<T: NvTable>(&mut self, node: NodeId) -> (&mut [u32], bool) {
        let w = T::DESC.words();
        let node_idx = node.index();
        if let Some(r) = self.find_row(node_idx) {
            return (&mut self.rows[r * w..(r + 1) * w], false);
        }
        let r = self.owners.len();
        self.owners.push(node);
        let start = self.rows.len();
        self.rows.extend_from_slice(T::DESC.defaults);
        self.set_index(node_idx, (r + 1) as u32);
        (&mut self.rows[start..start + w], true)
    }

    pub(super) fn write_into_view<T: NvTable>(&self, tv: &mut NvTableView) {
        tv.key_lo = T::DESC.key.lo();
        tv.key_hi = T::DESC.key.hi();
        tv.slot = T::slot().0 as u32;
        tv.words = T::DESC.words() as u32;
        tv.row_count = self.owners.len() as u32;
        tv.row_index_dir_len = self.dir.len() as u32;
        tv.row_index_page_count = (self.pages.len() / PAGE_LEN) as u32;
        tv.rows = slab_ptr(&self.rows);
        tv.owners = slab_ptr(&self.owners);
        tv.row_index_dir = slab_ptr(&self.dir);
        tv.row_index_pages = slab_ptr(&self.pages);
    }

    pub(super) fn matches_view(&self, tv: &NvTableView) -> bool {
        tv.row_count as usize == self.owners.len()
            && tv.rows == slab_ptr(&self.rows)
            && tv.owners == slab_ptr(&self.owners)
            && tv.row_index_dir_len as usize == self.dir.len()
            && tv.row_index_dir == slab_ptr(&self.dir)
            && tv.row_index_page_count as usize * PAGE_LEN == self.pages.len()
            && tv.row_index_pages == slab_ptr(&self.pages)
    }
}

pub(super) fn empty_table_view<T: NvTable>() -> NvTableView {
    NvTableView {
        key_lo: T::DESC.key.lo(),
        key_hi: T::DESC.key.hi(),
        slot: T::slot().0 as u32,
        words: T::DESC.words() as u32,
        row_count: 0,
        dirty_count: 0,
        detached_count: 0,
        row_index_dir_len: 0,
        row_index_page_count: 0,
        _pad0: 0,
        rows: core::ptr::null(),
        owners: core::ptr::null(),
        dirty_owners: core::ptr::null(),
        detached_owners: core::ptr::null(),
        row_index_dir: core::ptr::null(),
        row_index_pages: core::ptr::null(),
    }
}

pub(super) fn sort_and_dedup_tail(buf: &mut Vec<NodeId>, start: usize) -> usize {
    let slice = &mut buf[start..];
    if slice.len() <= 1 {
        return slice.len();
    }
    slice.sort_unstable_by_key(|id| id.raw());
    let mut write = 1usize;
    for read in 1..slice.len() {
        if slice[read] != slice[write - 1] {
            slice[write] = slice[read];
            write += 1;
        }
    }
    buf.truncate(start + write);
    write
}

/// Generation-stamped visited set over `NodeId::index()` slots: [`Self::advance`] opens a fresh
/// generation in O(1) (O(cap) only when the `u32` generation wraps), and a slot is visited in the
/// current generation when `stamp[idx] == generation`. Derefs to the slot words.
#[derive(Default)]
pub(super) struct EpochStamp {
    stamp: Vec<u32>,
    epoch: u32,
}

impl EpochStamp {
    /// Covers `cap` slots and returns a fresh non-zero generation no slot carries yet.
    #[inline]
    pub(super) fn advance(&mut self, cap: usize) -> u32 {
        if self.stamp.len() < cap {
            self.stamp.resize(cap, 0);
        }
        self.epoch = self.epoch.wrapping_add(1);
        if self.epoch == 0 {
            self.stamp.fill(0);
            self.epoch = 1;
        }
        self.epoch
    }
}

impl core::ops::Deref for EpochStamp {
    type Target = [u32];

    #[inline]
    fn deref(&self) -> &[u32] {
        &self.stamp
    }
}

impl core::ops::DerefMut for EpochStamp {
    #[inline]
    fn deref_mut(&mut self) -> &mut [u32] {
        &mut self.stamp
    }
}

/// Diffs `cur` (active overridden `(NodeId, row_hash)` pairs for this frame) against `prev`
/// (sorted `(NodeId, row_hash)` pairs from the previous published frame) in `O(|prev| + |cur|)`
/// with zero steady-state allocations (used by `RectShadow`).
pub(super) fn diff_channel(
    store: &NodeStore,
    prev: &mut Vec<(NodeId, u64)>,
    cur: &mut Vec<(NodeId, u64)>,
    external_settled: &[NodeId],
    changed_out: &mut Vec<NodeId>,
    settled_out: &mut Vec<NodeId>,
) {
    changed_out.clear();
    settled_out.clear();
    if cur.len() > 1 {
        cur.sort_unstable_by_key(|&(id, _)| id.raw());
    }

    let (mut i, mut j) = (0usize, 0usize);
    while i < prev.len() && j < cur.len() {
        let (pid, ph) = prev[i];
        let (cid, ch) = cur[j];
        match pid.raw().cmp(&cid.raw()) {
            core::cmp::Ordering::Less => {
                if store.is_live(pid) {
                    settled_out.push(pid);
                }
                i += 1;
            }
            core::cmp::Ordering::Greater => {
                changed_out.push(cid);
                j += 1;
            }
            core::cmp::Ordering::Equal => {
                if ph != ch {
                    changed_out.push(cid);
                }
                i += 1;
                j += 1;
            }
        }
    }
    while i < prev.len() {
        let pid = prev[i].0;
        if store.is_live(pid) {
            settled_out.push(pid);
        }
        i += 1;
    }
    while j < cur.len() {
        changed_out.push(cur[j].0);
        j += 1;
    }

    if !external_settled.is_empty() {
        for &id in external_settled {
            if store.is_live(id)
                && cur.binary_search_by_key(&id.raw(), |&(n, _)| n.raw()).is_err()
            {
                settled_out.push(id);
            }
        }
        sort_and_dedup_tail(settled_out, 0);
    }

    core::mem::swap(prev, cur);
    cur.clear();
}

#[inline]
pub(super) fn find_table_idx(tables: &[NvTableView], slot: nativeview_store::TableSlot) -> Option<usize> {
    let raw = slot.0 as u32;
    tables.iter().position(|tv| tv.slot == raw)
}
