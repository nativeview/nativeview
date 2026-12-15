//! RAII execution guards for [`crate::ReactiveRuntime`]: TLS runtime entry, scope switching,
//! untracked reads, write batching, and debug component-mount linting.

use std::marker::PhantomData;
use std::rc::Rc;

use crate::ids::ScopeId;

use super::{expect_current_runtime_rc, RuntimeInner, CURRENT_RUNTIME};

#[inline]
pub(crate) fn enter_inner(inner: &Rc<RuntimeInner>) -> EnterGuard {
    let ptr = Rc::into_raw(Rc::clone(inner));
    let prev = CURRENT_RUNTIME.with(|slot| slot.replace(ptr));
    EnterGuard {
        prev,
        _not_send: PhantomData,
    }
}

/// RAII guard keeping a [`crate::ReactiveRuntime`] entered as the thread-local active runtime.
///
/// Ownership invariant: every non-null `*const RuntimeInner` stored in `CURRENT_RUNTIME` or in
/// `EnterGuard::prev` owns one strong `Rc<RuntimeInner>` refcount (created via `Rc::into_raw`
/// and reclaimed via `Rc::from_raw`), keeping `EnterGuard` `'static` (no borrow conflict with
/// `&mut surface`) while remaining 100% memory-safe under `std::mem::forget` and out-of-order
/// drops.
pub struct EnterGuard {
    prev: *const RuntimeInner,
    _not_send: PhantomData<*const ()>,
}

impl Drop for EnterGuard {
    fn drop(&mut self) {
        let prev = std::mem::replace(&mut self.prev, std::ptr::null());
        match CURRENT_RUNTIME.try_with(|slot| slot.replace(prev)) {
            Ok(old) => {
                if !old.is_null() {
                    // SAFETY: `old` was installed by `enter_inner` via `Rc::into_raw`, transferring
                    // one owned strong refcount to `CURRENT_RUNTIME`, now reclaimed here.
                    unsafe {
                        drop(Rc::from_raw(old));
                    }
                }
            }
            Err(_) => {
                // Thread-local already destroyed during thread teardown: reclaim `prev` ourselves
                // so its owned strong refcount is not leaked.
                if !prev.is_null() {
                    // SAFETY: `prev` held one owned strong refcount transferred from `CURRENT_RUNTIME`.
                    unsafe {
                        drop(Rc::from_raw(prev));
                    }
                }
            }
        }
    }
}

/// Zero-refcount RAII scope guard borrowing a pinned `&'a RuntimeInner`.
pub(crate) struct ScopeRefGuard<'a> {
    rt: &'a RuntimeInner,
    prev: ScopeId,
}

impl<'a> ScopeRefGuard<'a> {
    #[inline]
    pub(crate) fn enter(rt: &'a RuntimeInner, scope: ScopeId) -> Self {
        let prev = rt.current_scope.replace(scope);
        Self { rt, prev }
    }
}

impl Drop for ScopeRefGuard<'_> {
    fn drop(&mut self) {
        self.rt.current_scope.set(self.prev);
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
        Self::enter_on(expect_current_runtime_rc(), scope)
    }

    #[inline]
    pub(crate) fn enter_on(rt: Rc<RuntimeInner>, scope: ScopeId) -> Self {
        assert!(
            scope.belongs_to(rt.id),
            "ScopeGuard::enter called with a ScopeId from a different ReactiveRuntime"
        );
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
        let rt = expect_current_runtime_rc();
        rt.untrack_depth.set(rt.untrack_depth.get() + 1);
        Self { rt }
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
        let rt = expect_current_runtime_rc();
        rt.batch_depth.set(rt.batch_depth.get() + 1);
        Self { rt }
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
        let rt = expect_current_runtime_rc();
        rt.component_mount_depth
            .set(rt.component_mount_depth.get() + 1);
        Self { rt }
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
