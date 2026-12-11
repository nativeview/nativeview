//! Reactive `NV_IFACE_DIRECT_HOST = 6` handle ([`DirectHostHandle`]), retained-only
//! re-entrancy-safe push-event bus ([`DirectEventBus`]), and scope-managed hooks
//! (`use_direct_host`, `use_direct_event`, `use_direct_session_event`).
//!
//! Powered by [`nativeview_reactive::Trigger`] and [`nativeview_reactive::on_cleanup`] with zero
//! leaked signals across bind/unbind/rebind cycles or component unmounts.

mod event_bus;

pub use event_bus::{
    try_use_direct_event_bus, use_direct_event, use_direct_event_bus, use_direct_session_event,
    DirectEventBus, DirectEventSubscription,
};

use std::cell::Cell;
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use nativeview_abi::{DirectClient, LocalAsyncTable, NvDirectHostEnv, SurfaceToken};
use nativeview_reactive::{provide_context_in_scope, try_use_context, ScopeId, Trigger};

#[inline]
fn opt_env_eq(a: Option<NvDirectHostEnv>, b: Option<NvDirectHostEnv>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => x.same_binding(&y),
        _ => false,
    }
}

/// Root-scoped reactive handle to the surface's active `NV_IFACE_DIRECT_HOST = 6` binding
/// (`Option<NvDirectHostEnv>`) and app-local async continuation table ([`LocalAsyncTable`]).
///
/// Provided once in [`ScopeId::ROOT`] by [`crate::ReactiveRuntimeApp`] and read by components via
/// [`use_direct_host`]. Reading [`Self::env`], [`Self::is_bound`], or [`Self::binding_revision`]
/// inside an effect or memo subscribes strictly to bind/unbind/rebind transitions.
#[derive(Clone)]
pub struct DirectHostHandle {
    env: Rc<Cell<Option<NvDirectHostEnv>>>,
    local_async: Arc<LocalAsyncTable>,
    binding_rev: Rc<Cell<u64>>,
    rev_trigger: Option<Trigger>,
}

impl PartialEq for DirectHostHandle {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.env, &other.env)
    }
}

impl fmt::Debug for DirectHostHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let env = self.env.get();
        f.debug_struct("DirectHostHandle")
            .field("bound", &env.is_some())
            .field("surface", &env.map(|e| e.surface))
            .field("pending_async", &self.local_async.len())
            .field("binding_rev", &self.binding_rev.get())
            .finish()
    }
}

impl DirectHostHandle {
    /// Creates a new root-scoped handle anchored to `owner_scope` (typically [`ScopeId::ROOT`]).
    #[must_use]
    pub(crate) fn new_in_scope(owner_scope: ScopeId) -> Self {
        Self {
            env: Rc::new(Cell::new(None)),
            local_async: Arc::new(LocalAsyncTable::new()),
            binding_rev: Rc::new(Cell::new(0)),
            rev_trigger: Some(Trigger::new_in_scope(owner_scope)),
        }
    }

    /// Creates a detached, permanently unbound handle (safe fallback outside a surface).
    #[must_use]
    pub fn unbound() -> Self {
        Self {
            env: Rc::new(Cell::new(None)),
            local_async: Arc::new(LocalAsyncTable::new()),
            binding_rev: Rc::new(Cell::new(0)),
            rev_trigger: None,
        }
    }

    #[track_caller]
    #[inline]
    fn track(&self) {
        if let Some(trig) = self.rev_trigger {
            trig.track();
        }
    }

    /// Returns the currently bound [`NvDirectHostEnv`], subscribing the active observer to
    /// bind/unbind/rebind transitions.
    #[track_caller]
    #[inline]
    pub fn env(&self) -> Option<NvDirectHostEnv> {
        self.track();
        self.env.get()
    }

    /// Returns the currently bound [`NvDirectHostEnv`] without subscribing.
    #[inline]
    pub fn peek_env(&self) -> Option<NvDirectHostEnv> {
        self.env.get()
    }

    /// Returns `true` when `candidate` is identical to the currently bound [`NvDirectHostEnv`].
    #[inline]
    pub fn matches_env(&self, candidate: Option<NvDirectHostEnv>) -> bool {
        opt_env_eq(self.env.get(), candidate)
    }

    /// Returns `true` when `NV_IFACE_DIRECT_HOST = 6` is currently bound (reactively tracked).
    #[track_caller]
    #[inline]
    pub fn is_bound(&self) -> bool {
        self.env().is_some()
    }

    /// Monotonic revision incremented on every bind, unbind, or rebind transition.
    #[track_caller]
    #[inline]
    pub fn binding_revision(&self) -> u64 {
        self.track();
        self.binding_rev.get()
    }

