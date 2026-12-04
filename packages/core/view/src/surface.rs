//! [`ReactiveSurface`]: owns the pinned `NodeStore`, `ReactiveRuntime` (`FlushMode::Manual`),
//! `ChildGroupTree`, `EventRegistry`, `StyleOverrideMask` table, optional `HotPatchIndex`, and
//! drives the strict `poll_work` / `wait_for_work` / `reconcile` / `dispatch_events` lifecycle.

use core::cell::Cell;
use core::ptr::NonNull;
use core::task::Waker;
use std::cell::RefCell;
use std::rc::Rc;

use nativeview_abi::{FrameId, SurfaceId};
#[cfg(feature = "hot-reload")]
use nativeview_engine::HotPatchMsg;
use nativeview_engine::{BackendApplyStats, BackendError, LayoutRect, StoreBackend, WakeCallback};
#[cfg(feature = "hot-reload")]
use nativeview_hot_reload::{HotPatchIndex, PendingHotPatchQueue};
use nativeview_reactive::{
    flush_with_payload, ConflictPolicy, FlushMode, ReactiveRuntime, ScopeId, SharedAtomBridge,
    SnapshotError, StateSlab, WaitForWork,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, NodeId, NodeSlotTable, NodeStore, ValidatedEvents};
use nativeview_style::StyleOverrideMask;
use smallvec::SmallVec;

#[cfg(any(test, feature = "probe"))]
use crate::context::RenderProbe;
use crate::context::{ChildTarget, MountCx, NodeRectRegistry, PayloadCarrier, PostMountEntry};
use crate::events::EventRegistry;
use crate::region::{ChildGroupTree, RegionId};
use crate::view::{AnyView, View};

type ActiveCxCell = Rc<Cell<Option<NonNull<MountCx<'static>>>>>;

/// RAII guard binding `active_cx_ptr` strictly for the stack frame of `flush_with_payload` so
/// `ReactiveRuntime`'s `end_of_wave_hook` commits `dirty_parents` between waves safely.
struct ActiveCxGuard {
    cell: ActiveCxCell,
}

impl ActiveCxGuard {
    /// # Safety
    /// `ptr` must remain valid and unaliased whenever `end_of_wave_hook` fires until this guard
    /// drops.
    #[inline]
    unsafe fn bind(cell: &ActiveCxCell, ptr: NonNull<MountCx<'static>>) -> Self {
        cell.set(Some(ptr));
        Self {
            cell: Rc::clone(cell),
        }
    }
}

impl Drop for ActiveCxGuard {
    #[inline]
    fn drop(&mut self) {
        self.cell.set(None);
    }
}

/// Top-level `NodeStore`-native reactive UI surface replacing VDOM-based surfaces.
pub struct ReactiveSurface {
    surface_id: SurfaceId,
    store: Box<NodeStore>,
    runtime: ReactiveRuntime,
    shared_bridge: SharedAtomBridge,
    regions: ChildGroupTree,
    events: EventRegistry,
    style_overrides: NodeSlotTable<StyleOverrideMask>,
    node_scopes: NodeSlotTable<ScopeId>,
    post_mount: Vec<PostMountEntry>,
    node_rects: NodeRectRegistry,
    #[cfg(feature = "hot-reload")]
    hot_patches: HotPatchIndex,
    #[cfg(feature = "hot-reload")]
    pending_hot_patches: PendingHotPatchQueue,
    last_changes: ChangeSet,
    wire_encoder: WireEncoder,
    wire_buf: Vec<u8>,
    active_cx_ptr: ActiveCxCell,
    root_mounted: bool,
    root_factory: Option<Box<dyn FnOnce() -> AnyView>>,
    #[cfg(any(test, feature = "probe"))]
    probe: RenderProbe,
}

