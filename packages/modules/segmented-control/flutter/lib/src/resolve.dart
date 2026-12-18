/// Shared `nv.segmented_control` scene-row readers used by
/// [NvSegmentedControlFlutterOverlay] and [NvSegmentedControlTablePainter].
library;

import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_segmented_control_dart/nativeview_segmented_control_dart.dart';

/// Decoded `nv.segmented_control` row merged with options, `Interaction`, `Visual`,
/// `Typography`, and `Accessibility`.
final class NvSegmentedControlDecodedNode {
  const NvSegmentedControlDecodedNode({
    required this.options,
    required this.selectedIndex,
    required this.label,
    required this.isRtl,
    required this.style,
    required this.fontSize,
    required this.fontWeight,
    required this.pointerEventsNone,
    required this.a11yLabel,
    required this.a11yHint,
    required this.colorScheme,
    required this.hasTint,
    required this.tintRgba,
    required this.hasExplicitTextColor,
  });

  final List<NvSegmentOption> options;
  final int selectedIndex;
  final String label;
  final bool isRtl;
  final NvResolvedSegmentedControlStyle style;
  final double fontSize;
  final int fontWeight;
  final bool pointerEventsNone;
  final String a11yLabel;
  final String a11yHint;
  final int colorScheme;
  final bool hasTint;
  final int? tintRgba;
  final bool hasExplicitTextColor;

  bool get hasValidSelection => selectedIndex >= 0 && selectedIndex < options.length;
}

/// Reads `nv.segmented_control` together with `nv.res.segmented_options`, `nv.visual`,
/// `nv.typography`, `nv.accessibility`, and ancestor `nv.interaction`.
NvSegmentedControlDecodedNode decodeSegmentedControlNode(
  NvSceneTree tree,
  TableReader table,
  int row,
  int index, {
  NvSceneResources? resources,
  bool? coreDisabledOverride,
}) {
  final s = tree.s;
  final optionsId = table.resource(row, SegmentedControlTable.options);
  final res = resources ?? tree.resources;
  final rawBytes = optionsId == 0
      ? null
      : res?.payload(optionsId, expectedKind: SegmentedControlTable.optionsResourceKind);
  final options = rawBytes == null
      ? const <NvSegmentOption>[]
      : (decodeSegmentedOptions(rawBytes) ?? const <NvSegmentOption>[]);

  final selectedIndex = table.i32(row, SegmentedControlTable.selectedIndex);
  final disabled = table.boolean(row, SegmentedControlTable.disabled);
  final label = s.str(table, row, SegmentedControlTable.label);
  final tintRgba = table.optColor(row, SegmentedControlTable.tint)?.packed;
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
  int? explicitTextRgba;
  var hasExplicitTextColor = false;
  var fontSize = 13.0;
  var fontWeight = 500;
  final typo = s.findTable(TypographyTable.key);
  final tr = s.rowOf(typo, index);
  if (tr >= 0) {
    if (typo!.isExplicit(tr, TypographyTable.color)) {
      final c = typo.color(tr, TypographyTable.color).packed;
      if (((c >>> 24) & 0xFF) > 0) {
        explicitTextRgba = c;
        hasExplicitTextColor = true;
      }
    }
    if (typo.isExplicit(tr, TypographyTable.fontSize)) {
      final fs = typo.f32(tr, TypographyTable.fontSize);
      if (fs.isFinite && fs > 0.0) fontSize = fs;
    }
    if (typo.isExplicit(tr, TypographyTable.fontWeight)) {
      final fw = typo.u32(tr, TypographyTable.fontWeight);
      if (fw > 0) fontWeight = fw;
    }
  }
  if (!hasExplicitTextColor && hasVisBg && typo != null) {
    final cap = s.nodeCapacity;
    for (var cur = s.indexOf(s.parentId(index)), steps = 0; cur > 0 && steps < cap; steps++) {
      final pr = s.rowOf(typo, cur);
      if (pr >= 0 && typo.isExplicit(pr, TypographyTable.color)) {
        final c = typo.color(pr, TypographyTable.color).packed;
        if (((c >>> 24) & 0xFF) > 0) {
          explicitTextRgba = c;
          hasExplicitTextColor = true;
        }
        break;
      }
      final pid = s.parentId(cur);
      cur = pid == 0 ? 0 : s.indexOf(pid);
    }
  }

  final style = resolveSegmentedControlStyle(
    disabled: disabled,
    coreDisabled: coreDisabled,
    tintRgba: tintRgba,
    visBackgroundRgba: visBg,
    visBorderColorRgba: visBorderColor,
    visBorderWidth: visBorderWidth,
    visBorderRadius: visBorderRadius,
    explicitZeroRadius: explicitZeroRadius,
    explicitTextRgba: explicitTextRgba,
    explicitOpacity: explicitOpacity,
    dark: colorScheme == NvColorSchemeHint.dark,
  );
  final a11y = tree.accessibilityText(index);
  return NvSegmentedControlDecodedNode(
    options: options,
    selectedIndex: selectedIndex,
    label: label,
    isRtl: isRtl,
    style: style,
    fontSize: fontSize,
    fontWeight: fontWeight,
    pointerEventsNone: pointerEventsNone,
    a11yLabel: a11y.label,
    a11yHint: a11y.hint,
    colorScheme: colorScheme,
    hasTint: tintRgba != null,
    tintRgba: tintRgba,
    hasExplicitTextColor: hasExplicitTextColor,
  );
}
