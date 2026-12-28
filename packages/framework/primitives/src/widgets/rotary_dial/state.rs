//! Pure `Copy`, zero-allocation value ↔ angle mapping, keyboard stepping, and snapshot types for
//! [`super::Root`].

use core::f32::consts::{FRAC_PI_2, FRAC_PI_4, TAU};

use nativeview_gestures::{
    AngularBounds, AngularDetents, AngularDragConfig, AngularDragPhase, AngularDragSample,
    DEFAULT_ANGULAR_MIN_RADIUS,
};

/// Default start angle for a bounded rotary dial: `135°` (`3π/4`, bottom-left 7:30 position in
/// screen polar coordinates where `0` is 3 o'clock and positive angles sweep clockwise).
pub const DEFAULT_DIAL_START_ANGLE_RAD: f32 = 3.0 * FRAC_PI_4;

/// Default angular sweep for a bounded rotary dial: `270°` (`3π/2`, clockwise from 7:30 through
/// 9 o'clock `±π` and 12 o'clock to 4:30).
pub const DEFAULT_DIAL_SWEEP_ANGLE_RAD: f32 = 3.0 * FRAC_PI_2;

/// Pure value-to-angle mapping and physics policy for a headless rotary dial.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RotaryDialMapping {
    /// Minimum value in bounded mode.
    pub min: f64,
    /// Maximum value in bounded mode.
    pub max: f64,
    /// Discrete value step (`<= 0.0` = continuous).
    pub step: f64,
    /// When `true`, rotates continuously across multiple turns without hard ends.
    pub unbounded: bool,
    /// Value delta represented by one full `2π` rotation in unbounded mode.
    pub value_per_turn: f64,
    /// Start angle in radians (bounded mode).
    pub start_angle_rad: f32,
    /// Clockwise sweep span in radians (bounded mode, `> 0`).
    pub sweep_angle_rad: f32,
    /// Optional number of equal detent intervals (across the sweep in bounded mode, or per full
    /// `2π` turn in unbounded mode).
    pub detent_count: Option<u32>,
    /// Apply Apple-style rubber-band resistance past ends in bounded mode.
    pub rubber_band: bool,
    /// Enable inertial coasting after release.
    pub inertia: bool,
    /// Center dead-zone radius in logical dp.
    pub min_radius: f32,
}

impl Default for RotaryDialMapping {
    #[inline]
    fn default() -> Self {
        Self {
            min: 0.0,
            max: 100.0,
            step: 1.0,
            unbounded: false,
            value_per_turn: 360.0,
            start_angle_rad: DEFAULT_DIAL_START_ANGLE_RAD,
            sweep_angle_rad: DEFAULT_DIAL_SWEEP_ANGLE_RAD,
            detent_count: None,
            rubber_band: true,
            inertia: true,
            min_radius: DEFAULT_ANGULAR_MIN_RADIUS,
        }
    }
}

impl RotaryDialMapping {
    /// Returns sanitized `(min, max)` with `min <= max`.
    #[inline]
    pub fn bounds_range(self) -> (f64, f64) {
        if self.min.is_finite() && self.max.is_finite() {
            (self.min.min(self.max), self.min.max(self.max))
        } else {
            (0.0, 100.0)
        }
    }

    /// Returns a positive finite angular sweep (radians).
    #[inline]
    pub fn sweep_rad(self) -> f32 {
        if self.sweep_angle_rad.is_finite() && self.sweep_angle_rad.abs() > 1e-3 {
            self.sweep_angle_rad.abs()
        } else {
            DEFAULT_DIAL_SWEEP_ANGLE_RAD
        }
    }

    /// Returns the sanitized start angle (radians).
    #[inline]
    pub fn start_rad(self) -> f32 {
        if self.start_angle_rad.is_finite() {
            self.start_angle_rad
        } else {
            DEFAULT_DIAL_START_ANGLE_RAD
        }
    }

    /// Returns the end angle (`start_rad + sweep_rad`) for bounded dials.
    #[inline]
    pub fn end_rad(self) -> f32 {
        self.start_rad() + self.sweep_rad()
    }

    /// Midpoint angle of a bounded arc (used as reference when `jump_on_press` is enabled).
    #[inline]
    pub fn mid_rad(self) -> f32 {
        self.start_rad() + self.sweep_rad() * 0.5
    }

    /// Validated `value_per_turn` for unbounded mode.
    #[inline]
    pub fn valid_value_per_turn(self) -> f64 {
        if self.value_per_turn.is_finite() && self.value_per_turn.abs() > 1e-9 {
            self.value_per_turn
        } else {
            360.0
        }
    }

