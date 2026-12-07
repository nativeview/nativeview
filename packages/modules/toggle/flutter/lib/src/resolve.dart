/// Shared `nv.toggle` scene-row readers used by [NvToggleFlutterOverlay] and
/// [NvToggleTablePainter] so visual-child deferral, ancestor `Interaction.disabled` inheritance,
/// accessibility metadata, and `Visual` override resolution stay identical across live widget
/// overlays and headless canvas painting.
library;

import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_toggle_dart/nativeview_toggle_dart.dart';

/// Default checked track tint (`rgb(0, 122, 255)` packed little-endian RGBA).
const int nvToggleDefaultCheckedTint = 0xFFFF7A00;

/// Implicit disabled opacity when no explicit `Visual.opacity` is authored.
const double nvToggleDisabledOpacity = 0.5;

/// Returns `true` when node [index] owns at least one non-`display: none`, non-inline,
/// non-hoisted visual child (matching Android/Compose/Skia `hasVisualChildren`).
bool toggleHasVisualChildren(NvSceneTree tree, int index) {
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
bool isTogglePointerEventsNone(NvSceneTree tree, int index) {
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
bool isToggleSubtreeDisabled(NvSceneTree tree, int index) {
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
({String label, String hint}) readToggleAccessibility(NvSceneTree tree, int index) {
  final s = tree.s;
  final a11y = s.findTable(AccessibilityTable.key);
  final ar = s.rowOf(a11y, index);
  if (ar < 0) return (label: '', hint: '');
  return (
    label: s.str(a11y!, ar, AccessibilityTable.label),
    hint: s.str(a11y, ar, AccessibilityTable.hint),
  );
}

/// Decoded `nv.toggle` row merged with inherited `Interaction.disabled`, `pointerEvents`, `Visual`, and a11y.
final class NvToggleDecodedNode {
  const NvToggleDecodedNode({
    required this.checked,
    required this.disabled,
    required this.effectiveDisabled,
    required this.pointerEventsNone,
    required this.label,
    required this.tintRgba,
    required this.visBgRgba,
    required this.hasExplicitOpacity,
    required this.opacity,
    required this.a11yLabel,
    required this.a11yHint,
  });

  final bool checked;
  final bool disabled;
  final bool effectiveDisabled;
  final bool pointerEventsNone;
  final String label;
  final int? tintRgba;
  final int visBgRgba;
  final bool hasExplicitOpacity;
  final double opacity;
  final String a11yLabel;
  final String a11yHint;
}

/// Reads `nv.toggle` together with node-own `nv.visual`, `nv.accessibility`, and ancestor
/// `nv.interaction.disabled` / `pointerEvents`.
NvToggleDecodedNode decodeToggleNode(
  NvSceneTree tree,
  TableReader table,
  int row,
  int index, {
  bool? coreDisabledOverride,
}) {
  final s = tree.s;
  final checked = table.boolean(row, ToggleTable.checked);
  final disabled = table.boolean(row, ToggleTable.disabled);
  final label = s.str(table, row, ToggleTable.label);
  final tintRgba = table.optColor(row, ToggleTable.tint)?.packed;
  final coreDisabled = coreDisabledOverride ?? isToggleSubtreeDisabled(tree, index);
  final effectiveDisabled = disabled || coreDisabled;
  final pointerEventsNone = isTogglePointerEventsNone(tree, index);

  var visBg = 0;
  var hasExplicitOpacity = false;
  var opacity = 1.0;
  final v = tree.visual;
  final vr = s.rowOf(v, index);
  if (vr >= 0) {
    visBg = v!.color(vr, VisualTable.background).packed;
    final rawOp = v.f32(vr, VisualTable.opacity);
    if (rawOp.isFinite && rawOp >= 0.0 && rawOp < 1.0) {
      hasExplicitOpacity = true;
      opacity = rawOp;
    }
  }

  final a11y = readToggleAccessibility(tree, index);
  return NvToggleDecodedNode(
    checked: checked,
    disabled: disabled,
    effectiveDisabled: effectiveDisabled,
    pointerEventsNone: pointerEventsNone,
    label: label,
    tintRgba: tintRgba,
    visBgRgba: visBg,
    hasExplicitOpacity: hasExplicitOpacity,
    opacity: opacity,
    a11yLabel: a11y.label,
    a11yHint: a11y.hint,
  );
}
