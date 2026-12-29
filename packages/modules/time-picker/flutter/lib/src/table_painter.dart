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
final class NvTimePickerTablePainter extends NvTriggerBoxTablePainter {
  NvTimePickerTablePainter();

  @override
  Key64 get tableKey => TimePickerTable.key;

  @override
  FieldSpec get labelField => TimePickerTable.label;

  @override
  double get disabledOpacity => nvTimePickerDisabledOpacity;

  @override
  double get paddingX => nvTimePickerPaddingX;

  @override
  double get iconSize => nvTimePickerIconSize;

  @override
  NvTriggerBox resolveTrigger(NvSceneTree tree, TableReader table, int row, int index) {
    final decoded = decodeTimePickerNode(tree, table, row, index);
    final st = decoded.style;
    return NvTriggerBox(
      decoded.chrome,
      st.surfaceRgba,
      st.borderRgba,
      st.borderWidth,
      st.radius,
      !st.hasExplicitOpacity && st.effectiveDisabled,
      decoded.displayText,
      decoded.formattedTime != null ? st.textRgba : st.placeholderRgba,
      st.iconRgba,
    );
  }

  @override
  void drawGlyph(Canvas canvas, double cx, double cy, double sz, int colorRgba) {
    final radius = math.max(sz * 0.5, 2.0);
    final strokeW = (sz * 0.095).clamp(1.0, 2.0);
    strokePaint
      ..strokeWidth = strokeW
      ..color = nvColor(colorRgba);
    canvas.drawCircle(Offset(cx, cy), math.max(1.0, radius - strokeW * 0.5), strokePaint);
    canvas.drawLine(Offset(cx, cy), Offset(cx, cy - radius * 0.52), strokePaint);
    canvas.drawLine(Offset(cx, cy), Offset(cx + radius * 0.36, cy), strokePaint);
  }
}