    /// Clamps (in bounded mode) and quantizes `raw` to `step` when `step > 0`.
    #[inline]
    pub fn quantize(self, raw: f64) -> f64 {
        let mut v = if raw.is_finite() { raw } else { 0.0 };
        if !self.unbounded {
            let (lo, hi) = self.bounds_range();
            v = v.clamp(lo, hi);
            if self.step.is_finite() && self.step > 0.0 && hi > lo {
                let k = ((v - lo) / self.step).round();
                let snapped = (lo + k * self.step).clamp(lo, hi);
                // Allow reaching `hi` even when `step` does not evenly divide `hi - lo`.
                v = if (hi - v).abs() < (snapped - v).abs() {
                    hi
                } else {
                    snapped
                };
            }
        } else if self.step.is_finite() && self.step > 0.0 {
            v = (v / self.step).round() * self.step;
        }
        if v == 0.0 { 0.0 } else { v }
    }

    /// Maps a domain `value` to its corresponding unwrapped angle in radians.
    #[inline]
    pub fn angle_for_value(self, value: f64) -> f32 {
        let v = if value.is_finite() { value } else { 0.0 };
        if self.unbounded {
            let vpt = self.valid_value_per_turn();
            ((v / vpt) * core::f64::consts::TAU) as f32
        } else {
            let (lo, hi) = self.bounds_range();
            let span = hi - lo;
            let frac = if span > 0.0 {
                ((v - lo) / span).clamp(0.0, 1.0)
            } else {
                0.0
            };
            self.start_rad() + (frac as f32) * self.sweep_rad()
        }
    }

    /// Maps an unwrapped angle (radians) to a domain value (clamped & quantized in bounded mode).
    #[inline]
    pub fn value_for_angle(self, angle_rad: f32) -> f64 {
        let a = if angle_rad.is_finite() {
            angle_rad
        } else {
            0.0
        };
        if self.unbounded {
            let vpt = self.valid_value_per_turn();
            let raw = (f64::from(a) / core::f64::consts::TAU) * vpt;
            self.quantize(raw)
        } else {
            let (lo, hi) = self.bounds_range();
            let sweep = f64::from(self.sweep_rad());
            let frac = ((f64::from(a) - f64::from(self.start_rad())) / sweep).clamp(0.0, 1.0);
            self.quantize(lo + frac * (hi - lo))
        }
    }

    /// Normalized progress ratio for visual rendering:
    /// - Bounded mode: `(angle - start) / sweep` (may briefly lie outside `[0, 1]` during
    ///   rubber-band overscroll).
    /// - Unbounded mode: wrapped phase in `[0, 1)`.
    #[inline]
    pub fn ratio_for_angle(self, angle_rad: f32) -> f32 {
        let a = if angle_rad.is_finite() {
            angle_rad
        } else {
            0.0
        };
        if self.unbounded {
            nativeview_gestures::wrap_angle_0_tau(a) / TAU
        } else {
            (a - self.start_rad()) / self.sweep_rad()
        }
    }

    /// Builds the matching [`AngularDragConfig`] for `nativeview-gestures`.
    #[inline]
    pub fn angular_config(self, reduced_motion: bool) -> AngularDragConfig {
        let bounds = if self.unbounded {
            AngularBounds::unbounded()
        } else if self.rubber_band {
            AngularBounds::bounded_apple(self.start_rad(), self.end_rad())
        } else {
            AngularBounds::bounded(self.start_rad(), self.end_rad())
        };

        let detents = self.detent_count.filter(|&n| n > 0).map(|count| {
            if self.unbounded {
                AngularDetents::divisions(count, 0.0, TAU)
            } else {
                AngularDetents::divisions(count, self.start_rad(), self.sweep_rad())
            }
        });

        AngularDragConfig::new()
            .min_radius(if self.min_radius.is_finite() && self.min_radius >= 0.0 {
                self.min_radius
            } else {
                DEFAULT_ANGULAR_MIN_RADIUS
            })
            .bounds(bounds)
            .detents(detents)
            .inertia(self.inertia)
            .reduced_motion(reduced_motion)
    }

    /// Steps `current` by `delta_steps` increments (respecting `step`, `detent_count`, and bounds).
    #[inline]
    pub fn step_by(self, current: f64, delta_steps: i32) -> f64 {
        let cur = if current.is_finite() { current } else { 0.0 };
        let step_unit = if self.step.is_finite() && self.step > 0.0 {
            self.step
        } else if let Some(n) = self.detent_count.filter(|&n| n > 0) {
            if self.unbounded {
                self.valid_value_per_turn() / f64::from(n)
            } else {
                let (lo, hi) = self.bounds_range();
                (hi - lo) / f64::from(n)
            }
        } else if self.unbounded {
            self.valid_value_per_turn() / 24.0
        } else {
            let (lo, hi) = self.bounds_range();
            (hi - lo) / 100.0
        };
        self.quantize(cur + f64::from(delta_steps) * step_unit)
    }
}

