//! Reactive `NVE_IFACE_DIRECT_HOST = 6` handle ([`DirectHostHandle`]), retained-only
//! re-entrancy-safe push-event bus ([`DirectEventBus`]), and ergonomic Dioxus hooks
//! (`use_direct_host`, `use_direct_event`) owned by [`crate::DioxusSurface`].
//!
//! # Invariants
//! - **Live handle, never frozen**: [`DirectHostHandle`] stores `Rc<Cell<Option<NveDirectHostEnv>>>`
//!   plus a shared `Arc<LocalAsyncTable>` and reactive binding revision in `ScopeId::ROOT`.
//!   Components read live binding state (`handle.env()`) across bind/unbind/rebind cycles without
//!   ever freezing a stale `NveDirectHostEnv`.
//! - **Retained-only tick-0 cache**: [`DirectEventBus`] caches latest payloads *strictly* when
//!   `(flags & NVE_DIRECT_EVENT_FLAG_RETAINED) != 0` (e.g. `system-env` theme/locale snapshots
//!   delivered before tick-0 mount). Non-retained events carry zero pre-subscription ring.
//! - **Zero `BorrowMutError` & zero steady-state allocs**: [`DirectEventBus::dispatch`] snapshots
//!   matching subscriber `Rc` handles into a reusable scratch `Vec`, drops its `RefCell` borrow
//!   before invoking callbacks, and updates existing retained buffers in place (`clear` +
//!   `extend_from_slice`), guaranteeing zero heap allocations in steady state and full safety
//!   under re-entrant subscribe, unsubscribe, or nested dispatch.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;
use std::sync::Arc;

use dioxus_core::{
    provide_context, try_consume_context, use_drop, use_hook, ReactiveContext, ScopeId,
};
use dioxus_signals::{ReadableExt, Signal, WritableExt};
use nve_abi::{
    HostServiceId, LocalAsyncTable, NveDirectHostEnv, NVE_DIRECT_EVENT_FLAG_RETAINED,
};

#[inline]
fn same_direct_env(a: Option<NveDirectHostEnv>, b: Option<NveDirectHostEnv>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => {
            x.abi_version == y.abi_version
                && x.struct_size == y.struct_size
                && x.surface == y.surface
                && core::ptr::eq(x.env_ctx, y.env_ctx)
                && x.get_host_ops.map(|f| f as usize) == y.get_host_ops.map(|f| f as usize)
                && x.alloc_async_slot.map(|f| f as usize) == y.alloc_async_slot.map(|f| f as usize)
                && x.cancel_async_slot.map(|f| f as usize)
                    == y.cancel_async_slot.map(|f| f as usize)
                && x.async_done.map(|f| f as usize) == y.async_done.map(|f| f as usize)
                && x.wake.map(|f| f as usize) == y.wake.map(|f| f as usize)
        }
        _ => false,
    }
}

