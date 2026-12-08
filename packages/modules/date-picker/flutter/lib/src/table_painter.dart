/// Opt-in [NvTablePainter] for `nv.date_picker` ([DatePickerTable]) painting a rounded trigger
/// box, ISO-8601 `YYYY-MM-DD` date text (or muted placeholder), and trailing calendar glyph
/// (mirrored to left in RTL) on Flutter's [Canvas] when no live [NvDatePickerFlutterOverlay] is
/// mounted, deferring cleanly when visual children exist.
library;

import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:nativeview_date_picker_dart/nativeview_date_picker_dart.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'resolve.dart';

/// `nv.date_picker` (`packages/modules/date-picker`): paints a rounded trigger box + ISO date /
/// placeholder + RTL-aware calendar glyph matching `nativeview-date-picker-skia`, honoring
/// `explicit_zero_radius` and single-`saveLayer` disabled dimming.
final class NvDatePickerTablePainter extends NvTablePainter {
  NvDatePickerTablePainter();

  final Paint _fill = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = true;
  final Paint _stroke = Paint()
    ..style = PaintingStyle.stroke
    ..strokeCap = StrokeCap.round
    ..isAntiAlias = true;

  @override
  Key64 get tableKey => DatePickerTable.key;

  @override
  bool ownsBoxChrome(NvSceneTree tree, TableReader table, int row, int index) =>
      !datePickerHasVisualChildren(tree, index);

  @override
  String? semanticLabel(SceneReader scene, TableReader table, int row, int index) {
    final label = scene.str(table, row, DatePickerTable.label);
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

  void _drawCalendarGlyph(Canvas canvas, double cx, double cy, double sz, int colorRgba) {
    final half = sz * 0.5;
    final left = cx - half;
    final top = cy - half + sz * 0.08;
    final bodyH = sz * 0.84;
    final strokeW = (sz * 0.09).clamp(1.0, 2.0);
    final r = math.max(sz * 0.14, 1.0);
    final color = nvColor(colorRgba);

    _stroke
      ..strokeWidth = strokeW
      ..color = color;
    canvas.drawRRect(
      RRect.fromRectAndRadius(Rect.fromLTWH(left, top, sz, bodyH), Radius.circular(r)),
      _stroke,
    );

    final barY = top + bodyH * 0.32;
    canvas.drawLine(Offset(left, barY), Offset(left + sz, barY), _stroke);

    final ringTop = cy - half;
    final ringBot = top + sz * 0.14;
    final ringL = left + sz * 0.28;
    final ringR = left + sz * 0.72;
    canvas.drawLine(Offset(ringL, ringTop), Offset(ringL, ringBot), _stroke);
    canvas.drawLine(Offset(ringR, ringTop), Offset(ringR, ringBot), _stroke);

    final dotR = math.max(sz * 0.065, 0.75);
    _fill.color = color;
    for (var rowI = 0; rowI < 2; rowI++) {
      final dy = barY + (bodyH * 0.68) * (rowI == 0 ? 0.35 : 0.72);
      for (var colI = 0; colI < 2; colI++) {
        final dx = left + sz * (colI == 0 ? 0.34 : 0.66);
        canvas.drawCircle(Offset(dx, dy), dotR, _fill);
      }
    }
  }

  @override
  void paint(NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    if (!rect.width.isFinite || !rect.height.isFinite || rect.width <= 0.0 || rect.height <= 0.0) {
      return;
    }
    if (datePickerHasVisualChildren(ctx.tree, index)) {
      return;
    }

    final decoded = decodeDatePickerNode(ctx.tree, table, row, index);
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
          Paint()..color = Color.fromRGBO(0, 0, 0, nvDatePickerDisabledOpacity),
        );
      }
      try {
        if (((st.bgRgba >>> 24) & 0xFF) > 0) {
          _fill.color = nvColor(st.bgRgba);
          canvas.drawRRect(
            RRect.fromRectAndRadius(rect, Radius.circular(r)),
            _fill,
          );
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

        final inset = math.min(nvDatePickerPaddingX + bw, w * 0.5);
        final iconSz = math.min(nvDatePickerIconSize, math.min(h * 0.6, math.max(0.0, w - inset * 2.0)));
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
          _drawCalendarGlyph(canvas, iconCx, iconCy, iconSz, st.iconRgba);
        }

        final iso = decoded.formattedDate;
        final displayText = decoded.displayText;
        final textW = math.max(0.0, textRight - textLeft);
        if (displayText.isNotEmpty && textW > 0.0) {
          final fgRgba = iso != null ? st.textRgba : st.placeholderRgba;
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
        if (dimDisabled) {
          canvas.restore();
        }
      }
    } finally {
      canvas.restore();
    }
  }
}
