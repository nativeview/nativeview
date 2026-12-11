//! Reactive `NV_IFACE_DIRECT_HOST = 6` handle ([`DirectHostHandle`]), borrowed module clients
//! ([`DirectClientRef`]), retained-only re-entrancy-safe push-event bus ([`DirectEventBus`]), and
//! scope-managed hooks (`use_direct_host`, `use_direct_event`, `use_direct_session_event`).
//!
//! Powered by [`nativeview_reactive::Trigger`] and [`nativeview_reactive::on_cleanup`] with zero
//! leaked signals across bind/unbind/rebind cycles or component unmounts.

mod client_ref;
mod event_bus;
#[cfg(test)]
mod tests;

pub use client_ref::DirectClientRef;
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

/// Binding state shared by every clone of one surface's [`DirectHostHandle`].
#[derive(Default)]
struct HostState {
    env: Cell<Option<NvDirectHostEnv>>,
    binding_rev: Cell<u64>,
    /// Live [`DirectClientRef`]s connected through `env`; must be `0` whenever `env` changes.
    env_clients: Cell<u32>,
}

/// Root-scoped reactive handle to the surface's active `NV_IFACE_DIRECT_HOST = 6` binding
/// (`Option<NvDirectHostEnv>`) and app-local async continuation table ([`LocalAsyncTable`]).
///
/// Provided once in [`ScopeId::ROOT`] by [`crate::ReactiveRuntimeApp`] and read by components via
/// [`use_direct_host`]. Reading [`Self::env`], [`Self::is_bound`], or [`Self::binding_revision`]
/// inside an effect or memo subscribes strictly to bind/unbind/rebind transitions.
#[derive(Clone)]
pub struct DirectHostHandle {
    state: Rc<HostState>,
    local_async: Arc<LocalAsyncTable>,
    rev_trigger: Option<Trigger>,
}

impl PartialEq for DirectHostHandle {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.state, &other.state)
    }
}

impl fmt::Debug for DirectHostHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let env = self.state.env.get();
        f.debug_struct("DirectHostHandle")
            .field("bound", &env.is_some())
            .field("surface", &env.map(|e| e.surface))
            .field("pending_async", &self.local_async.len())
            .field("binding_rev", &self.state.binding_rev.get())
            .field("live_clients", &self.state.env_clients.get())
            .finish()
    }
}

impl DirectHostHandle {
    fn with_trigger(rev_trigger: Option<Trigger>) -> Self {
        Self {
            state: Rc::new(HostState::default()),
            local_async: Arc::new(LocalAsyncTable::new()),
            rev_trigger,
        }
    }

    /// Creates a new root-scoped handle anchored to `owner_scope` (typically [`ScopeId::ROOT`]).
    #[must_use]
    pub(crate) fn new_in_scope(owner_scope: ScopeId) -> Self {
        Self::with_trigger(Some(Trigger::new_in_scope(owner_scope)))
    }

    /// Creates a detached, permanently unbound handle (safe fallback outside a surface).
    #[must_use]
    pub fn unbound() -> Self {
        Self::with_trigger(None)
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
        self.state.env.get()
    }

    /// Returns the currently bound [`NvDirectHostEnv`] without subscribing.
    #[inline]
    pub fn peek_env(&self) -> Option<NvDirectHostEnv> {
        self.state.env.get()
    }

