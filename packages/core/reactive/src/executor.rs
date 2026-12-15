//! Scope-owned `!Send` task executor, indirect deduplicating `TaskWaker`, race-free
//! `SurfaceWaker`, pre-poll drain hooks, and strictly arm-only cancellation-safe `wait_for_work`.

use core::fmt;
use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Wake;

use crate::boundary::{catch_boundary_panic, report_error_in_scope};
use crate::ids::{
    next_gen, DrainHookId, DrainHookSlotId, InlineVec, ScopeId, TaskId, TaskSlotId,
};
use crate::runtime::{try_with_owned_runtime, with_pinned_runtime, RuntimeInner, ScopeRefGuard};

pub(crate) type BoxFuture = Pin<Box<dyn Future<Output = ()> + 'static>>;

/// Shared cross-thread wake state for one [`crate::ReactiveRuntime`].
pub(crate) struct SurfaceWakeInner {
    wake_pending: AtomicBool,
    ready_queue: Mutex<Vec<TaskSlotId>>,
    host_waker: Mutex<Option<Waker>>,
}

impl SurfaceWakeInner {
    pub(crate) fn new() -> Self {
        Self {
            wake_pending: AtomicBool::new(false),
            ready_queue: Mutex::new(Vec::with_capacity(16)),
            host_waker: Mutex::new(None),
        }
    }

    /// Marks `wake_pending` (`SeqCst`), clones `host_waker`, **unlocks**, and calls `w.wake()`.
    #[inline]
    pub(crate) fn wake(&self) {
        self.wake_pending.store(true, Ordering::SeqCst);
        let waker = {
            let guard = self.host_waker.lock().unwrap_or_else(|e| e.into_inner());
            guard.clone()
        };
        if let Some(w) = waker {
            w.wake();
        }
    }

    #[inline]
    pub(crate) fn is_wake_pending(&self) -> bool {
        self.wake_pending.load(Ordering::Acquire)
    }

    #[inline]
    pub(crate) fn take_wake_pending(&self) -> bool {
        self.wake_pending.swap(false, Ordering::AcqRel)
    }

    #[inline]
    pub(crate) fn has_ready_tasks(&self) -> bool {
        !self
            .ready_queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_empty()
    }

    #[inline]
    pub(crate) fn push_ready(&self, id: TaskSlotId) {
        self.ready_queue
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(id);
    }
}

/// Thread-safe handle used by background threads, timers, and `SharedAtomBridge` to wake a
/// surface's [`crate::ReactiveRuntime`] with zero lock contention during `Waker::wake()`.
#[derive(Clone)]
pub struct SurfaceWaker {
    pub(crate) inner: Arc<SurfaceWakeInner>,
}

impl SurfaceWaker {
    /// Signals that cross-thread work or drain-hook updates are ready and wakes any armed host waker.
    #[inline]
    pub fn wake(&self) {
        self.inner.wake();
    }

    /// Returns `true` if a cross-thread wake is currently latched.
    #[inline]
    pub fn is_wake_pending(&self) -> bool {
        self.inner.is_wake_pending()
    }

    /// Atomically clears and returns the cross-thread `wake_pending` flag.
    #[inline]
    pub fn take_wake_pending(&self) -> bool {
        self.inner.take_wake_pending()
    }

    /// Returns `true` if any spawned async tasks are currently queued for polling.
    #[inline]
    pub fn has_ready_tasks(&self) -> bool {
        self.inner.has_ready_tasks()
    }

    /// Arms `waker` as the surface's host waker and returns `true` if a cross-thread wake or
    /// ready async task is already pending.
    pub fn arm_waker(&self, waker: &Waker) -> bool {
        let (woken, old_waker) = {
            let mut guard = self
                .inner
                .host_waker
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let old = guard.replace(waker.clone());
            let woken = self.inner.wake_pending.load(Ordering::SeqCst)
                || self.inner.has_ready_tasks();
            (woken, old)
        };
        drop(old_waker);
        woken
    }
}

impl fmt::Debug for SurfaceWaker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SurfaceWaker")
            .field("wake_pending", &self.is_wake_pending())
            .finish()
    }
}

/// Indirect per-task waker that deduplicates repeated wakes to 1 enqueue (0 allocs) and always
/// routes through the surface's current `host_waker`.
struct TaskWakeSlot {
    task_id: TaskSlotId,
    queued: AtomicBool,
    surface: Arc<SurfaceWakeInner>,
}

