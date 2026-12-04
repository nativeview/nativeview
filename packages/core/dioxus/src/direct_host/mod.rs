//! Reactive `NV_IFACE_DIRECT_HOST = 6` handle ([`DirectHostHandle`]), retained-only
//! re-entrancy-safe push-event bus ([`DirectEventBus`]), and ergonomic Dioxus hooks
//! (`use_direct_host`, `use_direct_event`) owned by [`crate::DioxusSurface`].
//!
//! # Invariants
//! - **Live handle, never frozen**: [`DirectHostHandle`] stores `Rc<Cell<Option<NvDirectHostEnv>>>`
//!   plus a shared `Arc<LocalAsyncTable>` and reactive binding revision in `ScopeId::ROOT`.
//!   Components read live binding state (`handle.env()`) across bind/unbind/rebind cycles without
//!   ever freezing a stale `NvDirectHostEnv`.
//! - **Retained-only tick-0 cache**: [`DirectEventBus`] caches latest payloads *strictly* when
//!   `(flags & NV_DIRECT_EVENT_FLAG_RETAINED) != 0` (e.g. `system-env` theme/locale snapshots
//!   delivered before tick-0 mount). Non-retained events carry zero pre-subscription ring.
//! - **Zero `BorrowMutError` & zero steady-state allocs**: [`DirectEventBus::dispatch`] snapshots
//!   matching subscriber `Rc` handles into a reusable scratch `Vec`, drops its `RefCell` borrow
//!   before invoking callbacks, and updates existing retained buffers in place (`clear` +
//!   `extend_from_slice`), guaranteeing zero heap allocations in steady state and full safety
//!   under re-entrant subscribe, unsubscribe, or nested dispatch.

mod event_bus;

pub use event_bus::{
    try_use_direct_event_bus, use_direct_event, use_direct_event_bus, use_direct_session_event,
    DirectEventBus, DirectEventSubscription,
};

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use dioxus_core::{provide_context, try_consume_context, use_hook, ReactiveContext, ScopeId};
use dioxus_signals::{ReadableExt, Signal, WritableExt};
use nativeview_abi::{LocalAsyncTable, NvDirectHostEnv};

#[inline]
fn same_direct_env(a: Option<NvDirectHostEnv>, b: Option<NvDirectHostEnv>) -> bool {
    match (a, b) {
        (None, None) => true,
        (
            Some(NvDirectHostEnv {
                abi_version: a_ver,
                struct_size: a_size,
                surface: a_surface,
                env_ctx: a_ctx,
                get_host_ops: a_get_ops,
                alloc_async_slot: a_alloc,
                cancel_async_slot: a_cancel,
                async_done: a_done,
                wake: a_wake,
            }),
            Some(NvDirectHostEnv {
                abi_version: b_ver,
                struct_size: b_size,
                surface: b_surface,
                env_ctx: b_ctx,
                get_host_ops: b_get_ops,
                alloc_async_slot: b_alloc,
                cancel_async_slot: b_cancel,
                async_done: b_done,
                wake: b_wake,
            }),
        ) => {
            a_ver == b_ver
                && a_size == b_size
                && a_surface == b_surface
                && core::ptr::eq(a_ctx, b_ctx)
                && a_get_ops.map(|f| f as usize) == b_get_ops.map(|f| f as usize)
                && a_alloc.map(|f| f as usize) == b_alloc.map(|f| f as usize)
                && a_cancel.map(|f| f as usize) == b_cancel.map(|f| f as usize)
                && a_done.map(|f| f as usize) == b_done.map(|f| f as usize)
                && a_wake.map(|f| f as usize) == b_wake.map(|f| f as usize)
        }
        _ => false,
    }
}

/// Root-scoped reactive handle to the surface's active `NV_IFACE_DIRECT_HOST = 6` binding
/// (`Option<NvDirectHostEnv>`) and app-local async continuation table ([`LocalAsyncTable`]).
///
/// Provided once in `ScopeId::ROOT` by [`crate::DioxusSurface`] and read by components via
/// [`use_direct_host`]. Reading [`Self::env`] or [`Self::is_bound`] during component render
/// subscribes only to bind/unbind/rebind transitions without re-rendering on unrelated updates.
#[derive(Clone)]
pub struct DirectHostHandle {
    env: Rc<Cell<Option<NvDirectHostEnv>>>,
    local_async: Arc<LocalAsyncTable>,
    binding_rev: Rc<Cell<u64>>,
    rev_signal: Option<Signal<u64>>,
}

