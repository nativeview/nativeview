/// Pure-Dart style resolution for `nv.segmented_control`, derived from single-source
/// [NvSegmentedControlPolicy] merged with optional `tint`, `Visual`, `Visual.color_scheme`,
/// and `Typography` overrides (VM and Web safe).
library;

import 'nv_segmented_control_policy.generated.dart';

/// Default control height in logical px from [NvSegmentedControlPolicy].
double get nvSegmentedControlDefaultHeight =>
    NvSegmentedControlPolicy.segmentedControlDefaultHeightPx.toDouble();

/// Minimum segment width in logical px from [NvSegmentedControlPolicy].
double get nvSegmentedControlMinSegmentWidth =>
    NvSegmentedControlPolicy.segmentedControlMinSegmentWidthPx.toDouble();

/// Horizontal padding inside each segment in logical px from [NvSegmentedControlPolicy].
double get nvSegmentedControlSegmentPaddingX =>
    NvSegmentedControlPolicy.segmentedControlSegmentPaddingXPx.toDouble();

/// Outer track corner radius in logical px from [NvSegmentedControlPolicy].
double get nvSegmentedControlOuterRadius =>
    NvSegmentedControlPolicy.segmentedControlOuterRadiusPx.toDouble();

/// Active selection pill corner radius in logical px from [NvSegmentedControlPolicy].
double get nvSegmentedControlPillRadius =>
    NvSegmentedControlPolicy.segmentedControlPillRadiusPx.toDouble();

/// Inner inset between outer track edge and active pill in logical px from [NvSegmentedControlPolicy].
double get nvSegmentedControlInnerInset =>
    NvSegmentedControlPolicy.segmentedControlInnerInsetPx.toDouble();

/// Disabled opacity multiplier in `[0.0, 1.0]` from [NvSegmentedControlPolicy].
double get nvSegmentedControlDisabledOpacity =>
    NvSegmentedControlPolicy.segmentedControlDisabledAlphaPct / 100.0;

/// Scheme-aware track background RGBA word from [NvSegmentedControlPolicy].
int nvSegmentedControlTrackRgba({bool dark = false}) =>
    NvSegmentedControlPolicy.segmentedControlTrackRgba[dark ? 1 : 0];

/// Scheme-aware active pill background RGBA word from [NvSegmentedControlPolicy].
int nvSegmentedControlPillRgba({bool dark = false}) =>
    NvSegmentedControlPolicy.segmentedControlPillRgba[dark ? 1 : 0];

/// Scheme-aware track border and divider RGBA word from [NvSegmentedControlPolicy].
int nvSegmentedControlBorderRgba({bool dark = false}) =>
    NvSegmentedControlPolicy.segmentedControlBorderRgba[dark ? 1 : 0];

/// Scheme-aware segment label text RGBA word from [NvSegmentedControlPolicy].
int nvSegmentedControlTextRgba({bool dark = false}) =>
    NvSegmentedControlPolicy.segmentedControlTextRgba[dark ? 1 : 0];

/// Scheme-aware default accent tint RGBA word from [NvSegmentedControlPolicy].
int nvSegmentedControlAccentRgba({bool dark = false}) =>
    NvSegmentedControlPolicy.segmentedControlAccentRgba[dark ? 1 : 0];

/// Returns high-contrast dark (`#0F172A`) or white (`#FFFFFF`) text RGBA for a given fill RGBA,
/// alpha-compositing translucent fills over [underRgba] before computing luminance.
int contrastingSegmentTextRgba(int bgRgba, {int underRgba = 0xFFFFFFFF}) {
  final a = (bgRgba >>> 24) & 0xFF;
  final inv = 255 - a;
  final r = ((bgRgba & 0xFF) * a + (underRgba & 0xFF) * inv + 127) ~/ 255;
  final g = (((bgRgba >>> 8) & 0xFF) * a + ((underRgba >>> 8) & 0xFF) * inv + 127) ~/ 255;
  final b = (((bgRgba >>> 16) & 0xFF) * a + ((underRgba >>> 16) & 0xFF) * inv + 127) ~/ 255;
  final luma = (r * 299 + g * 587 + b * 114) ~/ 1000;
  return luma >= 150 ? 0xFF2A170F : 0xFFFFFFFF;
}

/// Resolved colors (packed engine RGBA), geometry, and opacity for one standalone
/// `nv.segmented_control`.
final class NvResolvedSegmentedControlStyle {
  const NvResolvedSegmentedControlStyle({
    required this.trackRgba,
    required this.pillRgba,
    required this.borderRgba,
    required this.textRgba,
    required this.selectedTextRgba,
    required this.accentRgba,
    required this.borderWidth,
    required this.outerRadius,
    required this.pillRadius,
    required this.innerInset,
    required this.opacity,
    required this.hasExplicitBg,
    required this.hasExplicitBorder,
    required this.hasExplicitOpacity,
    required this.hasTint,
    required this.effectiveDisabled,
  });

  final int trackRgba;
  final int pillRgba;
  final int borderRgba;
  final int textRgba;
  final int selectedTextRgba;
  final int accentRgba;
  final double borderWidth;
  final double outerRadius;
  final double pillRadius;
  final double innerInset;
  final double opacity;
  final bool hasExplicitBg;
  final bool hasExplicitBorder;
  final bool hasExplicitOpacity;
  final bool hasTint;
  final bool effectiveDisabled;

