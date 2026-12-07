/// Opt-in [NvTablePainter] for `nv.slider` ([SliderTable]) painting a horizontal or vertical
/// rounded rail, active fill segment, and circular thumb on Flutter's [Canvas] when no live
/// [NvSliderFlutterOverlay] widget is mounted, deferring cleanly when visual children exist.
library;

import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_slider_dart/nativeview_slider_dart.dart';

import 'resolve.dart';

/// `nv.slider` (`packages/modules/slider`): paints a rounded rail + fill + thumb matching
/// `nativeview-slider-skia`, honoring `tint`, `Visual.background`, and single-applied opacity.
final class NvSliderTablePainter extends NvTablePainter {
  NvSliderTablePainter();

  final Paint _fill = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = true;
  final Paint _stroke = Paint()
    ..style = PaintingStyle.stroke
    ..strokeWidth = 1.0
    ..isAntiAlias = true;

  @override
  Key64 get tableKey => SliderTable.key;

  @override
  bool ownsBoxChrome(NvSceneTree tree, TableReader table, int row, int index) =>
      !sliderHasVisualChildren(tree, index);

  @override
  String? semanticLabel(SceneReader scene, TableReader table, int row, int index) {
    final label = scene.str(table, row, SliderTable.label);
    return label.isEmpty ? null : label;
  }

  @override
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    if (!rect.width.isFinite || !rect.height.isFinite || rect.width <= 0.0 || rect.height <= 0.0) {
      return;
    }
    if (sliderHasVisualChildren(ctx.tree, index)) {
      return;
    }

    final decoded = decodeSliderNode(ctx.tree, table, row, index);
    final st = decoded.style;
    final frac = sliderFraction(decoded.value, decoded.min, decoded.max);

    // `NvScenePainter._node` already wraps explicit `Visual.opacity < 1.0` in `pushOpacity`/`saveLayer`;
    // only dim here for implicit disabled state so opacity is never double-applied.
    final alphaFactor = (!st.hasExplicitOpacity && st.effectiveDisabled)
        ? nvSliderDisabledOpacity
        : 1.0;
    Color col(int rgba) => nvColor(sliderScaleAlpha(rgba, alphaFactor));

    final w = rect.width;
    final h = rect.height;
    final thumbD = math.min(NvSliderPolicy.sliderThumbDiameterPx.toDouble(), math.min(w, h));
    final thumbR = math.max(1.0, thumbD * 0.5);
    final railThick = math.max(1.0, math.min(NvSliderPolicy.sliderRailThicknessPx.toDouble(), thumbD));
    final railR = railThick * 0.5;

    final canvas = ctx.canvas;
    canvas.save();
    try {
      if (radius > 0.0) {
        canvas.clipRRect(RRect.fromRectAndRadius(rect, Radius.circular(radius)));
      } else {
        canvas.clipRect(rect);
      }

      final double thumbCx;
      final double thumbCy;
      if (decoded.vertical) {
        final cx = rect.left + w * 0.5;
        final railX = cx - railThick * 0.5;
        final travel = math.max(0.0, h - thumbD);
        final cy = rect.top + thumbR + travel * (1.0 - frac);

        final inactiveH = (cy - rect.top).clamp(0.0, h);
        if (inactiveH > 0.0) {
          _fill.color = col(st.trackRgba);
          canvas.drawRRect(
            RRect.fromRectAndRadius(
              Rect.fromLTWH(railX, rect.top, railThick, inactiveH),
              Radius.circular(railR),
            ),
            _fill,
          );
        }
        final fillH = (rect.bottom - cy).clamp(0.0, h);
        if (fillH > 0.0) {
          _fill.color = col(st.activeRgba);
          canvas.drawRRect(
            RRect.fromRectAndRadius(
              Rect.fromLTWH(railX, cy, railThick, fillH),
              Radius.circular(railR),
            ),
            _fill,
          );
        }
        thumbCx = cx;
        thumbCy = cy;
      } else {
        final cy = rect.top + h * 0.5;
        final railY = cy - railThick * 0.5;
        final travel = math.max(0.0, w - thumbD);
        final cx = rect.left + thumbR + travel * frac;

        final inactiveW = (rect.right - cx).clamp(0.0, w);
        if (inactiveW > 0.0) {
          _fill.color = col(st.trackRgba);
          canvas.drawRRect(
            RRect.fromRectAndRadius(
              Rect.fromLTWH(cx, railY, inactiveW, railThick),
              Radius.circular(railR),
            ),
            _fill,
          );
        }
        final fillW = (cx - rect.left).clamp(0.0, w);
        if (fillW > 0.0) {
          _fill.color = col(st.activeRgba);
          canvas.drawRRect(
            RRect.fromRectAndRadius(
              Rect.fromLTWH(rect.left, railY, fillW, railThick),
              Radius.circular(railR),
            ),
            _fill,
          );
        }
        thumbCx = cx;
        thumbCy = cy;
      }

      _fill.color = col(st.thumbRgba);
      canvas.drawCircle(Offset(thumbCx, thumbCy), thumbR, _fill);
      if (thumbR > 2.0) {
        _stroke.color = col(st.thumbBorderRgba);
        canvas.drawCircle(Offset(thumbCx, thumbCy), math.max(0.5, thumbR - 0.5), _stroke);
      }
    } finally {
      canvas.restore();
    }
  }
}
