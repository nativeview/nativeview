//! Non-blocking [`FrameBackpressureGate`] and zero-alloc [`LatestFrameSlot`].

use std::fmt;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use super::ExternalFrameLease;

/// Default maximum in-flight external frames enforced by [`FrameBackpressureGate`].
pub const DEFAULT_MAX_IN_FLIGHT_FRAMES: u32 = 3;

/// Hard upper bound for [`FrameBackpressureGate`] to avoid stalling hardware ISPs/decoders.
pub const MAX_IN_FLIGHT_FRAMES: u32 = 3;

/// Lock-free drop-newest backpressure gate capping concurrent in-flight frames to `1..=3`.
#[derive(Debug)]
pub struct FrameBackpressureGate {
    in_flight: AtomicU32,
    max_in_flight: u32,
    dropped_frames: AtomicU64,
}

impl Default for FrameBackpressureGate {
    #[inline]
    fn default() -> Self {
        Self::new(DEFAULT_MAX_IN_FLIGHT_FRAMES)
    }
}

impl FrameBackpressureGate {
    /// Creates a gate capping concurrent in-flight frames to `max_in_flight` (clamped to `1..=3`).
    #[must_use]
    #[inline]
    pub const fn new(max_in_flight: u32) -> Self {
        let clamped = if max_in_flight < 1 {
            1
        } else if max_in_flight > MAX_IN_FLIGHT_FRAMES {
            MAX_IN_FLIGHT_FRAMES
        } else {
            max_in_flight
        };
        Self {
            in_flight: AtomicU32::new(0),
            max_in_flight: clamped,
            dropped_frames: AtomicU64::new(0),
        }
    }

    /// Returns the clamped maximum concurrent in-flight frame cap (`1..=3`).
    #[must_use]
    #[inline]
    pub const fn max_in_flight(&self) -> u32 {
        self.max_in_flight
    }

    /// Returns the number of currently active in-flight frame permits.
    #[must_use]
    #[inline]
    pub fn in_flight(&self) -> u32 {
        self.in_flight.load(Ordering::Acquire)
    }

    /// Returns the cumulative number of frames dropped due to gate saturation.
    #[must_use]
    #[inline]
    pub fn dropped_frames(&self) -> u64 {
        self.dropped_frames.load(Ordering::Relaxed)
    }

    /// Attempts to reserve an in-flight slot; increments `dropped_frames` on saturation.
    #[inline]
    fn try_acquire_raw(&self) -> bool {
        let mut cur = self.in_flight.load(Ordering::Relaxed);
        loop {
            if cur >= self.max_in_flight {
                self.dropped_frames.fetch_add(1, Ordering::Relaxed);
                return false;
            }
            match self.in_flight.compare_exchange_weak(
                cur,
                cur + 1,
                Ordering::Acquire,
                Ordering::Relaxed,
            ) {
                Ok(_) => return true,
                Err(actual) => cur = actual,
            }
        }
    }

    /// Releases one previously acquired slot without ever underflowing.
    #[inline]
    fn release_raw(&self) -> bool {
        let mut cur = self.in_flight.load(Ordering::Relaxed);
        loop {
            if cur == 0 {
                return false;
            }
            match self.in_flight.compare_exchange_weak(
                cur,
                cur - 1,
                Ordering::Release,
                Ordering::Relaxed,
            ) {
                Ok(_) => return true,
                Err(actual) => cur = actual,
            }
        }
    }

    /// Acquires a borrowed zero-alloc RAII [`FramePermit`].
    #[must_use]
    #[inline]
    pub fn try_acquire(&self) -> Option<FramePermit<'_>> {
        self.try_acquire_raw().then(|| FramePermit { gate: self })
    }

    /// Acquires an owned RAII [`OwnedFramePermit`] backed by `Arc<Self>` (zero heap allocations).
    #[must_use]
    #[inline]
    pub fn try_acquire_owned(self: &Arc<Self>) -> Option<OwnedFramePermit> {
        self.try_acquire_raw().then(|| OwnedFramePermit {
            gate: Arc::clone(self),
        })
    }
}

/// Borrowed RAII permit from [`FrameBackpressureGate::try_acquire`].
#[derive(Debug)]
pub struct FramePermit<'a> {
    gate: &'a FrameBackpressureGate,
}

impl Drop for FramePermit<'_> {
    #[inline]
    fn drop(&mut self) {
        let released = self.gate.release_raw();
        debug_assert!(released, "FrameBackpressureGate::release_raw underflow");
    }
}

/// Owned RAII permit from [`FrameBackpressureGate::try_acquire_owned`].
#[derive(Debug)]
pub struct OwnedFramePermit {
    gate: Arc<FrameBackpressureGate>,
}

impl Drop for OwnedFramePermit {
    #[inline]
    fn drop(&mut self) {
        let released = self.gate.release_raw();
        debug_assert!(released, "FrameBackpressureGate::release_raw underflow");
    }
}

/// Callback invoked outside any lock when a fresh frame is published into [`LatestFrameSlot`].
pub type FrameWakeFn = Arc<dyn Fn() + Send + Sync>;

