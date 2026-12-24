/// Reusable zero-steady-state-allocation Flutter [Canvas] painter for `nv.gauge` matching
/// `nativeview-gauge-skia` (circular ring/arc + centered `valueText`, and linear rounded bar).
library;

import 'dart:math' as math;

import 'package:flutter/rendering.dart';

/// Stateless/reusable [Canvas] painter shared by standalone [NvGauge] and scene-adapter
/// [NvGaugeTablePainter].
final class GaugeCanvasPainter {
  GaugeCanvasPainter();

  final Paint _fill = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = true;

  final Paint _stroke = Paint()
    ..style = PaintingStyle.stroke
    ..strokeCap = StrokeCap.round
    ..isAntiAlias = true;

  /// Paints a circular or linear gauge into [rect] on [canvas].
  void paint({
    required Canvas canvas,
    required Rect rect,
    required double fraction,
    required bool circular,
    required Color foregroundColor,
    required Color textColor,
    String valueText = '',
    double borderRadius = 0.0,
  }) {
    if (!rect.width.isFinite || !rect.height.isFinite || rect.width <= 0.0 || rect.height <= 0.0) {
      return;
    }
    final frac = fraction.isFinite ? fraction.clamp(0.0, 1.0) : 0.0;
    final fgAlpha = (foregroundColor.a * 255.0).round().clamp(0, 255);
    final trackAlpha = math.max(24, (fgAlpha * 51 + 127) ~/ 255);
    final trackColor = Color.fromARGB(
      trackAlpha,
      (foregroundColor.r * 255.0).round().clamp(0, 255),
      (foregroundColor.g * 255.0).round().clamp(0, 255),
      (foregroundColor.b * 255.0).round().clamp(0, 255),
    );

    canvas.save();
    try {
      if (borderRadius > 0.0) {
        canvas.clipRRect(RRect.fromRectAndRadius(rect, Radius.circular(borderRadius)));
      } else {
        canvas.clipRect(rect);
      }

      if (circular) {
        final diameter = math.min(rect.width, rect.height);
        final strokeW = math.min((diameter * 0.14).clamp(2.0, 12.0), diameter * 0.45);
        final ringR = (diameter - strokeW) * 0.5;
        if (ringR <= 0.0) {
          return;
        }
        final center = rect.center;
        _stroke
          ..strokeWidth = strokeW
          ..color = trackColor;
        canvas.drawCircle(center, ringR, _stroke);
        if (frac > 0.0) {
          _stroke.color = foregroundColor;
          canvas.drawArc(
            Rect.fromCircle(center: center, radius: ringR),
            -math.pi * 0.5,
            frac * math.pi * 2.0,
            false,
            _stroke,
          );
        }
        if (valueText.isNotEmpty) {
          final tp = TextPainter(
            text: TextSpan(
              text: valueText,
              style: TextStyle(
                color: textColor,
                fontSize: (diameter * 0.25).clamp(8.0, 28.0),
                fontWeight: FontWeight.w600,
              ),
            ),
            textDirection: TextDirection.ltr,
            maxLines: 1,
          );
          try {
            tp.layout(maxWidth: math.max(0.0, rect.width));
            tp.paint(
              canvas,
              Offset(center.dx - tp.width * 0.5, center.dy - tp.height * 0.5),
            );
          } finally {
            tp.dispose();
          }
        }
      } else {
        final barH = rect.height <= 12.0 ? rect.height : 8.0;
        final top = rect.top + (rect.height - barH) * 0.5;
        final capR = barH * 0.5;
        final trackRRect = RRect.fromRectAndRadius(
          Rect.fromLTWH(rect.left, top, rect.width, barH),
          Radius.circular(capR),
        );
        _fill.color = trackColor;
        canvas.drawRRect(trackRRect, _fill);

        if (frac > 0.0) {
          canvas.save();
          try {
            canvas.clipRRect(trackRRect);
            _fill.color = foregroundColor;
            canvas.drawRRect(
              RRect.fromRectAndRadius(
                Rect.fromLTWH(rect.left, top, rect.width * frac, barH),
                Radius.circular(capR),
              ),
              _fill,
            );
          } finally {
            canvas.restore();
          }
        }
      }
    } finally {
      canvas.restore();
    }
  }
}
