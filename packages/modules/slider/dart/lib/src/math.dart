/// Deterministic `nv.slider` range math, IEEE-754 `f32` payload codecs, and style resolution
/// derived from single-source [NvSliderPolicy] (VM and Web safe).
library;

import 'dart:math' as math;

import 'package:nativeview_host/nativeview_host.dart' show f32FromBits, f32ToBits;

import 'nv_slider_fluid_track_policy.generated.dart';
import 'nv_slider_policy.generated.dart';

/// Implicit opacity applied to disabled sliders when `Visual.opacity` is unset.
const double nvSliderDisabledOpacity = 0.5;

/// Default primary-axis slider length in logical px from [NvSliderPolicy].
double get nvSliderDefaultLength => NvSliderPolicy.sliderDefaultLengthPx.toDouble();

/// Default cross-axis slider thickness in logical px from [NvSliderPolicy].
double get nvSliderDefaultThickness => NvSliderPolicy.sliderThicknessPx.toDouble();

/// Default slider rail thickness in logical px from [NvSliderPolicy].
double get nvSliderDefaultRailThickness => NvSliderPolicy.sliderRailThicknessPx.toDouble();

/// Default circular thumb diameter in logical px from [NvSliderPolicy].
double get nvSliderDefaultThumbDiameter => NvSliderPolicy.sliderThumbDiameterPx.toDouble();

/// Default resting fluid capsule track thickness in logical px from [NvSliderPolicy].
double get nvSliderFluidRestThickness => NvSliderPolicy.sliderFluidRestThicknessPx.toDouble();

/// Default expanded fluid capsule track thickness in logical px from [NvSliderPolicy].
double get nvSliderFluidExpandedThickness => NvSliderFluidTrackPolicy.sliderFluidExpandedThicknessPx.toDouble();

/// Default maximum fluid edge rubber-band stretch in logical px from [NvSliderPolicy].
double get nvSliderFluidStretchLimit => NvSliderPolicy.sliderFluidStretchLimitPx.toDouble();

/// Default flanking icon nudge displacement in logical px from [NvSliderPolicy].
double get nvSliderFluidIconNudge => NvSliderFluidTrackPolicy.sliderFluidIconNudgePx.toDouble();

/// Default circular tick mark diameter in logical px from [NvSliderPolicy].
double get nvSliderTickDiameter => NvSliderPolicy.sliderTickDiameterPx.toDouble();

/// Default disabled muted RGBA word from [NvSliderPolicy].
int get nvSliderDefaultDisabledRgba => NvSliderPolicy.sliderDisabledRgba;

/// Default dark-mode inactive track RGBA word (`#334155`, packed `0xAABBGGRR`), matching Skia.
const int nvSliderDarkTrackRgba = 0xFF554133;

/// Default dark-mode thumb border RGBA word (`#475569`, packed `0xAABBGGRR`), matching Skia.
const int nvSliderDarkThumbBorderRgba = 0xFF695547;

/// Encodes a slider value as an unsigned 32-bit IEEE-754 `f32` bit pattern (`payload[0]`).
int encodeSliderValueBits(double v) => f32ToBits(v == 0.0 ? 0.0 : v);

/// Decodes an IEEE-754 `f32` payload word into a finite `double`, or `null` for `NaN`/infinity.
double? decodeSliderValueBits(int bits) {
  final v = f32FromBits(bits);
  return v.isFinite ? (v == 0.0 ? 0.0 : v) : null;
}

/// Rounds [v] through single-precision `f32` so Dart/JS values match Rust `f32` exactly.
double _toF32(double v) {
  final f = f32FromBits(f32ToBits(v));
  return f == 0.0 ? 0.0 : f;
}

/// Normalizes `(min, max)` into a finite ordered pair `(lo, hi)` (mapping non-finite inputs to
/// `(0.0, 0.0)` and swapping inverted bounds).
({double min, double max}) normalizeSliderBounds(double min, double max) {
  if (!min.isFinite || !max.isFinite) {
    return (min: 0.0, max: 0.0);
  }
  final lo = min < max ? min : max;
  final hi = min < max ? max : min;
  return (min: lo == 0.0 ? 0.0 : lo, max: hi == 0.0 ? 0.0 : hi);
}