impl ReactiveSurface {
    /// Creates a new [`ReactiveSurface`] with `FlushMode::Manual` and deferred Frame-0 mount on
    /// the first [`Self::reconcile`].
    pub fn new<V: View + 'static>(
        surface_id: SurfaceId,
        root: impl FnOnce() -> V + 'static,
    ) -> Self {
        let runtime = ReactiveRuntime::with_flush_mode(FlushMode::Manual);
        let shared_bridge = SharedAtomBridge::new(surface_id);
        let active_cx_ptr: ActiveCxCell = Rc::new(Cell::new(None));

        {
            let _enter = runtime.enter();
            shared_bridge.install_in_scope(ScopeId::ROOT);
        }

        let ptr_for_eow = Rc::clone(&active_cx_ptr);
        runtime.set_end_of_wave_hook(Some(Rc::new(RefCell::new(move || {
            if let Some(mut ptr) = ptr_for_eow.get() {
                // SAFETY: `end_of_wave_hook` runs strictly between waves inside
                // `flush_with_payload` after the preceding effect has returned and dropped its
                // `&mut MountCx<'_>` borrow, while `ActiveCxGuard` guarantees `ptr` is live.
                let cx: &mut MountCx<'_> = unsafe { ptr.as_mut() };
                cx.commit_dirty_parents();
            }
        }))));

        Self {
            surface_id,
            store: Box::new(NodeStore::new()),
            runtime,
            shared_bridge,
            regions: ChildGroupTree::new(),
            events: EventRegistry::new(),
            style_overrides: NodeSlotTable::new(),
            node_scopes: NodeSlotTable::new(),
            post_mount: Vec::new(),
            node_rects: NodeRectRegistry::default(),
            #[cfg(feature = "hot-reload")]
            hot_patches: HotPatchIndex::new(),
            #[cfg(feature = "hot-reload")]
            pending_hot_patches: PendingHotPatchQueue::new(),
            last_changes: ChangeSet::default(),
            wire_encoder: WireEncoder::default(),
            wire_buf: Vec::new(),
            active_cx_ptr,
            root_mounted: false,
            root_factory: Some(Box::new(move || AnyView::new(root()))),
            #[cfg(any(test, feature = "probe"))]
            probe: RenderProbe::default(),
        }
    }

    /// Creates a new [`ReactiveSurface`] with a pre-loaded `StateSlab` snapshot staged for
    /// zero-copy Frame-0 adoption before the root view mounts.
    pub fn with_state_snapshot<V: View + 'static>(
        surface_id: SurfaceId,
        snapshot: &[u8],
        root: impl FnOnce() -> V + 'static,
    ) -> Result<Self, SnapshotError> {
        let surface = Self::new(surface_id, root);
        surface.load_state_snapshot(snapshot)?;
        Ok(surface)
    }

    /// One-shot convenience helper mounting `root` and reconciling Frame 1 into a fresh
    /// [`NodeStore`] (ideal for synchronous SSR / snapshot testing).
    pub fn render_to_store<V: View + 'static>(root: impl FnOnce() -> V + 'static) -> NodeStore {
        let mut surface = Self::new(SurfaceId::ROOT, root);
        let _ = surface.reconcile(1);
        // Clone-free snapshot extraction via `NV02` roundtrip is unnecessary; simply decode or
        // clone is avoided by moving out? `Drop` needs `store`, so rebuild a clean replica via
        // `WireEncoder`/`WireDecoder` or expose `into_store`!
        let mut bytes = Vec::new();
        surface.wire_encoder.reset();
        surface.wire_encoder.encode(&surface.store, &surface.last_changes, &mut bytes);
        let mut replica = NodeStore::new();
        let mut decoder = nativeview_store::wire::WireDecoder::default();
        let mut tx = replica.tx();
        let _ = decoder.apply(&mut tx, &bytes);
        let mut changes = ChangeSet::default();
        tx.commit_into(&mut changes);
        replica
    }

    #[inline]
    pub fn surface_id(&self) -> SurfaceId {
        self.surface_id
    }

    #[inline]
    pub fn store(&self) -> &NodeStore {
        &self.store
    }

    #[inline]
    pub fn store_mut(&mut self) -> &mut NodeStore {
        &mut self.store
    }

    #[inline]
    pub fn is_mounted(&self) -> bool {
        self.root_mounted
    }

    #[inline]
    pub fn last_changes(&self) -> &ChangeSet {
        &self.last_changes
    }

    #[inline]
    pub fn runtime(&self) -> &ReactiveRuntime {
        &self.runtime
    }

    #[inline]
    pub fn shared_bridge(&self) -> &SharedAtomBridge {
        &self.shared_bridge
    }

    #[inline]
    pub fn set_wake_sink(&self, cb: WakeCallback) {
        self.shared_bridge.set_wake_sink(cb);
    }

    #[inline]
    pub fn clear_wake_sink(&self) {
        self.shared_bridge.clear_wake_sink();
    }

    /// Number of parent containers currently using dynamic `ChildGroup` regions (0 for purely
    /// static trees).
    #[inline]
    pub fn dynamic_parent_count(&self) -> usize {
        self.regions.dynamic_parent_count()
    }

    #[cfg(any(test, feature = "probe"))]
    #[inline]
    pub fn probe(&self) -> RenderProbe {
        self.probe
    }

    /// Runs `f` with this surface's [`ReactiveRuntime`] entered on the current thread (useful for
    /// writing signals or querying state from host loops or tests).
    #[inline]
    pub fn run_in_runtime<R>(&self, f: impl FnOnce() -> R) -> R {
        self.runtime.run(f)
    }

    /// Polls ready async tasks and drain hooks (`SharedAtomBridge`) and arms `waker` **without**
    /// opening a `NodeStore` `Transaction`. Returns `true` iff [`Self::reconcile`] has work.
    pub fn poll_work(&mut self, waker: &Waker) -> bool {
        let external = !self.root_mounted
            || self.regions.has_dirty_parents()
            || !self.post_mount.is_empty()
            || self.has_pending_hot_patches();
        self.runtime.set_external_dirty(external);
        self.runtime.poll_work(waker)
    }

    /// Strictly arm-only, cancellation-safe future resolving when background wakes, ready tasks,
    /// or dirty UI work become available.
    #[inline]
    pub fn wait_for_work(&self) -> WaitForWork {
        self.runtime.wait_for_work()
    }

    #[inline]
    fn has_pending_hot_patches(&self) -> bool {
        #[cfg(feature = "hot-reload")]
        {
            !self.pending_hot_patches.is_empty()
        }
        #[cfg(not(feature = "hot-reload"))]
        {
            false
        }
    }

    /// Reconciles pending reactive effects, batched `dirty_parents`, optional hot patches, and
    /// connected `on_post_mount` hooks inside a single `NodeStore` `Transaction`.
    pub fn reconcile(&mut self, _frame_id: u64) -> &ChangeSet {
        let _enter = self.runtime.enter();
        let _ = self.shared_bridge.sync_dirty();

        let tx = self.store.tx();
        let mut mount_cx = MountCx {
            tx,
            regions: &mut self.regions,
            events: &mut self.events,
            style_overrides: &mut self.style_overrides,
            node_scopes: &mut self.node_scopes,
            post_mount: &mut self.post_mount,
            node_rects: &mut self.node_rects,
            #[cfg(feature = "hot-reload")]
            hot_patches: &mut self.hot_patches,
            #[cfg(any(test, feature = "probe"))]
            probe: &mut self.probe,
        };

        if !self.root_mounted {
            self.root_mounted = true;
            if let Some(factory) = self.root_factory.take() {
                let root_view = factory();
                let mut buf: SmallVec<[NodeId; 8]> = SmallVec::new();
                let mut promoted: Option<RegionId> = None;
                {
                    let mut root_target = ChildTarget::direct(NodeId::ROOT, &mut buf, &mut promoted);
                    root_view.mount(&mut mount_cx, &mut root_target);
                }
                if promoted.is_some() {
                    mount_cx.regions.mark_parent_dirty(NodeId::ROOT);
                } else if !buf.is_empty() {
                    mount_cx.tx.set_children(NodeId::ROOT, &buf);
                }
            }
        }

        // Flush reactive waves with `&mut MountCx` payload and end-of-wave `dirty_parents` commits.
        {
            // SAFETY: `carrier` and `eow_guard` live strictly inside this block and are dropped
            // before `mount_cx` is accessed directly again below.
            let mut carrier = unsafe { PayloadCarrier::from_mut(&mut mount_cx) };
            let cx_ptr = NonNull::from(&mut mount_cx).cast::<MountCx<'static>>();
            // SAFETY: `_eow_guard` drops before `mount_cx` is borrowed again, and
            // `end_of_wave_hook` runs only between effects when `carrier` is unborrowed.
            let _eow_guard = unsafe { ActiveCxGuard::bind(&self.active_cx_ptr, cx_ptr) };
            let res = flush_with_payload(&mut carrier);
            #[cfg(any(test, feature = "probe"))]
            {
                let _ = res;
            }
            #[cfg(not(any(test, feature = "probe")))]
            {
                let _ = res;
            }
        }

        mount_cx.commit_dirty_parents();

        #[cfg(feature = "hot-reload")]
        {
            let _ = self
                .pending_hot_patches
                .apply_all(mount_cx.hot_patches, &mut mount_cx.tx);
        }

        mount_cx.drain_post_mount_hooks();

        // If post-mount hooks dirtied signals or parents, flush once more cleanly in this frame.
        if self.runtime.has_dirty_work() || mount_cx.regions.has_dirty_parents() {
            {
                // SAFETY: same synchronous stack-bounded guarantee as above.
                let mut carrier = unsafe { PayloadCarrier::from_mut(&mut mount_cx) };
                let cx_ptr = NonNull::from(&mut mount_cx).cast::<MountCx<'static>>();
                // SAFETY: `_eow_guard` drops before `mount_cx` is borrowed again, and
                // `end_of_wave_hook` runs only between effects when `carrier` is unborrowed.
                let _eow_guard = unsafe { ActiveCxGuard::bind(&self.active_cx_ptr, cx_ptr) };
                let _ = flush_with_payload(&mut carrier);
            }
            mount_cx.commit_dirty_parents();
        }

        mount_cx.tx.commit_into(&mut self.last_changes);
        self.runtime.set_external_dirty(false);
        &self.last_changes
    }

    /// Convenience wrapper accepting [`FrameId`].
    #[inline]
    pub fn reconcile_frame(&mut self, frame_id: FrameId) -> &ChangeSet {
        self.reconcile(frame_id.0)
    }

    /// Reconciles `frame_id` and commits directly into `backend` with zero wire serialization.
    #[inline]
    pub fn commit_to<B: StoreBackend>(
        &mut self,
        frame_id: FrameId,
        backend: &mut B,
    ) -> Result<BackendApplyStats, BackendError> {
        let _ = self.reconcile(frame_id.0);
        backend.commit(&self.store, &self.last_changes)
    }

    /// Reconciles `frame_id` and encodes the resulting `ChangeSet` into `out` as `NV02` wire bytes.
    pub fn render_nv02(&mut self, frame_id: u64, out: &mut Vec<u8>) {
        let _ = self.reconcile(frame_id);
        out.clear();
        self.wire_encoder
            .encode(&self.store, &self.last_changes, out);
    }

    /// Reconciles `frame_id` and returns a borrowed `NV02` slice valid until the next frame.
    pub fn render_nv02_slice(&mut self, frame_id: u64) -> &[u8] {
        let _ = self.reconcile(frame_id);
        self.wire_buf.clear();
        self.wire_encoder
            .encode(&self.store, &self.last_changes, &mut self.wire_buf);
        &self.wire_buf
    }

    /// Resets the `NV02` wire encoder so the next frame re-declares all tables.
    #[inline]
    pub fn reset_wire_encoder(&mut self) {
        self.wire_encoder.reset();
    }

    /// Dispatches a validated event batch against this surface (zero heap allocations on steady
    /// state bubbling; buffers re-entrant dispatches into reusable `EventBatchBuf`).
    pub fn dispatch_events(&mut self, events: ValidatedEvents<'_>) -> bool {
        let _enter = self.runtime.enter();
        self.events.dispatch_batch(
            &self.store,
            &mut self.node_rects,
            events,
            #[cfg(any(test, feature = "probe"))]
            &mut self.probe,
        )
    }

    /// Takes the close-request flag from the last [`Self::dispatch_events`].
    #[inline]
    pub fn take_close_request(&mut self) -> bool {
        self.events.take_close_request()
    }

    /// Takes the unconsumed-key flag from the last [`Self::dispatch_events`].
    #[inline]
    pub fn take_unconsumed_key(&mut self) -> bool {
        self.events.take_unconsumed_key()
    }

    /// Pushes a laid-out [`LayoutRect`] directly to any [`crate::use_node_rect`] observers bound
    /// to `node`.
    #[inline]
    pub fn set_node_rect(&mut self, node: NodeId, rect: LayoutRect) -> bool {
        let _enter = self.runtime.enter();
        self.node_rects.update_rect(node, rect)
    }

    // -----------------------------------------------------------------------
    // Hot-Reload Helpers (`feature = "hot-reload"`)
    // -----------------------------------------------------------------------

    #[cfg(feature = "hot-reload")]
    #[inline]
    pub fn enqueue_hot_patch(&mut self, patch: &HotPatchMsg) -> bool {
        let ok = self.pending_hot_patches.push(patch);
        if ok {
            self.runtime.set_external_dirty(true);
        }
        ok
    }

    #[cfg(feature = "hot-reload")]
    pub fn apply_hot_patch_now(&mut self, patch: &HotPatchMsg) -> bool {
        let mut tx = self.store.tx();
        let applied = self.hot_patches.apply_hot_patch_now(&mut tx, patch);
        tx.commit_into(&mut self.last_changes);
        applied
    }

    #[cfg(feature = "hot-reload")]
    #[inline]
    pub fn hot_patch_index(&self) -> &HotPatchIndex {
        &self.hot_patches
    }

    // -----------------------------------------------------------------------
    // StateSlab Snapshot / Hot-Reload Staging Helpers
    // -----------------------------------------------------------------------

    #[inline]
    pub fn with_state_slab<R>(&self, f: impl FnOnce(&StateSlab) -> R) -> R {
        self.runtime.with_state_slab(f)
    }

    #[inline]
    pub fn with_state_slab_mut<R>(&self, f: impl FnOnce(&mut StateSlab) -> R) -> R {
        self.runtime.with_state_slab_mut(f)
    }

    #[inline]
    pub fn dump_all_state(&self) -> Vec<u8> {
        self.runtime.dump_all_state()
    }

    #[inline]
    pub fn dump_persisted_state(&self) -> Vec<u8> {
        self.runtime.dump_persisted_state()
    }

    #[inline]
    pub fn load_state_snapshot(&self, raw: &[u8]) -> Result<(), SnapshotError> {
        self.runtime.load_state_snapshot(raw)
    }

    #[inline]
    pub fn stage_hot_reload(
        &self,
        base: Option<&[u8]>,
        archived: &[u8],
        policy: ConflictPolicy,
    ) -> Result<(), SnapshotError> {
        self.runtime.stage_hot_reload(base, archived, policy)
    }
}

impl Drop for ReactiveSurface {
    fn drop(&mut self) {
        self.runtime.set_end_of_wave_hook(None);
        self.shared_bridge.clear_for_drop();
        // Keep `_enter` alive throughout `dispose_scope(ScopeId::ROOT)` AND provide a valid
        // `Transaction` so dropping tasks, `on_cleanup`, and `on_node_cleanup` callbacks never
        // hit `NoCurrentRuntime`.
        let _enter = self.runtime.enter();
        let tx = self.store.tx();
        let mut mount_cx = MountCx {
            tx,
            regions: &mut self.regions,
            events: &mut self.events,
            style_overrides: &mut self.style_overrides,
            node_scopes: &mut self.node_scopes,
            post_mount: &mut self.post_mount,
            node_rects: &mut self.node_rects,
            #[cfg(feature = "hot-reload")]
            hot_patches: &mut self.hot_patches,
            #[cfg(any(test, feature = "probe"))]
            probe: &mut self.probe,
        };
        mount_cx.dispose_scope(ScopeId::ROOT);
        mount_cx.tx.commit_into(&mut self.last_changes);
    }
}
