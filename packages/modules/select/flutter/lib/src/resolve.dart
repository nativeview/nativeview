/// Shared `nv.select` scene-row readers used by [NvSelectFlutterOverlay] and
/// [NvSelectTablePainter] so visual-child deferral, options resource decoding, ancestor
/// `Interaction.disabled` / `pointerEvents` inheritance, accessibility metadata, and `Visual` /
/// `Typography` override resolution stay identical across live widget overlays and canvas painting.
library;

import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_select_dart/nativeview_select_dart.dart';

/// Returns `true` when node [index] owns at least one non-`display: none`, non-inline,
/// non-hoisted visual child.
bool selectHasVisualChildren(NvSceneTree tree, int index) {
  final s = tree.s;
  final rawKids = s.children(index);
  if (rawKids.isEmpty) return false;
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
bool isSelectPointerEventsNone(NvSceneTree tree, int index) {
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
bool isSelectSubtreeDisabled(NvSceneTree tree, int index) {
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

/// Resolves inherited `Visual.colorScheme` by walking from [index] to the root for the nearest
/// explicit [NvColorSchemeHint.light] or [NvColorSchemeHint.dark], or [NvColorSchemeHint.auto].
int resolveSelectColorScheme(NvSceneTree tree, int index) {
  final v = tree.visual;
  if (v == null || index <= 0) return NvColorSchemeHint.auto;
  final s = tree.s;
  final cap = s.nodeCapacity;
  for (var cur = index, steps = 0; cur > 0 && steps < cap; steps++) {
    final vr = s.rowOf(v, cur);
    if (vr >= 0) {
      final cs = v.enumValue(vr, VisualTable.colorScheme);
      if (cs == NvColorSchemeHint.dark || cs == NvColorSchemeHint.light) return cs;
    }
    final parentId = s.parentId(cur);
    cur = parentId == 0 ? 0 : s.indexOf(parentId);
  }
  return NvColorSchemeHint.auto;
}

/// Reads optional `Accessibility.label` and `Accessibility.hint` for node [index].
({String label, String hint}) readSelectAccessibility(NvSceneTree tree, int index) {
  final s = tree.s;
  final a11y = s.findTable(AccessibilityTable.key);
  final ar = s.rowOf(a11y, index);
  if (ar < 0) return (label: '', hint: '');
  return (
    label: s.str(a11y!, ar, AccessibilityTable.label),
    hint: s.str(a11y, ar, AccessibilityTable.hint),
  );
}

/// Decoded `nv.select` row merged with decoded options, `Interaction`, `Visual`, `Typography`,
/// and `Accessibility`.
final class NvSelectDecodedNode {
  const NvSelectDecodedNode({
    required this.options,
    required this.selectedIndex,
    required this.placeholder,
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
    required this.hasExplicitTextColor,
  });

  final List<NvSelectOption> options;
  final int selectedIndex;
  final String placeholder;
  final String label;
  final bool isRtl;
  final NvResolvedSelectStyle style;
  final double fontSize;
  final int fontWeight;
  final bool pointerEventsNone;
  final String a11yLabel;
  final String a11yHint;
  final int colorScheme;
  final bool hasTint;
  final bool hasExplicitTextColor;

  bool get hasValidSelection => selectedIndex >= 0 && selectedIndex < options.length;

  String get displayText => hasValidSelection ? options[selectedIndex].label : placeholder;
}

/// Reads `nv.select` together with `nv.res.select_options`, `nv.visual`, `nv.typography`,
/// `nv.accessibility`, and ancestor `nv.interaction.disabled` / `pointerEvents`.
NvSelectDecodedNode decodeSelectNode(
  NvSceneTree tree,
  TableReader table,
  int row,
  int index, {
  NvSceneResources? resources,
  bool? coreDisabledOverride,
}) {
  final s = tree.s;
  final optionsId = table.resource(row, SelectTable.options);
  final res = resources ?? tree.resources;
  final rawBytes =
      optionsId == 0 ? null : res?.payload(optionsId, expectedKind: SelectTable.optionsResourceKind);
  final options = rawBytes == null
      ? const <NvSelectOption>[]
      : (decodeSelectOptions(rawBytes) ?? const <NvSelectOption>[]);

  final selectedIndex = table.i32(row, SelectTable.selectedIndex);
  final placeholder = s.str(table, row, SelectTable.placeholder);
  final disabled = table.boolean(row, SelectTable.disabled);
  final label = s.str(table, row, SelectTable.label);
  final tintRgba = table.optColor(row, SelectTable.tint)?.packed;
  final coreDisabled = coreDisabledOverride ?? isSelectSubtreeDisabled(tree, index);
  final pointerEventsNone = isSelectPointerEventsNone(tree, index);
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
        v.enumValue(vr, VisualTable.overflowY) == NvOverflow.visible;
  }

  final colorScheme = resolveSelectColorScheme(tree, index);
  final hasVisBg = ((visBg >>> 24) & 0xFF) > 0;
  int? explicitTextRgba;
  var hasExplicitTextColor = false;
  var fontSize = 14.0;
  var fontWeight = 400;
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

  final style = resolveSelectStyle(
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
  final a11y = readSelectAccessibility(tree, index);
  return NvSelectDecodedNode(
    options: options,
    selectedIndex: selectedIndex,
    placeholder: placeholder,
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
    hasExplicitTextColor: hasExplicitTextColor,
  );
}
