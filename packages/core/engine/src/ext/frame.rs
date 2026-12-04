//! Shared frame clock, [`FrameWaker`], and slot-indexed [`FrameTickRegistry`].
//!
//! - [`FrameClock`] owns wall-clock `dt_s` computation and the [`MAX_DT_S`] (100 ms) clamp so
//!   hosts and the runtime share one clamp. On `wasm32`, use [`FrameClock::step_at`] with a
//!   host-supplied monotonic timestamp (`performance.now() * 1e-3`).
//! - [`FrameTickRegistry`] tracks registered [`FrameTickHook`]s with a dense `u64` active bitmask
//!   plus an atomic [`FrameWaker`] for external wakeups: when every participant is idle, the
//!   per-frame check is one load and one branch with zero allocations and zero `Transaction` setup.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use nativeview_store::Transaction;

pub use crate::runtime_app::FrameTickHook;

/// Maximum wall-clock delta forwarded to per-frame participants (100 ms).
pub const MAX_DT_S: f32 = 0.1;

/// Clamps `dt_s` to `0.0..=MAX_DT_S` (non-finite or negative values become `0.0`).
#[inline]
pub fn clamp_dt_s(dt_s: f32) -> f32 {
    if dt_s.is_finite() && dt_s > 0.0 {
        dt_s.min(MAX_DT_S)
    } else {
        0.0
    }
}

/// Wall-clock delta timer shared by `SurfaceRuntime` and desktop hosts (`skia-shell`).
#[derive(Debug, Default, Clone, Copy)]
pub struct FrameClock {
    #[cfg(not(target_arch = "wasm32"))]
    last_tick: Option<Instant>,
    last_now_s: Option<f64>,
}

impl FrameClock {
    /// Creates a stopped clock.
    #[inline]
    pub const fn new() -> Self {
        Self {
            #[cfg(not(target_arch = "wasm32"))]
            last_tick: None,
            last_now_s: None,
        }
    }

    /// Advances the clock using `Instant::now()` when `active` is `true`, returning `Some(dt_s)`
    /// clamped to [`MAX_DT_S`] (`0.0` on the first active frame). Resets and returns `None` when
    /// `active` is `false`.
    #[cfg(not(target_arch = "wasm32"))]
    #[inline]
    pub fn step(&mut self, active: bool) -> Option<f32> {
        if !active {
            self.reset();
            return None;
        }
        let now = Instant::now();
        let dt_s = self
            .last_tick
            .replace(now)
            .map_or(0.0, |prev| now.duration_since(prev).as_secs_f32().min(MAX_DT_S));
        Some(dt_s)
    }

    /// Deterministic/portable version of [`Self::step`] taking a monotonic timestamp in seconds
    /// (works on `wasm32-unknown-unknown` and in unit tests). Non-finite timestamps are ignored
    /// without corrupting the stored baseline.
    #[inline]
    pub fn step_at(&mut self, active: bool, now_s: f64) -> Option<f32> {
        if !active {
            self.reset();
            return None;
        }
        if !now_s.is_finite() {
            return Some(0.0);
        }
        let dt_s = self
            .last_now_s
            .replace(now_s)
            .map_or(0.0, |prev| (now_s - prev).clamp(0.0, f64::from(MAX_DT_S)) as f32);
        Some(dt_s)
    }

    /// Stops the clock so the next active frame starts with `dt_s == 0.0`.
    #[inline]
    pub fn reset(&mut self) {
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.last_tick = None;
        }
        self.last_now_s = None;
    }
}

/// Thread-safe handle to wake one or all slots of a [`FrameTickRegistry`] from outside `tick()`.
#[derive(Clone)]
pub struct FrameWaker {
    woken_mask: Arc<AtomicU64>,
    woken_overflow: Arc<AtomicBool>,
    on_wake: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl std::fmt::Debug for FrameWaker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FrameWaker")
            .field("woken_mask", &self.woken_mask.load(Ordering::Relaxed))
            .field("woken_overflow", &self.woken_overflow.load(Ordering::Relaxed))
            .finish()
    }
}

impl FrameWaker {
    /// Attaches a host wake callback (e.g. `WakeBridge::trigger`) invoked on every wake.
    pub fn with_on_wake(mut self, cb: Arc<dyn Fn() + Send + Sync>) -> Self {
        self.on_wake = Some(cb);
        self
    }

    /// Marks `slot` as active for the next tick. Slots `>= 64` wake overflow slots only.
    #[inline]
    pub fn wake_slot(&self, slot: usize) {
        if slot < 64 {
            self.woken_mask.fetch_or(1u64 << slot, Ordering::Release);
        } else {
            self.woken_overflow.store(true, Ordering::Release);
        }
        if let Some(cb) = &self.on_wake {
            cb();
        }
    }

