//! Reusable incremental shadow storage and row-patching helpers for [`super::overrides`].

use nativeview_abi::table::{
    NvTableView, NV_ROW_INDEX_NO_PAGE, NV_ROW_INDEX_PAGE_BITS, NV_ROW_INDEX_PAGE_LEN,
};
use nativeview_abi::{slab_ptr, NodeId};
use nativeview_store::{NodeStore, NvTable, Prop, ScalarField};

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

/// Synthesizes `settled` entries for nodes present in `prev_nodes` that are no longer actively
/// overridden in `entries` and not already in `settled`, then updates `prev_nodes` in place.
pub(super) fn reconcile_channel(
    store: &NodeStore,
    entries: &[nativeview_engine::NodePublishOverride],
    has_chan: fn(&nativeview_engine::NodePublishOverride) -> bool,
    settled: &mut Vec<NodeId>,
    prev_nodes: &mut Vec<NodeId>,
    stamp: &mut [u32],
    epoch: &mut u32,
) {
    if !prev_nodes.is_empty() {
        *epoch = epoch.wrapping_add(1);
        if *epoch == 0 {
            stamp.fill(0);
            *epoch = 1;
        }
        let cur = *epoch;
        for entry in entries {
            if has_chan(entry)
                && let Some(slot) = stamp.get_mut(entry.node.index())
            {
                *slot = cur;
            }
        }
        for &id in settled.iter() {
            if let Some(slot) = stamp.get_mut(id.index()) {
                *slot = cur;
            }
        }
        for &id in prev_nodes.iter() {
            if store.is_live(id) && stamp.get(id.index()).copied() != Some(cur) {
                settled.push(id);
            }
        }
    }
    prev_nodes.clear();
    for entry in entries {
        if has_chan(entry) && store.is_live(entry.node) {
            prev_nodes.push(entry.node);
        }
    }
}
