/// Shared `nv.stepper` scene-row readers used by [NvStepperFlutterOverlay] and
/// [NvStepperTablePainter] (100% web-safe).
library;

import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_stepper_dart/nativeview_stepper_dart.dart';

/// Decoded `nv.stepper` row merged with `Interaction`, `Visual`, `Typography`, and `Accessibility`.
final class NvStepperDecodedNode {
  const NvStepperDecodedNode({
    required this.row,
    required this.isRtl,
    required this.style,
    required this.pointerEventsNone,
    required this.a11yLabel,
    required this.a11yHint,
    required this.colorScheme,
    required this.hasTint,
    required this.hasExplicitTextColor,
  });

  final NvStepperRow row;
  final bool isRtl;
  final NvResolvedStepperStyle style;
  final bool pointerEventsNone;
  final String a11yLabel;
  final String a11yHint;
  final int colorScheme;
  final bool hasTint;
  final bool hasExplicitTextColor;
}

/// Reads `nv.stepper` together with `nv.visual`, `nv.typography`, `nv.accessibility`, and
/// ancestor `nv.interaction.disabled` / `pointerEvents`.
NvStepperDecodedNode decodeStepperNode(
  NvSceneTree tree,
  TableReader table,
  int rowIndex,
  int index, {
  bool? coreDisabledOverride,
}) {
  final s = tree.s;
  final row = readStepperRow(s, table, rowIndex);
  final coreDisabled = coreDisabledOverride ?? tree.isSubtreeDisabled(index);
  final pointerEventsNone = tree.isPointerEventsNone(index);
  final isRtl = s.facts.layoutDirectionAt(index) == nvLayoutDirRtl;

  var visBg = 0;
  var visBorderColor = 0;
  var visBorderWidth = 0.0;
  var visBorderRadius = 0.0;
  var explicitZeroRadius = false;
  double? explicitOpacity;

  final v = tree.visual;
  final vr = s.rowOf(v, index);
  if (vr >= 0) {
    visBg = v!.color(vr, VisualTable.background).packed;
    visBorderColor = v.color(vr, VisualTable.borderColor).packed;
    final rawBw = v.f32(vr, VisualTable.borderWidth);
    visBorderWidth = rawBw.isFinite && rawBw > 0.0 ? rawBw : 0.0;
    final rawR = v.f32(vr, VisualTable.borderRadius);
    visBorderRadius = rawR.isFinite && rawR > 0.0 ? rawR : 0.0;
    final rawOp = v.f32(vr, VisualTable.opacity);
    if (rawOp.isFinite && rawOp.clamp(0.0, 1.0) < 1.0) {
      explicitOpacity = rawOp;
    }
    final hasBg = ((visBg >>> 24) & 0xFF) > 0 || v.resource(vr, VisualTable.backgroundFill) != 0;
    final hasBorder = visBorderWidth > 0.0;
    final hasOp = explicitOpacity != null;
    final outlineW = v.f32(vr, VisualTable.outlineWidth);
    explicitZeroRadius = rawR == 0.0 &&
        !hasBg &&
        !hasBorder &&
        !hasOp &&
        v.optI32(vr, VisualTable.zIndex) == null &&
        v.resource(vr, VisualTable.boxShadows) == 0 &&
        (!outlineW.isFinite || outlineW <= 0.0) &&
        v.enumValue(vr, VisualTable.visibility) == NvVisibility.inherit &&
        v.enumValue(vr, VisualTable.overflowX) == NvOverflow.visible &&
        v.enumValue(vr, VisualTable.overflowY) == NvOverflow.visible &&
        v.enumValue(vr, VisualTable.colorScheme) == NvColorSchemeHint.auto;
  }

  final colorScheme = tree.inheritedColorScheme(index);
  final hasVisBg = ((visBg >>> 24) & 0xFF) > 0;
  int? explicitGlyphRgba;
  var hasExplicitTextColor = false;
  final typo = s.findTable(TypographyTable.key);
  final tr = s.rowOf(typo, index);
  if (tr >= 0 && typo!.isExplicit(tr, TypographyTable.color)) {
    final c = typo.color(tr, TypographyTable.color).packed;
    if (((c >>> 24) & 0xFF) > 0) {
      explicitGlyphRgba = c;
      hasExplicitTextColor = true;
    }
  }
  if (!hasExplicitTextColor && hasVisBg && typo != null) {
    final cap = s.nodeCapacity;
    for (var cur = s.indexOf(s.parentId(index)), steps = 0; cur > 0 && steps < cap; steps++) {
      final pr = s.rowOf(typo, cur);
      if (pr >= 0 && typo.isExplicit(pr, TypographyTable.color)) {
        final c = typo.color(pr, TypographyTable.color).packed;
        if (((c >>> 24) & 0xFF) > 0) {
          explicitGlyphRgba = c;
          hasExplicitTextColor = true;
        }
        break;
      }
      final pid = s.parentId(cur);
      cur = pid == 0 ? 0 : s.indexOf(pid);
    }
  }

  final style = resolveStepperStyle(
    disabled: row.disabled,
    coreDisabled: coreDisabled,
    tintRgba: row.tintRgba,
    visBackgroundRgba: visBg,
    visBorderColorRgba: visBorderColor,
    visBorderWidth: visBorderWidth,
    visBorderRadius: visBorderRadius,
    explicitZeroRadius: explicitZeroRadius,
    explicitGlyphRgba: explicitGlyphRgba,
    explicitOpacity: explicitOpacity,
    dark: colorScheme == NvColorSchemeHint.dark,
  );
  final a11y = tree.accessibilityText(index);
  return NvStepperDecodedNode(
    row: row,
    isRtl: isRtl,
    style: style,
    pointerEventsNone: pointerEventsNone,
    a11yLabel: a11y.label,
    a11yHint: a11y.hint,
    colorScheme: colorScheme,
    hasTint: row.tintRgba != null,
    hasExplicitTextColor: hasExplicitTextColor,
  );
}
