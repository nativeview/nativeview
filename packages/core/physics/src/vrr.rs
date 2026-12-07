//! Zero-allocation 120 Hz / ProMotion VRR adaptive frame-rate pacing ([`VrrTier`],
//! [`VrrFrameRateRange`], [`VrrFramePacerConfig`], [`VrrFramePacer`]) and 60/120 Hz touch/scroll
//! input prediction ([`TouchInputPredictorConfig`], [`TouchInputPredictor`],
//! [`PredictedTouchSample`]).
//!
//! All types are small `Copy` structs evaluated internally in `f64` for exact step-size and
//! microsecond-clock precision with zero heap allocations.

use crate::{non_negative_or, positive_or};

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

    /// Converts this tier into a physical display-clamped [`VrrFrameRateRange`].
    #[inline]
    pub fn to_frame_rate_range(self, min_display_hz: f32, max_display_hz: f32) -> VrrFrameRateRange {
        let lo = positive_or(min_display_hz, 24.0).clamp(1.0, 480.0);
        let hi = positive_or(max_display_hz, 60.0).clamp(lo, 480.0);
        let pref = self.hz().clamp(lo, hi);
        let range_min = match self {
            Self::Idle24Hz | Self::LowPower30Hz => lo,
            Self::Standard60Hz => (pref * 0.5).clamp(lo, pref),
            Self::Smooth90Hz | Self::ProMotion120Hz | Self::Ultra240Hz => (pref * 0.67).clamp(lo, pref),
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
    pub step_down_cooldown_us: u64,
}

impl VrrFramePacerConfig {
    /// Apple ProMotion 120 Hz display preset (`24–120 Hz`, `200 ms` step-down hysteresis).
    pub const PROMOTION_120HZ: Self = Self {
        min_display_hz: 24.0,
        max_display_hz: 120.0,
        medium_speed_dp_per_s: 120.0,
        high_speed_dp_per_s: 450.0,
        step_down_cooldown_us: 200_000,
    };

    /// Standard fixed 60 Hz display preset.
    pub const STANDARD_60HZ: Self = Self {
        min_display_hz: 30.0,
        max_display_hz: 60.0,
        medium_speed_dp_per_s: 120.0,
        high_speed_dp_per_s: 450.0,
        step_down_cooldown_us: 200_000,
    };

    /// Ultra-high-refresh 240 Hz desktop/stylus display preset.
    pub const ULTRA_240HZ: Self = Self {
        min_display_hz: 24.0,
        max_display_hz: 240.0,
        medium_speed_dp_per_s: 120.0,
        high_speed_dp_per_s: 450.0,
        step_down_cooldown_us: 200_000,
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
    last_update_us: Option<u64>,
    last_high_demand_us: u64,
}

impl Default for VrrFramePacer {
    #[inline]
    fn default() -> Self {
        Self::new(VrrFramePacerConfig::PROMOTION_120HZ)
    }
}

impl VrrFramePacer {
    /// Creates a new [`VrrFramePacer`] initialized at [`VrrTier::Standard60Hz`].
    #[inline]
    pub const fn new(config: VrrFramePacerConfig) -> Self {
        Self {
            config,
            current_tier: VrrTier::Standard60Hz,
            last_update_us: None,
            last_high_demand_us: 0,
        }
    }

    /// Returns the currently active [`VrrTier`].
    #[inline]
    pub const fn current_tier(&self) -> VrrTier {
        self.current_tier
    }

    /// Updates panel capabilities (e.g. when moving a window between a 60 Hz external monitor and
    /// a 120 Hz ProMotion internal display).
    #[inline]
    pub fn set_display_hz_bounds(&mut self, min_hz: f32, max_hz: f32) {
        let lo = positive_or(min_hz, 24.0).clamp(1.0, 480.0);
        let hi = positive_or(max_hz, 60.0).clamp(lo, 480.0);
        self.config.min_display_hz = lo;
        self.config.max_display_hz = hi;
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
        if let Some(prev) = self.last_update_us
            && now_us < prev
        {
            return self
                .current_tier
                .to_frame_rate_range(self.config.min_display_hz, self.config.max_display_hz);
        }
        self.last_update_us = Some(now_us);

        let speed = non_negative_or(motion_speed_dp_per_s.abs(), 0.0);
        let med_th = positive_or(self.config.medium_speed_dp_per_s, 120.0);
        let high_th = positive_or(self.config.high_speed_dp_per_s, 450.0).max(med_th);
        let max_hz = positive_or(self.config.max_display_hz, 60.0);

        let demanded = if active_gesture || speed >= high_th {
            if max_hz >= 200.0 && (active_gesture || speed >= high_th * 2.0) {
                VrrTier::Ultra240Hz
            } else {
                VrrTier::ProMotion120Hz
            }
        } else if speed >= med_th {
            VrrTier::Smooth90Hz
        } else if active_animation || speed > 1.0 {
            VrrTier::Standard60Hz
        } else {
            VrrTier::Idle24Hz
        };

        if demanded >= self.current_tier
            || now_us.saturating_sub(self.last_high_demand_us) >= self.config.step_down_cooldown_us
        {
            self.current_tier = demanded;
            self.last_high_demand_us = now_us;
        }

        self.current_tier
            .to_frame_rate_range(self.config.min_display_hz, self.config.max_display_hz)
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
    pub max_horizon_us: u64,
    /// Hard spatial clamp on forward displacement in logical dp.
    pub max_prediction_dp: f32,
    /// Pause duration (µs) after which velocity history resets cleanly.
    pub pause_reset_us: u64,
}

impl TouchInputPredictorConfig {
    /// Balanced 60/120 Hz touch drag & scroll prediction preset.
    pub const TOUCH_120HZ: Self = Self {
        velocity_ema_alpha: 0.45,
        min_speed_dp_per_s: 30.0,
        max_horizon_us: 16_667,
        max_prediction_dp: 24.0,
        pause_reset_us: 50_000,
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
    last_ts_us: u64,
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
            last_ts_us: 0,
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
        self.last_ts_us = 0;
        self.vx = 0.0;
        self.vy = 0.0;
    }

    /// Ingests one measured touch position `(x, y)` at monotonic `timestamp_us`, returning `true`
    /// if accepted (`false` for non-finite coordinates or non-monotonic timestamps).
    pub fn push(&mut self, timestamp_us: u64, x: f32, y: f32) -> bool {
        if !x.is_finite() || !y.is_finite() {
            return false;
        }
        if !self.has_sample {
            self.has_sample = true;
            self.has_velocity = false;
            self.last_ts_us = timestamp_us;
            self.last_x = x;
            self.last_y = y;
            self.vx = 0.0;
            self.vy = 0.0;
            return true;
        }
        if timestamp_us <= self.last_ts_us {
            return false;
        }
        let dt_us = timestamp_us - self.last_ts_us;
        if dt_us > self.config.pause_reset_us {
            self.has_velocity = false;
            self.vx = 0.0;
            self.vy = 0.0;
            self.last_ts_us = timestamp_us;
            self.last_x = x;
            self.last_y = y;
            return true;
        }
        let dt_s = dt_us as f64 * 1e-6;
        let inst_vx = (f64::from(x) - f64::from(self.last_x)) / dt_s;
        let inst_vy = (f64::from(y) - f64::from(self.last_y)) / dt_s;
        let alpha = f64::from(positive_or(self.config.velocity_ema_alpha, 0.45).clamp(0.01, 1.0));

        if !self.has_velocity {
            self.vx = inst_vx;
            self.vy = inst_vy;
            self.has_velocity = true;
        } else {
            // Reversal damping: if user reverses direction sharply (`dot < 0`), reset velocity to
            // the new direction with zero residual momentum so UI never snaps backwards.
            let dot = self.vx * inst_vx + self.vy * inst_vy;
            if dot < 0.0 {
                self.vx = inst_vx * 0.25;
                self.vy = inst_vy * 0.25;
            } else {
                self.vx = self.vx * (1.0 - alpha) + inst_vx * alpha;
                self.vy = self.vy * (1.0 - alpha) + inst_vy * alpha;
            }
        }
        self.last_ts_us = timestamp_us;
        self.last_x = x;
        self.last_y = y;
        true
    }

    /// Predicts `horizon_us` µs ahead (clamped to `config.max_horizon_us` and `max_prediction_dp`).
    pub fn predict_us(&self, horizon_us: u64) -> Option<PredictedTouchSample> {
        if !self.has_sample {
            return None;
        }
        let speed = self.vx.hypot(self.vy);
        let min_speed = f64::from(non_negative_or(self.config.min_speed_dp_per_s, 30.0));
        if !self.has_velocity || speed < min_speed || horizon_us == 0 {
            return Some(PredictedTouchSample {
                x: self.last_x,
                y: self.last_y,
                vx_dp_per_s: self.vx as f32,
                vy_dp_per_s: self.vy as f32,
                confidence: if self.has_velocity && speed >= min_speed { 1.0 } else { 0.0 },
            });
        }
        let clamped_us = horizon_us.min(self.config.max_horizon_us);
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
        let conf = ((speed - min_speed) / (min_speed * 2.0 + 1.0)).clamp(0.0, 1.0) as f32;
        Some(PredictedTouchSample {
            x: (f64::from(self.last_x) + dx) as f32,
            y: (f64::from(self.last_y) + dy) as f32,
            vx_dp_per_s: self.vx as f32,
            vy_dp_per_s: self.vy as f32,
            confidence: conf,
        })
    }

    /// Predicts `lead_frames` display frames ahead for a panel running at `refresh_hz` Hz
    /// (e.g. `1.0` frame @ `120.0` Hz = `8_333` µs).
    #[inline]
    pub fn predict_for_refresh_hz(
        &self,
        refresh_hz: f32,
        lead_frames: f32,
    ) -> Option<PredictedTouchSample> {
        let hz = positive_or(refresh_hz, 60.0).clamp(1.0, 480.0);
        let frames = non_negative_or(lead_frames, 1.0).min(4.0);
        let horizon_us = ((f64::from(frames) / f64::from(hz)) * 1_000_000.0).round() as u64;
        self.predict_us(horizon_us)
    }
}
