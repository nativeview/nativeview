//! Process-wide Wasmtime epoch watchdog (`nv-wasmtime-epoch`) and zero-allocation call guard.
//!
//! The background thread parks completely on a [`Condvar`] whenever zero Wasmtime calls are in
//! flight, guaranteeing zero idle CPU usage and zero wakeups while idle. When at least one call
//! is active, it increments every registered [`wasmtime::Engine`] epoch every [`EPOCH_TICK_MS`] ms.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::Duration;

use wasmtime::{Engine, Store};

use crate::error::GuestLoadError;

/// Granularity of the Wasmtime epoch watchdog ticker in milliseconds.
pub(crate) const EPOCH_TICK_MS: u64 = 10;

/// Number of consecutive idle ticks before the watchdog parks on its [`Condvar`].
/// Keeps active 60/120 Hz frames completely lock-free and syscall-free while still
/// dropping to 0% CPU after ~20 ms of inactivity.
const IDLE_GRACE_TICKS: u32 = 2;

pub(crate) struct EpochWatchdog {
    active_calls: AtomicUsize,
    parked: AtomicBool,
    epoch_counter: AtomicU64,
    wake_lock: Mutex<bool>,
    wake_cv: Condvar,
}

impl EpochWatchdog {
    pub(crate) fn ensure_started(
        engines: &'static [&'static Engine],
    ) -> Result<&'static Self, GuestLoadError> {
        static WATCHDOG: OnceLock<Result<EpochWatchdog, String>> = OnceLock::new();
        let res = WATCHDOG.get_or_init(|| {
            let watchdog = Self {
                active_calls: AtomicUsize::new(0),
                parked: AtomicBool::new(false),
                epoch_counter: AtomicU64::new(0),
                wake_lock: Mutex::new(false),
                wake_cv: Condvar::new(),
            };
            std::thread::Builder::new()
                .name("nv-wasmtime-epoch".into())
                .spawn(move || watchdog_loop(engines))
                .map_err(|e| format!("failed to spawn nv-wasmtime-epoch watchdog thread: {e}"))?;
            Ok(watchdog)
        });
        match res {
            Ok(watchdog) => Ok(watchdog),
            Err(msg) => Err(GuestLoadError::Instantiate(msg.clone())),
        }
    }

    #[inline]
    fn current_epoch(&self) -> u64 {
        self.epoch_counter.load(Ordering::Relaxed)
    }
}

fn watchdog_loop(engines: &'static [&'static Engine]) {
    let Ok(watchdog) = EpochWatchdog::ensure_started(engines) else {
        return;
    };
    let tick = Duration::from_millis(EPOCH_TICK_MS);
    let mut idle_ticks: u32 = 0;
    loop {
        if watchdog.active_calls.load(Ordering::Acquire) == 0 {
            idle_ticks = idle_ticks.saturating_add(1);
            if idle_ticks >= IDLE_GRACE_TICKS {
                let mut awake = watchdog.wake_lock.lock().unwrap_or_else(|e| e.into_inner());
                watchdog.parked.store(true, Ordering::SeqCst);
                while watchdog.active_calls.load(Ordering::SeqCst) == 0 {
                    *awake = false;
                    awake = watchdog
                        .wake_cv
                        .wait(awake)
                        .unwrap_or_else(|e| e.into_inner());
                }
                watchdog.parked.store(false, Ordering::Release);
                idle_ticks = 0;
            }
        } else {
            idle_ticks = 0;
        }
        std::thread::sleep(tick);
        if watchdog.active_calls.load(Ordering::Acquire) > 0 {
            for engine in engines {
                engine.increment_epoch();
            }
            watchdog.epoch_counter.fetch_add(1, Ordering::Relaxed);
        }
    }
}

/// Zero-allocation RAII guard that activates the epoch watchdog for one Wasmtime guest call and
/// tracks elapsed ticks for telemetry.
pub(crate) struct EpochCallGuard {
    watchdog: &'static EpochWatchdog,
    start_epoch: u64,
}

impl EpochCallGuard {
    /// Arms `store`'s epoch deadline to `deadline_ticks` beyond the current epoch and wakes the
    /// background ticker only if it has parked.
    #[inline]
    pub(crate) fn enter<T>(
        watchdog: &'static EpochWatchdog,
        store: &mut Store<T>,
        deadline_ticks: u64,
    ) -> Self {
        watchdog.active_calls.fetch_add(1, Ordering::SeqCst);
        if watchdog.parked.load(Ordering::SeqCst) {
            let mut awake = watchdog.wake_lock.lock().unwrap_or_else(|e| e.into_inner());
            *awake = true;
            watchdog.wake_cv.notify_one();
        }
        store.set_epoch_deadline(deadline_ticks.max(2));
        Self {
            watchdog,
            start_epoch: watchdog.current_epoch(),
        }
    }

    /// Number of epoch ticks elapsed since [`Self::enter`].
    #[inline]
    pub(crate) fn elapsed_ticks(&self) -> u64 {
        self.watchdog
            .current_epoch()
            .saturating_sub(self.start_epoch)
    }
}

impl Drop for EpochCallGuard {
    #[inline]
    fn drop(&mut self) {
        self.watchdog.active_calls.fetch_sub(1, Ordering::AcqRel);
    }
}
