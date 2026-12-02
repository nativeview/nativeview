//! Monotonic time source of the failed-decode backoff and of the wake that retries it.
//! Injectable ([`ImageCache::set_clock`]) so tests advance time explicitly instead of sleeping.
//!
//! [`ImageCache::set_clock`]: super::ImageCache::set_clock

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Callback a clock runs whenever its time jumps (see [`ImageCacheClock::on_advance`]).
pub type ClockListener = Arc<dyn Fn() + Send + Sync>;

pub(crate) trait ImageCacheClock: Send + Sync + std::fmt::Debug {
    /// Monotonic time since an arbitrary fixed origin.
    fn now(&self) -> Duration;

    /// Real time to sleep before [`Self::now`] can reach `deadline`; `None` when time moves only
    /// by explicit advances, which then notify the [`Self::on_advance`] listeners.
    fn real_time_until(&self, deadline: Duration) -> Option<Duration> {
        Some(deadline.saturating_sub(self.now()))
    }

    /// Registers `listener` to run after every explicit advance (real clocks never advance).
    #[allow(dead_code)]
    fn on_advance(&self, _listener: ClockListener) {}
}

/// The default clock: [`Instant`] elapsed since construction.
#[derive(Debug)]
pub struct MonotonicClock {
    origin: Instant,
}

impl Default for MonotonicClock {
    fn default() -> Self {
        Self { origin: Instant::now() }
    }
}

impl ImageCacheClock for MonotonicClock {
    #[inline]
    fn now(&self) -> Duration {
        self.origin.elapsed()
    }
}

/// A clock that moves only when [`ManualClock::advance`] is called (deterministic tests).
#[derive(Default)]
pub struct ManualClock {
    nanos: AtomicU64,
    listeners: Mutex<Vec<ClockListener>>,
}

impl std::fmt::Debug for ManualClock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ManualClock").field("now", &self.now()).finish()
    }
}

impl ManualClock {
    /// Moves time forward by `by`, then runs every listener (outside the clock's own lock).
    pub fn advance(&self, by: Duration) {
        let by = u64::try_from(by.as_nanos()).unwrap_or(u64::MAX);
        let mut cur = self.nanos.load(Ordering::Acquire);
        loop {
            match self.nanos.compare_exchange_weak(
                cur,
                cur.saturating_add(by),
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => break,
                Err(next) => cur = next,
            }
        }
        let listeners = self.listeners.lock().unwrap_or_else(|e| e.into_inner()).clone();
        for listener in listeners {
            listener();
        }
    }
}

impl ImageCacheClock for ManualClock {
    #[inline]
    fn now(&self) -> Duration {
        Duration::from_nanos(self.nanos.load(Ordering::Acquire))
    }

    fn real_time_until(&self, _deadline: Duration) -> Option<Duration> {
        None
    }

    fn on_advance(&self, listener: ClockListener) {
        self.listeners.lock().unwrap_or_else(|e| e.into_inner()).push(listener);
    }
}
