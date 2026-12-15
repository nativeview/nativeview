//! Per-surface `!Send` `ReactiveRuntime`, TLS runtime entry, and RAII execution guards.

mod core;
mod guards;

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::panic::Location;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::task::Waker;

use crate::boundary::CapturedError;
use crate::effect::FlushResult;
use crate::executor::{SurfaceWakeInner, SurfaceWaker, WaitForWork};
use crate::ids::{DepId, ReactiveError, RuntimeId, ScopeId};
use crate::scope::dispose_scope_inner;
use crate::state_slab::{HydrationReport, SlabConflictPolicy, SnapshotError, StateSlab};

pub(crate) use core::{
    CallbackSlot, DerivedPropSlot, LocalEntry, ObserverFrame, RuntimeCore, StoredEntry, TriggerSlot,
};
pub use guards::{
    in_scope, with_component_mount, BatchGuard, ComponentMountGuard, EnterGuard, ScopeGuard,
    UntrackGuard,
};
pub(crate) use guards::{enter_inner, ScopeRefGuard};

/// Controls whether reactive writes flush synchronously or wait for an explicit `flush()` call.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum FlushMode {
    /// Default for `ReactiveSurface`: `Signal::set` only marks dirty; host/reconcile drives `flush()`.
    #[default]
    Manual,
    /// Convenient for pure-reactive unit tests: `Signal::set` flushes automatically outside `batch()`.
    Auto,
}

/// Diagnostic recorded in debug builds when reading a signal inside a component mount body
/// outside any active `Effect`, `Memo`, or `untrack` scope.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct UntrackedReadWarning {
    /// Source file path reported by `Location::caller()`.
    pub file: &'static str,
    /// 1-based line number of the untracked signal read.
    pub line: u32,
    /// 1-based column number of the untracked signal read.
    pub column: u32,
    /// Diagnostic explanation of the untracked read.
    pub message: &'static str,
}

pub(crate) struct RuntimeInner {
    pub(crate) id: RuntimeId,
    pub(crate) core: RefCell<RuntimeCore>,
    pub(crate) state_slab: RefCell<StateSlab>,
    pub(crate) current_scope: Cell<ScopeId>,
    pub(crate) untrack_depth: Cell<u32>,
    pub(crate) batch_depth: Cell<u32>,
    pub(crate) component_mount_depth: Cell<u32>,
    pub(crate) scoped_snapshot_depth: Cell<u32>,
    pub(crate) flush_mode: Cell<FlushMode>,
    pub(crate) surface_wake: Arc<SurfaceWakeInner>,
    #[cfg(debug_assertions)]
    pub(crate) untracked_warnings: RefCell<Vec<UntrackedReadWarning>>,
}

impl RuntimeInner {
    #[inline]
    pub(crate) fn maybe_track_read(&self, dep: DepId, caller: &'static Location<'static>) {
        if self.untrack_depth.get() > 0 {
            return;
        }
        let mut core = self.core.borrow_mut();
        if !core.observer_stack.is_empty() {
            core.record_read(dep);
            return;
        }
        drop(core);
        #[cfg(debug_assertions)]
        if self.component_mount_depth.get() > 0 {
            self.untracked_warnings
                .borrow_mut()
                .push(UntrackedReadWarning {
                    file: caller.file(),
                    line: caller.line(),
                    column: caller.column(),
                    message: "reactive signal read during component mount outside Effect/Memo/untrack; wrap in Effect, Memo, or untrack(|| ...)",
                });
        }
        #[cfg(not(debug_assertions))]
        let _ = caller;
    }

    #[inline]
    pub(crate) fn maybe_auto_flush(self: &Rc<Self>) {
        if self.flush_mode.get() == FlushMode::Auto && self.batch_depth.get() == 0 {
            let is_flushing = self.core.borrow().is_flushing;
            if !is_flushing {
                let _ = crate::effect::flush_inner(self, None);
            }
        }
    }

