//! [`ReactiveSurface`]: owns the pinned `NodeStore`, `ReactiveRuntime` (`FlushMode::Manual`),
//! `ChildGroupTree`, `EventRegistry`, `StyleOverrideMask` table, optional `HotPatchIndex`, and
//! drives the strict `poll_work` / `wait_for_work` / `reconcile` / `dispatch_events` lifecycle.

use core::cell::Cell;
use core::ptr::NonNull;
use core::task::Waker;
use std::cell::RefCell;
use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::Arc;

use rustc_hash::FxHashSet;

use nativeview_abi::{FrameId, SurfaceId};
use nativeview_engine::{BackendApplyStats, BackendError, StoreBackend, WakeBridge, WakeCallback};
#[cfg(feature = "hot-reload")]
use nativeview_hot_reload::{HotPatchIndex, PendingHotPatchQueue};

mod diagnostics;
pub use diagnostics::set_surface_warning_sink;
mod memory_pressure;
use memory_pressure::MemoryPressureBus;
pub use memory_pressure::{on_memory_pressure, on_memory_pressure_in_scope, MemoryPressureBridge};
#[cfg(feature = "devtools")]
mod devtools;
#[cfg(feature = "hot-reload")]
mod hot_reload;
mod ops;
#[cfg(test)]
mod tests;
use nativeview_reactive::{
    dispose_scope, flush_with_payload, in_scope, FlushMode, FlushResult, ReactiveRuntime, ScopeId,
    SharedAtomBridge, SnapshotError, WaitForWork, MAX_FLUSH_PASSES,
};
use nativeview_store::wire::WireEncoder;
use nativeview_store::{ChangeSet, NodeId, NodeSlotTable, NodeStore};
use nativeview_style::StyleOverrideMask;
use smallvec::SmallVec;

#[cfg(any(test, feature = "probe"))]
use crate::context::RenderProbe;
use crate::context::{
    ChildTarget, MountCx, NodeRectRegistry, PayloadCarrier, PendingExtension, PostMountEntry,
};
#[cfg(feature = "devtools")]
use crate::devtools::ComponentTrace;
use crate::events::EventRegistry;
use crate::origins::WrittenBy;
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

/// Flushes reactive waves with a single derived [`NonNull<MountCx<'static>>`] shared sequentially
/// between `PayloadCarrier` (during effects) and `ActiveCxGuard` (between waves).
#[inline]
fn flush_mount_cx(active_cx_ptr: &ActiveCxCell, mount_cx: &mut MountCx<'_>) -> FlushResult {
    let cx_ptr = NonNull::from(mount_cx).cast::<MountCx<'static>>();
    // SAFETY: `cx_ptr` is derived once from `mount_cx`. Both `carrier` and `_eow_guard` drop
    // before this function returns, and `end_of_wave_hook` runs only between effects when
    // `carrier` holds no active `&mut MountCx` borrow.
    let mut carrier = unsafe { PayloadCarrier::from_raw(cx_ptr) };
    // SAFETY: `_eow_guard` unbinds `active_cx_ptr` on drop before `mount_cx` is accessed again,
    // and `end_of_wave_hook` only dereferences `cx_ptr` between waves when `carrier` is unborrowed.
    let _eow_guard = unsafe { ActiveCxGuard::bind(active_cx_ptr, cx_ptr) };
    flush_with_payload(&mut carrier)
}

