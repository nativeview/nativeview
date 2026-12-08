/// Opt-in [NvTablePainter] for `nv.stepper` ([StepperTable]) painting a rounded split `−` / `+`
/// pill with outer border, vertical center divider, RTL-aware glyphs, per-half boundary dimming,
/// and single-`saveLayer` disabled alpha matching `nativeview-stepper-skia`.
library;

import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_stepper_dart/nativeview_stepper_dart.dart';

import 'resolve.dart';

/// `nv.stepper` canvas painter matching `nativeview-stepper-skia`.
final class NvStepperTablePainter extends NvTablePainter {
  NvStepperTablePainter();

  final Paint _fill = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = true;
  final Paint _stroke = Paint()
    ..style = PaintingStyle.stroke
    ..strokeCap = StrokeCap.round
    ..isAntiAlias = true;

  @override
  Key64 get tableKey => StepperTable.key;

  @override
  bool ownsBoxChrome(NvSceneTree tree, TableReader table, int row, int index) =>
      !stepperHasVisualChildren(tree, index);

  @override
  String? semanticLabel(SceneReader scene, TableReader table, int row, int index) {
    final label = scene.str(table, row, StepperTable.label);
    return label.isEmpty ? null : label;
  }

  @override
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    if (!rect.width.isFinite || !rect.height.isFinite || rect.width <= 0.0 || rect.height <= 0.0) {
      return;
    }
    if (stepperHasVisualChildren(ctx.tree, index)) return;

    final decoded = decodeStepperNode(ctx.tree, table, row, index);
    final st = decoded.style;
    final w = rect.width;
    final h = rect.height;
    final r = math.min(st.radius, math.min(w * 0.5, h * 0.5));
    final dimDisabled = !st.hasExplicitOpacity && st.effectiveDisabled;

    final canDec = canDecrementStepper(
      decoded.row.value,
      decoded.row.min,
      decoded.row.max,
      wraps: decoded.row.wraps,
      disabled: st.effectiveDisabled,
    );
    final canInc = canIncrementStepper(
      decoded.row.value,
      decoded.row.min,
      decoded.row.max,
      wraps: decoded.row.wraps,
      disabled: st.effectiveDisabled,
    );

    final canvas = ctx.canvas;
    canvas.save();
    try {
      if (dimDisabled) {
        canvas.saveLayer(
          rect,
          Paint()..color = Color.fromRGBO(0, 0, 0, nvStepperDisabledOpacity),
        );
      }
      try {
        if (((st.surfaceRgba >>> 24) & 0xFF) > 0) {
          _fill.color = nvColor(st.surfaceRgba);
          canvas.drawRRect(RRect.fromRectAndRadius(rect, Radius.circular(r)), _fill);
        }

        final bw = math.min(st.borderWidth, math.min(w * 0.25, h * 0.25));
        if (bw > 0.0 && ((st.borderRgba >>> 24) & 0xFF) > 0) {
          final half = bw * 0.5;
          final innerR = math.max(0.0, r - half);
          _stroke
            ..strokeWidth = bw
            ..strokeCap = StrokeCap.butt
            ..color = nvColor(st.borderRgba);
          canvas.drawRRect(
            RRect.fromRectAndRadius(
              Rect.fromLTWH(rect.left + half, rect.top + half, math.max(0.0, w - bw), math.max(0.0, h - bw)),
              Radius.circular(innerR),
            ),
            _stroke,
          );
        }

        // Vertical center divider.
        final midX = rect.left + w * 0.5;
        final divInset = math.min(math.max(h * 0.2, bw + 1.0), h * 0.45);
        if (h > divInset * 2.0 && ((st.dividerRgba >>> 24) & 0xFF) > 0) {
          _stroke
            ..strokeWidth = bw
            ..strokeCap = StrokeCap.butt
            ..color = nvColor(st.dividerRgba);
          canvas.drawLine(Offset(midX, rect.top + divInset), Offset(midX, rect.bottom - divInset), _stroke);
        }

        final arm = math.min(h * 0.18, w * 0.5 * 0.22).clamp(3.0, 7.0);
        final strokeW = (h * 0.055).clamp(1.5, 2.25);
        final cy = rect.top + h * 0.5;
        final decCx = rect.left + (decoded.isRtl ? w * 0.75 : w * 0.25);
        final incCx = rect.left + (decoded.isRtl ? w * 0.25 : w * 0.75);

        final baseGlyph = nvColor(st.glyphRgba);
        Color glyphColor(bool halfEnabled) => (!halfEnabled && !st.effectiveDisabled)
            ? baseGlyph.withValues(alpha: baseGlyph.a * nvStepperBoundaryDisabledAlpha)
            : baseGlyph;

        _stroke
          ..strokeWidth = strokeW
          ..strokeCap = StrokeCap.round
          ..color = glyphColor(canDec);
        canvas.drawLine(Offset(decCx - arm, cy), Offset(decCx + arm, cy), _stroke);

        _stroke.color = glyphColor(canInc);
        canvas.drawLine(Offset(incCx - arm, cy), Offset(incCx + arm, cy), _stroke);
        canvas.drawLine(Offset(incCx, cy - arm), Offset(incCx, cy + arm), _stroke);
      } finally {
        if (dimDisabled) canvas.restore();
      }
    } finally {
      canvas.restore();
    }
  }
}
