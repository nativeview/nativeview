//! Sound `ErrorContext` (non-unwinding `throw_error` + `#[cfg(panic = "unwind")]` capture)
//! and many-to-many `SuspenseContext` with descendant-owned RAII `SuspendGuard`.

use core::fmt;
use core::panic::Location;
use std::any::Any;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::ids::ScopeId;
use crate::runtime::{has_current_runtime, try_with_runtime, with_pinned_runtime, RuntimeInner};
use crate::scope::{provide_context, provide_context_in_scope};
use crate::signal::{Callback, Trigger};

// ===========================================================================
// ErrorContext, UiError, CapturedError, UiErrorReport, ErrorBoundaryReset
// ===========================================================================

/// Structured UI error carrying a message and optional `file:line:col` caller location.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiError {
    /// Human-readable error message.
    pub message: String,
    /// Optional `file:line:column` source location where the error was constructed.
    pub source_location: Option<String>,
}

impl UiError {
    /// Creates a [`UiError`] capturing the caller's `file:line:column` location.
    #[track_caller]
    pub fn new(message: impl Into<String>) -> Self {
        let loc = Location::caller();
        Self {
            message: message.into(),
            source_location: Some(format!("{}:{}:{}", loc.file(), loc.line(), loc.column())),
        }
    }

    /// Creates a [`UiError`] with an explicit source location override.
    pub fn with_location(message: impl Into<String>, source_location: Option<String>) -> Self {
        Self {
            message: message.into(),
            source_location,
        }
    }
}

impl fmt::Display for UiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for UiError {}

/// Convenience constructor recording the caller's source location.
#[track_caller]
#[inline]
pub fn ui_error(message: impl Into<String>) -> UiError {
    UiError::new(message)
}

/// Type-erased, cloneable error or caught panic payload delivered to an [`ErrorContext`].
#[derive(Clone)]
pub struct CapturedError {
    inner: Rc<CapturedErrorInner>,
}

enum CapturedErrorInner {
    Error(Box<dyn std::error::Error + 'static>),
    Panic(String),
}

impl CapturedError {
    /// Wraps any `std::error::Error + 'static` into a [`CapturedError`].
    pub fn from_error<E: std::error::Error + 'static>(err: E) -> Self {
        Self {
            inner: Rc::new(CapturedErrorInner::Error(Box::new(err))),
        }
    }

    /// Wraps a caught panic payload (`Box<dyn Any + Send>`) into a [`CapturedError`].
    #[expect(
        clippy::disallowed_methods,
        reason = "catch_unwind delivers Box<dyn Any + Send>; downcasting to &str/String is the standard panic payload extraction boundary"
    )]
    pub fn from_panic_payload(payload: Box<dyn Any + Send>) -> Self {
        let msg = if let Some(s) = payload.downcast_ref::<&str>() {
            format!("Encountered panic: {s}")
        } else if let Some(s) = payload.downcast_ref::<String>() {
            format!("Encountered panic: {s}")
        } else {
            "Encountered panic: <non-string payload>".to_string()
        };
        Self {
            inner: Rc::new(CapturedErrorInner::Panic(msg)),
        }
    }

    /// Attempts to downcast the underlying error to concrete type `E`.
    #[inline]
    pub fn downcast_ref<E: std::error::Error + 'static>(&self) -> Option<&E> {
        match &*self.inner {
            CapturedErrorInner::Error(err) => err.downcast_ref::<E>(),
            CapturedErrorInner::Panic(_) => None,
        }
    }

    /// Returns `true` if this error originated from a caught Rust panic.
    #[inline]
    pub fn is_panic(&self) -> bool {
        matches!(&*self.inner, CapturedErrorInner::Panic(_))
    }
}

impl<E: std::error::Error + 'static> From<E> for CapturedError {
    #[inline]
    fn from(err: E) -> Self {
        Self::from_error(err)
    }
}

impl fmt::Display for CapturedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &*self.inner {
            CapturedErrorInner::Error(e) => fmt::Display::fmt(e, f),
            CapturedErrorInner::Panic(msg) => f.write_str(msg),
        }
    }
}