/// Root-scoped reactive handle to the surface's active `NVE_IFACE_DIRECT_HOST = 6` binding
/// (`Option<NveDirectHostEnv>`) and app-local async continuation table ([`LocalAsyncTable`]).
///
/// Provided once in `ScopeId::ROOT` by [`crate::DioxusSurface`] and read by components via
/// [`use_direct_host`]. Reading [`Self::env`] or [`Self::is_bound`] during component render
/// subscribes only to bind/unbind/rebind transitions without re-rendering on unrelated updates.
#[derive(Clone)]
pub struct DirectHostHandle {
    env: Rc<Cell<Option<NveDirectHostEnv>>>,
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
            let _ = *sig.read();
        }
    }

    /// Returns the currently bound [`NveDirectHostEnv`], subscribing the active Dioxus component
    /// (when called during render) to bind/unbind/rebind transitions.
    #[inline]
    pub fn env(&self) -> Option<NveDirectHostEnv> {
        self.track_reactive();
        self.env.get()
    }

    /// Returns the currently bound [`NveDirectHostEnv`] without subscribing the active component.
    #[inline]
    pub fn peek_env(&self) -> Option<NveDirectHostEnv> {
        self.env.get()
    }

    /// Returns `true` when `NVE_IFACE_DIRECT_HOST = 6` is currently bound (reactively tracked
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

    /// Updates the live binding inside `ScopeId::ROOT`, clearing pending `LocalAsyncTable`
    /// continuations strictly *after* setting `env` to `None` whenever unbinding or switching to a
    /// different host generation. Returns `true` when the binding changed.
    pub(crate) fn bind_in_root_scope(&self, next: Option<NveDirectHostEnv>) -> bool {
        let prev = self.env.get();
        if same_direct_env(prev, next) {
            if next.is_none() && !self.local_async.is_empty() {
                self.local_async.clear();
            }
            return false;
        }
        // Clear `env` BEFORE dropping pending continuations so any continuation `Drop` impl
        // observes `env() == None` and cannot issue a new Direct-FFI call against a dying host.
        if prev.is_some() {
            self.env.set(None);
            self.local_async.clear();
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

    /// Clears `env` and drops all pending continuations inside `ScopeId::ROOT` prior to
    /// `VirtualDom` teardown (never touches `binding_rev` on a dying surface).
    pub(crate) fn unbind_for_drop(&self) {
        self.env.set(None);
        self.local_async.clear();
    }

    /// Copies the live [`NveDirectHostEnv`] from `prev` onto a freshly constructed replacement
    /// surface before mount (each surface retains its own isolated [`LocalAsyncTable`]).
    pub(crate) fn inherit_env_from(&self, prev: &Self) {
        self.env.set(prev.env.get());
    }
}

type DirectEventCallback = Box<dyn FnMut(&[u8])>;

struct SubscriberSlot {
    id: u64,
    service_id: HostServiceId,
    event_id: u32,
    active: Cell<bool>,
    callback: RefCell<DirectEventCallback>,
}

struct RetainedDirectEvent {
    service_id: HostServiceId,
    event_id: u32,
    payload: Vec<u8>,
}

struct DirectEventBusInner {
    next_id: u64,
    subscribers: Vec<Rc<SubscriberSlot>>,
    retained: Vec<RetainedDirectEvent>,
    dispatch_scratch: Vec<Rc<SubscriberSlot>>,
}

/// Root-scoped, re-entrancy-safe `NVE_IFACE_DIRECT_HOST = 6` push-event bus with retained-only
/// snapshot caching.
///
/// - Retained events (`flags & NVE_DIRECT_EVENT_FLAG_RETAINED != 0`) update an in-place snapshot
///   so late-mounting components immediately receive the latest value on subscribe (solving tick-0
///   ordering where `RuntimeInner::tick` drains seeded `DirectEventHub` snapshots before mount).
/// - Non-retained events carry zero pre-subscription ring (host-owned queues such as
///   `take_pending_url()` remain the single source of truth).
/// - Steady-state dispatch snapshots matching subscriber `Rc`s into a reusable scratch buffer and
///   releases its `RefCell` borrow before invoking callbacks (0 heap allocations in steady state,
///   zero `BorrowMutError` on re-entrant subscribe/unsubscribe/dispatch).
#[derive(Clone)]
pub struct DirectEventBus {
    inner: Rc<RefCell<DirectEventBusInner>>,
}

impl Default for DirectEventBus {
    fn default() -> Self {
        Self::new()
    }
}

impl PartialEq for DirectEventBus {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.inner, &other.inner)
    }
}

impl fmt::Debug for DirectEventBus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.inner.try_borrow() {
            Ok(guard) => f
                .debug_struct("DirectEventBus")
                .field("subscribers", &guard.subscribers.len())
                .field("retained", &guard.retained.len())
                .finish(),
            Err(_) => f
                .debug_struct("DirectEventBus")
                .field("state", &"<borrowed>")
                .finish(),
        }
    }
}

/// RAII subscription handle returned by [`DirectEventBus::subscribe`]; unsubscribes on [`Drop`].
pub struct DirectEventSubscription {
    bus: DirectEventBus,
    slot: Rc<SubscriberSlot>,
}

impl DirectEventSubscription {
    /// Replaces the stored callback closure without re-firing retained snapshot delivery.
    pub fn replace_callback<F>(&self, callback: F)
    where
        F: FnMut(&[u8]) + 'static,
    {
        if let Ok(mut cb) = self.slot.callback.try_borrow_mut() {
            *cb = Box::new(callback);
        }
    }

    #[inline]
    pub fn id(&self) -> u64 {
        self.slot.id
    }
}

impl Drop for DirectEventSubscription {
    fn drop(&mut self) {
        self.bus.unsubscribe(self.slot.id);
    }
}

impl DirectEventBus {
    #[must_use]
    pub fn new() -> Self {
        Self {
            inner: Rc::new(RefCell::new(DirectEventBusInner {
                next_id: 1,
                subscribers: Vec::new(),
                retained: Vec::new(),
                dispatch_scratch: Vec::with_capacity(8),
            })),
        }
    }

