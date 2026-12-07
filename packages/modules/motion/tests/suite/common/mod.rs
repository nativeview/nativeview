//! Shared `NvSceneView` slab-reading and wire-submission helpers for declarative motion tests.

#![allow(dead_code)]

use nativeview_abi::table::{
    NvTableView, NV_ROW_INDEX_NO_PAGE, NV_ROW_INDEX_PAGE_BITS, NV_ROW_INDEX_PAGE_LEN,
};
use nativeview_abi::{NvLayoutRect, NvNodeRow, NvSceneView};
use nativeview_engine::Viewport;
use nativeview_motion::Motion;
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, Prop, ScalarField};
use nativeview_tables::tables::register_core_tables;
use nv_runtime::{RuntimeBuilder, SurfaceRuntime};

pub fn scene_rows(v: &NvSceneView) -> &[NvNodeRow] {
    if v.node_capacity == 0 || v.rows.is_null() {
        return &[];
    }
    // SAFETY: `v` is borrowed from a live `SceneReadGuard` locking published slabs.
    unsafe { core::slice::from_raw_parts(v.rows, v.node_capacity as usize) }
}

pub fn scene_dirty_indices(v: &NvSceneView) -> &[u32] {
    if v.dirty_count == 0 || v.dirty_indices.is_null() {
        return &[];
    }
    // SAFETY: `v` is borrowed from a live `SceneReadGuard` locking published slabs.
    unsafe { core::slice::from_raw_parts(v.dirty_indices, v.dirty_count as usize) }
}

pub fn scene_moved_indices(v: &NvSceneView) -> &[u32] {
    if v.moved_count == 0 || v.moved_indices.is_null() {
        return &[];
    }
    // SAFETY: `v` is borrowed from a live `SceneReadGuard` locking published slabs.
    unsafe { core::slice::from_raw_parts(v.moved_indices, v.moved_count as usize) }
}

pub fn scene_rect(v: &NvSceneView, node: NodeId) -> Option<NvLayoutRect> {
    if v.node_capacity == 0 || v.rects.is_null() || node.index() >= v.node_capacity as usize {
        return None;
    }
    // SAFETY: `v` is borrowed from a live `SceneReadGuard` locking `rects` for `node_capacity`.
    let rects = unsafe { core::slice::from_raw_parts(v.rects, v.node_capacity as usize) };
    Some(rects[node.index()])
}

pub fn find_table<T: NvTable>(v: &NvSceneView) -> Option<&NvTableView> {
    if v.table_count == 0 || v.tables.is_null() {
        return None;
    }
    // SAFETY: `v` is borrowed from a live `SceneReadGuard` locking published slabs.
    let tables = unsafe { core::slice::from_raw_parts(v.tables, v.table_count as usize) };
    let slot = T::slot().0 as u32;
    tables.iter().find(|tv| tv.slot == slot)
}

pub fn node_has_table<T: NvTable>(v: &NvSceneView, node: NodeId) -> bool {
    let rows = scene_rows(v);
    let Some(row) = rows.get(node.index()) else {
        return false;
    };
    let s = T::slot().0 as usize;
    (row.table_set[s >> 5] & (1u32 << (s & 31))) != 0
}

pub fn read_table_row<T: NvTable>(v: &NvSceneView, node: NodeId) -> Option<&[u32]> {
    if !node_has_table::<T>(v, node) {
        return None;
    }
    let tv = find_table::<T>(v)?;
    let w = tv.words as usize;
    if tv.row_count == 0 || tv.rows.is_null() || w == 0 {
        return None;
    }
    // SAFETY: `tv` belongs to a live `SceneReadGuard`; `rows` holds `row_count * words` words.
    let rows = unsafe { core::slice::from_raw_parts(tv.rows, tv.row_count as usize * w) };
    let r = if tv.owners.is_null() {
        let idx = node.index();
        if idx >= tv.row_count as usize {
            return None;
        }
        idx
    } else {
        // SAFETY: `row_index_dir`, `row_index_pages`, and `owners` are valid for the guard lifetime.
        let dir =
            unsafe { core::slice::from_raw_parts(tv.row_index_dir, tv.row_index_dir_len as usize) };
        let page_len = NV_ROW_INDEX_PAGE_LEN as usize;
        // SAFETY: `row_index_pages` holds `row_index_page_count * page_len` words.
        let pages = unsafe {
            core::slice::from_raw_parts(
                tv.row_index_pages,
                tv.row_index_page_count as usize * page_len,
            )
        };
        let dir_slot = node.index() >> NV_ROW_INDEX_PAGE_BITS;
        let page = *dir.get(dir_slot)?;
        if page == NV_ROW_INDEX_NO_PAGE {
            return None;
        }
        let row_plus_one =
            *pages.get(page as usize * page_len + (node.index() & (page_len - 1)))?;
        let r = row_plus_one.checked_sub(1)? as usize;
        // SAFETY: `owners` holds `row_count` entries for the guard lifetime.
        let owners = unsafe { core::slice::from_raw_parts(tv.owners, tv.row_count as usize) };
        if owners.get(r).copied() != Some(node) {
            return None;
        }
        r
    };
    Some(&rows[r * w..(r + 1) * w])
}

pub fn read_prop<T: NvTable, V: ScalarField>(
    v: &NvSceneView,
    node: NodeId,
    prop: Prop<T, V>,
) -> Option<V> {
    let row = read_table_row::<T>(v, node)?;
    Some(prop.get(row))
}

pub fn table_dirty_owners<T: NvTable>(v: &NvSceneView) -> &[NodeId] {
    let Some(tv) = find_table::<T>(v) else {
        return &[];
    };
    if tv.dirty_count == 0 || tv.dirty_owners.is_null() {
        return &[];
    }
    // SAFETY: `dirty_owners` holds `dirty_count` entries for the guard lifetime.
    unsafe { core::slice::from_raw_parts(tv.dirty_owners, tv.dirty_count as usize) }
}

pub fn table_detached_owners<T: NvTable>(v: &NvSceneView) -> &[NodeId] {
    let Some(tv) = find_table::<T>(v) else {
        return &[];
    };
    if tv.detached_count == 0 || tv.detached_owners.is_null() {
        return &[];
    }
    // SAFETY: `detached_owners` holds `detached_count` entries for the guard lifetime.
    unsafe { core::slice::from_raw_parts(tv.detached_owners, tv.detached_count as usize) }
}

pub fn submit_delta(
    src: &NodeStore,
    changes: &ChangeSet,
    enc: &mut WireEncoder,
    buf: &mut Vec<u8>,
    rt: &mut SurfaceRuntime,
) {
    buf.clear();
    enc.encode(src, changes, buf);
    rt.submit_nv02(buf).expect("submit_nv02");
}

pub fn make_runtime() -> SurfaceRuntime {
    register_core_tables();
    let _ = Motion::slot();
    RuntimeBuilder::new()
        .viewport(Viewport {
            width: 400.0,
            height: 300.0,
            scale_factor: 2.0,
        })
        .build()
}
