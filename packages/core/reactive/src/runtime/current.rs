//! The thread-local entered runtime and the scoped accessors over it: pinned (`Rc`, safe around
//! user code) and borrowed (zero refcount traffic, for code that never runs user code).

use std::cell::Cell;
use std::rc::Rc;

use crate::ids::{ReactiveError, RuntimeId};

use super::RuntimeInner;

thread_local! {
    pub(super) static CURRENT_RUNTIME: Cell<*const RuntimeInner> = const { Cell::new(std::ptr::null()) };
}

/// Upgrades the active thread-local [`RuntimeInner`] pointer into an owned [`Rc<RuntimeInner>`]
/// **before** forming any `&RuntimeInner` reference, returning `None` if no runtime is entered.
#[cfg_attr(target_arch = "wasm32", inline(never))]
#[cfg_attr(not(target_arch = "wasm32"), inline)]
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
#[cfg_attr(target_arch = "wasm32", inline(never))]
#[cfg_attr(not(target_arch = "wasm32"), inline)]
pub(crate) fn expect_current_runtime_rc() -> Rc<RuntimeInner> {
    current_runtime_rc().expect("no active ReactiveRuntime entered on current thread")
}

/// Returns the active TLS [`RuntimeInner`] pointer iff its [`RuntimeId`] matches `owner`.
#[cfg_attr(target_arch = "wasm32", inline(never))]
#[cfg_attr(not(target_arch = "wasm32"), inline)]
pub(crate) fn owned_runtime_ptr(owner: RuntimeId) -> Result<*const RuntimeInner, ReactiveError> {
    let ptr = CURRENT_RUNTIME.with(Cell::get);
    if ptr.is_null() {
        return Err(ReactiveError::NoCurrentRuntime);
    }
    // SAFETY: Every non-null pointer in `CURRENT_RUNTIME` owns a strong `Rc<RuntimeInner>`
    // refcount installed by `enter_inner`, and reading the immutable `id` runs zero user code.
    if unsafe { (*ptr).id } != owner {
        return Err(ReactiveError::WrongRuntime);
    }
    Ok(ptr)
}

/// Pins the active TLS [`RuntimeInner`] iff its [`RuntimeId`] matches `owner`.
#[cfg_attr(target_arch = "wasm32", inline(never))]
#[cfg_attr(not(target_arch = "wasm32"), inline)]
pub(crate) fn owned_runtime_rc(owner: RuntimeId) -> Result<Rc<RuntimeInner>, ReactiveError> {
    let ptr = owned_runtime_ptr(owner)?;
    // SAFETY: `owned_runtime_ptr` verified `ptr` is a live `CURRENT_RUNTIME` `Rc<RuntimeInner>`.
    unsafe {
        Rc::increment_strong_count(ptr);
        Ok(Rc::from_raw(ptr))
    }
}

/// Pins an owned [`Rc<RuntimeInner>`] from TLS before invoking `f`, returning
/// `Err(ReactiveError::NoCurrentRuntime)` if no runtime is entered.
///
/// Use this whenever `f` may execute arbitrary user code (closures, `Drop`, `Clone`,
/// `FlatState` / `FlatStateOwned` trait methods, or `maybe_auto_flush` / `flush_inner` /
/// `dispose_scope_inner`) that could drop an [`EnterGuard`] or [`ReactiveRuntime`] while `f`
/// is on the stack.
#[inline(always)]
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
#[inline(always)]
pub(crate) fn with_pinned_runtime<R>(f: impl FnOnce(&Rc<RuntimeInner>) -> R) -> R {
    let rt = expect_current_runtime_rc();
    f(&rt)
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
#[inline(always)]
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
#[inline(always)]
pub(crate) fn with_current_runtime<R>(f: impl FnOnce(&RuntimeInner) -> R) -> R {
    try_with_current_runtime(f).expect("no active ReactiveRuntime entered on current thread")
}

/// Executes `f` against the active thread-local [`RuntimeInner`], returning
/// `Err(ReactiveError::NoCurrentRuntime)` if none is entered.
///
/// See [`try_with_current_runtime`] for the strict zero-user-code precondition.
#[inline(always)]
pub(crate) fn try_with_runtime<R>(f: impl FnOnce(&RuntimeInner) -> R) -> Result<R, ReactiveError> {
    try_with_current_runtime(f).ok_or(ReactiveError::NoCurrentRuntime)
}

/// Executes `f` against the active runtime iff its [`RuntimeId`] matches `owner`, returning
/// `Err(ReactiveError::NoCurrentRuntime)` or `Err(ReactiveError::WrongRuntime)` otherwise.
#[inline(always)]
pub(crate) fn try_with_owned_runtime<R>(
    owner: RuntimeId,
    f: impl FnOnce(&RuntimeInner) -> R,
) -> Result<R, ReactiveError> {
    let ptr = owned_runtime_ptr(owner)?;
    // SAFETY: Caller upholds the zero-user-code precondition of `try_with_current_runtime`.
    Ok(f(unsafe { &*ptr }))
}

/// Pins the active runtime iff its [`RuntimeId`] matches `owner`, returning
/// `Err(ReactiveError::NoCurrentRuntime)` or `Err(ReactiveError::WrongRuntime)` otherwise.
#[inline(always)]
pub(crate) fn try_with_pinned_owned_runtime<R>(
    owner: RuntimeId,
    f: impl FnOnce(&Rc<RuntimeInner>) -> R,
) -> Result<R, ReactiveError> {
    let rt = owned_runtime_rc(owner)?;
    Ok(f(&rt))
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
