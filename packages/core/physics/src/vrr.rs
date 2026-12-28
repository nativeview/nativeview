//! Zero-allocation 120 Hz / ProMotion VRR adaptive frame-rate pacing ([`VrrTier`],
//! [`VrrFrameRateRange`], [`VrrFramePacerConfig`], [`VrrFramePacer`]) and 60/120 Hz touch/scroll
//! input prediction ([`TouchInputPredictorConfig`], [`TouchInputPredictor`],
//! [`PredictedTouchSample`]).
//!
//! All types are small `Copy` structs evaluated internally in `f64` for exact step-size and
//! microsecond-clock precision with zero heap allocations.

use crate::{finite_or, non_negative_or, positive_or, Micros};

/// Minimum accepted inter-sample delta (µs) for touch velocity estimation (4 kHz ceiling).
const MIN_TOUCH_DT_US: u64 = 250;
/// Maximum finite instantaneous touch speed ceiling (dp/s) preventing `f32` overflow/Inf.
const MAX_TOUCH_SPEED_DP_PER_S: f64 = 50_000.0;

#[inline]
const fn clamp_f32(v: f32, lo: f32, hi: f32) -> f32 {
    if v < lo {
        lo
    } else if v > hi {
        hi
    } else {
        v
    }
}

/// Sanitizes display refresh bounds by validating `max_hz` first, then clamping `min_hz <= max_hz`
/// so an invalid or oversized `min_hz` can never inflate a 60 Hz panel to 120 Hz.
#[inline]
const fn sanitize_display_hz_bounds(min_hz: f32, max_hz: f32) -> (f32, f32) {
    let hi = if max_hz.is_finite() && max_hz > 0.0 {
        clamp_f32(max_hz, 1.0, 480.0)
    } else {
        60.0
    };
    let lo = if min_hz.is_finite() && min_hz > 0.0 {
        clamp_f32(min_hz, 1.0, hi)
    } else {
        clamp_f32(24.0, 1.0, hi)
    };
    (lo, hi)
}

/// Discrete variable refresh rate (VRR) pacing tier matching Apple ProMotion (`CAFrameRateRange`),
/// Android `FrameRateCategory` / `Surface.setFrameRate`, and desktop VRR displays.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum VrrTier {
    /// Static reading or 24 fps cinema cadence.
    Idle24Hz = 0,
    /// Low-energy ambient animation (blinking caret, slow pulse).
    LowPower30Hz = 1,
    /// Standard 60 Hz UI transitions and slow scroll.
    #[default]
    Standard60Hz = 2,
    /// Medium-velocity touch scroll or drag.
    Smooth90Hz = 3,
    /// High-velocity ProMotion scroll, spring launch, or active touch drag.
    ProMotion120Hz = 4,
    /// Ultra-high-refresh desktop / gaming / 240 Hz stylus displays.
    Ultra240Hz = 5,
}

impl VrrTier {
    /// Target refresh frequency in Hz for this tier.
    #[inline]
    pub const fn hz(self) -> f32 {
        match self {
            Self::Idle24Hz => 24.0,
            Self::LowPower30Hz => 30.0,
            Self::Standard60Hz => 60.0,
            Self::Smooth90Hz => 90.0,
            Self::ProMotion120Hz => 120.0,
            Self::Ultra240Hz => 240.0,
        }
    }

    /// Frame budget in microseconds (`1_000_000 / hz`).
    #[inline]
    pub const fn frame_budget_us(self) -> u64 {
        match self {
            Self::Idle24Hz => 41_667,
            Self::LowPower30Hz => 33_333,
            Self::Standard60Hz => 16_667,
            Self::Smooth90Hz => 11_111,
            Self::ProMotion120Hz => 8_333,
            Self::Ultra240Hz => 4_167,
        }
    }