/// Clamps [value] into `[min, max]` and snaps to the [step] grid anchored at `lo` (`hi` is always
/// reachable), matching `nativeview_slider::quantize_slider_value`.
double quantizeSliderValue(double value, double min, double max, double step) {
  final bounds = normalizeSliderBounds(min, max);
  final lo = bounds.min;
  final hi = bounds.max;
  if (!value.isFinite || hi <= lo) {
    return lo;
  }
  final clamped = value < lo ? lo : (value > hi ? hi : value);
  if (!step.isFinite || step <= 0.0 || clamped >= hi) {
    return clamped == 0.0 ? 0.0 : clamped;
  }
  final span = hi - lo;
  if (!span.isFinite || step < span * 1e-7) {
    return clamped == 0.0 ? 0.0 : clamped;
  }
  final steps = ((clamped - lo) / step).roundToDouble();
  var grid = (lo + steps * step).clamp(lo, hi);
  if (grid < hi && (hi - clamped) < (clamped - grid).abs()) {
    grid = hi;
  }
  return _toF32(grid);
}

/// Computes normalized `[0.0, 1.0]` progress fraction matching `nativeview_slider::slider_fraction`.
double sliderFraction(double value, double min, double max) {
  if (!value.isFinite) {
    return 0.0;
  }
  final bounds = normalizeSliderBounds(min, max);
  final lo = bounds.min;
  final hi = bounds.max;
  if (hi <= lo) {
    return 0.0;
  }
  final span = hi - lo;
  final double frac;
  if (span.isFinite && span > 0.0) {
    frac = (value - lo) / span;
  } else {
    frac = (value * 0.5 - lo * 0.5) / (hi * 0.5 - lo * 0.5);
  }
  final clamped = frac.clamp(0.0, 1.0);
  return clamped == 0.0 ? 0.0 : clamped;
}

/// Computes Apple-style asymptotic rubber-band edge stretch in logical px matching Rust
/// `nativeview_slider::rubber_band_stretch`.
double rubberBandStretch(double overscrollPx, [double? limitPx]) {
  final lim = limitPx ?? nvSliderFluidStretchLimit;
  if (!overscrollPx.isFinite || !lim.isFinite || lim <= 0.0 || overscrollPx == 0.0) {
    return 0.0;
  }
  final c = NvSliderPolicy.sliderFluidRubberBandCoeffMille / 1000.0;
  final absX = overscrollPx.abs();
  final mag = (absX * lim * c) / (lim + c * absX);
  final signed = overscrollPx < 0.0 ? -mag : mag;
  return signed == 0.0 ? 0.0 : signed;
}

/// Computes volume-conserving fluid capsule cross-axis thickness matching Rust
/// `nativeview_slider::fluid_track_thickness`.
double fluidTrackThickness(
  double restingPx,
  double expandedPx,
  double activeT,
  double stretchRatio,
) {
  if (!restingPx.isFinite || !expandedPx.isFinite) {
    return 0.0;
  }
  final t = activeT.isFinite ? activeT.clamp(0.0, 1.0) : 0.0;
  final sr = stretchRatio.isFinite ? stretchRatio.abs().clamp(0.0, 1.0) : 0.0;
  final base = restingPx + (expandedPx - restingPx) * t;
  final thinning = NvSliderFluidTrackPolicy.sliderFluidThinningMille / 1000.0;
  final thickness = base * (1.0 - thinning * sr);
  return thickness < 1.0 ? 1.0 : thickness;
}

/// The number of tick marks drawn for [tickCount], at most [NvSliderPolicy.sliderMaxRenderedTicks].
int sliderRenderedTicks(int tickCount) => math.min(tickCount, NvSliderPolicy.sliderMaxRenderedTicks);

/// Computes normalized `[0.0, 1.0]` neutral anchor fraction when [neutralValue] is non-null & finite.
double? sliderNeutralFraction(double? neutralValue, double min, double max) {
  if (neutralValue == null || !neutralValue.isFinite) {
    return null;
  }
  final bounds = normalizeSliderBounds(min, max);
  if (bounds.max <= bounds.min) {
    return null;
  }
  return sliderFraction(neutralValue, bounds.min, bounds.max);
}

/// Computes normalized `(start, end)` active fill span in `[0.0, 1.0]`.
({double start, double end}) sliderFillSpan(double valueFraction, double? neutralFraction) {
  final v = valueFraction.isFinite ? valueFraction.clamp(0.0, 1.0) : 0.0;
  if (neutralFraction != null && neutralFraction.isFinite) {
    final nc = neutralFraction.clamp(0.0, 1.0);
    return nc <= v ? (start: nc, end: v) : (start: v, end: nc);
  }
  return (start: 0.0, end: v);
}

/// Computes normalized `[0.0, 1.0]` tick position for [index] in [tickCount] evenly spaced ticks.
double sliderTickFraction(int index, int tickCount) {
  if (tickCount < 2) {
    return 0.0;
  }
  final idx = index < 0 ? 0 : (index > tickCount - 1 ? tickCount - 1 : index);
  final frac = idx / (tickCount - 1);
  return frac == 0.0 ? 0.0 : frac;
}

