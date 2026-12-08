/// Opt-in [NvTablePainter] for `nv.color_picker` ([ColorPickerTable]) painting a rounded
/// color swatch with alpha checkerboard underlay when `alpha < 255`, border, optional
/// monospace hex readout when width >= 100px, and `saveLayer` disabled dimming.
library;

import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:nativeview_color_picker_dart/nativeview_color_picker_dart.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'resolve.dart';

/// Paints a clipped alternating checkerboard grid inside [rect].
void paintColorCheckerboard(
  Canvas canvas,
  Rect rect,
  double radius,
  double tileSize,
  int lightRgba,
  int darkRgba,
) {
  final areaTile = math.sqrt((rect.width * rect.height) / 1024.0);
  final spanTile = math.max(rect.width, rect.height) / 1024.0;
  final tile = math.max(math.max(tileSize, 2.0), math.max(areaTile, spanTile));
  final p = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = false;

  canvas.save();
  canvas.clipRRect(RRect.fromRectAndRadius(rect, Radius.circular(radius)));
  p.color = nvColor(lightRgba);
  canvas.drawRect(rect, p);
  p.color = nvColor(darkRgba);
  final cols = (rect.width / tile).ceil();
  final rows = (rect.height / tile).ceil();
  for (var r = 0; r < rows; r++) {
    final y = rect.top + r * tile;
    for (var c = 0; c < cols; c++) {
      if (((r + c) & 1) == 1) {
        final x = rect.left + c * tile;
        canvas.drawRect(Rect.fromLTWH(x, y, tile, tile), p);
      }
    }
  }
  canvas.restore();
}

/// `nv.color_picker` (`packages/modules/color-picker`): paints surface frame, border,
/// checkerboard + color swatch, and optional monospace hex readout matching
/// `nativeview-color-picker-skia`.
final class NvColorPickerTablePainter extends NvTablePainter {
  NvColorPickerTablePainter();

  final Paint _fill = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = true;
  final Paint _stroke = Paint()
    ..style = PaintingStyle.stroke
    ..isAntiAlias = true;

  @override
  Key64 get tableKey => ColorPickerTable.key;

  @override
  bool ownsBoxChrome(NvSceneTree tree, TableReader table, int row, int index) =>
      !colorPickerHasVisualChildren(tree, index);

  @override
  String? semanticLabel(SceneReader scene, TableReader table, int row, int index) {
    final label = scene.str(table, row, ColorPickerTable.label);
    return label.isEmpty ? null : label;
  }

  static FontWeight _fontWeight(int w) {
    if (w >= 800) return FontWeight.w800;
    if (w >= 700) return FontWeight.w700;
    if (w >= 600) return FontWeight.w600;
    if (w >= 500) return FontWeight.w500;
    if (w <= 300) return FontWeight.w300;
    return FontWeight.w400;
  }

  @override
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    if (!rect.width.isFinite || !rect.height.isFinite || rect.width <= 0.0 || rect.height <= 0.0) {
      return;
    }
    if (colorPickerHasVisualChildren(ctx.tree, index)) {
      return;
    }

    final decoded = decodeColorPickerNode(ctx.tree, table, row, index);
    final st = decoded.style;
    final w = rect.width;
    final h = rect.height;
    final r = math.min(st.radius, math.min(w * 0.5, h * 0.5));
    final dimDisabled = !st.hasExplicitOpacity && st.effectiveDisabled;
    final value = decoded.effectiveValueRgba;