  @override
  bool operator ==(Object other) =>
      other is NvResolvedSegmentedControlStyle &&
      other.trackRgba == trackRgba &&
      other.pillRgba == pillRgba &&
      other.borderRgba == borderRgba &&
      other.textRgba == textRgba &&
      other.selectedTextRgba == selectedTextRgba &&
      other.accentRgba == accentRgba &&
      other.borderWidth == borderWidth &&
      other.outerRadius == outerRadius &&
      other.pillRadius == pillRadius &&
      other.innerInset == innerInset &&
      other.opacity == opacity &&
      other.hasExplicitBg == hasExplicitBg &&
      other.hasExplicitBorder == hasExplicitBorder &&
      other.hasExplicitOpacity == hasExplicitOpacity &&
      other.hasTint == hasTint &&
      other.effectiveDisabled == effectiveDisabled;

  @override
  int get hashCode => Object.hash(
        trackRgba,
        pillRgba,
        borderRgba,
        textRgba,
        selectedTextRgba,
        accentRgba,
        borderWidth,
        outerRadius,
        pillRadius,
        innerInset,
        opacity,
        hasExplicitBg,
        hasExplicitBorder,
        hasExplicitOpacity,
        hasTint,
        effectiveDisabled,
      );
}

/// Resolves `nv.segmented_control` chrome, colors, and opacity from [NvSegmentedControlPolicy]
/// merged with optional `tint`, `Visual`, `Visual.color_scheme`, and `Typography` overrides.
NvResolvedSegmentedControlStyle resolveSegmentedControlStyle({
  bool disabled = false,
  bool coreDisabled = false,
  int? tintRgba,
  int visBackgroundRgba = 0,
  int visBorderColorRgba = 0,
  double visBorderWidth = 0.0,
  double visBorderRadius = 0.0,
  bool explicitZeroRadius = false,
  int? explicitTextRgba,
  double? explicitOpacity,
  bool dark = false,
}) {
  final effectiveDisabled = disabled || coreDisabled;
  final hasVisBg = ((visBackgroundRgba >>> 24) & 0xFF) > 0;
  final hasVisBorder = (visBorderWidth.isFinite && visBorderWidth > 0.0) &&
      ((visBorderColorRgba >>> 24) & 0xFF) > 0;
  final hasTint = tintRgba != null;

  final defaultTrack = nvSegmentedControlTrackRgba(dark: dark);
  final defaultPill = nvSegmentedControlPillRgba(dark: dark);
  final defaultBorder = nvSegmentedControlBorderRgba(dark: dark);
  final defaultText = nvSegmentedControlTextRgba(dark: dark);
  final defaultAccent = nvSegmentedControlAccentRgba(dark: dark);

  final trackRgba = hasVisBg ? visBackgroundRgba : defaultTrack;
  final pillRgba = tintRgba ?? defaultPill;
  final borderRgba = hasVisBorder ? visBorderColorRgba : defaultBorder;
  final borderWidth = hasVisBorder ? visBorderWidth : 1.0;
  final textRgba = (explicitTextRgba != null && ((explicitTextRgba >>> 24) & 0xFF) > 0)
      ? explicitTextRgba
      : defaultText;
  final selectedTextRgba =
      hasTint ? contrastingSegmentTextRgba(tintRgba, underRgba: trackRgba) : textRgba;

  final double outerRadius;
  final double pillRadius;
  if (visBorderRadius.isFinite && visBorderRadius > 0.0) {
    outerRadius = visBorderRadius;
    pillRadius = (visBorderRadius - nvSegmentedControlInnerInset).clamp(0.0, visBorderRadius);
  } else if (explicitZeroRadius) {
    outerRadius = 0.0;
    pillRadius = 0.0;
  } else {
    outerRadius = nvSegmentedControlOuterRadius;
    pillRadius = nvSegmentedControlPillRadius;
  }

  final hasExplicitOpacity =
      explicitOpacity != null && explicitOpacity.isFinite && explicitOpacity.clamp(0.0, 1.0) < 1.0;
  final opacity = hasExplicitOpacity
      ? explicitOpacity.clamp(0.0, 1.0).toDouble()
      : (effectiveDisabled ? nvSegmentedControlDisabledOpacity : 1.0);

  return NvResolvedSegmentedControlStyle(
    trackRgba: trackRgba,
    pillRgba: pillRgba,
    borderRgba: borderRgba,
    textRgba: textRgba,
    selectedTextRgba: selectedTextRgba,
    accentRgba: tintRgba ?? defaultAccent,
    borderWidth: borderWidth,
    outerRadius: outerRadius,
    pillRadius: pillRadius,
    innerInset: nvSegmentedControlInnerInset,
    opacity: opacity,
    hasExplicitBg: hasVisBg,
    hasExplicitBorder: hasVisBorder,
    hasExplicitOpacity: hasExplicitOpacity,
    hasTint: hasTint,
    effectiveDisabled: effectiveDisabled,
  );
}