impl fmt::Debug for CapturedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &*self.inner {
            CapturedErrorInner::Error(e) => fmt::Debug::fmt(e, f),
            CapturedErrorInner::Panic(msg) => write!(f, "CapturedError::Panic({msg:?})"),
        }
    }
}

/// Structured diagnostic report passed to `ErrorBoundary` fallbacks and `on_error` hooks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiErrorReport {
    /// Human-readable summary of the captured error or panic.
    pub message: String,
    /// Optional `file:line:column` source location if the error was a [`UiError`].
    pub source_location: Option<String>,
    /// Number of times this error boundary has been reset so far.
    pub reset_count: u32,
    /// Whether the captured failure originated from a Rust unwind panic.
    pub is_panic: bool,
}

impl UiErrorReport {
    /// Builds a [`UiErrorReport`] from a [`CapturedError`] and the current `reset_count`.
    pub fn from_captured(error: &CapturedError, reset_count: u32) -> Self {
        if let Some(ui_err) = error.downcast_ref::<UiError>() {
            return Self {
                message: ui_err.message.clone(),
                source_location: ui_err.source_location.clone(),
                reset_count,
                is_panic: false,
            };
        }
        Self {
            message: error.to_string(),
            source_location: None,
            reset_count,
            is_panic: error.is_panic(),
        }
    }
}

struct ErrorContextInner {
    boundary_scope: ScopeId,
    pending_error: Option<CapturedError>,
    tripped: bool,
    trigger: Trigger,
}

/// Context provided by an `ErrorBoundary` capturing descendant `throw_error` calls and panics.
#[derive(Clone)]
pub struct ErrorContext {
    inner: Rc<RefCell<ErrorContextInner>>,
}

impl PartialEq for ErrorContext {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.inner, &other.inner)
    }
}

impl Eq for ErrorContext {}

impl ErrorContext {
    /// Creates an [`ErrorContext`] anchored to `boundary_scope`.
    pub fn new_in_scope(boundary_scope: ScopeId) -> Self {
        Self {
            inner: Rc::new(RefCell::new(ErrorContextInner {
                boundary_scope,
                pending_error: None,
                tripped: false,
                trigger: Trigger::new_in_scope(boundary_scope),
            })),
        }
    }

    /// Creates and provides an [`ErrorContext`] in the current scope.
    pub fn provide() -> Self {
        let scope = crate::scope::current_scope_id();
        let ctx = Self::new_in_scope(scope);
        provide_context(ctx.clone());
        ctx
    }

    /// Creates and provides an [`ErrorContext`] in an explicit `scope`.
    pub fn provide_in_scope(scope: ScopeId) -> Self {
        let ctx = Self::new_in_scope(scope);
        provide_context_in_scope(scope, ctx.clone());
        ctx
    }

    /// Returns the [`ScopeId`] that owns this error boundary.
    #[inline]
    pub fn boundary_scope(&self) -> ScopeId {
        self.inner.borrow().boundary_scope
    }

    /// Returns `true` if this boundary is currently tripped (tracks reactive trigger).
    #[inline]
    pub fn is_tripped(&self) -> bool {
        let (tripped, trigger) = {
            let g = self.inner.borrow();
            (g.tripped, g.trigger)
        };
        trigger.track();
        tripped
    }

    /// Untracked check of whether this boundary is currently tripped.
    #[inline]
    pub fn is_tripped_untracked(&self) -> bool {
        self.inner.borrow().tripped
    }

    /// Returns `true` while this boundary can absorb errors: either not yet tripped, or tripped
    /// during the current flush before its fallback has called [`Self::take_pending_error`].
    /// Once `take_pending_error()` has run (`tripped && pending_error.is_none()`), any subsequent
    /// error (such as a fault thrown by the fallback itself) escalates to an enclosing boundary.
    #[inline]
    pub fn can_absorb_error_untracked(&self) -> bool {
        let g = self.inner.borrow();
        !g.tripped || g.pending_error.is_some()
    }

