//! Cross-thread wake state of one surface: the latched `wake_pending` flag, the ready-task queue,
//! the armed host waker ([`SurfaceWakeInner`]), its thread-safe handle ([`SurfaceWaker`]), and the
//! arm-only [`WaitForWork`] future.

use core::fmt;
use core::future::Future;
use core::pin::Pin;
use core::task::{Context, Poll, Waker};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::ids::TaskSlotId;
use crate::runtime::RuntimeInner;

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

    /// Moves every queued ready task into `buf` (one lock, no allocation once `buf` has grown).
    #[inline]
    pub(crate) fn drain_ready_into(&self, buf: &mut Vec<TaskSlotId>) {
        buf.append(&mut self.ready_queue.lock().unwrap_or_else(|e| e.into_inner()));
    }

    /// Installs `waker` as the host waker and re-checks the cross-thread wake state under the same
    /// lock, so a wake racing the install is never lost. The replaced waker drops after unlocking.
    pub(crate) fn arm(&self, waker: &Waker) -> bool {
        let (woken, old_waker) = {
            let mut guard = self.host_waker.lock().unwrap_or_else(|e| e.into_inner());
            let old = guard.replace(waker.clone());
            (self.wake_pending.load(Ordering::SeqCst) || self.has_ready_tasks(), old)
        };
        drop(old_waker);
        woken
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
        self.inner.arm(waker)
    }
}

impl fmt::Debug for SurfaceWaker {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SurfaceWaker")
            .field("wake_pending", &self.is_wake_pending())
            .finish()
    }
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
        // Check UI-thread `has_dirty_work()` only after the arm released the mutex.
        if self.rt.surface_wake.arm(cx.waker()) || self.rt.has_dirty_work() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }
}