/// Top-level `NodeStore`-native reactive UI surface replacing VDOM-based surfaces.
pub struct ReactiveSurface {
    surface_id: SurfaceId,
    store: Box<NodeStore>,
    runtime: ReactiveRuntime,
    shared_bridge: SharedAtomBridge,
    memory_pressure_bridge: Arc<MemoryPressureBridge>,
    memory_pressure_bus: MemoryPressureBus,
    regions: ChildGroupTree,
    events: EventRegistry,
    style_overrides: NodeSlotTable<StyleOverrideMask>,
    node_scopes: NodeSlotTable<ScopeId>,
    post_mount: Vec<PostMountEntry>,
    node_rects: NodeRectRegistry,
    pub(super) pending_extensions: Vec<PendingExtension>,
    applied_extension_keys: FxHashSet<&'static str>,
    pub(super) mounted_split_chunks: BTreeSet<&'static str>,
    #[cfg(feature = "hot-reload")]
    hot_patches: HotPatchIndex,
    #[cfg(feature = "hot-reload")]
    pending_hot_patches: PendingHotPatchQueue,
    #[cfg(feature = "devtools")]
    component_trace: Option<Box<ComponentTrace>>,
    last_changes: ChangeSet,
    wire_encoder: WireEncoder,
    wire_buf: Vec<u8>,
    active_cx_ptr: ActiveCxCell,
    root_mounted: bool,
    root_factory: Option<Box<dyn FnOnce() -> AnyView>>,
    ever_polled_work: bool,
    warned_unpolled_work: bool,
    #[cfg(test)]
    unpolled_work_warning_count: usize,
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
        let memory_pressure_bridge = Arc::new(MemoryPressureBridge::new(runtime.surface_waker()));
        let memory_pressure_bus = MemoryPressureBus::new();
        let active_cx_ptr: ActiveCxCell = Rc::new(Cell::new(None));

        {
            let _enter = runtime.enter();
            shared_bridge.install_in_scope(ScopeId::ROOT);
            nativeview_reactive::provide_context_in_scope(
                ScopeId::ROOT,
                memory_pressure_bus.clone(),
            );
        }
        // Frame 1 root mount is pending immediately upon construction so `wait_for_work()` resolves
        // without requiring a prior `poll_work()` call.
        runtime.set_external_dirty(true);

        let events = EventRegistry::new();
        {
            let _enter = runtime.enter();
            nativeview_reactive::provide_context_in_scope(ScopeId::ROOT, events.frame_jobs.clone());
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
            memory_pressure_bridge,
            memory_pressure_bus,
            regions: ChildGroupTree::new(),
            events,
            style_overrides: NodeSlotTable::new(),
            node_scopes: NodeSlotTable::new(),
            post_mount: Vec::new(),
            node_rects: NodeRectRegistry::default(),
            pending_extensions: Vec::new(),
            applied_extension_keys: FxHashSet::default(),
            mounted_split_chunks: BTreeSet::new(),
            #[cfg(feature = "hot-reload")]
            hot_patches: HotPatchIndex::new(),
            #[cfg(feature = "hot-reload")]
            pending_hot_patches: PendingHotPatchQueue::new(),
            #[cfg(feature = "devtools")]
            component_trace: Some(Box::new(ComponentTrace::new())),
            last_changes: ChangeSet::default(),
            wire_encoder: WireEncoder::default(),
            wire_buf: Vec::new(),
            active_cx_ptr,
            root_mounted: false,
            root_factory: Some(Box::new(move || AnyView::passed_on(root()))),
            ever_polled_work: false,
            warned_unpolled_work: false,
            #[cfg(test)]
            unpolled_work_warning_count: 0,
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

    /// One-shot convenience helper mounting `root` and reconciling Frame 1 directly into a fresh
    /// [`NodeStore`] (ideal for synchronous SSR / snapshot testing).
    pub fn render_to_store<V: View + 'static>(root: impl FnOnce() -> V + 'static) -> NodeStore {
        let mut surface = Self::new(SurfaceId::ROOT, root);
        {
            let _enter = surface.runtime.enter();
            nativeview_reactive::provide_context_in_scope(
                ScopeId::ROOT,
                crate::control::MountBudget::EAGER,
            );
        }
        let _ = surface.reconcile(FrameId(1));
        // Dispose `ScopeId::ROOT` without a `PayloadCarrier` so reactive scopes/tasks tear down
        // while `on_node_cleanup` callbacks preserve the materialized nodes, then swap out `store`.
        {
            let _enter = surface.runtime.enter();
            surface.runtime.set_end_of_wave_hook(None);
            surface.shared_bridge.clear_for_drop();
            surface.root_factory = None;
            surface.post_mount.clear();
            surface.pending_extensions.clear();
            dispose_scope(ScopeId::ROOT);
        }
        *core::mem::replace(&mut surface.store, Box::new(NodeStore::new()))
    }

    /// Returns the surface identifier bound to this [`ReactiveSurface`].
    #[inline]
    pub fn surface_id(&self) -> SurfaceId {
        self.surface_id
    }

    /// Borrows the surface's [`NodeStore`].
    #[inline]
    pub fn store(&self) -> &NodeStore {
        &self.store
    }

