/// Shared `nv.button` and `nv.pressable` scene-row readers used by [NvButtonFlutterOverlay],
/// [NvPressableFlutterOverlay], and [NvButtonTablePainter] so visual-child deferral, ancestor
/// `Interaction.disabled` inheritance, accessibility metadata, and `Visual`/`Typography` override
/// resolution stay identical across live widget overlays and headless canvas painting.
library;

import 'package:nativeview_button_dart/nativeview_button_dart.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

/// Returns `true` when node [index] owns at least one non-`display: none` child.
bool buttonHasVisualChildren(NvSceneTree tree, int index) {
  final s = tree.s;
  final rawKids = s.children(index);
  if (rawKids.isEmpty) {
    return false;
  }
  for (var i = 0; i < rawKids.length; i++) {
    final child = s.indexOf(rawKids[i]);
    if (child <= 0 || tree.isDisplayNone(child)) {
      continue;
    }
    return true;
  }
  return false;
}

/// Returns `true` when [index] or any ancestor sets `Interaction.disabled`, bounded by capacity.
bool isSubtreeInteractionDisabled(NvSceneTree tree, int index) {
  final inter = tree.interaction;
  if (inter == null || index <= 0) return false;
  final s = tree.s;
  final cap = s.nodeCapacity;
  for (var cur = index, steps = 0; cur > 0 && steps < cap; steps++) {
    final ir = s.rowOf(inter, cur);
    if (ir >= 0 && inter.boolean(ir, InteractionTable.disabled)) {
      return true;
    }
    final parentId = s.parentId(cur);
    cur = parentId == 0 ? 0 : s.indexOf(parentId);
  }
  return false;
}

/// Reads optional `Accessibility.label` and `Accessibility.hint` for node [index].
({String label, String hint}) readButtonAccessibility(NvSceneTree tree, int index) {
  final s = tree.s;
  final a11y = s.findTable(AccessibilityTable.key);
  final ar = s.rowOf(a11y, index);
  if (ar < 0) return (label: '', hint: '');
  return (
    label: s.str(a11y!, ar, AccessibilityTable.label),
    hint: s.str(a11y, ar, AccessibilityTable.hint),
  );
}

/// Decoded `nv.button` row + resolved [NvResolvedButtonStyle] and accessibility metadata.
final class NvButtonDecodedNode {
  const NvButtonDecodedNode({
    required this.label,
    required this.variant,
    required this.size,
    required this.role,
    required this.disabled,
    required this.loading,
    required this.tintRgba,
    required this.hasExplicitOpacity,
    required this.a11yLabel,
    required this.a11yHint,
    required this.style,
  });

  final String label;
  final int variant;
  final int size;
  final int role;
  final bool disabled;
  final bool loading;
  final int? tintRgba;
  final bool hasExplicitOpacity;
  final String a11yLabel;
  final String a11yHint;
  final NvResolvedButtonStyle style;
}

/// Reads `nv.button` together with node-own `nv.visual`, `nv.typography`, `nv.accessibility`, and
/// ancestor-inherited `nv.interaction.disabled`.
NvButtonDecodedNode decodeButtonNode(
  NvSceneTree tree,
  TableReader table,
  int row,
  int index, {
  bool? coreDisabledOverride,
}) {
  final s = tree.s;
  final label = s.str(table, row, ButtonTable.label);
  final variant = table.enumValue(row, ButtonTable.variant);
  final size = table.enumValue(row, ButtonTable.size);
  final role = table.enumValue(row, ButtonTable.role);
  final disabled = table.boolean(row, ButtonTable.disabled);
  final loading = table.boolean(row, ButtonTable.loading);
  final tintRgba = table.optColor(row, ButtonTable.tint)?.packed;

  final coreDisabled = coreDisabledOverride ?? isSubtreeInteractionDisabled(tree, index);

  var visBg = 0;
  var visBorderColor = 0;
  var visBorderWidth = 0.0;
  var visBorderRadius = 0.0;
  double? explicitOpacity;
  final v = tree.visual;
  final vr = s.rowOf(v, index);
  if (vr >= 0) {
    visBg = v!.color(vr, VisualTable.background).packed;
    visBorderColor = v.color(vr, VisualTable.borderColor).packed;
    visBorderWidth = v.f32(vr, VisualTable.borderWidth);
    visBorderRadius = v.f32(vr, VisualTable.borderRadius);
    final rawOp = v.f32(vr, VisualTable.opacity);
    if (rawOp.isFinite && rawOp >= 0.0 && rawOp < 1.0) {
      explicitOpacity = rawOp;
    }
  }

  int? explicitColor;
  double? explicitFontSize;
  int? explicitFontWeight;
  final typo = s.findTable(TypographyTable.key);
  final tr = s.rowOf(typo, index);
  if (tr >= 0) {
    final mask = typo!.explicitMask(tr);
    if (TypographyTable.color.isExplicitIn(mask)) {
      explicitColor = typo.color(tr, TypographyTable.color).packed;
    }
    if (TypographyTable.fontSize.isExplicitIn(mask)) {
      explicitFontSize = typo.f32(tr, TypographyTable.fontSize);
    }
    if (TypographyTable.fontWeight.isExplicitIn(mask)) {
      explicitFontWeight = typo.u32(tr, TypographyTable.fontWeight);
    }
  }

  final a11y = readButtonAccessibility(tree, index);

  final style = resolveButtonStyle(
    variant: variant,
    size: size,
    disabled: disabled,
    loading: loading,
    coreDisabled: coreDisabled,
    tintRgba: tintRgba,
    visBackgroundRgba: visBg,
    visBorderColorRgba: visBorderColor,
    visBorderWidth: visBorderWidth,
    visBorderRadius: visBorderRadius,
    explicitOpacity: explicitOpacity,
    explicitColorRgba: explicitColor,
    explicitFontSize: explicitFontSize,
    explicitFontWeight: explicitFontWeight,
  );

  return NvButtonDecodedNode(
    label: label,
    variant: variant,
    size: size,
    role: role,
    disabled: disabled,
    loading: loading,
    tintRgba: tintRgba,
    hasExplicitOpacity: explicitOpacity != null,
    a11yLabel: a11y.label,
    a11yHint: a11y.hint,
    style: style,
  );
}

/// Decoded `nv.pressable` row with inherited disabled state and accessibility metadata.
final class NvPressableDecodedNode {
  const NvPressableDecodedNode({
    required this.role,
    required this.disabled,
    required this.loading,
    required this.effectiveDisabled,
    required this.a11yLabel,
    required this.a11yHint,
  });

  final int role;
  final bool disabled;
  final bool loading;
  final bool effectiveDisabled;
  final String a11yLabel;
  final String a11yHint;
}

/// Reads `nv.pressable` together with ancestor-inherited `nv.interaction.disabled` and a11y.
NvPressableDecodedNode decodePressableNode(
  NvSceneTree tree,
  TableReader table,
  int row,
  int index, {
  bool? coreDisabledOverride,
}) {
  final role = table.enumValue(row, PressableTable.role);
  final disabled = table.boolean(row, PressableTable.disabled);
  final loading = table.boolean(row, PressableTable.loading);
  final coreDisabled = coreDisabledOverride ?? isSubtreeInteractionDisabled(tree, index);
  final a11y = readButtonAccessibility(tree, index);
  return NvPressableDecodedNode(
    role: role,
    disabled: disabled,
    loading: loading,
    effectiveDisabled: isButtonEffectivelyDisabled(
      disabled: disabled,
      loading: loading,
      coreDisabled: coreDisabled,
    ),
    a11yLabel: a11y.label,
    a11yHint: a11y.hint,
  );
}