impl PartialEq for DirectHostHandle {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.env, &other.env) && Arc::ptr_eq(&self.local_async, &other.local_async)
    }
}

impl fmt::Debug for DirectHostHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let env = self.env.get();
        f.debug_struct("DirectHostHandle")
            .field("bound", &env.is_some())
            .field("surface", &env.map(|e| e.surface))
            .field("pending_async", &self.local_async.len())
            .finish()
    }
}

impl DirectHostHandle {
    /// Creates a new root-scoped handle anchored to `owner_scope` (called inside `ScopeId::ROOT`).
    pub(crate) fn new_in_scope(owner_scope: ScopeId) -> Self {
        Self {
            env: Rc::new(Cell::new(None)),
            local_async: Arc::new(LocalAsyncTable::new()),
            binding_rev: Rc::new(Cell::new(0)),
            rev_signal: Some(Signal::new_in_scope(0, owner_scope)),
        }
    }

    /// Creates a detached, permanently unbound handle (used as a safe fallback when
    /// [`use_direct_host`] runs outside a [`crate::DioxusSurface`]).
    #[must_use]
    pub fn unbound() -> Self {
        Self {
            env: Rc::new(Cell::new(None)),
            local_async: Arc::new(LocalAsyncTable::new()),
            binding_rev: Rc::new(Cell::new(0)),
            rev_signal: None,
        }
    }

    #[inline]
    fn track_reactive(&self) {
        if let Some(sig) = self.rev_signal
            && ReactiveContext::current().is_some()
        {
            // Fallible read avoids panicking if a cloned handle outlives its originating
            // `VirtualDom` and is later inspected inside another Dioxus render scope.
            let _ = sig.try_read();
        }
    }

    /// Returns the currently bound [`NvDirectHostEnv`], subscribing the active Dioxus component
    /// (when called during render) to bind/unbind/rebind transitions.
    #[inline]
    pub fn env(&self) -> Option<NvDirectHostEnv> {
        self.track_reactive();
        self.env.get()
    }

    /// Returns the currently bound [`NvDirectHostEnv`] without subscribing the active component.
    #[inline]
    pub fn peek_env(&self) -> Option<NvDirectHostEnv> {
        self.env.get()
    }

    /// Invokes `f` with a typed Direct-FFI client constructed from the currently bound
    /// [`NvDirectHostEnv`] (without reactive subscription), returning `None` when unbound or
    /// unsupported by the host.
    #[inline]
    pub fn with_client<C, R>(
        &self,
        build: unsafe fn(NvDirectHostEnv, Arc<LocalAsyncTable>) -> Option<C>,
        f: impl FnOnce(&C) -> R,
    ) -> Option<R> {
        let env = self.peek_env()?;
        // SAFETY: `env` stays alive while bound by the active host runtime.
        let client = unsafe { build(env, Arc::clone(&self.local_async)) }?;
        Some(f(&client))
    }

    /// Returns `true` when `candidate` is identical to the currently bound [`NvDirectHostEnv`]
    /// (same ABI header, `SurfaceToken`, `env_ctx` pointer, and callback pointers), without
    /// subscribing the active component.
    #[inline]
    pub fn matches_env(&self, candidate: Option<NvDirectHostEnv>) -> bool {
        same_direct_env(self.env.get(), candidate)
    }

    /// Returns `true` when `NV_IFACE_DIRECT_HOST = 6` is currently bound (reactively tracked
    /// during component render).
    #[inline]
    pub fn is_bound(&self) -> bool {
        self.env().is_some()
    }

    /// Monotonic revision incremented on every bind, unbind, or rebind transition.
    #[inline]
    pub fn binding_revision(&self) -> u64 {
        self.track_reactive();
        self.binding_rev.get()
    }

    /// Shared app-local [`LocalAsyncTable`] for generated `Direct<Name>Client::from_env` calls.
    #[inline]
    pub fn local_async(&self) -> &Arc<LocalAsyncTable> {
        &self.local_async
    }