    /// Returns the highest [`VrrTier`] supported by a panel with peak refresh `max_display_hz`.
    #[inline]
    pub const fn max_for_display_hz(max_display_hz: f32) -> Self {
        let (_, hi) = sanitize_display_hz_bounds(24.0, max_display_hz);
        if hi >= 200.0 {
            Self::Ultra240Hz
        } else if hi >= 110.0 {
            Self::ProMotion120Hz
        } else if hi >= 85.0 {
            Self::Smooth90Hz
        } else if hi >= 55.0 {
            Self::Standard60Hz
        } else if hi >= 28.0 {
            Self::LowPower30Hz
        } else {
            Self::Idle24Hz
        }
    }

    /// Steps down by exactly one discrete tier, clamping at [`Self::Idle24Hz`].
    #[inline]
    pub const fn step_down(self) -> Self {
        match self {
            Self::Ultra240Hz => Self::ProMotion120Hz,
            Self::ProMotion120Hz => Self::Smooth90Hz,
            Self::Smooth90Hz => Self::Standard60Hz,
            Self::Standard60Hz => Self::LowPower30Hz,
            Self::LowPower30Hz | Self::Idle24Hz => Self::Idle24Hz,
        }
    }

    /// Converts this tier into a physical display-clamped [`VrrFrameRateRange`].
    #[inline]
    pub const fn to_frame_rate_range(
        self,
        min_display_hz: f32,
        max_display_hz: f32,
    ) -> VrrFrameRateRange {
        let (lo, hi) = sanitize_display_hz_bounds(min_display_hz, max_display_hz);
        let pref = clamp_f32(self.hz(), lo, hi);
        let range_min = match self {
            Self::Idle24Hz | Self::LowPower30Hz => lo,
            Self::Standard60Hz => clamp_f32(pref * 0.5, lo, pref),
            Self::Smooth90Hz | Self::ProMotion120Hz | Self::Ultra240Hz => {
                clamp_f32(pref * 0.67, lo, pref)
            }
        };
        VrrFrameRateRange {
            min_hz: range_min,
            preferred_hz: pref,
            max_hz: pref,
        }
    }
}

/// Platform-neutral VRR refresh range matching Apple `CAFrameRateRange` and Android VRR hints.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VrrFrameRateRange {
    /// Minimum acceptable refresh rate in Hz.
    pub min_hz: f32,
    /// Preferred target refresh rate in Hz.
    pub preferred_hz: f32,
    /// Maximum requested refresh rate in Hz.
    pub max_hz: f32,
}

impl Default for VrrFrameRateRange {
    #[inline]
    fn default() -> Self {
        Self {
            min_hz: 30.0,
            preferred_hz: 60.0,
            max_hz: 60.0,
        }
    }
}

/// Tuning parameters for [`VrrFramePacer`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VrrFramePacerConfig {
    /// Lowest refresh rate supported by the display panel in Hz (e.g. `10.0` or `24.0`).
    pub min_display_hz: f32,
    /// Peak refresh rate supported by the display panel in Hz (e.g. `60.0`, `120.0`, `240.0`).
    pub max_display_hz: f32,
    /// Motion speed threshold (dp/s) above which [`VrrTier::Smooth90Hz`] is requested.
    pub medium_speed_dp_per_s: f32,
    /// Motion speed threshold (dp/s) above which [`VrrTier::ProMotion120Hz`] (or `240Hz`) is requested.
    pub high_speed_dp_per_s: f32,
    /// Hysteresis hold time (µs) before stepping down to a lower refresh tier (prevents flicker).
    pub step_down_cooldown_us: Micros,
}

impl VrrFramePacerConfig {
    /// Apple ProMotion 120 Hz display preset (`24–120 Hz`, `200 ms` step-down hysteresis).
    pub const PROMOTION_120HZ: Self = Self {
        min_display_hz: 24.0,
        max_display_hz: 120.0,
        medium_speed_dp_per_s: 120.0,
        high_speed_dp_per_s: 450.0,
        step_down_cooldown_us: Micros(200_000),
    };

    /// Standard fixed 60 Hz display preset.
    pub const STANDARD_60HZ: Self = Self {
        min_display_hz: 30.0,
        max_display_hz: 60.0,
        medium_speed_dp_per_s: 120.0,
        high_speed_dp_per_s: 450.0,
        step_down_cooldown_us: Micros(200_000),
    };

