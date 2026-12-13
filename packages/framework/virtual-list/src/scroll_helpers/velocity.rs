//! Velocity-adaptive directional overscan and lazy-loading prefetch range calculation.

use core::ops::Range;

use crate::px::{PX16_SCALE, Px16, Px16Sum};

/// Detected scroll travel direction.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TravelDirection {
    /// Speed below idle deadzone.
    #[default]
    Idle,
    /// Scrolling toward higher indices (positive offset delta).
    Forward,
    /// Scrolling toward index `0` (negative offset delta).
    Backward,
}

/// Configuration for velocity-adaptive directional overscan.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverscanConfig {
    /// Symmetric overscan at rest (`px16`, default `160 px`).
    pub base_px16: Px16,
    /// Trailing-side overscan during active movement (`px16`, default `80 px`).
    pub trailing_px16: Px16,
    /// Maximum draw-ahead overscan in travel direction (`px16`, default `1200 px`).
    pub max_leading_px16: Px16,
    /// Lookahead horizon in seconds multiplied by `|velocity|` (default `0.25 s`).
    pub lookahead_secs: f32,
}

impl Default for OverscanConfig {
    fn default() -> Self {
        Self {
            base_px16: Px16::from_px_u32(320),
            trailing_px16: Px16::from_px_u32(120),
            max_leading_px16: Px16::from_px_u32(2_400),
            lookahead_secs: 0.25,
        }
    }
}

/// Configuration for velocity-biased lazy-loading prefetch ranges (`on_range_needed`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PrefetchConfig {
    /// Symmetric prefetch item count at rest (default `8`).
    pub base_items: usize,
    /// Trailing-side item count during active movement (default `4`).
    pub trailing_items: usize,
    /// Maximum leading-side item count at high fling speed (default `48`).
    pub max_leading_items: usize,
    /// Velocity (`px/s`) at which `max_leading_items` is reached (default `3000.0 px/s`).
    pub max_velocity_px_per_sec: f32,
}

impl Default for PrefetchConfig {
    fn default() -> Self {
        Self {
            base_items: 8,
            trailing_items: 4,
            max_leading_items: 48,
            max_velocity_px_per_sec: 3_000.0,
        }
    }
}

const VELOCITY_SAMPLES: usize = 4;
const IDLE_SPEED_THRESHOLD_PX_S: f32 = 25.0;
/// Assumed single-frame interval (ms) for estimating frame-1 onset velocity on the first
/// scroll event after rest so directional overscan ramps immediately instead of waiting a frame.
const ONSET_FRAME_MS: f64 = 16.0;

#[derive(Clone, Copy, Debug, Default)]
struct ScrollSample {
    offset_px16: Px16Sum,
    time_ms: u64,
}

/// Fixed-size ring-buffer scroll velocity tracker computing directional overscan and lazy
/// prefetch ranges with zero heap allocations.
#[derive(Clone, Copy, Debug, Default)]
pub struct VelocityTracker {
    samples: [ScrollSample; VELOCITY_SAMPLES],
    len: u8,
    head: u8,
    velocity_px_per_sec: f32,
    last_offset_px16: Option<Px16Sum>,
}

impl VelocityTracker {
    /// Creates an empty tracker at rest.
    pub const fn new() -> Self {
        Self {
            samples: [ScrollSample {
                offset_px16: Px16Sum::ZERO,
                time_ms: 0,
            }; VELOCITY_SAMPLES],
            len: 0,
            head: 0,
            velocity_px_per_sec: 0.0,
            last_offset_px16: None,
        }
    }

    /// Seeds the resting scroll offset without changing velocity, allowing the first scroll event
    /// of a new flick to compute frame-1 directional velocity immediately.
    #[inline]
    pub fn seed_offset(&mut self, offset_px16: Px16Sum) {
        self.last_offset_px16 = Some(offset_px16);
    }

    /// Resets recorded samples and zeros velocity while retaining the last resting offset.
    #[inline]
    pub fn reset(&mut self) {
        self.len = 0;
        self.head = 0;
        self.velocity_px_per_sec = 0.0;
    }