    /// Returns `true` when `candidate` is identical to the currently bound [`NvDirectHostEnv`].
    #[inline]
    pub fn matches_env(&self, candidate: Option<NvDirectHostEnv>) -> bool {
        opt_env_eq(self.state.env.get(), candidate)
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
        self.state.binding_rev.get()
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
    /// app-wide like `DirectCameraClient::new()`. Returns `None` when the bound host does not
    /// provide the module, or when no window is bound and no app-wide host provides it.
    ///
    /// The returned [`DirectClientRef`] borrows this handle and stays on the UI thread, so a
    /// client can never outlive the window binding it talks to. Connect again for each action;
    /// the call does not subscribe, so read [`Self::binding_revision`] in an effect to react to
    /// host rebinds.
    ///
    /// # Panics
    /// The host unbinding or rebinding this window while a returned client is still alive
    /// (a leaked [`DirectClientRef`], or a host that rebinds from inside a module call) panics
    /// instead of leaving the client pointing at a released binding.
    ///
    /// ```compile_fail,E0515
    /// # use nativeview_app::{DirectClientRef, DirectHostHandle};
    /// fn keep<C: nativeview_abi::DirectClient>(host: DirectHostHandle) -> DirectClientRef<'static, C> {
    ///     host.client::<C>().unwrap() // borrows `host`, which is dropped here
    /// }
    /// ```
    ///
    /// ```compile_fail,E0277
    /// # use nativeview_app::DirectHostHandle;
    /// fn send<C: nativeview_abi::DirectClient + Send + Sync + 'static>(host: &DirectHostHandle) {
    ///     let client = host.client::<C>().unwrap();
    ///     std::thread::spawn(move || drop(client)); // `DirectClientRef` is not `Send`
    /// }
    /// ```
    pub fn client<C: DirectClient>(&self) -> Option<DirectClientRef<'_, C>> {
        match self.peek_env() {
            // SAFETY: Hosts keep a bound env live until `bind_direct_host(None)` or surface
            // teardown. The returned `DirectClientRef` borrows `self`, is `!Send`, and is counted
            // in `env_clients`, which `assert_no_env_clients` checks before the binding changes,
            // so the client never runs against a released env. `DirectClient`'s contract keeps
            // every env-derived value behind the `&C` borrow.
            Some(env) => unsafe { C::from_env(env, Arc::clone(&self.local_async)) }
                .map(|client| DirectClientRef::env_bound(client, &self.state.env_clients)),
            None => C::for_surface(SurfaceToken::NULL).map(DirectClientRef::app_wide),
        }
    }

    /// Shared app-local [`LocalAsyncTable`] for generated Direct-FFI async calls.
    #[inline]
    pub fn local_async(&self) -> &Arc<LocalAsyncTable> {
        &self.local_async
    }

    /// Triggers the host runtime's coalesced wake callback if a direct host is currently bound.
    #[inline]
    pub fn wake(&self) {
        if let Some(env) = self.state.env.get() {
            // SAFETY: `env` stays live until the host unbinds via `bind_direct_host(None)`.
            unsafe { env.wake_host() };
        }
    }

    fn assert_no_env_clients(&self) {
        let live = self.state.env_clients.get();
        if live != 0 {
            // Abort rather than panic so `ffi_catch_unwind` / `std::panic::catch_unwind` cannot
            // swallow the failure and let the host free `env_ctx` beneath a live `DirectClientRef`.
            eprintln!(
                "nativeview-app: aborting — the direct host changed this window's binding while \
                 {live} module client(s) from `DirectHostHandle::client` were still alive; drop \
                 clients before returning to the host"
            );
            std::process::abort();
        }
    }

    /// Cancels every host slab slot allocated against `prev` and drops all pending continuations.
    /// Callers clear the env first so continuation `Drop` impls see `env() == None`.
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
        let prev = self.state.env.get();
        if opt_env_eq(prev, next) {
            if next.is_none() && !self.local_async.is_empty() {
                self.local_async.clear();
            }
            return false;
        }
        if prev.is_some() {
            self.assert_no_env_clients();
            self.state.env.set(None);
            self.cancel_and_clear(prev);
        }
        self.state.env.set(next);
        self.state
            .binding_rev
            .set(self.state.binding_rev.get().wrapping_add(1));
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

    /// Moves the currently bound [`NvDirectHostEnv`] out of `prev` into this fresh handle before
    /// mount (used when rebuilding a surface across state restore while keeping the live host).
    ///
    /// Clearing `prev` ensures two independent `HostState` instances never alias the same unowned
    /// host env across a later unbind or drop of `prev`.
    pub(crate) fn take_env_from(&self, prev: &Self) {
        let env = prev.state.env.get();
        if env.is_some() {
            prev.assert_no_env_clients();
            prev.state.env.set(None);
            prev.cancel_and_clear(env);
        }
        self.state.env.set(env);
        self.state.binding_rev.set(prev.state.binding_rev.get());
    }

    /// Clears the env, cancels any bound host slab slots, and drops pending continuations prior to
    /// surface teardown (never notifies `rev_trigger` on a dying surface).
    pub(crate) fn unbind_for_drop(&self) {
        if self.state.env.get().is_some() {
            self.assert_no_env_clients();
        }
        let prev = self.state.env.replace(None);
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
