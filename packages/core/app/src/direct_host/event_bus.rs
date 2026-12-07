//! Root-scoped, re-entrancy-safe, retained-only push-event bus ([`DirectEventBus`]) and
//! scope-disposed hooks ([`use_direct_event`], [`use_direct_session_event`]) for
//! `NV_IFACE_DIRECT_HOST = 6`.

use std::cell::{Cell, RefCell};
use std::fmt;
use std::rc::Rc;

use nativeview_abi::{HostServiceId, NV_DIRECT_EVENT_FLAG_RETAINED};
use nativeview_reactive::{has_current_runtime, on_cleanup, try_use_context, untrack};
use nativeview_view::{IntoOptProp, OptProp};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionFilter {
    Any,
    Suppressed,
    Session(u32),
}

impl SessionFilter {
    #[inline]
    const fn from_session(session_id: Option<u32>) -> Self {
        match session_id {
            Some(sid) => Self::Session(sid),
            None => Self::Suppressed,
        }
    }

    #[inline]
    fn matches_payload(self, payload: &[u8]) -> bool {
        match self {
            Self::Any => true,
            Self::Suppressed => false,
            Self::Session(sid) => payload.len() >= 4 && payload[..4] == sid.to_le_bytes(),
        }
    }
}

type EventHandler = Box<dyn FnMut(&[u8])>;
type SessionGetter = Box<dyn Fn() -> Option<u32>>;

struct SubscriberRecord {
    id: u64,
    service_id: HostServiceId,
    event_id: u32,
    filter: Cell<SessionFilter>,
    has_dynamic_filter: Cell<bool>,
    active: Cell<bool>,
    handler: RefCell<Option<EventHandler>>,
    session_getter: RefCell<Option<SessionGetter>>,
}

impl SubscriberRecord {
    #[inline]
    fn clear_closures(&self) -> (Option<EventHandler>, Option<SessionGetter>) {
        let handler = self
            .handler
            .try_borrow_mut()
            .ok()
            .and_then(|mut slot| slot.take());
        let getter = self
            .session_getter
            .try_borrow_mut()
            .ok()
            .and_then(|mut slot| slot.take());
        self.has_dynamic_filter.set(false);
        (handler, getter)
    }

    #[inline]
    fn current_filter(&self) -> SessionFilter {
        if self.has_dynamic_filter.get()
            && let Ok(slot) = self.session_getter.try_borrow()
            && let Some(getter) = slot.as_ref()
        {
            let sid = if has_current_runtime() {
                untrack(getter)
            } else {
                getter()
            };
            return SessionFilter::from_session(sid);
        }
        self.filter.get()
    }

    #[inline]
    fn invoke(&self, payload: &[u8]) -> bool {
        if !self.active.get() || !self.current_filter().matches_payload(payload) {
            return false;
        }
        let ran = {
            if let Ok(mut slot) = self.handler.try_borrow_mut()
                && let Some(cb) = slot.as_mut()
            {
                cb(payload);
                true
            } else {
                false
            }
        };
        if ran && !self.active.get() {
            drop(self.clear_closures());
        }
        ran
    }
}

struct RetainedSnapshot {
    service_id: HostServiceId,
    event_id: u32,
    payload: Vec<u8>,
}

struct BusState {
    next_id: u64,
    subscribers: Vec<Rc<SubscriberRecord>>,
    retained: Vec<RetainedSnapshot>,
    scratch: Vec<Rc<SubscriberRecord>>,
}

/// Root-scoped, re-entrancy-safe `NV_IFACE_DIRECT_HOST = 6` push-event bus with retained-only
/// snapshot caching.
///
/// - Retained events (`flags & NV_DIRECT_EVENT_FLAG_RETAINED != 0`) update an in-place snapshot
///   so late-mounting components immediately receive the latest value on subscribe.
/// - Non-retained events carry zero pre-subscription ring.
/// - Steady-state dispatch snapshots matching subscriber `Rc`s into a reusable scratch `Vec` and
///   drops its `RefCell` borrow strictly before invoking callbacks (0 heap allocations in steady
///   state, zero `BorrowMutError` under re-entrant subscribe/unsubscribe/dispatch).
#[derive(Clone)]
pub struct DirectEventBus {
    state: Rc<RefCell<BusState>>,
    needs_prune: Rc<Cell<bool>>,
}

impl Default for DirectEventBus {
    fn default() -> Self {
        Self::new()
    }
}

