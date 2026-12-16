//! Heap-pinned, `Send + Sync` owned widget frame snapshot ([`OwnedWidgetFrame`]) produced by
//! [`crate::WidgetLocalWorker`].
//!
//! Every raw pointer inside [`NvSceneView`], `NvTableView`, and `NvSceneFact` points strictly
//! into heap allocations owned via `RawSlab` / `RawBox` (`Box::into_raw` once after
//! initialization, freed via `Box::from_raw` in `Drop` — zero `Box` `Unique` move-retag UB and
//! zero intra-array `&mut` invalidation UB under Stacked/Tree Borrows).

use nativeview_abi::table::{NvTableView, NV_ROW_INDEX_PAGE_LEN};
use nativeview_abi::{
    ByteLen, NodeId as AbiNodeId, NvLayoutRect, NvNodeRow, NvSceneFact, NvSceneView, SceneFact,
    SceneFactShape, NV_RUNTIME_SCHEMA_HASH,
};
use nativeview_codec::ByteReader;
use nativeview_store::{NodeStore, ResourceId};

use crate::producer::WidgetError;
use crate::publisher::WidgetScenePublisher;

const FACTS: usize = SceneFact::ALL.len();

/// Raw heap-allocated slice freed on drop without `Box<[T]>` `Unique` retags when moved.
struct RawSlab<T> {
    ptr: *mut [T],
    len: usize,
}

impl<T> RawSlab<T> {
    #[inline]
    fn from_boxed(boxed: Box<[T]>) -> Self {
        let len = boxed.len();
        Self {
            ptr: Box::into_raw(boxed),
            len,
        }
    }

    #[inline]
    fn empty() -> Self {
        Self::from_boxed(Box::new([]))
    }

    #[inline]
    fn as_ptr(&self) -> *const T {
        if self.len == 0 {
            core::ptr::null()
        } else {
            self.ptr.cast::<T>()
        }
    }

    #[inline]
    fn len(&self) -> usize {
        self.len
    }
}

impl<T> Drop for RawSlab<T> {
    fn drop(&mut self) {
        // SAFETY: `self.ptr` came exclusively from `Box::into_raw` and is dropped once here.
        unsafe { drop(Box::from_raw(self.ptr)) };
    }
}

/// Raw heap-allocated fixed-size allocation freed on drop without `Box<T>` `Unique` retags.
struct RawBox<T>(*mut T);

impl<T> RawBox<T> {
    #[inline]
    fn from_box(boxed: Box<T>) -> Self {
        Self(Box::into_raw(boxed))
    }

    #[inline]
    fn as_ptr(&self) -> *const T {
        self.0
    }
}

impl<T> Drop for RawBox<T> {
    fn drop(&mut self) {
        // SAFETY: `self.0` came exclusively from `Box::into_raw` and is dropped once here.
        unsafe { drop(Box::from_raw(self.0)) };
    }
}

struct OwnedTableSlabs {
    _rows: RawSlab<u32>,
    _owners: RawSlab<AbiNodeId>,
    _row_index_dir: RawSlab<u32>,
    _row_index_pages: RawSlab<u32>,
}

struct OwnedFactBuffers {
    _scalars: RawBox<[u32; FACTS]>,
    _per_node_bytes: Box<[RawSlab<u8>]>,
}

struct OwnedResourceEntry {
    id: u32,
    kind: u64,
    bytes: Box<[u8]>,
}

struct OwnedWidgetFrameInner {
    // Declared FIRST so `view` drops before any raw heap slab it references.
    view: NvSceneView,
    _rows: RawSlab<NvNodeRow>,
    _rects: RawSlab<NvLayoutRect>,
    _text_slab: RawSlab<u8>,
    _children_slab: RawSlab<u32>,
    _tables: RawSlab<NvTableView>,
    _table_slabs: Box<[OwnedTableSlabs]>,
    _facts: RawBox<[NvSceneFact; FACTS]>,
    _fact_buffers: OwnedFactBuffers,
    /// Sorted by `id` for O(log R) lookup via [`OwnedWidgetFrame::resource_payload`].
    resources: Box<[OwnedResourceEntry]>,
}

/// Heap-pinned, immutable, `Send + Sync` snapshot of a published widget `NvSceneView` and its
/// referenced resources (including transitive child resources).
///
/// Safe to send across threads from [`crate::WidgetLocalWorker`] without referencing the worker's
/// thread-confined `!Send` UI surface or `NodeStore`.
pub struct OwnedWidgetFrame {
    inner: Box<OwnedWidgetFrameInner>,
}