    /// Triggers the host runtime's coalesced wake callback if a direct host is currently bound.
    #[inline]
    pub fn wake(&self) {
        if let Some(env) = self.env.get()
            && let Some(wake_fn) = env.wake
        {
            // SAFETY: `env` stays live until the host unbinds via `bind_direct_host(None)`.
            unsafe { wake_fn(env.env_ctx) };
        }
    }

    /// Releases every in-flight async call issued against `prev`: cancels each bound runtime slab
    /// slot on `prev` (never on the next env, whose slab never saw these ids) and then drops all
    /// pending continuations. Callers clear `env` first so continuation `Drop` impls observe
    /// `env() == None` and cannot issue a new Direct-FFI call against the departing host.
    fn release_pending(&self, prev: Option<NvDirectHostEnv>) {
        if let Some(env) = prev
            && let Some(cancel_fn) = env.cancel_async_slot
        {
            for slab_id in self.local_async.drain_slab_ids() {
                // SAFETY: Hosts keep `env_ctx` live until `bind_direct_host(None)` returns (the
                // runtime deactivates first, so late cancels report `NotFound`), and a direct
                // A→B rebind happens while A is still live.
                unsafe { cancel_fn(env.env_ctx, slab_id) };
            }
        }
        self.local_async.clear();
    }

    /// Updates the live binding inside `ScopeId::ROOT`. On unbind or switch to a different host
    /// generation, cancels the previous env's slab slots and drops pending continuations strictly
    /// *after* setting `env` to `None`. Returns `true` when the binding changed.
    pub(crate) fn bind_in_root_scope(&self, next: Option<NvDirectHostEnv>) -> bool {
        let prev = self.env.get();
        if same_direct_env(prev, next) {
            if next.is_none() && !self.local_async.is_empty() {
                self.local_async.clear();
            }
            return false;
        }
        if prev.is_some() {
            self.env.set(None);
            self.release_pending(prev);
        }
        self.env.set(next);
        let next_rev = self.binding_rev.get().wrapping_add(1);
        self.binding_rev.set(next_rev);
        if let Some(mut sig) = self.rev_signal {
            sig.set(next_rev);
        }
        true
    }

    /// Completes one pending async continuation inside `ScopeId::ROOT`.
    #[inline]
    pub(crate) fn complete_in_root_scope(
        &self,
        local_req_id: u64,
        status: i32,
        payload: &[u8],
    ) -> bool {
        self.local_async.complete(local_req_id, status, payload)
    }

    /// Clears `env`, cancels any host runtime slab slots bound to this surface's in-flight async
    /// calls, and drops all pending continuations inside `ScopeId::ROOT` prior to `VirtualDom`
    /// teardown (never touches `binding_rev` on a dying surface).
    pub(crate) fn unbind_for_drop(&self) {
        let prev = self.env.replace(None);
        self.release_pending(prev);
    }

    /// Copies the live [`NvDirectHostEnv`] from `prev` onto a freshly constructed replacement
    /// surface before mount (each surface retains its own isolated [`LocalAsyncTable`]).
    pub(crate) fn inherit_env_from(&self, prev: &Self) {
        self.env.set(prev.env.get());
    }
}

/// Provides [`DirectHostHandle`] and [`DirectEventBus`] into the current scope (`ScopeId::ROOT`).
pub(crate) fn provide_root_direct_host(handle: DirectHostHandle, bus: DirectEventBus) {
    provide_context(handle);
    provide_context(bus);
}

/// Returns the surface's root [`DirectHostHandle`], or `None` when called outside a
/// [`crate::DioxusSurface`].
#[inline]
pub fn try_use_direct_host() -> Option<DirectHostHandle> {
    try_consume_context::<DirectHostHandle>()
}

/// Returns the surface's live [`DirectHostHandle`] (falling back to a detached unbound handle when
/// rendered in a standalone `VirtualDom` without [`crate::DioxusSurface`]).
pub fn use_direct_host() -> DirectHostHandle {
    use_hook(|| try_consume_context::<DirectHostHandle>().unwrap_or_else(DirectHostHandle::unbound))
}