    /// Subscribes `callback` to `(service_id, event_id)`.
    ///
    /// If a retained snapshot (`NVE_DIRECT_EVENT_FLAG_RETAINED`) already exists for
    /// `(service_id, event_id)`, `callback` is invoked immediately strictly *outside* the bus's
    /// internal `RefCell` borrow so the callback may safely subscribe/unsubscribe or dispatch
    /// re-entrantly.
    pub fn subscribe<F>(
        &self,
        service_id: HostServiceId,
        event_id: u32,
        callback: F,
    ) -> DirectEventSubscription
    where
        F: FnMut(&[u8]) + 'static,
    {
        let (slot, retained_payload) = {
            let mut guard = self.inner.borrow_mut();
            let id = guard.next_id;
            guard.next_id = guard.next_id.wrapping_add(1).max(1);
            let slot = Rc::new(SubscriberSlot {
                id,
                service_id,
                event_id,
                active: Cell::new(true),
                callback: RefCell::new(Box::new(callback)),
            });
            guard.subscribers.push(Rc::clone(&slot));
            let retained = guard
                .retained
                .iter()
                .find(|r| r.service_id == service_id && r.event_id == event_id)
                .map(|r| r.payload.clone());
            (slot, retained)
        };
        if let Some(bytes) = retained_payload
            && slot.active.get()
            && let Ok(mut cb) = slot.callback.try_borrow_mut()
        {
            cb(&bytes);
        }
        DirectEventSubscription {
            bus: self.clone(),
            slot,
        }
    }

    /// Unsubscribes the handler with `subscription_id`. Returns `true` if it was active.
    pub fn unsubscribe(&self, subscription_id: u64) -> bool {
        let removed = {
            let mut guard = self.inner.borrow_mut();
            let Some(pos) = guard
                .subscribers
                .iter()
                .position(|s| s.id == subscription_id)
            else {
                return false;
            };
            let slot = guard.subscribers.remove(pos);
            slot.active.set(false);
            slot
        };
        // Drop `removed` outside the `RefCell` borrow in case its closure's `Drop` touches the bus.
        drop(removed);
        true
    }

    /// Dispatches one direct-FFI push event to all active subscribers of `(service_id, event_id)`.
    ///
    /// When `(flags & NVE_DIRECT_EVENT_FLAG_RETAINED) != 0`, updates the retained snapshot in
    /// place (0 heap allocations once the existing entry's capacity fits `payload`). Returns `true`
    /// when at least one active subscriber was invoked.
    pub fn dispatch(
        &self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        let mut scratch = {
            let mut guard = self.inner.borrow_mut();
            if (flags & NVE_DIRECT_EVENT_FLAG_RETAINED) != 0 {
                if let Some(entry) = guard
                    .retained
                    .iter_mut()
                    .find(|r| r.service_id == service_id && r.event_id == event_id)
                {
                    entry.payload.clear();
                    entry.payload.extend_from_slice(payload);
                } else {
                    guard.retained.push(RetainedDirectEvent {
                        service_id,
                        event_id,
                        payload: payload.to_vec(),
                    });
                }
            }
            let mut scratch = std::mem::take(&mut guard.dispatch_scratch);
            scratch.clear();
            for sub in &guard.subscribers {
                if sub.service_id == service_id && sub.event_id == event_id && sub.active.get() {
                    scratch.push(Rc::clone(sub));
                }
            }
            if scratch.is_empty() {
                // Fast return with zero borrow re-acquisition when no subscriber matches.
                if scratch.capacity() >= guard.dispatch_scratch.capacity() {
                    guard.dispatch_scratch = scratch;
                }
                return false;
            }
            scratch
        };

        let mut delivered = false;
        for sub in &scratch {
            if !sub.active.get() {
                continue;
            }
            if let Ok(mut cb) = sub.callback.try_borrow_mut() {
                cb(payload);
                delivered = true;
            }
        }
        // Clear cloned `Rc`s strictly BEFORE re-borrowing `self.inner` so any unsubscribed
        // callback dropped as the last `Rc` runs its `Drop` outside the bus's `RefCell` borrow.
        scratch.clear();
        let mut guard = self.inner.borrow_mut();
        if scratch.capacity() >= guard.dispatch_scratch.capacity() {
            guard.dispatch_scratch = scratch;
        }
        delivered
    }

