//! ABI events, zero-allocation payload codecs, and pure-Rust range math for [`crate::Slider`].

use nativeview_abi::{EventEnum, NvAbi};

/// Events emitted by the [`crate::Slider`] table (`nv.slider`).
///
/// Inline payload word `payload[0]` carries the IEEE-754 `f32` bits encoded via
/// [`encode_slider_value`].
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, EventEnum, NvAbi)]
#[nativeview_abi(name = "NvSliderEvent", c_prefix = "NV_SLIDER_EVENT_")]
pub enum SliderEvent {
    /// Slider value changed continuously while dragging or stepping (`input` on Web).
    Change = 0,
    /// User finished adjusting the slider value (`change` on Web, pointer release, or key step).
    Commit = 1,
}

/// Encodes a slider `f32` value into a `u32` inline event payload word, canonicalizing `-0.0` to `0.0`.
#[inline]
pub const fn encode_slider_value(v: f32) -> u32 {
    let canonical = if v == 0.0 { 0.0 } else { v };
    canonical.to_bits()
}

/// Decodes a finite `f32` slider value from an inline event payload word, rejecting `NaN`/`inf`
/// and canonicalizing `-0.0` to `0.0`.
#[inline]
pub const fn decode_slider_value(word: u32) -> Option<f32> {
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
pub fn normalize_slider_bounds(min: f32, max: f32) -> (f32, f32) {
    if !min.is_finite() || !max.is_finite() {
        return (0.0, 0.0);
    }
    let lo = min.min(max);
    let hi = min.max(max);
    (if lo == 0.0 { 0.0 } else { lo }, if hi == 0.0 { 0.0 } else { hi })
}

/// Clamps `value` into `[min, max]` and snaps to the `step` grid anchored at `min` (`max` is
/// always reachable). Safe against `NaN`, infinities, non-positive steps, and inverted bounds.
#[inline]
pub fn quantize_slider_value(value: f32, min: f32, max: f32, step: f32) -> f32 {
    let (lo, hi) = normalize_slider_bounds(min, max);
    if !value.is_finite() || hi <= lo {
        return lo;
    }
    let clamped = value.clamp(lo, hi);
    if !step.is_finite() || step <= 0.0 || clamped >= hi {
        return if clamped == 0.0 { 0.0 } else { clamped };
    }
    let lo64 = f64::from(lo);
    let hi64 = f64::from(hi);
    let step64 = f64::from(step);
    let span64 = hi64 - lo64;
    if !span64.is_finite() || step64 < span64 * 1e-7 {
        return if clamped == 0.0 { 0.0 } else { clamped };
    }
    let clamped64 = f64::from(clamped);
    let steps = ((clamped64 - lo64) / step64).round();
    let grid = (lo64 + steps * step64).clamp(lo64, hi64);
    let snapped = if grid < hi64 && (hi64 - clamped64) < (clamped64 - grid).abs() {
        hi
    } else {
        grid as f32
    };
    if snapped == 0.0 { 0.0 } else { snapped }
}

/// Computes normalized `[0.0, 1.0]` progress fraction of `value` within `[min, max]`.
///
/// Safe against `NaN`, infinities, inverted bounds, zero-span ranges, and overflowing spans.
#[inline]
pub fn slider_fraction(value: f32, min: f32, max: f32) -> f32 {
    if !value.is_finite() {
        return 0.0;
    }
    let (lo, hi) = normalize_slider_bounds(min, max);
    if hi <= lo {
        return 0.0;
    }
    let lo64 = f64::from(lo);
    let hi64 = f64::from(hi);
    let span = hi64 - lo64;
    let frac = if span.is_finite() && span > 0.0 {
        (f64::from(value) - lo64) / span
    } else {
        (f64::from(value) * 0.5 - lo64 * 0.5) / (hi64 * 0.5 - lo64 * 0.5)
    };
    let clamped = frac.clamp(0.0, 1.0) as f32;
    if clamped == 0.0 { 0.0 } else { clamped }
}
