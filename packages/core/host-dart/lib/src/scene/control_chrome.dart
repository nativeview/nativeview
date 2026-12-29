/// Pure-Dart scene tree queries and control visual/typography metadata shared by `NvSceneTree`
/// and Flutter/Dart control leaves (`color-picker`, `date-picker`, `segmented-control`, `select`,
/// `stepper`, `time-picker`). Zero Flutter or `dart:ui` imports; web-safe.
library;

import '../generated/nv_abi_const.generated.dart';
import '../generated/nv_tables.generated.dart';
import 'reader.dart';
import 'table_reader.dart';

/// First non-null [probe] result over [index] and its live ancestors (nearest first), bounded
/// by node capacity so a corrupt parent chain cannot hang the walk; `null` when none answers.
T? nvInheritedNode<T extends Object>(SceneReader s, int index, T? Function(int index) probe) {
  var cur = index, depth = 0;
  while (cur > 0 && cur < s.nodeCapacity && s.isLive(cur) && depth < s.nodeCapacity) {
    final hit = probe(cur);
    if (hit != null) return hit;
    final pid = s.parentId(cur);
    if (pid == 0) break;
    final next = s.indexOf(pid);
    if (next <= 0 || next == cur) break;
    cur = next;
    depth++;
  }
  return null;
}

/// `true` when [index] or any live ancestor carries `Interaction.disabled == true`.
bool nvIsSubtreeDisabled(SceneReader s, TableReader? interaction, int index) {
  if (interaction == null) return false;
  return nvInheritedNode(s, index, (i) {
        final r = s.rowOf(interaction, i);
        return r >= 0 && interaction.boolean(r, InteractionTable.disabled) ? true : null;
      }) ??
      false;
}

/// `true` when the nearest explicit `Interaction.pointerEvents` on [index] or an ancestor is
/// [NvPointerEvents.none].
bool nvIsPointerEventsNone(SceneReader s, TableReader? interaction, int index) {
  if (interaction == null) return false;
  final pe = nvInheritedNode(s, index, (i) {
    final r = s.rowOf(interaction, i);
    return r >= 0 ? interaction.optEnumValue(r, InteractionTable.pointerEvents) : null;
  });
  return pe == NvPointerEvents.none;
}

/// Nearest explicit [NvColorSchemeHint.light] / [NvColorSchemeHint.dark] `Visual.colorScheme`
/// on [index] or an ancestor, else [NvColorSchemeHint.auto].
int nvInheritedColorScheme(SceneReader s, TableReader? visual, int index) {
  if (visual == null) return NvColorSchemeHint.auto;
  return nvInheritedNode(s, index, (i) {
        final r = s.rowOf(visual, i);
        if (r < 0) return null;
        final cs = visual.enumValue(r, VisualTable.colorScheme);
        return cs == NvColorSchemeHint.dark || cs == NvColorSchemeHint.light ? cs : null;
      }) ??
      NvColorSchemeHint.auto;
}

/// `true` when [index] owns at least one non-`display: none`, non-inline, non-hoisted child:
/// leaf controls defer to their authored children instead of drawing their own content.
bool nvHasVisualChildren(SceneReader s, int index) {
  for (final childId in s.children(index)) {
    final child = s.indexOf(childId);
    if (child > 0 &&
        !s.isInline(child) &&
        s.facts.boxKindsAt(child) != nvBoxKindNone &&
        s.overlays.topLayerState(childId) != nvTopLayerStateHoisted) {
      return true;
    }
  }
  return false;
}

/// Node-own `Accessibility.label` / `Accessibility.hint` / `Accessibility.role` of [index]
/// (empty strings and `null` role when absent).
({String label, String hint, int? role}) nvAccessibilityText(SceneReader s, int index) {
  final a11y = s.findTable(AccessibilityTable.key);
  final r = s.rowOf(a11y, index);
  if (r < 0) return (label: '', hint: '', role: null);
  return (
    label: s.str(a11y!, r, AccessibilityTable.label),
    hint: s.str(a11y, r, AccessibilityTable.hint),
    role: a11y.optEnumValue(r, AccessibilityTable.role),
  );
}

/// Resolved `Interaction`, `Visual`, `Typography`, `LayoutDirection`, and `Accessibility`
/// metadata shared by every native control decoder.
final class NvControlChrome {
  const NvControlChrome({
    required this.coreDisabled,
    required this.pointerEventsNone,
    required this.isRtl,
    required this.visBg,
    required this.visBorderColor,
    required this.visBorderWidth,
    required this.visBorderRadius,
    required this.explicitZeroRadius,
    required this.explicitOpacity,
    required this.colorScheme,
    required this.explicitTextRgba,
    required this.hasExplicitTextColor,
    required this.fontSize,
    required this.fontWeight,
    required this.a11yLabel,
    required this.a11yHint,
  });

  final bool coreDisabled;
  final bool pointerEventsNone;
  final bool isRtl;
  final int visBg;
  final int visBorderColor;
  final double visBorderWidth;
  final double visBorderRadius;
  final bool explicitZeroRadius;
  final double? explicitOpacity;
  final int colorScheme;
  final int? explicitTextRgba;
  final bool hasExplicitTextColor;
  final double fontSize;
  final int fontWeight;
  final String a11yLabel;
  final String a11yHint;

