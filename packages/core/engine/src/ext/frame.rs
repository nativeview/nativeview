//! Shared frame clock and slot-indexed [`FrameTickHook`] registry.
//!
//! - [`FrameClock`] owns wall-clock `dt_s` computation and the `MAX_DT_S` (100 ms) clamp so hosts
//!   and the runtime share one clock instead of re-implementing `Instant` delta clamps.
//! - [`FrameTickRegistry`] tracks registered [`FrameTickHook`]s with a dense `u64` active bitmask:
//!   when every participant is idle (`active_mask == 0`), the per-frame check is one load and one
//!   branch with zero allocations and zero `Transaction` setup.

use std::time::Instant;

use nve_store::Transaction;

pub use crate::runtime_app::FrameTickHook;

/// Maximum wall-clock delta forwarded to per-frame participants (100 ms).
pub const MAX_DT_S: f32 = 0.1;

/// Wall-clock delta timer shared by `SurfaceRuntime` and desktop hosts (`skia-shell`).
#[derive(Debug, Default, Clone, Copy)]
pub struct FrameClock {
    last_tick: Option<Instant>,
}

impl FrameClock {
    /// Creates a stopped clock.
    #[inline]
    pub const fn new() -> Self {
        Self { last_tick: None }
    }

    /// Advances the clock when `active` is `true`, returning `Some(dt_s)` clamped to [`MAX_DT_S`]
    /// (`0.0` on the first active frame). Resets the clock and returns `None` when `active` is
    /// `false`, so display links sleep at 0% idle CPU.
    #[inline]
    pub fn step(&mut self, active: bool) -> Option<f32> {
        if !active {
            self.last_tick = None;
            return None;
        }
        let now = Instant::now();
        let dt_s = self
            .last_tick
            .replace(now)
            .map_or(0.0, |prev| now.duration_since(prev).as_secs_f32().min(MAX_DT_S));
        Some(dt_s)
    }

    /// Stops the clock so the next active frame starts with `dt_s == 0.0`.
    #[inline]
    pub fn reset(&mut self) {
        self.last_tick = None;
    }
}

/// Slot-indexed registry of [`FrameTickHook`] participants with an O(1) idle bitmask.
#[derive(Default)]
pub struct FrameTickRegistry {
    hooks: Vec<Box<dyn FrameTickHook>>,
    /// Bit `i` is set while slot `i` (for `i < 64`) may need a tick. When `hooks.len() > 64`,
    /// overflow slots are always visited when `overflow_active` is true.
    active_mask: u64,
    overflow_active: bool,
}

impl FrameTickRegistry {
    /// Creates an empty registry.
    #[inline]
    pub const fn new() -> Self {
        Self {
            hooks: Vec::new(),
            active_mask: 0,
            overflow_active: false,
        }
    }

    /// Creates a registry from an initial list of hooks.
    pub fn from_hooks(hooks: Vec<Box<dyn FrameTickHook>>) -> Self {
        let mut reg = Self::new();
        for hook in hooks {
            reg.push(hook);
        }
        reg
    }

    /// Registers a hook and sets its active bit if `hook.is_active()`.
    pub fn push(&mut self, hook: Box<dyn FrameTickHook>) {
        let idx = self.hooks.len();
        let active = hook.is_active();
        self.hooks.push(hook);
        if active {
            if idx < 64 {
                self.active_mask |= 1u64 << idx;
            } else {
                self.overflow_active = true;
            }
        }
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

    /// Returns `true` if any participant is active. Costs one load and one branch when idle.
    #[inline]
    pub fn has_active(&self) -> bool {
        self.active_mask != 0 || self.overflow_active
    }

    /// Refreshes the active bitmask from every registered hook's [`FrameTickHook::is_active`].
    /// Call after external store mutations that may wake a previously idle participant.
    #[inline]
    pub fn refresh_active(&mut self) {
        if self.hooks.is_empty() {
            return;
        }
        let mut mask = 0u64;
        let mut overflow = false;
        for (idx, hook) in self.hooks.iter().enumerate() {
            if hook.is_active() {
                if idx < 64 {
                    mask |= 1u64 << idx;
                } else {
                    overflow = true;
                }
            }
        }
        self.active_mask = mask;
        self.overflow_active = overflow;
    }

    /// Ticks only active participants, clearing each slot's bit once it returns `false` and
    /// reports `!is_active()`. Returns `true` if any hook requested a refresh.
    pub fn tick_active(&mut self, tx: &mut Transaction<'_>, dt_s: f32) -> bool {
        if !self.has_active() {
            return false;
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

        if self.overflow_active {
            let mut still_overflow = false;
            for hook in self.hooks.iter_mut().skip(64) {
                if hook.is_active() {
                    let req = hook.tick(tx, dt_s);
                    requested |= req;
                    if req || hook.is_active() {
                        still_overflow = true;
                    }
                }
            }
            self.overflow_active = still_overflow;
        }
        requested
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nve_store::NodeStore;

    struct CountingHook {
        remaining: u32,
        ticks: u32,
    }

    impl FrameTickHook for CountingHook {
        fn is_active(&self) -> bool {
            self.remaining > 0
        }

        fn tick(&mut self, _tx: &mut Transaction<'_>, _dt_s: f32) -> bool {
            self.ticks += 1;
            self.remaining = self.remaining.saturating_sub(1);
            self.remaining > 0
        }
    }

    #[test]
    fn frame_clock_clamps_and_resets_when_idle() {
        let mut clock = FrameClock::new();
        assert_eq!(clock.step(false), None);
        assert_eq!(clock.step(true), Some(0.0));
        let dt = clock.step(true).expect("second active step yields dt");
        assert!((0.0..=MAX_DT_S).contains(&dt));
        assert_eq!(clock.step(false), None);
        assert_eq!(clock.step(true), Some(0.0));
    }

    #[test]
    fn registry_skips_idle_hooks_and_clears_bits_on_settle() {
        let mut store = NodeStore::new();
        let mut reg = FrameTickRegistry::new();
        reg.push(Box::new(CountingHook {
            remaining: 0,
            ticks: 0,
        }));
        assert!(!reg.has_active());
        {
            let mut tx = store.tx();
            assert!(!reg.tick_active(&mut tx, 1.0 / 60.0));
        }

        reg.push(Box::new(CountingHook {
            remaining: 2,
            ticks: 0,
        }));
        assert!(reg.has_active());
        {
            let mut tx = store.tx();
            assert!(reg.tick_active(&mut tx, 1.0 / 60.0));
            assert!(reg.has_active());
            assert!(!reg.tick_active(&mut tx, 1.0 / 60.0));
            assert!(!reg.has_active());
        }
    }
}
