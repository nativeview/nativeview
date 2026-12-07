//! Zero-allocation publish-time shadow overlays patching [`ScenePublishOverrides`] into published
//! `NvSceneView` `Visual`, `Transform`, and `Typography` slabs without mutating `NodeStore`.
//!
//! When no `FrameTickHook` publishes overrides (`overrides.is_empty()`), this module is a single
//! predicted branch and `NvSceneView` borrows `NodeStore` slabs directly with zero copies.

use nativeview_abi::table::{
    NvTableView, NV_ROW_INDEX_NO_PAGE, NV_ROW_INDEX_PAGE_BITS, NV_ROW_INDEX_PAGE_LEN,
};
use nativeview_abi::{slab_ptr, NodeId, NvNodeRow};
use nativeview_engine::{
    NodePublishOverride, ScenePublishOverrides, OVERRIDE_BACKGROUND, OVERRIDE_BORDER_COLOR,
    OVERRIDE_BORDER_RADIUS, OVERRIDE_OPACITY,
};
use nativeview_store::{NodeStore, NvTable, Prop, Rgba, ScalarField, TableSlot};
use nativeview_tables::tables::{Transform, Typography, Visual};

use crate::delta::SceneDelta;

const PAGE_LEN: usize = NV_ROW_INDEX_PAGE_LEN as usize;
const PAGE_MASK: usize = PAGE_LEN - 1;

/// Patches one scalar/wide-opt `Prop` into a raw table row word slice using the table's canonical
/// `#[derive(NvTable)]` field metadata (also setting word-0 `__explicit` on inherited tables).
#[inline]
fn patch_row_prop<T: NvTable, V: ScalarField>(row: &mut [u32], prop: Prop<T, V>, value: V) {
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

/// Reusable grow-only shadow storage for one sparse table (`Transform` or `Typography`).
#[derive(Default)]
struct SparseTableShadow {
    active: bool,
    rows: Vec<u32>,
    owners: Vec<NodeId>,
    dir: Vec<u32>,
    pages: Vec<u32>,
}

impl SparseTableShadow {
    #[inline]
    fn clear(&mut self) {
        self.active = false;
        self.rows.clear();
        self.owners.clear();
        self.dir.clear();
        self.pages.clear();
    }

    /// Initializes the shadow from `store`'s live sparse column (if allocated).
    fn seed_from_store<T: NvTable>(&mut self, store: &NodeStore) {
        self.rows.clear();
        self.owners.clear();
        self.dir.clear();
        self.pages.clear();
        if let Some(t) = store.table_storage(T::slot()) {
            self.rows.extend_from_slice(t.rows);
            self.owners.extend_from_slice(t.owners);
            self.dir.extend_from_slice(t.row_index_dir);
            self.pages.extend_from_slice(t.row_index_pages);
        }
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

    /// Returns `(row_words_mut, inserted_synthetic)` for `node`, appending a default row and
    /// updating the paged row index if `node` had no row in `store`.
    fn ensure_row<T: NvTable>(&mut self, node: NodeId) -> (&mut [u32], bool) {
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

    fn write_into_view<T: NvTable>(&self, tv: &mut NvTableView) {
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

    fn matches_view(&self, tv: &NvTableView) -> bool {
        tv.row_count as usize == self.owners.len()
            && tv.rows == slab_ptr(&self.rows)
            && tv.owners == slab_ptr(&self.owners)
            && tv.row_index_dir_len as usize == self.dir.len()
            && tv.row_index_dir == slab_ptr(&self.dir)
            && tv.row_index_page_count as usize * PAGE_LEN == self.pages.len()
            && tv.row_index_pages == slab_ptr(&self.pages)
    }
}

/// Reusable grow-only publish-time override buffers owned by `SurfaceState`.
#[derive(Default)]
pub(crate) struct PublishOverrideBuffers {
    rows_active: bool,
    rows: Vec<NvNodeRow>,
    visual_active: bool,
    visual_rows: Vec<u32>,
    visual_row_count: usize,
    transform: SparseTableShadow,
    typography: SparseTableShadow,
    /// Merged `dirty_owners` / `detached_owners` slices for tables touched by publish overrides.
    dirty_buf: Vec<NodeId>,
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
    #[inline]
    pub(crate) fn clear_active(&mut self) {
        self.rows_active = false;
        self.visual_active = false;
        self.visual_row_count = 0;
        self.transform.clear();
        self.typography.clear();
        self.dirty_buf.clear();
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
        if self.visual_active && tv.slot == Visual::slot().0 as u32 {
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
        if self.transform.active && tv.slot == Transform::slot().0 as u32 {
            return Some(self.transform.matches_view(tv));
        }
        if self.typography.active && tv.slot == Typography::slot().0 as u32 {
            return Some(self.typography.matches_view(tv));
        }
        None
    }

    /// Ensures `self.rows` holds a mutable copy of `store.node_rows()` and sets `slot`'s bit in
    /// `table_set` for `node_idx`.
    fn set_node_table_bit(&mut self, store: &NodeStore, node_idx: usize, slot: TableSlot) {
        if !self.rows_active {
            let src = store.node_rows();
            self.rows.clear();
            // SAFETY: `NodeRow` and `NvNodeRow` are compile-time layout-locked bit-for-bit equal
            // in `crate::state` and `nativeview_store::node_row`.
            let src_nv = unsafe {
                core::slice::from_raw_parts(src.as_ptr().cast::<NvNodeRow>(), src.len())
            };
            self.rows.extend_from_slice(src_nv);
            self.rows_active = true;
        }
        if let Some(row) = self.rows.get_mut(node_idx) {
            let s = slot.0 as usize;
            row.table_set[s >> 5] |= 1u32 << (s & 31);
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
        self.clear_active();
        if overrides.is_empty() {
            return raw_rows;
        }

        // 1. Mark all active and newly-settled nodes dirty in `SceneDelta` (so retained hosts
        //    re-read them in O(animating), including inherited typography descendants).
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

        let table_idx = if let Some(i) = find_table_idx(published_tables, slot) {
            i
        } else if any_active {
            published_tables.push(empty_table_view::<Visual>());
            published_tables.len() - 1
        } else {
            return None;
        };

        if any_active {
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
            self.visual_active = true;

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
                let row = &mut self.visual_rows[idx * w..(idx + 1) * w];
                if need_init {
                    row.copy_from_slice(Visual::DESC.defaults);
                }
                patch_visual_entry(row, entry);
            }

            let tv = &mut published_tables[table_idx];
            tv.row_count = self.visual_row_count as u32;
            tv.rows = slab_ptr(&self.visual_rows);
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
            self.transform.seed_from_store::<Transform>(store);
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
            self.typography.seed_from_store::<Typography>(store);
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
                let overridden = overrides
                    .entries
                    .iter()
                    .any(|e| e.node == id && matches_entry(e));
                if !overridden {
                    self.dirty_buf.push(id);
                }
            }
        }
        for &id in settled {
            if store.is_live(id) && !store.has_slot(id, slot) {
                let overridden = overrides
                    .entries
                    .iter()
                    .any(|e| e.node == id && matches_entry(e));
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

fn empty_table_view<T: NvTable>() -> NvTableView {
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

fn sort_and_dedup_tail(buf: &mut Vec<NodeId>, start: usize) -> usize {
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
