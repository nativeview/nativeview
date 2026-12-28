//! Zero-allocation `Copy` 240 Hz stylus/pen stroke prediction, W3C tilt/azimuth geometry,
//! pressure-curve shaping, and palm-rejection filtering ([`StylusSample`], [`StylusPredictorConfig`],
//! [`StylusStrokePredictor`], [`PalmRejectionConfig`], [`PalmRejectionFilter`]).
//!
//! Designed for sub-frame ink-to-glass latency reduction on Apple Pencil (120–240 Hz), S-Pen,
//! Wacom/MPP, and Web `getCoalescedEvents()` / `getPredictedEvents()` pipelines without heap
//! allocations.

use crate::{finite_or, non_negative_or, positive_or, Micros};

/// Fixed ring capacity for recent coalesced stylus samples (power-of-two, zero heap allocations).
const SAMPLE_HISTORY: usize = 4;

/// A single timestamped stylus/pen sample in logical surface coordinates (dp).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct StylusSample {
    /// Monotonic sample timestamp in microseconds.
    pub timestamp_us: Micros,
    /// Horizontal position in logical dp.
    pub x: f32,
    /// Vertical position in logical dp.
    pub y: f32,
    /// Normalized nib pressure in `[0.0, 1.0]`.
    pub pressure: f32,
    /// X-axis stylus tilt in degrees `[-90.0, 90.0]` (W3C Pointer Events `tiltX`).
    pub tilt_x_deg: f32,
    /// Y-axis stylus tilt in degrees `[-90.0, 90.0]` (W3C Pointer Events `tiltY`).
    pub tilt_y_deg: f32,
}

impl StylusSample {
    /// Creates a sanitized [`StylusSample`] with clamped pressure and tilt ranges.
    #[inline]
    pub fn new(
        timestamp_us: impl Into<Micros>,
        x: f32,
        y: f32,
        pressure: f32,
        tilt_x_deg: f32,
        tilt_y_deg: f32,
    ) -> Self {
        Self {
            timestamp_us: timestamp_us.into(),
            x: finite_or(x, 0.0),
            y: finite_or(y, 0.0),
            pressure: finite_or(pressure, 0.5).clamp(0.0, 1.0),
            tilt_x_deg: finite_or(tilt_x_deg, 0.0).clamp(-90.0, 90.0),
            tilt_y_deg: finite_or(tilt_y_deg, 0.0).clamp(-90.0, 90.0),
        }
    }
}

/// Forward-predicted stylus sample returned by [`StylusStrokePredictor::predict`].
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PredictedStylusSample {
    /// Predicted horizontal position in logical dp.
    pub x: f32,
    /// Predicted vertical position in logical dp.
    pub y: f32,
    /// Predicted normalized nib pressure in `[0.0, 1.0]`.
    pub pressure: f32,
    /// Instantaneous nib speed in dp/sec.
    pub speed_dp_per_s: f32,
    /// Confidence attenuation applied (`0.0..=1.0`, reduced on sharp turns to prevent overshoot).
    pub confidence: f32,
}

/// Converts W3C Pointer Events `(tilt_x_deg, tilt_y_deg)` (`-90..=90`) into spherical
/// `(azimuth_rad, altitude_rad)` matching W3C Pointer Events Level 3 (`azimuthAngle` in `[0, 2π)`,
/// `altitudeAngle` in `[0, π/2]` where `π/2` is perpendicular to the screen).
#[inline]
pub fn tilt_to_azimuth_altitude(tilt_x_deg: f32, tilt_y_deg: f32) -> (f32, f32) {
    let tx = f64::from(finite_or(tilt_x_deg, 0.0).clamp(-89.99, 89.99)).to_radians();
    let ty = f64::from(finite_or(tilt_y_deg, 0.0).clamp(-89.99, 89.99)).to_radians();
    let tan_x = tx.tan();
    let tan_y = ty.tan();
    let r2 = tan_x * tan_x + tan_y * tan_y;
    if r2 <= 1e-12 {
        return (0.0, std::f32::consts::FRAC_PI_2);
    }
    let mut azimuth = tan_y.atan2(tan_x);
    if azimuth < 0.0 {
        azimuth += std::f64::consts::TAU;
    }
    let az = azimuth as f32;
    let az = if az >= std::f32::consts::TAU || !az.is_finite() {
        0.0
    } else {
        az
    };
    let altitude = (1.0 / (1.0 + r2).sqrt()).asin();
    (az, altitude as f32)
}

