/// Pure-Dart style resolution for `nv.select`, derived from single-source [NvSelectPolicy]
/// merged with optional `tint` and `Visual` overrides (VM and Web safe).
library;

import 'nv_select_policy.generated.dart';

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

/// Gap between the trigger label and the chevron in logical px from [NvSelectPolicy].
double get nvSelectChevronGap => NvSelectPolicy.selectChevronGapPx.toDouble();

/// Trigger label font size in logical px when not authored, from [NvSelectPolicy].
double get nvSelectFontSize => NvSelectPolicy.selectFontSizePx.toDouble();

/// Preferred border-box trigger width for a label [textWidth] wide: the label, chevron, gap and
/// default padding (topped up past explicit [paddingX]), plus explicit padding and border, floored
/// at [nvSelectMinWidth]. Mirrors Rust `nativeview_select::policy::select_preferred_width`.
double nvSelectPreferredTriggerWidth(double textWidth, {double paddingX = 0.0, double borderWidth = 0.0}) {
  final toppedUpPadding = nvSelectPaddingX * 2.0 - paddingX;
  final chrome = nvSelectChevronSize + nvSelectChevronGap + (toppedUpPadding > 0.0 ? toppedUpPadding : 0.0);
  final width = (textWidth > 0.0 ? textWidth : 0.0) + chrome + paddingX + borderWidth * 2.0;
  return width > nvSelectMinWidth ? width : nvSelectMinWidth;
}

/// Default trigger background RGBA word from [NvSelectPolicy].
int get nvSelectDefaultBgRgba => NvSelectPolicy.selectBgRgba;

/// Default trigger border RGBA word from [NvSelectPolicy].
int get nvSelectDefaultBorderRgba => NvSelectPolicy.selectBorderRgba;

/// Default selected label text RGBA word from [NvSelectPolicy].
int get nvSelectDefaultTextRgba => NvSelectPolicy.selectTextRgba;

/// Default placeholder text RGBA word from [NvSelectPolicy].
int get nvSelectDefaultPlaceholderRgba => NvSelectPolicy.selectPlaceholderRgba;

/// Default dark-scheme trigger background RGBA word from [NvSelectPolicy].
int get nvSelectDarkBgRgba => NvSelectPolicy.selectDarkBgRgba;

/// Default dark-scheme trigger border stroke RGBA word from [NvSelectPolicy].
int get nvSelectDarkBorderRgba => NvSelectPolicy.selectDarkBorderRgba;

/// Default dark-scheme selected label text RGBA word from [NvSelectPolicy].
int get nvSelectDarkTextRgba => NvSelectPolicy.selectDarkTextRgba;

/// Default dark-scheme placeholder text RGBA word from [NvSelectPolicy].
int get nvSelectDarkPlaceholderRgba => NvSelectPolicy.selectDarkPlaceholderRgba;

/// Maximum popup corner radius in logical px from [NvSelectPolicy].
double get nvSelectPopupMaxRadius => NvSelectPolicy.selectPopupMaxRadiusPx.toDouble();

/// Default accent tint RGBA word from [NvSelectPolicy].
int get nvSelectDefaultTintRgba => NvSelectPolicy.selectTintRgba;

/// Composites a possibly translucent packed `RGBA8888` color over an opaque base color.
int compositeSelectOverOpaque(int fgRgba, int opaqueBgRgba) {
  final a = (fgRgba >>> 24) & 0xFF;
  if (a >= 255) return fgRgba;
  if (a <= 0) return opaqueBgRgba | 0xFF000000;
  final inv = 255 - a;
  final r = (((fgRgba & 0xFF) * a) + ((opaqueBgRgba & 0xFF) * inv) + 127) ~/ 255;
  final g = ((((fgRgba >>> 8) & 0xFF) * a) + (((opaqueBgRgba >>> 8) & 0xFF) * inv) + 127) ~/ 255;
  final b = ((((fgRgba >>> 16) & 0xFF) * a) + (((opaqueBgRgba >>> 16) & 0xFF) * inv) + 127) ~/ 255;
  return (0xFF << 24) | (b << 16) | (g << 8) | r;
}

int _rgbaLuma(int packed) =>
    ((packed & 0xFF) * 54 + ((packed >>> 8) & 0xFF) * 183 + ((packed >>> 16) & 0xFF) * 19) >>> 8;

/// Resolves an always-opaque popup menu background color for `nv.select`.
int resolveSelectPopupBgRgba(
  int visBackgroundRgba, {
  bool dark = false,
  int? resolvedTextRgba,
}) {
  final a = (visBackgroundRgba >>> 24) & 0xFF;
  if (a >= 255) return visBackgroundRgba;
  if (a <= 0) return dark ? NvSelectPolicy.selectDarkBgRgba : NvSelectPolicy.selectBgRgba;
  final darkBase = dark || (resolvedTextRgba != null && _rgbaLuma(resolvedTextRgba) > 128);
  return compositeSelectOverOpaque(
    visBackgroundRgba,
    darkBase ? NvSelectPolicy.selectDarkBgRgba : NvSelectPolicy.selectBgRgba,
  );
}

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
/// `tint`, `Visual`, `Visual.color_scheme`, and `Typography` overrides.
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
  bool dark = false,
}) {
  final effectiveDisabled = disabled || coreDisabled;
  final hasVisBg = ((visBackgroundRgba >>> 24) & 0xFF) > 0;
  final hasVisBorder = (visBorderWidth.isFinite && visBorderWidth > 0.0) &&
      ((visBorderColorRgba >>> 24) & 0xFF) > 0;
  final defaultBg = dark ? NvSelectPolicy.selectDarkBgRgba : NvSelectPolicy.selectBgRgba;
  final defaultBorder = dark ? NvSelectPolicy.selectDarkBorderRgba : NvSelectPolicy.selectBorderRgba;
  final defaultText = dark ? NvSelectPolicy.selectDarkTextRgba : NvSelectPolicy.selectTextRgba;
  final defaultPlaceholder =
      dark ? NvSelectPolicy.selectDarkPlaceholderRgba : NvSelectPolicy.selectPlaceholderRgba;
  final bgRgba = hasVisBg ? visBackgroundRgba : defaultBg;
  final resolvedTint = tintRgba ?? NvSelectPolicy.selectTintRgba;
  final borderRgba = hasVisBorder ? visBorderColorRgba : (tintRgba ?? defaultBorder);
  final borderWidth = hasVisBorder ? visBorderWidth : 1.0;
  final textRgba = (explicitTextRgba != null && ((explicitTextRgba >>> 24) & 0xFF) > 0)
      ? explicitTextRgba
      : defaultText;
  final chevronRgba = tintRgba ?? textRgba;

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
    placeholderRgba: defaultPlaceholder,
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