    /// Mutably borrows the surface's [`NodeStore`].
    #[inline]
    pub fn store_mut(&mut self) -> &mut NodeStore {
        &mut self.store
    }

    /// Borrows the [`ChangeSet`] committed by the most recent reconcile pass.
    #[inline]
    pub fn last_changes(&self) -> &ChangeSet {
        &self.last_changes
    }

    /// Borrows this surface's [`ReactiveRuntime`].
    #[inline]
    pub fn runtime(&self) -> &ReactiveRuntime {
        &self.runtime
    }

    /// Borrows this surface's cross-thread [`SharedAtomBridge`].
    #[inline]
    pub fn shared_bridge(&self) -> &SharedAtomBridge {
        &self.shared_bridge
    }

    /// Borrows this surface's lock-free [`MemoryPressureBridge`].
    #[inline]
    pub fn memory_pressure_bridge(&self) -> &Arc<MemoryPressureBridge> {
        &self.memory_pressure_bridge
    }

    /// Queues an OS [`nativeview_abi::MemoryPressureLevel`] notification for delivery to
    /// [`on_memory_pressure`] listeners on the next [`Self::poll_work`] or [`Self::reconcile`].
    #[inline]
    pub fn notify_memory_pressure(&self, level: nativeview_abi::MemoryPressureLevel) {
        self.memory_pressure_bridge.notify(level);
    }

    fn drain_memory_pressure(&self) -> bool {
        if let Some(level) = self.memory_pressure_bridge.take_pending() {
            let _enter = self.runtime.enter();
            self.memory_pressure_bus.dispatch(level);
            true
        } else {
            false
        }
    }

    /// Returns `true` after the root view factory has been mounted at least once.
    #[inline]
    pub fn is_mounted(&self) -> bool {
        self.root_mounted
    }

    /// Returns `true` if this surface has an unmounted root, pending reactive/async work,
    /// dirty parent child lists, pending post-mount hooks, or pending hot patches.
    #[inline]
    pub fn has_dirty_work(&self) -> bool {
        self.root_factory.is_some()
            || self.regions.has_dirty_parents()
            || !self.post_mount.is_empty()
            || self.has_pending_hot_patches()
            || self.memory_pressure_bridge.has_pending()
            || self.has_ready_frame_jobs()
            || self.runtime.has_dirty_work()
    }

    /// Returns `true` if any spawned async tasks (`spawn_in_scope` / `LazyView`) are currently
    /// queued on this surface's runtime executor.
    #[inline]
    pub fn has_ready_tasks(&self) -> bool {
        self.runtime.has_ready_tasks()
    }

    /// Returns `true` if the one-time unpolled-work DX warning has been emitted for this surface.
    #[inline]
    pub fn has_unpolled_work_warning_emitted(&self) -> bool {
        self.warned_unpolled_work
    }

    /// Marks this surface externally dirty so `poll_work` / `wait_for_work` wake for a reconcile.
    #[inline]
    pub fn mark_dirty(&self) {
        self.runtime.set_external_dirty(true);
    }

    /// Sets or clears the external dirty flag on this surface's [`ReactiveRuntime`].
    #[inline]
    pub fn set_external_dirty(&self, dirty: bool) {
        self.runtime.set_external_dirty(dirty);
    }

    /// Forwards cross-thread wakes from this surface's [`SharedAtomBridge`] into `bridge`.
    pub fn install_wake_bridge(&self, bridge: Arc<WakeBridge>) {
        self.shared_bridge
            .set_wake_sink(Arc::new(move || bridge.trigger()));
    }

    /// Installs a host wake callback triggered when cross-thread shared atoms change.
    #[inline]
    pub fn set_wake_sink(&self, cb: WakeCallback) {
        self.shared_bridge.set_wake_sink(cb);
    }

    /// Clears any installed cross-thread wake callback.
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

    /// Returns a snapshot of instrumentation counters collected on this surface.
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

    /// Runs `f` inside this surface's [`ReactiveRuntime`] with [`ScopeId::ROOT`] active.
    #[inline]
    pub fn in_root_scope<R>(&self, f: impl FnOnce() -> R) -> R {
        self.runtime.run(|| in_scope(ScopeId::ROOT, f))
    }

