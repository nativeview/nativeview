//! Capability-agnostic [`ExternalFrameSource`] extension point, zero-alloc
//! [`ExternalFrameRegistry`], and reusable keyed [`ExternalFrameHub`].
//!
//! Producers (camera capture, hardware video decoders, remote frame streams) publish
//! [`ExternalFrameLease`]s into a hub or custom [`ExternalFrameSource`] implementation; renderers
//! resolve frames by [`ExternalTextureId`] with zero heap allocations on hit and miss.

use std::fmt;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, RwLock, RwLockReadGuard, RwLockWriteGuard};

use crate::next_nonzero_u64;

use super::{ExternalFrameLease, ExternalTextureId, FrameWakeFn, LatestFrameSlot};

static NEXT_SOURCE_HANDLE: AtomicU64 = AtomicU64::new(1);

/// Opaque non-zero registration handle returned by [`ExternalFrameRegistry::register`].
#[repr(transparent)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ExternalSourceHandle(u64);

impl ExternalSourceHandle {
    /// Returns the non-zero numeric handle identifier.
    #[must_use]
    #[inline(always)]
    pub const fn raw(self) -> u64 {
        self.0
    }
}

/// Extension point (`[INV:extension-point-has-consumers]`) supplying live external frames to
/// renderers by [`ExternalTextureId`].
///
/// Implementations MUST be non-blocking, lock-order leaves, and allocate zero heap memory on
/// [`Self::acquire_latest`] (both hits and misses).
pub trait ExternalFrameSource: Send + Sync {
    /// Returns a retained lease for the most recent frame bound to `id`, or `None` if unbound or
    /// no frame has been published yet.
    fn acquire_latest(&self, id: ExternalTextureId) -> Option<ExternalFrameLease>;
}

/// Thread-safe registry multiplexing one or more [`ExternalFrameSource`]s for a renderer.
///
/// [`Self::acquire_latest`] performs zero heap allocations on both hits and misses, and short-circuits
/// with a single atomic load when no sources are registered or `id` is invalid.
pub struct ExternalFrameRegistry {
    source_count: AtomicUsize,
    sources: RwLock<Vec<(ExternalSourceHandle, Arc<dyn ExternalFrameSource>)>>,
}

impl Default for ExternalFrameRegistry {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for ExternalFrameRegistry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExternalFrameRegistry")
            .field("source_count", &self.len())
            .finish()
    }
}

impl ExternalFrameRegistry {
    /// Creates an empty [`ExternalFrameRegistry`] with its internal lock pre-warmed.
    #[must_use]
    pub fn new() -> Self {
        let reg = Self {
            source_count: AtomicUsize::new(0),
            sources: RwLock::new(Vec::new()),
        };
        // Pre-warm OS rwlock at construction so the first hot-path read never lazily allocates.
        drop(reg.read_sources());
        reg
    }

