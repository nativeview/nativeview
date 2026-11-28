//! Non-reloaded Direct-First per-surface completion/event queue ([`DirectSurfaceQueue`]) and
//! process-wide push-event & retained-snapshot hub ([`DirectEventHub`]).

use core::sync::atomic::{AtomicBool, Ordering};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use nve_abi::{
    HostServiceId, NveModStatus, SurfaceToken, NVE_DIRECT_EVENT_FLAG_RETAINED,
};

use crate::app::RuntimeApp;
use crate::direct::small_bytes::SmallBytes;
use crate::wake::WakeBridge;

/// Upper bound on direct completions + events drained per `SurfaceRuntime::tick` so a flood cannot
/// starve rendering.
const MAX_DIRECT_ITEMS_PER_TICK: usize = 256;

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
    pub(crate) payload: SmallBytes<64>,
}

struct QueueInner {
    completions: VecDeque<DirectCompletion>,
    events: VecDeque<DirectEvent>,
}

/// Reusable owner-thread scratch buffers stored in `SurfaceState` so steady-state draining
/// allocates zero heap memory.
#[derive(Default)]
pub(crate) struct DirectDrainScratch {
    pub(crate) completions: Vec<DirectCompletion>,
    pub(crate) events: Vec<DirectEvent>,
}

/// Per-surface queue of direct async completions and push events, paired with a lock-free
/// [`AtomicBool`] fast path so idle ticks incur zero locks and zero heap allocations.
pub struct DirectSurfaceQueue {
    has_queued: AtomicBool,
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
        });
        drop(inner.lock());
        Self {
            has_queued: AtomicBool::new(false),
            inner,
            wake,
        }
    }

    #[inline]
    pub(crate) fn push_completion(&self, item: DirectCompletion) {
        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.completions.push_back(item);
            self.has_queued.store(true, Ordering::SeqCst);
        }
        self.wake.trigger();
    }

    #[inline]
    pub(crate) fn push_event(&self, item: DirectEvent) {
        {
            let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            guard.events.push_back(item);
            self.has_queued.store(true, Ordering::SeqCst);
        }
        self.wake.trigger();
    }

    /// Drops all queued completions and events (used on reload/teardown of a dead generation).
    pub(crate) fn clear(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        guard.completions.clear();
        guard.events.clear();
        self.has_queued.store(false, Ordering::SeqCst);
    }

    /// Returns `true` when at least one completion or event may be pending.
    #[must_use]
    #[inline]
    pub fn has_queued(&self) -> bool {
        self.has_queued.load(Ordering::Acquire)
    }

    /// Drains queued direct completions and push events into `app` on the owner thread.
    ///
    /// **Zero-allocation idle fast path**: when `has_queued` is `false`, returns `(false, false)`
    /// after one `Acquire` load without touching any lock or buffer.
    ///
    /// Returns `(app_dirtied, has_more_queued)`.
    pub(crate) fn drain_into_app(
        &self,
        scratch: &mut DirectDrainScratch,
        app: &mut dyn RuntimeApp,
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
            dirtied |= app.dispatch_direct_completion(c.local_req_id, c.status, c.payload.as_slice());
        }
        for e in scratch.events.drain(..) {
            dirtied |= app.dispatch_direct_event(e.service_id, e.event_id, e.flags, e.payload.as_slice());
        }
        let more = more_in_queue || self.has_queued.load(Ordering::SeqCst);
        (dirtied, more)
    }
}

struct RegisteredSurface {
    token: SurfaceToken,
    queue: Arc<DirectSurfaceQueue>,
}

struct RetainedSnapshot {
    service_id: HostServiceId,
    event_id: u32,
    payload: SmallBytes<64>,
}

/// Non-reloaded push-event router & retained-snapshot store shared across all surfaces and host
/// threads.
pub struct DirectEventHub {
    surfaces: RwLock<Vec<RegisteredSurface>>,
    retained: RwLock<Vec<RetainedSnapshot>>,
}

