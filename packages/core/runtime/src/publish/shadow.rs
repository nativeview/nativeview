//! Reusable incremental shadow storage and row-patching helpers for [`super::overrides`].

use nativeview_abi::table::{
    NvTableView, NV_ROW_INDEX_NO_PAGE, NV_ROW_INDEX_PAGE_BITS, NV_ROW_INDEX_PAGE_LEN,
};
use nativeview_abi::{slab_ptr, NodeId, Xxh64Hasher};
use nativeview_store::{NodeStore, NvTable, Prop, ScalarField};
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

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum DenseShadowMode {
    #[default]
    Inactive,
    /// Synthetic empty `Visual` table published only to emit `detached_owners` on settle.
    EmptySynthetic,
    Active,
}

/// Reusable grow-only shadow storage for the dense `Visual` table with O(prev_active) restore.
#[derive(Default)]
pub(super) struct DenseVisualShadow {
    pub(super) mode: DenseShadowMode,
    key: (u64, u64),
    pub(super) rows: Vec<u32>,
    pub(super) row_count: usize,
    pub(super) dirty_indices: Vec<usize>,
}

impl DenseVisualShadow {
    #[inline]
    pub(super) fn clear_published(&mut self) {
        self.mode = DenseShadowMode::Inactive;
    }

    #[inline]
    pub(super) fn reset_cache(&mut self) {
        self.mode = DenseShadowMode::Inactive;
        self.key = (0, 0);
        self.rows.clear();
        self.row_count = 0;
        self.dirty_indices.clear();
    }

