/// Shared `nv.checkbox` scene-row readers used by [NvCheckboxFlutterOverlay] and
/// [NvCheckboxTablePainter] so visual-child deferral, ancestor `Interaction.disabled` /
/// `pointerEvents` inheritance, accessibility metadata, and `Visual` override resolution stay
/// identical across live widget overlays and headless canvas painting.
library;

import 'package:nativeview_checkbox_dart/nativeview_checkbox_dart.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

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
  final coreDisabled = coreDisabledOverride ?? tree.isSubtreeDisabled(index);
  final pointerEventsNone = tree.isPointerEventsNone(index);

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
  final a11y = tree.accessibilityText(index);
  return NvCheckboxDecodedNode(
    style: style,
    pointerEventsNone: pointerEventsNone,
    label: label,
    a11yLabel: a11y.label,
    a11yHint: a11y.hint,
  );
}
