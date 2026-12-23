//! Work clock: measures how long a piece of UI-thread work has run, so work spread over frames
//! can stop at a time budget. It is separate from the frame clock hosts pass into `tick`, which
//! stands still while a frame runs.

use std::cell::Cell;

/// Monotonic microseconds from an unspecified epoch.
pub type WorkClockFn = fn() -> u64;

thread_local! {
    static SOURCE: Cell<Option<WorkClockFn>> = const { Cell::new(None) };
}

/// Installs this thread's work clock and returns the previous one. `wasm32` hosts install their
/// `performance.now()`; native targets default to [`std::time::Instant`].
pub fn set_work_clock(source: Option<WorkClockFn>) -> Option<WorkClockFn> {
    SOURCE.replace(source)
}

/// The work clock's current reading, or `None` on `wasm32` without an installed clock.
#[inline]
pub fn work_clock_us() -> Option<u64> {
    if let Some(source) = SOURCE.get() {
        return Some(source());
    }
    #[cfg(not(target_arch = "wasm32"))]
    {
        static EPOCH: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
        let us = EPOCH.get_or_init(std::time::Instant::now).elapsed().as_micros();
        Some(u64::try_from(us).unwrap_or(u64::MAX))
    }
    #[cfg(target_arch = "wasm32")]
    {
        None
    }
}