    #[inline]
    pub(crate) fn has_dirty_work(&self) -> bool {
        self.core.borrow().has_dirty_work()
    }
}

thread_local! {
    pub(super) static CURRENT_RUNTIME: Cell<*const RuntimeInner> = const { Cell::new(std::ptr::null()) };
}

/// Upgrades the active thread-local [`RuntimeInner`] pointer into an owned [`Rc<RuntimeInner>`]
/// **before** forming any `&RuntimeInner` reference, returning `None` if no runtime is entered.
#[inline]
pub(crate) fn current_runtime_rc() -> Option<Rc<RuntimeInner>> {
    let ptr = CURRENT_RUNTIME.with(Cell::get);
    if ptr.is_null() {
        return None;
    }
    // SAFETY: Every non-null pointer in `CURRENT_RUNTIME` owns a strong `Rc<RuntimeInner>`
    // refcount installed by `enter_inner`. Incrementing the strong count via raw pointer
    // before constructing any `&RuntimeInner` guarantees the allocation outlives any
    // out-of-order `EnterGuard` or `ReactiveRuntime` drops inside downstream user code.
    unsafe {
        Rc::increment_strong_count(ptr);
        Some(Rc::from_raw(ptr))
    }
}

/// Upgrades the active thread-local [`RuntimeInner`] pointer into an owned [`Rc<RuntimeInner>`],
/// panicking if no runtime is entered on the current thread.
#[inline]
pub(crate) fn expect_current_runtime_rc() -> Rc<RuntimeInner> {
    current_runtime_rc().expect("no active ReactiveRuntime entered on current thread")
}

/// Pins an owned [`Rc<RuntimeInner>`] from TLS before invoking `f`, returning
/// `Err(ReactiveError::NoCurrentRuntime)` if no runtime is entered.
///
/// Use this whenever `f` may execute arbitrary user code (closures, `Drop`, `Clone`,
/// `FlatState` / `FlatStateOwned` trait methods, or `maybe_auto_flush` / `flush_inner` /
/// `dispose_scope_inner`) that could drop an [`EnterGuard`] or [`ReactiveRuntime`] while `f`
/// is on the stack.
#[inline]
pub(crate) fn try_with_pinned_runtime<R>(
    f: impl FnOnce(&Rc<RuntimeInner>) -> R,
) -> Result<R, ReactiveError> {
    let rt = current_runtime_rc().ok_or(ReactiveError::NoCurrentRuntime)?;
    Ok(f(&rt))
}

/// Pins an owned [`Rc<RuntimeInner>`] from TLS before invoking `f`, panicking if no runtime is
/// entered on the current thread.
///
/// Use this whenever `f` may execute arbitrary user code (closures, `Drop`, `Clone`,
/// `FlatState` / `FlatStateOwned` trait methods, or auto-flushing effects).
#[inline]
pub(crate) fn with_pinned_runtime<R>(f: impl FnOnce(&Rc<RuntimeInner>) -> R) -> R {
    try_with_pinned_runtime(f).expect("no active ReactiveRuntime entered on current thread")
}

/// Executes `f` against the active thread-local [`RuntimeInner`] with zero `Rc` refcount
/// traffic, returning `None` if none is entered on the current thread.
///
/// # Safety Precondition (crate-internal)
///
/// `f` MUST NOT execute any arbitrary user code (user closures, `Drop` or `Clone` impls on user
/// types, `FlatState` / `FlatStateOwned` callbacks, or `maybe_auto_flush` / `flush_inner` /
/// `dispose_scope_inner`) that could drop an [`EnterGuard`] or [`ReactiveRuntime`] while
/// `&RuntimeInner` is live. Use [`try_with_pinned_runtime`] / [`with_pinned_runtime`] whenever
/// user code can run.
#[inline]
pub(crate) fn try_with_current_runtime<R>(f: impl FnOnce(&RuntimeInner) -> R) -> Option<R> {
    let ptr = CURRENT_RUNTIME.with(Cell::get);
    if ptr.is_null() {
        return None;
    }
    // SAFETY: Every non-null pointer in `CURRENT_RUNTIME` owns a strong `Rc<RuntimeInner>`
    // refcount installed by `enter_inner`, `RuntimeInner` only mutates via interior mutability,
    // and callers satisfy the precondition above that no `EnterGuard` can be dropped during `f`.
    let rt: &RuntimeInner = unsafe { &*ptr };
    Some(f(rt))
}

