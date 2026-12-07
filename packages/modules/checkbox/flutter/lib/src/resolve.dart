/// Shared `nv.checkbox` scene-row readers used by [NvCheckboxFlutterOverlay] and
/// [NvCheckboxTablePainter] so visual-child deferral, ancestor `Interaction.disabled` /
/// `pointerEvents` inheritance, accessibility metadata, and `Visual` override resolution stay
/// identical across live widget overlays and headless canvas painting.
library;

import 'package:nativeview_checkbox_dart/nativeview_checkbox_dart.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

/// Returns `true` when node [index] owns at least one non-`display: none`, non-inline,
/// non-hoisted visual child (matching Android/Compose/Skia `hasVisualChildren`).
bool checkboxHasVisualChildren(NvSceneTree tree, int index) {
  final s = tree.s;
  final rawKids = s.children(index);
  if (rawKids.isEmpty) {
    return false;
  }
  for (var i = 0; i < rawKids.length; i++) {
    final childId = rawKids[i];
    final child = s.indexOf(childId);
    if (child <= 0 ||
        s.isInline(child) ||
        tree.isDisplayNone(child) ||
        s.overlays.topLayerState(childId) == nvTopLayerStateHoisted) {
      continue;
    }
    return true;
  }
  return false;
}

/// Returns `true` when the nearest explicit `Interaction.pointerEvents` on [index] or an ancestor
/// is [NvPointerEvents.none], bounded by node capacity.
bool isCheckboxPointerEventsNone(NvSceneTree tree, int index) {
  final inter = tree.interaction;
  if (inter == null || index <= 0) return false;
  final s = tree.s;
  final cap = s.nodeCapacity;
  for (var cur = index, steps = 0; cur > 0 && steps < cap; steps++) {
    final ir = s.rowOf(inter, cur);
    if (ir >= 0) {
      final pe = inter.optEnumValue(ir, InteractionTable.pointerEvents);
      if (pe != null) return pe == NvPointerEvents.none;
    }
    final parentId = s.parentId(cur);
    cur = parentId == 0 ? 0 : s.indexOf(parentId);
  }
  return false;
}

/// Returns `true` when [index] or any ancestor sets `Interaction.disabled`, bounded by capacity.
bool isCheckboxSubtreeDisabled(NvSceneTree tree, int index) {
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
({String label, String hint}) readCheckboxAccessibility(NvSceneTree tree, int index) {
  final s = tree.s;
  final a11y = s.findTable(AccessibilityTable.key);
  final ar = s.rowOf(a11y, index);
  if (ar < 0) return (label: '', hint: '');
  return (
    label: s.str(a11y!, ar, AccessibilityTable.label),
    hint: s.str(a11y, ar, AccessibilityTable.hint),
  );
}

/// Decoded `nv.checkbox` row merged with inherited `Interaction`, `Visual`, and `Accessibility`.
final class NvCheckboxDecodedNode {
  const NvCheckboxDecodedNode({
    required this.style,
    required this.pointerEventsNone,
    required this.label,
    required this.a11yLabel,
    required this.a11yHint,
  });

  final NvResolvedCheckboxStyle style;
  final bool pointerEventsNone;
  final String label;
  final String a11yLabel;
  final String a11yHint;
}

/// Reads `nv.checkbox` together with node-own `nv.visual`, `nv.accessibility`, and ancestor
/// `nv.interaction.disabled` / `pointerEvents`.
NvCheckboxDecodedNode decodeCheckboxNode(
  NvSceneTree tree,
  TableReader table,
  int row,
  int index, {
  bool? coreDisabledOverride,
}) {
  final s = tree.s;
  final state = clampCheckboxState(table.enumValue(row, CheckboxTable.state));
  final disabled = table.boolean(row, CheckboxTable.disabled);
  final label = s.str(table, row, CheckboxTable.label);
  final tintRgba = table.optColor(row, CheckboxTable.tint)?.packed;
  final coreDisabled = coreDisabledOverride ?? isCheckboxSubtreeDisabled(tree, index);
  final pointerEventsNone = isCheckboxPointerEventsNone(tree, index);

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
    if (rawOp.isFinite && rawOp.clamp(0.0, 1.0) < 1.0) {
      explicitOpacity = rawOp;
    }
  }

  final style = resolveCheckboxStyle(
    state: state,
    disabled: disabled,
    coreDisabled: coreDisabled,
    tintRgba: tintRgba,
    visBackgroundRgba: visBg,
    visBorderColorRgba: visBorderColor,
    visBorderWidth: visBorderWidth,
    visBorderRadius: visBorderRadius,
    explicitOpacity: explicitOpacity,
  );
  final a11y = readCheckboxAccessibility(tree, index);
  return NvCheckboxDecodedNode(
    style: style,
    pointerEventsNone: pointerEventsNone,
    label: label,
    a11yLabel: a11y.label,
    a11yHint: a11y.hint,
  );
}
