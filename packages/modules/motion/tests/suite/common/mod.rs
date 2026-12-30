//! Shared `NvSceneView` slab-reading and wire-submission helpers for declarative motion tests.

#![allow(dead_code)]

mod c_abi;

pub use c_abi::{empty_tick_hook_vtable, CAbiRuntime};

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use nativeview_abi::table::{
    NvTableView, NV_ROW_INDEX_NO_PAGE, NV_ROW_INDEX_PAGE_BITS, NV_ROW_INDEX_PAGE_LEN,
};
use nativeview_abi::{NvLayoutRect, NvNodeRow, NvSceneView};
use nativeview_engine::{InteractionTracker, LayoutRect, Viewport};
use nativeview_layout::overlay::{FittedOverlay, OverlayLimits, Size};
use nativeview_layout::{
    DynLayoutEngine, LeafMeasureHook, ParagraphStore, ResolvedBoxEdges, SizeConstraints,
    StoreLayoutEngine, SurfaceMeasure, TaffyStoreLayout, TextMeasurer, TopLayerIndex,
};
use nativeview_motion::{DeclarativeMotionHandle, DeclarativeMotionTickHook, Motion};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, NodeId, NodeStore, NvTable, Prop, RowPatchView, ScalarField, TableSlot};
use nativeview_tables::media::{ConditionalTier, MediaEnv};
use nativeview_tables::tables::{register_core_tables, ResolvedAnchorFallback};
use nv_runtime::{RuntimeBuilder, SurfaceRuntime, TickPriority};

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

pub fn assert_rect_near(actual: NvLayoutRect, expected: NvLayoutRect, eps: f32, label: &str) {
    assert!(
        (actual.x - expected.x).abs() <= eps
            && (actual.y - expected.y).abs() <= eps
            && (actual.width - expected.width).abs() <= eps
            && (actual.height - expected.height).abs() <= eps,
        "{label}: expected {expected:?}, got {actual:?} (eps={eps})"
    );
}

/// Counting wrapper over [`TaffyStoreLayout`] proving glide frames run 0 layout passes.
pub struct CountingLayoutEngine {
    inner: TaffyStoreLayout,
    layout_passes: Arc<AtomicUsize>,
}