// SAFETY: Every raw pointer stored in `inner.view`, `inner._tables`, and `inner._facts` targets an
// immutable heap allocation owned exclusively by `RawSlab`/`RawBox` inside `OwnedWidgetFrameInner`,
// never mutated after pointer derivation and dropped strictly after `view`.
unsafe impl Send for OwnedWidgetFrame {}
// SAFETY: `OwnedWidgetFrame` exposes strictly shared immutable access after construction.
unsafe impl Sync for OwnedWidgetFrame {}

impl OwnedWidgetFrame {
    /// Safe entry point: publishes `store` via `publisher` and captures a self-contained,
    /// `Send + Sync` snapshot in one step.
    pub fn publish_snapshot(
        publisher: &mut WidgetScenePublisher,
        store: &NodeStore,
    ) -> Result<Self, WidgetError> {
        let view = publisher.publish(store)?;
        // SAFETY: `view` was just produced by `publisher.publish(store)` with valid aligned slabs.
        Ok(unsafe { Self::snapshot_from(store, view) })
    }

    /// Captures a complete, self-contained heap-pinned snapshot of `view` and all resources
    /// referenced by live nodes in `store`.
    ///
    /// # Safety
    /// Every non-null pointer and length in `view`, its `NvTableView` entries, and its
    /// `NvSceneFact` entries MUST point to valid, properly aligned, live memory corresponding to
    /// `store` for the duration of this call.
    pub unsafe fn snapshot_from(store: &NodeStore, view: &NvSceneView) -> Self {
        let cap = view.node_capacity as usize;
        let rows = copy_raw_slab(view.rows, cap);
        let rects = copy_raw_slab(view.rects, cap);
        let text_slab = copy_raw_slab(view.text_slab, view.text_slab_len as usize);
        let children_slab = copy_raw_slab(view.children_slab, view.children_slab_len as usize);

        let src_tables: &[NvTableView] =
            if view.table_count == 0 || view.tables.is_null() || !view.tables.is_aligned() {
                &[]
            } else {
                // SAFETY: Caller guarantees `view.tables` is valid and aligned for `table_count`.
                unsafe { core::slice::from_raw_parts(view.tables, view.table_count as usize) }
            };

        let mut owned_tables = Vec::with_capacity(src_tables.len());
        let mut owned_table_slabs = Vec::with_capacity(src_tables.len());
        for t in src_tables {
            let word_len = (t.row_count as usize).saturating_mul(t.words as usize);
            let t_rows = copy_raw_slab(t.rows, word_len);
            let owners = copy_raw_slab(t.owners, t.row_count as usize);
            let row_index_dir = copy_raw_slab(t.row_index_dir, t.row_index_dir_len as usize);
            let pages_len = (t.row_index_page_count as usize)
                .saturating_mul(NV_ROW_INDEX_PAGE_LEN as usize);
            let row_index_pages = copy_raw_slab(t.row_index_pages, pages_len);

            owned_tables.push(NvTableView {
                rows: t_rows.as_ptr(),
                owners: owners.as_ptr(),
                dirty_owners: core::ptr::null(),
                dirty_count: 0,
                detached_owners: core::ptr::null(),
                detached_count: 0,
                row_index_dir: row_index_dir.as_ptr(),
                row_index_pages: row_index_pages.as_ptr(),
                ..*t
            });
            owned_table_slabs.push(OwnedTableSlabs {
                _rows: t_rows,
                _owners: owners,
                _row_index_dir: row_index_dir,
                _row_index_pages: row_index_pages,
            });
        }
        let tables = RawSlab::from_boxed(owned_tables.into_boxed_slice());
        let table_slabs = owned_table_slabs.into_boxed_slice();

        // SAFETY: `view` satisfies `snapshot_from`'s caller safety contract (valid, aligned fact
        // table pointers for the duration of this copy).
        let (facts, fact_buffers) = unsafe { copy_scene_facts(view) };
        let resources = snapshot_live_resources(store);

        let owned_view = NvSceneView {
            schema_hash: NV_RUNTIME_SCHEMA_HASH,
            frame_id: view.frame_id,
            node_capacity: rows.len() as u32,
            dirty_count: 0,
            removed_count: 0,
            text_slab_len: text_slab.len() as u32,
            children_slab_len: children_slab.len() as u32,
            table_count: tables.len() as u32,
            scroll_count: 0,
            scene_epoch: view.scene_epoch,
            dirty_resource_count: 0,
            moved_count: 0,
            paragraph_count: 0,
            paragraph_run_count: 0,
            paragraph_text_len: ByteLen::ZERO,
            overlay_count: 0,
            text_slab_epoch: 0,
            paragraph_epoch: 0,
            rows: rows.as_ptr(),
            rects: rects.as_ptr(),
            text_slab: text_slab.as_ptr(),
            children_slab: children_slab.as_ptr(),
            dirty_indices: core::ptr::null(),
            removed_ids: core::ptr::null(),
            tables: tables.as_ptr(),
            scroll_offsets: core::ptr::null(),
            dirty_resources: core::ptr::null(),
            moved_indices: core::ptr::null(),
            node_to_paragraph: core::ptr::null(),
            paragraphs: core::ptr::null(),
            paragraph_runs: core::ptr::null(),
            paragraph_text: core::ptr::null(),
            overlays: core::ptr::null(),
            facts: facts.as_ptr().cast::<NvSceneFact>(),
            fact_count: FACTS as u32,
            ..NvSceneView::default()
        };

        Self {
            inner: Box::new(OwnedWidgetFrameInner {
                view: owned_view,
                _rows: rows,
                _rects: rects,
                _text_slab: text_slab,
                _children_slab: children_slab,
                _tables: tables,
                _table_slabs: table_slabs,
                _facts: facts,
                _fact_buffers: fact_buffers,
                resources,
            }),
        }
    }