/// Executes `f` against the active thread-local [`RuntimeInner`] with zero `Rc` refcount
/// traffic, panicking if no runtime is entered on the current thread.
///
/// See [`try_with_current_runtime`] for the strict zero-user-code precondition.
#[inline]
pub(crate) fn with_current_runtime<R>(f: impl FnOnce(&RuntimeInner) -> R) -> R {
    try_with_current_runtime(f).expect("no active ReactiveRuntime entered on current thread")
}

/// Executes `f` against the active thread-local [`RuntimeInner`], returning
/// `Err(ReactiveError::NoCurrentRuntime)` if none is entered.
///
/// See [`try_with_current_runtime`] for the strict zero-user-code precondition.
#[inline]
pub(crate) fn try_with_runtime<R>(f: impl FnOnce(&RuntimeInner) -> R) -> Result<R, ReactiveError> {
    try_with_current_runtime(f).ok_or(ReactiveError::NoCurrentRuntime)
}

/// Executes `f` against the active runtime iff its [`RuntimeId`] matches `owner`, returning
/// `Err(ReactiveError::NoCurrentRuntime)` or `Err(ReactiveError::WrongRuntime)` otherwise.
#[inline]
pub(crate) fn try_with_owned_runtime<R>(
    owner: RuntimeId,
    f: impl FnOnce(&RuntimeInner) -> R,
) -> Result<R, ReactiveError> {
    try_with_runtime(|rt| {
        if rt.id != owner {
            return Err(ReactiveError::WrongRuntime);
        }
        Ok(f(rt))
    })?
}

/// Pins the active runtime iff its [`RuntimeId`] matches `owner`, returning
/// `Err(ReactiveError::NoCurrentRuntime)` or `Err(ReactiveError::WrongRuntime)` otherwise.
#[inline]
pub(crate) fn try_with_pinned_owned_runtime<R>(
    owner: RuntimeId,
    f: impl FnOnce(&Rc<RuntimeInner>) -> R,
) -> Result<R, ReactiveError> {
    try_with_pinned_runtime(|rt| {
        if rt.id != owner {
            return Err(ReactiveError::WrongRuntime);
        }
        Ok(f(rt))
    })?
}

/// Executes `f` against the active thread-local [`RuntimeInner`].
///
/// See [`try_with_current_runtime`] for the strict zero-user-code precondition.
#[inline]
pub(crate) fn with_runtime<R>(f: impl FnOnce(&RuntimeInner) -> R) -> R {
    with_current_runtime(f)
}

/// Returns `true` if a [`ReactiveRuntime`] is currently entered on this thread.
#[inline]
pub fn has_current_runtime() -> bool {
    !CURRENT_RUNTIME.with(Cell::get).is_null()
}

/// Non-owning weak handle to a [`ReactiveRuntime`] that never disposes `ScopeId::ROOT` on drop
/// and cannot form an `Rc` reference cycle when stored inside scope-owned cells.
#[derive(Clone, Default)]
pub struct RuntimeHandle {
    inner: Weak<RuntimeInner>,
}

impl RuntimeHandle {
    /// Returns `true` while the owning [`ReactiveRuntime`] is still alive.
    #[inline]
    pub fn is_alive(&self) -> bool {
        self.inner.strong_count() > 0
    }

    /// Dumps every live flat signal slot verbatim, or returns `None` if the runtime has dropped.
    #[inline]
    pub fn dump_all_state(&self) -> Option<Vec<u8>> {
        let inner = self.inner.upgrade()?;
        let mut slab = inner.state_slab.borrow_mut();
        Some(slab.dump_all())
    }

