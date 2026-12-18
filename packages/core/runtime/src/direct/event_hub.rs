//! Non-reloaded process-wide Direct-First push-event & retained-snapshot hub ([`DirectEventHub`]).

use core::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use nativeview_abi::{
    HostServiceId, NvModStatus, NvOwnedBuf, NvSharedBytes, SurfaceId, SurfaceToken,
    NV_DIRECT_EVENT_FLAG_RETAINED,
};

use crate::direct::small_bytes::SmallBytes;
#[cfg(test)]
pub(crate) use crate::direct::surface_queue::MAX_QUEUED_EVENTS;
pub(crate) use crate::direct::surface_queue::{DirectCompletion, DirectEvent};
pub use crate::direct::surface_queue::{DirectDrainScratch, DirectSurfaceQueue};

struct RegisteredSurface {
    token: SurfaceToken,
    queue: Arc<DirectSurfaceQueue>,
}

#[derive(Clone)]
enum RetainedPayload {
    Inline(SmallBytes<64>),
    Shared(NvSharedBytes),
}

impl RetainedPayload {
    #[inline]
    fn from_borrowed(bytes: &[u8]) -> Self {
        if bytes.len() <= 64 {
            Self::Inline(SmallBytes::<64>::from_slice(bytes))
        } else {
            Self::Shared(NvSharedBytes::from_slice(bytes))
        }
    }

    #[inline]
    fn to_small_bytes(&self) -> SmallBytes<64> {
        match self {
            Self::Inline(sb) => sb.clone(),
            Self::Shared(sh) => SmallBytes::<64>::from_slice(sh.as_slice()),
        }
    }

    #[inline]
    fn to_owned_buf(&self) -> NvOwnedBuf {
        match self {
            Self::Inline(sb) => NvOwnedBuf::borrowed(sb.as_slice()),
            Self::Shared(sh) => sh.to_owned_buf(),
        }
    }
}

struct RetainedSnapshot {
    /// `None` = broadcast retained event (replayed to all surfaces); `Some(id)` = surface-scoped
    /// retained event (replayed only to generations of surface `id`).
    target_surface: Option<SurfaceId>,
    service_id: HostServiceId,
    event_id: u32,
    version: u64,
    payload: RetainedPayload,
}

/// Outbound observer invoked for every event emitted into [`DirectEventHub`].
/// Ownership follows the [`NvOwnedBuf`] contract: release once if `payload.release.is_some()`.
pub type DirectEventObserver =
    Arc<dyn Fn(SurfaceToken, HostServiceId, u32, u32, NvOwnedBuf) + Send + Sync>;

type RetainedObserverKey = (Option<SurfaceId>, HostServiceId, u32);

struct ObserverSlot {
    id: u64,
    callback: DirectEventObserver,
    /// Per-observer serialized delivery + monotonic retained version table preventing a delayed
    /// replay snapshot from overwriting a newer live retained emit.
    retained_versions: Mutex<Vec<(RetainedObserverKey, u64)>>,
}

impl ObserverSlot {
    fn deliver(
        &self,
        target: SurfaceToken,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        retained_version: u64,
        payload: NvOwnedBuf,
    ) {
        if (flags & NV_DIRECT_EVENT_FLAG_RETAINED) != 0 && retained_version != 0 {
            let scope = if target.is_null() {
                None
            } else {
                Some(target.surface_id)
            };
            let key = (scope, service_id, event_id);
            let mut versions = self
                .retained_versions
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if let Some((_, seen)) = versions.iter_mut().find(|(k, _)| *k == key) {
                if *seen >= retained_version {
                    drop(versions);
                    // SAFETY: Skipping delivery — release owned payload before returning.
                    unsafe { payload.release_now() };
                    return;
                }
                *seen = retained_version;
            } else {
                versions.push((key, retained_version));
            }
        }
        (self.callback)(target, service_id, event_id, flags, payload);
    }
}

/// Deferred retained-snapshot replay handle returned by
/// [`DirectEventHub::add_observer_with_retained_snapshot`] so callers can release their own locks
/// before invoking user callbacks (avoiding re-entrancy self-deadlocks).
pub(crate) struct PendingRetainedReplay {
    slot: Arc<ObserverSlot>,
    items: Vec<(SurfaceToken, HostServiceId, u32, u64, RetainedPayload)>,
}

impl PendingRetainedReplay {
    pub(crate) fn replay(self) {
        for (tok, service_id, event_id, version, payload) in self.items {
            self.slot.deliver(
                tok,
                service_id,
                event_id,
                NV_DIRECT_EVENT_FLAG_RETAINED,
                version,
                payload.to_owned_buf(),
            );
        }
    }
}