    /// Borrows the heap-pinned [`NvSceneView`] ready for any language's `SceneReader::open()`.
    #[inline]
    pub fn scene_view(&self) -> &NvSceneView {
        &self.inner.view
    }

    /// Looks up a snapshotted resource payload `(kind_key, canonical_le_bytes)` by `resource_id`.
    #[inline]
    pub fn resource_payload(&self, resource_id: u32) -> Option<(u64, &[u8])> {
        let idx = self
            .inner
            .resources
            .binary_search_by_key(&resource_id, |entry| entry.id)
            .ok()?;
        let entry = &self.inner.resources[idx];
        Some((entry.kind, &entry.bytes))
    }

    /// Monotonic frame identifier of this snapshot.
    #[inline]
    pub fn frame_id(&self) -> u64 {
        self.inner.view.frame_id
    }

    /// Scene epoch of this snapshot (`>= 1`).
    #[inline]
    pub fn scene_epoch(&self) -> u32 {
        self.inner.view.scene_epoch
    }

    /// Node slot capacity of this snapshot.
    #[inline]
    pub fn node_capacity(&self) -> u32 {
        self.inner.view.node_capacity
    }

    /// Number of snapshotted resources carried by this frame.
    #[inline]
    pub fn resource_count(&self) -> usize {
        self.inner.resources.len()
    }
}

#[inline]
fn copy_raw_slab<T: Copy>(ptr: *const T, len: usize) -> RawSlab<T> {
    if len == 0 || ptr.is_null() || !ptr.is_aligned() {
        return RawSlab::empty();
    }
    // SAFETY: Caller of `snapshot_from` guarantees `ptr` is valid and aligned for `len` items.
    let slice = unsafe { core::slice::from_raw_parts(ptr, len) };
    RawSlab::from_boxed(slice.into())
}

