//! Heap-pinned, `Send + Sync` owned widget frame snapshot ([`OwnedWidgetFrame`]) produced by
//! `WidgetLocalWorker`.
//!
//! Every raw pointer inside [`NveSceneView`], `NveTableView`, and `NveSceneFact` points strictly
//! into immutable heap-owned `Box<[T]>` buffers inside [`OwnedWidgetFrameInner`] (zero
//! self-referential struct pointers, zero move UB across threads).

use std::collections::BTreeMap;

use nve_abi::table::{FieldKind, NveTableView, NVE_ROW_INDEX_PAGE_LEN};
use nve_abi::{
    slab_ptr, ByteLen, NodeId as AbiNodeId, NveLayoutRect, NveNodeRow, NveSceneFact, NveSceneView,
    SceneFact, SceneFactShape, NVE_RUNTIME_SCHEMA_HASH,
};
use nve_store::{NodeStore, ResourceId};

const FACTS: usize = SceneFact::ALL.len();

struct OwnedTableSlabs {
    _rows: Box<[u32]>,
    _owners: Box<[AbiNodeId]>,
    _row_index_dir: Box<[u32]>,
    _row_index_pages: Box<[u32]>,
}

struct OwnedFactBuffers {
    _scalars: Box<[u32; FACTS]>,
    _per_node_bytes: Box<[Box<[u8]>]>,
}

struct OwnedResourceEntry {
    id: u32,
    kind: u64,
    bytes: Box<[u8]>,
}

struct OwnedWidgetFrameInner {
    // Declared FIRST so `view` drops before any heap slab it references.
    view: NveSceneView,
    _rows: Box<[NveNodeRow]>,
    _rects: Box<[NveLayoutRect]>,
    _text_slab: Box<[u8]>,
    _children_slab: Box<[u32]>,
    _tables: Box<[NveTableView]>,
    _table_slabs: Box<[OwnedTableSlabs]>,
    _facts: Box<[NveSceneFact; FACTS]>,
    _fact_buffers: OwnedFactBuffers,
    /// Sorted by `id` for O(log R) lookup via [`OwnedWidgetFrame::resource_payload`].
    resources: Box<[OwnedResourceEntry]>,
}

/// Heap-pinned, immutable, `Send + Sync` snapshot of a published widget `NveSceneView` and its
/// referenced resources.
///
/// Safe to send across threads from [`crate::WidgetLocalWorker`] without referencing the worker's
/// thread-confined `!Send` `DioxusSurface` or `NodeStore`.
pub struct OwnedWidgetFrame {
    inner: Box<OwnedWidgetFrameInner>,
}

// SAFETY: Every raw pointer stored in `inner.view`, `inner._tables`, and `inner._facts` targets an
// immutable heap-owned `Box<[T]>` allocation owned exclusively by `OwnedWidgetFrameInner`, never
// mutated after construction and dropped strictly after `view`. Moving or sharing
// `OwnedWidgetFrame` across threads never moves those heap allocations.
unsafe impl Send for OwnedWidgetFrame {}
// SAFETY: `OwnedWidgetFrame` exposes strictly shared immutable access after construction.
unsafe impl Sync for OwnedWidgetFrame {}