/// Non-reloaded push-event router & retained-snapshot store shared across all surfaces and host
/// threads.
///
/// Canonical lock order is always `retained` -> `surfaces` -> `observers` -> `queue.inner` to
/// guarantee deadlock-free atomic registration + retained snapshot seeding with zero races.
pub struct DirectEventHub {
    retained: RwLock<Vec<RetainedSnapshot>>,
    surfaces: RwLock<Vec<RegisteredSurface>>,
    observers: RwLock<Vec<Arc<ObserverSlot>>>,
    has_observers: AtomicBool,
    next_observer_id: AtomicU64,
    next_retained_version: AtomicU64,
}

impl DirectEventHub {
    /// Process-global non-reloaded event hub used by `SurfaceRuntime` and `nv_runtime_direct_event_*`.
    #[inline]
    pub fn global() -> &'static Self {
        Self::global_arc().as_ref()
    }

    /// Process-global non-reloaded event hub handle for sharing via [`Arc`].
    #[inline]
    pub fn global_arc() -> &'static Arc<Self> {
        static GLOBAL: OnceLock<Arc<DirectEventHub>> = OnceLock::new();
        GLOBAL.get_or_init(|| {
            nativeview_abi::set_rust_module_event_sink(crate::direct::nv_runtime_direct_event_sink());
            Arc::new(Self::new())
        })
    }

    /// Creates an empty, isolated [`DirectEventHub`] (useful for unit tests).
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

    /// Registers an outbound observer and captures all currently stored retained snapshots in
    /// monotonic version order without invoking callbacks yet. Call `pending.replay()` strictly
    /// outside caller locks to avoid re-entrancy deadlocks.
    pub(crate) fn add_observer_with_retained_snapshot(
        &self,
        observer: DirectEventObserver,
    ) -> (u64, PendingRetainedReplay) {
        let id = loop {
            let candidate = self.next_observer_id.fetch_add(1, Ordering::Relaxed);
            if candidate != 0 {
                break candidate;
            }
        };
        let slot = Arc::new(ObserverSlot {
            id,
            callback: observer,
            retained_versions: Mutex::new(Vec::new()),
        });
        let items: Vec<(SurfaceToken, HostServiceId, u32, u64, RetainedPayload)> = {
            let ret_guard = self.retained.read().unwrap_or_else(|e| e.into_inner());
            let mut obs_guard = self.observers.write().unwrap_or_else(|e| e.into_inner());
            obs_guard.push(Arc::clone(&slot));
            self.has_observers.store(true, Ordering::Release);
            let mut snaps: Vec<&RetainedSnapshot> = ret_guard.iter().collect();
            snaps.sort_by_key(|r| r.version);
            snaps
                .into_iter()
                .map(|r| {
                    let tok = r
                        .target_surface
                        .map_or(SurfaceToken::NULL, |sid| SurfaceToken::new(sid, 0));
                    (tok, r.service_id, r.event_id, r.version, r.payload.clone())
                })
                .collect()
        };
        (id, PendingRetainedReplay { slot, items })
    }

    /// Registers an outbound observer and replays all currently stored retained snapshots in
    /// monotonic version order (invoked strictly outside hub locks, guarded against overwriting
    /// newer concurrent live retained emits).
    pub fn add_observer_and_replay_retained(&self, observer: DirectEventObserver) -> u64 {
        let (id, pending) = self.add_observer_with_retained_snapshot(observer);
        pending.replay();
        id
    }

    /// Removes a previously registered outbound observer.
    pub fn remove_observer(&self, observer_id: u64) -> bool {
        let mut guard = self.observers.write().unwrap_or_else(|e| e.into_inner());
        let Some(pos) = guard.iter().position(|slot| slot.id == observer_id) else {
            return false;
        };
        guard.swap_remove(pos);
        self.has_observers.store(!guard.is_empty(), Ordering::Release);
        true
    }

    /// Removes all retained snapshots matching `service_id` (used by module unload and tests to
    /// prevent cross-test pollution on [`DirectEventHub::global`]).
    pub fn clear_retained_for_service(&self, service_id: HostServiceId) {
        let mut guard = self.retained.write().unwrap_or_else(|e| e.into_inner());
        guard.retain(|r| r.service_id != service_id);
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
                    flags: NV_DIRECT_EVENT_FLAG_RETAINED,
                    retained_version: r.version,
                    payload: r.payload.to_small_bytes(),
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
    /// - When `flags & NV_DIRECT_EVENT_FLAG_RETAINED != 0`, updates the retained snapshot keyed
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
    ) -> NvModStatus {
        self.emit_impl(target, service_id, event_id, flags, payload, None)
    }

    /// Emits a typed push event backed by an already-allocated [`NvSharedBytes`], transferring
    /// ownership to observers via atomic refcount bump (**0 allocations, 0 copies**).
    pub fn emit_shared(
        &self,
        target: SurfaceToken,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: NvSharedBytes,
    ) -> NvModStatus {
        let slice = payload.as_slice();
        // SAFETY: `payload` stays alive for the duration of `emit_impl`.
        let static_slice: &[u8] = unsafe { std::slice::from_raw_parts(slice.as_ptr(), slice.len()) };
        self.emit_impl(target, service_id, event_id, flags, static_slice, Some(payload))
    }

    fn emit_impl(
        &self,
        target: SurfaceToken,
        service_id: HostServiceId,
        event_id: u32,
        flags: u32,
        payload: &[u8],
        mut shared_in: Option<NvSharedBytes>,
    ) -> NvModStatus {
        let target = target.canonicalize();
        let is_retained = (flags & NV_DIRECT_EVENT_FLAG_RETAINED) != 0;

        // Collect target queues and observers on the stack so steady-state emit is 0-alloc.
        let mut inline_targets: [Option<Arc<DirectSurfaceQueue>>; 8] = [const { None }; 8];
        let mut inline_len = 0usize;
        let mut overflow_targets: Vec<Arc<DirectSurfaceQueue>> = Vec::new();
        let mut inline_obs: [Option<Arc<ObserverSlot>>; 4] = [const { None }; 4];
        let mut obs_inline_len = 0usize;
        let mut overflow_obs: Vec<Arc<ObserverSlot>> = Vec::new();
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

        let collect_observers = |obs_guard: &[Arc<ObserverSlot>],
                                 inline_obs: &mut [Option<Arc<ObserverSlot>>; 4],
                                 obs_inline_len: &mut usize,
                                 overflow_obs: &mut Vec<Arc<ObserverSlot>>| {
            for slot in obs_guard.iter() {
                let s = Arc::clone(slot);
                if *obs_inline_len < inline_obs.len() {
                    inline_obs[*obs_inline_len] = Some(s);
                    *obs_inline_len += 1;
                } else {
                    overflow_obs.push(s);
                }
            }
        };

        if is_retained {
            let ret_payload = match &shared_in {
                Some(sh) => RetainedPayload::Shared(sh.clone()),
                None => RetainedPayload::from_borrowed(payload),
            };
            let scope = if target.is_null() {
                None
            } else {
                Some(target.surface_id)
            };
            // Canonical lock order: `retained` -> `surfaces` -> `observers`.
            let mut ret_guard = self.retained.write().unwrap_or_else(|e| e.into_inner());
            let ver = self.next_retained_version.fetch_add(1, Ordering::Relaxed);
            retained_version = ver;
            if let Some(slot) = ret_guard.iter_mut().find(|r| {
                r.target_surface == scope && r.service_id == service_id && r.event_id == event_id
            }) {
                slot.version = ver;
                slot.payload = ret_payload;
            } else {
                ret_guard.push(RetainedSnapshot {
                    target_surface: scope,
                    service_id,
                    event_id,
                    version: ver,
                    payload: ret_payload,
                });
            }
            let surf_guard = self.surfaces.read().unwrap_or_else(|e| e.into_inner());
            collect_targets(
                &surf_guard,
                &mut inline_targets,
                &mut inline_len,
                &mut overflow_targets,
            );
            if self.has_observers.load(Ordering::Acquire) {
                let obs_guard = self.observers.read().unwrap_or_else(|e| e.into_inner());
                collect_observers(&obs_guard, &mut inline_obs, &mut obs_inline_len, &mut overflow_obs);
            }
        } else {
            let surf_guard = self.surfaces.read().unwrap_or_else(|e| e.into_inner());
            collect_targets(
                &surf_guard,
                &mut inline_targets,
                &mut inline_len,
                &mut overflow_targets,
            );
            if self.has_observers.load(Ordering::Acquire) {
                let obs_guard = self.observers.read().unwrap_or_else(|e| e.into_inner());
                collect_observers(&obs_guard, &mut inline_obs, &mut obs_inline_len, &mut overflow_obs);
            }
        }

        if inline_len > 0 || !overflow_targets.is_empty() {
            let small = SmallBytes::<64>::from_slice(payload);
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
        }

        let total_obs = obs_inline_len + overflow_obs.len();
        if total_obs > 0 {
            let mut delivered = 0usize;
            for slot in inline_obs.iter_mut().take(obs_inline_len) {
                if let Some(slot) = slot.take() {
                    delivered += 1;
                    let buf = match &shared_in {
                        Some(sh) if delivered == total_obs => {
                            shared_in.take().expect("just matched").into_owned_buf()
                        }
                        Some(sh) => sh.to_owned_buf(),
                        None => NvOwnedBuf::borrowed(payload),
                    };
                    slot.deliver(target, service_id, event_id, flags, retained_version, buf);
                }
            }
            for slot in overflow_obs {
                delivered += 1;
                let buf = match &shared_in {
                    Some(sh) if delivered == total_obs => {
                        shared_in.take().expect("just matched").into_owned_buf()
                    }
                    Some(sh) => sh.to_owned_buf(),
                    None => NvOwnedBuf::borrowed(payload),
                };
                slot.deliver(target, service_id, event_id, flags, retained_version, buf);
            }
        }
        NvModStatus::Ok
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
                    flags: NV_DIRECT_EVENT_FLAG_RETAINED,
                    retained_version: r.version,
                    payload: r.payload.to_small_bytes(),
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