    #[inline]
    fn read_sources(&self) -> RwLockReadGuard<'_, Vec<(ExternalSourceHandle, Arc<dyn ExternalFrameSource>)>> {
        self.sources.read().unwrap_or_else(|e| e.into_inner())
    }

    #[inline]
    fn write_sources(&self) -> RwLockWriteGuard<'_, Vec<(ExternalSourceHandle, Arc<dyn ExternalFrameSource>)>> {
        self.sources.write().unwrap_or_else(|e| e.into_inner())
    }

    /// Registers `source` and returns a handle that can later remove it via [`Self::unregister`].
    pub fn register(&self, source: Arc<dyn ExternalFrameSource>) -> ExternalSourceHandle {
        let handle = ExternalSourceHandle(next_nonzero_u64(&NEXT_SOURCE_HANDLE));
        let mut guard = self.write_sources();
        guard.push((handle, source));
        self.source_count.store(guard.len(), Ordering::Release);
        handle
    }

    /// Unregisters `handle`, dropping the removed source strictly outside the registry lock.
    pub fn unregister(&self, handle: ExternalSourceHandle) -> bool {
        let removed = {
            let mut guard = self.write_sources();
            let pos = guard.iter().position(|(h, _)| *h == handle);
            let item = pos.map(|i| guard.swap_remove(i));
            self.source_count.store(guard.len(), Ordering::Release);
            item
        };
        let found = removed.is_some();
        drop(removed);
        found
    }

    /// Clears all registered sources, dropping them strictly outside the registry lock.
    pub fn clear(&self) {
        let drained = {
            let mut guard = self.write_sources();
            self.source_count.store(0, Ordering::Release);
            std::mem::take(&mut *guard)
        };
        drop(drained);
    }

    /// Returns the number of registered frame sources.
    #[must_use]
    #[inline]
    pub fn len(&self) -> usize {
        self.source_count.load(Ordering::Acquire)
    }

    /// Returns `true` if no frame sources are registered.
    #[must_use]
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Resolves the latest frame for `id` across registered sources with zero heap allocations.
    #[must_use]
    #[inline]
    pub fn acquire_latest(&self, id: ExternalTextureId) -> Option<ExternalFrameLease> {
        if !id.is_valid() || self.source_count.load(Ordering::Acquire) == 0 {
            return None;
        }
        let guard = self.read_sources();
        for (_, src) in guard.iter() {
            if let Some(lease) = src.acquire_latest(id) {
                return Some(lease);
            }
        }
        None
    }
}

struct HubState {
    /// Sorted by `ExternalTextureId` for zero-alloc `O(log n)` binary-search lookup.
    slots: Vec<(ExternalTextureId, Arc<LatestFrameSlot>)>,
    waker: Option<FrameWakeFn>,
}

/// Reusable keyed `ExternalTextureId -> Arc<LatestFrameSlot>` hub implementing
/// [`ExternalFrameSource`].
///
/// Designed to be wrapped by capability-specific hubs (camera, video, etc.) so slot storage,
/// waker propagation, and lock-free/zero-alloc frame handoff are never duplicated.
pub struct ExternalFrameHub {
    slot_count: AtomicUsize,
    state: RwLock<HubState>,
}

impl Default for ExternalFrameHub {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for ExternalFrameHub {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExternalFrameHub")
            .field("slot_count", &self.len())
            .finish()
    }
}

impl ExternalFrameHub {
    fn from_state(state: HubState) -> Self {
        let hub = Self {
            slot_count: AtomicUsize::new(0),
            state: RwLock::new(state),
        };
        // Pre-warm OS rwlock at construction so the first hot-path read never lazily allocates.
        drop(hub.read_state());
        hub
    }

    /// Creates an empty [`ExternalFrameHub`] without a wake callback.
    #[must_use]
    pub fn new() -> Self {
        Self::from_state(HubState {
            slots: Vec::new(),
            waker: None,
        })
    }

    /// Creates an empty [`ExternalFrameHub`] whose slots invoke `waker` on every published frame.
    #[must_use]
    pub fn with_waker(waker: FrameWakeFn) -> Self {
        Self::from_state(HubState {
            slots: Vec::new(),
            waker: Some(waker),
        })
    }