impl StoreLayoutEngine for CountingLayoutEngine {
    fn name(&self) -> &'static str { self.inner.name() }
    fn sync_changes(&mut self, store: &NodeStore, changes: &ChangeSet) {
        self.inner.sync_changes(store, changes);
    }
    fn top_layer(&self) -> &TopLayerIndex { self.inner.top_layer() }
    fn sync_changes_with_interaction(&mut self, store: &NodeStore, changes: &ChangeSet, interaction: Option<&InteractionTracker>) {
        self.inner.sync_changes_with_interaction(store, changes, interaction);
    }
    fn compute_layout(&mut self, store: &NodeStore, root: NodeId, vp: Viewport) -> bool {
        let ran = self.inner.compute_layout(store, root, vp);
        if ran { self.layout_passes.fetch_add(1, Ordering::Relaxed); }
        ran
    }
    fn compute_layout_with_interaction(&mut self, store: &NodeStore, root: NodeId, vp: Viewport, interaction: Option<&InteractionTracker>) -> bool {
        let ran = self.inner.compute_layout_with_interaction(store, root, vp, interaction);
        if ran { self.layout_passes.fetch_add(1, Ordering::Relaxed); }
        ran
    }
    fn sync_interaction_paragraphs(&mut self, store: &NodeStore, interaction: &InteractionTracker, dirty: &[NodeId]) -> (&[NodeId], &[NodeId]) {
        self.inner.sync_interaction_paragraphs(store, interaction, dirty)
    }
    fn paragraphs(&self) -> Option<&ParagraphStore> { StoreLayoutEngine::paragraphs(&self.inner) }
    fn paragraphs_mut(&mut self) -> Option<&mut ParagraphStore> { StoreLayoutEngine::paragraphs_mut(&mut self.inner) }
    fn measure_root(&mut self, store: &NodeStore, root: NodeId, c: SizeConstraints, ideal: bool) -> SurfaceMeasure {
        self.inner.measure_root(store, root, c, ideal)
    }
    fn layout_of(&self, id: NodeId) -> Option<LayoutRect> { self.inner.layout_of(id) }
    fn changed_rects(&self) -> Option<&[NodeId]> { self.inner.changed_rects() }
    fn set_capture_box_edges(&mut self, enabled: bool) { self.inner.set_capture_box_edges(enabled); }
    fn capture_box_edges(&self) -> bool { self.inner.capture_box_edges() }
    fn box_edges_of(&self, id: NodeId) -> Option<ResolvedBoxEdges> { self.inner.box_edges_of(id) }
    fn set_text_measurer(&mut self, m: Arc<dyn TextMeasurer>) { self.inner.set_text_measurer(m); }
    fn register_measure_hook(&mut self, slot: TableSlot, hook: Arc<dyn LeafMeasureHook>) -> bool {
        self.inner.register_measure_hook(slot, hook)
    }
    fn unregister_measure_hook(&mut self, slot: TableSlot) -> bool {
        self.inner.unregister_measure_hook(slot)
    }
    fn reset(&mut self) { self.inner.reset(); }
    fn set_media_env(&mut self, env: MediaEnv) -> bool { self.inner.set_media_env(env) }
    fn media_env(&self) -> MediaEnv { self.inner.media_env() }
    fn visit_style_rules<'a>(&self, store: &'a NodeStore, id: NodeId, interaction: Option<&InteractionTracker>, f: &mut dyn FnMut(Option<ConditionalTier>, RowPatchView<'a>)) {
        self.inner.visit_style_rules(store, id, interaction, f);
    }
    fn is_show_on_hidden(&self, store: &NodeStore, id: NodeId) -> bool { self.inner.is_show_on_hidden(store, id) }
    fn responsive_epoch(&self) -> u64 { self.inner.responsive_epoch() }
    fn committed_cq_basis(&self, id: NodeId) -> (f32, f32) { self.inner.committed_cq_basis(id) }
    fn sync_overlay_anchor_fallbacks(&mut self, store: &NodeStore, overlays: &[(NodeId, ResolvedAnchorFallback)], interaction: Option<&InteractionTracker>) -> bool {
        self.inner.sync_overlay_anchor_fallbacks(store, overlays, interaction)
    }
    fn measure_overlay(&mut self, store: &NodeStore, id: NodeId, limits: &OverlayLimits, interaction: Option<&InteractionTracker>) -> Option<Size> {
        self.inner.measure_overlay(store, id, limits, interaction)
    }
    fn fit_overlay(&mut self, store: &NodeStore, id: NodeId, limits: &OverlayLimits, interaction: Option<&InteractionTracker>) -> Option<FittedOverlay> {
        self.inner.fit_overlay(store, id, limits, interaction)
    }
    fn clear_changed_rects(&mut self) { self.inner.clear_changed_rects(); }
    fn has_in_tree_anchors(&self) -> bool { self.inner.has_in_tree_anchors() }
    fn reconcile_in_tree_anchors_with_scene(&mut self, store: &NodeStore, root: NodeId, vp: Viewport, interaction: Option<&InteractionTracker>, scroll_offset: &dyn Fn(NodeId) -> (f32, f32), fixed: &[(NodeId, LayoutRect)]) -> bool {
        self.inner.reconcile_in_tree_anchors_with_scene(store, root, vp, interaction, scroll_offset, fixed)
    }
}

pub fn make_counting_runtime() -> (SurfaceRuntime, Arc<AtomicUsize>) {
    register_core_tables();
    let _ = Motion::slot();
    let passes = Arc::new(AtomicUsize::new(0));
    let engine: DynLayoutEngine = Box::new(CountingLayoutEngine {
        inner: TaffyStoreLayout::new(),
        layout_passes: Arc::clone(&passes),
    });
    let rt = RuntimeBuilder::new()
        .viewport(Viewport { width: 400.0, height: 300.0, scale_factor: 2.0 })
        .layout(engine)
        .build();
    (rt, passes)
}

/// Installs a fresh [`DeclarativeMotionTickHook`] on `rt` at [`TickPriority::MOTION`] and returns
/// its [`DeclarativeMotionHandle`] (`FrameTickRegistry` binds the slot waker during registration).
pub fn attach_declarative_motion(rt: &mut SurfaceRuntime) -> DeclarativeMotionHandle {
    let hook = DeclarativeMotionTickHook::new();
    let handle = hook.handle();
    let _ = rt
        .add_tick_hook_with_priority(TickPriority::MOTION, Box::new(hook))
        .expect("add declarative motion hook");
    handle
}
