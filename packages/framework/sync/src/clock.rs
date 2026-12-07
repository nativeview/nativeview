//! Portable millisecond clock abstraction shared by [`crate::RoomHandle`], native hosts,
//! deterministic tests, and browser (`wasm32`) transports.

use core::sync::atomic::{AtomicU64, Ordering};

use crate::{MaybeSend, MaybeSync, Shared};

/// Wall-clock millisecond source used for HLC timestamps and presence expiration checks.
pub trait SyncClock: MaybeSend + MaybeSync {
    /// Current wall-clock time in milliseconds (Unix epoch ms recommended so HLC clock-drift
    /// checks across peers stay within room bounds).
    fn now_ms(&self) -> u64;
}

/// Deterministic atomic millisecond clock usable in unit tests, benchmarks, and `wasm32`.
#[derive(Debug, Default)]
pub struct ManualSyncClock(AtomicU64);

impl ManualSyncClock {
    /// Creates a manual clock initialized to `initial_ms`.
    #[inline]
    pub const fn new(initial_ms: u64) -> Self {
        Self(AtomicU64::new(initial_ms))
    }

    /// Sets the clock directly to `ms`.
    #[inline]
    pub fn set(&self, ms: u64) {
        self.0.store(ms, Ordering::Release);
    }

    /// Advances the clock by `delta_ms` milliseconds and returns the new timestamp.
    #[inline]
    pub fn advance(&self, delta_ms: u64) -> u64 {
        self.0
            .fetch_add(delta_ms, Ordering::AcqRel)
            .saturating_add(delta_ms)
    }

    /// Returns the current timestamp in milliseconds.
    #[inline]
    pub fn current(&self) -> u64 {
        self.0.load(Ordering::Acquire)
    }
}

impl SyncClock for ManualSyncClock {
    #[inline]
    fn now_ms(&self) -> u64 {
        self.current()
    }
}

/// Wall-clock backed by `std::time::SystemTime::UNIX_EPOCH` (available on native targets and WASI).
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemSyncClock;

#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
impl SyncClock for SystemSyncClock {
    #[inline]
    fn now_ms(&self) -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64)
    }
}

/// Returns the default platform [`SyncClock`].
#[inline]
pub fn default_sync_clock() -> Shared<dyn SyncClock> {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    {
        Shared::new(SystemSyncClock)
    }
    #[cfg(all(target_arch = "wasm32", target_os = "unknown"))]
    {
        Shared::new(ManualSyncClock::new(0))
    }
}