impl PartialEq for DirectEventBus {
    #[inline]
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.state, &other.state)
    }
}

impl fmt::Debug for DirectEventBus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.state.try_borrow() {
            Ok(st) => f
                .debug_struct("DirectEventBus")
                .field("subscribers", &st.subscribers.len())
                .field("retained", &st.retained.len())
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
    record: Rc<SubscriberRecord>,
}

impl DirectEventSubscription {
    /// Replaces the stored callback closure without re-firing retained snapshot delivery.
    pub fn replace_callback<F>(&self, callback: F)
    where
        F: FnMut(&[u8]) + 'static,
    {
        if !self.record.active.get() {
            return;
        }
        let prev = self
            .record
            .handler
            .try_borrow_mut()
            .ok()
            .and_then(|mut slot| slot.replace(Box::new(callback)));
        drop(prev);
    }

    /// Dynamically updates the session filter in place without re-subscribing or allocating.
    ///
    /// - `None`: suppress delivery until bound to a session.
    /// - `Some(sid)`: deliver only when `payload.len() >= 4 && payload[..4] == sid.to_le_bytes()`.
    #[inline]
    pub fn set_session_id(&self, session_id: Option<u32>) {
        self.record.has_dynamic_filter.set(false);
        let old_getter = self
            .record
            .session_getter
            .try_borrow_mut()
            .ok()
            .and_then(|mut slot| slot.take());
        drop(old_getter);
        self.record
            .filter
            .set(SessionFilter::from_session(session_id));
    }

    /// Returns the unique subscription ID assigned by the owning [`DirectEventBus`].
    #[inline]
    pub fn id(&self) -> u64 {
        self.record.id
    }
}

impl Drop for DirectEventSubscription {
    fn drop(&mut self) {
        self.record.active.set(false);
        let _ = self.bus.unsubscribe(self.record.id);
        drop(self.record.clear_closures());
    }
}