    /// Ultra-high-refresh 240 Hz desktop/stylus display preset.
    pub const ULTRA_240HZ: Self = Self {
        min_display_hz: 24.0,
        max_display_hz: 240.0,
        medium_speed_dp_per_s: 120.0,
        high_speed_dp_per_s: 450.0,
        step_down_cooldown_us: Micros(200_000),
    };
}

impl Default for VrrFramePacerConfig {
    #[inline]
    fn default() -> Self {
        Self::PROMOTION_120HZ
    }
}

/// Zero-allocation adaptive VRR frame-rate tier controller with instant ramp-up and
/// hysteresis-damped ramp-down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VrrFramePacer {
    config: VrrFramePacerConfig,
    current_tier: VrrTier,
    last_update_us: Option<Micros>,
    last_high_demand_us: Option<Micros>,
}

impl Default for VrrFramePacer {
    #[inline]
    fn default() -> Self {
        Self::new(VrrFramePacerConfig::PROMOTION_120HZ)
    }
}

impl VrrFramePacer {
    /// Creates a new [`VrrFramePacer`] initialized at [`VrrTier::Standard60Hz`] (clamped to the
    /// configured panel maximum).
    #[inline]
    pub const fn new(config: VrrFramePacerConfig) -> Self {
        let (lo, hi) = sanitize_display_hz_bounds(config.min_display_hz, config.max_display_hz);
        let max_tier = VrrTier::max_for_display_hz(hi);
        let initial = match max_tier {
            VrrTier::Idle24Hz => VrrTier::Idle24Hz,
            VrrTier::LowPower30Hz => VrrTier::LowPower30Hz,
            _ => VrrTier::Standard60Hz,
        };
        Self {
            config: VrrFramePacerConfig {
                min_display_hz: lo,
                max_display_hz: hi,
                ..config
            },
            current_tier: initial,
            last_update_us: None,
            last_high_demand_us: None,
        }
    }

    /// Returns the currently active [`VrrTier`].
    #[inline]
    pub const fn current_tier(&self) -> VrrTier {
        self.current_tier
    }

    /// Returns the display-clamped [`VrrFrameRateRange`] for [`Self::current_tier`].
    #[inline]
    pub const fn current_range(&self) -> VrrFrameRateRange {
        self.current_tier
            .to_frame_rate_range(self.config.min_display_hz, self.config.max_display_hz)
    }

    /// Resets the pacer immediately to [`VrrTier::Idle24Hz`] at `now_us` (used when a surface
    /// pauses or becomes quiescent so resuming within the hysteresis window does not inherit stale
    /// high-refresh demand).
    #[inline]
    pub fn reset_idle(&mut self, now_us: u64) {
        self.current_tier = VrrTier::Idle24Hz;
        let now = Micros(now_us);
        let effective_now = match self.last_update_us {
            Some(prev) if now < prev => prev,
            _ => {
                self.last_update_us = Some(now);
                now
            }
        };
        self.last_high_demand_us = Some(effective_now);
    }

    /// Updates panel capabilities (e.g. when moving a window between a 60 Hz external monitor and
    /// a 120 Hz ProMotion internal display), clamping [`Self::current_tier`] to the new ceiling.
    #[inline]
    pub fn set_display_hz_bounds(&mut self, min_hz: f32, max_hz: f32) {
        let (lo, hi) = sanitize_display_hz_bounds(min_hz, max_hz);
        self.config.min_display_hz = lo;
        self.config.max_display_hz = hi;
        let max_tier = VrrTier::max_for_display_hz(hi);
        if self.current_tier > max_tier {
            self.current_tier = max_tier;
        }
    }

