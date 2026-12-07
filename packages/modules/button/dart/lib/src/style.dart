/// Pure-Dart state and style resolution for `nv.button` and `nv.pressable`, derived from
/// single-source [NvButtonPolicy] merged with explicit `Visual` / `Typography` overrides.
library;

import 'nv_button_policy.generated.dart';
import 'nv_button_values.generated.dart';

/// Default font weight applied to native button labels when `Typography.fontWeight` is unset.
const int nvButtonDefaultFontWeight = 600;

/// Default opacity applied to disabled or loading buttons when `Visual.opacity` is unset.
const double nvButtonDisabledOpacity = 0.5;

/// Clamps a wire [NvButtonVariant] discriminant to a valid policy index.
int clampButtonVariant(int variant) =>
    (variant >= 0 && variant < NvButtonPolicy.buttonVariantFillRgba.length)
        ? variant
        : NvButtonVariant.primary;

/// Clamps a wire [NvButtonSize] discriminant to a valid policy index.
int clampButtonSize(int size) =>
    (size >= 0 && size < NvButtonPolicy.buttonHeightPx.length) ? size : NvButtonSize.md;

/// Scales the alpha channel of a packed engine RGBA word (`r | g << 8 | b << 16 | a << 24`).
int buttonScaleAlpha(int packedRgba, double factor) {
  final clamped = factor.isFinite ? factor.clamp(0.0, 1.0) : 1.0;
  final alpha = (((packedRgba >>> 24) & 0xFF) * clamped).round().clamp(0, 255);
  return (packedRgba & 0x00FFFFFF) | (alpha << 24);
}

/// Returns `true` when an `nv.button` or `nv.pressable` control should block user presses.
bool isButtonEffectivelyDisabled({
  required bool disabled,
  required bool loading,
  bool coreDisabled = false,
}) =>
    disabled || loading || coreDisabled;

/// Resolved geometry, colors (packed engine RGBA), typography, and opacity for one `nv.button`.
final class NvResolvedButtonStyle {
  const NvResolvedButtonStyle({
    required this.variant,
    required this.size,
    required this.fillRgba,
    required this.fgRgba,
    required this.borderRgba,
    required this.borderWidth,
    required this.radius,
    required this.fontSize,
    required this.fontWeight,
    required this.minHeight,
    required this.padX,
    required this.padY,
    required this.opacity,
    required this.effectiveDisabled,
  });

  final int variant;
  final int size;
  final int fillRgba;
  final int fgRgba;
  final int borderRgba;
  final double borderWidth;
  final double radius;
  final double fontSize;
  final int fontWeight;
  final double minHeight;
  final double padX;
  final double padY;
  final double opacity;
  final bool effectiveDisabled;

  @override
  bool operator ==(Object other) =>
      other is NvResolvedButtonStyle &&
      other.variant == variant &&
      other.size == size &&
      other.fillRgba == fillRgba &&
      other.fgRgba == fgRgba &&
      other.borderRgba == borderRgba &&
      other.borderWidth == borderWidth &&
      other.radius == radius &&
      other.fontSize == fontSize &&
      other.fontWeight == fontWeight &&
      other.minHeight == minHeight &&
      other.padX == padX &&
      other.padY == padY &&
      other.opacity == opacity &&
      other.effectiveDisabled == effectiveDisabled;

  @override
  int get hashCode => Object.hash(
        variant,
        size,
        fillRgba,
        fgRgba,
        borderRgba,
        borderWidth,
        radius,
        fontSize,
        fontWeight,
        minHeight,
        padX,
        padY,
        opacity,
        effectiveDisabled,
      );
}

/// Resolves `nv.button` appearance from [NvButtonPolicy] merged with optional `tint`,
/// `Visual` (`background`, `borderColor`, `borderWidth`, `borderRadius`, `opacity`), and
/// explicit `Typography` (`color`, `fontSize`, `fontWeight`) overrides.
NvResolvedButtonStyle resolveButtonStyle({
  int variant = NvButtonVariant.primary,
  int size = NvButtonSize.md,
  bool disabled = false,
  bool loading = false,
  bool coreDisabled = false,
  int? tintRgba,
  int visBackgroundRgba = 0,
  int visBorderColorRgba = 0,
  double visBorderWidth = 0.0,
  double visBorderRadius = 0.0,
  double? explicitOpacity,
  int? explicitColorRgba,
  double? explicitFontSize,
  int? explicitFontWeight,
}) {
  final v = clampButtonVariant(variant);
  final s = clampButtonSize(size);
  final blocked = isButtonEffectivelyDisabled(
    disabled: disabled,
    loading: loading,
    coreDisabled: coreDisabled,
  );

  final policyFill = NvButtonPolicy.buttonVariantFillRgba[v];
  final policyFg = NvButtonPolicy.buttonVariantFgRgba[v];
  final policyBorder = NvButtonPolicy.buttonVariantBorderRgba[v];

  final defaultFill = (v == NvButtonVariant.primary && tintRgba != null) ? tintRgba : policyFill;
  final fillRgba = ((visBackgroundRgba >>> 24) & 0xFF) > 0 ? visBackgroundRgba : defaultFill;

  final defaultBorder =
      ((v == NvButtonVariant.outline || v == NvButtonVariant.secondary) && tintRgba != null)
          ? tintRgba
          : policyBorder;
  final borderWidth = (visBorderWidth.isFinite && visBorderWidth > 0.0)
      ? visBorderWidth
      : (((defaultBorder >>> 24) & 0xFF) > 0 ? NvButtonPolicy.buttonBorderPx.toDouble() : 0.0);
  final borderRgba = ((visBorderColorRgba >>> 24) & 0xFF) > 0 ? visBorderColorRgba : defaultBorder;

  final radius = (visBorderRadius.isFinite && visBorderRadius > 0.0)
      ? visBorderRadius
      : NvButtonPolicy.buttonRadiusPx.toDouble();

  final defaultFg =
      ((v == NvButtonVariant.ghost || v == NvButtonVariant.outline) && tintRgba != null)
          ? tintRgba
          : policyFg;
  final fgRgba = explicitColorRgba ?? defaultFg;

  final fontSize = (explicitFontSize != null && explicitFontSize.isFinite && explicitFontSize > 0.0)
      ? explicitFontSize
      : NvButtonPolicy.buttonFontSizePx[s].toDouble();
  final fontWeight = (explicitFontWeight != null && explicitFontWeight > 0)
      ? explicitFontWeight
      : nvButtonDefaultFontWeight;

  final opacity = (explicitOpacity != null &&
          explicitOpacity.isFinite &&
          explicitOpacity >= 0.0 &&
          explicitOpacity < 1.0)
      ? explicitOpacity
      : (blocked ? nvButtonDisabledOpacity : 1.0);

  return NvResolvedButtonStyle(
    variant: v,
    size: s,
    fillRgba: fillRgba,
    fgRgba: fgRgba,
    borderRgba: borderRgba,
    borderWidth: borderWidth,
    radius: radius,
    fontSize: fontSize,
    fontWeight: fontWeight,
    minHeight: NvButtonPolicy.buttonHeightPx[s].toDouble(),
    padX: NvButtonPolicy.buttonHpadPx[s].toDouble(),
    padY: NvButtonPolicy.buttonVpadPx[s].toDouble(),
    opacity: opacity,
    effectiveDisabled: blocked,
  );
}