    /// Returns the currently captured error (tracks reactive trigger).
    pub fn error(&self) -> Option<CapturedError> {
        let (err, trigger) = {
            let g = self.inner.borrow();
            (g.pending_error.clone(), g.trigger)
        };
        trigger.track();
        err
    }

    /// Untracked peek at the captured error.
    pub fn peek_error(&self) -> Option<CapturedError> {
        self.inner.borrow().pending_error.clone()
    }

    /// Takes the pending error while keeping `tripped == true` (used by `ErrorBoundary::mount`).
    pub fn take_pending_error(&self) -> Option<CapturedError> {
        self.inner.borrow_mut().pending_error.take()
    }

    /// Records `error`, marks this boundary tripped, and notifies subscribers.
    ///
    /// If another error was already queued before [`Self::take_pending_error`] ran (e.g. a second
    /// child component faulting in the same reactive flush), the first error is preserved without
    /// triggering a redundant notification.
    pub fn record_error(&self, error: CapturedError) {
        let (boundary_scope, notify) = {
            let mut g = self.inner.borrow_mut();
            let first = !g.tripped;
            if g.pending_error.is_none() {
                g.pending_error = Some(error);
            }
            g.tripped = true;
            (g.boundary_scope, first.then_some(g.trigger))
        };
        let _ = try_with_runtime(|rt| {
            if let Ok(mut core) = rt.core.try_borrow_mut() {
                core.bump_scope_fault_epoch(boundary_scope);
            }
        });
        if let Some(trigger) = notify {
            trigger.notify();
        }
    }

    /// Clears captured errors, resets `tripped = false`, clears fault state across this boundary's
    /// subtree, and notifies subscribers so the boundary cleanly remounts or recovers.
    pub fn clear_errors(&self) {
        let (boundary_scope, trigger) = {
            let mut g = self.inner.borrow_mut();
            g.pending_error = None;
            g.tripped = false;
            (g.boundary_scope, g.trigger)
        };
        let _ = try_with_runtime(|rt| {
            rt.core.borrow_mut().clear_subtree_faults(boundary_scope);
        });
        trigger.notify();
    }
}

/// Cloneable recovery handle delivered to `ErrorBoundary` fallback UIs.
#[derive(Clone)]
pub struct ErrorBoundaryReset {
    context: ErrorContext,
    reset_count: Rc<Cell<u32>>,
    on_reset: Option<Callback<u32>>,
}

impl PartialEq for ErrorBoundaryReset {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        self.context == other.context && Rc::ptr_eq(&self.reset_count, &other.reset_count)
    }
}

impl ErrorBoundaryReset {
    /// Creates a reset handle for `context` with an optional callback invoked with the new reset count.
    pub fn new(context: ErrorContext, on_reset: Option<Callback<u32>>) -> Self {
        Self {
            context,
            reset_count: Rc::new(Cell::new(0)),
            on_reset,
        }
    }

    /// Increments the reset counter, invokes `on_reset`, and clears errors on the boundary context.
    pub fn reset(&self) {
        let next = self.reset_count.get().saturating_add(1);
        self.reset_count.set(next);
        if let Some(cb) = self.on_reset {
            let _ = cb.try_call(next);
        }
        self.context.clear_errors();
    }

    /// Returns how many times [`Self::reset`] has been called on this boundary.
    #[inline]
    pub fn reset_count(&self) -> u32 {
        self.reset_count.get()
    }
}

/// Throws `error` into the current scope: marks the current scope `faulted = true` and records
/// the error on the nearest enclosing [`ErrorContext`] that can still absorb errors (works
/// identically on `wasm32` with `panic = "abort"` and native!).
pub fn throw_error(error: impl Into<CapturedError>) {
    let captured = error.into();
    with_pinned_runtime(|rt| {
        let sid = rt.current_scope.get();
        report_error_in_scope(rt, sid, captured);
    });
}

/// Convenience helper throwing a [`UiError`] with caller source location.
#[track_caller]
#[inline]
pub fn throw_ui_error(message: impl Into<String>) {
    throw_error(UiError::new(message));
}

