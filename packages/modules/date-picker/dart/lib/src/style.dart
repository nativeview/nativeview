/// Pure-Dart style resolution for `nv.date_picker`, derived from single-source
/// [NvDatePickerPolicy] merged with optional `tint`, `Visual`, and `Typography` overrides.
library;

import 'nv_date_picker_policy.generated.dart';

/// Default trigger box width in logical px from [NvDatePickerPolicy].
double get nvDatePickerDefaultWidth => NvDatePickerPolicy.datePickerDefaultWidthPx.toDouble();

/// Default trigger box height in logical px from [NvDatePickerPolicy].
double get nvDatePickerDefaultHeight => NvDatePickerPolicy.datePickerDefaultHeightPx.toDouble();

/// Minimum trigger box width in logical px from [NvDatePickerPolicy].
double get nvDatePickerMinWidth => NvDatePickerPolicy.datePickerMinWidthPx.toDouble();

/// Default corner radius in logical px from [NvDatePickerPolicy].
double get nvDatePickerCornerRadius => NvDatePickerPolicy.datePickerCornerRadiusPx.toDouble();

/// Default horizontal content padding in logical px from [NvDatePickerPolicy].
double get nvDatePickerPaddingX => NvDatePickerPolicy.datePickerPaddingXPx.toDouble();

/// Default trailing calendar icon size in logical px from [NvDatePickerPolicy].
double get nvDatePickerIconSize => NvDatePickerPolicy.datePickerIconSizePx.toDouble();

/// Default trigger background RGBA word from [NvDatePickerPolicy].
int get nvDatePickerDefaultBgRgba => NvDatePickerPolicy.datePickerBgRgba;

/// Default trigger border RGBA word from [NvDatePickerPolicy].
int get nvDatePickerDefaultBorderRgba => NvDatePickerPolicy.datePickerBorderRgba;

/// Default date text RGBA word from [NvDatePickerPolicy].
int get nvDatePickerDefaultTextRgba => NvDatePickerPolicy.datePickerTextRgba;

/// Default placeholder text RGBA word from [NvDatePickerPolicy].
int get nvDatePickerDefaultPlaceholderRgba => NvDatePickerPolicy.datePickerPlaceholderRgba;

/// Default dark-scheme trigger background RGBA word from [NvDatePickerPolicy].
int get nvDatePickerDarkBgRgba => NvDatePickerPolicy.datePickerDarkBgRgba;

/// Default dark-scheme trigger border stroke RGBA word from [NvDatePickerPolicy].
int get nvDatePickerDarkBorderRgba => NvDatePickerPolicy.datePickerDarkBorderRgba;

/// Default dark-scheme date text RGBA word from [NvDatePickerPolicy].
int get nvDatePickerDarkTextRgba => NvDatePickerPolicy.datePickerDarkTextRgba;

/// Default dark-scheme placeholder text RGBA word from [NvDatePickerPolicy].
int get nvDatePickerDarkPlaceholderRgba => NvDatePickerPolicy.datePickerDarkPlaceholderRgba;

/// Default accent tint RGBA word from [NvDatePickerPolicy].
int get nvDatePickerDefaultTintRgba => NvDatePickerPolicy.datePickerTintRgba;

/// Disabled opacity multiplier in `[0.0, 1.0]` from [NvDatePickerPolicy].
double get nvDatePickerDisabledOpacity => NvDatePickerPolicy.datePickerDisabledAlphaPct / 100.0;

/// Resolved colors (packed engine RGBA), geometry, and opacity for one standalone `nv.date_picker`.
final class NvResolvedDatePickerStyle {
  const NvResolvedDatePickerStyle({
    required this.bgRgba,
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

  final int bgRgba;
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
      other is NvResolvedDatePickerStyle &&
      other.bgRgba == bgRgba &&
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
        bgRgba,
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

/// Resolves `nv.date_picker` chrome, colors, and opacity from [NvDatePickerPolicy] merged with
/// optional `tint`, `Visual`, `Visual.color_scheme`, and `Typography` overrides.
NvResolvedDatePickerStyle resolveDatePickerStyle({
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
  final defaultBg = dark ? NvDatePickerPolicy.datePickerDarkBgRgba : NvDatePickerPolicy.datePickerBgRgba;
  final defaultBorder =
      dark ? NvDatePickerPolicy.datePickerDarkBorderRgba : NvDatePickerPolicy.datePickerBorderRgba;
  final defaultText =
      dark ? NvDatePickerPolicy.datePickerDarkTextRgba : NvDatePickerPolicy.datePickerTextRgba;
  final defaultPlaceholder = dark
      ? NvDatePickerPolicy.datePickerDarkPlaceholderRgba
      : NvDatePickerPolicy.datePickerPlaceholderRgba;
  final bgRgba = hasVisBg ? visBackgroundRgba : defaultBg;
  final resolvedTint = tintRgba ?? NvDatePickerPolicy.datePickerTintRgba;
  final borderRgba = hasVisBorder ? visBorderColorRgba : (tintRgba ?? defaultBorder);
  final borderWidth = hasVisBorder ? visBorderWidth : 1.0;
  final textRgba = (explicitTextRgba != null && ((explicitTextRgba >>> 24) & 0xFF) > 0)
      ? explicitTextRgba
      : defaultText;
  final iconRgba = tintRgba ?? textRgba;

  final double radius;
  if (visBorderRadius.isFinite && visBorderRadius > 0.0) {
    radius = visBorderRadius;
  } else if (explicitZeroRadius) {
    radius = 0.0;
  } else {
    radius = NvDatePickerPolicy.datePickerCornerRadiusPx.toDouble();
  }

  final hasExplicitOpacity =
      explicitOpacity != null && explicitOpacity.isFinite && explicitOpacity.clamp(0.0, 1.0) < 1.0;
  final opacity = hasExplicitOpacity
      ? explicitOpacity.clamp(0.0, 1.0).toDouble()
      : (effectiveDisabled ? nvDatePickerDisabledOpacity : 1.0);

  return NvResolvedDatePickerStyle(
    bgRgba: bgRgba,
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
