/// Pure-Dart state and style resolution for `nv.checkbox`, derived from single-source
/// [NvCheckboxPolicy] and [NvCheckboxState] merged with optional `tint` and `Visual` overrides.
library;

import 'nv_checkbox_policy.generated.dart';
import 'nv_checkbox_values.generated.dart';

/// Implicit opacity applied to disabled checkboxes when `Visual.opacity` is unset.
const double nvCheckboxDisabledOpacity = 0.5;

/// Default logical checkbox box size in px from [NvCheckboxPolicy].
double get nvCheckboxDefaultBoxSize => NvCheckboxPolicy.checkboxBoxSizePx.toDouble();

/// Default disabled muted RGBA word from [NvCheckboxPolicy].
int get nvCheckboxDefaultDisabledRgba => NvCheckboxPolicy.checkboxDisabledRgba;

/// Clamps a raw wire `CheckboxState` discriminant into a valid [NvCheckboxState] constant.
int clampCheckboxState(int raw) {
  if (raw == NvCheckboxState.checked || raw == NvCheckboxState.indeterminate) {
    return raw;
  }
  return NvCheckboxState.unchecked;
}

/// Converts a wire [NvCheckboxState] into Flutter's tri-state `bool?` (`true` = checked,
/// `false` = unchecked, `null` = indeterminate).
bool? checkboxStateToTriBool(int state) => switch (clampCheckboxState(state)) {
      NvCheckboxState.checked => true,
      NvCheckboxState.indeterminate => null,
      _ => false,
    };

/// Returns the canonical next [NvCheckboxState] on user activation (`Unchecked` / `Indeterminate`
/// advance to `Checked`; `Checked` advances to `Unchecked`).
int checkboxToggledState(int state) =>
    clampCheckboxState(state) == NvCheckboxState.checked
        ? NvCheckboxState.unchecked
        : NvCheckboxState.checked;

/// Scales the alpha channel of a packed engine RGBA word (`r | g << 8 | b << 16 | a << 24`).
int checkboxScaleAlpha(int packedRgba, double factor) {
  final clamped = factor.isFinite ? factor.clamp(0.0, 1.0) : 1.0;
  final alpha = (((packedRgba >>> 24) & 0xFF) * clamped).round().clamp(0, 255);
  return (packedRgba & 0x00FFFFFF) | (alpha << 24);
}

/// Resolved geometry, colors (packed engine RGBA), and opacity for one standalone `nv.checkbox`.
final class NvResolvedCheckboxStyle {
  const NvResolvedCheckboxStyle({
    required this.state,
    required this.accentRgba,
    required this.uncheckedFillRgba,
    required this.borderRgba,
    required this.checkRgba,
    required this.borderWidth,
    required this.radius,
    required this.opacity,
    required this.hasExplicitOpacity,
    required this.effectiveDisabled,
  });

  final int state;
  final int accentRgba;
  final int uncheckedFillRgba;
  final int borderRgba;
  final int checkRgba;
  final double borderWidth;
  final double radius;
  final double opacity;
  final bool hasExplicitOpacity;
  final bool effectiveDisabled;

  bool get isChecked => state == NvCheckboxState.checked;
  bool get isIndeterminate => state == NvCheckboxState.indeterminate;
  bool get isActive => state != NvCheckboxState.unchecked;

  @override
  bool operator ==(Object other) =>
      other is NvResolvedCheckboxStyle &&
      other.state == state &&
      other.accentRgba == accentRgba &&
      other.uncheckedFillRgba == uncheckedFillRgba &&
      other.borderRgba == borderRgba &&
      other.checkRgba == checkRgba &&
      other.borderWidth == borderWidth &&
      other.radius == radius &&
      other.opacity == opacity &&
      other.hasExplicitOpacity == hasExplicitOpacity &&
      other.effectiveDisabled == effectiveDisabled;

  @override
  int get hashCode => Object.hash(
        state,
        accentRgba,
        uncheckedFillRgba,
        borderRgba,
        checkRgba,
        borderWidth,
        radius,
        opacity,
        hasExplicitOpacity,
        effectiveDisabled,
      );
}

/// Resolves `nv.checkbox` colors, border geometry, and opacity from [NvCheckboxPolicy] merged with
/// optional `tint` and `Visual` (`background`, `borderColor`, `borderWidth`, `borderRadius`,
/// `opacity`) overrides.
NvResolvedCheckboxStyle resolveCheckboxStyle({
  int state = NvCheckboxState.unchecked,
  bool disabled = false,
  bool coreDisabled = false,
  int? tintRgba,
  int visBackgroundRgba = 0,
  int visBorderColorRgba = 0,
  double visBorderWidth = 0.0,
  double visBorderRadius = 0.0,
  bool hasExplicitBorderRadius = false,
  double? explicitOpacity,
}) {
  final st = clampCheckboxState(state);
  final effectiveDisabled = disabled || coreDisabled;
  final accentRgba = tintRgba ?? NvCheckboxPolicy.checkboxAccentRgba;
  final hasVisBg = ((visBackgroundRgba >>> 24) & 0xFF) > 0;
  final hasVisBorder = (visBorderWidth.isFinite && visBorderWidth > 0.0) ||
      ((visBorderColorRgba >>> 24) & 0xFF) > 0;
  final uncheckedFillRgba = hasVisBg ? visBackgroundRgba : NvCheckboxPolicy.checkboxFillRgba;
  final borderRgba =
      ((visBorderColorRgba >>> 24) & 0xFF) > 0 ? visBorderColorRgba : NvCheckboxPolicy.checkboxBorderRgba;
  final borderWidth = (visBorderWidth.isFinite && visBorderWidth > 0.0)
      ? visBorderWidth
      : NvCheckboxPolicy.checkboxBorderPx.toDouble();
  final double radius;
  if (visBorderRadius.isFinite && visBorderRadius > 0.0) {
    radius = visBorderRadius;
  } else if ((hasExplicitBorderRadius || hasVisBg || hasVisBorder) &&
      visBorderRadius.isFinite &&
      visBorderRadius == 0.0) {
    radius = 0.0;
  } else {
    radius = NvCheckboxPolicy.checkboxRadiusPx.toDouble();
  }

  final hasExplicitOpacity =
      explicitOpacity != null && explicitOpacity.isFinite && explicitOpacity.clamp(0.0, 1.0) < 1.0;
  final opacity = hasExplicitOpacity
      ? explicitOpacity.clamp(0.0, 1.0).toDouble()
      : (effectiveDisabled ? nvCheckboxDisabledOpacity : 1.0);

  return NvResolvedCheckboxStyle(
    state: st,
    accentRgba: accentRgba,
    uncheckedFillRgba: uncheckedFillRgba,
    borderRgba: borderRgba,
    checkRgba: NvCheckboxPolicy.checkboxCheckRgba,
    borderWidth: borderWidth,
    radius: radius,
    opacity: opacity,
    hasExplicitOpacity: hasExplicitOpacity,
    effectiveDisabled: effectiveDisabled,
  );
}