/// Returns the nearest enclosing [`ErrorContext`] from the active scope that can still absorb
/// errors (`can_absorb_error_untracked()`), or `None` if none exists or no runtime is entered.
///
/// Mirrors [`throw_error`] escalation: when called inside an already-tripped boundary's fallback,
/// this skips the tripped boundary and resolves to the enclosing untripped [`ErrorContext`].
#[must_use]
pub fn find_absorbable_error_context() -> Option<ErrorContext> {
    try_with_runtime(|rt| {
        let sid = rt.current_scope.get();
        rt.core
            .borrow()
            .scopes
            .find_context_matching::<ErrorContext, ErrorContext>(sid, |_sid, ctx| {
                ctx.can_absorb_error_untracked().then(|| ctx.clone())
            })
    })
    .ok()
    .flatten()
}

/// Internal helper marking `scope` faulted and routing `error` to the nearest enclosing
/// [`ErrorContext`] that can still absorb errors (or `runtime.unhandled_error` if none exists).
pub(crate) fn report_error_in_scope(rt: &Rc<RuntimeInner>, scope: ScopeId, error: CapturedError) {
    let target_ctx = {
        let mut core = rt.core.borrow_mut();
        let ctx = core.scopes.find_context_matching::<ErrorContext, ErrorContext>(
            scope,
            |_sid, ctx| ctx.can_absorb_error_untracked().then(|| ctx.clone()),
        );
        // Never mark `target_ctx.boundary_scope()` itself faulted so the boundary's own
        // fallback/recovery effects remain live!
        let is_own_boundary = ctx.as_ref().is_some_and(|c| c.boundary_scope() == scope);
        if !is_own_boundary {
            core.mark_scope_faulted(scope);
        } else {
            core.bump_scope_fault_epoch(scope);
        }
        ctx
    };
    if let Some(ctx) = target_ctx {
        ctx.record_error(error);
    } else {
        let prev = rt.core.borrow_mut().unhandled_error.replace(error);
        drop(prev);
    }
}

/// Executes `f`, capturing Rust unwind panics on unwind-capable targets (`#[cfg(panic = "unwind")]`)
/// and running directly on abort targets (`wasm32`).
#[inline]
pub fn catch_boundary_panic<R>(f: impl FnOnce() -> R) -> Result<R, CapturedError> {
    #[cfg(panic = "unwind")]
    {
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(f))
            .map_err(CapturedError::from_panic_payload)
    }
    #[cfg(not(panic = "unwind"))]
    {
        Ok(f())
    }
}

// ===========================================================================
// SuspenseContext & RAII SuspendGuard (Many-to-Many, Zero Deadlock)
// ===========================================================================

struct SuspenseInner {
    pending_count: usize,
    state_trigger: Trigger,
    count_trigger: Trigger,
}

/// Many-to-many suspense boundary context tracking active descendant [`SuspendGuard`]s.
///
/// Multiple boundaries can wait on one shared fetch, and disposing any suspending descendant
/// (e.g. via a sibling `ErrorBoundary`) drops its [`SuspendGuard`] automatically — zero deadlock!
#[derive(Clone)]
pub struct SuspenseContext {
    inner: Rc<RefCell<SuspenseInner>>,
}

impl PartialEq for SuspenseContext {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.inner, &other.inner)
    }
}

impl Eq for SuspenseContext {}

impl SuspenseContext {
    /// Creates a [`SuspenseContext`] owned by the current reactive scope.
    pub fn new() -> Self {
        Self::new_in_scope(crate::scope::current_scope_id())
    }

    /// Creates a [`SuspenseContext`] owned by `scope`.
    pub fn new_in_scope(scope: ScopeId) -> Self {
        Self {
            inner: Rc::new(RefCell::new(SuspenseInner {
                pending_count: 0,
                state_trigger: Trigger::new_in_scope(scope),
                count_trigger: Trigger::new_in_scope(scope),
            })),
        }
    }

