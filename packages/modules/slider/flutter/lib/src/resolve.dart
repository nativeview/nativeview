/// Shared `nv.slider` scene-row readers used by [NvSliderFlutterOverlay] and
/// [NvSliderTablePainter] so visual-child deferral, ancestor `Interaction.disabled` /
/// `pointerEvents` inheritance, accessibility metadata, and `Visual` override resolution stay
/// identical across live widget overlays and headless canvas painting.
library;

import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_slider_dart/nativeview_slider_dart.dart';

/// Returns `true` when node [index] owns at least one non-`display: none`, non-inline,
/// non-hoisted visual child (matching Android/Compose/Skia `hasVisualChildren`).
bool sliderHasVisualChildren(NvSceneTree tree, int index) {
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
bool isSliderPointerEventsNone(NvSceneTree tree, int index) {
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
bool isSliderSubtreeDisabled(NvSceneTree tree, int index) {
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
({String label, String hint}) readSliderAccessibility(NvSceneTree tree, int index) {
  final s = tree.s;
  final a11y = s.findTable(AccessibilityTable.key);
  final ar = s.rowOf(a11y, index);
  if (ar < 0) return (label: '', hint: '');
  return (
    label: s.str(a11y!, ar, AccessibilityTable.label),
    hint: s.str(a11y, ar, AccessibilityTable.hint),
  );
}

/// Decoded `nv.slider` row merged with inherited `Interaction`, `Visual`, and `Accessibility`.
final class NvSliderDecodedNode {
  const NvSliderDecodedNode({
    required this.value,
    required this.min,
    required this.max,
    required this.step,
    required this.vertical,
    required this.isRtl,
    required this.style,
    required this.pointerEventsNone,
    required this.label,
    required this.a11yLabel,
    required this.a11yHint,
  });

  final double value;
  final double min;
  final double max;
  final double step;
  final bool vertical;
  final bool isRtl;
  final NvResolvedSliderStyle style;
  final bool pointerEventsNone;
  final String label;
  final String a11yLabel;
  final String a11yHint;
}

/// Reads `nv.slider` together with node-own `nv.visual`, `nv.accessibility`, and ancestor
/// `nv.interaction.disabled` / `pointerEvents`.
NvSliderDecodedNode decodeSliderNode(
  NvSceneTree tree,
  TableReader table,
  int row,
  int index, {
  bool? coreDisabledOverride,
}) {
  final s = tree.s;
  final value = table.f32(row, SliderTable.value);
  final min = table.f32(row, SliderTable.min);
  final max = table.f32(row, SliderTable.max);
  final step = table.f32(row, SliderTable.step);
  final disabled = table.boolean(row, SliderTable.disabled);
  final vertical = table.boolean(row, SliderTable.vertical);
  final label = s.str(table, row, SliderTable.label);
  final tintRgba = table.optColor(row, SliderTable.tint)?.packed;
  final coreDisabled = coreDisabledOverride ?? isSliderSubtreeDisabled(tree, index);
  final pointerEventsNone = isSliderPointerEventsNone(tree, index);
  final isRtl = s.facts.layoutDirectionAt(index) == nvLayoutDirRtl;

  var visBg = 0;
  double? explicitOpacity;
  final v = tree.visual;
  final vr = s.rowOf(v, index);
  if (vr >= 0) {
    visBg = v!.color(vr, VisualTable.background).packed;
    final rawOp = v.f32(vr, VisualTable.opacity);
    if (rawOp.isFinite && rawOp.clamp(0.0, 1.0) < 1.0) {
      explicitOpacity = rawOp;
    }
  }

  final style = resolveSliderStyle(
    disabled: disabled,
    coreDisabled: coreDisabled,
    tintRgba: tintRgba,
    visBackgroundRgba: visBg,
    explicitOpacity: explicitOpacity,
  );
  final a11y = readSliderAccessibility(tree, index);
  return NvSliderDecodedNode(
    value: value,
    min: min,
    max: max,
    step: step,
    vertical: vertical,
    isRtl: isRtl,
    style: style,
    pointerEventsNone: pointerEventsNone,
    label: label,
    a11yLabel: a11y.label,
    a11yHint: a11y.hint,
  );
}
