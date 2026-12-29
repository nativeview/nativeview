//! Shared test harness for incremental `PublishOverrideBuffers` and `ScrollContainerIndex` tests.

mod basic;
mod parity;
mod regressions;

use std::sync::{Arc, Mutex};

use nativeview_abi::table::{
    NvTableView, NV_ROW_INDEX_NO_PAGE, NV_ROW_INDEX_PAGE_BITS, NV_ROW_INDEX_PAGE_LEN,
};
use nativeview_abi::{
    ColorRgba, FrameId, NodeId, NvLayoutRect, NvSceneView, NvScrollContainer, NvScrollOffset,
    ValidatedEvents,
};
use nativeview_engine::{NodePublishOverride, ScenePublishOverrides, Viewport};
use nativeview_store::{ChangeSet, NodeStore, NvTable, TableSlot, Transaction, SEMANTIC_COLOR_COUNT};
use nv_runtime::{AppFrame, FrameTickHook, RuntimeApp, SlotWaker, SurfaceRuntime, TickDemand};

pub(super) const VP: Viewport = Viewport { width: 800.0, height: 600.0, scale_factor: 1.0 };
pub(super) type PendingTx = Arc<Mutex<Option<Box<dyn FnOnce(&mut Transaction<'_>) + Send>>>>;

pub(super) fn palette(
    bg: ColorRgba,
    fg: ColorRgba,
    border: ColorRgba,
) -> [ColorRgba; SEMANTIC_COLOR_COUNT] {
    let mut c = [ColorRgba::TRANSPARENT; SEMANTIC_COLOR_COUNT];
    c[0] = bg;
    c[1] = fg;
    c[2] = border;
    c
}

pub(super) fn find_table(view: &NvSceneView, slot: TableSlot) -> Option<&NvTableView> {
    if view.table_count == 0 || view.tables.is_null() {
        return None;
    }
    // SAFETY: `view` borrows a live `SceneReadGuard` with `table_count` entries.
    let tables = unsafe { std::slice::from_raw_parts(view.tables, view.table_count as usize) };
    tables.iter().find(|t| t.slot == slot.0 as u32)
}

pub(super) fn read_table_set(view: &NvSceneView, id: NodeId) -> Option<[u32; 4]> {
    let idx = id.index();
    if idx >= view.node_capacity as usize || view.rows.is_null() {
        return None;
    }
    // SAFETY: `idx < view.node_capacity` under the active read guard.
    let row = unsafe { &*view.rows.add(idx) };
    Some(row.table_set)
}

pub(super) fn read_dirty_owners(view: &NvSceneView, slot: TableSlot) -> Vec<NodeId> {
    let Some(tv) = find_table(view, slot) else {
        return Vec::new();
    };
    if tv.dirty_count == 0 || tv.dirty_owners.is_null() {
        return Vec::new();
    }
    // SAFETY: `tv.dirty_owners` borrows the active scene guard for `tv.dirty_count` entries.
    unsafe { std::slice::from_raw_parts(tv.dirty_owners, tv.dirty_count as usize) }.to_vec()
}

pub(super) fn read_detached_owners(view: &NvSceneView, slot: TableSlot) -> Vec<NodeId> {
    let Some(tv) = find_table(view, slot) else {
        return Vec::new();
    };
    if tv.detached_count == 0 || tv.detached_owners.is_null() {
        return Vec::new();
    }
    // SAFETY: `tv.detached_owners` borrows the active scene guard for `tv.detached_count` entries.
    unsafe { std::slice::from_raw_parts(tv.detached_owners, tv.detached_count as usize) }.to_vec()
}

pub(super) fn read_words<T: NvTable>(view: &NvSceneView, id: NodeId) -> Option<Vec<u32>> {
    let idx = id.index();
    if idx >= view.node_capacity as usize || view.rows.is_null() {
        return None;
    }
    // SAFETY: `idx < view.node_capacity` under the active read guard.
    let row = unsafe { &*view.rows.add(idx) };
    let s = T::slot().0 as usize;
    if (row.table_set[s >> 5] & (1u32 << (s & 31))) == 0 {
        return None;
    }
    let tv = find_table(view, T::slot())?;
    let w = tv.words as usize;
    if tv.owners.is_null() {
        if idx >= tv.row_count as usize || tv.rows.is_null() {
            return None;
        }
        // SAFETY: dense table exposes `row_count * w` contiguous `u32` words.
        let rows = unsafe { std::slice::from_raw_parts(tv.rows, tv.row_count as usize * w) };
        return Some(rows[idx * w..(idx + 1) * w].to_vec());
    }
    let dir_slot = idx >> NV_ROW_INDEX_PAGE_BITS;
    if dir_slot >= tv.row_index_dir_len as usize || tv.row_index_dir.is_null() {
        return None;
    }
    // SAFETY: sparse directory has `row_index_dir_len` entries.
    let dir = unsafe { std::slice::from_raw_parts(tv.row_index_dir, tv.row_index_dir_len as usize) };
    let page = dir[dir_slot];
    if page == NV_ROW_INDEX_NO_PAGE || tv.row_index_pages.is_null() {
        return None;
    }
    let plen = NV_ROW_INDEX_PAGE_LEN as usize;
    // SAFETY: sparse pages slab has `row_index_page_count * plen` entries.
    let pages = unsafe {
        std::slice::from_raw_parts(tv.row_index_pages, tv.row_index_page_count as usize * plen)
    };
    let r = pages.get((page as usize) * plen + (idx & (plen - 1)))?.checked_sub(1)? as usize;
    if r >= tv.row_count as usize || tv.rows.is_null() {
        return None;
    }
    // SAFETY: `r < tv.row_count` under the active read guard.
    let rows = unsafe { std::slice::from_raw_parts(tv.rows, tv.row_count as usize * w) };
    Some(rows[r * w..(r + 1) * w].to_vec())
}

pub(super) struct ScriptedApp {
    store: NodeStore,
    changes: ChangeSet,
    pending: PendingTx,
    initial_pending: bool,
}

impl ScriptedApp {
    pub(super) fn new(store: NodeStore, changes: ChangeSet) -> (Self, PendingTx) {
        let pending: PendingTx = Arc::new(Mutex::new(None));
        (Self { store, changes, pending: Arc::clone(&pending), initial_pending: true }, pending)
    }
}

impl RuntimeApp for ScriptedApp {
    fn direct_store(&self) -> Option<&NodeStore> { Some(&self.store) }
    fn direct_store_mut(&mut self) -> Option<&mut NodeStore> { Some(&mut self.store) }
    fn dispatch_events(&mut self, _: ValidatedEvents<'_>) -> bool { false }
    fn poll_async_work(&mut self) -> bool {
        self.initial_pending || self.pending.lock().expect("lock pending").is_some()
    }
    fn render_frame(&mut self, _: FrameId) -> AppFrame<'_> {
        if self.initial_pending {
            self.initial_pending = false;
            return AppFrame::Direct { changes: &self.changes };
        }
        if let Some(f) = self.pending.lock().expect("lock pending").take() {
            let mut tx = self.store.tx();
            f(&mut tx);
            tx.commit_into(&mut self.changes);
            return AppFrame::Direct { changes: &self.changes };
        }
        AppFrame::Clean
    }
}

type PendingTickTx = Box<dyn FnOnce(&mut Transaction<'_>) + Send>;

#[derive(Default)]
pub(super) struct HookState {
    pub(super) containers: Vec<NvScrollContainer>,
    pub(super) layout_box_kinds: Vec<u8>,
    pub(super) overrides: Vec<NodePublishOverride>,
    pub(super) settled_visual: Vec<NodeId>,
    pub(super) settled_transform: Vec<NodeId>,
    pub(super) settled_typography: Vec<NodeId>,
    pub(super) pending_tick_tx: Option<PendingTickTx>,
    pub(super) dirty: bool,
    pub(super) waker: Option<SlotWaker>,
}

impl HookState {
    pub(super) fn set_overrides(&mut self, overrides: Vec<NodePublishOverride>) {
        self.overrides = overrides;
        self.dirty = true;
        if let Some(w) = &self.waker {
            w.wake();
        }
    }

    pub(super) fn set_overrides_and_settled(
        &mut self,
        overrides: Vec<NodePublishOverride>,
        settled_visual: Vec<NodeId>,
        settled_transform: Vec<NodeId>,
        settled_typography: Vec<NodeId>,
    ) {
        self.overrides = overrides;
        self.settled_visual = settled_visual;
        self.settled_transform = settled_transform;
        self.settled_typography = settled_typography;
        self.dirty = true;
        if let Some(w) = &self.waker {
            w.wake();
        }
    }

    pub(super) fn schedule_tick_tx(
        &mut self,
        f: impl FnOnce(&mut Transaction<'_>) + Send + 'static,
    ) {
        self.pending_tick_tx = Some(Box::new(f));
        self.dirty = true;
        if let Some(w) = &self.waker {
            w.wake();
        }
    }
}

pub(super) struct TestHook {
    pub(super) state: Arc<Mutex<HookState>>,
    pub(super) capture_containers: bool,
}

impl FrameTickHook for TestHook {
    fn demand(&self) -> TickDemand {
        let st = self.state.lock().expect("lock state");
        if st.dirty || st.pending_tick_tx.is_some() {
            TickDemand::NextFrame
        } else {
            TickDemand::Idle
        }
    }
    fn bind_waker(&mut self, waker: SlotWaker) {
        self.state.lock().expect("lock state").waker = Some(waker);
    }
    fn has_publish_overrides(&self) -> bool {
        let st = self.state.lock().expect("lock state");
        !st.overrides.is_empty()
            || !st.settled_visual.is_empty()
            || !st.settled_transform.is_empty()
            || !st.settled_typography.is_empty()
    }
    fn take_publish_dirty(&mut self) -> bool {
        let mut st = self.state.lock().expect("lock state");
        let was = st.dirty;
        st.dirty = false;
        was
    }
    fn on_layout(
        &mut self,
        _: &NodeStore,
        _: &[NvLayoutRect],
        box_kinds: &[u8],
        _: u32,
    ) -> TickDemand {
        let mut st = self.state.lock().expect("lock state");
        st.layout_box_kinds.clear();
        st.layout_box_kinds.extend_from_slice(box_kinds);
        TickDemand::Idle
    }
    fn on_scroll(
        &mut self,
        _: &NodeStore,
        _: &[NvScrollOffset],
        containers: &[NvScrollContainer],
    ) -> TickDemand {
        if self.capture_containers {
            let mut st = self.state.lock().expect("lock state");
            st.containers.clear();
            st.containers.extend_from_slice(containers);
        }
        TickDemand::Idle
    }
    fn tick(&mut self, tx: &mut Transaction<'_>, _: f32, _: u64) -> TickDemand {
        if let Some(f) = self.state.lock().expect("lock state").pending_tick_tx.take() {
            f(tx);
        }
        TickDemand::Idle
    }
    fn collect_publish_overrides(&mut self, out: &mut ScenePublishOverrides) {
        let mut st = self.state.lock().expect("lock state");
        for entry in &st.overrides {
            out.entries.push(*entry);
        }
        out.settled_visual.append(&mut st.settled_visual);
        out.settled_transform.append(&mut st.settled_transform);
        out.settled_typography.append(&mut st.settled_typography);
    }
}

pub(super) fn step(
    rt: &mut SurfaceRuntime,
    pending: &PendingTx,
    f: impl FnOnce(&mut Transaction<'_>) + Send + 'static,
) {
    *pending.lock().expect("lock pending") = Some(Box::new(f));
    assert!(rt.tick(0.016).expect("tick"));
}
