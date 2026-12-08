/// Opt-in [NvTablePainter] for `nv.time_picker` ([TimePickerTable]) painting a rounded trigger
/// box, formatted 12h/24h time text (or placeholder), and trailing clock glyph (mirrored in RTL)
/// on Flutter's [Canvas] with single-`saveLayer` disabled alpha, deferring on visual children.
library;

import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_time_picker_dart/nativeview_time_picker_dart.dart';

import 'resolve.dart';

/// `nv.time_picker` canvas painter matching `nativeview-time-picker-skia`.
final class NvTimePickerTablePainter extends NvTablePainter {
  NvTimePickerTablePainter();

  final Paint _fill = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = true;
  final Paint _stroke = Paint()
    ..style = PaintingStyle.stroke
    ..strokeCap = StrokeCap.round
    ..isAntiAlias = true;

  @override
  Key64 get tableKey => TimePickerTable.key;

  @override
  bool ownsBoxChrome(NvSceneTree tree, TableReader table, int row, int index) =>
      !timePickerHasVisualChildren(tree, index);

  @override
  String? semanticLabel(SceneReader scene, TableReader table, int row, int index) {
    final label = scene.str(table, row, TimePickerTable.label);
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

  void _drawClockGlyph(Canvas canvas, double cx, double cy, double sz, int colorRgba) {
    final radius = math.max(sz * 0.5, 2.0);
    final strokeW = (sz * 0.095).clamp(1.0, 2.0);
    _stroke
      ..strokeWidth = strokeW
      ..color = nvColor(colorRgba);
    canvas.drawCircle(Offset(cx, cy), math.max(1.0, radius - strokeW * 0.5), _stroke);
    canvas.drawLine(Offset(cx, cy), Offset(cx, cy - radius * 0.52), _stroke);
    canvas.drawLine(Offset(cx, cy), Offset(cx + radius * 0.36, cy), _stroke);
  }

  @override
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    if (!rect.width.isFinite || !rect.height.isFinite || rect.width <= 0.0 || rect.height <= 0.0) {
      return;
    }
    if (timePickerHasVisualChildren(ctx.tree, index)) return;

    final decoded = decodeTimePickerNode(ctx.tree, table, row, index);
    final st = decoded.style;
    final w = rect.width;
    final h = rect.height;
    final r = math.min(st.radius, math.min(w * 0.5, h * 0.5));
    final dimDisabled = !st.hasExplicitOpacity && st.effectiveDisabled;

    final canvas = ctx.canvas;
    canvas.save();
    try {
      if (dimDisabled) {
        canvas.saveLayer(
          rect,
          Paint()..color = Color.fromRGBO(0, 0, 0, nvTimePickerDisabledOpacity),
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
            ..color = nvColor(st.borderRgba);
          canvas.drawRRect(
            RRect.fromRectAndRadius(
              Rect.fromLTWH(rect.left + half, rect.top + half, math.max(0.0, w - bw), math.max(0.0, h - bw)),
              Radius.circular(innerR),
            ),
            _stroke,
          );
        }

        final inset = math.min(nvTimePickerPaddingX + bw, w * 0.5);
        final iconSz = math.min(nvTimePickerIconSize, math.min(h * 0.6, math.max(0.0, w - inset * 2.0)));
        final iconGap = math.min(6.0, w * 0.1);
        final iconCy = rect.top + h * 0.5;

        final double iconCx;
        final double textLeft;
        final double textRight;
        if (decoded.isRtl) {
          iconCx = rect.left + inset + iconSz * 0.5;
          textLeft = math.min(rect.left + inset + iconSz + iconGap, rect.right - inset);
          textRight = math.max(rect.right - inset, textLeft);
        } else {
          iconCx = rect.right - inset - iconSz * 0.5;
          textLeft = rect.left + inset;
          textRight = math.max(rect.right - inset - iconSz - iconGap, textLeft);
        }

        if (iconSz >= 6.0) {
          _drawClockGlyph(canvas, iconCx, iconCy, iconSz, st.iconRgba);
        }

        final formatted = decoded.formattedTime;
        final displayText = decoded.displayText;
        final textW = math.max(0.0, textRight - textLeft);
        if (displayText.isNotEmpty && textW > 0.0) {
          final fgRgba = formatted != null ? st.textRgba : st.placeholderRgba;
          if (((fgRgba >>> 24) & 0xFF) > 0) {
            final tp = TextPainter(
              text: TextSpan(
                text: displayText,
                style: TextStyle(
                  color: nvColor(fgRgba),
                  fontSize: decoded.fontSize,
                  fontWeight: _fontWeight(decoded.fontWeight),
                  fontFamily: ctx.defaultFontFamily,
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
        if (dimDisabled) canvas.restore();
      }
    } finally {
      canvas.restore();
    }
  }
}