    /// Evaluates the requested [`VrrFrameRateRange`] at monotonic timestamp `now_us` given current
    /// motion velocity (`dp/s`) and whether a user gesture or animation is active.
    pub fn update(
        &mut self,
        now_us: u64,
        motion_speed_dp_per_s: f32,
        active_gesture: bool,
        active_animation: bool,
    ) -> VrrFrameRateRange {
        let (lo, hi) = sanitize_display_hz_bounds(
            self.config.min_display_hz,
            self.config.max_display_hz,
        );
        let max_tier = VrrTier::max_for_display_hz(hi);
        if self.current_tier > max_tier {
            self.current_tier = max_tier;
        }
        let now = Micros(now_us);
        if let Some(prev) = self.last_update_us
            && now < prev
        {
            return self.current_tier.to_frame_rate_range(lo, hi);
        }
        self.last_update_us = Some(now);

        let speed = non_negative_or(motion_speed_dp_per_s.abs(), 0.0);
        let med_th = positive_or(self.config.medium_speed_dp_per_s, 120.0);
        let high_th = positive_or(self.config.high_speed_dp_per_s, 450.0).max(med_th);
        let low_th = (med_th * 0.125).clamp(1.0_f32.min(med_th), med_th);
        let ambient_th = 1.0_f32.min(low_th * 0.5);

        let raw_demanded = if active_gesture || speed >= high_th {
            if hi >= 200.0 && (active_gesture || speed >= high_th * 2.0) {
                VrrTier::Ultra240Hz
            } else {
                VrrTier::ProMotion120Hz
            }
        } else if speed >= med_th {
            VrrTier::Smooth90Hz
        } else if active_animation || speed >= low_th {
            VrrTier::Standard60Hz
        } else if speed > ambient_th {
            VrrTier::LowPower30Hz
        } else {
            VrrTier::Idle24Hz
        };
        let demanded = if raw_demanded > max_tier {
            max_tier
        } else {
            raw_demanded
        };

        let anchor = *self.last_high_demand_us.get_or_insert(now);
        if demanded >= self.current_tier {
            self.current_tier = demanded;
            self.last_high_demand_us = Some(now);
        } else {
            match now_us
                .saturating_sub(anchor.raw())
                .checked_div(self.config.step_down_cooldown_us.raw())
            {
                None => {
                    self.current_tier = demanded;
                    self.last_high_demand_us = Some(now);
                }
                Some(0) => {}
                Some(steps) => {
                    let mut tier = self.current_tier;
                    for _ in 0..steps.min(5) {
                        let next = tier.step_down();
                        tier = if next < demanded { demanded } else { next };
                        if tier == demanded {
                            break;
                        }
                    }
                    self.current_tier = tier;
                    self.last_high_demand_us = Some(now);
                }
            }
        }

        self.current_tier.to_frame_rate_range(lo, hi)
    }
}

/// Forward-predicted finger/touch drag position produced by [`TouchInputPredictor`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PredictedTouchSample {
    /// Predicted horizontal position in logical dp.
    pub x: f32,
    /// Predicted vertical position in logical dp.
    pub y: f32,
    /// Filtered horizontal velocity in dp/s.
    pub vx_dp_per_s: f32,
    /// Filtered vertical velocity in dp/s.
    pub vy_dp_per_s: f32,
    /// Prediction confidence in `[0.0, 1.0]` (`0.0` at rest or on immediate reversal).
    pub confidence: f32,
}

/// Tuning parameters for [`TouchInputPredictor`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TouchInputPredictorConfig {
    /// Exponential moving-average smoothing factor for velocity in `(0.0, 1.0]`.
    pub velocity_ema_alpha: f32,
    /// Deadband speed (dp/s) below which prediction is suppressed to prevent sub-pixel jitter.
    pub min_speed_dp_per_s: f32,
    /// Maximum forward prediction horizon in microseconds (default `16_667` µs = 1 frame @ 60 Hz).
    pub max_horizon_us: Micros,
    /// Hard spatial clamp on forward displacement in logical dp.
    pub max_prediction_dp: f32,
    /// Pause duration (µs) after which velocity history resets cleanly.
    pub pause_reset_us: Micros,
}