impl DirectEventHub {
    /// Process-global non-reloaded event hub used by `SurfaceRuntime` and `nve_runtime_direct_event_*`.
    #[inline]
    pub fn global() -> &'static Self {
        static GLOBAL: OnceLock<DirectEventHub> = OnceLock::new();
        GLOBAL.get_or_init(Self::new)
    }

    #[must_use]
    pub fn new() -> Self {
        let surfaces = RwLock::new(Vec::with_capacity(8));
        let retained = RwLock::new(Vec::with_capacity(16));
        // Eagerly prime OS rwlock storage so steady-state `emit` never lazily allocates.
        drop(surfaces.read());
        drop(retained.read());
        Self { surfaces, retained }
    }

    /// Registers a surface generation's queue for direct event delivery.
    pub fn register_surface(&self, token: SurfaceToken, queue: Arc<DirectSurfaceQueue>) -> bool {
        let token = token.canonicalize();
        if token.is_null() {
            return false;
        }
        let mut guard = self.surfaces.write().unwrap_or_else(|e| e.into_inner());
        if let Some(existing) = guard.iter_mut().find(|s| s.token == token) {
            existing.queue = queue;
        } else {
            guard.push(RegisteredSurface { token, queue });
        }
        true
    }

    /// Unregisters a surface generation's queue (returns the removed queue if present).
    pub fn unregister_surface(&self, token: SurfaceToken) -> Option<Arc<DirectSurfaceQueue>> {
        let token = token.canonicalize();
        if token.is_null() {
            return None;
        }
        let mut guard = self.surfaces.write().unwrap_or_else(|e| e.into_inner());
        let pos = guard.iter().position(|s| s.token == token)?;
        Some(guard.swap_remove(pos).queue)
    }

    /// Emits a typed push event from ANY thread.
    ///
    /// - `target` is canonicalized at ingress (`SurfaceToken::NULL` broadcasts to all live
    ///   surfaces; non-null targets the exact `(surface_id, reload_gen)`).
    /// - When `flags & NVE_DIRECT_EVENT_FLAG_RETAINED != 0`, updates the retained snapshot keyed
    ///   by `(service_id, event_id)` (0 heap allocations on updates when `payload.len() <= 64`).
    /// - Enqueues into matching surface queues strictly outside the hub's `RwLock` (0 heap
    ///   allocations for `<= 8` live surfaces and `<= 64 B` payloads).
    pub fn emit(
        &self,
        target: SurfaceToken,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
    ) -> NveModStatus {
        let target = target.canonicalize();
        let small = SmallBytes::<64>::from_slice(payload);

        if (flags & NVE_DIRECT_EVENT_FLAG_RETAINED) != 0 {
            let mut guard = self.retained.write().unwrap_or_else(|e| e.into_inner());
            if let Some(slot) = guard
                .iter_mut()
                .find(|r| r.service_id == service_id && r.event_id == event_id)
            {
                slot.payload = small.clone();
            } else {
                guard.push(RetainedSnapshot {
                    service_id,
                    event_id,
                    payload: small.clone(),
                });
            }
        }

        // Collect target queues on the stack for up to 8 surfaces so steady-state emit is 0-alloc.
        let mut inline_targets: [Option<Arc<DirectSurfaceQueue>>; 8] =
            [None, None, None, None, None, None, None, None];
        let mut inline_len = 0usize;
        let mut overflow_targets: Vec<Arc<DirectSurfaceQueue>> = Vec::new();
        {
            let guard = self.surfaces.read().unwrap_or_else(|e| e.into_inner());
            for entry in guard.iter() {
                if target.is_null() || entry.token == target {
                    let q = Arc::clone(&entry.queue);
                    if inline_len < inline_targets.len() {
                        inline_targets[inline_len] = Some(q);
                        inline_len += 1;
                    } else {
                        overflow_targets.push(q);
                    }
                }
            }
        }

        for q in inline_targets.iter_mut().take(inline_len) {
            if let Some(queue) = q.take() {
                queue.push_event(DirectEvent {
                    service_id,
                    event_id,
                    flags,
                    payload: small.clone(),
                });
            }
        }
        for queue in overflow_targets {
            queue.push_event(DirectEvent {
                service_id,
                event_id,
                flags,
                payload: small.clone(),
            });
        }
        NveModStatus::Ok
    }

    /// Replays every stored `#[event(retained)]` snapshot into `target`'s queue (called on initial
    /// attach and after every hot reload so Gen2 receives current state immediately).
    pub fn replay_retained_into(&self, target: SurfaceToken) -> usize {
        let target = target.canonicalize();
        if target.is_null() {
            return 0;
        }
        let queue = {
            let guard = self.surfaces.read().unwrap_or_else(|e| e.into_inner());
            guard
                .iter()
                .find(|s| s.token == target)
                .map(|s| Arc::clone(&s.queue))
        };
        let Some(queue) = queue else {
            return 0;
        };
        let snapshots: Vec<(HostServiceId, u32, SmallBytes<64>)> = {
            let guard = self.retained.read().unwrap_or_else(|e| e.into_inner());
            if guard.is_empty() {
                return 0;
            }
            guard
                .iter()
                .map(|r| (r.service_id, r.event_id, r.payload.clone()))
                .collect()
        };
        let count = snapshots.len();
        for (service_id, event_id, payload) in snapshots {
            queue.push_event(DirectEvent {
                service_id,
                event_id,
                flags: NVE_DIRECT_EVENT_FLAG_RETAINED,
                payload,
            });
        }
        count
    }

    /// Clears all stored retained snapshots (primarily for test isolation).
    pub fn clear_retained(&self) {
        self.retained
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
    }

    /// Returns the number of currently registered live surface generations.
    #[must_use]
    pub fn live_surface_count(&self) -> usize {
        self.surfaces
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }
}

impl Default for DirectEventHub {
    fn default() -> Self {
        Self::new()
    }
}
