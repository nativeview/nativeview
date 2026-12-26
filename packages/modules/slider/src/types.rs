//! ABI events, style enum, zero-allocation payload codecs, and pure-Rust range/fluid math for
//! [`crate::Slider`].

use nativeview_abi::{EventEnum, NvAbi};
use nativeview_store::WordEnum;

use crate::policy::{
    SLIDER_FLUID_RUBBER_BAND_COEFF_MILLE, SLIDER_FLUID_THINNING_MILLE, slider_fluid_stretch_limit,
};

/// Visual and interaction style of a [`crate::Slider`] node (`nv.slider`).
///
/// Wire discriminants `0..=1` are mirrored into foreign host headers via `nv codegen abi`.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, WordEnum, NvAbi)]
#[nativeview_abi(name = "NvSliderStyle", c_prefix = "NV_SLIDER_STYLE_")]
pub enum SliderStyle {
    /// Standard platform slider with a thumb handle.
    #[default]
    Default = 0,
    /// Thumbless fluid capsule track that expands on press and rubber-band stretches at bounds.
    ///
    /// Uses `UISliderStyleThumbless` on iOS/visionOS 26+, `.sliderThumbVisibility(.hidden)` on
    /// SwiftUI 26+, and the engine's fluid track renderer/physics on all other platforms.
    Fluid = 1,
}

nativeview_abi::impl_variant_cases!(SliderStyle => Default, Fluid);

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
    /// Signed fluid edge overscroll displacement in logical px (`< 0` past `min`, `> 0` past
    /// `max`, `0.0` once released/settled).
    Stretch = 2,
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

/// Computes Apple-style asymptotic rubber-band edge stretch in logical px for a signed
/// `overscroll_px` past the slider bounds (`< 0` past `min`, `> 0` past `max`).
///
/// Strictly bounded in `(-limit_px, limit_px)` and returns `0.0` for non-finite or non-positive
/// `limit_px`. Uses the classic `f(x, d) = (x * d * c) / (d + c * x)` curve (`c = 0.55`).
#[inline]
pub fn rubber_band_stretch(overscroll_px: f32, limit_px: f32) -> f32 {
    if !overscroll_px.is_finite() || !limit_px.is_finite() || limit_px <= 0.0 || overscroll_px == 0.0
    {
        return 0.0;
    }
    let c = SLIDER_FLUID_RUBBER_BAND_COEFF_MILLE as f64 / 1000.0;
    let abs_x = f64::from(overscroll_px).abs();
    let d = f64::from(limit_px);
    let mag = (abs_x * d * c) / (d + c * abs_x);
    let signed = if overscroll_px < 0.0 { -mag } else { mag } as f32;
    if signed == 0.0 { 0.0 } else { signed }
}

/// Computes the fluid capsule cross-axis thickness in logical px given resting/expanded sizes,
/// interaction progress `active_t` in `[0.0, 1.0]`, and normalized edge stretch ratio
/// `stretch_ratio = (stretch_px / limit_px)` in `[-1.0, 1.0]`.
///
/// Applies subtle volume-conserving cross-axis thinning (up to 14%) while rubber-banding at bounds.
#[inline]
pub fn fluid_track_thickness(
    resting_px: f32,
    expanded_px: f32,
    active_t: f32,
    stretch_ratio: f32,
) -> f32 {
    if !resting_px.is_finite() || !expanded_px.is_finite() {
        return 0.0;
    }
    let t = if active_t.is_finite() { active_t.clamp(0.0, 1.0) } else { 0.0 };
    let sr = if stretch_ratio.is_finite() { stretch_ratio.abs().clamp(0.0, 1.0) } else { 0.0 };
    let base = resting_px + (expanded_px - resting_px) * t;
    let thinning = SLIDER_FLUID_THINNING_MILLE as f32 / 1000.0;
    let thickness = (base * (1.0 - thinning * sr)).max(1.0);
    if thickness == 0.0 { 0.0 } else { thickness }
}

