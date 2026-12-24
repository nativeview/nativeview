/// Shared Flutter [Canvas] text painter for `nv.date_text`, used by both the standalone
/// [NvDateText] widget and the [NvDateTextTablePainter] scene adapter.
library;

import 'dart:math' as math;

import 'package:flutter/rendering.dart';

/// Paints formatted date/timer text into [rect] with optional rounded-rect clipping.
final class DateTextCanvasPainter {
  const DateTextCanvasPainter();

  /// Paints [text] centered vertically within [rect], honoring [textStyle], [textAlign],
  /// and optional [borderRadius] clipping.
  void paint({
    required Canvas canvas,
    required Rect rect,
    required String text,
    required TextStyle textStyle,
    TextAlign textAlign = TextAlign.start,
    TextDirection textDirection = TextDirection.ltr,
    double borderRadius = 0.0,
  }) {
    if (text.isEmpty ||
        !rect.width.isFinite ||
        !rect.height.isFinite ||
        rect.width <= 0.0 ||
        rect.height <= 0.0) {
      return;
    }
    final tp = TextPainter(
      text: TextSpan(text: text, style: textStyle),
      textAlign: textAlign,
      textDirection: textDirection,
      maxLines: 1,
      ellipsis: '…',
    );
    canvas.save();
    try {
      if (borderRadius > 0.0) {
        canvas.clipRRect(RRect.fromRectAndRadius(rect, Radius.circular(borderRadius)));
      } else {
        canvas.clipRect(rect);
      }
      tp.layout(minWidth: rect.width, maxWidth: math.max(rect.width, 1.0));
      final dy = rect.top + math.max(0.0, (rect.height - tp.height) * 0.5);
      tp.paint(canvas, Offset(rect.left, dy));
    } finally {
      tp.dispose();
      canvas.restore();
    }
  }
}