impl TouchInputPredictorConfig {
    /// Balanced 60/120 Hz touch drag & scroll prediction preset.
    pub const TOUCH_120HZ: Self = Self {
        velocity_ema_alpha: 0.45,
        min_speed_dp_per_s: 30.0,
        max_horizon_us: Micros(16_667),
        max_prediction_dp: 24.0,
        pause_reset_us: Micros(50_000),
    };
}

impl Default for TouchInputPredictorConfig {
    #[inline]
    fn default() -> Self {
        Self::TOUCH_120HZ
    }
}

/// Zero-allocation EMA velocity-filtered pointer/touch input predictor with reversal damping.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TouchInputPredictor {
    config: TouchInputPredictorConfig,
    has_sample: bool,
    has_velocity: bool,
    just_reversed: bool,
    last_ts_us: Micros,
    last_x: f32,
    last_y: f32,
    vx: f64,
    vy: f64,
}

impl Default for TouchInputPredictor {
    #[inline]
    fn default() -> Self {
        Self::new(TouchInputPredictorConfig::TOUCH_120HZ)
    }
}

impl TouchInputPredictor {
    /// Creates a fresh [`TouchInputPredictor`].
    #[inline]
    pub const fn new(config: TouchInputPredictorConfig) -> Self {
        Self {
            config,
            has_sample: false,
            has_velocity: false,
            just_reversed: false,
            last_ts_us: Micros::ZERO,
            last_x: 0.0,
            last_y: 0.0,
            vx: 0.0,
            vy: 0.0,
        }
    }

    /// Resets touch tracking state (call on `PointerDown` / `PointerUp` / `PointerCancel`).
    #[inline]
    pub fn reset(&mut self) {
        self.has_sample = false;
        self.has_velocity = false;
        self.just_reversed = false;
        self.last_ts_us = Micros::ZERO;
        self.vx = 0.0;
        self.vy = 0.0;
    }

    /// Ingests one measured touch position `(x, y)` at monotonic `timestamp_us`, returning `true`
    /// if accepted (`false` for non-finite coordinates or non-monotonic timestamps).
    pub fn push(&mut self, timestamp_us: u64, x: f32, y: f32) -> bool {
        if !x.is_finite() || !y.is_finite() {
            return false;
        }
        let ts = Micros(timestamp_us);
        if !self.has_sample {
            self.has_sample = true;
            self.has_velocity = false;
            self.just_reversed = false;
            self.last_ts_us = ts;
            self.last_x = x;
            self.last_y = y;
            self.vx = 0.0;
            self.vy = 0.0;
            return true;
        }
        if ts <= self.last_ts_us {
            return false;
        }
        let dt_us = timestamp_us - self.last_ts_us.raw();
        if self.config.pause_reset_us.raw() > 0 && dt_us > self.config.pause_reset_us.raw() {
            self.has_velocity = false;
            self.just_reversed = false;
            self.vx = 0.0;
            self.vy = 0.0;
            self.last_ts_us = ts;
            self.last_x = x;
            self.last_y = y;
            return true;
        }
        let dt_s = dt_us.max(MIN_TOUCH_DT_US) as f64 * 1e-6;
        let mut inst_vx = (f64::from(x) - f64::from(self.last_x)) / dt_s;
        let mut inst_vy = (f64::from(y) - f64::from(self.last_y)) / dt_s;
        let inst_speed = inst_vx.hypot(inst_vy);
        if !inst_speed.is_finite() {
            inst_vx = 0.0;
            inst_vy = 0.0;
        } else if inst_speed > MAX_TOUCH_SPEED_DP_PER_S {
            let scale = MAX_TOUCH_SPEED_DP_PER_S / inst_speed;
            inst_vx *= scale;
            inst_vy *= scale;
        }
        let alpha = f64::from(positive_or(self.config.velocity_ema_alpha, 0.45).clamp(0.01, 1.0));

        if !self.has_velocity {
            self.vx = inst_vx;
            self.vy = inst_vy;
            self.has_velocity = true;
            self.just_reversed = false;
        } else if inst_vx == 0.0 && inst_vy == 0.0 {
            // Stationary sample: decay residual velocity quickly toward zero.
            let decay = (1.0 - alpha) * 0.5;
            self.vx *= decay;
            self.vy *= decay;
            if self.vx.hypot(self.vy) < 1e-3 {
                self.vx = 0.0;
                self.vy = 0.0;
            }
            self.just_reversed = false;
        } else {
            // Reversal damping: if user reverses direction sharply (`dot < 0`), damp velocity
            // immediately and suppress confidence (`0.0`) so UI never snaps backwards.
            let dot = self.vx * inst_vx + self.vy * inst_vy;
            if dot < 0.0 {
                self.vx = inst_vx * 0.25;
                self.vy = inst_vy * 0.25;
                self.just_reversed = true;
            } else {
                self.vx = self.vx * (1.0 - alpha) + inst_vx * alpha;
                self.vy = self.vy * (1.0 - alpha) + inst_vy * alpha;
                self.just_reversed = false;
            }
        }
        self.last_ts_us = ts;
        self.last_x = x;
        self.last_y = y;
        true
    }