    /// Creates and provides a [`SuspenseContext`] on the current scope.
    pub fn provide() -> Self {
        let ctx = Self::new();
        provide_context(ctx.clone());
        ctx
    }

    /// Returns `true` while `pending_count > 0`, subscribing the active observer to `0 <-> 1` transitions.
    #[inline]
    pub fn is_suspended(&self) -> bool {
        let (count, trigger) = {
            let g = self.inner.borrow();
            (g.pending_count, g.state_trigger)
        };
        trigger.track();
        count > 0
    }

    /// Current active [`SuspendGuard`] count (tracks reactive `count_trigger` on every change).
    #[inline]
    pub fn pending_count(&self) -> usize {
        let (count, trigger) = {
            let g = self.inner.borrow();
            (g.pending_count, g.count_trigger)
        };
        trigger.track();
        count
    }

    /// Untracked check of whether `pending_count > 0`.
    #[inline]
    pub fn is_suspended_untracked(&self) -> bool {
        self.inner.borrow().pending_count > 0
    }

    /// Acquires an RAII [`SuspendGuard`] owned by the calling descendant scope/effect.
    pub fn suspend(&self) -> SuspendGuard {
        let (notify_state, count_trigger) = {
            let mut g = self.inner.borrow_mut();
            let prev = g.pending_count;
            g.pending_count = prev.saturating_add(1);
            ((prev == 0).then_some(g.state_trigger), g.count_trigger)
        };
        notify_suspense_triggers(notify_state, count_trigger);
        SuspendGuard {
            inner: Rc::clone(&self.inner),
            active: true,
        }
    }
}

fn notify_suspense_triggers(state_trigger: Option<Trigger>, count_trigger: Trigger) {
    if let Some(st) = state_trigger {
        if has_current_runtime() {
            crate::effect::batch(|| {
                st.notify();
                count_trigger.notify();
            });
        } else {
            st.notify();
            count_trigger.notify();
        }
    } else {
        count_trigger.notify();
    }
}

impl Default for SuspenseContext {
    fn default() -> Self {
        Self::new()
    }
}

/// Descendant-owned RAII guard keeping an enclosing [`SuspenseContext`] suspended until dropped
/// or resolved. Dropping automatically decrements `pending_count` and wakes the boundary on `1 -> 0`.
pub struct SuspendGuard {
    inner: Rc<RefCell<SuspenseInner>>,
    active: bool,
}

impl SuspendGuard {
    /// Explicitly resolves this suspension early (idempotent).
    #[inline]
    pub fn resolve(mut self) {
        self.release();
    }

    fn release(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;
        let (notify_state, count_trigger) = {
            let mut g = self.inner.borrow_mut();
            g.pending_count = g.pending_count.saturating_sub(1);
            (
                (g.pending_count == 0).then_some(g.state_trigger),
                g.count_trigger,
            )
        };
        notify_suspense_triggers(notify_state, count_trigger);
    }
}

impl Drop for SuspendGuard {
    fn drop(&mut self) {
        self.release();
    }
}

/// Optional reactive context tracking mounted [`SuspenseContext`] boundaries (e.g., installed by
/// SSR orchestrators to detect unresolved plain `SuspenseBoundary` scopes).
#[derive(Clone, Default)]
pub struct SuspenseRegistry {
    entries: Rc<RefCell<Vec<(ScopeId, SuspenseContext)>>>,
}

impl SuspenseRegistry {
    /// Creates an empty [`SuspenseRegistry`].
    #[inline]
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a `SuspenseContext` owned by `scope`.
    #[inline]
    pub fn register(&self, scope: ScopeId, ctx: SuspenseContext) {
        self.entries.borrow_mut().push((scope, ctx));
    }

    /// Returns `true` iff any live registered `SuspenseContext` is currently suspended.
    pub fn has_pending(&self) -> bool {
        self.entries.borrow().iter().any(|(scope, ctx)| {
            crate::scope::is_scope_alive(*scope) && ctx.is_suspended_untracked()
        })
    }
}