impl OwnedWidgetFrame {
    /// Captures a complete, self-contained heap-pinned snapshot of `view` and all resources
    /// referenced by live nodes in `store`.
    pub fn snapshot_from(store: &NodeStore, view: &NveSceneView) -> Self {
        let cap = view.node_capacity as usize;
        let rows: Box<[NveNodeRow]> = if cap == 0 || view.rows.is_null() {
            Box::new([])
        } else {
            // SAFETY: `view` is a live published `NveSceneView` with `node_capacity` rows.
            unsafe { core::slice::from_raw_parts(view.rows, cap) }.into()
        };

        let rects: Box<[NveLayoutRect]> = if cap == 0 || view.rects.is_null() {
            Box::new([])
        } else {
            // SAFETY: `view` is a live published `NveSceneView` with `node_capacity` rects.
            unsafe { core::slice::from_raw_parts(view.rects, cap) }.into()
        };

        let text_len = view.text_slab_len as usize;
        let text_slab: Box<[u8]> = if text_len == 0 || view.text_slab.is_null() {
            Box::new([])
        } else {
            // SAFETY: `view.text_slab` is valid for `text_slab_len` bytes.
            unsafe { core::slice::from_raw_parts(view.text_slab, text_len) }.into()
        };

        let children_len = view.children_slab_len as usize;
        let children_slab: Box<[u32]> = if children_len == 0 || view.children_slab.is_null() {
            Box::new([])
        } else {
            // SAFETY: `view.children_slab` is valid for `children_slab_len` u32s.
            unsafe { core::slice::from_raw_parts(view.children_slab, children_len) }.into()
        };

        let table_count = view.table_count as usize;
        let src_tables: &[NveTableView] = if table_count == 0 || view.tables.is_null() {
            &[]
        } else {
            // SAFETY: `view.tables` is valid for `table_count` entries.
            unsafe { core::slice::from_raw_parts(view.tables, table_count) }
        };

        let mut owned_tables = Vec::with_capacity(src_tables.len());
        let mut owned_table_slabs = Vec::with_capacity(src_tables.len());
        for t in src_tables {
            let word_len = (t.row_count as usize).saturating_mul(t.words as usize);
            let t_rows: Box<[u32]> = if word_len == 0 || t.rows.is_null() {
                Box::new([])
            } else {
                // SAFETY: `t.rows` holds `row_count * words` words.
                unsafe { core::slice::from_raw_parts(t.rows, word_len) }.into()
            };

            let owners: Box<[AbiNodeId]> = if t.row_count == 0 || t.owners.is_null() {
                Box::new([])
            } else {
                // SAFETY: `t.owners` holds `row_count` entries for sparse tables.
                unsafe { core::slice::from_raw_parts(t.owners, t.row_count as usize) }.into()
            };

            let dir_len = t.row_index_dir_len as usize;
            let row_index_dir: Box<[u32]> = if dir_len == 0 || t.row_index_dir.is_null() {
                Box::new([])
            } else {
                // SAFETY: `t.row_index_dir` holds `row_index_dir_len` entries.
                unsafe { core::slice::from_raw_parts(t.row_index_dir, dir_len) }.into()
            };

            let pages_len = (t.row_index_page_count as usize)
                .saturating_mul(NVE_ROW_INDEX_PAGE_LEN as usize);
            let row_index_pages: Box<[u32]> = if pages_len == 0 || t.row_index_pages.is_null() {
                Box::new([])
            } else {
                // SAFETY: `t.row_index_pages` holds `row_index_page_count * NVE_ROW_INDEX_PAGE_LEN` entries.
                unsafe { core::slice::from_raw_parts(t.row_index_pages, pages_len) }.into()
            };

            owned_tables.push(NveTableView {
                rows: slab_ptr(&t_rows),
                owners: slab_ptr(&owners),
                dirty_rows: core::ptr::null(),
                dirty_count: 0,
                row_index_dir: slab_ptr(&row_index_dir),
                row_index_pages: slab_ptr(&row_index_pages),
                ..*t
            });
            owned_table_slabs.push(OwnedTableSlabs {
                _rows: t_rows,
                _owners: owners,
                _row_index_dir: row_index_dir,
                _row_index_pages: row_index_pages,
            });
        }
        let tables = owned_tables.into_boxed_slice();
        let table_slabs = owned_table_slabs.into_boxed_slice();

        let (facts, fact_buffers) = copy_scene_facts(view);
        let resources = snapshot_live_resources(store);

        let owned_view = NveSceneView {
            schema_hash: NVE_RUNTIME_SCHEMA_HASH,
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
            command_count: 0,
            command_bytes_len: ByteLen::ZERO,
            overlay_count: 0,
            rows: slab_ptr(&rows),
            rects: slab_ptr(&rects),
            text_slab: slab_ptr(&text_slab),
            children_slab: slab_ptr(&children_slab),
            dirty_indices: core::ptr::null(),
            removed_ids: core::ptr::null(),
            tables: slab_ptr(&tables),
            scroll_offsets: core::ptr::null(),
            dirty_resources: core::ptr::null(),
            moved_indices: core::ptr::null(),
            node_to_paragraph: core::ptr::null(),
            paragraphs: core::ptr::null(),
            paragraph_runs: core::ptr::null(),
            paragraph_text: core::ptr::null(),
            commands: core::ptr::null(),
            command_bytes: core::ptr::null(),
            overlays: core::ptr::null(),
            facts: facts.as_ptr(),
            fact_count: FACTS as u32,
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

    /// Borrows the heap-pinned [`NveSceneView`] ready for any language's `SceneReader::open()`.
    #[inline]
    pub fn scene_view(&self) -> &NveSceneView {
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

fn copy_scene_facts(view: &NveSceneView) -> (Box<[NveSceneFact; FACTS]>, OwnedFactBuffers) {
    let mut facts = Box::new([NveSceneFact::default(); FACTS]);
    let mut scalars = Box::new([0u32; FACTS]);
    let mut per_node_bytes: Vec<Box<[u8]>> = Vec::with_capacity(FACTS);

    let src_facts: &[NveSceneFact] = if view.fact_count == 0 || view.facts.is_null() {
        &[]
    } else {
        // SAFETY: `view.facts` is valid for `fact_count` entries.
        unsafe { core::slice::from_raw_parts(view.facts, view.fact_count as usize) }
    };

    for (slot, fact) in SceneFact::ALL.into_iter().enumerate() {
        let src = src_facts.iter().find(|f| f.fact_id.0 == fact.id());
        match fact.shape() {
            SceneFactShape::Scalar => {
                let val = src
                    .filter(|f| !f.data.is_null() && f.count == 1 && f.stride == 4)
                    .map(|f| {
                        // SAFETY: validated 4-byte scalar buffer.
                        let bytes = unsafe { core::slice::from_raw_parts(f.data, 4) };
                        u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
                    })
                    .unwrap_or(0);
                scalars[slot] = val;
                facts[slot] = fact.entry(1, (&raw const scalars[slot]).cast::<u8>());
            }
            SceneFactShape::PerNode => {
                let stride = fact.elem().stride() as usize;
                let count = view.node_capacity as usize;
                let byte_len = count.saturating_mul(stride);
                let owned: Box<[u8]> = if byte_len == 0 {
                    Box::new([])
                } else if let Some(f) = src
                    .filter(|f| !f.data.is_null() && f.count as usize == count && f.stride as usize == stride)
                {
                    // SAFETY: `f.data` has `count * stride` bytes.
                    unsafe { core::slice::from_raw_parts(f.data, byte_len) }.into()
                } else {
                    vec![0u8; byte_len].into_boxed_slice()
                };
                let ptr = slab_ptr(&owned);
                facts[slot] = fact.entry(count as u32, ptr);
                per_node_bytes.push(owned);
            }
        }
    }

    (
        facts,
        OwnedFactBuffers {
            _scalars: scalars,
            _per_node_bytes: per_node_bytes.into_boxed_slice(),
        },
    )
}

fn snapshot_live_resources(store: &NodeStore) -> Box<[OwnedResourceEntry]> {
    let mut collected: BTreeMap<u32, (u64, Box<[u8]>)> = BTreeMap::new();
    let resources = store.resources();
    let rows = store.node_rows();

    for (idx, row) in rows.iter().enumerate().skip(1) {
        if !row.is_live() {
            continue;
        }
        let node = nve_store::NodeId::new(idx as u32, row.generation);
        for slot in store.table_slots() {
            if !store.has_slot(node, slot) {
                continue;
            }
            let Some(desc) = store.table_desc(slot) else {
                continue;
            };
            let Some(words) = store.words(node, slot) else {
                continue;
            };
            for field in desc.fields {
                if field.kind != FieldKind::Resource {
                    continue;
                }
                let Some(&raw_id) = words.get(field.word as usize) else {
                    continue;
                };
                let rid = ResourceId(raw_id);
                if rid.is_none() || collected.contains_key(&raw_id) {
                    continue;
                }
                if let (Some(kind), Some(bytes)) = (resources.kind(rid), resources.payload_bytes(rid))
                {
                    collected.insert(raw_id, (kind.0, bytes.into()));
                }
            }
        }
    }

    collected
        .into_iter()
        .map(|(id, (kind, bytes))| OwnedResourceEntry { id, kind, bytes })
        .collect::<Vec<_>>()
        .into_boxed_slice()
}
