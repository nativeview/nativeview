//! Shared frame clock, [`FrameTickHook`] extension point, and slot-indexed [`FrameTickRegistry`].
//!
//! - [`FrameClock`] owns wall-clock `dt_s` computation and the [`MAX_DT_S`] (100 ms) clamp so
//!   hosts and the runtime share one clamp. On `wasm32`, use [`FrameClock::step_at`] with a
//!   host-supplied monotonic timestamp (`performance.now() * 1e-3`).
//! - [`FrameTickRegistry`] tracks registered [`FrameTickHook`]s with a dense `u64` active bitmask
//!   plus an atomic [`FrameWaker`] for external wakeups: when every participant is idle, the
//!   per-frame check is one load and one branch with zero allocations and zero `Transaction` setup.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;

use nve_store::Transaction;

/// Maximum wall-clock delta forwarded to per-frame participants (100 ms).
pub const MAX_DT_S: f32 = 0.1;

/// Clamps `dt_s` to `0.0..=MAX_DT_S` (non-finite or negative values become `0.0`).
#[inline]
pub fn clamp_dt_s(dt_s: f32) -> f32 {
    if dt_s.is_finite() && dt_s >= 0.0 {
        dt_s.min(MAX_DT_S)
    } else {
        0.0
    }
}

/// Generic per-frame mutation hook run inside `nve_runtime::SurfaceRuntime::tick`.
///
/// Optional subsystems (such as `packages/modules/motion` or physics/scroll springs) plug into
/// `nve-runtime` via this trait so core stays strictly decoupled from every module. All mutations
/// go through the runtime-owned `Transaction` so every table/layout/visual change is committed
/// into a reusable `ChangeSet`, fed into `LaidOutScene::commit`, and published with accurate
/// `dirty_indices`, `NveTableView::dirty_rows`, and `frame_id`.
pub trait FrameTickHook: Send {
    /// Returns `true` when this hook has pending work after registration or a store commit.
    ///
    /// Defaults to `true` for stateless hooks. After [`Self::tick`] runs, a hook stays active for
    /// the next frame only when `tick` returns `true`; returning `false` clears its active bit
    /// until a store commit (`refresh_active`) or [`FrameWaker`] wakes it again.
    #[inline]
    fn is_active(&self) -> bool {
        true
    }

