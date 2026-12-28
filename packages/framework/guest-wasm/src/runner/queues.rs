//! Thread-safe inbound completion & event queues ([`GuestAsyncQueues`]) and
//! `(origin_id, reload_gen)`-fenced [`GuestWireSink`] for `DirectWireDispatcher`.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nativeview_abi::HostServiceId;
use nativeview_engine::WakeBridge;
use nv_runtime::direct::wire_dispatch::{DirectCallTag, DirectWireSink};

use crate::policy::{OriginPolicyProxy, PostReplyAction};

/// Hard cap on queued inbound async completions (defends against host OOM).
pub(crate) const MAX_PENDING_COMPLETIONS: usize = 512;

/// Hard cap on queued inbound `DirectEventHub` events (defends against host OOM).
pub(crate) const MAX_PENDING_EVENTS: usize = 512;

/// Hard cap on tracked in-flight async Direct-FFI calls per guest instance.
pub(crate) const MAX_PENDING_ASYNC_CALLS: usize = 512;

/// Pending async completion delivered back to the guest on the owner thread.
pub(crate) struct PendingCompletion {
    pub(crate) req_id: u64,
    pub(crate) status: i32,
    pub(crate) payload: Vec<u8>,
}

/// Pending filtered `DirectEventHub` event delivered back to the guest on the owner thread.
pub(crate) struct PendingEvent {
    pub(crate) service_id: HostServiceId,
    pub(crate) event_id: u32,
    pub(crate) flags: u32,
    pub(crate) payload: Vec<u8>,
}

/// Host-allocated tracking record mapping monotonic internal `call_id` -> `(guest_req_id, PostReplyAction)`.
pub(crate) struct PendingAsyncCall {
    pub(crate) guest_req_id: u64,
    pub(crate) post_reply: PostReplyAction,
}

/// Thread-safe inbound completion & event queue bridging [`DirectWireSink`] onto the owner thread
/// (or directly onto the dedicated guest worker thread when `worker_waker` is installed).
pub(crate) struct GuestAsyncQueues {
    pub(crate) has_pending: AtomicBool,
    pub(crate) wake_pending: AtomicBool,
    pub(crate) wake_bridge: Mutex<Option<Arc<WakeBridge>>>,
    pub(crate) worker_waker: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    pub(crate) completions: Mutex<VecDeque<PendingCompletion>>,
    pub(crate) events: Mutex<VecDeque<PendingEvent>>,
    pub(crate) next_internal_call_id: AtomicU64,
    pub(crate) pending_calls: Mutex<HashMap<u64, PendingAsyncCall>>,
}

impl GuestAsyncQueues {
    pub(crate) fn new() -> Self {
        Self {
            has_pending: AtomicBool::new(false),
            wake_pending: AtomicBool::new(false),
            wake_bridge: Mutex::new(None),
            worker_waker: Mutex::new(None),
            completions: Mutex::new(VecDeque::new()),
            events: Mutex::new(VecDeque::new()),
            next_internal_call_id: AtomicU64::new(1),
            pending_calls: Mutex::new(HashMap::new()),
        }
    }

    pub(crate) fn set_worker_waker(&self, waker: Option<Arc<dyn Fn() + Send + Sync>>) {
        *self.worker_waker.lock().unwrap_or_else(|e| e.into_inner()) = waker;
    }

    #[inline]
    pub(crate) fn next_call_id(&self) -> u64 {
        loop {
            let id = self.next_internal_call_id.fetch_add(1, Ordering::Relaxed);
            if id != 0 {
                return id;
            }
        }
    }

    pub(crate) fn trigger_wake(&self) {
        self.wake_pending.store(true, Ordering::Release);
        let worker_cb = self
            .worker_waker
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(cb) = worker_cb {
            cb();
            return;
        }
        let bridge = self
            .wake_bridge
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        if let Some(b) = bridge {
            b.trigger();
        }
    }

    pub(crate) fn push_completion(&self, req_id: u64, status: i32, payload: Vec<u8>) {
        let mut q = self.completions.lock().unwrap_or_else(|e| e.into_inner());
        if q.len() >= MAX_PENDING_COMPLETIONS {
            let _ = q.pop_front();
        }
        q.push_back(PendingCompletion {
            req_id,
            status,
            payload,
        });
        drop(q);
        self.has_pending.store(true, Ordering::Release);
        self.trigger_wake();
    }

    pub(crate) fn push_event(
        &self,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: Vec<u8>,
    ) {
        let mut q = self.events.lock().unwrap_or_else(|e| e.into_inner());
        if q.len() >= MAX_PENDING_EVENTS {
            let _ = q.pop_front();
        }
        q.push_back(PendingEvent {
            service_id,
            event_id,
            flags,
            payload,
        });
        drop(q);
        self.has_pending.store(true, Ordering::Release);
        self.trigger_wake();
    }

    pub(crate) fn clear_all(&self) {
        self.completions
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.events.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.pending_calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.has_pending.store(false, Ordering::Release);
        self.wake_pending.store(false, Ordering::Release);
    }
}

/// [`DirectWireSink`] enforcing `(origin_id, reload_gen)` fencing and `OriginPolicyProxy::filter_event`.
pub(crate) struct GuestWireSink {
    proxy: Arc<OriginPolicyProxy>,
    queues: Arc<GuestAsyncQueues>,
}

impl GuestWireSink {
    pub(crate) fn new(proxy: Arc<OriginPolicyProxy>, queues: Arc<GuestAsyncQueues>) -> Self {
        Self { proxy, queues }
    }
}

impl DirectWireSink for GuestWireSink {
    fn on_reply(&self, tag: DirectCallTag, status: i32, payload: &[u8]) {
        // Drop late async completions whenever the `(origin_id, reload_gen)` fence has moved.
        if tag.group != self.proxy.reload_gen() {
            return;
        }
        let Some(entry) = self
            .queues
            .pending_calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&tag.call_id.raw())
        else {
            return;
        };
        let filtered = self.proxy.apply_post_reply(&entry.post_reply, status, payload);
        self.queues
            .push_completion(entry.guest_req_id, status, filtered.into_owned());
        self.proxy
            .release_early_events(&entry.post_reply, status, payload, |svc, id, flags, bytes| {
                self.queues.push_event(svc, id, flags, bytes);
            });
    }

    fn on_event(
        &self,
        group: u64,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) {
        if group != self.proxy.reload_gen() {
            return;
        }
        let Some(filtered) = self
            .proxy
            .filter_event(service_id, event_id, flags, payload)
        else {
            return;
        };
        self.queues
            .push_event(service_id, event_id, flags, filtered.into_owned());
    }
}
