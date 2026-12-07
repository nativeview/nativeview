/// Shared `nv.progress` scene-row readers used by [NvProgressFlutterOverlay] and
/// [NvProgressTablePainter] so visual-child deferral, tint/typography fallback, track color,
/// `Visual.opacity`, and `Accessibility` metadata stay identical across live widget overlays and
/// headless canvas painting.
library;

import 'dart:math' as math;

import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_progress_dart/nativeview_progress_dart.dart';

/// Returns `true` when node [index] owns at least one non-`display: none`, non-inline,
/// non-hoisted visual child (matching Android/Compose/Skia `hasVisualChildren`).
bool progressHasVisualChildren(NvSceneTree tree, int index) {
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

/// Reads optional `Accessibility.label` and `Accessibility.hint` for node [index].
({String label, String hint}) readProgressAccessibility(NvSceneTree tree, int index) {
  final s = tree.s;
  final a11y = s.findTable(AccessibilityTable.key);
  final ar = s.rowOf(a11y, index);
  if (ar < 0) return (label: '', hint: '');
  return (
    label: s.str(a11y!, ar, AccessibilityTable.label),
    hint: s.str(a11y, ar, AccessibilityTable.hint),
  );
}

/// Computes the translucent track RGBA derived from indicator [fg] when no explicit `Visual.background` is set.
int progressDefaultTrackRgba(Rgba fg) {
  final bgAlpha = math.max(24, (fg.a * 51 + 127) ~/ 255);
  return (fg.packed & 0x00FFFFFF) | (bgAlpha << 24);
}

/// Decoded `nv.progress` row merged with resolved indicator/track colors, `Visual.opacity`, and a11y.
final class NvProgressDecodedNode {
  const NvProgressDecodedNode({
    required this.value,
    required this.total,
    required this.indeterminate,
    required this.countsDown,
    required this.timerStartS,
    required this.timerEndS,
    required this.fgRgba,
    required this.trackRgba,
    required this.hasExplicitOpacity,
    required this.opacity,
    required this.a11yLabel,
    required this.a11yHint,
  });

  final double value;
  final double total;
  final bool indeterminate;
  final bool countsDown;
  final BigInt timerStartS;
  final BigInt timerEndS;
  final int fgRgba;
  final int trackRgba;
  final bool hasExplicitOpacity;
  final double opacity;
  final String a11yLabel;
  final String a11yHint;
}

/// Reads `nv.progress` together with inherited `Typography.color`, `Visual`, and `Accessibility`.
NvProgressDecodedNode decodeProgressNode(
  NvSceneTree tree,
  TableReader table,
  int row,
  int index, {
  TableReader? typographyTable,
}) {
  final s = tree.s;
  final value = table.f32(row, ProgressTable.value);
  final total = table.f32(row, ProgressTable.total);
  final indeterminate = table.boolean(row, ProgressTable.indeterminate);
  final countsDown = table.boolean(row, ProgressTable.countsDown);
  final startBits = table.i64Bits(row, ProgressTable.timerStartS);
  final endBits = table.i64Bits(row, ProgressTable.timerEndS);
  final timerStartS = startBits == Key64.zero ? BigInt.zero : startBits.toSignedBigInt();
  final timerEndS = endBits == Key64.zero ? BigInt.zero : endBits.toSignedBigInt();

  final typo = typographyTable ?? s.findTable(TypographyTable.key);
  final fg = table.optColor(row, ProgressTable.tint) ?? Rgba(nvInheritedTextColor(s, typo, index));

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
  final trackRgba = ((visBg >>> 24) & 0xFF) > 0 ? visBg : progressDefaultTrackRgba(fg);
  final a11y = readProgressAccessibility(tree, index);

  return NvProgressDecodedNode(
    value: value,
    total: total,
    indeterminate: indeterminate,
    countsDown: countsDown,
    timerStartS: timerStartS,
    timerEndS: timerEndS,
    fgRgba: fg.packed,
    trackRgba: trackRgba,
    hasExplicitOpacity: hasExplicitOpacity,
    opacity: opacity,
    a11yLabel: a11y.label,
    a11yHint: a11y.hint,
  );
}
