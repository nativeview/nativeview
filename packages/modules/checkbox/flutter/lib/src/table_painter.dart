/// Opt-in [NvTablePainter] for `nv.checkbox` ([CheckboxTable]) painting a rounded tri-state
/// checkbox on Flutter's [Canvas] when no live [NvCheckboxFlutterOverlay] widget is mounted,
/// deferring cleanly when the node owns visual fallback children.
library;

import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:nativeview_checkbox_dart/nativeview_checkbox_dart.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'resolve.dart';

/// `nv.checkbox` (`packages/modules/checkbox`): paints a rounded tri-state checkbox matching
/// `nativeview-checkbox-skia`, honoring `tint`, `Visual.background`, and single-applied opacity.
final class NvCheckboxTablePainter extends NvTablePainter {
  NvCheckboxTablePainter();

  final Paint _fill = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = true;
  final Paint _stroke = Paint()
    ..style = PaintingStyle.stroke
    ..strokeCap = StrokeCap.round
    ..isAntiAlias = true;

  @override
  Key64 get tableKey => CheckboxTable.key;

  @override
  bool ownsBoxChrome(NvSceneTree tree, TableReader table, int row, int index) =>
      !checkboxHasVisualChildren(tree, index);

  @override
  String? semanticLabel(SceneReader scene, TableReader table, int row, int index) {
    final label = scene.str(table, row, CheckboxTable.label);
    return label.isEmpty ? null : label;
  }

  @override
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    if (!rect.width.isFinite || !rect.height.isFinite || rect.width <= 0.0 || rect.height <= 0.0) {
      return;
    }
    if (checkboxHasVisualChildren(ctx.tree, index)) {
      return;
    }

    final decoded = decodeCheckboxNode(ctx.tree, table, row, index);
    final st = decoded.style;
    final boxSz = math.min(rect.width, rect.height);
    if (boxSz <= 0.0) {
      return;
    }
    final ox = rect.left + (rect.width - boxSz) * 0.5;
    final oy = rect.top + (rect.height - boxSz) * 0.5;
    final r = math.min(st.radius, boxSz * 0.5);

    // `NvScenePainter._node` already wraps explicit `Visual.opacity < 1.0` in `pushOpacity`/`saveLayer`;
    // only dim here for implicit disabled state so opacity is never double-applied.
    final alphaFactor = (!st.hasExplicitOpacity && st.effectiveDisabled)
        ? nvCheckboxDisabledOpacity
        : 1.0;
    Color col(int rgba) => nvColor(checkboxScaleAlpha(rgba, alphaFactor));

    final canvas = ctx.canvas;
    canvas.save();
    try {
      if (radius > 0.0) {
        canvas.clipRRect(RRect.fromRectAndRadius(rect, Radius.circular(radius)));
      } else {
        canvas.clipRect(rect);
      }

      if (st.isActive) {
        final fillRgba =
            ((st.uncheckedFillRgba >>> 24) & 0xFF) > 0 ? st.uncheckedFillRgba : st.accentRgba;
        _fill.color = col(fillRgba);
        canvas.drawRRect(
          RRect.fromRectAndRadius(Rect.fromLTWH(ox, oy, boxSz, boxSz), Radius.circular(r)),
          _fill,
        );

        _stroke
          ..strokeWidth = (boxSz * 0.12).clamp(1.5, 3.0)
          ..color = col(st.checkRgba);
        if (st.isChecked) {
          final p0 = Offset(ox + boxSz * 0.24, oy + boxSz * 0.52);
          final p1 = Offset(ox + boxSz * 0.43, oy + boxSz * 0.72);
          final p2 = Offset(ox + boxSz * 0.77, oy + boxSz * 0.30);
          canvas.drawLine(p0, p1, _stroke);
          canvas.drawLine(p1, p2, _stroke);
        } else {
          final midY = oy + boxSz * 0.5;
          canvas.drawLine(Offset(ox + boxSz * 0.25, midY), Offset(ox + boxSz * 0.75, midY), _stroke);
        }
      } else {
        if (((st.uncheckedFillRgba >>> 24) & 0xFF) > 0) {
          _fill.color = col(st.uncheckedFillRgba);
          canvas.drawRRect(
            RRect.fromRectAndRadius(Rect.fromLTWH(ox, oy, boxSz, boxSz), Radius.circular(r)),
            _fill,
          );
        }
        final bw = math.min(st.borderWidth, boxSz * 0.25);
        final half = bw * 0.5;
        final innerSz = math.max(0.0, boxSz - bw);
        final innerR = math.max(0.0, r - half);
        _stroke
          ..strokeWidth = bw
          ..color = col(st.borderRgba);
        canvas.drawRRect(
          RRect.fromRectAndRadius(
            Rect.fromLTWH(ox + half, oy + half, innerSz, innerSz),
            Radius.circular(innerR),
          ),
          _stroke,
        );
      }
    } finally {
      canvas.restore();
    }
  }
}
