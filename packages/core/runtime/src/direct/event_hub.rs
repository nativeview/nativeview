//! Non-reloaded Direct-First per-surface bounded completion/event queue ([`DirectSurfaceQueue`])
//! and process-wide push-event & retained-snapshot hub ([`DirectEventHub`]).

use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use nve_abi::{
    HostServiceId, NveModStatus, SurfaceId, SurfaceToken, NVE_DIRECT_EVENT_FLAG_RETAINED,
};

use crate::app::RuntimeApp;
use crate::direct::small_bytes::SmallBytes;
use crate::wake::WakeBridge;

/// Upper bound on direct completions + events drained per `SurfaceRuntime::tick` so a flood cannot
/// starve rendering.
const MAX_DIRECT_ITEMS_PER_TICK: usize = 256;
/// Per-surface ring cap for queued push events (coalesces retained events in-place, evicts oldest
/// non-retained event on overflow so event floods cannot grow memory unboundedly).
const MAX_QUEUED_EVENTS: usize = 1024;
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
        let is_retained = (item.flags & NVE_DIRECT_EVENT_FLAG_RETAINED) != 0;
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
                (e.flags & NVE_DIRECT_EVENT_FLAG_RETAINED) != 0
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
                .position(|e| (e.flags & NVE_DIRECT_EVENT_FLAG_RETAINED) == 0)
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

    /// Number of events evicted due to exceeding [`MAX_QUEUED_EVENTS`].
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

struct RegisteredSurface {
    token: SurfaceToken,
    queue: Arc<DirectSurfaceQueue>,
}

struct RetainedSnapshot {
    /// `None` = broadcast retained event (replayed to all surfaces); `Some(id)` = surface-scoped
    /// retained event (replayed only to generations of surface `id`).
    target_surface: Option<SurfaceId>,
    service_id: HostServiceId,
    event_id: u32,
    version: u64,
    payload: SmallBytes<64>,
}

/// Outbound observer invoked for every event emitted into [`DirectEventHub`] (e.g. `nve pair`
/// thin-client `EventPush` forwarding).
pub type DirectEventObserver =
    Arc<dyn Fn(SurfaceToken, HostServiceId, u32, u32, &[u8]) + Send + Sync>;