/// Maps normalized nib `pressure` (`0.0..=1.0`) to a stroke width in `[min_width, max_width]`
/// using power-law `gamma` (`1.0` = linear, `< 1.0` = softer light touch, `> 1.0` = firmer press).
#[inline]
pub fn pressure_to_stroke_width(pressure: f32, min_width: f32, max_width: f32, gamma: f32) -> f32 {
    let lo = non_negative_or(min_width, 0.5);
    let hi = non_negative_or(max_width, lo).max(lo);
    let g = positive_or(gamma, 1.0);
    let p = finite_or(pressure, 0.5).clamp(0.0, 1.0).powf(g);
    lo + (hi - lo) * p
}

/// Configuration for [`StylusStrokePredictor`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StylusPredictorConfig {
    /// Maximum prediction horizon in microseconds (default `12_000 µs` = 12 ms).
    pub max_horizon_us: Micros,
    /// Pause gap beyond which stroke history resets cleanly (default `40_000 µs` = 40 ms).
    pub pause_reset_us: Micros,
    /// Minimum speed (dp/sec) before forward prediction engages (eliminates hover/rest jitter).
    pub min_predict_speed: f32,
    /// Maximum acceleration contribution weight (`0.0..=1.0`, damped on sharp turns).
    pub accel_weight: f32,
    /// Maximum allowed single-step predicted displacement in dp (hard overshoot guard).
    pub max_prediction_dp: f32,
}

impl StylusPredictorConfig {
    /// Default 240 Hz low-latency ink preset (`12 ms` horizon, `40 ms` pause reset).
    pub const INK_240HZ: Self = Self {
        max_horizon_us: Micros(12_000),
        pause_reset_us: Micros(40_000),
        min_predict_speed: 25.0,
        accel_weight: 0.45,
        max_prediction_dp: 48.0,
    };
}

impl Default for StylusPredictorConfig {
    #[inline]
    fn default() -> Self {
        Self::INK_240HZ
    }
}

/// Fixed-capacity `Copy` kinematic stylus stroke predictor consuming 60–240 Hz coalesced samples
/// with curvature-damped quadratic extrapolation and zero heap allocations.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StylusStrokePredictor {
    config: StylusPredictorConfig,
    ring: [StylusSample; SAMPLE_HISTORY],
    head: u8,
    len: u8,
}

impl Default for StylusStrokePredictor {
    #[inline]
    fn default() -> Self {
        Self::new(StylusPredictorConfig::default())
    }
}

impl StylusStrokePredictor {
    /// Creates an empty [`StylusStrokePredictor`] with `config`.
    #[inline]
    pub const fn new(config: StylusPredictorConfig) -> Self {
        Self {
            config,
            ring: [StylusSample {
                timestamp_us: Micros::ZERO,
                x: 0.0,
                y: 0.0,
                pressure: 0.0,
                tilt_x_deg: 0.0,
                tilt_y_deg: 0.0,
            }; SAMPLE_HISTORY],
            head: 0,
            len: 0,
        }
    }

    /// Resets stroke history (call on `PointerUp` / `PointerCancel` / new stroke).
    #[inline]
    pub fn reset(&mut self) {
        self.head = 0;
        self.len = 0;
    }

    /// Number of retained samples in the ring (`0..=8`).
    #[inline]
    pub const fn sample_count(&self) -> usize {
        self.len as usize
    }

