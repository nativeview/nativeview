//! Root-scoped, re-entrancy-safe, retained-only push-event bus ([`DirectEventBus`]) and
//! Dioxus hooks (`use_direct_event`, `use_direct_event_bus`) for `NVE_IFACE_DIRECT_HOST = 6`.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use dioxus_core::{try_consume_context, use_drop, use_hook};
use nve_abi::{HostServiceId, NVE_DIRECT_EVENT_FLAG_RETAINED};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionFilter {
    Unfiltered,
    Unbound,
    Session(u32),
}

impl SessionFilter {
    #[inline]
    const fn from_option(session_id: Option<u32>) -> Self {
        match session_id {
            Some(sid) => Self::Session(sid),
            None => Self::Unbound,
        }
    }

    #[inline]
    fn matches(self, payload: &[u8]) -> bool {
        match self {
            Self::Unfiltered => true,
            Self::Unbound => false,
            Self::Session(sid) => payload.len() >= 4 && payload[..4] == sid.to_le_bytes(),
        }
    }
}

type DirectEventCallback = Box<dyn FnMut(&[u8])>;

struct SubscriberSlot {
    id: u64,
    service_id: HostServiceId,
    event_id: u32,
    session_filter: Cell<SessionFilter>,
    active: Cell<bool>,
    callback: RefCell<Option<DirectEventCallback>>,
}

impl SubscriberSlot {
    #[inline]
    fn take_callback(&self) -> Option<DirectEventCallback> {
        self.callback
            .try_borrow_mut()
            .ok()
            .and_then(|mut cb| cb.take())
    }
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
    ///
    /// No-op if the subscription has already been deactivated (for example, by
    /// [`crate::DioxusSurface`] teardown).
    pub fn replace_callback<F>(&self, callback: F)
    where
        F: FnMut(&[u8]) + 'static,
    {
        if !self.slot.active.get() {
            return;
        }
        let prev = {
            let Ok(mut cb) = self.slot.callback.try_borrow_mut() else {
                return;
            };
            cb.replace(Box::new(callback))
        };
        drop(prev);
    }

    /// Dynamically updates the session filter without re-subscribing or allocating.
    ///
    /// - `None`: suppress all delivery until bound to a session.
    /// - `Some(sid)`: deliver only when `payload.len() >= 4 && payload[..4] == sid.to_le_bytes()`.
    ///
    /// Session-filtered subscriptions are intended for non-retained per-session events (changing
    /// the filter does not replay cached retained snapshots). For unfiltered delivery, use
    /// [`DirectEventBus::subscribe`].
    #[inline]
    pub fn set_session_id(&self, session_id: Option<u32>) {
        self.slot
            .session_filter
            .set(SessionFilter::from_option(session_id));
    }

    #[inline]
    pub fn id(&self) -> u64 {
        self.slot.id
    }
}

