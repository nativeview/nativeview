//! Concrete millisecond clock for async resource pipelines (deterministic manual clock or
//! native monotonic [`std::time::Instant`]).

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Duration;

/// Monotonic millisecond time source used for failure backoff and scheduled wakes.
///
/// Concrete enum (not a trait) so `packages/core/resources` exposes only capability extension
/// points (`[INV:extension-point-has-consumers]`).
#[derive(Debug, Clone)]
pub enum ResourceClock {
    /// Deterministic test clock driven explicitly via [`Self::advance_ms`] (`wasm32`-clean).
    Manual(Arc<AtomicU64>),
    /// Native monotonic clock anchored to construction time.
    #[cfg(not(target_arch = "wasm32"))]
    Monotonic(std::time::Instant),
}

impl Default for ResourceClock {
    fn default() -> Self {
        Self::default_clock()
    }
}

impl ResourceClock {
    /// Creates a manual clock initialized to `initial_ms`.
    #[inline]
    pub fn manual(initial_ms: u64) -> Self {
        Self::Manual(Arc::new(AtomicU64::new(initial_ms)))
    }

    /// Creates a native monotonic clock anchored to `Instant::now()`.
    #[cfg(not(target_arch = "wasm32"))]
    #[inline]
    pub fn monotonic() -> Self {
        Self::Monotonic(std::time::Instant::now())
    }

    /// Returns the platform default clock (`Monotonic` on native targets, `Manual(0)` on `wasm32`).
    #[inline]
    pub fn default_clock() -> Self {
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self::monotonic()
        }
        #[cfg(target_arch = "wasm32")]
        {
            Self::manual(0)
        }
    }

    /// Current timestamp in milliseconds.
    #[inline]
    pub fn now_ms(&self) -> u64 {
        match self {
            Self::Manual(ms) => ms.load(Ordering::Acquire),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Monotonic(origin) => {
                u64::try_from(origin.elapsed().as_millis()).unwrap_or(u64::MAX)
            }
        }
    }

    /// Advances a [`Self::Manual`] clock by `delta_ms` using saturating arithmetic and returns the
    /// new timestamp. No-op (returns current time) on [`Self::Monotonic`].
    pub fn advance_ms(&self, delta_ms: u64) -> u64 {
        match self {
            Self::Manual(ms) => {
                let mut cur = ms.load(Ordering::Acquire);
                loop {
                    let next = cur.saturating_add(delta_ms);
                    match ms.compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire) {
                        Ok(_) => return next,
                        Err(actual) => cur = actual,
                    }
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            Self::Monotonic(_) => self.now_ms(),
        }
    }

    /// Sets a [`Self::Manual`] clock to `now_ms`. No-op on [`Self::Monotonic`].
    #[inline]
    pub fn set_ms(&self, now_ms: u64) {
        match self {
            Self::Manual(ms) => ms.store(now_ms, Ordering::Release),
            #[cfg(not(target_arch = "wasm32"))]
            Self::Monotonic(_) => {}
        }
    }

    /// Real wall-clock [`Duration`] to wait until `deadline_ms`, or `None` for manual clocks
    /// whose callers wake waiting threads explicitly upon advancing time.
    #[cfg(not(target_arch = "wasm32"))]
    #[inline]
    pub fn real_time_until_ms(&self, deadline_ms: u64) -> Option<Duration> {
        match self {
            Self::Manual(_) => None,
            Self::Monotonic(_) => Some(Duration::from_millis(
                deadline_ms.saturating_sub(self.now_ms()),
            )),
        }
    }
}
