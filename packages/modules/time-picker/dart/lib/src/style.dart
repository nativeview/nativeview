/// Pure-Dart style resolution for `nv.time_picker`, derived from single-source
/// [NvTimePickerPolicy] merged with optional `tint`, `Visual`, `Visual.color_scheme`,
/// and `Typography` overrides (VM and Web safe).
library;

import 'nv_time_picker_policy.generated.dart';

/// Default trigger box width in logical px from [NvTimePickerPolicy].
double get nvTimePickerDefaultWidth => NvTimePickerPolicy.timePickerDefaultWidthPx.toDouble();

/// Default trigger box height in logical px from [NvTimePickerPolicy].
double get nvTimePickerDefaultHeight => NvTimePickerPolicy.timePickerDefaultHeightPx.toDouble();

/// Minimum trigger box width in logical px from [NvTimePickerPolicy].
double get nvTimePickerMinWidth => NvTimePickerPolicy.timePickerMinWidthPx.toDouble();

/// Default corner radius in logical px from [NvTimePickerPolicy].
double get nvTimePickerCornerRadius => NvTimePickerPolicy.timePickerCornerRadiusPx.toDouble();

/// Default border stroke width in logical px from [NvTimePickerPolicy].
double get nvTimePickerBorderWidth => NvTimePickerPolicy.timePickerBorderWidthPx.toDouble();

/// Default horizontal content padding in logical px from [NvTimePickerPolicy].
double get nvTimePickerPaddingX => NvTimePickerPolicy.timePickerPaddingXPx.toDouble();

/// Default trailing clock icon size in logical px from [NvTimePickerPolicy].
double get nvTimePickerIconSize => NvTimePickerPolicy.timePickerIconSizePx.toDouble();

/// Disabled opacity multiplier in `[0.0, 1.0]` from [NvTimePickerPolicy].
double get nvTimePickerDisabledOpacity => NvTimePickerPolicy.timePickerDisabledAlphaPct / 100.0;

/// Scheme-aware trigger surface background RGBA word from [NvTimePickerPolicy].
int nvTimePickerSurfaceRgba({bool dark = false}) =>
    NvTimePickerPolicy.timePickerSurfaceRgba[dark ? 1 : 0];

/// Scheme-aware trigger border stroke RGBA word from [NvTimePickerPolicy].
int nvTimePickerBorderRgba({bool dark = false}) =>
    NvTimePickerPolicy.timePickerBorderRgba[dark ? 1 : 0];

/// Scheme-aware formatted time text RGBA word from [NvTimePickerPolicy].
int nvTimePickerTextRgba({bool dark = false}) =>
    NvTimePickerPolicy.timePickerTextRgba[dark ? 1 : 0];

/// Scheme-aware placeholder text RGBA word from [NvTimePickerPolicy].
int nvTimePickerPlaceholderRgba({bool dark = false}) =>
    NvTimePickerPolicy.timePickerPlaceholderRgba[dark ? 1 : 0];

/// Scheme-aware trailing clock icon RGBA word from [NvTimePickerPolicy].
int nvTimePickerIconRgba({bool dark = false}) =>
    NvTimePickerPolicy.timePickerIconRgba[dark ? 1 : 0];

/// Scheme-aware default accent tint RGBA word from [NvTimePickerPolicy].
int nvTimePickerTintRgba({bool dark = false}) =>
    NvTimePickerPolicy.timePickerTintRgba[dark ? 1 : 0];

/// Resolved colors (packed engine RGBA), geometry, and opacity for one standalone `nv.time_picker`.
final class NvResolvedTimePickerStyle {
  const NvResolvedTimePickerStyle({
    required this.surfaceRgba,
    required this.borderRgba,
    required this.textRgba,
    required this.placeholderRgba,
    required this.iconRgba,
    required this.tintRgba,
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
  final int textRgba;
  final int placeholderRgba;
  final int iconRgba;
  final int tintRgba;
  final double borderWidth;
  final double radius;
  final double opacity;
  final bool hasExplicitBg;
  final bool hasExplicitBorder;
  final bool hasExplicitOpacity;
  final bool effectiveDisabled;

  @override
  bool operator ==(Object other) =>
      other is NvResolvedTimePickerStyle &&
      other.surfaceRgba == surfaceRgba &&
      other.borderRgba == borderRgba &&
      other.textRgba == textRgba &&
      other.placeholderRgba == placeholderRgba &&
      other.iconRgba == iconRgba &&
      other.tintRgba == tintRgba &&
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
        textRgba,
        placeholderRgba,
        iconRgba,
        tintRgba,
        borderWidth,
        radius,
        opacity,
        hasExplicitBg,
        hasExplicitBorder,
        hasExplicitOpacity,
        effectiveDisabled,
      );
}

/// Resolves `nv.time_picker` chrome, colors, and opacity from [NvTimePickerPolicy] merged with
/// optional `tint`, `Visual`, `Visual.color_scheme`, and `Typography` overrides.
NvResolvedTimePickerStyle resolveTimePickerStyle({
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

  final defaultSurface = nvTimePickerSurfaceRgba(dark: dark);
  final defaultBorder = nvTimePickerBorderRgba(dark: dark);
  final defaultText = nvTimePickerTextRgba(dark: dark);
  final defaultPlaceholder = nvTimePickerPlaceholderRgba(dark: dark);
  final defaultIcon = nvTimePickerIconRgba(dark: dark);
  final defaultTint = nvTimePickerTintRgba(dark: dark);

  final surfaceRgba = hasVisBg ? visBackgroundRgba : defaultSurface;
  final resolvedTint = tintRgba ?? defaultTint;
  final borderRgba = hasVisBorder ? visBorderColorRgba : (tintRgba ?? defaultBorder);
  final borderWidth = hasVisBorder ? visBorderWidth : nvTimePickerBorderWidth;
  final textRgba = (explicitTextRgba != null && ((explicitTextRgba >>> 24) & 0xFF) > 0)
      ? explicitTextRgba
      : defaultText;
  final iconRgba = tintRgba ?? defaultIcon;

  final double radius;
  if (visBorderRadius.isFinite && visBorderRadius > 0.0) {
    radius = visBorderRadius;
  } else if (explicitZeroRadius) {
    radius = 0.0;
  } else {
    radius = nvTimePickerCornerRadius;
  }

  final hasExplicitOpacity =
      explicitOpacity != null && explicitOpacity.isFinite && explicitOpacity.clamp(0.0, 1.0) < 1.0;
  final opacity = hasExplicitOpacity
      ? explicitOpacity.clamp(0.0, 1.0).toDouble()
      : (effectiveDisabled ? nvTimePickerDisabledOpacity : 1.0);

  return NvResolvedTimePickerStyle(
    surfaceRgba: surfaceRgba,
    borderRgba: borderRgba,
    textRgba: textRgba,
    placeholderRgba: defaultPlaceholder,
    iconRgba: iconRgba,
    tintRgba: resolvedTint,
    borderWidth: borderWidth,
    radius: radius,
    opacity: opacity,
    hasExplicitBg: hasVisBg,
    hasExplicitBorder: hasVisBorder,
    hasExplicitOpacity: hasExplicitOpacity,
    effectiveDisabled: effectiveDisabled,
  );
}