impl Drop for DirectEventSubscription {
    fn drop(&mut self) {
        self.slot.active.set(false);
        let _ = self.bus.unsubscribe(self.slot.id);
        drop(self.slot.take_callback());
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
    /// re-entrantly. If `callback` unwinds during retained delivery, the subscription is
    /// automatically unsubscribed instead of leaking into the bus.
    pub fn subscribe<F>(
        &self,
        service_id: HostServiceId,
        event_id: u32,
        callback: F,
    ) -> DirectEventSubscription
    where
        F: FnMut(&[u8]) + 'static,
    {
        self.subscribe_with_filter(service_id, event_id, SessionFilter::Unfiltered, callback)
    }

    /// Subscribes `callback` to non-retained per-session events for `(service_id, event_id)`
    /// filtered by `session_id`:
    /// - `None`: suppressed until updated via [`DirectEventSubscription::set_session_id`].
    /// - `Some(sid)`: delivered only when `payload.len() >= 4 && payload[..4] == sid.to_le_bytes()`.
    ///
    /// Session-filtered subscriptions are intended for non-retained per-session push events
    /// (retained snapshots are keyed only by `(service_id, event_id)` and are not re-replayed on
    /// [`DirectEventSubscription::set_session_id`]). Unfiltered callers should use
    /// [`Self::subscribe`].
    pub fn subscribe_for_session<F>(
        &self,
        service_id: HostServiceId,
        event_id: u32,
        session_id: Option<u32>,
        callback: F,
    ) -> DirectEventSubscription
    where
        F: FnMut(&[u8]) + 'static,
    {
        self.subscribe_with_filter(
            service_id,
            event_id,
            SessionFilter::from_option(session_id),
            callback,
        )
    }

    fn subscribe_with_filter<F>(
        &self,
        service_id: HostServiceId,
        event_id: u32,
        filter: SessionFilter,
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
                session_filter: Cell::new(filter),
                active: Cell::new(true),
                callback: RefCell::new(Some(Box::new(callback))),
            });
            guard.subscribers.push(Rc::clone(&slot));
            let retained = guard
                .retained
                .iter()
                .find(|r| {
                    r.service_id == service_id
                        && r.event_id == event_id
                        && filter.matches(&r.payload)
                })
                .map(|r| r.payload.clone());
            (slot, retained)
        };
        // Construct RAII guard BEFORE invoking retained callback so unwind cleans up `slot`.
        let sub = DirectEventSubscription {
            bus: self.clone(),
            slot,
        };
        if let Some(bytes) = retained_payload
            && sub.slot.active.get()
        {
            {
                if let Ok(mut cb_slot) = sub.slot.callback.try_borrow_mut()
                    && let Some(cb) = cb_slot.as_mut()
                {
                    cb(&bytes);
                }
            }
            if !sub.slot.active.get() {
                drop(sub.slot.take_callback());
            }
        }
        sub
    }

    /// Unsubscribes the handler with `subscription_id`. Returns `true` if it was active.
    pub fn unsubscribe(&self, subscription_id: u64) -> bool {
        let removed = {
            let Ok(mut guard) = self.inner.try_borrow_mut() else {
                return false;
            };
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
        // Drop the stored closure eagerly outside the bus borrow so external handles cannot retain
        // Signal-capturing closures after unsubscribing. If self-unsubscribing mid-callback, the
        // callback borrow is active and the dispatch/subscribe frame clears it on return.
        drop(removed.take_callback());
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
                if sub.service_id == service_id
                    && sub.event_id == event_id
                    && sub.active.get()
                    && sub.session_filter.get().matches(payload)
                {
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
            let invoked = {
                if let Ok(mut cb_slot) = sub.callback.try_borrow_mut()
                    && let Some(cb) = cb_slot.as_mut()
                {
                    cb(payload);
                    true
                } else {
                    false
                }
            };
            if invoked {
                delivered = true;
                if !sub.active.get() {
                    drop(sub.take_callback());
                }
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

    /// Deactivates and drops all subscribers, their callback closures, and retained snapshots
    /// outside the `RefCell` borrow (called inside `ScopeId::ROOT` when [`crate::DioxusSurface`]
    /// drops).
    pub(crate) fn clear_all(&self) {
        let drained = {
            let Ok(mut guard) = self.inner.try_borrow_mut() else {
                return;
            };
            guard.retained.clear();
            for sub in &guard.subscribers {
                sub.active.set(false);
            }
            std::mem::take(&mut guard.subscribers)
        };
        // Eagerly clear each slot's callback even if external `DirectEventSubscription` handles
        // outlive `DioxusSurface`, ensuring Signal-capturing / `.dylib` closures drop inside
        // `ScopeId::ROOT` before `VirtualDom` teardown and before `dlclose`.
        for sub in &drained {
            drop(sub.take_callback());
        }
        drop(drained);
    }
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
    use_direct_event_with_filter(service_id, event_id, SessionFilter::Unfiltered, handler);
}

/// Subscribes the current component to non-retained, session-filtered Direct-FFI push events for
/// `(service_id, event_id)`:
/// - `None`: suppresses delivery until a session is bound.
/// - `Some(sid)`: delivers only payloads whose first 4 bytes equal `sid.to_le_bytes()`.
///
/// Updating `session_id` across re-renders mutates the filter in place with zero re-subscription.
/// Session-filtered hooks are for non-retained per-session events; unfiltered callers should use
/// [`use_direct_event`].
pub fn use_direct_session_event<F>(
    service_id: HostServiceId,
    event_id: u32,
    session_id: Option<u32>,
    handler: F,
) where
    F: FnMut(&[u8]) + 'static,
{
    use_direct_event_with_filter(
        service_id,
        event_id,
        SessionFilter::from_option(session_id),
        handler,
    );
}

fn use_direct_event_with_filter<F>(
    service_id: HostServiceId,
    event_id: u32,
    filter: SessionFilter,
    handler: F,
) where
    F: FnMut(&[u8]) + 'static,
{
    let mut handler = Some(handler);
    let state = use_hook(|| {
        let bus = try_consume_context::<DirectEventBus>();
        let sub = bus.as_ref().and_then(|b| {
            handler
                .take()
                .map(|cb| b.subscribe_with_filter(service_id, event_id, filter, cb))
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
                sub.slot.session_filter.set(filter);
                sub.replace_callback(cb);
            }
        } else {
            st.key = (service_id, event_id);
            let bus = st.bus.clone();
            let old = st.sub.take();
            drop(st);
            drop(old);
            let next_sub = bus.map(|b| b.subscribe_with_filter(service_id, event_id, filter, cb));
            state.borrow_mut().sub = next_sub;
        }
    }
}