    /// Pushes a scroll sample `(offset_px16, time_ms)` and returns signed velocity (`px/s`).
    pub fn record(&mut self, offset_px16: Px16Sum, time_ms: u64) -> f32 {
        let mut same_ms = false;
        if self.len > 0 {
            let prev_idx = (self.head as usize + VELOCITY_SAMPLES - 1) % VELOCITY_SAMPLES;
            let prev = self.samples[prev_idx];
            if time_ms == prev.time_ms {
                self.samples[prev_idx].offset_px16 = offset_px16;
                same_ms = true;
            } else if time_ms < prev.time_ms || time_ms.saturating_sub(prev.time_ms) > 250 {
                self.last_offset_px16 = Some(prev.offset_px16);
                self.len = 0;
                self.head = 0;
            }
        }
        if !same_ms {
            let slot = self.head as usize;
            self.samples[slot] = ScrollSample {
                offset_px16,
                time_ms,
            };
            self.head = ((slot + 1) % VELOCITY_SAMPLES) as u8;
            if (self.len as usize) < VELOCITY_SAMPLES {
                self.len += 1;
            }
        }

        if self.len < 2 {
            let vel = match self.last_offset_px16 {
                Some(prev_off) if prev_off != offset_px16 => {
                    let delta_px =
                        offset_px16.signed_diff(prev_off) as f64 / f64::from(PX16_SCALE);
                    let v = (delta_px * 1000.0 / ONSET_FRAME_MS) as f32;
                    if v.is_finite() { v } else { 0.0 }
                }
                _ => 0.0,
            };
            self.last_offset_px16 = Some(offset_px16);
            self.velocity_px_per_sec = vel;
            return vel;
        }

        self.last_offset_px16 = Some(offset_px16);

        let oldest_idx = if (self.len as usize) < VELOCITY_SAMPLES {
            0
        } else {
            self.head as usize
        };
        let newest_idx = (self.head as usize + VELOCITY_SAMPLES - 1) % VELOCITY_SAMPLES;
        let oldest = self.samples[oldest_idx];
        let newest = self.samples[newest_idx];

        let dt_ms = newest.time_ms.saturating_sub(oldest.time_ms);
        if dt_ms == 0 {
            return self.velocity_px_per_sec;
        }
        if dt_ms > 500 {
            self.velocity_px_per_sec = 0.0;
            return 0.0;
        }

        let delta_px =
            newest.offset_px16.signed_diff(oldest.offset_px16) as f64 / f64::from(PX16_SCALE);
        let vel = (delta_px * 1000.0 / (dt_ms as f64)) as f32;
        self.velocity_px_per_sec = if vel.is_finite() { vel } else { 0.0 };
        self.velocity_px_per_sec
    }

    /// Signed scroll velocity in logical `px/s` (`> 0` forward, `< 0` backward).
    #[inline(always)]
    pub const fn velocity_px_per_sec(&self) -> f32 {
        self.velocity_px_per_sec
    }

    /// Current [`TravelDirection`].
    #[inline]
    pub fn direction(&self) -> TravelDirection {
        if self.velocity_px_per_sec > IDLE_SPEED_THRESHOLD_PX_S {
            TravelDirection::Forward
        } else if self.velocity_px_per_sec < -IDLE_SPEED_THRESHOLD_PX_S {
            TravelDirection::Backward
        } else {
            TravelDirection::Idle
        }
    }

    /// Computes `(overscan_before_px16, overscan_after_px16)` biased toward travel direction.
    pub fn overscan_px16(&self, config: &OverscanConfig) -> (Px16, Px16) {
        let speed = self.velocity_px_per_sec.abs();
        let lookahead_px = speed * config.lookahead_secs.max(0.0);
        let leading = Px16::from_f32(lookahead_px)
            .max(config.base_px16)
            .min(config.max_leading_px16);
        let trailing = config.trailing_px16.min(config.base_px16);

        match self.direction() {
            TravelDirection::Idle => (config.base_px16, config.base_px16),
            TravelDirection::Forward => (trailing, leading),
            TravelDirection::Backward => (leading, trailing),
        }
    }

    /// Computes a velocity-biased item index range for lazy-loading (`on_range_needed`),
    /// clamped to `0..total_len`.
    pub fn prefetch_range(
        &self,
        visible_start: usize,
        visible_end: usize,
        total_len: usize,
        config: &PrefetchConfig,
    ) -> Range<usize> {
        if total_len == 0 {
            return 0..0;
        }
        let v_start = visible_start.min(total_len);
        let v_end = visible_end.clamp(v_start, total_len);
        let max_vel = config.max_velocity_px_per_sec.max(1.0);
        let ratio = (self.velocity_px_per_sec.abs() / max_vel).clamp(0.0, 1.0);
        let extra = ((config.max_leading_items.saturating_sub(config.base_items)) as f32 * ratio)
            .round() as usize;
        let leading = (config.base_items + extra).min(config.max_leading_items);
        let trailing = config.trailing_items.min(config.base_items);

        let (before, after) = match self.direction() {
            TravelDirection::Idle => (config.base_items, config.base_items),
            TravelDirection::Forward => (trailing, leading),
            TravelDirection::Backward => (leading, trailing),
        };
        v_start.saturating_sub(before)..v_end.saturating_add(after).min(total_len)
    }
}
