/// Pure-Dart style resolution for `nv.color_picker`, derived from single-source
/// [NvColorPickerPolicy] merged with optional `tint`, `Visual`, `Visual.color_scheme`,
/// and `Typography` overrides (VM and Web safe).
library;

import 'nv_color_picker_policy.generated.dart';

/// Minimum control span in logical px required to show the inline monospace hex readout.
const double nvHexReadoutMinPx = 100.0;

/// Default swatch width in logical px from [NvColorPickerPolicy].
double get nvColorPickerDefaultWidth => NvColorPickerPolicy.colorPickerDefaultWidthPx.toDouble();

/// Default swatch height in logical px from [NvColorPickerPolicy].
double get nvColorPickerDefaultHeight => NvColorPickerPolicy.colorPickerDefaultHeightPx.toDouble();

/// Default corner radius in logical px from [NvColorPickerPolicy].
double get nvColorPickerCornerRadius => NvColorPickerPolicy.colorPickerCornerRadiusPx.toDouble();

/// Default border stroke width in logical px from [NvColorPickerPolicy].
double get nvColorPickerBorderWidth => NvColorPickerPolicy.colorPickerBorderWidthPx.toDouble();

/// Default alpha checkerboard tile size in logical px from [NvColorPickerPolicy].
double get nvColorPickerCheckerSize => NvColorPickerPolicy.colorPickerCheckerSizePx.toDouble();

/// Disabled opacity multiplier in `[0.0, 1.0]` from [NvColorPickerPolicy].
double get nvColorPickerDisabledOpacity => NvColorPickerPolicy.colorPickerDisabledAlphaPct / 100.0;

/// Scheme-aware outer border RGBA word from [NvColorPickerPolicy].
int nvColorPickerBorderRgba({bool dark = false}) =>
    NvColorPickerPolicy.colorPickerBorderRgba[dark ? 1 : 0];

/// Scheme-aware control surface RGBA word from [NvColorPickerPolicy].
int nvColorPickerSurfaceRgba({bool dark = false}) =>
    NvColorPickerPolicy.colorPickerSurfaceRgba[dark ? 1 : 0];

/// Scheme-aware hex label text RGBA word from [NvColorPickerPolicy].
int nvColorPickerTextRgba({bool dark = false}) =>
    NvColorPickerPolicy.colorPickerTextRgba[dark ? 1 : 0];

/// Scheme-aware checkerboard light square RGBA word from [NvColorPickerPolicy].
int nvColorPickerCheckerLightRgba({bool dark = false}) =>
    NvColorPickerPolicy.colorPickerCheckerLightRgba[dark ? 1 : 0];

/// Scheme-aware checkerboard dark square RGBA word from [NvColorPickerPolicy].
int nvColorPickerCheckerDarkRgba({bool dark = false}) =>
    NvColorPickerPolicy.colorPickerCheckerDarkRgba[dark ? 1 : 0];

/// Resolved colors (packed engine RGBA), geometry, and opacity for one standalone `nv.color_picker`.
final class NvResolvedColorPickerStyle {
  const NvResolvedColorPickerStyle({
    required this.surfaceRgba,
    required this.borderRgba,
    required this.textRgba,
    required this.checkerLightRgba,
    required this.checkerDarkRgba,
    required this.borderWidth,
    required this.radius,
    required this.checkerSize,
    required this.opacity,
    required this.hasExplicitBg,
    required this.hasExplicitBorder,
    required this.hasExplicitOpacity,
    required this.hasTint,
    required this.effectiveDisabled,
  });

  final int surfaceRgba;
  final int borderRgba;
  final int textRgba;
  final int checkerLightRgba;
  final int checkerDarkRgba;
  final double borderWidth;
  final double radius;
  final double checkerSize;
  final double opacity;
  final bool hasExplicitBg;
  final bool hasExplicitBorder;
  final bool hasExplicitOpacity;
  final bool hasTint;
  final bool effectiveDisabled;

  @override
  bool operator ==(Object other) =>
      other is NvResolvedColorPickerStyle &&
      other.surfaceRgba == surfaceRgba &&
      other.borderRgba == borderRgba &&
      other.textRgba == textRgba &&
      other.checkerLightRgba == checkerLightRgba &&
      other.checkerDarkRgba == checkerDarkRgba &&
      other.borderWidth == borderWidth &&
      other.radius == radius &&
      other.checkerSize == checkerSize &&
      other.opacity == opacity &&
      other.hasExplicitBg == hasExplicitBg &&
      other.hasExplicitBorder == hasExplicitBorder &&
      other.hasExplicitOpacity == hasExplicitOpacity &&
      other.hasTint == hasTint &&
      other.effectiveDisabled == effectiveDisabled;

  @override
  int get hashCode => Object.hash(
        surfaceRgba,
        borderRgba,
        textRgba,
        checkerLightRgba,
        checkerDarkRgba,
        borderWidth,
        radius,
        checkerSize,
        opacity,
        hasExplicitBg,
        hasExplicitBorder,
        hasExplicitOpacity,
        hasTint,
        effectiveDisabled,
      );
}

/// Resolves `nv.color_picker` chrome, colors, and opacity from [NvColorPickerPolicy] merged
/// with optional `tint`, `Visual`, `Visual.color_scheme`, and `Typography` overrides.
NvResolvedColorPickerStyle resolveColorPickerStyle({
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

  final surfaceRgba = hasVisBg ? visBackgroundRgba : nvColorPickerSurfaceRgba(dark: dark);
  final borderRgba = hasVisBorder
      ? visBorderColorRgba
      : (tintRgba ?? nvColorPickerBorderRgba(dark: dark));
  final borderWidth = hasVisBorder ? visBorderWidth : nvColorPickerBorderWidth;
  final textRgba = (explicitTextRgba != null && ((explicitTextRgba >>> 24) & 0xFF) > 0)
      ? explicitTextRgba
      : nvColorPickerTextRgba(dark: dark);

  final double radius;
  if (visBorderRadius.isFinite && visBorderRadius > 0.0) {
    radius = visBorderRadius;
  } else if (explicitZeroRadius) {
    radius = 0.0;
  } else {
    radius = nvColorPickerCornerRadius;
  }

  final hasExplicitOpacity =
      explicitOpacity != null && explicitOpacity.isFinite && explicitOpacity.clamp(0.0, 1.0) < 1.0;
  final opacity = hasExplicitOpacity
      ? explicitOpacity.clamp(0.0, 1.0).toDouble()
      : (effectiveDisabled ? nvColorPickerDisabledOpacity : 1.0);

  return NvResolvedColorPickerStyle(
    surfaceRgba: surfaceRgba,
    borderRgba: borderRgba,
    textRgba: textRgba,
    checkerLightRgba: nvColorPickerCheckerLightRgba(dark: dark),
    checkerDarkRgba: nvColorPickerCheckerDarkRgba(dark: dark),
    borderWidth: borderWidth,
    radius: radius,
    checkerSize: nvColorPickerCheckerSize,
    opacity: opacity,
    hasExplicitBg: hasVisBg,
    hasExplicitBorder: hasVisBorder,
    hasExplicitOpacity: hasExplicitOpacity,
    hasTint: hasTint,
    effectiveDisabled: effectiveDisabled,
  );
}