    /// Marks every registered slot (both `< 64` and overflow) as active for the next tick.
    #[inline]
    pub fn wake_all(&self) {
        self.woken_mask.store(u64::MAX, Ordering::Release);
        self.woken_overflow.store(true, Ordering::Release);
        if let Some(cb) = &self.on_wake {
            cb();
        }
    }
}

#[repr(transparent)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct FrameTickMask(u64);

/// Slot-indexed registry of [`FrameTickHook`] participants with an O(1) idle bitmask.
pub struct FrameTickRegistry {
    hooks: Vec<Box<dyn FrameTickHook>>,
    /// Bit `i` is set while slot `i` (`i < 64`) is scheduled to tick.
    active_mask: FrameTickMask,
    /// Per-slot active flags for overflow slots (`idx >= 64`); empty unless `hooks.len() > 64`.
    overflow_active: Vec<bool>,
    /// External wakeups for slots `0..64` from [`FrameWaker`].
    woken_mask: Arc<AtomicU64>,
    /// External wakeups for overflow slots `>= 64` from [`FrameWaker`].
    woken_overflow: Arc<AtomicBool>,
}

impl Default for FrameTickRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl FrameTickRegistry {
    /// Creates an empty registry.
    #[inline]
    pub fn new() -> Self {
        Self {
            hooks: Vec::new(),
            active_mask: FrameTickMask(0),
            overflow_active: Vec::new(),
            woken_mask: Arc::new(AtomicU64::new(0)),
            woken_overflow: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Creates a registry reusing the caller-owned `hooks` `Vec` without reallocating.
    pub fn from_hooks(hooks: Vec<Box<dyn FrameTickHook>>) -> Self {
        let mut active_mask = 0u64;
        let mut overflow_active = if hooks.len() > 64 {
            vec![false; hooks.len() - 64]
        } else {
            Vec::new()
        };
        for (idx, hook) in hooks.iter().enumerate() {
            if hook.is_active() {
                if idx < 64 {
                    active_mask |= 1u64 << idx;
                } else {
                    overflow_active[idx - 64] = true;
                }
            }
        }
        Self {
            hooks,
            active_mask: FrameTickMask(active_mask),
            overflow_active,
            woken_mask: Arc::new(AtomicU64::new(0)),
            woken_overflow: Arc::new(AtomicBool::new(false)),
        }
    }

    /// Returns a thread-safe [`FrameWaker`] for waking slots from outside `tick()`.
    #[inline]
    pub fn waker(&self) -> FrameWaker {
        FrameWaker {
            woken_mask: Arc::clone(&self.woken_mask),
            woken_overflow: Arc::clone(&self.woken_overflow),
            on_wake: None,
        }
    }

    /// Registers a hook, sets its active bit if `hook.is_active()`, and returns `(slot, active)`.
    pub fn push(&mut self, hook: Box<dyn FrameTickHook>) -> (usize, bool) {
        let idx = self.hooks.len();
        let active = hook.is_active();
        self.hooks.push(hook);
        if idx < 64 {
            if active {
                self.active_mask.0 |= 1u64 << idx;
            }
        } else {
            self.overflow_active.push(active);
        }
        (idx, active)
    }

    /// Number of registered hooks.
    #[inline]
    pub fn len(&self) -> usize {
        self.hooks.len()
    }

    /// Returns `true` when no hooks are registered.
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.hooks.is_empty()
    }

    #[inline]
    fn drain_woken(&mut self) {
        let woken = self.woken_mask.swap(0, Ordering::AcqRel);
        if woken != 0 {
            let valid_mask = if self.hooks.len() >= 64 {
                u64::MAX
            } else if self.hooks.is_empty() {
                0
            } else {
                (1u64 << self.hooks.len()) - 1
            };
            self.active_mask.0 |= woken & valid_mask;
        }
        if self.woken_overflow.swap(false, Ordering::AcqRel) && !self.overflow_active.is_empty() {
            self.overflow_active.fill(true);
        }
    }

    /// Returns `true` if a [`FrameWaker`] woke a slot since the last drain.
    #[inline]
    pub fn has_pending_wakes(&self) -> bool {
        self.woken_mask.load(Ordering::Acquire) != 0
            || self.woken_overflow.load(Ordering::Acquire)
    }

    /// Returns `true` if any participant is active. Costs one load and one branch when idle.
    #[inline]
    pub fn has_active(&mut self) -> bool {
        if self.has_pending_wakes() {
            self.drain_woken();
        }
        self.active_mask.0 != 0 || self.overflow_active.iter().any(|&a| a)
    }

    /// Refreshes the active bitmask from every registered hook's [`FrameTickHook::is_active`]
    /// (sticky OR so previously woken slots stay active) and returns whether any slot is active.
    #[inline]
    pub fn refresh_active(&mut self) -> bool {
        if self.hooks.is_empty() {
            return false;
        }
        let mut mask = 0u64;
        for (idx, hook) in self.hooks.iter().enumerate() {
            let active = hook.is_active();
            if idx < 64 {
                if active {
                    mask |= 1u64 << idx;
                }
            } else {
                self.overflow_active[idx - 64] |= active;
            }
        }
        self.active_mask.0 |= mask;
        self.active_mask.0 != 0 || self.overflow_active.iter().any(|&a| a)
    }

    /// Ticks only active participants, keeping each slot active while `tick()` returns `true` OR
    /// `hook.is_active()` returns `true`. Returns `true` if any hook requested a refresh.
    pub fn tick_active(&mut self, tx: &mut Transaction<'_>, dt_s: f32) -> bool {
        if self.woken_mask.load(Ordering::Acquire) != 0
            || self.woken_overflow.load(Ordering::Acquire)
        {
            self.drain_woken();
        }
        let mut requested = false;
        let mut remaining = self.active_mask.0;
        let mut next_mask = 0u64;
        while remaining != 0 {
            let idx = remaining.trailing_zeros() as usize;
            remaining &= remaining - 1;
            let hook = &mut self.hooks[idx];
            let req = hook.tick(tx, dt_s);
            requested |= req;
            if req || hook.is_active() {
                next_mask |= 1u64 << idx;
            }
        }
        self.active_mask.0 = next_mask;

        for (offset, active) in self.overflow_active.iter_mut().enumerate() {
            if *active {
                let hook = &mut self.hooks[64 + offset];
                let req = hook.tick(tx, dt_s);
                requested |= req;
                *active = req || hook.is_active();
            }
        }
        requested
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::Arc;

    use super::*;
    use nativeview_store::NodeStore;

    struct CountingHook {
        remaining: Arc<AtomicU32>,
        ticks: Arc<AtomicU32>,
    }

    impl FrameTickHook for CountingHook {
        fn is_active(&self) -> bool {
            self.remaining.load(Ordering::Relaxed) > 0
        }

        fn tick(&mut self, _tx: &mut Transaction<'_>, _dt_s: f32) -> bool {
            self.ticks.fetch_add(1, Ordering::Relaxed);
            let cur = self.remaining.load(Ordering::Relaxed);
            if cur > 0 {
                self.remaining.store(cur - 1, Ordering::Relaxed);
            }
            self.remaining.load(Ordering::Relaxed) > 0
        }
    }

    struct OneShotStateful {
        active: bool,
        ticks: Arc<AtomicU32>,
    }

    impl FrameTickHook for OneShotStateful {
        fn is_active(&self) -> bool {
            self.active
        }

        fn tick(&mut self, _tx: &mut Transaction<'_>, _dt_s: f32) -> bool {
            self.ticks.fetch_add(1, Ordering::Relaxed);
            self.active = false;
            false
        }
    }

    struct RequestOnceInactive {
        ticks: Arc<AtomicU32>,
    }

    impl FrameTickHook for RequestOnceInactive {
        fn is_active(&self) -> bool {
            false
        }

        fn tick(&mut self, _tx: &mut Transaction<'_>, _dt_s: f32) -> bool {
            let n = self.ticks.fetch_add(1, Ordering::Relaxed);
            n == 0
        }
    }

    #[test]
    fn clamp_dt_s_handles_edge_cases() {
        assert_eq!(clamp_dt_s(f32::NAN), 0.0);
        assert_eq!(clamp_dt_s(f32::INFINITY), 0.0);
        assert_eq!(clamp_dt_s(f32::NEG_INFINITY), 0.0);
        assert_eq!(clamp_dt_s(-0.0), 0.0);
        assert_eq!(clamp_dt_s(-1.0), 0.0);
        assert_eq!(clamp_dt_s(0.016), 0.016);
        assert_eq!(clamp_dt_s(1.5), MAX_DT_S);
    }

    #[test]
    fn frame_clock_clamps_and_handles_non_finite() {
        let mut clock = FrameClock::new();
        assert_eq!(clock.step_at(false, 1.0), None);
        assert_eq!(clock.step_at(true, 1.0), Some(0.0));
        // Non-finite timestamp does not corrupt baseline.
        assert_eq!(clock.step_at(true, f64::NAN), Some(0.0));
        assert!((clock.step_at(true, 1.016).unwrap() - 0.016).abs() < 1e-5);
        // Huge f64 delta clamps cleanly to MAX_DT_S.
        assert_eq!(clock.step_at(true, 1e300), Some(MAX_DT_S));
        assert_eq!(clock.step_at(false, 5.1), None);
        assert_eq!(clock.step_at(true, 5.2), Some(0.0));

        #[cfg(not(target_arch = "wasm32"))]
        {
            assert_eq!(clock.step(false), None);
            assert_eq!(clock.step(true), Some(0.0));
            let dt = clock.step(true).unwrap();
            assert!((0.0..=MAX_DT_S).contains(&dt));
        }
    }

    #[test]
    fn registry_skips_idle_hooks_and_reactives_via_refresh_and_waker() {
        let mut store = NodeStore::new();
        let mut reg = FrameTickRegistry::new();
        let idle_rem = Arc::new(AtomicU32::new(0));
        let idle_ticks = Arc::new(AtomicU32::new(0));
        let (slot0, active0) = reg.push(Box::new(CountingHook {
            remaining: Arc::clone(&idle_rem),
            ticks: Arc::clone(&idle_ticks),
        }));
        assert_eq!(slot0, 0);
        assert!(!active0);
        assert!(!reg.has_active());
        {
            let mut tx = store.tx();
            assert!(!reg.tick_active(&mut tx, 1.0 / 60.0));
        }
        assert_eq!(idle_ticks.load(Ordering::Relaxed), 0, "idle hook must be skipped");

        idle_rem.store(2, Ordering::Relaxed);
        assert!(reg.refresh_active());
        assert!(reg.has_active());
        {
            let mut tx = store.tx();
            assert!(reg.tick_active(&mut tx, 1.0 / 60.0));
            assert!(reg.has_active());
            assert!(!reg.tick_active(&mut tx, 1.0 / 60.0));
            assert!(!reg.has_active());
        }
        assert_eq!(idle_ticks.load(Ordering::Relaxed), 2);

        let woke_count = Arc::new(AtomicU32::new(0));
        let woke_cb = Arc::clone(&woke_count);
        let waker = reg.waker().with_on_wake(Arc::new(move || {
            woke_cb.fetch_add(1, Ordering::Relaxed);
        }));
        idle_rem.store(1, Ordering::Relaxed);
        waker.wake_slot(slot0);
        assert_eq!(woke_count.load(Ordering::Relaxed), 1);
        assert!(reg.has_active());
        {
            let mut tx = store.tx();
            assert!(!reg.tick_active(&mut tx, 1.0 / 60.0));
        }
        assert_eq!(idle_ticks.load(Ordering::Relaxed), 3);
        assert!(!reg.has_active());
    }

    #[test]
    fn stateful_hook_goes_idle_when_tick_returns_false_and_is_inactive() {
        let mut store = NodeStore::new();
        let ticks = Arc::new(AtomicU32::new(0));
        let mut reg = FrameTickRegistry::from_hooks(vec![Box::new(OneShotStateful {
            active: true,
            ticks: Arc::clone(&ticks),
        })]);
        assert!(reg.has_active());
        {
            let mut tx = store.tx();
            assert!(!reg.tick_active(&mut tx, 1.0 / 60.0));
        }
        assert!(!reg.has_active(), "settling must clear the active bit");
        assert_eq!(ticks.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn overflow_slots_have_full_dispatch_and_sticky_refresh_parity() {
        let mut store = NodeStore::new();
        let mut reg = FrameTickRegistry::new();
        let low_ticks = Arc::new(AtomicU32::new(0));
        for _ in 0..64 {
            reg.push(Box::new(CountingHook {
                remaining: Arc::new(AtomicU32::new(0)),
                ticks: Arc::clone(&low_ticks),
            }));
        }
        let ticks = Arc::new(AtomicU32::new(0));
        let (slot, active) = reg.push(Box::new(RequestOnceInactive {
            ticks: Arc::clone(&ticks),
        }));
        assert_eq!(slot, 64);
        assert!(!active);
        // Waking overflow slot does NOT wake low slots 0..64.
        reg.waker().wake_slot(slot);
        assert!(reg.has_active());
        // Sticky refresh_active() must not clear the woken overflow slot.
        assert!(reg.refresh_active());
        {
            let mut tx = store.tx();
            assert!(reg.tick_active(&mut tx, 1.0 / 60.0));
            assert!(reg.has_active());
            assert!(!reg.tick_active(&mut tx, 1.0 / 60.0));
            assert!(!reg.has_active());
        }
        assert_eq!(ticks.load(Ordering::Relaxed), 2);
        assert_eq!(low_ticks.load(Ordering::Relaxed), 0, "overflow wake must not wake low slots");
    }
}