    /// Dumps all non-volatile flat signal slots, or returns `None` if the runtime has dropped.
    #[inline]
    pub fn dump_persisted_state(&self) -> Option<Vec<u8>> {
        let inner = self.inner.upgrade()?;
        let mut slab = inner.state_slab.borrow_mut();
        Some(slab.dump_persisted())
    }

    /// Dumps all live, non-volatile `StateSlab` slots owned by `scope` and its descendants,
    /// or returns `None` if the runtime has dropped.
    #[inline]
    pub fn dump_scope_subtree(&self, scope: ScopeId) -> Option<Vec<u8>> {
        let inner = self.inner.upgrade()?;
        Some(crate::state_slab::scoped::dump_scope_subtree_inner(&inner, scope))
    }

    /// Validates `raw` and hydrates matching live `StateSlab` slots in place, returning `Ok(None)`
    /// if the owning [`ReactiveRuntime`] has already been dropped.
    pub fn hydrate_live_state_snapshot(
        &self,
        raw: &[u8],
    ) -> Result<Option<HydrationReport>, SnapshotError> {
        let Some(inner) = self.inner.upgrade() else {
            return Ok(None);
        };
        hydrate_live_state_snapshot_inner(&inner, raw).map(Some)
    }
}

fn hydrate_live_state_snapshot_inner(
    inner: &Rc<RuntimeInner>,
    raw: &[u8],
) -> Result<HydrationReport, SnapshotError> {
    let mut changed = Vec::new();
    let report = inner
        .state_slab
        .borrow_mut()
        .hydrate_live_snapshot(raw, &mut changed)?;
    if !changed.is_empty() {
        {
            let mut core = inner.core.borrow_mut();
            for slot_id in changed {
                core.bump_flat_dep_and_push(slot_id);
            }
        }
        let _guard = enter_inner(inner);
        inner.maybe_auto_flush();
    }
    Ok(report)
}

/// Per-surface `!Send` Push-Pull reactive runtime.
pub struct ReactiveRuntime {
    pub(crate) inner: Rc<RuntimeInner>,
}

impl Default for ReactiveRuntime {
    fn default() -> Self {
        Self::new()
    }
}

impl ReactiveRuntime {
    /// Creates a new [`ReactiveRuntime`] in [`FlushMode::Manual`] (default for UI surfaces).
    pub fn new() -> Self {
        Self::with_flush_mode(FlushMode::Manual)
    }

    /// Creates a new [`ReactiveRuntime`] in [`FlushMode::Auto`] (convenient for pure-reactive tests).
    pub fn new_auto() -> Self {
        Self::with_flush_mode(FlushMode::Auto)
    }

    /// Creates a new [`ReactiveRuntime`] with an explicit [`FlushMode`].
    pub fn with_flush_mode(mode: FlushMode) -> Self {
        let id = RuntimeId::next();
        Self {
            inner: Rc::new(RuntimeInner {
                id,
                core: RefCell::new(RuntimeCore::new(id)),
                state_slab: RefCell::new(StateSlab::new()),
                current_scope: Cell::new(ScopeId::ROOT),
                untrack_depth: Cell::new(0),
                batch_depth: Cell::new(0),
                component_mount_depth: Cell::new(0),
                scoped_snapshot_depth: Cell::new(0),
                flush_mode: Cell::new(mode),
                surface_wake: Arc::new(SurfaceWakeInner::new()),
                #[cfg(debug_assertions)]
                untracked_warnings: RefCell::new(Vec::new()),
            }),
        }
    }