    /// Advances time by `dt_s` seconds, reading `tx.store()` and writing any mutations into `tx`.
    /// Returns `true` if a scene refresh is requested even when no store words changed. A tick
    /// that returns `true` or writes anything wakes the host for another tick; an idle hook
    /// returns `false` and writes nothing, so the host can sleep.
    fn tick(&mut self, tx: &mut Transaction<'_>, dt_s: f32) -> bool;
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
    /// (works on `wasm32-unknown-unknown` and in unit tests).
    #[inline]
    pub fn step_at(&mut self, active: bool, now_s: f64) -> Option<f32> {
        if !active {
            self.reset();
            return None;
        }
        let dt_s = self
            .last_now_s
            .replace(now_s)
            .map_or(0.0, |prev| clamp_dt_s((now_s - prev) as f32));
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
#[derive(Clone, Debug)]
pub struct FrameWaker {
    woken_mask: Arc<AtomicU64>,
}

impl FrameWaker {
    /// Marks `slot` as active for the next tick. Slots `>= 64` wake all overflow slots.
    #[inline]
    pub fn wake_slot(&self, slot: usize) {
        let bit = if slot < 64 { 1u64 << slot } else { u64::MAX };
        self.woken_mask.fetch_or(bit, Ordering::Release);
    }

    /// Marks every registered slot as active for the next tick.
    #[inline]
    pub fn wake_all(&self) {
        self.woken_mask.store(u64::MAX, Ordering::Release);
    }
}

/// Slot-indexed registry of [`FrameTickHook`] participants with an O(1) idle bitmask.
pub struct FrameTickRegistry {
    hooks: Vec<Box<dyn FrameTickHook>>,
    /// Bit `i` is set while slot `i` (`i < 64`) is scheduled to tick.
    active_mask: u64,
    /// Per-slot active flags for overflow slots (`idx >= 64`); empty unless `hooks.len() > 64`.
    overflow_active: Vec<bool>,
    /// External wakeups from [`FrameWaker`], drained on `has_active()` / `tick_active()`.
    woken_mask: Arc<AtomicU64>,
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
            active_mask: 0,
            overflow_active: Vec::new(),
            woken_mask: Arc::new(AtomicU64::new(0)),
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
            active_mask,
            overflow_active,
            woken_mask: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Returns a thread-safe [`FrameWaker`] for waking slots from outside `tick()`.
    #[inline]
    pub fn waker(&self) -> FrameWaker {
        FrameWaker {
            woken_mask: Arc::clone(&self.woken_mask),
        }
    }

    /// Registers a hook, sets its active bit if `hook.is_active()`, and returns `(slot, active)`.
    pub fn push(&mut self, hook: Box<dyn FrameTickHook>) -> (usize, bool) {
        let idx = self.hooks.len();
        let active = hook.is_active();
        self.hooks.push(hook);
        if idx < 64 {
            if active {
                self.active_mask |= 1u64 << idx;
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
            self.active_mask |= woken & valid_mask;
            if woken == u64::MAX && !self.overflow_active.is_empty() {
                self.overflow_active.fill(true);
            }
        }
    }

    /// Returns `true` if any participant is active. Costs one load and one branch when idle.
    #[inline]
    pub fn has_active(&mut self) -> bool {
        if self.woken_mask.load(Ordering::Acquire) != 0 {
            self.drain_woken();
        }
        self.active_mask != 0 || self.overflow_active.iter().any(|&a| a)
    }

    /// Refreshes the active bitmask from every registered hook's [`FrameTickHook::is_active`].
    /// Call after external store mutations that may wake a previously idle participant.
    #[inline]
    pub fn refresh_active(&mut self) {
        if self.hooks.is_empty() {
            return;
        }
        let mut mask = 0u64;
        for (idx, hook) in self.hooks.iter().enumerate() {
            let active = hook.is_active();
            if idx < 64 {
                if active {
                    mask |= 1u64 << idx;
                }
            } else {
                self.overflow_active[idx - 64] = active;
            }
        }
        self.active_mask |= mask;
    }

    /// Ticks only active participants, clearing each slot's bit once its `tick()` returns `false`.
    /// Returns `true` if any hook requested a refresh.
    pub fn tick_active(&mut self, tx: &mut Transaction<'_>, dt_s: f32) -> bool {
        if self.woken_mask.load(Ordering::Acquire) != 0 {
            self.drain_woken();
        }
        let mut requested = false;
        let mut remaining = self.active_mask;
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
        self.active_mask = next_mask;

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
    use nve_store::NodeStore;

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
    fn frame_clock_clamps_and_resets_when_idle() {
        let mut clock = FrameClock::new();
        assert_eq!(clock.step_at(false, 1.0), None);
        assert_eq!(clock.step_at(true, 1.0), Some(0.0));
        assert!((clock.step_at(true, 1.016).unwrap() - 0.016).abs() < 1e-5);
        // Large jump (> 100 ms) is clamped to MAX_DT_S.
        assert_eq!(clock.step_at(true, 5.0), Some(MAX_DT_S));
        assert_eq!(clock.step_at(false, 5.1), None);
        assert_eq!(clock.step_at(true, 5.2), Some(0.0));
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

        // Reactivate via refresh_active() after external state change.
        idle_rem.store(2, Ordering::Relaxed);
        reg.refresh_active();
        assert!(reg.has_active());
        {
            let mut tx = store.tx();
            assert!(reg.tick_active(&mut tx, 1.0 / 60.0));
            assert!(reg.has_active());
            assert!(!reg.tick_active(&mut tx, 1.0 / 60.0));
            assert!(!reg.has_active());
        }
        assert_eq!(idle_ticks.load(Ordering::Relaxed), 2);

        // Reactivate via FrameWaker.
        let waker = reg.waker();
        idle_rem.store(1, Ordering::Relaxed);
        waker.wake_slot(slot0);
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
    fn overflow_slots_have_full_dispatch_parity() {
        let mut store = NodeStore::new();
        let mut reg = FrameTickRegistry::new();
        for _ in 0..64 {
            reg.push(Box::new(CountingHook {
                remaining: Arc::new(AtomicU32::new(0)),
                ticks: Arc::new(AtomicU32::new(0)),
            }));
        }
        let ticks = Arc::new(AtomicU32::new(0));
        let (slot, active) = reg.push(Box::new(RequestOnceInactive {
            ticks: Arc::clone(&ticks),
        }));
        assert_eq!(slot, 64);
        assert!(!active);
        reg.waker().wake_slot(slot);
        assert!(reg.has_active());
        {
            let mut tx = store.tx();
            // First tick returns true even though is_active() == false; must stay scheduled.
            assert!(reg.tick_active(&mut tx, 1.0 / 60.0));
            assert!(reg.has_active());
            // Second tick returns false; clears overflow_active.
            assert!(!reg.tick_active(&mut tx, 1.0 / 60.0));
            assert!(!reg.has_active());
        }
        assert_eq!(ticks.load(Ordering::Relaxed), 2);
    }
}
