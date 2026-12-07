//! Per-surface bounded Direct-FFI completion & push-event queue ([`DirectSurfaceQueue`]) with
//! lock-free [`AtomicBool`] idle fast path and monotonic retained-version deduplication.

use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use nativeview_abi::{HostServiceId, NV_DIRECT_EVENT_FLAG_RETAINED};

use crate::app::RuntimeApp;
use crate::direct::small_bytes::SmallBytes;
use crate::wake::WakeBridge;

/// Upper bound on direct completions + events drained per `SurfaceRuntime::tick` so a flood cannot
/// starve rendering.
const MAX_DIRECT_ITEMS_PER_TICK: usize = 256;
/// Per-surface ring cap for queued push events (coalesces retained events in-place, evicts oldest
/// non-retained event on overflow so event floods cannot grow memory unboundedly).
pub(crate) const MAX_QUEUED_EVENTS: usize = 1024;
/// Per-surface ring cap for queued async completions.
const MAX_QUEUED_COMPLETIONS: usize = 4096;

/// One queued direct async completion routed to an app's `LocalAsyncTable` on the owner thread.
#[derive(Debug, Clone)]
pub(crate) struct DirectCompletion {
    pub(crate) local_req_id: u64,
    pub(crate) status: i32,
    pub(crate) payload: SmallBytes<64>,
}

/// One queued direct push event routed to an app on the owner thread.
#[derive(Debug, Clone)]
pub(crate) struct DirectEvent {
    pub(crate) service_id: HostServiceId,
    pub(crate) event_id: u32,
    pub(crate) flags: u32,
    pub(crate) retained_version: u64,
    pub(crate) payload: SmallBytes<64>,
}

struct QueueInner {
    completions: VecDeque<DirectCompletion>,
    events: VecDeque<DirectEvent>,
    retained_versions: Vec<((HostServiceId, u32), u64)>,
}

/// Reusable owner-thread scratch buffers stored in `SurfaceState` (pre-sized so steady-state
/// draining allocates zero heap memory even on the first drain).
pub struct DirectDrainScratch {
    pub(crate) completions: Vec<DirectCompletion>,
    pub(crate) events: Vec<DirectEvent>,
}

impl Default for DirectDrainScratch {
    fn default() -> Self {
        Self {
            completions: Vec::with_capacity(32),
            events: Vec::with_capacity(32),
        }
    }
}

/// Per-surface bounded queue of direct async completions and push events, paired with a lock-free
/// [`AtomicBool`] fast path so idle ticks incur zero locks and zero heap allocations.
pub struct DirectSurfaceQueue {
    has_queued: AtomicBool,
    dropped_events: AtomicU64,
    inner: Mutex<QueueInner>,
    wake: Arc<WakeBridge>,
}

impl DirectSurfaceQueue {
    /// Creates a new queue with pre-reserved ring capacity and eagerly primed mutex so steady-state
    /// small (`<= 64 B`) enqueues and drains perform zero heap allocations.
    #[must_use]
    pub fn new(wake: Arc<WakeBridge>) -> Self {
        let inner = Mutex::new(QueueInner {
            completions: VecDeque::with_capacity(32),
            events: VecDeque::with_capacity(32),
            retained_versions: Vec::with_capacity(8),
        });
        drop(inner.lock());
        Self {
            has_queued: AtomicBool::new(false),
            dropped_events: AtomicU64::new(0),
            inner,
            wake,
        }
    }

    #[inline]
    pub(crate) fn trigger_wake(&self) {
        self.wake.trigger();
    }

