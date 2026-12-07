/// Deterministic `nv.slider` range math, IEEE-754 `f32` payload codecs, and style resolution
/// derived from single-source [NvSliderPolicy] (VM and Web safe).
library;

import 'dart:typed_data';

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

/// Default disabled muted RGBA word from [NvSliderPolicy].
int get nvSliderDefaultDisabledRgba => NvSliderPolicy.sliderDisabledRgba;

final ByteData _f32Scratch = ByteData(4);

/// Encodes a slider value as an unsigned 32-bit IEEE-754 `f32` bit pattern (`payload[0]`).
int encodeSliderValueBits(double v) {
  final canonical = v == 0.0 ? 0.0 : v;
  _f32Scratch.setFloat32(0, canonical, Endian.little);
  return _f32Scratch.getUint32(0, Endian.little);
}

/// Decodes an IEEE-754 `f32` payload word into a finite `double`, or `null` for `NaN`/infinity.
double? decodeSliderValueBits(int bits) {
  _f32Scratch.setUint32(0, bits & 0xFFFFFFFF, Endian.little);
  final v = _f32Scratch.getFloat32(0, Endian.little);
  return v.isFinite ? (v == 0.0 ? 0.0 : v) : null;
}

/// Rounds [v] through single-precision `f32` so Dart/JS values match Rust `f32` exactly.
double _toF32(double v) {
  _f32Scratch.setFloat32(0, v, Endian.little);
  final f = _f32Scratch.getFloat32(0, Endian.little);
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

/// Scales the alpha channel of a packed engine RGBA word (`r | g << 8 | b << 16 | a << 24`).
int sliderScaleAlpha(int packedRgba, double factor) {
  final clamped = factor.isFinite ? factor.clamp(0.0, 1.0) : 1.0;
  final alpha = (((packedRgba >>> 24) & 0xFF) * clamped).round().clamp(0, 255);
  return (packedRgba & 0x00FFFFFF) | (alpha << 24);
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

/// Resolves `nv.slider` colors and opacity from [NvSliderPolicy] merged with optional `tint` and
/// `Visual` (`background`, `opacity`) overrides.
NvResolvedSliderStyle resolveSliderStyle({
  bool disabled = false,
  bool coreDisabled = false,
  int? tintRgba,
  int visBackgroundRgba = 0,
  double? explicitOpacity,
}) {
  final effectiveDisabled = disabled || coreDisabled;
  final activeRgba = tintRgba ?? NvSliderPolicy.sliderFillRgba;
  final trackRgba =
      ((visBackgroundRgba >>> 24) & 0xFF) > 0 ? visBackgroundRgba : NvSliderPolicy.sliderTrackRgba;
  final hasExplicitOpacity =
      explicitOpacity != null && explicitOpacity.isFinite && explicitOpacity.clamp(0.0, 1.0) < 1.0;
  final opacity = hasExplicitOpacity
      ? explicitOpacity.clamp(0.0, 1.0).toDouble()
      : (effectiveDisabled ? nvSliderDisabledOpacity : 1.0);
  return NvResolvedSliderStyle(
    activeRgba: activeRgba,
    trackRgba: trackRgba,
    thumbRgba: NvSliderPolicy.sliderThumbRgba,
    thumbBorderRgba: NvSliderPolicy.sliderThumbBorderRgba,
    opacity: opacity,
    hasExplicitOpacity: hasExplicitOpacity,
    effectiveDisabled: effectiveDisabled,
  );
}