    /// Polls ready async tasks and drain hooks (`SharedAtomBridge`) and arms `waker` **without**
    /// opening a `NodeStore` `Transaction`. Returns `true` iff [`Self::reconcile`] has work.
    pub fn poll_work(&mut self, waker: &Waker) -> bool {
        self.ever_polled_work = true;
        let drained_pressure = self.drain_memory_pressure();
        let external = self.root_factory.is_some()
            || self.regions.has_dirty_parents()
            || !self.post_mount.is_empty()
            || self.has_pending_hot_patches()
            || self.has_ready_frame_jobs()
            || drained_pressure;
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
    fn has_ready_frame_jobs(&self) -> bool {
        let _enter = self.runtime.enter();
        self.events.frame_jobs.has_ready()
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
    pub fn reconcile(&mut self, _frame_id: FrameId) -> &ChangeSet {
        let _enter = self.runtime.enter();
        let _writer = WrittenBy::CALLER.enter();
        self.events.frame_jobs.begin();
        self.runtime.flush_drain_hooks();
        let _ = self.shared_bridge.sync_dirty();
        if let Some(level) = self.memory_pressure_bridge.take_pending() {
            self.memory_pressure_bus.dispatch(level);
        }

        let tx = self.store.tx();
        let mut mount_cx = MountCx {
            tx,
            regions: &mut self.regions,
            events: &mut self.events,
            style_overrides: &mut self.style_overrides,
            node_scopes: &mut self.node_scopes,
            post_mount: &mut self.post_mount,
            node_rects: &mut self.node_rects,
            pending_extensions: &mut self.pending_extensions,
            applied_extension_keys: &mut self.applied_extension_keys,
            mounted_split_chunks: &mut self.mounted_split_chunks,
            #[cfg(feature = "hot-reload")]
            hot_patches: &mut self.hot_patches,
            #[cfg(feature = "devtools")]
            component_trace: self.component_trace.as_deref_mut(),
            #[cfg(any(test, feature = "probe"))]
            probe: &mut self.probe,
        };

        if !self.root_mounted
            && let Some(factory) = self.root_factory.take()
        {
            let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let root_view = factory();
                let mut buf: SmallVec<[NodeId; 8]> = SmallVec::new();
                let mut promoted: Option<RegionId> = None;
                {
                    let mut root_target =
                        ChildTarget::direct(NodeId::ROOT, &mut buf, &mut promoted);
                    root_view.mount(&mut mount_cx, &mut root_target);
                }
                if promoted.is_some() {
                    mount_cx.regions.mark_parent_dirty(NodeId::ROOT);
                } else if !buf.is_empty() {
                    mount_cx.tx.set_children(NodeId::ROOT, &buf);
                }
            }));
            match outcome {
                Ok(()) => {
                    self.root_mounted = true;
                    mount_cx.commit_dirty_parents();
                }
                Err(panic_payload) => {
                    mount_cx.dispose_scope(ScopeId::ROOT);
                    mount_cx.regions.reset();
                    mount_cx.post_mount.clear();
                    self.runtime.set_external_dirty(false);
                    std::panic::resume_unwind(panic_payload);
                }
            }
        }

        // Flush reactive waves with `&mut MountCx` payload and end-of-wave `dirty_parents` commits.
        let res = flush_mount_cx(&self.active_cx_ptr, &mut mount_cx);
        #[cfg(any(test, feature = "probe"))]
        {
            mount_cx.probe.effects_run += res.effects_run as u64;
        }
        #[cfg(not(any(test, feature = "probe")))]
        let _ = res;

        mount_cx.commit_dirty_parents();

        #[cfg(feature = "hot-reload")]
        {
            let _writer = WrittenBy::TOOL.enter();
            let _ = self
                .pending_hot_patches
                .apply_all(mount_cx.hot_patches, &mut mount_cx.tx);
        }

        // The effects above settled what changed; spend the rest of the frame's budget on queued
        // `FrameJob`s, settling each step before the next.
        let jobs = mount_cx.events.frame_jobs.clone();
        let (runtime, active_cx_ptr) = (&self.runtime, &self.active_cx_ptr);
        jobs.run(&mut mount_cx, &mut |cx| {
            if runtime.has_dirty_work() {
                let _ = flush_mount_cx(active_cx_ptr, cx);
            }
        });
        mount_cx.commit_dirty_parents();