    /// Returns a non-owning weak [`RuntimeHandle`] to the currently entered [`ReactiveRuntime`] on
    /// this thread, if any.
    #[inline]
    pub fn current_handle() -> Option<RuntimeHandle> {
        let ptr = CURRENT_RUNTIME.with(Cell::get);
        if ptr.is_null() {
            return None;
        }
        // SAFETY: Any non-null pointer in `CURRENT_RUNTIME` owns a live `Rc<RuntimeInner>` strong
        // refcount. Wrap in `ManuallyDrop` so we borrow without consuming that refcount.
        let rc = std::mem::ManuallyDrop::new(unsafe { Rc::from_raw(ptr) });
        Some(RuntimeHandle {
            inner: Rc::downgrade(&rc),
        })
    }

    /// Returns a non-owning weak [`RuntimeHandle`] referencing this runtime.
    #[inline]
    pub fn handle(&self) -> RuntimeHandle {
        RuntimeHandle {
            inner: Rc::downgrade(&self.inner),
        }
    }

    /// Enters this runtime on the current thread via an RAII [`EnterGuard`].
    #[inline]
    pub fn enter(&self) -> EnterGuard {
        enter_inner(&self.inner)
    }

    /// Runs `f` with this runtime entered on the current thread.
    #[inline]
    pub fn run<R>(&self, f: impl FnOnce() -> R) -> R {
        let _guard = self.enter();
        f()
    }

    /// Returns a cloneable, thread-safe [`SurfaceWaker`] bound to this runtime.
    #[inline]
    pub fn surface_waker(&self) -> SurfaceWaker {
        SurfaceWaker {
            inner: Arc::clone(&self.inner.surface_wake),
        }
    }

    /// Returns the runtime's current [`FlushMode`] (`Manual` or `Auto`).
    #[inline]
    pub fn flush_mode(&self) -> FlushMode {
        self.inner.flush_mode.get()
    }

    /// Updates the runtime's [`FlushMode`].
    #[inline]
    pub fn set_flush_mode(&self, mode: FlushMode) {
        self.inner.flush_mode.set(mode);
    }

    /// Returns `true` if UI-thread reactive effects, post-mount hooks, or external dirty flags
    /// need a flush/reconcile pass.
    #[inline]
    pub fn has_dirty_work(&self) -> bool {
        self.inner.has_dirty_work()
    }

    /// Returns `true` if any spawned async tasks are currently queued for polling.
    #[inline]
    pub fn has_ready_tasks(&self) -> bool {
        self.inner.surface_wake.has_ready_tasks()
    }

    /// Marks external dirty state (used by `core/view` for `dirty_parents` / `pending_hot_patches`).
    #[inline]
    pub fn set_external_dirty(&self, dirty: bool) {
        self.inner.core.borrow_mut().external_dirty = dirty;
    }

    /// Runs synchronous two-wave ping-pong effect flushing (`<= MAX_FLUSH_PASSES = 16`), post-mount
    /// hooks, and clears any staged Frame-0 hot-reload state.
    pub fn flush(&self) -> FlushResult {
        let _guard = self.enter();
        crate::effect::flush_inner(&self.inner, None)
    }

    /// Runs synchronous two-wave ping-pong effect flushing while forwarding `payload` (e.g.
    /// `&mut Transaction` from `core/view`) to payload-receiving effects without TLS `RefCell`s.
    pub fn flush_with_payload(&self, payload: &mut dyn Any) -> FlushResult {
        let _guard = self.enter();
        crate::effect::flush_inner(&self.inner, Some(payload))
    }

    /// Captures a live `Signal -> Memo -> Effect -> Node` causality graph and recent flush
    /// timeline snapshot (opt-in `devtools` feature).
    #[cfg(feature = "devtools")]
    pub fn devtools_graph_snapshot(&self) -> crate::devtools::ReactiveGraphSnapshot {
        let core = self.inner.core.borrow();
        crate::devtools::snapshot_graph(&core)
    }

    /// Associates a live `EffectId` with the `NodeId` raw value it mutates (opt-in `devtools` feature).
    #[cfg(feature = "devtools")]
    pub fn devtools_bind_effect_node(&self, effect_id: crate::ids::EffectId, node_id: u32) {
        if effect_id.runtime_id != self.inner.id {
            return;
        }
        self.inner
            .core
            .borrow_mut()
            .devtools
            .bind_effect_node(effect_id.index, node_id);
    }

