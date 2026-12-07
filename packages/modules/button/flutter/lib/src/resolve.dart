/// Shared `nv.button` scene-row reader used by both [NvButtonFlutterOverlay] and
/// [NvButtonTablePainter] so visual-child deferral and `Visual`/`Typography` override resolution
/// stay identical across live widget overlays and headless canvas painting.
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

/// Decoded `nv.button` row + resolved [NvResolvedButtonStyle].
final class NvButtonDecodedNode {
  const NvButtonDecodedNode({
    required this.label,
    required this.variant,
    required this.size,
    required this.role,
    required this.disabled,
    required this.loading,
    required this.tintRgba,
    required this.style,
  });

  final String label;
  final int variant;
  final int size;
  final int role;
  final bool disabled;
  final bool loading;
  final int? tintRgba;
  final NvResolvedButtonStyle style;
}

/// Reads `nv.button` together with node-own `nv.visual`, `nv.typography`, and `nv.interaction`.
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

  bool coreDisabled;
  if (coreDisabledOverride != null) {
    coreDisabled = coreDisabledOverride;
  } else {
    final ir = s.rowOf(tree.interaction, index);
    coreDisabled = ir >= 0 && tree.interaction!.boolean(ir, InteractionTable.disabled);
  }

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
    style: style,
  );
}