        // Drain post-mount hooks and flush any cascading signal/parent updates up to `MAX_FLUSH_PASSES`.
        let mut pass = 0usize;
        while pass < MAX_FLUSH_PASSES {
            let had_hooks = !mount_cx.post_mount.is_empty();
            if had_hooks {
                mount_cx.drain_post_mount_hooks();
            }
            let needs_flush = self.runtime.has_dirty_work() || mount_cx.regions.has_dirty_parents();
            if !needs_flush && mount_cx.post_mount.is_empty() {
                break;
            }
            pass += 1;
            if self.runtime.has_dirty_work() {
                let res = flush_mount_cx(&self.active_cx_ptr, &mut mount_cx);
                #[cfg(any(test, feature = "probe"))]
                {
                    mount_cx.probe.effects_run += res.effects_run as u64;
                }
                #[cfg(not(any(test, feature = "probe")))]
                let _ = res;
            }
            mount_cx.commit_dirty_parents();
            if !had_hooks && !needs_flush {
                break;
            }
        }

        mount_cx.tx.commit_into(&mut self.last_changes);
        let remaining_external = self.regions.has_dirty_parents()
            || !self.post_mount.is_empty()
            || self.has_ready_frame_jobs()
            || self.has_pending_hot_patches();
        self.runtime.set_external_dirty(remaining_external);
        &self.last_changes
    }

    /// Convenience wrapper accepting [`FrameId`].
    #[inline]
    pub fn reconcile_frame(&mut self, frame_id: FrameId) -> &ChangeSet {
        self.reconcile(frame_id)
    }

    /// Reconciles `frame_id` and commits directly into `backend` with zero wire serialization.
    #[inline]
    pub fn commit_to<B: StoreBackend>(
        &mut self,
        frame_id: FrameId,
        backend: &mut B,
    ) -> Result<BackendApplyStats, BackendError> {
        let _ = self.reconcile(frame_id);
        self.flush_pending_extensions(backend);
        let stats = backend.commit(&self.store, &self.last_changes)?;
        if !self.ever_polled_work && !self.warned_unpolled_work {
            self.check_unpolled_work_warning();
        }
        Ok(stats)
    }

    #[cold]
    #[inline(never)]
    fn check_unpolled_work_warning(&mut self) {
        if self.runtime.has_ready_tasks() {
            self.warned_unpolled_work = true;
            #[cfg(test)]
            {
                self.unpolled_work_warning_count += 1;
            }
            diagnostics::emit_unpolled_work_warning(self.surface_id);
        }
    }
}

impl Drop for ReactiveSurface {
    fn drop(&mut self) {
        // Enter this surface's runtime FIRST so `shared_bridge.clear_for_drop()` disposes this
        // surface's triggers (never an outer active surface's runtime!) and all dropped closures,
        // tasks, `on_cleanup`, and `on_node_cleanup` callbacks see this runtime.
        let _enter = self.runtime.enter();
        let _writer = WrittenBy::CALLER.enter();
        self.runtime.set_end_of_wave_hook(None);
        self.shared_bridge.clear_for_drop();
        self.root_factory = None;
        self.post_mount.clear();
        self.pending_extensions.clear();
        let tx = self.store.tx();
        let mut mount_cx = MountCx {
            tx,
            regions: &mut self.regions,
            events: &mut self.events,
            style_overrides: &mut self.style_overrides,
            node_scopes: &mut self.node_scopes,
            post_mount: &mut self.post_mount,
            node_rects: &mut self.node_rects,
            pending_extensions: &mut self.pending_extensions,
            applied_extension_keys: &mut self.applied_extension_keys,
            mounted_split_chunks: &mut self.mounted_split_chunks,
            #[cfg(feature = "hot-reload")]
            hot_patches: &mut self.hot_patches,
            #[cfg(feature = "devtools")]
            component_trace: self.component_trace.as_deref_mut(),
            #[cfg(any(test, feature = "probe"))]
            probe: &mut self.probe,
        };
        mount_cx.dispose_scope(ScopeId::ROOT);
        mount_cx.tx.commit_into(&mut self.last_changes);
        self.post_mount.clear();
    }
}