    #[inline]
    pub(crate) fn push_completion(&self, item: DirectCompletion) {
        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if guard.completions.len() >= MAX_QUEUED_COMPLETIONS {
                let _ = guard.completions.pop_front();
            }
            guard.completions.push_back(item);
            self.has_queued.store(true, Ordering::SeqCst);
        }
        self.wake.trigger();
    }

    /// Enqueues an event without triggering wake (used while holding hub locks; caller wakes after
    /// unlocking). Returns `true` if enqueued/coalesced or `false` if dropped as a stale retained version.
    pub(crate) fn push_event_no_wake(&self, item: DirectEvent) -> bool {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        let is_retained = (item.flags & NV_DIRECT_EVENT_FLAG_RETAINED) != 0;
        if is_retained && item.retained_version != 0 {
            let key = (item.service_id, item.event_id);
            if let Some((_, ver)) = guard.retained_versions.iter_mut().find(|(k, _)| *k == key) {
                if *ver >= item.retained_version {
                    return false;
                }
                *ver = item.retained_version;
            } else {
                guard.retained_versions.push((key, item.retained_version));
            }
            // Coalesce an already-queued retained snapshot for the same `(service_id, event_id)`.
            if let Some(existing) = guard.events.iter_mut().find(|e| {
                (e.flags & NV_DIRECT_EVENT_FLAG_RETAINED) != 0
                    && e.service_id == item.service_id
                    && e.event_id == item.event_id
            }) {
                existing.retained_version = item.retained_version;
                existing.flags = item.flags;
                existing.payload = item.payload;
                self.has_queued.store(true, Ordering::SeqCst);
                return true;
            }
        }
        if guard.events.len() >= MAX_QUEUED_EVENTS {
            if let Some(pos) = guard
                .events
                .iter()
                .position(|e| (e.flags & NV_DIRECT_EVENT_FLAG_RETAINED) == 0)
            {
                let _ = guard.events.remove(pos);
            } else {
                let _ = guard.events.pop_front();
            }
            self.dropped_events.fetch_add(1, Ordering::Relaxed);
        }
        guard.events.push_back(item);
        self.has_queued.store(true, Ordering::SeqCst);
        true
    }

    #[inline]
    pub(crate) fn push_event(&self, item: DirectEvent) {
        if self.push_event_no_wake(item) {
            self.wake.trigger();
        }
    }

    /// Number of events evicted due to exceeding the per-surface queue capacity (`MAX_QUEUED_EVENTS`).
    #[must_use]
    #[inline]
    pub fn dropped_events(&self) -> u64 {
        self.dropped_events.load(Ordering::Relaxed)
    }

    /// Drops all queued completions and events (used on reload/teardown of a dead generation).
    pub(crate) fn clear(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.completions.clear();
        guard.events.clear();
        guard.retained_versions.clear();
        self.has_queued.store(false, Ordering::SeqCst);
    }

    /// Returns `true` when at least one completion or event may be pending.
    #[must_use]
    #[inline]
    pub fn has_queued(&self) -> bool {
        self.has_queued.load(Ordering::Acquire)
    }

    /// Drains queued direct completions and push events on the owner thread via caller callbacks.
    ///
    /// **Zero-allocation idle fast path**: when `has_queued` is `false`, returns `(false, false)`
    /// after one `Acquire` load without touching any lock or buffer.
    ///
    /// Returns `(dirtied, has_more_queued)`.
    pub fn drain_with<C: ?Sized>(
        &self,
        scratch: &mut DirectDrainScratch,
        ctx: &mut C,
        mut on_completion: impl FnMut(&mut C, u64, i32, &[u8]) -> bool,
        mut on_event: impl FnMut(&mut C, HostServiceId, u32, u32, &[u8]) -> bool,
    ) -> (bool, bool) {
        if !self.has_queued.load(Ordering::Acquire) {
            return (false, false);
        }
        scratch.completions.clear();
        scratch.events.clear();
        let more_in_queue = {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let mut budget = MAX_DIRECT_ITEMS_PER_TICK;
            while budget > 0 {
                if let Some(c) = guard.completions.pop_front() {
                    scratch.completions.push(c);
                    budget -= 1;
                } else {
                    break;
                }
            }
            while budget > 0 {
                if let Some(e) = guard.events.pop_front() {
                    scratch.events.push(e);
                    budget -= 1;
                } else {
                    break;
                }
            }
            let remaining = !guard.completions.is_empty() || !guard.events.is_empty();
            self.has_queued.store(remaining, Ordering::SeqCst);
            remaining
        };

        let mut dirtied = false;
        for c in scratch.completions.drain(..) {
            dirtied |= on_completion(ctx, c.local_req_id, c.status, c.payload.as_slice());
        }
        for e in scratch.events.drain(..) {
            dirtied |= on_event(ctx, e.service_id, e.event_id, e.flags, e.payload.as_slice());
        }
        let more = more_in_queue || self.has_queued.load(Ordering::SeqCst);
        (dirtied, more)
    }

    pub(crate) fn drain_into_app(
        &self,
        scratch: &mut DirectDrainScratch,
        app: &mut dyn RuntimeApp,
    ) -> (bool, bool) {
        self.drain_with(
            scratch,
            app,
            |app, id, st, b| app.dispatch_direct_completion(id, st, b),
            |app, svc, ev, flags, b| app.dispatch_direct_event(svc, ev, flags, b),
        )
    }
}