struct LatestSlotState {
    latest: Option<ExternalFrameLease>,
    waker: Option<FrameWakeFn>,
}

/// Latest-frame handoff slot with lock-free empty fast path, OS priority-inheriting [`Mutex`]
/// (zero user-space spinlocks), and zero-alloc `publish`/`take_latest`/`peek_latest`/`clear`
/// from the very first call.
///
/// Overwritten unconsumed frames are dropped strictly outside the mutex, and the optional wake
/// callback is likewise invoked outside any lock to eliminate deadlock hazards.
pub struct LatestFrameSlot {
    has_frame: AtomicBool,
    published_count: AtomicU64,
    overwritten_count: AtomicU64,
    state: Mutex<LatestSlotState>,
}

impl Default for LatestFrameSlot {
    #[inline]
    fn default() -> Self {
        Self::new()
    }
}

impl fmt::Debug for LatestFrameSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LatestFrameSlot")
            .field("has_frame", &self.has_frame.load(Ordering::Acquire))
            .field("published_count", &self.published_count())
            .field("overwritten_count", &self.overwritten_count())
            .finish()
    }
}

impl LatestFrameSlot {
    fn from_state(state: LatestSlotState) -> Self {
        let slot = Self {
            has_frame: AtomicBool::new(false),
            published_count: AtomicU64::new(0),
            overwritten_count: AtomicU64::new(0),
            state: Mutex::new(state),
        };
        // Pre-warm the OS mutex at construction so targets with lazy mutex initialization never
        // allocate on the first `publish` / `take_latest` / `peek_latest` hot-path call.
        drop(slot.lock_state());
        slot
    }

    /// Creates an empty [`LatestFrameSlot`] with no wake callback.
    #[must_use]
    pub fn new() -> Self {
        Self::from_state(LatestSlotState {
            latest: None,
            waker: None,
        })
    }

    /// Creates an empty [`LatestFrameSlot`] that invokes `waker` after each published frame.
    #[must_use]
    pub fn with_waker(waker: FrameWakeFn) -> Self {
        Self::from_state(LatestSlotState {
            latest: None,
            waker: Some(waker),
        })
    }

    #[inline]
    fn lock_state(&self) -> std::sync::MutexGuard<'_, LatestSlotState> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Swaps the optional wake callback and returns the previous one so callers holding an outer
    /// lock can drop it after releasing all locks.
    #[inline]
    pub(crate) fn swap_waker(&self, waker: Option<FrameWakeFn>) -> Option<FrameWakeFn> {
        let mut st = self.lock_state();
        std::mem::replace(&mut st.waker, waker)
    }

    /// Replaces or clears the optional wake callback.
    pub fn set_waker(&self, waker: Option<FrameWakeFn>) {
        drop(self.swap_waker(waker));
    }

    /// Publishes `lease`, immediately dropping any unconsumed previous frame outside the lock,
    /// and triggers the wake callback (if installed) outside. Zero heap allocations.
    pub fn publish(&self, lease: ExternalFrameLease) {
        let (evicted, waker) = {
            let mut st = self.lock_state();
            let prev = st.latest.replace(lease);
            self.has_frame.store(true, Ordering::Release);
            (prev, st.waker.clone())
        };
        self.published_count.fetch_add(1, Ordering::Relaxed);
        if evicted.is_some() {
            self.overwritten_count.fetch_add(1, Ordering::Relaxed);
            drop(evicted);
        }
        if let Some(wake) = waker {
            wake();
        }
    }

    /// Takes the latest published frame (leaving the slot empty). Zero heap allocations.
    #[must_use]
    pub fn take_latest(&self) -> Option<ExternalFrameLease> {
        if !self.has_frame.load(Ordering::Acquire) {
            return None;
        }
        let mut st = self.lock_state();
        let out = st.latest.take();
        self.has_frame.store(false, Ordering::Release);
        out
    }

    /// Clones (retains) the latest published frame without removing it. Zero heap allocations.
    #[must_use]
    pub fn peek_latest(&self) -> Option<ExternalFrameLease> {
        if !self.has_frame.load(Ordering::Acquire) {
            return None;
        }
        let st = self.lock_state();
        st.latest.as_ref().cloned()
    }

    /// Clears any buffered frame, dropping it outside the lock.
    pub fn clear(&self) {
        if !self.has_frame.load(Ordering::Acquire) {
            return;
        }
        let evicted = {
            let mut st = self.lock_state();
            self.has_frame.store(false, Ordering::Release);
            st.latest.take()
        };
        drop(evicted);
    }

    /// Returns `true` if a published frame is currently held in the slot.
    #[must_use]
    #[inline]
    pub fn has_frame(&self) -> bool {
        self.has_frame.load(Ordering::Acquire)
    }

    /// Returns the total number of frames published to this slot.
    #[must_use]
    #[inline]
    pub fn published_count(&self) -> u64 {
        self.published_count.load(Ordering::Relaxed)
    }

    /// Returns the number of frames overwritten before being consumed.
    #[must_use]
    #[inline]
    pub fn overwritten_count(&self) -> u64 {
        self.overwritten_count.load(Ordering::Relaxed)
    }
}