impl DirectEventBus {
    /// Creates an empty [`DirectEventBus`] with no active subscribers or retained events.
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: Rc::new(RefCell::new(BusState {
                next_id: 1,
                subscribers: Vec::new(),
                retained: Vec::new(),
                scratch: Vec::with_capacity(8),
            })),
            needs_prune: Rc::new(Cell::new(false)),
        }
    }

    /// Subscribes `callback` to `(service_id, event_id)`, immediately delivering any retained
    /// snapshot strictly outside internal borrows.
    pub fn subscribe<F>(
        &self,
        service_id: HostServiceId,
        event_id: u32,
        callback: F,
    ) -> DirectEventSubscription
    where
        F: FnMut(&[u8]) + 'static,
    {
        self.insert_subscriber(service_id, event_id, SessionFilter::Any, None, callback)
    }

    /// Subscribes `callback` to non-retained per-session events for `(service_id, event_id)`.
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
        self.insert_subscriber(
            service_id,
            event_id,
            SessionFilter::from_session(session_id),
            None,
            callback,
        )
    }

    fn subscribe_for_reactive_session<G, F>(
        &self,
        service_id: HostServiceId,
        event_id: u32,
        getter: G,
        callback: F,
    ) -> DirectEventSubscription
    where
        G: Fn() -> Option<u32> + 'static,
        F: FnMut(&[u8]) + 'static,
    {
        self.insert_subscriber(
            service_id,
            event_id,
            SessionFilter::Suppressed,
            Some(Box::new(getter)),
            callback,
        )
    }

    fn insert_subscriber<F>(
        &self,
        service_id: HostServiceId,
        event_id: u32,
        filter: SessionFilter,
        session_getter: Option<SessionGetter>,
        callback: F,
    ) -> DirectEventSubscription
    where
        F: FnMut(&[u8]) + 'static,
    {
        let has_dynamic = session_getter.is_some();
        let (record, initial_retained) = {
            let mut st = self.state.borrow_mut();
            if self.needs_prune.replace(false) {
                st.subscribers.retain(|r| r.active.get());
            }
            let id = st.next_id;
            st.next_id = st.next_id.wrapping_add(1).max(1);
            let record = Rc::new(SubscriberRecord {
                id,
                service_id,
                event_id,
                filter: Cell::new(filter),
                has_dynamic_filter: Cell::new(has_dynamic),
                active: Cell::new(true),
                handler: RefCell::new(Some(Box::new(callback))),
                session_getter: RefCell::new(session_getter),
            });
            st.subscribers.push(Rc::clone(&record));
            let retained = st
                .retained
                .iter()
                .find(|entry| {
                    entry.service_id == service_id
                        && entry.event_id == event_id
                        && (has_dynamic || filter.matches_payload(&entry.payload))
                })
                .map(|entry| entry.payload.clone());
            (record, retained)
        };
        // Construct RAII guard before invoking retained callback so unwind cleans up `record`.
        let sub = DirectEventSubscription {
            bus: self.clone(),
            record,
        };
        if let Some(bytes) = initial_retained {
            let _ = sub.record.invoke(&bytes);
        }
        sub
    }

    /// Unsubscribes the handler with `subscription_id`. Returns `true` if it was active.
    pub fn unsubscribe(&self, subscription_id: u64) -> bool {
        let removed = {
            let Ok(mut st) = self.state.try_borrow_mut() else {
                self.needs_prune.set(true);
                return false;
            };
            let Some(pos) = st.subscribers.iter().position(|r| r.id == subscription_id) else {
                return false;
            };
            // Preserve FIFO subscriber invocation order.
            let rec = st.subscribers.remove(pos);
            rec.active.set(false);
            rec
        };
        drop(removed.clear_closures());
        drop(removed);
        true
    }

    /// Seeds or updates a retained snapshot without dispatching to subscribers (used when mounting
    /// a new surface inside [`crate::MultiSurface`]).
    pub(crate) fn seed_retained(
        &self,
        service_id: HostServiceId,
        event_id: u32,
        payload: &[u8],
    ) {
        let mut st = self.state.borrow_mut();
        Self::upsert_retained_locked(&mut st, service_id, event_id, payload);
    }

    #[inline]
    fn upsert_retained_locked(
        st: &mut BusState,
        service_id: HostServiceId,
        event_id: u32,
        payload: &[u8],
    ) {
        if let Some(entry) = st
            .retained
            .iter_mut()
            .find(|e| e.service_id == service_id && e.event_id == event_id)
        {
            entry.payload.clear();
            entry.payload.extend_from_slice(payload);
        } else {
            st.retained.push(RetainedSnapshot {
                service_id,
                event_id,
                payload: payload.to_vec(),
            });
        }
    }

    /// Dispatches one direct-FFI push event to all matching active subscribers.
    ///
    /// Updates retained snapshots in place (`flags & NV_DIRECT_EVENT_FLAG_RETAINED != 0`) with 0
    /// heap allocations once existing capacity fits `payload`. Returns `true` when at least one
    /// subscriber ran.
    pub fn dispatch(
        &self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> bool {
        let mut targets = {
            let mut st = self.state.borrow_mut();
            if self.needs_prune.replace(false) {
                st.subscribers.retain(|r| r.active.get());
            }
            if (flags & NV_DIRECT_EVENT_FLAG_RETAINED) != 0 {
                Self::upsert_retained_locked(&mut st, service_id, event_id, payload);
            }
            let mut buf = core::mem::take(&mut st.scratch);
            buf.clear();
            for rec in &st.subscribers {
                if rec.service_id == service_id
                    && rec.event_id == event_id
                    && rec.active.get()
                    && (rec.has_dynamic_filter.get() || rec.filter.get().matches_payload(payload))
                {
                    buf.push(Rc::clone(rec));
                }
            }
            if buf.is_empty() {
                if buf.capacity() >= st.scratch.capacity() {
                    st.scratch = buf;
                }
                return false;
            }
            buf
        };

        let mut any_delivered = false;
        for rec in &targets {
            any_delivered |= rec.invoke(payload);
        }
        // Drop cloned `Rc`s strictly before re-borrowing `self.state`.
        targets.clear();
        let mut st = self.state.borrow_mut();
        if targets.capacity() >= st.scratch.capacity() {
            st.scratch = targets;
        }
        any_delivered
    }

    /// Reads the retained payload for `(service_id, event_id)` without allocating.
    pub fn with_retained<R>(
        &self,
        service_id: HostServiceId,
        event_id: u32,
        f: impl FnOnce(&[u8]) -> R,
    ) -> Option<R> {
        let st = self.state.borrow();
        st.retained
            .iter()
            .find(|e| e.service_id == service_id && e.event_id == event_id)
            .map(|e| f(&e.payload))
    }

    /// Returns the number of currently active event subscriptions.
    #[inline]
    pub fn subscriber_count(&self) -> usize {
        let st = self.state.borrow();
        if self.needs_prune.get() {
            st.subscribers.iter().filter(|r| r.active.get()).count()
        } else {
            st.subscribers.len()
        }
    }

    /// Returns the number of cached retained event snapshots.
    #[inline]
    pub fn retained_count(&self) -> usize {
        self.state.borrow().retained.len()
    }

    /// Copies all cached retained event snapshots from `prev` without firing subscribers (used
    /// when rebuilding a surface across state restore while preserving live host state).
    pub(crate) fn copy_retained_from(&self, prev: &Self) {
        if self == prev {
            return;
        }
        let snapshots: Vec<(HostServiceId, u32, Vec<u8>)> = {
            let st = prev.state.borrow();
            st.retained
                .iter()
                .map(|e| (e.service_id, e.event_id, e.payload.clone()))
                .collect()
        };
        let mut dst = self.state.borrow_mut();
        for (svc, ev, payload) in snapshots {
            Self::upsert_retained_locked(&mut dst, svc, ev, &payload);
        }
    }

    /// Clears cached retained snapshots (called on host unbind/rebind).
    pub fn clear_retained(&self) {
        self.state.borrow_mut().retained.clear();
    }

    /// Deactivates and drops all subscribers, callbacks, and retained snapshots outside borrows.
    pub(crate) fn clear_all(&self) {
        let drained = {
            let Ok(mut st) = self.state.try_borrow_mut() else {
                self.needs_prune.set(true);
                return;
            };
            self.needs_prune.set(false);
            st.retained.clear();
            for rec in &st.subscribers {
                rec.active.set(false);
            }
            core::mem::take(&mut st.subscribers)
        };
        for rec in &drained {
            drop(rec.clear_closures());
        }
        drop(drained);
    }
}