    /// Clears the recorded reactive flush timeline ring buffer (opt-in `devtools` feature).
    #[cfg(feature = "devtools")]
    pub fn devtools_clear_timeline(&self) {
        self.inner.core.borrow_mut().devtools.clear_timeline();
    }

    /// Number of currently live `Trigger` slots (diagnostic helper).
    #[inline]
    pub fn live_trigger_count(&self) -> usize {
        self.inner
            .core
            .borrow()
            .triggers
            .iter()
            .filter(|t| t.live)
            .count()
    }

    /// Total allocated `Trigger` slot table length including recycled slots (diagnostic helper).
    #[inline]
    pub fn trigger_slot_count(&self) -> usize {
        self.inner.core.borrow().triggers.len()
    }

    /// Runs all live pre-poll drain hooks if `wake_pending` was latched (0 borrows, 0 allocs when
    /// clean). Called automatically by [`Self::poll_work`] and `ReactiveSurface::reconcile`.
    #[inline]
    pub fn flush_drain_hooks(&self) {
        let _guard = self.enter();
        crate::executor::run_drain_hooks_if_woken(&self.inner);
    }

    /// Polls one snapshot of ready scoped tasks and drain hooks without opening a `NodeStore`
    /// `Transaction`. Returns `true` if dirty work remains or a wake arrived while arming `waker`.
    pub fn poll_work(&self, waker: &Waker) -> bool {
        let _guard = self.enter();
        crate::executor::poll_work_inner(&self.inner, waker)
    }

    /// Strictly arm-only, cancellation-safe future that resolves when background wakes, ready
    /// tasks, or dirty UI work become available.
    #[inline]
    pub fn wait_for_work(&self) -> WaitForWork {
        WaitForWork::new(Rc::clone(&self.inner))
    }

    /// Disposes `scope` and its descendants using 3-phase stack-local teardown.
    pub fn dispose_scope(&self, scope: ScopeId) {
        let _guard = self.enter();
        dispose_scope_inner(&self.inner, scope, None);
    }

    /// Disposes `scope` and its descendants, forwarding `payload` to `on_node_cleanup` callbacks.
    pub fn dispose_scope_with_payload(&self, scope: ScopeId, payload: &mut dyn Any) {
        let _guard = self.enter();
        dispose_scope_inner(&self.inner, scope, Some(payload));
    }

    /// Borrows the runtime's flat [`StateSlab`] immutably.
    #[inline]
    pub fn with_state_slab<R>(&self, f: impl FnOnce(&StateSlab) -> R) -> R {
        let slab = self.inner.state_slab.borrow();
        f(&slab)
    }

    /// Borrows the runtime's flat [`StateSlab`] mutably.
    #[inline]
    pub fn with_state_slab_mut<R>(&self, f: impl FnOnce(&mut StateSlab) -> R) -> R {
        let mut slab = self.inner.state_slab.borrow_mut();
        f(&mut slab)
    }

    /// Dumps every live flat signal slot verbatim (+ compaction if fragmentation > 25%).
    pub fn dump_all_state(&self) -> Vec<u8> {
        self.with_state_slab_mut(StateSlab::dump_all)
    }

    /// Dumps every live flat signal slot verbatim into `out`, reusing buffer capacity.
    pub fn dump_all_state_into(&self, out: &mut Vec<u8>) {
        self.with_state_slab_mut(|s| s.dump_all_into(out));
    }

    /// Dumps all non-volatile flat signal slots for cold disk persistence.
    pub fn dump_persisted_state(&self) -> Vec<u8> {
        self.with_state_slab_mut(StateSlab::dump_persisted)
    }

    /// Dumps all non-volatile flat signal slots into `out`, reusing buffer capacity.
    pub fn dump_persisted_state_into(&self, out: &mut Vec<u8>) {
        self.with_state_slab_mut(|s| s.dump_persisted_into(out));
    }