    /// Returns the most recently ingested sample, if any.
    #[inline]
    pub fn latest(&self) -> Option<StylusSample> {
        if self.len == 0 {
            None
        } else {
            let idx = (self.head as usize + SAMPLE_HISTORY - 1) % SAMPLE_HISTORY;
            Some(self.ring[idx])
        }
    }

    #[inline]
    fn sample_back(&self, back: usize) -> Option<StylusSample> {
        if back >= self.len as usize {
            None
        } else {
            let idx = (self.head as usize + SAMPLE_HISTORY - 1 - back) % SAMPLE_HISTORY;
            Some(self.ring[idx])
        }
    }

    /// Ingests one raw or coalesced [`StylusSample`], returning `true` if accepted.
    ///
    /// Returns `false` and ignores non-monotonic duplicate timestamps (`<= latest.timestamp_us`),
    /// and automatically resets stroke history after a pause exceeding `pause_reset_us`.
    pub fn push(&mut self, sample: StylusSample) -> bool {
        let s = StylusSample::new(
            sample.timestamp_us,
            sample.x,
            sample.y,
            sample.pressure,
            sample.tilt_x_deg,
            sample.tilt_y_deg,
        );
        if let Some(prev) = self.latest() {
            if s.timestamp_us <= prev.timestamp_us {
                return false;
            }
            if s.timestamp_us.raw() - prev.timestamp_us.raw() > self.config.pause_reset_us.raw() {
                self.reset();
            }
        }
        self.ring[self.head as usize] = s;
        self.head = ((self.head as usize + 1) % SAMPLE_HISTORY) as u8;
        if (self.len as usize) < SAMPLE_HISTORY {
            self.len += 1;
        }
        true
    }

