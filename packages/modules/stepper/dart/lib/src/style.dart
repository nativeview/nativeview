/// Pure-Dart style resolution for `nv.stepper`, derived from single-source [NvStepperPolicy]
/// merged with optional `tint`, `Visual`, `Visual.color_scheme`, and `Typography` overrides
/// (VM and Web safe).
library;

import 'nv_stepper_policy.generated.dart';

/// Default stepper width in logical px from [NvStepperPolicy].
double get nvStepperDefaultWidth => NvStepperPolicy.stepperDefaultWidthPx.toDouble();

/// Default stepper height in logical px from [NvStepperPolicy].
double get nvStepperDefaultHeight => NvStepperPolicy.stepperDefaultHeightPx.toDouble();

/// Minimum stepper width in logical px from [NvStepperPolicy].
double get nvStepperMinWidth => NvStepperPolicy.stepperMinWidthPx.toDouble();

/// Default outer corner radius in logical px from [NvStepperPolicy].
double get nvStepperCornerRadius => NvStepperPolicy.stepperCornerRadiusPx.toDouble();

/// Default border and divider stroke width in logical px from [NvStepperPolicy].
double get nvStepperBorderWidth => NvStepperPolicy.stepperBorderWidthPx.toDouble();

/// Disabled opacity multiplier in `[0.0, 1.0]` from [NvStepperPolicy].
double get nvStepperDisabledOpacity => NvStepperPolicy.stepperDisabledAlphaPct / 100.0;

/// Boundary-disabled per-button glyph alpha multiplier (used only when control is enabled).
const double nvStepperBoundaryDisabledAlpha = 0.38;

/// Scheme-aware pill surface background RGBA word from [NvStepperPolicy].
int nvStepperSurfaceRgba({bool dark = false}) =>
    NvStepperPolicy.stepperSurfaceRgba[dark ? 1 : 0];

/// Scheme-aware outer border stroke RGBA word from [NvStepperPolicy].
int nvStepperBorderRgba({bool dark = false}) =>
    NvStepperPolicy.stepperBorderRgba[dark ? 1 : 0];

/// Scheme-aware center divider RGBA word from [NvStepperPolicy].
int nvStepperDividerRgba({bool dark = false}) =>
    NvStepperPolicy.stepperDividerRgba[dark ? 1 : 0];

/// Scheme-aware plus/minus glyph RGBA word from [NvStepperPolicy].
int nvStepperGlyphRgba({bool dark = false}) =>
    NvStepperPolicy.stepperGlyphRgba[dark ? 1 : 0];

/// Scheme-aware default accent tint RGBA word from [NvStepperPolicy].
int nvStepperAccentRgba({bool dark = false}) =>
    NvStepperPolicy.stepperAccentRgba[dark ? 1 : 0];

/// Resolved colors (packed engine RGBA), geometry, and opacity for one standalone `nv.stepper`.
final class NvResolvedStepperStyle {
  const NvResolvedStepperStyle({
    required this.surfaceRgba,
    required this.borderRgba,
    required this.dividerRgba,
    required this.glyphRgba,
    required this.accentRgba,
    required this.borderWidth,
    required this.radius,
    required this.opacity,
    required this.hasExplicitBg,
    required this.hasExplicitBorder,
    required this.hasExplicitOpacity,
    required this.effectiveDisabled,
  });

  final int surfaceRgba;
  final int borderRgba;
  final int dividerRgba;
  final int glyphRgba;
  final int accentRgba;
  final double borderWidth;
  final double radius;
  final double opacity;
  final bool hasExplicitBg;
  final bool hasExplicitBorder;
  final bool hasExplicitOpacity;
  final bool effectiveDisabled;

  @override
  bool operator ==(Object other) =>
      other is NvResolvedStepperStyle &&
      other.surfaceRgba == surfaceRgba &&
      other.borderRgba == borderRgba &&
      other.dividerRgba == dividerRgba &&
      other.glyphRgba == glyphRgba &&
      other.accentRgba == accentRgba &&
      other.borderWidth == borderWidth &&
      other.radius == radius &&
      other.opacity == opacity &&
      other.hasExplicitBg == hasExplicitBg &&
      other.hasExplicitBorder == hasExplicitBorder &&
      other.hasExplicitOpacity == hasExplicitOpacity &&
      other.effectiveDisabled == effectiveDisabled;

  @override
  int get hashCode => Object.hash(
        surfaceRgba,
        borderRgba,
        dividerRgba,
        glyphRgba,
        accentRgba,
        borderWidth,
        radius,
        opacity,
        hasExplicitBg,
        hasExplicitBorder,
        hasExplicitOpacity,
        effectiveDisabled,
      );
}

/// Resolves `nv.stepper` chrome, colors, and opacity from [NvStepperPolicy] merged with
/// optional `tint`, `Visual`, `Visual.color_scheme`, and `Typography` overrides.
NvResolvedStepperStyle resolveStepperStyle({
  bool disabled = false,
  bool coreDisabled = false,
  int? tintRgba,
  int visBackgroundRgba = 0,
  int visBorderColorRgba = 0,
  double visBorderWidth = 0.0,
  double visBorderRadius = 0.0,
  bool explicitZeroRadius = false,
  int? explicitGlyphRgba,
  double? explicitOpacity,
  bool dark = false,
}) {
  final effectiveDisabled = disabled || coreDisabled;
  final hasVisBg = ((visBackgroundRgba >>> 24) & 0xFF) > 0;
  final hasVisBorder = (visBorderWidth.isFinite && visBorderWidth > 0.0) &&
      ((visBorderColorRgba >>> 24) & 0xFF) > 0;

  final surfaceRgba = hasVisBg ? visBackgroundRgba : nvStepperSurfaceRgba(dark: dark);
  final borderRgba = hasVisBorder ? visBorderColorRgba : nvStepperBorderRgba(dark: dark);
  final dividerRgba = hasVisBorder ? visBorderColorRgba : nvStepperDividerRgba(dark: dark);
  final borderWidth = hasVisBorder ? visBorderWidth : nvStepperBorderWidth;
  final accentRgba = tintRgba ?? nvStepperAccentRgba(dark: dark);
  final glyphRgba = tintRgba ??
      ((explicitGlyphRgba != null && ((explicitGlyphRgba >>> 24) & 0xFF) > 0)
          ? explicitGlyphRgba
          : nvStepperGlyphRgba(dark: dark));

  final double radius;
  if (visBorderRadius.isFinite && visBorderRadius > 0.0) {
    radius = visBorderRadius;
  } else if (explicitZeroRadius) {
    radius = 0.0;
  } else {
    radius = nvStepperCornerRadius;
  }

  final hasExplicitOpacity =
      explicitOpacity != null && explicitOpacity.isFinite && explicitOpacity.clamp(0.0, 1.0) < 1.0;
  final opacity = hasExplicitOpacity
      ? explicitOpacity.clamp(0.0, 1.0).toDouble()
      : (effectiveDisabled ? nvStepperDisabledOpacity : 1.0);

  return NvResolvedStepperStyle(
    surfaceRgba: surfaceRgba,
    borderRgba: borderRgba,
    dividerRgba: dividerRgba,
    glyphRgba: glyphRgba,
    accentRgba: accentRgba,
    borderWidth: borderWidth,
    radius: radius,
    opacity: opacity,
    hasExplicitBg: hasVisBg,
    hasExplicitBorder: hasVisBorder,
    hasExplicitOpacity: hasExplicitOpacity,
    effectiveDisabled: effectiveDisabled,
  );
}