/// Quantizes [value] snapping strictly to [tickCount] ticks when [snapToTicks] && `tickCount >= 2`.
double quantizeSliderTicks(
  double value,
  double min,
  double max,
  double step,
  int tickCount,
  bool snapToTicks,
) {
  if (snapToTicks && tickCount >= 2) {
    final bounds = normalizeSliderBounds(min, max);
    final lo = bounds.min;
    final hi = bounds.max;
    if (!value.isFinite || hi <= lo) {
      return lo;
    }
    final clamped = value < lo ? lo : (value > hi ? hi : value);
    final intervals = (tickCount - 1).toDouble();
    final frac = ((clamped - lo) / (hi - lo)).clamp(0.0, 1.0);
    final idx = (frac * intervals).roundToDouble().clamp(0.0, intervals);
    final snapped = idx >= intervals
        ? hi
        : (idx <= 0.0 ? lo : lo + (hi - lo) * (idx / intervals));
    return _toF32(snapped);
  }
  return quantizeSliderValue(value, min, max, step);
}

/// Returns Flutter `Slider.divisions` when [step] evenly divides `(max - min)` into `[1, 1000]`
/// intervals, or `null` for continuous or non-dividing steps (where `onChanged` still quantizes).
int? sliderDivisions(double min, double max, double step) {
  final bounds = normalizeSliderBounds(min, max);
  final span = bounds.max - bounds.min;
  if (!step.isFinite || step <= 0.0 || !span.isFinite || span <= 0.0) {
    return null;
  }
  final raw = span / step;
  if (!raw.isFinite || raw < 1.0 || raw > 1000.0) {
    return null;
  }
  final rounded = raw.round();
  if ((raw - rounded).abs() > 1e-4) {
    return null;
  }
  return rounded;
}

/// Resolved colors (packed engine RGBA) and opacity for one standalone `nv.slider`.
final class NvResolvedSliderStyle {
  const NvResolvedSliderStyle({
    required this.activeRgba,
    required this.trackRgba,
    required this.thumbRgba,
    required this.thumbBorderRgba,
    required this.opacity,
    required this.hasExplicitOpacity,
    required this.effectiveDisabled,
  });

  final int activeRgba;
  final int trackRgba;
  final int thumbRgba;
  final int thumbBorderRgba;
  final double opacity;
  final bool hasExplicitOpacity;
  final bool effectiveDisabled;

  @override
  bool operator ==(Object other) =>
      other is NvResolvedSliderStyle &&
      other.activeRgba == activeRgba &&
      other.trackRgba == trackRgba &&
      other.thumbRgba == thumbRgba &&
      other.thumbBorderRgba == thumbBorderRgba &&
      other.opacity == opacity &&
      other.hasExplicitOpacity == hasExplicitOpacity &&
      other.effectiveDisabled == effectiveDisabled;

  @override
  int get hashCode => Object.hash(
        activeRgba,
        trackRgba,
        thumbRgba,
        thumbBorderRgba,
        opacity,
        hasExplicitOpacity,
        effectiveDisabled,
      );
}

/// Resolves `nv.slider` colors and opacity from [NvSliderPolicy] merged with optional `tint`,
/// `Visual` (`background`, `opacity`) overrides, and [dark] color-scheme defaults.
NvResolvedSliderStyle resolveSliderStyle({
  bool disabled = false,
  bool coreDisabled = false,
  int? tintRgba,
  int visBackgroundRgba = 0,
  double? explicitOpacity,
  bool dark = false,
}) {
  final effectiveDisabled = disabled || coreDisabled;
  final activeRgba = tintRgba ?? NvSliderPolicy.sliderFillRgba;
  final trackRgba = ((visBackgroundRgba >>> 24) & 0xFF) > 0
      ? visBackgroundRgba
      : (dark ? nvSliderDarkTrackRgba : NvSliderPolicy.sliderTrackRgba);
  final thumbBorderRgba = dark ? nvSliderDarkThumbBorderRgba : NvSliderPolicy.sliderThumbBorderRgba;
  final hasExplicitOpacity =
      explicitOpacity != null && explicitOpacity.isFinite && explicitOpacity.clamp(0.0, 1.0) < 1.0;
  final opacity = hasExplicitOpacity
      ? explicitOpacity.clamp(0.0, 1.0).toDouble()
      : (effectiveDisabled ? nvSliderDisabledOpacity : 1.0);
  return NvResolvedSliderStyle(
    activeRgba: activeRgba,
    trackRgba: trackRgba,
    thumbRgba: NvSliderPolicy.sliderThumbRgba,
    thumbBorderRgba: thumbBorderRgba,
    opacity: opacity,
    hasExplicitOpacity: hasExplicitOpacity,
    effectiveDisabled: effectiveDisabled,
  );
}