    /// Predicts stylus position and pressure `horizon_us` microseconds ahead of the latest sample.
    ///
    /// Uses 2nd-order kinematic extrapolation attenuated by directional turning cos(θ) so straight
    /// and gently curved strokes track accurately while sharp corners smoothly fall back toward
    /// the latest measured point with zero wild overshoot.
    pub fn predict(&self, horizon_us: u64) -> Option<PredictedStylusSample> {
        let s0 = self.sample_back(0)?;
        let capped_us = horizon_us.min(self.config.max_horizon_us.raw());
        let dt_pred = capped_us as f64 * 1e-6;
        let Some(s1) = self.sample_back(1) else {
            return Some(PredictedStylusSample {
                x: s0.x,
                y: s0.y,
                pressure: s0.pressure,
                speed_dp_per_s: 0.0,
                confidence: if dt_pred <= 0.0 { 1.0 } else { 0.0 },
            });
        };

        let dt1 = (s0.timestamp_us.raw().saturating_sub(s1.timestamp_us.raw())) as f64 * 1e-6;
        if dt1 <= 1e-6 {
            return Some(PredictedStylusSample {
                x: s0.x,
                y: s0.y,
                pressure: s0.pressure,
                speed_dp_per_s: 0.0,
                confidence: if dt_pred <= 0.0 { 1.0 } else { 0.0 },
            });
        }

        let vx1 = (f64::from(s0.x) - f64::from(s1.x)) / dt1;
        let vy1 = (f64::from(s0.y) - f64::from(s1.y)) / dt1;
        let vp1 = (f64::from(s0.pressure) - f64::from(s1.pressure)) / dt1;
        let speed1 = vx1.hypot(vy1);

        if dt_pred <= 0.0 {
            return Some(PredictedStylusSample {
                x: s0.x,
                y: s0.y,
                pressure: s0.pressure,
                speed_dp_per_s: finite_or(speed1 as f32, 0.0),
                confidence: 1.0,
            });
        }

        if !speed1.is_finite()
            || speed1 < f64::from(non_negative_or(self.config.min_predict_speed, 0.0))
        {
            return Some(PredictedStylusSample {
                x: s0.x,
                y: s0.y,
                pressure: s0.pressure,
                speed_dp_per_s: finite_or(speed1 as f32, 0.0),
                confidence: 0.0,
            });
        }

        let mut ax = 0.0_f64;
        let mut ay = 0.0_f64;
        let mut turn_confidence = 1.0_f64;

        if let Some(s2) = self.sample_back(2) {
            let dt2 = (s1.timestamp_us.raw().saturating_sub(s2.timestamp_us.raw())) as f64 * 1e-6;
            if dt2 > 1e-6 {
                let vx2 = (f64::from(s1.x) - f64::from(s2.x)) / dt2;
                let vy2 = (f64::from(s1.y) - f64::from(s2.y)) / dt2;
                let speed2 = vx2.hypot(vy2);
                if speed2.is_finite() && speed2 > 1e-3 {
                    let cos_theta = ((vx1 * vx2 + vy1 * vy2) / (speed1 * speed2)).clamp(-1.0, 1.0);
                    // Smoothly attenuate prediction on sharp corners (cos_theta <= 0 -> 0.25x),
                    // and zero out quadratic acceleration on >= 90° turns to eliminate overshoot.
                    turn_confidence = (0.25 + 0.75 * ((cos_theta + 1.0) * 0.5)).clamp(0.25, 1.0);
                    let accel_gate = cos_theta.max(0.0);
                    let dt_mid = 0.5 * (dt1 + dt2);
                    let w = f64::from(finite_or(self.config.accel_weight, 0.45).clamp(0.0, 1.0));
                    ax = ((vx1 - vx2) / dt_mid) * w * accel_gate;
                    ay = ((vy1 - vy2) / dt_mid) * w * accel_gate;
                }
            }
        }

        let mut dx = (vx1 * dt_pred + 0.5 * ax * dt_pred * dt_pred) * turn_confidence;
        let mut dy = (vy1 * dt_pred + 0.5 * ay * dt_pred * dt_pred) * turn_confidence;
        if !dx.is_finite() || !dy.is_finite() {
            dx = 0.0;
            dy = 0.0;
        }
        let dist = dx.hypot(dy);
        let max_dp = f64::from(positive_or(self.config.max_prediction_dp, 48.0));
        if dist > max_dp && dist > 1e-6 {
            let scale = max_dp / dist;
            dx *= scale;
            dy *= scale;
        }

        let pred_p = (f64::from(s0.pressure) + vp1 * dt_pred * turn_confidence).clamp(0.0, 1.0);
        Some(PredictedStylusSample {
            x: finite_or((f64::from(s0.x) + dx) as f32, s0.x),
            y: finite_or((f64::from(s0.y) + dy) as f32, s0.y),
            pressure: finite_or(pred_p as f32, s0.pressure),
            speed_dp_per_s: finite_or(speed1 as f32, 0.0),
            confidence: turn_confidence as f32,
        })
    }
}

/// Configuration for [`PalmRejectionFilter`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PalmRejectionConfig {
    /// Grace window (microseconds) after pen lift/hover exit during which touch contacts are still
    /// suppressed (default `300_000 µs` = 300 ms).
    pub post_pen_grace_us: Micros,
    /// Contact major-axis width/height threshold (dp) above which a touch contact is classified as
    /// an accidental palm rest even without an active pen (default `28.0 dp`).
    pub palm_contact_size_dp: f32,
    /// Radius (dp) around the last known pen nib within which post-lift grace-window touch
    /// contacts are rejected even if their reported contact size is small (default `180.0 dp`;
    /// `<= 0.0` disables post-lift proximity rejection).
    pub pen_exclusion_radius_dp: f32,
}

impl PalmRejectionConfig {
    /// Balanced tablet/stylus palm-rejection preset (`300 ms` grace, `28 dp` contact, `180 dp` radius).
    pub const TABLET: Self = Self {
        post_pen_grace_us: Micros(300_000),
        palm_contact_size_dp: 28.0,
        pen_exclusion_radius_dp: 180.0,
    };
}

