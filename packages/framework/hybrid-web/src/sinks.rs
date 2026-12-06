//! Event fan-out of a generated web host: one JS host per module emits into one
//! [`EventSinks::sink`], which delivers every event to each live [`EventSubscription`] (one per
//! mounted surface / app host), so several hosts on a page share the browser's listeners.

use core::ffi::c_void;
use std::sync::Mutex;

use nativeview_abi::{HostServiceId, NvDirectEventSink, NvModStatus, SurfaceToken};

struct Subscribers {
    next_id: u64,
    /// Ascending by id (ids only grow), so delivery resumes after the last id it reached.
    /// `(id, surface, sink)`; `surface` `NULL` receives every event.
    sinks: Vec<(u64, SurfaceToken, NvDirectEventSink)>,
}

/// The subscribers of one module's events (a generated `static` per evented module).
pub struct EventSinks {
    inner: Mutex<Subscribers>,
}

impl Default for EventSinks {
    fn default() -> Self {
        Self::new()
    }
}

impl EventSinks {
    #[must_use]
    pub const fn new() -> Self {
        Self { inner: Mutex::new(Subscribers { next_id: 1, sinks: Vec::new() }) }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Subscribers> {
        self.inner.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Delivers every later event to `sink` until the subscription drops.
    /// Delivers events to `sink` until the subscription drops: events targeting `surface` (and
    /// untargeted ones) when `surface` is a surface, every event when it is `SurfaceToken::NULL`.
    pub fn subscribe(&'static self, sink: NvDirectEventSink, surface: SurfaceToken) -> EventSubscription {
        let mut g = self.lock();
        let id = g.next_id;
        g.next_id += 1;
        g.sinks.push((id, surface.canonicalize(), sink));
        EventSubscription { sinks: self, id }
    }

    /// Live subscriptions.
    pub fn len(&self) -> usize {
        self.lock().sinks.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// The sink the module's events object emits into.
    pub fn sink(&'static self) -> NvDirectEventSink {
        NvDirectEventSink { sink_ctx: core::ptr::from_ref(self).cast_mut().cast(), emit_fn: Some(fan_out) }
    }

    /// The first subscriber with an id above `after`. No lock is held while a subscriber runs, so
    /// it may subscribe or unsubscribe (itself or others) without skipping or repeating anyone.
    /// The first subscriber after id `after` that receives an event targeting `target`.
    fn next_after(&self, after: u64, target: SurfaceToken) -> Option<(u64, NvDirectEventSink)> {
        let g = self.lock();
        let i = g.sinks.partition_point(|(id, _, _)| *id <= after);
        g.sinks[i..]
            .iter()
            .find(|(_, surface, _)| {
                surface.is_null() || target.is_null() || surface.surface_id == target.surface_id
            })
            .map(|(id, _, sink)| (*id, *sink))
    }
}

/// Removes its sink from the module's [`EventSinks`] on drop.
#[must_use = "dropping the subscription stops the events"]
pub struct EventSubscription {
    sinks: &'static EventSinks,
    id: u64,
}

impl core::fmt::Debug for EventSubscription {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("EventSubscription").field("id", &self.id).finish()
    }
}

impl Drop for EventSubscription {
    fn drop(&mut self) {
        self.sinks.lock().sinks.retain(|(id, _, _)| *id != self.id);
    }
}

/// `Ok` when any subscriber took the event, else the first subscriber's status (`Unsupported`
/// without subscribers, like a null sink).
unsafe extern "C" fn fan_out(
    ctx: *mut c_void,
    target: SurfaceToken,
    service_id: HostServiceId,
    event_id: u32,
    flags: u32,
    ptr: *const u8,
    len: usize,
) -> i32 {
    // SAFETY: `ctx` is the `&'static EventSinks` of `EventSinks::sink`.
    let sinks = unsafe { &*ctx.cast_const().cast::<EventSinks>() };
    let mut status = NvModStatus::Unsupported;
    let mut after = 0;
    let target = target.canonicalize();
    while let Some((id, sink)) = sinks.next_after(after, target) {
        after = id;
        let Some(emit) = sink.emit_fn else { continue };
        // SAFETY: the caller's `(ptr, len)` stays readable for this call; the subscriber's sink
        // context is live while its subscription is (it is removed before its owner drops).
        let rc = NvModStatus::from_i32(unsafe { emit(sink.sink_ctx, target, service_id, event_id, flags, ptr, len) });
        if rc == NvModStatus::Ok || status == NvModStatus::Unsupported {
            status = if status == NvModStatus::Ok { status } else { rc };
        }
    }
    status.as_i32()
}

#[cfg(test)]
impl EventSinks {
    fn subscribe_all(&'static self, sink: NvDirectEventSink) -> EventSubscription {
        self.subscribe(sink, SurfaceToken::NULL)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    type HookFn = Box<dyn FnMut(usize)>;

    thread_local! {
        static LOG: RefCell<Vec<(usize, u32)>> = const { RefCell::new(Vec::new()) };
        static HOOK: RefCell<Option<HookFn>> = const { RefCell::new(None) };
    }

    unsafe extern "C" fn record(ctx: *mut c_void, _: SurfaceToken, _: HostServiceId, event_id: u32, _: u32, _: *const u8, _: usize) -> i32 {
        let who = ctx as usize;
        LOG.with(|l| l.borrow_mut().push((who, event_id)));
        HOOK.with(|h| h.borrow_mut().as_mut().map(|f| f(who)));
        if who == 99 { NvModStatus::NotFound.as_i32() } else { 0 }
    }

    fn sink(who: usize) -> NvDirectEventSink {
        NvDirectEventSink { sink_ctx: who as *mut c_void, emit_fn: Some(record) }
    }

    fn emit(sinks: &'static EventSinks, event_id: u32) -> NvModStatus {
        sinks.sink().emit_bytes(SurfaceToken::NULL, HostServiceId(1), event_id, true, &[1, 2])
    }

    fn take() -> Vec<(usize, u32)> {
        LOG.with(|l| std::mem::take(&mut *l.borrow_mut()))
    }

    #[test]
    fn fans_out_in_subscription_order_and_stops_on_drop() {
        static S: EventSinks = EventSinks::new();
        assert_eq!(emit(&S, 1), NvModStatus::Unsupported, "no subscribers behaves like a null sink");
        let a = S.subscribe_all(sink(1));
        let b = S.subscribe_all(sink(2));
        assert_eq!(emit(&S, 2), NvModStatus::Ok);
        assert_eq!(take(), [(1, 2), (2, 2)]);
        drop(a);
        assert_eq!(emit(&S, 3), NvModStatus::Ok);
        assert_eq!(take(), [(2, 3)]);
        drop(b);
        assert!(S.is_empty());
        assert_eq!(emit(&S, 4), NvModStatus::Unsupported);
        assert!(take().is_empty());
    }

    #[test]
    fn status_is_ok_if_any_subscriber_took_it_else_the_first_error() {
        static S: EventSinks = EventSinks::new();
        let failing = S.subscribe_all(sink(99));
        assert_eq!(emit(&S, 1), NvModStatus::NotFound);
        let ok = S.subscribe_all(sink(1));
        assert_eq!(emit(&S, 1), NvModStatus::Ok);
        let empty = S.subscribe_all(NvDirectEventSink::EMPTY);
        assert_eq!(emit(&S, 1), NvModStatus::Ok, "a null subscriber is skipped");
        drop((failing, ok, empty));
        take();
    }

    #[test]
    fn subscribers_may_unsubscribe_and_subscribe_while_delivering() {
        static S: EventSinks = EventSinks::new();
        let first = RefCell::new(Some(S.subscribe_all(sink(1))));
        let second = S.subscribe_all(sink(2));
        let third = S.subscribe_all(sink(3));
        let late = std::rc::Rc::new(RefCell::new(None));
        let late_slot = std::rc::Rc::clone(&late);
        let first_slot = std::rc::Rc::new(first);
        let drop_first = std::rc::Rc::clone(&first_slot);
        // Subscriber 2 drops subscriber 1 (already delivered) and adds subscriber 4 mid-delivery.
        HOOK.with(|h| {
            *h.borrow_mut() = Some(Box::new(move |who| {
                if who == 2 {
                    drop(drop_first.borrow_mut().take());
                    *late_slot.borrow_mut() = Some(S.subscribe_all(sink(4)));
                }
            }));
        });
        assert_eq!(emit(&S, 7), NvModStatus::Ok);
        HOOK.with(|h| *h.borrow_mut() = None);
        assert_eq!(take(), [(1, 7), (2, 7), (3, 7), (4, 7)], "nobody skipped or repeated");
        assert_eq!(emit(&S, 8), NvModStatus::Ok);
        assert_eq!(take(), [(2, 8), (3, 8), (4, 8)]);
        drop((second, third, late.borrow_mut().take()));
        assert!(S.is_empty());
    }
}

#[cfg(test)]
mod surface_tests {
    use core::ffi::c_void;
    use std::cell::RefCell;

    use nativeview_abi::{HostServiceId, NvDirectEventSink, NvModStatus, SurfaceId, SurfaceToken};

    use super::EventSinks;

    thread_local! {
        static GOT: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
    }

    unsafe extern "C" fn rec(ctx: *mut c_void, _: SurfaceToken, _: HostServiceId, _: u32, _: u32, _: *const u8, _: usize) -> i32 {
        GOT.with(|g| g.borrow_mut().push(ctx as usize));
        NvModStatus::Ok.as_i32()
    }

    fn sink(who: usize) -> NvDirectEventSink {
        NvDirectEventSink { sink_ctx: who as *mut c_void, emit_fn: Some(rec) }
    }

    #[test]
    fn surface_events_reach_only_that_surface_and_unscoped_subscribers() {
        static S: EventSinks = EventSinks::new();
        let s1 = SurfaceToken::new(SurfaceId::new(1, 0), 4);
        let s2 = SurfaceToken::new(SurfaceId::new(2, 0), 1);
        let _a = S.subscribe(sink(1), s1);
        let _b = S.subscribe(sink(2), s2);
        let _all = S.subscribe(sink(9), SurfaceToken::NULL);
        let emit = |t: SurfaceToken| S.sink().emit_bytes(t, HostServiceId(1), 1, false, &[0]);
        assert_eq!(emit(SurfaceToken::new(SurfaceId::new(2, 0), 7)), NvModStatus::Ok);
        assert_eq!(GOT.with(|g| std::mem::take(&mut *g.borrow_mut())), [2, 9], "only surface 2 + unscoped");
        assert_eq!(emit(SurfaceToken::NULL), NvModStatus::Ok);
        assert_eq!(GOT.with(|g| std::mem::take(&mut *g.borrow_mut())), [1, 2, 9], "untargeted events reach all");
    }
}
