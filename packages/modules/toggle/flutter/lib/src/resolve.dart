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
  final coreDisabled = coreDisabledOverride ?? tree.isSubtreeDisabled(index);
  final effectiveDisabled = disabled || coreDisabled;
  final pointerEventsNone = tree.isPointerEventsNone(index);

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

  final a11y = tree.accessibilityText(index);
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