impl Default for PalmRejectionConfig {
    #[inline]
    fn default() -> Self {
        Self::TABLET
    }
}

/// Zero-allocation `Copy` stylus palm-rejection filter suppressing resting-hand touch contacts
/// while a pen is hovering, actively drawing, or within its post-lift grace window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PalmRejectionFilter {
    config: PalmRejectionConfig,
    pen_active: bool,
    last_pen_us: Micros,
    last_pen_x: f32,
    last_pen_y: f32,
    has_pen_seen: bool,
}

impl Default for PalmRejectionFilter {
    #[inline]
    fn default() -> Self {
        Self::new(PalmRejectionConfig::default())
    }
}

impl PalmRejectionFilter {
    /// Creates a new [`PalmRejectionFilter`] with `config`.
    #[inline]
    pub const fn new(config: PalmRejectionConfig) -> Self {
        Self {
            config,
            pen_active: false,
            last_pen_us: Micros::ZERO,
            last_pen_x: 0.0,
            last_pen_y: 0.0,
            has_pen_seen: false,
        }
    }

    /// Returns `true` when the pen is currently hovering or drawing.
    #[inline]
    pub const fn is_pen_active(&self) -> bool {
        self.pen_active
    }

    /// Resets all pen state.
    #[inline]
    pub fn reset(&mut self) {
        self.pen_active = false;
        self.last_pen_us = Micros::ZERO;
        self.has_pen_seen = false;
    }

    /// Records a stylus hover/down/move sample (marks pen active, preserving monotonic timestamps).
    #[inline]
    pub fn note_pen_active(&mut self, timestamp_us: u64, x: f32, y: f32) {
        self.pen_active = true;
        let ts = Micros(timestamp_us);
        if !self.has_pen_seen || ts >= self.last_pen_us {
            self.last_pen_us = ts;
            self.last_pen_x = finite_or(x, 0.0);
            self.last_pen_y = finite_or(y, 0.0);
        }
        self.has_pen_seen = true;
    }

    /// Records a stylus lift/hover-leave event, starting the `post_pen_grace_us` window.
    #[inline]
    pub fn note_pen_inactive(&mut self, timestamp_us: u64) {
        self.pen_active = false;
        let ts = Micros(timestamp_us);
        if self.has_pen_seen && ts >= self.last_pen_us {
            self.last_pen_us = ts;
        }
    }

    /// Returns `true` when a touch contact at `(x, y)` with reported contact dimensions
    /// `(contact_width, contact_height)` at `timestamp_us` should be **rejected** as a palm.
    #[inline]
    pub fn should_reject_touch(
        &self,
        timestamp_us: u64,
        x: f32,
        y: f32,
        contact_width: f32,
        contact_height: f32,
    ) -> bool {
        let cw = non_negative_or(contact_width, 0.0);
        let ch = non_negative_or(contact_height, 0.0);
        let max_dim = cw.max(ch);
        if max_dim >= positive_or(self.config.palm_contact_size_dp, 28.0) {
            return true;
        }
        if self.pen_active {
            return true;
        }
        if !self.has_pen_seen || timestamp_us < self.last_pen_us.raw() {
            return false;
        }
        let elapsed = timestamp_us - self.last_pen_us.raw();
        if elapsed <= self.config.post_pen_grace_us.raw() {
            let r = non_negative_or(self.config.pen_exclusion_radius_dp, 0.0);
            if r <= 0.0 || !x.is_finite() || !y.is_finite() {
                return false;
            }
            let dx = f64::from(x) - f64::from(self.last_pen_x);
            let dy = f64::from(y) - f64::from(self.last_pen_y);
            if dx.hypot(dy) <= f64::from(r) {
                return true;
            }
        }
        false
    }
}
