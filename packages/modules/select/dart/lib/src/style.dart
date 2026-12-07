/// Pure-Dart style resolution for `nv.select`, derived from single-source [NvSelectPolicy]
/// merged with optional `tint` and `Visual` overrides (VM and Web safe).
library;

import 'nv_select_policy.generated.dart';

/// Default trigger box width in logical px from [NvSelectPolicy].
double get nvSelectDefaultWidth => NvSelectPolicy.selectDefaultWidthPx.toDouble();

/// Default trigger box height in logical px from [NvSelectPolicy].
double get nvSelectDefaultHeight => NvSelectPolicy.selectDefaultHeightPx.toDouble();

/// Minimum trigger box width in logical px from [NvSelectPolicy].
double get nvSelectMinWidth => NvSelectPolicy.selectMinWidthPx.toDouble();

/// Default corner radius in logical px from [NvSelectPolicy].
double get nvSelectCornerRadius => NvSelectPolicy.selectCornerRadiusPx.toDouble();

/// Default horizontal content padding in logical px from [NvSelectPolicy].
double get nvSelectPaddingX => NvSelectPolicy.selectPaddingXPx.toDouble();

/// Default trailing chevron glyph size in logical px from [NvSelectPolicy].
double get nvSelectChevronSize => NvSelectPolicy.selectChevronSizePx.toDouble();

/// Default trigger background RGBA word from [NvSelectPolicy].
int get nvSelectDefaultBgRgba => NvSelectPolicy.selectBgRgba;

/// Default trigger border RGBA word from [NvSelectPolicy].
int get nvSelectDefaultBorderRgba => NvSelectPolicy.selectBorderRgba;

/// Default selected label text RGBA word from [NvSelectPolicy].
int get nvSelectDefaultTextRgba => NvSelectPolicy.selectTextRgba;

/// Default placeholder text RGBA word from [NvSelectPolicy].
int get nvSelectDefaultPlaceholderRgba => NvSelectPolicy.selectPlaceholderRgba;

/// Default accent tint RGBA word from [NvSelectPolicy].
int get nvSelectDefaultTintRgba => NvSelectPolicy.selectTintRgba;

/// Disabled opacity multiplier in `[0.0, 1.0]` from [NvSelectPolicy].
double get nvSelectDisabledOpacity => NvSelectPolicy.selectDisabledAlphaPct / 100.0;

/// Resolved colors (packed engine RGBA), geometry, and opacity for one standalone `nv.select`.
final class NvResolvedSelectStyle {
  const NvResolvedSelectStyle({
    required this.bgRgba,
    required this.borderRgba,
    required this.textRgba,
    required this.placeholderRgba,
    required this.chevronRgba,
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
  final int chevronRgba;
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
      other is NvResolvedSelectStyle &&
      other.bgRgba == bgRgba &&
      other.borderRgba == borderRgba &&
      other.textRgba == textRgba &&
      other.placeholderRgba == placeholderRgba &&
      other.chevronRgba == chevronRgba &&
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
        chevronRgba,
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

/// Resolves `nv.select` chrome, colors, and opacity from [NvSelectPolicy] merged with optional
/// `tint`, `Visual`, and `Typography` overrides.
NvResolvedSelectStyle resolveSelectStyle({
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
}) {
  final effectiveDisabled = disabled || coreDisabled;
  final hasVisBg = ((visBackgroundRgba >>> 24) & 0xFF) > 0;
  final hasVisBorder = (visBorderWidth.isFinite && visBorderWidth > 0.0) &&
      ((visBorderColorRgba >>> 24) & 0xFF) > 0;
  final bgRgba = hasVisBg ? visBackgroundRgba : NvSelectPolicy.selectBgRgba;
  final resolvedTint = tintRgba ?? NvSelectPolicy.selectTintRgba;
  final borderRgba = hasVisBorder
      ? visBorderColorRgba
      : (tintRgba ?? NvSelectPolicy.selectBorderRgba);
  final borderWidth = hasVisBorder ? visBorderWidth : 1.0;
  final textRgba = (explicitTextRgba != null && ((explicitTextRgba >>> 24) & 0xFF) > 0)
      ? explicitTextRgba
      : NvSelectPolicy.selectTextRgba;
  final chevronRgba = tintRgba ?? NvSelectPolicy.selectTextRgba;

  final double radius;
  if (visBorderRadius.isFinite && visBorderRadius > 0.0) {
    radius = visBorderRadius;
  } else if (explicitZeroRadius) {
    radius = 0.0;
  } else {
    radius = NvSelectPolicy.selectCornerRadiusPx.toDouble();
  }

  final hasExplicitOpacity =
      explicitOpacity != null && explicitOpacity.isFinite && explicitOpacity.clamp(0.0, 1.0) < 1.0;
  final opacity = hasExplicitOpacity
      ? explicitOpacity.clamp(0.0, 1.0).toDouble()
      : (effectiveDisabled ? nvSelectDisabledOpacity : 1.0);

  return NvResolvedSelectStyle(
    bgRgba: bgRgba,
    borderRgba: borderRgba,
    textRgba: textRgba,
    placeholderRgba: NvSelectPolicy.selectPlaceholderRgba,
    chevronRgba: chevronRgba,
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