    /// Connects a module client, for example `DirectCameraClient`, for this window:
    ///
    /// ```ignore
    /// let host = use_direct_host();
    /// let on_tap = move || {
    ///     if let Some(camera) = host.client::<DirectCameraClient>() {
    ///         let _ = camera.check_permission(false);
    ///     }
    /// };
    /// ```
    ///
    /// Work the client starts (camera sessions, pending requests) belongs to this window and ends
    /// when it closes. Without a window binding (headless shells, tests) the client connects
    /// app-wide like `DirectCameraClient::new()`. Returns `None` when no host provides the
    /// module. Connect again for each action instead of keeping the client: the call does not
    /// subscribe, so read [`Self::binding_revision`] in an effect to react to host rebinds.
    pub fn client<C: DirectClient>(&self) -> Option<C> {
        self.peek_env()
            // SAFETY: Hosts keep a bound env live until `bind_direct_host(None)` or surface
            // teardown, and both cancel this handle's pending async slots first.
            .and_then(|env| unsafe { C::from_env(env, Arc::clone(&self.local_async)) })
            .or_else(|| C::for_surface(SurfaceToken::NULL))
    }

    /// Shared app-local [`LocalAsyncTable`] for generated Direct-FFI async calls.
    #[inline]
    pub fn local_async(&self) -> &Arc<LocalAsyncTable> {
        &self.local_async
    }

    /// Triggers the host runtime's coalesced wake callback if a direct host is currently bound.
    #[inline]
    pub fn wake(&self) {
        if let Some(env) = self.env.get() {
            // SAFETY: `env` stays live until the host unbinds via `bind_direct_host(None)`.
            unsafe { env.wake_host() };
        }
    }

    /// Cancels every host slab slot allocated against `prev` and drops all pending continuations.
    /// Callers clear `self.env` first so continuation `Drop` impls see `env() == None`.
    fn cancel_and_clear(&self, prev: Option<NvDirectHostEnv>) {
        match prev {
            // SAFETY: Hosts keep `env_ctx` live until `bind_direct_host(None)` returns (and
            // across direct A->B rebinds while A is still live).
            Some(env) => unsafe { env.cancel_async_slots(&self.local_async) },
            None => self.local_async.clear(),
        }
    }

    /// Updates the live binding inside [`ScopeId::ROOT`]. Returns `true` when the binding changed.
    pub(crate) fn bind_in_root_scope(&self, next: Option<NvDirectHostEnv>) -> bool {
        let prev = self.env.get();
        if opt_env_eq(prev, next) {
            if next.is_none() && !self.local_async.is_empty() {
                self.local_async.clear();
            }
            return false;
        }
        if prev.is_some() {
            self.env.set(None);
            self.cancel_and_clear(prev);
        }
        self.env.set(next);
        self.binding_rev.set(self.binding_rev.get().wrapping_add(1));
        if let Some(trig) = self.rev_trigger {
            trig.notify();
        }
        true
    }

    /// Completes one pending async continuation inside [`ScopeId::ROOT`].
    #[inline]
    pub(crate) fn complete_in_root_scope(
        &self,
        local_req_id: u64,
        status: i32,
        payload: &[u8],
    ) -> bool {
        self.local_async.complete(local_req_id, status, payload)
    }

    /// Copies the currently bound [`NvDirectHostEnv`] from `prev` into this fresh handle before
    /// mount (used when rebuilding a surface across state restore while keeping the live host).
    pub(crate) fn inherit_env_from(&self, prev: &Self) {
        self.env.set(prev.env.get());
        self.binding_rev.set(prev.binding_rev.get());
    }

    /// Clears `env`, cancels any bound host slab slots, and drops pending continuations prior to
    /// surface teardown (never notifies `rev_trigger` on a dying surface).
    pub(crate) fn unbind_for_drop(&self) {
        let prev = self.env.replace(None);
        self.cancel_and_clear(prev);
    }
}

/// Provides [`DirectHostHandle`] and [`DirectEventBus`] into `scope` (typically [`ScopeId::ROOT`]).
pub(crate) fn provide_root_direct_host(
    scope: ScopeId,
    handle: DirectHostHandle,
    bus: DirectEventBus,
) {
    provide_context_in_scope(scope, handle);
    provide_context_in_scope(scope, bus);
}

/// Returns the surface's root [`DirectHostHandle`], or `None` outside a
/// [`crate::ReactiveRuntimeApp`].
#[inline]
pub fn try_use_direct_host() -> Option<DirectHostHandle> {
    try_use_context::<DirectHostHandle>()
}

/// Returns the surface's live [`DirectHostHandle`] (falling back to an unbound handle outside a
/// [`crate::ReactiveRuntimeApp`]).
#[inline]
pub fn use_direct_host() -> DirectHostHandle {
    try_use_context::<DirectHostHandle>().unwrap_or_else(DirectHostHandle::unbound)
}