impl Wake for TaskWakeSlot {
    #[inline]
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    #[inline]
    fn wake_by_ref(self: &Arc<Self>) {
        // Deduplicate repeated wakes before the task is polled: 0 locks, 0 allocs on repeats!
        if !self.queued.swap(true, Ordering::AcqRel) {
            self.surface.push_ready(self.task_id);
            self.surface.wake();
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum TaskState {
    Free,
    Idle,
    Polling,
    Completed,
    Cancelled,
}

struct TaskSlot {
    generation: u32,
    owner_scope: ScopeId,
    state: TaskState,
    fut: Option<BoxFuture>,
    wake_slot: Option<Arc<TaskWakeSlot>>,
    waker: Option<Waker>,
}

struct DrainHookSlot {
    generation: u32,
    live: bool,
    owner_scope: ScopeId,
    func: Option<Rc<dyn Fn()>>,
}

/// Scope-owned `!Send` async task executor embedded inside [`crate::ReactiveRuntime`].
pub(crate) struct TaskExecutor {
    tasks: Vec<TaskSlot>,
    free_tasks: VecDeque<u32>,
    drain_hooks: Vec<DrainHookSlot>,
    free_drain_hooks: VecDeque<u32>,
    poll_snapshot: Vec<TaskSlotId>,
}

impl TaskExecutor {
    pub(crate) fn new() -> Self {
        Self {
            tasks: Vec::new(),
            free_tasks: VecDeque::new(),
            drain_hooks: Vec::new(),
            free_drain_hooks: VecDeque::new(),
            poll_snapshot: Vec::with_capacity(16),
        }
    }

    pub(crate) fn spawn(
        &mut self,
        owner_scope: ScopeId,
        surface: &Arc<SurfaceWakeInner>,
        fut: BoxFuture,
    ) -> TaskSlotId {
        let id = if let Some(idx) = self.free_tasks.pop_front() {
            let generation = self.tasks[idx as usize].generation;
            TaskSlotId::new(idx, generation)
        } else {
            let idx = u32::try_from(self.tasks.len()).expect("TaskExecutor limit exceeded");
            self.tasks.push(TaskSlot {
                generation: 1,
                owner_scope,
                state: TaskState::Free,
                fut: None,
                wake_slot: None,
                waker: None,
            });
            TaskSlotId::new(idx, 1)
        };

        let wake_slot = Arc::new(TaskWakeSlot {
            task_id: id,
            queued: AtomicBool::new(true),
            surface: Arc::clone(surface),
        });
        let waker = Waker::from(Arc::clone(&wake_slot));

        let slot = &mut self.tasks[id.index as usize];
        slot.owner_scope = owner_scope;
        slot.state = TaskState::Idle;
        slot.fut = Some(fut);
        slot.wake_slot = Some(wake_slot);
        slot.waker = Some(waker);

        surface.push_ready(id);
        id
    }

    /// Cancels `id` and returns its future for dropping strictly outside runtime borrows.
    /// If `id` is currently `Polling`, marks it `Cancelled` so `poll_work_inner` drops it on exit.
    pub(crate) fn cancel_and_take_task(&mut self, id: TaskSlotId) -> Option<BoxFuture> {
        let slot = self.tasks.get_mut(id.index as usize)?;
        if slot.generation != id.generation {
            return None;
        }
        match slot.state {
            TaskState::Idle => {
                slot.state = TaskState::Cancelled;
                slot.generation = next_gen(slot.generation);
                slot.wake_slot = None;
                slot.waker = None;
                let fut = slot.fut.take();
                self.free_tasks.push_back(id.index);
                fut
            }
            TaskState::Polling => {
                // Currently executing on stack: mark Cancelled so poll_work drops `fut` on return!
                slot.state = TaskState::Cancelled;
                None
            }
            TaskState::Free | TaskState::Completed | TaskState::Cancelled => None,
        }
    }

    pub(crate) fn is_alive(&self, id: TaskSlotId) -> bool {
        self.tasks.get(id.index as usize).is_some_and(|s| {
            s.generation == id.generation && matches!(s.state, TaskState::Idle | TaskState::Polling)
        })
    }

    pub(crate) fn add_drain_hook(
        &mut self,
        owner_scope: ScopeId,
        hook: Rc<dyn Fn()>,
    ) -> DrainHookSlotId {
        if let Some(idx) = self.free_drain_hooks.pop_front() {
            let s = &mut self.drain_hooks[idx as usize];
            let generation = s.generation;
            s.live = true;
            s.owner_scope = owner_scope;
            s.func = Some(hook);
            DrainHookSlotId::new(idx, generation)
        } else {
            let idx = u32::try_from(self.drain_hooks.len()).expect("DrainHook limit exceeded");
            self.drain_hooks.push(DrainHookSlot {
                generation: 1,
                live: true,
                owner_scope,
                func: Some(hook),
            });
            DrainHookSlotId::new(idx, 1)
        }
    }

    pub(crate) fn remove_drain_hook(&mut self, id: DrainHookSlotId) -> Option<Rc<dyn Fn()>> {
        let slot = self.drain_hooks.get_mut(id.index as usize)?;
        if !slot.live || slot.generation != id.generation {
            return None;
        }
        slot.live = false;
        slot.generation = next_gen(slot.generation);
        self.free_drain_hooks.push_back(id.index);
        slot.func.take()
    }
}

/// Owner-qualified `Copy` handle to a scoped `!Send` async task.
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Task {
    id: TaskId,
}

impl Task {
    /// Returns the owner-qualified generational [`TaskId`] identifying this spawned task.
    #[inline]
    pub const fn id(self) -> TaskId {
        self.id
    }

    /// Returns `true` if this task has not completed or been cancelled on its owning runtime.
    #[inline]
    pub fn is_alive(self) -> bool {
        try_with_owned_runtime(self.id.runtime_id, |rt| {
            rt.core.borrow().executor.is_alive(self.id.slot_id())
        })
        .unwrap_or(false)
    }

    /// Cancels this task immediately, dropping its future strictly outside runtime borrows.
    pub fn cancel(self) {
        let fut = try_with_owned_runtime(self.id.runtime_id, |rt| {
            rt.core
                .borrow_mut()
                .executor
                .cancel_and_take_task(self.id.slot_id())
        })
        .ok()
        .flatten();
        if let Some(f) = fut {
            let _ = catch_boundary_panic(move || drop(f));
        }
    }
}

/// Spawns a `!Send` async task owned by the current scope.
///
/// Returns `None` (without panicking) if the current scope is `Disposing` or `Dead`.
pub fn spawn<F>(future: F) -> Option<Task>
where
    F: Future<Output = ()> + 'static,
{
    spawn_in_scope(crate::scope::current_scope_id(), future)
}

/// Spawns a `!Send` async task owned by an explicit `scope` (e.g. an ancestor provider scope so
/// the task survives leaf unmount and cancels automatically when `scope` unmounts).
///
/// Returns `None` if `scope` is `Disposing` or `Dead`.
pub fn spawn_in_scope<F>(scope: ScopeId, future: F) -> Option<Task>
where
    F: Future<Output = ()> + 'static,
{
    with_pinned_runtime(|rt| {
        let id = {
            let mut core = rt.core.borrow_mut();
            if !core.scopes.is_alive(scope) {
                return None;
            }
            let id = core
                .executor
                .spawn(scope, &rt.surface_wake, Box::pin(future));
            core.scopes.records[scope.index as usize].owned_tasks.push(id);
            id
        };
        // Invoke `host_waker.wake()` strictly AFTER dropping `rt.core.borrow_mut()` so
        // synchronous same-thread wakers calling `rt.has_dirty_work()` never hit a BorrowError!
        rt.surface_wake.wake();
        Some(Task {
            id: TaskId::new(id.index, id.generation, rt.id),
        })
    })
}

/// Registers a pre-poll drain hook owned by `scope` (invoked whenever `wake_pending` was latched
/// before `poll_work` or `reconcile`). Automatically unregisters when `scope` disposes.
pub fn register_drain_hook(scope: ScopeId, hook: impl Fn() + 'static) -> Option<DrainHookId> {
    with_pinned_runtime(|rt| {
        let mut core = rt.core.borrow_mut();
        if !core.scopes.is_alive(scope) {
            return None;
        }
        let id = core.executor.add_drain_hook(scope, Rc::new(hook));
        core.scopes.records[scope.index as usize]
            .owned_drain_hooks
            .push(id);
        Some(DrainHookId::new(id.index, id.generation, rt.id))
    })
}

/// Runs all live pre-poll drain hooks if `wake_pending` was latched (0 heap allocs for `<= 8` hooks).
pub(crate) fn run_drain_hooks_if_woken(rt: &Rc<RuntimeInner>) {
    if !rt.surface_wake.take_wake_pending() {
        return;
    }
    let mut hooks: InlineVec<(ScopeId, Rc<dyn Fn()>), 8> = InlineVec::new();
    {
        let core = rt.core.borrow();
        for h in &core.executor.drain_hooks {
            if h.live
                && core.scopes.is_alive(h.owner_scope)
                && let Some(ref f) = h.func
            {
                hooks.push((h.owner_scope, Rc::clone(f)));
            }
        }
    }
    hooks.drain_fifo(|(owner_scope, hook)| {
        let _guard = ScopeRefGuard::enter(rt, owner_scope);
        let outcome = catch_boundary_panic(move || hook());
        if let Err(err) = outcome {
            report_error_in_scope(rt, owner_scope, err);
        }
    });
}

/// Strict `poll_work(&Waker) -> bool` implementation (§3.3):
/// 1. If `wake_pending.swap(false, AcqRel)` -> run pre-poll drain hooks.
/// 2. Take **one** snapshot of `ready_tasks` and poll each outside runtime borrows.
///    Re-verifies `(generation, Polling)` before storing `fut` back; else drops `fut` outside borrows.
/// 3. If `runtime.has_dirty_work()` -> return `true`.
/// 4. Else lock `host_waker`, install `waker.clone()`, and re-check
///    `wake_pending || !ready_queue.is_empty() || has_dirty_work()` **under lock**.
pub(crate) fn poll_work_inner(rt: &Rc<RuntimeInner>, host_waker: &Waker) -> bool {
    run_drain_hooks_if_woken(rt);

    // Take one snapshot of ready tasks into a reusable buffer.
    let mut snapshot = {
        let mut core = rt.core.borrow_mut();
        let mut buf = core::mem::take(&mut core.executor.poll_snapshot);
        buf.clear();
        let mut q = rt
            .surface_wake
            .ready_queue
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        buf.append(&mut *q);
        buf
    };

    for &tid in &snapshot {
        // Extract `(fut, waker, owner_scope)` under brief borrow and mark `Polling`.
        let extracted = {
            let mut core_guard = rt.core.borrow_mut();
            let core = &mut *core_guard;
            let Some(slot) = core.executor.tasks.get_mut(tid.index as usize) else {
                continue;
            };
            if slot.generation != tid.generation || slot.state != TaskState::Idle {
                continue;
            }
            let owner = slot.owner_scope;
            if core.scopes.is_disposing_or_dead(owner) || core.scopes.is_faulted(owner) {
                continue;
            }
            // Clear `queued` BEFORE polling so a wake during `poll()` re-enqueues this task!
            if let Some(ref ws) = slot.wake_slot {
                ws.queued.store(false, Ordering::Release);
            }
            let Some(fut) = slot.fut.take() else {
                continue;
            };
            let Some(waker) = slot.waker.clone() else {
                slot.fut = Some(fut);
                continue;
            };
            slot.state = TaskState::Polling;
            Some((fut, waker, owner))
        };

        let Some((mut fut, task_waker, owner_scope)) = extracted else {
            continue;
        };

        // Poll strictly OUTSIDE all runtime borrows inside `ScopeGuard` + panic capture!
        let poll_outcome = {
            let _scope_guard = ScopeRefGuard::enter(rt, owner_scope);
            catch_boundary_panic(move || {
                let mut cx = Context::from_waker(&task_waker);
                let poll = fut.as_mut().poll(&mut cx);
                (poll, fut)
            })
        };

        match poll_outcome {
            Ok((Poll::Pending, fut)) => {
                // Re-verify `(generation, Polling)` and scope liveness before storing `fut` back!
                let mut drop_outside: Option<BoxFuture> = None;
                {
                    let mut core = rt.core.borrow_mut();
                    let keep = core
                        .executor
                        .tasks
                        .get(tid.index as usize)
                        .is_some_and(|s| {
                            s.generation == tid.generation
                                && s.state == TaskState::Polling
                                && core.scopes.is_alive(owner_scope)
                                && !core.scopes.is_faulted(owner_scope)
                        });
                    if keep {
                        let slot = &mut core.executor.tasks[tid.index as usize];
                        slot.state = TaskState::Idle;
                        slot.fut = Some(fut);
                    } else {
                        if let Some(slot) = core.executor.tasks.get_mut(tid.index as usize)
                            && slot.generation == tid.generation
                        {
                            slot.state = TaskState::Cancelled;
                            slot.generation = next_gen(slot.generation);
                            slot.wake_slot = None;
                            slot.waker = None;
                            core.executor.free_tasks.push_back(tid.index);
                        }
                        drop_outside = Some(fut);
                    }
                }
                if let Some(f) = drop_outside {
                    let _ = catch_boundary_panic(move || drop(f));
                }
            }
            Ok((Poll::Ready(()), fut)) => {
                {
                    let mut core = rt.core.borrow_mut();
                    if let Some(slot) = core.executor.tasks.get_mut(tid.index as usize)
                        && slot.generation == tid.generation
                    {
                        slot.state = TaskState::Completed;
                        slot.generation = next_gen(slot.generation);
                        slot.wake_slot = None;
                        slot.waker = None;
                        core.executor.free_tasks.push_back(tid.index);
                    }
                }
                // Drop completed future synchronously OUTSIDE all borrows!
                let _ = catch_boundary_panic(move || drop(fut));
            }
            Err(captured) => {
                {
                    let mut core = rt.core.borrow_mut();
                    if let Some(slot) = core.executor.tasks.get_mut(tid.index as usize)
                        && slot.generation == tid.generation
                    {
                        slot.state = TaskState::Cancelled;
                        slot.generation = next_gen(slot.generation);
                        slot.wake_slot = None;
                        slot.waker = None;
                        core.executor.free_tasks.push_back(tid.index);
                    }
                }
                report_error_in_scope(rt, owner_scope, captured);
            }
        }
    }

    // Return reusable snapshot buffer.
    snapshot.clear();
    {
        let mut core = rt.core.borrow_mut();
        if snapshot.capacity() >= core.executor.poll_snapshot.capacity() {
            core.executor.poll_snapshot = snapshot;
        }
    }

    if rt.has_dirty_work() {
        return true;
    }

    // Arm `host_waker` and double-check cross-thread wake state under lock; drop replaced waker
    // and check UI-thread `has_dirty_work()` strictly outside the mutex.
    let (woken, old_waker) = {
        let mut guard = rt
            .surface_wake
            .host_waker
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let old = guard.replace(host_waker.clone());
        let woken = rt.surface_wake.wake_pending.load(Ordering::SeqCst)
            || rt.surface_wake.has_ready_tasks();
        (woken, old)
    };
    drop(old_waker);
    woken || rt.has_dirty_work()
}

/// Strictly arm-only, 100% cancellation-safe future returned by
/// [`crate::ReactiveRuntime::wait_for_work`].
///
/// Never runs drain hooks, never polls tasks, and never touches `NodeStore`. Safe to drop at any
/// time inside `tokio::select!` or custom async event loops.
pub struct WaitForWork {
    rt: Rc<RuntimeInner>,
}

impl WaitForWork {
    pub(crate) fn new(rt: Rc<RuntimeInner>) -> Self {
        Self { rt }
    }
}

impl Future for WaitForWork {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        if self.rt.surface_wake.is_wake_pending()
            || self.rt.surface_wake.has_ready_tasks()
            || self.rt.has_dirty_work()
        {
            return Poll::Ready(());
        }
        // Arm host_waker and double-check cross-thread wake state under lock; drop replaced waker
        // and check UI-thread `has_dirty_work()` strictly outside the mutex.
        let (woken, old_waker) = {
            let mut guard = self
                .rt
                .surface_wake
                .host_waker
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let old = guard.replace(cx.waker().clone());
            let woken = self.rt.surface_wake.wake_pending.load(Ordering::SeqCst)
                || self.rt.surface_wake.has_ready_tasks();
            (woken, old)
        };
        drop(old_waker);
        if woken || self.rt.has_dirty_work() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }
}

const _: () = {
    assert!(size_of::<Task>() == 16);
    assert!(size_of::<Option<Task>>() == 16);
};
