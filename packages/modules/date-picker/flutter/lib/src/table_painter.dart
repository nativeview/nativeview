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
final class NvDatePickerTablePainter extends NvTriggerBoxTablePainter {
  NvDatePickerTablePainter();

  @override
  Key64 get tableKey => DatePickerTable.key;

  @override
  FieldSpec get labelField => DatePickerTable.label;

  @override
  double get disabledOpacity => nvDatePickerDisabledOpacity;

  @override
  double get paddingX => nvDatePickerPaddingX;

  @override
  double get iconSize => nvDatePickerIconSize;

  @override
  NvTriggerBox resolveTrigger(NvSceneTree tree, TableReader table, int row, int index) {
    final decoded = decodeDatePickerNode(tree, table, row, index);
    final st = decoded.style;
    return NvTriggerBox(
      decoded.chrome,
      st.bgRgba,
      st.borderRgba,
      st.borderWidth,
      st.radius,
      !st.hasExplicitOpacity && st.effectiveDisabled,
      decoded.displayText,
      decoded.formattedDate != null ? st.textRgba : st.placeholderRgba,
      st.iconRgba,
    );
  }

  @override
  void drawGlyph(Canvas canvas, double cx, double cy, double sz, int colorRgba) {
    final half = sz * 0.5;
    final left = cx - half;
    final top = cy - half + sz * 0.08;
    final bodyH = sz * 0.84;
    final strokeW = (sz * 0.09).clamp(1.0, 2.0);
    final r = math.max(sz * 0.14, 1.0);
    final color = nvColor(colorRgba);

    strokePaint
      ..strokeWidth = strokeW
      ..color = color;
    canvas.drawRRect(
      RRect.fromRectAndRadius(Rect.fromLTWH(left, top, sz, bodyH), Radius.circular(r)),
      strokePaint,
    );

    final barY = top + bodyH * 0.32;
    canvas.drawLine(Offset(left, barY), Offset(left + sz, barY), strokePaint);

    final ringTop = cy - half;
    final ringBot = top + sz * 0.14;
    final ringL = left + sz * 0.28;
    final ringR = left + sz * 0.72;
    canvas.drawLine(Offset(ringL, ringTop), Offset(ringL, ringBot), strokePaint);
    canvas.drawLine(Offset(ringR, ringTop), Offset(ringR, ringBot), strokePaint);

    final dotR = math.max(sz * 0.065, 0.75);
    fillPaint.color = color;
    for (var rowI = 0; rowI < 2; rowI++) {
      final dy = barY + (bodyH * 0.68) * (rowI == 0 ? 0.35 : 0.72);
      for (var colI = 0; colI < 2; colI++) {
        final dx = left + sz * (colI == 0 ? 0.34 : 0.66);
        canvas.drawCircle(Offset(dx, dy), dotR, fillPaint);
      }
    }
  }
}