/// Returns the surface's root [`DirectEventBus`], or `None` outside a
/// [`crate::ReactiveRuntimeApp`].
#[inline]
pub fn try_use_direct_event_bus() -> Option<DirectEventBus> {
    try_use_context::<DirectEventBus>()
}

/// Returns the surface's live [`DirectEventBus`], falling back to an isolated local bus outside a
/// [`crate::ReactiveRuntimeApp`].
#[inline]
pub fn use_direct_event_bus() -> DirectEventBus {
    try_use_context::<DirectEventBus>().unwrap_or_default()
}

/// Subscribes the current reactive scope to Direct-FFI push events (`NV_IFACE_DIRECT_HOST = 6`)
/// for `(service_id, event_id)`, delivering any retained snapshot immediately and automatically
/// unsubscribing via [`on_cleanup`] when the owning scope disposes.
pub fn use_direct_event<F>(service_id: HostServiceId, event_id: u32, handler: F)
where
    F: FnMut(&[u8]) + 'static,
{
    let Some(bus) = try_use_context::<DirectEventBus>() else {
        return;
    };
    let sub = bus.subscribe(service_id, event_id, handler);
    on_cleanup(move || drop(sub));
}

/// Subscribes the current reactive scope to non-retained, session-filtered Direct-FFI push events
/// for `(service_id, event_id)`, automatically updating the session filter in place when
/// `session_id` is reactive (`Signal<Option<u32>>`, `LocalSignal<Option<u32>>`, `Memo`, or closure)
/// and cleanly unsubscribing via [`on_cleanup`] when the owning scope disposes.
pub fn use_direct_session_event<M, F>(
    service_id: HostServiceId,
    event_id: u32,
    session_id: impl IntoOptProp<u32, M>,
    handler: F,
) where
    F: FnMut(&[u8]) + 'static,
{
    let Some(bus) = try_use_context::<DirectEventBus>() else {
        return;
    };
    let prop = session_id.into_opt_prop();
    match prop {
        OptProp::Static(initial) => {
            let sub = bus.subscribe_for_session(service_id, event_id, initial, handler);
            on_cleanup(move || drop(sub));
        }
        reactive_prop => {
            // Evaluates `reactive_prop.get()` under `untrack` on every dispatch so signal updates
            // filter events instantaneously even before a `FlushMode::Manual` frame flush.
            let sub = bus.subscribe_for_reactive_session(
                service_id,
                event_id,
                move || reactive_prop.get(),
                handler,
            );
            on_cleanup(move || drop(sub));
        }
    }
}