/// Semantic keyboard intent on a rotary dial (`Arrow*`, `PageUp`/`PageDown`, `Home`/`End`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RotaryDialKeyAction {
    /// Relative step adjustment by the signed number of steps.
    Steps(i32),
    /// Jump to minimum value (or `0.0` in unbounded mode).
    ToMin,
    /// Jump to maximum value (bounded mode only).
    ToMax,
}

/// Maps a W3C keyboard key name into a [`RotaryDialKeyAction`] (RTL-aware on horizontal arrows).
#[inline]
pub fn parse_rotary_dial_key(
    key: &str,
    is_rtl: bool,
    page_steps: i32,
) -> Option<RotaryDialKeyAction> {
    let page = page_steps.max(1);
    match key {
        "ArrowUp" => Some(RotaryDialKeyAction::Steps(1)),
        "ArrowDown" => Some(RotaryDialKeyAction::Steps(-1)),
        "ArrowRight" => Some(RotaryDialKeyAction::Steps(if is_rtl { -1 } else { 1 })),
        "ArrowLeft" => Some(RotaryDialKeyAction::Steps(if is_rtl { 1 } else { -1 })),
        "PageUp" => Some(RotaryDialKeyAction::Steps(page)),
        "PageDown" => Some(RotaryDialKeyAction::Steps(-page)),
        "Home" => Some(RotaryDialKeyAction::ToMin),
        "End" => Some(RotaryDialKeyAction::ToMax),
        _ => None,
    }
}

/// Reactive state snapshot exposed to descendants via [`super::use_rotary_dial`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RotaryDialSnapshot {
    /// Current numeric value.
    pub value: f64,
    /// Visual progress ratio (may lie slightly outside `[0.0, 1.0]` during rubber-band overscroll).
    pub ratio: f32,
    /// Clamped progress ratio in `[0.0, 1.0]`.
    pub clamped_ratio: f32,
    /// Unwrapped cumulative visual angle (radians).
    pub angle_rad: f32,
    /// Wrapped visual angle in `[0, 2π)`.
    pub wrapped_angle_rad: f32,
    /// Signed full rotations completed.
    pub turns: i32,
    /// Current angular velocity (rad/s).
    pub velocity_rad_s: f32,
    /// Signed rubber-band overscroll beyond bounds (radians).
    pub overscroll_rad: f32,
    /// Current nearest detent index (if detents configured).
    pub detent_index: Option<i32>,
    /// Current gesture/physics phase.
    pub phase: AngularDragPhase,
    /// `true` while actively dragged by a pointer.
    pub dragging: bool,
    /// `true` while coasting or spring-settling.
    pub animating: bool,
    /// `true` when interaction is disabled.
    pub disabled: bool,
}

impl RotaryDialSnapshot {
    /// Constructs a resting snapshot from a mapping and numeric value.
    #[inline]
    pub fn from_value(mapping: RotaryDialMapping, value: f64, disabled: bool) -> Self {
        let angle_rad = mapping.angle_for_value(value);
        let ratio = mapping.ratio_for_angle(angle_rad);
        let detent_index = mapping
            .angular_config(false)
            .detents
            .map(|d| d.index_for(angle_rad));
        Self {
            value,
            ratio,
            clamped_ratio: ratio.clamp(0.0, 1.0),
            angle_rad,
            wrapped_angle_rad: nativeview_gestures::wrap_angle_0_tau(angle_rad),
            turns: nativeview_gestures::signed_turns(angle_rad),
            velocity_rad_s: 0.0,
            overscroll_rad: 0.0,
            detent_index,
            phase: AngularDragPhase::Idle,
            dragging: false,
            animating: false,
            disabled,
        }
    }

    /// Updates from a live [`AngularDragSample`].
    #[inline]
    pub fn from_sample(
        mapping: RotaryDialMapping,
        value: f64,
        sample: AngularDragSample,
        disabled: bool,
    ) -> Self {
        let ratio = mapping.ratio_for_angle(sample.angle_rad);
        Self {
            value,
            ratio,
            clamped_ratio: ratio.clamp(0.0, 1.0),
            angle_rad: sample.angle_rad,
            wrapped_angle_rad: sample.wrapped_angle_rad,
            turns: sample.turns,
            velocity_rad_s: sample.velocity_rad_s,
            overscroll_rad: sample.overscroll_rad,
            detent_index: sample.detent_index.map(|d| d.raw()),
            phase: sample.phase,
            dragging: sample.phase == AngularDragPhase::Dragging,
            animating: sample.animating,
            disabled,
        }
    }
}
