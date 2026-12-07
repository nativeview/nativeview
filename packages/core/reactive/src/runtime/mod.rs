//! Per-surface `!Send` `ReactiveRuntime`, TLS runtime entry, and RAII execution guards.

mod core;

use std::any::Any;
use std::cell::{Cell, RefCell};
use std::panic::Location;
use std::rc::{Rc, Weak};
#[cfg(debug_assertions)]
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::task::Waker;

#[cfg(debug_assertions)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub(crate) struct RuntimeId(u64);

#[cfg(debug_assertions)]
static NEXT_RUNTIME_ID: AtomicU64 = AtomicU64::new(1);

use crate::boundary::CapturedError;
use crate::effect::FlushResult;
use crate::executor::{SurfaceWakeInner, SurfaceWaker, WaitForWork};
use crate::ids::{DepId, ReactiveError, ScopeId};
use crate::scope::dispose_scope_inner;
use crate::state_slab::{HydrationReport, SlabConflictPolicy, SnapshotError, StateSlab};

pub(crate) use core::{
    CallbackSlot, DerivedPropSlot, LocalEntry, ObserverFrame, RuntimeCore, StoredEntry, TriggerSlot,
};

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
    #[cfg(debug_assertions)]
    pub(crate) id: RuntimeId,
    pub(crate) core: RefCell<RuntimeCore>,
    pub(crate) state_slab: RefCell<StateSlab>,
    pub(crate) current_scope: Cell<ScopeId>,
    pub(crate) untrack_depth: Cell<u32>,
    pub(crate) batch_depth: Cell<u32>,
    pub(crate) component_mount_depth: Cell<u32>,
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
    static CURRENT_RUNTIME: RefCell<Option<Rc<RuntimeInner>>> = const { RefCell::new(None) };
}

/// Executes `f` against the active thread-local [`ReactiveRuntime`], returning
/// `Err(ReactiveError::NoCurrentRuntime)` if none is entered.
#[inline]
pub(crate) fn try_with_runtime<R>(f: impl FnOnce(&Rc<RuntimeInner>) -> R) -> Result<R, ReactiveError> {
    let rt = CURRENT_RUNTIME.with(|cell| cell.borrow().clone());
    match rt {
        Some(inner) => Ok(f(&inner)),
        None => Err(ReactiveError::NoCurrentRuntime),
    }
}

/// Executes `f` against the active thread-local [`ReactiveRuntime`].
#[inline]
pub(crate) fn with_runtime<R>(f: impl FnOnce(&Rc<RuntimeInner>) -> R) -> R {
    try_with_runtime(f).expect("no active ReactiveRuntime entered on current thread")
}