unsafe fn copy_scene_facts(view: &NvSceneView) -> (RawBox<[NvSceneFact; FACTS]>, OwnedFactBuffers) {
    let mut scalar_vals = Box::new([0u32; FACTS]);
    let mut per_node_bytes: Vec<RawSlab<u8>> = Vec::with_capacity(FACTS);

    let src_facts: &[NvSceneFact] =
        if view.fact_count == 0 || view.facts.is_null() || !view.facts.is_aligned() {
            &[]
        } else {
            // SAFETY: Caller guarantees `view.facts` is valid and aligned for `fact_count` entries.
            unsafe { core::slice::from_raw_parts(view.facts, view.fact_count as usize) }
        };

    // Pass 1: populate all scalar values BEFORE converting `scalar_vals` to a raw pointer so no
    // later `&mut` index into the array can invalidate an earlier scalar element pointer.
    for (slot, fact) in SceneFact::ALL.into_iter().enumerate() {
        if matches!(fact.shape(), SceneFactShape::Scalar) {
            let src = src_facts.iter().find(|f| f.fact_id.0 == fact.id());
            let val = src
                .filter(|f| !f.data.is_null() && f.count == 1 && f.stride == 4)
                .and_then(|f| {
                    // SAFETY: validated 4-byte scalar buffer.
                    let bytes = unsafe { core::slice::from_raw_parts(f.data, 4) };
                    ByteReader::new(bytes).read_u32().ok()
                })
                .unwrap_or(0);
            scalar_vals[slot] = val;
        }
    }

    let scalars = RawBox::from_box(scalar_vals);
    let scalars_base = scalars.as_ptr().cast::<u32>();
    let mut facts = Box::new([NvSceneFact::default(); FACTS]);

    // Pass 2: assemble `NvSceneFact` descriptors pointing strictly into finalized raw buffers.
    for (slot, fact) in SceneFact::ALL.into_iter().enumerate() {
        match fact.shape() {
            SceneFactShape::Scalar => {
                // SAFETY: `slot < FACTS`, within the `[u32; FACTS]` allocation owned by `scalars`.
                let ptr = unsafe { scalars_base.add(slot) }.cast::<u8>();
                facts[slot] = fact.entry(1, ptr);
            }
            SceneFactShape::PerNode => {
                let src = src_facts.iter().find(|f| f.fact_id.0 == fact.id());
                let stride = fact.elem().stride() as usize;
                let count = view.node_capacity as usize;
                let byte_len = count.saturating_mul(stride);
                let owned = if byte_len == 0 {
                    RawSlab::empty()
                } else if let Some(f) = src.filter(|f| {
                    !f.data.is_null() && f.count as usize == count && f.stride as usize == stride
                }) {
                    copy_raw_slab(f.data, byte_len)
                } else {
                    RawSlab::from_boxed(vec![0u8; byte_len].into_boxed_slice())
                };
                facts[slot] = fact.entry(count as u32, owned.as_ptr());
                per_node_bytes.push(owned);
            }
        }
    }

    (
        RawBox::from_box(facts),
        OwnedFactBuffers {
            _scalars: scalars,
            _per_node_bytes: per_node_bytes.into_boxed_slice(),
        },
    )
}

fn snapshot_live_resources(store: &NodeStore) -> Box<[OwnedResourceEntry]> {
    let resources = store.resources();
    let rows = store.node_rows();
    let mut ids: Vec<u32> = Vec::new();

    for (idx, row) in rows.iter().enumerate().skip(1) {
        if !row.is_live() {
            continue;
        }
        let node = nativeview_store::NodeId::new(idx as u32, row.generation);
        for slot in store.table_slots() {
            if !store.has_slot(node, slot) {
                continue;
            }
            let Some(desc) = store.table_desc(slot) else {
                continue;
            };
            let mut mask = desc.resource_words;
            if mask == 0 {
                continue;
            }
            let Some(words) = store.words(node, slot) else {
                continue;
            };
            while mask != 0 {
                let word_idx = mask.trailing_zeros() as usize;
                mask &= mask - 1;
                if let Some(&raw_id) = words.get(word_idx)
                    && raw_id != 0
                {
                    ids.push(raw_id);
                }
            }
        }
    }

    if ids.is_empty() {
        return Box::new([]);
    }

    // Expand transitive child `ResourceId`s (e.g. `StateRules` / `ResponsiveRules`) to fixed point.
    let mut cursor = 0;
    while cursor < ids.len() {
        let rid = ResourceId(ids[cursor]);
        cursor += 1;
        for &child in resources.children_of(rid) {
            if !child.is_none() && !ids.contains(&child.0) {
                ids.push(child.0);
            }
        }
    }

    ids.sort_unstable();
    ids.dedup();

    let mut entries = Vec::with_capacity(ids.len());
    for raw_id in ids {
        let rid = ResourceId(raw_id);
        if let (Some(kind), Some(bytes)) = (resources.kind(rid), resources.payload_bytes(rid)) {
            entries.push(OwnedResourceEntry {
                id: raw_id,
                kind: kind.0,
                bytes: bytes.into(),
            });
        }
    }
    entries.into_boxed_slice()
}