    pub(super) fn prepare_from_store(&mut self, store: &NodeStore) {
        let slot = Visual::slot();
        let w = Visual::DESC.words();
        let cap = store.capacity();
        let key = (store.instance_id(), store.commit_epoch());
        if self.key == key && key.0 != 0 && self.row_count == cap && self.rows.len() == cap * w {
            let live_rows = store.table_storage(slot).map(|t| t.rows);
            for prev_idx in self.dirty_indices.drain(..) {
                let start = prev_idx * w;
                let end = start + w;
                if let Some(src) = live_rows
                    && end <= src.len()
                {
                    self.rows[start..end].copy_from_slice(&src[start..end]);
                } else {
                    self.rows[start..end].copy_from_slice(Visual::DESC.defaults);
                }
            }
        } else {
            self.rows.clear();
            if let Some(t) = store.table_storage(slot) {
                self.rows.extend_from_slice(t.rows);
                for _ in (self.rows.len() / w)..cap {
                    self.rows.extend_from_slice(Visual::DESC.defaults);
                }
            } else {
                for _ in 0..cap {
                    self.rows.extend_from_slice(Visual::DESC.defaults);
                }
            }
            self.row_count = cap;
            self.dirty_indices.clear();
            self.key = key;
        }
        self.mode = DenseShadowMode::Active;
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
/// O(prev_active) incremental restore across frames sharing `(store.instance_id(), commit_epoch)`.
#[derive(Default)]
pub(super) struct SparseTableShadow {
    pub(super) active: bool,
    cached_key: (u64, u64),
    base_row_count: usize,
    base_dir_len: usize,
    base_pages_len: usize,
    rows: Vec<u32>,
    owners: Vec<NodeId>,
    dir: Vec<u32>,
    pages: Vec<u32>,
    /// Row indices `< base_row_count` modified in place on the last active frame.
    patched_existing: Vec<usize>,
    /// Node indices whose synthetic rows were appended at `>= base_row_count`.
    synthetic_nodes: Vec<usize>,
    /// Existing `dir` slots `< base_dir_len` that transitioned from `NO_PAGE` to a synthetic page.
    allocated_dir_slots: Vec<usize>,
}

impl SparseTableShadow {
    #[inline]
    pub(super) fn clear_published(&mut self) {
        self.active = false;
    }

    #[inline]
    pub(super) fn reset_cache(&mut self) {
        self.active = false;
        self.cached_key = (0, 0);
        self.base_row_count = 0;
        self.base_dir_len = 0;
        self.base_pages_len = 0;
        self.rows.clear();
        self.owners.clear();
        self.dir.clear();
        self.pages.clear();
        self.patched_existing.clear();
        self.synthetic_nodes.clear();
        self.allocated_dir_slots.clear();
    }

    /// Prepares the shadow to mirror `store`'s live sparse column: O(prev_active) restore when
    /// `(store.instance_id(), store.commit_epoch())` matches the cached snapshot, full seed only
    /// when `store` changed or mutated.
    pub(super) fn prepare_from_store<T: NvTable>(&mut self, store: &NodeStore) {
        let key = (store.instance_id(), store.commit_epoch());
        let w = T::DESC.words();
        if self.cached_key == key && key.0 != 0 {
            if let Some(t) = store.table_storage(T::slot()) {
                for r in self.patched_existing.drain(..) {
                    let start = r * w;
                    self.rows[start..start + w].copy_from_slice(&t.rows[start..start + w]);
                }
            } else {
                self.patched_existing.clear();
            }
            for node_idx in self.synthetic_nodes.drain(..) {
                let dir_slot = node_idx >> NV_ROW_INDEX_PAGE_BITS;
                if dir_slot < self.base_dir_len {
                    let page = self.dir[dir_slot];
                    if page != NV_ROW_INDEX_NO_PAGE && (page as usize) * PAGE_LEN < self.base_pages_len
                    {
                        self.pages[(page as usize) * PAGE_LEN + (node_idx & PAGE_MASK)] = 0;
                    }
                }
            }
            for dir_slot in self.allocated_dir_slots.drain(..) {
                if dir_slot < self.base_dir_len {
                    self.dir[dir_slot] = NV_ROW_INDEX_NO_PAGE;
                }
            }
            self.rows.truncate(self.base_row_count * w);
            self.owners.truncate(self.base_row_count);
            self.dir.truncate(self.base_dir_len);
            self.pages.truncate(self.base_pages_len);
            self.active = true;
            return;
        }

        self.rows.clear();
        self.owners.clear();
        self.dir.clear();
        self.pages.clear();
        self.patched_existing.clear();
        self.synthetic_nodes.clear();
        self.allocated_dir_slots.clear();
        if let Some(t) = store.table_storage(T::slot()) {
            self.rows.extend_from_slice(t.rows);
            self.owners.extend_from_slice(t.owners);
            self.dir.extend_from_slice(t.row_index_dir);
            self.pages.extend_from_slice(t.row_index_pages);
            self.base_row_count = t.row_count;
            self.base_dir_len = t.row_index_dir.len();
            self.base_pages_len = t.row_index_pages.len();
        } else {
            self.base_row_count = 0;
            self.base_dir_len = 0;
            self.base_pages_len = 0;
        }
        self.cached_key = key;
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
            if dir_slot < self.base_dir_len {
                self.allocated_dir_slots.push(dir_slot);
            }
            let page_idx = (self.pages.len() / PAGE_LEN) as u32;
            self.dir[dir_slot] = page_idx;
            self.pages.resize(self.pages.len() + PAGE_LEN, 0);
        }
        let page = self.dir[dir_slot] as usize;
        self.pages[page * PAGE_LEN + (node_idx & PAGE_MASK)] = row_plus_one;
    }

    /// Returns the raw word slice for `node`'s row in this shadow table, if present.
    #[inline]
    pub(super) fn row_words<T: NvTable>(&self, node: NodeId) -> Option<&[u32]> {
        let w = T::DESC.words();
        let r = self.find_row(node.index())?;
        self.rows.get(r * w..(r + 1) * w)
    }

    /// Returns `(row_words_mut, inserted_synthetic)` for `node`, appending a default row and
    /// updating the paged row index if `node` had no row in `store`.
    pub(super) fn ensure_row<T: NvTable>(&mut self, node: NodeId) -> (&mut [u32], bool) {
        let w = T::DESC.words();
        let node_idx = node.index();
        if let Some(r) = self.find_row(node_idx) {
            if r < self.base_row_count {
                self.patched_existing.push(r);
            }
            return (&mut self.rows[r * w..(r + 1) * w], false);
        }
        let r = self.owners.len();
        self.owners.push(node);
        let start = self.rows.len();
        self.rows.extend_from_slice(T::DESC.defaults);
        self.set_index(node_idx, (r + 1) as u32);
        self.synthetic_nodes.push(node_idx);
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

/// Canonical `xxh64` digest over raw table row words (`[INV:zero-fnv1a]`, 0 allocs).
#[inline]
pub(super) fn hash_words(words: &[u32]) -> u64 {
    let mut h = Xxh64Hasher::new(0);
    for &w in words {
        h.update_u32(w);
    }
    h.digest()
}

/// Ensures `stamp` covers `cap` slots and advances `epoch` to a fresh non-zero generation.
#[inline]
pub(super) fn advance_epoch(stamp: &mut Vec<u32>, epoch: &mut u32, cap: usize) -> u32 {
    if stamp.len() < cap {
        stamp.resize(cap, 0);
    }
    *epoch = epoch.wrapping_add(1);
    if *epoch == 0 {
        stamp.fill(0);
        *epoch = 1;
    }
    *epoch
}

/// Diffs `cur` (active overridden `(NodeId, row_hash)` pairs for this frame) against `prev`
/// (sorted `(NodeId, row_hash)` pairs from the previous published frame) in `O(|prev| + |cur|)`
/// with zero steady-state allocations:
///
/// - Nodes newly entering override or whose final shadow row hash changed -> `changed_out`.
/// - Live nodes leaving override (present in `prev`, absent in `cur`) -> `settled_out`.
/// - Nodes remaining overridden with the exact same final row hash -> neither (zero churn).
/// - Swaps `prev` and `cur` so `prev` holds this frame's sorted active set on return.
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

    for &id in external_settled {
        if store.is_live(id)
            && cur.binary_search_by_key(&id.raw(), |&(n, _)| n.raw()).is_err()
            && !settled_out.contains(&id)
        {
            settled_out.push(id);
        }
    }

    core::mem::swap(prev, cur);
    cur.clear();
}