/// Returns `true` if a [`ReactiveRuntime`] is currently entered on this thread.
#[inline]
pub fn has_current_runtime() -> bool {
    CURRENT_RUNTIME.with(|cell| cell.borrow().is_some())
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

fn enter_inner(inner: &Rc<RuntimeInner>) -> EnterGuard {
    let prev = CURRENT_RUNTIME.with(|cell| cell.borrow_mut().replace(Rc::clone(inner)));
    EnterGuard { prev }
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
        Self {
            inner: Rc::new(RuntimeInner {
                #[cfg(debug_assertions)]
                id: RuntimeId(NEXT_RUNTIME_ID.fetch_add(1, Ordering::Relaxed)),
                core: RefCell::new(RuntimeCore::new()),
                state_slab: RefCell::new(StateSlab::new()),
                current_scope: Cell::new(ScopeId::ROOT),
                untrack_depth: Cell::new(0),
                batch_depth: Cell::new(0),
                component_mount_depth: Cell::new(0),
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
        CURRENT_RUNTIME.with(|cell| {
            cell.borrow().as_ref().map(|inner| RuntimeHandle {
                inner: Rc::downgrade(inner),
            })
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

/// RAII guard keeping a [`ReactiveRuntime`] entered as the thread-local active runtime.
pub struct EnterGuard {
    prev: Option<Rc<RuntimeInner>>,
}

impl Drop for EnterGuard {
    fn drop(&mut self) {
        let prev = self.prev.take();
        let old = CURRENT_RUNTIME
            .try_with(|cell| std::mem::replace(&mut *cell.borrow_mut(), prev))
            .ok()
            .flatten();
        drop(old);
    }
}

/// RAII guard temporarily switching `current_scope_id()` to a target [`ScopeId`].
pub struct ScopeGuard {
    rt: Rc<RuntimeInner>,
    prev: ScopeId,
}

impl ScopeGuard {
    /// Sets `scope` as active on the current runtime and returns a guard restoring the prior scope.
    #[inline]
    pub fn enter(scope: ScopeId) -> Self {
        with_runtime(|rt| Self::enter_on(Rc::clone(rt), scope))
    }

    #[inline]
    pub(crate) fn enter_on(rt: Rc<RuntimeInner>, scope: ScopeId) -> Self {
        let prev = rt.current_scope.replace(scope);
        Self { rt, prev }
    }
}

impl Drop for ScopeGuard {
    fn drop(&mut self) {
        self.rt.current_scope.set(self.prev);
    }
}

/// Runs `f` inside `scope`, restoring the previous active scope on return or unwind.
#[inline]
pub fn in_scope<R>(scope: ScopeId, f: impl FnOnce() -> R) -> R {
    let _guard = ScopeGuard::enter(scope);
    f()
}

/// RAII guard suspending reactive dependency tracking until dropped.
pub struct UntrackGuard {
    rt: Rc<RuntimeInner>,
}

impl UntrackGuard {
    /// Enters an untracked read section until the returned guard is dropped.
    #[inline]
    pub fn enter() -> Self {
        with_runtime(|rt| {
            rt.untrack_depth.set(rt.untrack_depth.get() + 1);
            Self { rt: Rc::clone(rt) }
        })
    }
}

impl Drop for UntrackGuard {
    fn drop(&mut self) {
        self.rt
            .untrack_depth
            .set(self.rt.untrack_depth.get().saturating_sub(1));
    }
}

/// RAII guard coalescing signal writes; skips auto-flush when unwinding (`std::thread::panicking()`).
pub struct BatchGuard {
    rt: Rc<RuntimeInner>,
}

impl BatchGuard {
    /// Begins a write batch, deferring auto-flush until the outermost guard drops.
    #[inline]
    pub fn enter() -> Self {
        with_runtime(|rt| {
            rt.batch_depth.set(rt.batch_depth.get() + 1);
            Self { rt: Rc::clone(rt) }
        })
    }
}

impl Drop for BatchGuard {
    fn drop(&mut self) {
        let next = self.rt.batch_depth.get().saturating_sub(1);
        self.rt.batch_depth.set(next);
        if next == 0 && !std::thread::panicking() {
            self.rt.maybe_auto_flush();
        }
    }
}

/// RAII guard marking execution of a component mount body for debug-mode untracked-read linting.
pub struct ComponentMountGuard {
    rt: Rc<RuntimeInner>,
}

impl ComponentMountGuard {
    /// Marks entry into a component mount body for debug untracked-read diagnostics.
    #[inline]
    pub fn enter() -> Self {
        with_runtime(|rt| {
            rt.component_mount_depth
                .set(rt.component_mount_depth.get() + 1);
            Self { rt: Rc::clone(rt) }
        })
    }
}

impl Drop for ComponentMountGuard {
    fn drop(&mut self) {
        self.rt
            .component_mount_depth
            .set(self.rt.component_mount_depth.get().saturating_sub(1));
    }
}

/// Executes `f` inside a component mount body context (enables debug-mode untracked-read lint).
#[inline]
pub fn with_component_mount<R>(f: impl FnOnce() -> R) -> R {
    let _guard = ComponentMountGuard::enter();
    f()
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