  bool get isDark => colorScheme == NvColorSchemeHint.dark;

  /// Invokes a module's `resolve*Style` function with this chrome's visual/typography/scheme inputs.
  T resolveStyle<T>(
    T Function({
      bool disabled,
      bool coreDisabled,
      int? tintRgba,
      int visBackgroundRgba,
      int visBorderColorRgba,
      double visBorderWidth,
      double visBorderRadius,
      bool explicitZeroRadius,
      int? explicitTextRgba,
      double? explicitOpacity,
      bool dark,
    }) resolver, {
    required bool disabled,
    int? tintRgba,
  }) =>
      resolver(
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
        dark: isDark,
      );
}

/// Reads shared control chrome (`Visual`, `Typography`, `Interaction`, `Accessibility`, RTL)
/// for node [index] in [s].
NvControlChrome nvReadControlChrome(
  SceneReader s,
  int index, {
  TableReader? visual,
  TableReader? interaction,
  bool? coreDisabledOverride,
  double defaultFontSize = 14.0,
  int defaultFontWeight = 400,
  bool readFontMetrics = true,
}) {
  final v = visual ?? s.findTable(VisualTable.key);
  final inter = interaction ?? s.findTable(InteractionTable.key);
  final coreDisabled = coreDisabledOverride ?? nvIsSubtreeDisabled(s, inter, index);
  final pointerEventsNone = nvIsPointerEventsNone(s, inter, index);
  final isRtl = s.facts.layoutDirectionAt(index) == nvLayoutDirRtl;

  var visBg = 0, visBorderColor = 0;
  var visBorderWidth = 0.0, visBorderRadius = 0.0;
  var explicitZeroRadius = false;
  double? explicitOpacity;

  final vr = s.rowOf(v, index);
  if (vr >= 0) {
    visBg = v!.color(vr, VisualTable.background).packed;
    visBorderColor = v.color(vr, VisualTable.borderColor).packed;
    final rawBw = v.f32(vr, VisualTable.borderWidth);
    visBorderWidth = rawBw.isFinite && rawBw > 0.0 ? rawBw : 0.0;
    final rawR = v.f32(vr, VisualTable.borderRadius);
    visBorderRadius = rawR.isFinite && rawR > 0.0 ? rawR : 0.0;
    final rawOp = v.f32(vr, VisualTable.opacity);
    if (rawOp.isFinite && rawOp.clamp(0.0, 1.0) < 1.0) explicitOpacity = rawOp;
    final hasBg = ((visBg >>> 24) & 0xFF) > 0 || v.resource(vr, VisualTable.backgroundFill) != 0;
    final outlineW = v.f32(vr, VisualTable.outlineWidth);
    explicitZeroRadius = rawR == 0.0 &&
        !hasBg &&
        visBorderWidth <= 0.0 &&
        explicitOpacity == null &&
        v.optI32(vr, VisualTable.zIndex) == null &&
        v.resource(vr, VisualTable.boxShadows) == 0 &&
        (!outlineW.isFinite || outlineW <= 0.0) &&
        v.enumValue(vr, VisualTable.visibility) == NvVisibility.inherit &&
        v.enumValue(vr, VisualTable.overflowX) == NvOverflow.visible &&
        v.enumValue(vr, VisualTable.overflowY) == NvOverflow.visible &&
        v.enumValue(vr, VisualTable.colorScheme) == NvColorSchemeHint.auto;
  }

  final colorScheme = nvInheritedColorScheme(s, v, index);
  final hasVisBg = ((visBg >>> 24) & 0xFF) > 0;
  int? explicitTextRgba;
  var hasExplicitTextColor = false;
  var fontSize = defaultFontSize;
  var fontWeight = defaultFontWeight;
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
    if (readFontMetrics) {
      if (typo.isExplicit(tr, TypographyTable.fontSize)) {
        final fs = typo.f32(tr, TypographyTable.fontSize);
        if (fs.isFinite && fs > 0.0) fontSize = fs;
      }
      if (typo.isExplicit(tr, TypographyTable.fontWeight)) {
        final fw = typo.u32(tr, TypographyTable.fontWeight);
        if (fw > 0) fontWeight = fw;
      }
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

  final a11y = nvAccessibilityText(s, index);
  return NvControlChrome(
    coreDisabled: coreDisabled,
    pointerEventsNone: pointerEventsNone,
    isRtl: isRtl,
    visBg: visBg,
    visBorderColor: visBorderColor,
    visBorderWidth: visBorderWidth,
    visBorderRadius: visBorderRadius,
    explicitZeroRadius: explicitZeroRadius,
    explicitOpacity: explicitOpacity,
    colorScheme: colorScheme,
    explicitTextRgba: explicitTextRgba,
    hasExplicitTextColor: hasExplicitTextColor,
    fontSize: fontSize,
    fontWeight: fontWeight,
    a11yLabel: a11y.label,
    a11yHint: a11y.hint,
  );
}