/// Maps a signed fluid `stretch_px` to a flanking icon nudge translation in logical px, clamped to
/// `[-max_nudge_px, max_nudge_px]`.
#[inline]
pub fn fluid_icon_nudge(stretch_px: f32, limit_px: f32, max_nudge_px: f32) -> f32 {
    let lim = if limit_px.is_finite() && limit_px > 0.0 {
        limit_px
    } else {
        slider_fluid_stretch_limit()
    };
    if !stretch_px.is_finite() || !max_nudge_px.is_finite() || max_nudge_px <= 0.0 || lim <= 0.0 {
        return 0.0;
    }
    let ratio = (stretch_px / lim).clamp(-1.0, 1.0);
    let nudge = ratio * max_nudge_px;
    if nudge == 0.0 { 0.0 } else { nudge }
}

/// Computes the normalized `[0.0, 1.0]` neutral anchor fraction when `neutral_value` is `Some` and
/// finite within a valid `[min, max]` span.
#[inline]
pub fn slider_neutral_fraction(neutral_value: Option<f32>, min: f32, max: f32) -> Option<f32> {
    let nv = neutral_value?;
    if !nv.is_finite() {
        return None;
    }
    let (lo, hi) = normalize_slider_bounds(min, max);
    if hi <= lo {
        return None;
    }
    Some(slider_fraction(nv, lo, hi))
}

/// Computes the normalized `(start, end)` active fill segment in `[0.0, 1.0]` for `value_fraction`
/// and optional `neutral_fraction`.
///
/// When `neutral_fraction` is `None`, fills `[0.0, value_fraction]`. When `Some(n)`, fills
/// `[min(n, v), max(n, v)]` (bidirectional fill anchored at `n`).
#[inline]
pub fn slider_fill_span(value_fraction: f32, neutral_fraction: Option<f32>) -> (f32, f32) {
    let v = if value_fraction.is_finite() { value_fraction.clamp(0.0, 1.0) } else { 0.0 };
    match neutral_fraction {
        Some(n) if n.is_finite() => {
            let nc = n.clamp(0.0, 1.0);
            if nc <= v { (nc, v) } else { (v, nc) }
        }
        _ => (0.0, v),
    }
}

/// Computes the normalized `[0.0, 1.0]` position of tick `index` within `tick_count` evenly spaced
/// ticks (`tick_count >= 2`). Returns `0.0` when `tick_count < 2`.
#[inline]
pub fn slider_tick_fraction(index: u16, tick_count: u16) -> f32 {
    if tick_count < 2 {
        return 0.0;
    }
    let idx = index.min(tick_count - 1);
    let frac = (f64::from(idx) / f64::from(tick_count - 1)) as f32;
    if frac == 0.0 { 0.0 } else { frac }
}

/// Quantizes `value` into `[min, max]`, snapping strictly to `tick_count` evenly spaced ticks when
/// `snap_to_ticks && tick_count >= 2`, or falling back to [`quantize_slider_value`] otherwise.
#[inline]
pub fn quantize_slider_ticks(
    value: f32,
    min: f32,
    max: f32,
    step: f32,
    tick_count: u16,
    snap_to_ticks: bool,
) -> f32 {
    if snap_to_ticks && tick_count >= 2 {
        let (lo, hi) = normalize_slider_bounds(min, max);
        if !value.is_finite() || hi <= lo {
            return lo;
        }
        let clamped = value.clamp(lo, hi);
        let intervals = f64::from(tick_count - 1);
        let lo64 = f64::from(lo);
        let hi64 = f64::from(hi);
        let frac = ((f64::from(clamped) - lo64) / (hi64 - lo64)).clamp(0.0, 1.0);
        let idx = (frac * intervals).round().clamp(0.0, intervals);
        let snapped = if idx >= intervals {
            hi
        } else if idx <= 0.0 {
            lo
        } else {
            (lo64 + (hi64 - lo64) * (idx / intervals)) as f32
        };
        return if snapped == 0.0 { 0.0 } else { snapped };
    }
    quantize_slider_value(value, min, max, step)
}