    /// Reads the retained payload for `(service_id, event_id)` without allocating.
    pub fn with_retained<R>(
        &self,
        service_id: HostServiceId,
        event_id: u32,
        f: impl FnOnce(&[u8]) -> R,
    ) -> Option<R> {
        let guard = self.inner.borrow();
        guard
            .retained
            .iter()
            .find(|r| r.service_id == service_id && r.event_id == event_id)
            .map(|r| f(&r.payload))
    }

    /// Number of currently active subscriptions.
    #[inline]
    pub fn subscriber_count(&self) -> usize {
        self.inner.borrow().subscribers.len()
    }

    /// Number of currently cached retained snapshots.
    #[inline]
    pub fn retained_count(&self) -> usize {
        self.inner.borrow().retained.len()
    }

    /// Clears cached retained snapshots (called when `bind_direct_host(None)` unbinds a host).
    pub fn clear_retained(&self) {
        self.inner.borrow_mut().retained.clear();
    }

    /// Copies cached retained snapshots from `prev` onto a rebuilt replacement surface.
    pub(crate) fn copy_retained_from(&self, prev: &Self) {
        if Rc::ptr_eq(&self.inner, &prev.inner) {
            return;
        }
        let prev_guard = prev.inner.borrow();
        let mut dst_guard = self.inner.borrow_mut();
        dst_guard.retained.clear();
        dst_guard.retained.reserve(prev_guard.retained.len());
        for entry in &prev_guard.retained {
            dst_guard.retained.push(RetainedDirectEvent {
                service_id: entry.service_id,
                event_id: entry.event_id,
                payload: entry.payload.clone(),
            });
        }
    }

    /// Deactivates and drops all subscribers and retained snapshots outside the `RefCell` borrow
    /// (called inside `ScopeId::ROOT` when [`crate::DioxusSurface`] drops).
    pub(crate) fn clear_all(&self) {
        let drained = {
            let mut guard = self.inner.borrow_mut();
            guard.retained.clear();
            for sub in &guard.subscribers {
                sub.active.set(false);
            }
            std::mem::take(&mut guard.subscribers)
        };
        drop(drained);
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

/// Returns the surface's root [`DirectEventBus`], or `None` when called outside a
/// [`crate::DioxusSurface`].
#[inline]
pub fn try_use_direct_event_bus() -> Option<DirectEventBus> {
    try_consume_context::<DirectEventBus>()
}

/// Returns the surface's live [`DirectEventBus`] (falling back to an isolated local bus when
/// rendered in a standalone `VirtualDom` without [`crate::DioxusSurface`]).
pub fn use_direct_event_bus() -> DirectEventBus {
    use_hook(|| try_consume_context::<DirectEventBus>().unwrap_or_default())
}

struct DirectEventHookState {
    bus: Option<DirectEventBus>,
    sub: Option<DirectEventSubscription>,
    key: (HostServiceId, u32),
}

/// Subscribes the current component to Direct-FFI push events (`NVE_IFACE_DIRECT_HOST = 6`) for
/// `(service_id, event_id)`, automatically delivering any retained snapshot on mount, refreshing
/// callback captures across re-renders without re-firing retained snapshots, and unsubscribing on
/// unmount.
pub fn use_direct_event<F>(service_id: HostServiceId, event_id: u32, handler: F)
where
    F: FnMut(&[u8]) + 'static,
{
    let mut handler = Some(handler);
    let state = use_hook(|| {
        let bus = try_consume_context::<DirectEventBus>();
        let sub = bus.as_ref().and_then(|b| {
            handler
                .take()
                .map(|cb| b.subscribe(service_id, event_id, cb))
        });
        Rc::new(RefCell::new(DirectEventHookState {
            bus,
            sub,
            key: (service_id, event_id),
        }))
    });
    let drop_state = Rc::clone(&state);
    use_drop(move || {
        let old = drop_state.borrow_mut().sub.take();
        drop(old);
    });
    if let Some(cb) = handler.take() {
        let mut st = state.borrow_mut();
        if st.key == (service_id, event_id) {
            if let Some(ref sub) = st.sub {
                sub.replace_callback(cb);
            }
        } else {
            st.key = (service_id, event_id);
            let bus = st.bus.clone();
            let old = st.sub.take();
            drop(st);
            drop(old);
            let next_sub = bus.map(|b| b.subscribe(service_id, event_id, cb));
            state.borrow_mut().sub = next_sub;
        }
    }
}