    #[inline]
    fn read_state(&self) -> RwLockReadGuard<'_, HubState> {
        self.state.read().unwrap_or_else(|e| e.into_inner())
    }

    #[inline]
    fn write_state(&self) -> RwLockWriteGuard<'_, HubState> {
        self.state.write().unwrap_or_else(|e| e.into_inner())
    }

    /// Installs or clears the wake callback invoked when any stream publishes a new frame.
    ///
    /// Propagates to all existing slots atomically under the hub write lock (eliminating
    /// concurrent `bind_waker` reordering races) and automatically applies to future slots created
    /// on [`Self::publish`]. All previous wakers are dropped strictly outside hub and slot locks.
    pub fn bind_waker(&self, waker: Option<FrameWakeFn>) {
        let mut prev_wakers = Vec::new();
        {
            let mut st = self.write_state();
            if let Some(prev) = std::mem::replace(&mut st.waker, waker.clone()) {
                prev_wakers.push(prev);
            }
            prev_wakers.reserve(st.slots.len());
            for (_, slot) in &st.slots {
                if let Some(prev) = slot.swap_waker(waker.clone()) {
                    prev_wakers.push(prev);
                }
            }
        }
        drop(prev_wakers);
    }

    /// Invokes the currently bound wake callback (if any) strictly outside the hub lock.
    pub fn wake(&self) {
        let waker = self.read_state().waker.clone();
        if let Some(w) = waker {
            w();
        }
    }

    /// Returns the [`LatestFrameSlot`] for `id`, creating one if absent (`None` for invalid `0`).
    #[must_use]
    pub fn get_or_create_slot(&self, id: ExternalTextureId) -> Option<Arc<LatestFrameSlot>> {
        if !id.is_valid() {
            return None;
        }
        {
            let st = self.read_state();
            if let Ok(idx) = st.slots.binary_search_by_key(&id, |(k, _)| *k) {
                return Some(Arc::clone(&st.slots[idx].1));
            }
        }
        let mut st = self.write_state();
        match st.slots.binary_search_by_key(&id, |(k, _)| *k) {
            Ok(idx) => Some(Arc::clone(&st.slots[idx].1)),
            Err(insert_at) => {
                let slot = Arc::new(match &st.waker {
                    Some(w) => LatestFrameSlot::with_waker(Arc::clone(w)),
                    None => LatestFrameSlot::new(),
                });
                st.slots.insert(insert_at, (id, Arc::clone(&slot)));
                self.slot_count.store(st.slots.len(), Ordering::Release);
                Some(slot)
            }
        }
    }

    /// Publishes `lease` into `id`'s slot (zero heap allocations on a warm `id`).
    ///
    /// Returns `false` (dropping `lease`) if `id` is [`ExternalTextureId::NONE`]. Evicted frames
    /// and wake callbacks always execute strictly outside the hub lock.
    pub fn publish(&self, id: ExternalTextureId, lease: ExternalFrameLease) -> bool {
        let Some(slot) = self.get_or_create_slot(id) else {
            drop(lease);
            return false;
        };
        slot.publish(lease);
        true
    }

    /// Removes `id`'s slot and drops any buffered frame outside the hub lock.
    pub fn remove(&self, id: ExternalTextureId) -> bool {
        if !id.is_valid() || self.slot_count.load(Ordering::Acquire) == 0 {
            return false;
        }
        let removed = {
            let mut st = self.write_state();
            match st.slots.binary_search_by_key(&id, |(k, _)| *k) {
                Ok(idx) => {
                    let (_, slot) = st.slots.remove(idx);
                    self.slot_count.store(st.slots.len(), Ordering::Release);
                    Some(slot)
                }
                Err(_) => None,
            }
        };
        if let Some(slot) = removed {
            slot.clear();
            drop(slot);
            true
        } else {
            false
        }
    }

    /// Clears all buffered frames and removes all slots outside the hub lock.
    pub fn clear(&self) {
        let drained = {
            let mut st = self.write_state();
            self.slot_count.store(0, Ordering::Release);
            std::mem::take(&mut st.slots)
        };
        for (_, slot) in drained {
            slot.clear();
        }
    }

    /// Returns the number of active texture slots in this hub.
    #[must_use]
    #[inline]
    pub fn len(&self) -> usize {
        self.slot_count.load(Ordering::Acquire)
    }

    /// Returns `true` if this hub holds no texture slots.
    #[must_use]
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

impl ExternalFrameSource for ExternalFrameHub {
    #[inline]
    fn acquire_latest(&self, id: ExternalTextureId) -> Option<ExternalFrameLease> {
        if !id.is_valid() || self.slot_count.load(Ordering::Acquire) == 0 {
            return None;
        }
        let st = self.read_state();
        let idx = st.slots.binary_search_by_key(&id, |(k, _)| *k).ok()?;
        st.slots[idx].1.peek_latest()
    }
}