    final canvas = ctx.canvas;
    canvas.save();
    try {
      if (dimDisabled) {
        canvas.saveLayer(
          rect,
          Paint()..color = Color.fromRGBO(0, 0, 0, nvColorPickerDisabledOpacity),
        );
      }
      try {
        // 1. Surface fill.
        if (((st.surfaceRgba >>> 24) & 0xFF) > 0) {
          _fill.color = nvColor(st.surfaceRgba);
          canvas.drawRRect(RRect.fromRectAndRadius(rect, Radius.circular(r)), _fill);
        }

        // 2. Outer border.
        final bw = math.min(st.borderWidth, math.min(w * 0.25, h * 0.25));
        if (bw > 0.0 && ((st.borderRgba >>> 24) & 0xFF) > 0) {
          final half = bw * 0.5;
          final innerR = math.max(0.0, r - half);
          _stroke
            ..strokeWidth = bw
            ..color = nvColor(st.borderRgba);
          canvas.drawRRect(
            RRect.fromRectAndRadius(
              Rect.fromLTWH(
                rect.left + half,
                rect.top + half,
                math.max(0.0, w - bw),
                math.max(0.0, h - bw),
              ),
              Radius.circular(innerR),
            ),
            _stroke,
          );
        }

        // 3. Swatch rectangle (full inset when compact; side square + hex readout when wide).
        final showHex = w >= nvHexReadoutMinPx;
        final pad = math.min(3.0 + bw, math.min(w * 0.2, h * 0.2));
        final innerH = math.max(0.0, h - pad * 2.0);
        final Rect swatchRect;
        if (showHex) {
          final sw = innerH.clamp(16.0, 32.0).clamp(0.0, math.max(0.0, w - pad * 2.0)).toDouble();
          final sy = rect.top + (h - sw) * 0.5;
          final sx = decoded.isRtl ? rect.right - pad - sw : rect.left + pad;
          swatchRect = Rect.fromLTWH(sx, sy, sw, sw);
        } else {
          swatchRect = Rect.fromLTWH(rect.left + pad, rect.top + pad, math.max(0.0, w - pad * 2.0), innerH);
        }

        final swatchR = st.radius == 0.0
            ? 0.0
            : math.max(2.0, r - 2.0).clamp(0.0, math.min(swatchRect.width * 0.5, swatchRect.height * 0.5)).toDouble();

        if (swatchRect.width > 0.0 && swatchRect.height > 0.0) {
          if (colorAlpha(value) < 0xFF) {
            paintColorCheckerboard(
              canvas,
              swatchRect,
              swatchR,
              st.checkerSize,
              st.checkerLightRgba,
              st.checkerDarkRgba,
            );
          }
          if (colorAlpha(value) > 0) {
            _fill.color = nvColor(value);
            canvas.drawRRect(RRect.fromRectAndRadius(swatchRect, Radius.circular(swatchR)), _fill);
          }
          final innerBorder = nvColor(st.borderRgba).withValues(alpha: 120.0 / 255.0);
          _stroke
            ..strokeWidth = 1.0
            ..color = innerBorder;
          final insetRect = Rect.fromLTWH(
            swatchRect.left + 0.5,
            swatchRect.top + 0.5,
            math.max(0.0, swatchRect.width - 1.0),
            math.max(0.0, swatchRect.height - 1.0),
          );
          canvas.drawRRect(
            RRect.fromRectAndRadius(insetRect, Radius.circular(math.max(0.0, swatchR - 0.5))),
            _stroke,
          );
        }

        // 4. Optional monospace hex readout when width >= 100px.
        if (showHex && ((st.textRgba >>> 24) & 0xFF) > 0) {
          const gap = 8.0;
          final double textLeft;
          final double textRight;
          if (decoded.isRtl) {
            textLeft = rect.left + pad;
            textRight = math.max(textLeft, swatchRect.left - gap);
          } else {
            textLeft = math.min(rect.right - pad, swatchRect.right + gap);
            textRight = math.max(textLeft, rect.right - pad);
          }
          final textW = math.max(0.0, textRight - textLeft);
          if (textW > 0.0) {
            final tp = TextPainter(
              text: TextSpan(
                text: decoded.hexLabel,
                style: TextStyle(
                  color: nvColor(st.textRgba),
                  fontSize: decoded.fontSize,
                  fontWeight: _fontWeight(decoded.fontWeight),
                  fontFamily: 'monospace',
                ),
              ),
              maxLines: 1,
              ellipsis: '\u2026',
              textDirection: decoded.isRtl ? TextDirection.rtl : TextDirection.ltr,
            )..layout(maxWidth: textW);
            final tx = decoded.isRtl ? math.max(textLeft, textRight - tp.width) : textLeft;
            final ty = rect.top + math.max(0.0, (h - tp.height) * 0.5);
            canvas.save();
            canvas.clipRect(Rect.fromLTRB(textLeft, rect.top, textRight, rect.bottom));
            tp.paint(canvas, Offset(tx, ty));
            canvas.restore();
            tp.dispose();
          }
        }
      } finally {
        if (dimDisabled) {
          canvas.restore();
        }
      }
    } finally {
      canvas.restore();
    }
  }
}