    /// Predicts `horizon_us` µs ahead (clamped to `config.max_horizon_us` and `max_prediction_dp`).
    pub fn predict_us(&self, horizon_us: u64) -> Option<PredictedTouchSample> {
        if !self.has_sample {
            return None;
        }
        let out_vx = finite_or(self.vx as f32, 0.0);
        let out_vy = finite_or(self.vy as f32, 0.0);
        let speed = self.vx.hypot(self.vy);
        let min_speed = f64::from(non_negative_or(self.config.min_speed_dp_per_s, 30.0));
        let clamped_us = horizon_us.min(self.config.max_horizon_us.raw());
        let has_conf = self.has_velocity && !self.just_reversed && speed.is_finite() && speed >= min_speed;
        let conf = if has_conf {
            finite_or(
                ((speed - min_speed) / (min_speed * 2.0 + 1.0)).clamp(0.0, 1.0) as f32,
                0.0,
            )
        } else {
            0.0
        };
        if !has_conf || clamped_us == 0 {
            return Some(PredictedTouchSample {
                x: self.last_x,
                y: self.last_y,
                vx_dp_per_s: out_vx,
                vy_dp_per_s: out_vy,
                confidence: conf,
            });
        }
        let dt_s = clamped_us as f64 * 1e-6;
        let mut dx = self.vx * dt_s;
        let mut dy = self.vy * dt_s;
        let max_dp = f64::from(positive_or(self.config.max_prediction_dp, 24.0));
        let dist = dx.hypot(dy);
        if dist > max_dp && dist > 0.0 {
            let s = max_dp / dist;
            dx *= s;
            dy *= s;
        }
        Some(PredictedTouchSample {
            x: finite_or((f64::from(self.last_x) + dx) as f32, self.last_x),
            y: finite_or((f64::from(self.last_y) + dy) as f32, self.last_y),
            vx_dp_per_s: out_vx,
            vy_dp_per_s: out_vy,
            confidence: conf,
        })
    }

    /// Predicts `lead_frames` display frames ahead for a panel running at `refresh_hz` Hz
    /// (e.g. `1.0` frame @ `120.0` Hz = `8_333` µs).
    ///
    /// Negative `lead_frames` clamps to `0.0`; non-finite `lead_frames` defaults to `1.0`.
    #[inline]
    pub fn predict_for_refresh_hz(
        &self,
        refresh_hz: f32,
        lead_frames: f32,
    ) -> Option<PredictedTouchSample> {
        let hz = positive_or(refresh_hz, 60.0).clamp(1.0, 480.0);
        let frames = if lead_frames.is_finite() {
            lead_frames.clamp(0.0, 4.0)
        } else {
            1.0
        };
        let horizon_us = ((f64::from(frames) / f64::from(hz)) * 1_000_000.0).round() as u64;
        self.predict_us(horizon_us)
    }
}