/// Non-reloaded push-event router & retained-snapshot store shared across all surfaces and host
/// threads.
///
/// Canonical lock order is always `retained` -> `surfaces` -> `observers` -> `queue.inner` to
/// guarantee deadlock-free atomic registration + retained snapshot seeding with zero races.
pub struct DirectEventHub {
    retained: RwLock<Vec<RetainedSnapshot>>,
    surfaces: RwLock<Vec<RegisteredSurface>>,
    observers: RwLock<Vec<(u64, DirectEventObserver)>>,
    has_observers: AtomicBool,
    next_observer_id: AtomicU64,
    next_retained_version: AtomicU64,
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
        let observers = RwLock::new(Vec::new());
        // Eagerly prime OS rwlock storage so steady-state `emit` never lazily allocates.
        drop(retained.read());
        drop(surfaces.read());
        drop(observers.read());
        Self {
            retained,
            surfaces,
            observers,
            has_observers: AtomicBool::new(false),
            next_observer_id: AtomicU64::new(1),
            next_retained_version: AtomicU64::new(1),
        }
    }

    /// Registers an outbound observer and replays all currently stored retained snapshots in
    /// monotonic version order (invoked strictly outside hub locks).
    pub fn add_observer_and_replay_retained(&self, observer: DirectEventObserver) -> u64 {
        let id = loop {
            let candidate = self.next_observer_id.fetch_add(1, Ordering::Relaxed);
            if candidate != 0 {
                break candidate;
            }
        };
        let replay: Vec<(SurfaceToken, HostServiceId, u32, SmallBytes<64>)> = {
            let ret_guard = self.retained.read().unwrap_or_else(|e| e.into_inner());
            let mut obs_guard = self.observers.write().unwrap_or_else(|e| e.into_inner());
            obs_guard.push((id, Arc::clone(&observer)));
            self.has_observers.store(true, Ordering::Release);
            let mut snaps: Vec<&RetainedSnapshot> = ret_guard.iter().collect();
            snaps.sort_by_key(|r| r.version);
            snaps
                .into_iter()
                .map(|r| {
                    let tok = r
                        .target_surface
                        .map_or(SurfaceToken::NULL, |sid| SurfaceToken::new(sid, 0));
                    (tok, r.service_id, r.event_id, r.payload.clone())
                })
                .collect()
        };
        for (tok, service_id, event_id, payload) in replay {
            observer(
                tok,
                service_id,
                event_id,
                NVE_DIRECT_EVENT_FLAG_RETAINED,
                payload.as_slice(),
            );
        }
        id
    }

    /// Removes a previously registered outbound observer.
    pub fn remove_observer(&self, observer_id: u64) -> bool {
        let mut guard = self.observers.write().unwrap_or_else(|e| e.into_inner());
        let Some(pos) = guard.iter().position(|(id, _)| *id == observer_id) else {
            return false;
        };
        guard.swap_remove(pos);
        self.has_observers.store(!guard.is_empty(), Ordering::Release);
        true
    }

    /// Registers a surface generation's queue without seeding retained snapshots.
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

    /// Atomically registers `token`'s queue AND seeds every matching retained snapshot (`None`
    /// broadcast or `Some(token.surface_id)`) in monotonic version order before any concurrent
    /// `emit(RETAINED, ...)` can observe `token`, eliminating register-before-replay races.
    pub fn register_surface_and_seed_retained(
        &self,
        token: SurfaceToken,
        queue: Arc<DirectSurfaceQueue>,
    ) -> usize {
        let token = token.canonicalize();
        if token.is_null() {
            return 0;
        }
        let seeded = {
            // Canonical lock order: `retained` -> `surfaces` -> `queue.inner`.
            let ret_guard = self.retained.read().unwrap_or_else(|e| e.into_inner());
            let mut surf_guard = self.surfaces.write().unwrap_or_else(|e| e.into_inner());
            if let Some(existing) = surf_guard.iter_mut().find(|s| s.token == token) {
                existing.queue = Arc::clone(&queue);
            } else {
                surf_guard.push(RegisteredSurface {
                    token,
                    queue: Arc::clone(&queue),
                });
            }
            let mut matched: Vec<&RetainedSnapshot> = ret_guard
                .iter()
                .filter(|r| r.target_surface.is_none() || r.target_surface == Some(token.surface_id))
                .collect();
            matched.sort_by_key(|r| r.version);
            let mut count = 0usize;
            for r in matched {
                if queue.push_event_no_wake(DirectEvent {
                    service_id: r.service_id,
                    event_id: r.event_id,
                    flags: NVE_DIRECT_EVENT_FLAG_RETAINED,
                    retained_version: r.version,
                    payload: r.payload.clone(),
                }) {
                    count += 1;
                }
            }
            count
        };
        if seeded > 0 {
            queue.trigger_wake();
        }
        seeded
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
    ///   by `(Option<SurfaceId>, service_id, event_id)` with a monotonic version and captures
    ///   matching target queues atomically under canonical `retained -> surfaces` lock order.
    /// - Enqueues into matching surface queues strictly outside the hub locks (0 heap allocations
    ///   for `<= 8` live surfaces and `<= 64 B` payloads).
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
        let is_retained = (flags & NVE_DIRECT_EVENT_FLAG_RETAINED) != 0;

        // Collect target queues on the stack for up to 8 surfaces so steady-state emit is 0-alloc.
        let mut inline_targets: [Option<Arc<DirectSurfaceQueue>>; 8] =
            [None, None, None, None, None, None, None, None];
        let mut inline_len = 0usize;
        let mut overflow_targets: Vec<Arc<DirectSurfaceQueue>> = Vec::new();
        let mut retained_version = 0u64;

        let collect_targets = |surf_guard: &[RegisteredSurface],
                               inline_targets: &mut [Option<Arc<DirectSurfaceQueue>>; 8],
                               inline_len: &mut usize,
                               overflow_targets: &mut Vec<Arc<DirectSurfaceQueue>>| {
            for entry in surf_guard.iter() {
                if target.is_null() || entry.token == target {
                    let q = Arc::clone(&entry.queue);
                    if *inline_len < inline_targets.len() {
                        inline_targets[*inline_len] = Some(q);
                        *inline_len += 1;
                    } else {
                        overflow_targets.push(q);
                    }
                }
            }
        };

        if is_retained {
            let scope = if target.is_null() {
                None
            } else {
                Some(target.surface_id)
            };
            let mut ret_guard = self.retained.write().unwrap_or_else(|e| e.into_inner());
            let ver = self.next_retained_version.fetch_add(1, Ordering::Relaxed);
            retained_version = ver;
            if let Some(slot) = ret_guard.iter_mut().find(|r| {
                r.target_surface == scope && r.service_id == service_id && r.event_id == event_id
            }) {
                slot.version = ver;
                slot.payload = small.clone();
            } else {
                ret_guard.push(RetainedSnapshot {
                    target_surface: scope,
                    service_id,
                    event_id,
                    version: ver,
                    payload: small.clone(),
                });
            }
            let surf_guard = self.surfaces.read().unwrap_or_else(|e| e.into_inner());
            collect_targets(
                &surf_guard,
                &mut inline_targets,
                &mut inline_len,
                &mut overflow_targets,
            );
        } else {
            let surf_guard = self.surfaces.read().unwrap_or_else(|e| e.into_inner());
            collect_targets(
                &surf_guard,
                &mut inline_targets,
                &mut inline_len,
                &mut overflow_targets,
            );
        }

        for q in inline_targets.iter_mut().take(inline_len) {
            if let Some(queue) = q.take() {
                queue.push_event(DirectEvent {
                    service_id,
                    event_id,
                    flags,
                    retained_version,
                    payload: small.clone(),
                });
            }
        }
        for queue in overflow_targets {
            queue.push_event(DirectEvent {
                service_id,
                event_id,
                flags,
                retained_version,
                payload: small.clone(),
            });
        }
        if self.has_observers.load(Ordering::Acquire) {
            let obs: Vec<DirectEventObserver> = self
                .observers
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .map(|(_, cb)| Arc::clone(cb))
                .collect();
            for cb in obs {
                cb(target, service_id, event_id, flags, small.as_slice());
            }
        }
        NveModStatus::Ok
    }

    /// Replays every matching stored `#[event(retained)]` snapshot (`None` broadcast or
    /// `Some(target.surface_id)`) into `target`'s queue in monotonic version order.
    pub fn replay_retained_into(&self, target: SurfaceToken) -> usize {
        let target = target.canonicalize();
        if target.is_null() {
            return 0;
        }
        let (queue, seeded) = {
            // Canonical lock order: `retained` -> `surfaces` -> `queue.inner`.
            let ret_guard = self.retained.read().unwrap_or_else(|e| e.into_inner());
            if ret_guard.is_empty() {
                return 0;
            }
            let surf_guard = self.surfaces.read().unwrap_or_else(|e| e.into_inner());
            let Some(queue) = surf_guard
                .iter()
                .find(|s| s.token == target)
                .map(|s| Arc::clone(&s.queue))
            else {
                return 0;
            };
            let mut matched: Vec<&RetainedSnapshot> = ret_guard
                .iter()
                .filter(|r| r.target_surface.is_none() || r.target_surface == Some(target.surface_id))
                .collect();
            matched.sort_by_key(|r| r.version);
            let mut count = 0usize;
            for r in matched {
                if queue.push_event_no_wake(DirectEvent {
                    service_id: r.service_id,
                    event_id: r.event_id,
                    flags: NVE_DIRECT_EVENT_FLAG_RETAINED,
                    retained_version: r.version,
                    payload: r.payload.clone(),
                }) {
                    count += 1;
                }
            }
            (queue, count)
        };
        if seeded > 0 {
            queue.trigger_wake();
        }
        seeded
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

#[cfg(test)]
#[path = "event_hub_tests.rs"]
mod tests;