    /// Captures all live, non-volatile `StateSlab` slots owned by `scope` and its descendants.
    pub fn dump_scope_subtree(&self, scope: ScopeId) -> Vec<u8> {
        crate::state_slab::scoped::dump_scope_subtree_inner(&self.inner, scope)
    }

    /// Runs `f` inside `scope` with `bytes` staged for mount-time rehydration of `scope`'s subtree.
    pub fn with_scope_snapshot<R>(
        &self,
        scope: ScopeId,
        bytes: &[u8],
        f: impl FnOnce() -> R,
    ) -> Result<R, SnapshotError> {
        let _guard = self.enter();
        crate::state_slab::scoped::with_scope_snapshot_inner(&self.inner, scope, bytes, f)
    }

    /// Validates and stages a snapshot for zero-copy mount-time adoption.
    pub fn load_state_snapshot(&self, raw: &[u8]) -> Result<(), SnapshotError> {
        self.with_state_slab_mut(|s| s.load_snapshot(raw))
    }

    /// Validates `raw` and hydrates matching already-mounted live `StateSlab` slots in place by
    /// `(key, type_tag)`, notifying reactive subscribers for every slot whose payload changed.
    pub fn hydrate_live_state_snapshot(&self, raw: &[u8]) -> Result<HydrationReport, SnapshotError> {
        hydrate_live_state_snapshot_inner(&self.inner, raw)
    }

    /// Stages a pre-mount 3-way hot-reload merge (cleared strictly after Frame-0 `flush()`).
    pub fn stage_hot_reload(
        &self,
        base: Option<&[u8]>,
        archived: &[u8],
        policy: SlabConflictPolicy,
    ) -> Result<(), SnapshotError> {
        self.with_state_slab_mut(|s| s.stage_hot_reload(base, archived, policy))
    }

    /// Finalizes Frame-0 hydration explicitly (also runs automatically at the end of `flush()`).
    pub fn finish_frame_zero(&self) -> HydrationReport {
        self.with_state_slab_mut(StateSlab::finish_frame_zero)
    }

    /// Installs or clears an end-of-wave callback (used by `core/view` to flush `dirty_parents`).
    pub fn set_end_of_wave_hook(&self, hook: Option<Rc<RefCell<dyn FnMut()>>>) {
        self.inner.core.borrow_mut().end_of_wave_hook = hook;
    }

    /// Takes any unhandled error thrown outside an enclosing `ErrorContext`.
    pub fn take_unhandled_error(&self) -> Option<CapturedError> {
        self.inner.core.borrow_mut().unhandled_error.take()
    }

    /// Drains recorded debug-mode untracked-read diagnostics (empty in release builds).
    pub fn take_untracked_read_warnings(&self) -> Vec<UntrackedReadWarning> {
        #[cfg(debug_assertions)]
        {
            std::mem::take(&mut *self.inner.untracked_warnings.borrow_mut())
        }
        #[cfg(not(debug_assertions))]
        {
            Vec::new()
        }
    }
}

impl Drop for ReactiveRuntime {
    fn drop(&mut self) {
        let _guard = self.enter();
        dispose_scope_inner(&self.inner, ScopeId::ROOT, None);
    }
}

/// Returns the active [`SurfaceWaker`] for the current thread's [`ReactiveRuntime`].
#[inline]
pub fn current_surface_waker() -> SurfaceWaker {
    with_runtime(|rt| SurfaceWaker {
        inner: Arc::clone(&rt.surface_wake),
    })
}

/// Registers a callback to execute FIFO after all reactive waves settle in `flush()`.
#[inline]
pub fn on_post_mount(f: impl FnOnce() + 'static) {
    with_runtime(|rt| {
        let scope = rt.current_scope.get();
        rt.core
            .borrow_mut()
            .post_mount_hooks
            .push((scope, Box::new(f)));
    });
}
