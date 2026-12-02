//! Non-blocking [`FrameBackpressureGate`] and zero-alloc [`LatestFrameSlot`].

use std::cell::UnsafeCell;
use std::fmt;
use std::hint::spin_loop;
use std::ops::{Deref, DerefMut};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;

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

    #[must_use]
    #[inline]
    pub const fn max_in_flight(&self) -> u32 {
        self.max_in_flight
    }

    #[must_use]
    #[inline]
    pub fn in_flight(&self) -> u32 {
        self.in_flight.load(Ordering::Acquire)
    }

    #[must_use]
    #[inline]
    pub fn dropped_frames(&self) -> u64 {
        self.dropped_frames.load(Ordering::Relaxed)
    }

    /// Attempts to reserve an in-flight slot; increments `dropped_frames` on saturation.
    #[inline]
    pub fn try_acquire_raw(&self) -> bool {
        let mut cur = self.in_flight.load(Ordering::Acquire);
        loop {
            if cur >= self.max_in_flight {
                self.dropped_frames.fetch_add(1, Ordering::Relaxed);
                return false;
            }
            match self.in_flight.compare_exchange_weak(
                cur,
                cur + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return true,
                Err(actual) => cur = actual,
            }
        }
    }

    /// Releases one previously acquired raw slot.
    #[inline]
    pub fn release_raw(&self) {
        let prev = self.in_flight.fetch_sub(1, Ordering::AcqRel);
        debug_assert!(prev > 0, "FrameBackpressureGate::release_raw underflow");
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
        self.gate.release_raw();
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
        self.gate.release_raw();
    }
}

/// Callback invoked outside any lock when a fresh frame is published into [`LatestFrameSlot`].
pub type FrameWakeFn = Arc<dyn Fn() + Send + Sync>;

struct LatestSlotState {
    latest: Option<ExternalFrameLease>,
    waker: Option<FrameWakeFn>,
}

struct SlotGuard<'a> {
    slot: &'a LatestFrameSlot,
}

impl Deref for SlotGuard<'_> {
    type Target = LatestSlotState;

    #[inline]
    fn deref(&self) -> &Self::Target {
        // SAFETY: `SlotGuard` holds exclusive acquisition of `self.slot.locked`.
        unsafe { &*self.slot.state.get() }
    }
}

impl DerefMut for SlotGuard<'_> {
    #[inline]
    fn deref_mut(&mut self) -> &mut Self::Target {
        // SAFETY: `SlotGuard` holds exclusive acquisition of `self.slot.locked`.
        unsafe { &mut *self.slot.state.get() }
    }
}

impl Drop for SlotGuard<'_> {
    #[inline]
    fn drop(&mut self) {
        self.slot.locked.store(false, Ordering::Release);
    }
}

/// Latest-frame handoff slot with lock-free empty fast path and zero-alloc `publish`/`take`/`peek`
/// from the very first call (zero lazy OS mutex heap allocation on macOS/iOS).
///
/// Overwritten unconsumed frames are dropped strictly outside the critical section, and the
/// optional wake callback is likewise invoked outside any lock to eliminate deadlock hazards.
pub struct LatestFrameSlot {
    locked: AtomicBool,
    has_frame: AtomicBool,
    published_count: AtomicU64,
    overwritten_count: AtomicU64,
    state: UnsafeCell<LatestSlotState>,
}

// SAFETY: `LatestFrameSlot` owns `Send` values (`ExternalFrameLease`, `FrameWakeFn`) and
// serializes all accesses to `state` via acquire/release `locked` flag.
unsafe impl Send for LatestFrameSlot {}
// SAFETY: concurrent shared references synchronize all reads/writes to `state` via `locked`.
unsafe impl Sync for LatestFrameSlot {}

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
    #[must_use]
    pub const fn new() -> Self {
        Self {
            locked: AtomicBool::new(false),
            has_frame: AtomicBool::new(false),
            published_count: AtomicU64::new(0),
            overwritten_count: AtomicU64::new(0),
            state: UnsafeCell::new(LatestSlotState {
                latest: None,
                waker: None,
            }),
        }
    }

    #[must_use]
    pub fn with_waker(waker: FrameWakeFn) -> Self {
        Self {
            locked: AtomicBool::new(false),
            has_frame: AtomicBool::new(false),
            published_count: AtomicU64::new(0),
            overwritten_count: AtomicU64::new(0),
            state: UnsafeCell::new(LatestSlotState {
                latest: None,
                waker: Some(waker),
            }),
        }
    }

    #[inline]
    fn acquire(&self) -> SlotGuard<'_> {
        let mut spins = 0u32;
        while self
            .locked
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            while self.locked.load(Ordering::Relaxed) {
                if spins < 16 {
                    spin_loop();
                    spins += 1;
                } else {
                    std::thread::yield_now();
                }
            }
        }
        SlotGuard { slot: self }
    }

    /// Replaces or clears the optional wake callback.
    pub fn set_waker(&self, waker: Option<FrameWakeFn>) {
        let prev = {
            let mut st = self.acquire();
            std::mem::replace(&mut st.waker, waker)
        };
        drop(prev);
    }

    /// Publishes `lease`, immediately dropping any unconsumed previous frame outside the critical
    /// section, and triggers the wake callback (if installed) outside. Zero heap allocations.
    pub fn publish(&self, lease: ExternalFrameLease) {
        let (evicted, waker) = {
            let mut st = self.acquire();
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
        let mut st = self.acquire();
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
        let st = self.acquire();
        st.latest.as_ref().cloned()
    }

    /// Clears any buffered frame, dropping it outside the critical section.
    pub fn clear(&self) {
        if !self.has_frame.load(Ordering::Acquire) {
            return;
        }
        let evicted = {
            let mut st = self.acquire();
            self.has_frame.store(false, Ordering::Release);
            st.latest.take()
        };
        drop(evicted);
    }

    #[must_use]
    #[inline]
    pub fn has_frame(&self) -> bool {
        self.has_frame.load(Ordering::Acquire)
    }

    #[must_use]
    #[inline]
    pub fn published_count(&self) -> u64 {
        self.published_count.load(Ordering::Relaxed)
    }

    #[must_use]
    #[inline]
    pub fn overwritten_count(&self) -> u64 {
        self.overwritten_count.load(Ordering::Relaxed)
    }
}
