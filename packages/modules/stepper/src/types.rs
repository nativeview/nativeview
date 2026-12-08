//! ABI events, zero-allocation `f32` payload codecs, and bounded/wrapping step math for
//! [`crate::Stepper`].

use nativeview_abi::{EventEnum, NvAbi};

/// Events emitted by the [`crate::Stepper`] table (`nv.stepper`).
///
/// Inline payload word `payload[0]` carries the IEEE-754 `f32` bits encoded via
/// [`encode_stepper_value`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EventEnum, NvAbi)]
#[nativeview_abi(name = "NvStepperEvent", c_prefix = "NV_STEPPER_EVENT_")]
pub enum StepperEvent {
    /// Stepper value changed (button click, autorepeat tick, or key step).
    Change = 0,
    /// User finished adjusting the stepper value (click completion, release, or key step).
    Commit = 1,
}

/// Encodes a stepper `f32` value into a `u32` inline event payload word, canonicalizing `-0.0` to
/// `0.0`.
#[inline]
pub const fn encode_stepper_value(v: f32) -> u32 {
    let canonical = if v == 0.0 { 0.0 } else { v };
    canonical.to_bits()
}

/// Decodes a finite `f32` stepper value from an inline event payload word, rejecting `NaN`/`inf`
/// and canonicalizing `-0.0` to `0.0`.
#[inline]
pub const fn decode_stepper_value(word: u32) -> Option<f32> {
    let v = f32::from_bits(word);
    if v.is_finite() {
        Some(if v == 0.0 { 0.0 } else { v })
    } else {
        None
    }
}

/// Normalizes `(min, max)` into a finite ordered pair `(lo, hi)` (mapping non-finite bounds to
/// `(0.0, 0.0)` and swapping inverted bounds).
#[inline]
pub fn normalize_stepper_bounds(min: f32, max: f32) -> (f32, f32) {
    if !min.is_finite() || !max.is_finite() {
        return (0.0, 0.0);
    }
    let lo = min.min(max);
    let hi = min.max(max);
    (if lo == 0.0 { 0.0 } else { lo }, if hi == 0.0 { 0.0 } else { hi })
}

/// Normalizes `step`, falling back to `1.0` for non-finite or non-positive values.
#[inline]
pub fn normalize_stepper_step(step: f32) -> f32 {
    if step.is_finite() && step > 0.0 {
        step
    } else {
        1.0
    }
}

/// Clamps `value` into normalized `[min, max]`, mapping non-finite values to `lo`.
#[inline]
pub fn clamp_stepper_value(value: f32, min: f32, max: f32) -> f32 {
    let (lo, hi) = normalize_stepper_bounds(min, max);
    if !value.is_finite() || hi <= lo {
        return lo;
    }
    let clamped = value.clamp(lo, hi);
    if clamped == 0.0 { 0.0 } else { clamped }
}

/// Steps `current` by `delta_steps * normalize_stepper_step(step)` within normalized `[min, max]`.
///
/// When `wraps` is `true`, stepping above `max` wraps to `min` and stepping below `min` wraps to
/// `max`. Returns `None` when `delta_steps == 0`, the range is empty (`max <= min`), or clamping
/// produces zero change (so boundary clicks never emit spurious events).
#[inline]
pub fn step_stepper_value(
    current: f32,
    min: f32,
    max: f32,
    step: f32,
    wraps: bool,
    delta_steps: i32,
) -> Option<f32> {
    if delta_steps == 0 {
        return None;
    }
    let (lo, hi) = normalize_stepper_bounds(min, max);
    if hi <= lo {
        return None;
    }
    let cur = clamp_stepper_value(current, lo, hi);
    let st = normalize_stepper_step(step);
    let lo64 = f64::from(lo);
    let hi64 = f64::from(hi);
    let cur64 = f64::from(cur);
    let raw = cur64 + f64::from(delta_steps) * f64::from(st);
    let next64 = if delta_steps > 0 {
        if raw > hi64 {
            if wraps { lo64 } else { hi64 }
        } else {
            raw.clamp(lo64, hi64)
        }
    } else if raw < lo64 {
        if wraps { hi64 } else { lo64 }
    } else {
        raw.clamp(lo64, hi64)
    };
    let next = next64 as f32;
    let canonical = if next == 0.0 { 0.0 } else { next };
    if canonical == cur {
        None
    } else {
        Some(canonical)
    }
}

/// Returns `true` when decrementing from `current` is currently permitted.
#[inline]
pub fn can_decrement(current: f32, min: f32, max: f32, wraps: bool, disabled: bool) -> bool {
    if disabled {
        return false;
    }
    let (lo, hi) = normalize_stepper_bounds(min, max);
    if hi <= lo {
        return false;
    }
    wraps || clamp_stepper_value(current, lo, hi) > lo
}

/// Returns `true` when incrementing from `current` is currently permitted.
#[inline]
pub fn can_increment(current: f32, min: f32, max: f32, wraps: bool, disabled: bool) -> bool {
    if disabled {
        return false;
    }
    let (lo, hi) = normalize_stepper_bounds(min, max);
    if hi <= lo {
        return false;
    }
    wraps || clamp_stepper_value(current, lo, hi) < hi
}

/// Resolves RTL-aware stepper keyboard navigation (`ArrowUp`, `ArrowDown`, `ArrowLeft`,
/// `ArrowRight`, `Home`, `End`) to the next value, or `None` when unhandled or unchanged.
#[inline]
pub fn resolve_stepper_nav_key(
    key: &str,
    current: f32,
    min: f32,
    max: f32,
    step: f32,
    wraps: bool,
    is_rtl: bool,
) -> Option<f32> {
    match key {
        "ArrowUp" => step_stepper_value(current, min, max, step, wraps, 1),
        "ArrowDown" => step_stepper_value(current, min, max, step, wraps, -1),
        "ArrowRight" => {
            step_stepper_value(current, min, max, step, wraps, if is_rtl { -1 } else { 1 })
        }
        "ArrowLeft" => {
            step_stepper_value(current, min, max, step, wraps, if is_rtl { 1 } else { -1 })
        }
        "Home" => {
            let (lo, hi) = normalize_stepper_bounds(min, max);
            if hi <= lo {
                return None;
            }
            let cur = clamp_stepper_value(current, lo, hi);
            (lo != cur).then_some(lo)
        }
        "End" => {
            let (lo, hi) = normalize_stepper_bounds(min, max);
            if hi <= lo {
                return None;
            }
            let cur = clamp_stepper_value(current, lo, hi);
            (hi != cur).then_some(hi)
        }
        _ => None,
    }
}
