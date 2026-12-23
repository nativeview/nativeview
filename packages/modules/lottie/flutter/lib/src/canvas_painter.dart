/// Shared zero-alloc Flutter [Canvas] painter for evaluated `nv.lottie` frames.
library;

import 'dart:typed_data';

import 'package:flutter/rendering.dart';
import 'package:nativeview_lottie_dart/nativeview_lottie_dart.dart';

/// Reusable Flutter [Canvas] painter for [LottieEvaluator] command lists.
///
/// Reuses [Paint], [Path], and transform buffers across frames so steady-state
/// rendering performs zero per-frame allocations.
final class LottieCanvasPainter {
  final Paint _fillPaint = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = true;

  final Paint _strokePaint = Paint()
    ..style = PaintingStyle.stroke
    ..isAntiAlias = true;

  final Path _path = Path();
  final Float32List _fit6 = Float32List(6);
  final Float64List _mat16 = Float64List(16);

  /// Clips to [rect] (with optional [radius]), applies the [fit] transform from
  /// [header] composition space into [rect], and paints [eval] commands.
  void paintFitted(
    Canvas canvas,
    Rect rect,
    LottieHeader header,
    LottieEvaluator eval, {
    int fit = NvLottieFit.contain,
    double radius = 0.0,
  }) {
    if (eval.cmdCount <= 0 ||
        !rect.width.isFinite ||
        !rect.height.isFinite ||
        rect.width <= 0.0 ||
        rect.height <= 0.0) {
      return;
    }

    canvas.save();
    try {
      if (radius > 0.0) {
        canvas.clipRRect(RRect.fromRectAndRadius(rect, Radius.circular(radius)));
      } else {
        canvas.clipRect(rect);
      }
      canvas.translate(rect.left, rect.top);
      lottieComputeFit(header.width, header.height, rect.width, rect.height, fit, _fit6);
      _mat16[0] = _fit6[0];
      _mat16[1] = _fit6[1];
      _mat16[2] = 0.0;
      _mat16[3] = 0.0;
      _mat16[4] = _fit6[2];
      _mat16[5] = _fit6[3];
      _mat16[6] = 0.0;
      _mat16[7] = 0.0;
      _mat16[8] = 0.0;
      _mat16[9] = 0.0;
      _mat16[10] = 1.0;
      _mat16[11] = 0.0;
      _mat16[12] = _fit6[4];
      _mat16[13] = _fit6[5];
      _mat16[14] = 0.0;
      _mat16[15] = 1.0;
      canvas.transform(_mat16);
      paintCommands(canvas, eval);
    } finally {
      canvas.restore();
    }
  }

  /// Paints evaluated [eval] fill and stroke commands directly onto [canvas] in composition space.
  void paintCommands(Canvas canvas, LottieEvaluator eval) {
    final pb = eval.pathCmds;
    for (var i = 0; i < eval.cmdCount; i++) {
      _path.reset();
      _path.fillType = eval.cmdEvenOdd[i] != 0 ? PathFillType.evenOdd : PathFillType.nonZero;
      final s = eval.cmdStart[i];
      final e = eval.cmdEnd[i];
      for (var k = s; k < e; k++) {
        final o = k * 6;
        switch (pb.kinds[k]) {
          case lottieCmdMove:
            _path.moveTo(pb.coords[o], pb.coords[o + 1]);
          case lottieCmdLine:
            _path.lineTo(pb.coords[o], pb.coords[o + 1]);
          case lottieCmdCubic:
            _path.cubicTo(
              pb.coords[o],
              pb.coords[o + 1],
              pb.coords[o + 2],
              pb.coords[o + 3],
              pb.coords[o + 4],
              pb.coords[o + 5],
            );
          case lottieCmdClose:
            _path.close();
        }
      }
      final color = Color(eval.cmdArgb[i]);
      if (eval.cmdIsStroke[i] == 0) {
        _fillPaint.color = color;
        canvas.drawPath(_path, _fillPaint);
      } else {
        _strokePaint
          ..color = color
          ..strokeWidth = eval.cmdStrokeWidth[i]
          ..strokeCap = eval.cmdCap[i] == 0
              ? StrokeCap.butt
              : (eval.cmdCap[i] == 2 ? StrokeCap.square : StrokeCap.round)
          ..strokeJoin = eval.cmdJoin[i] == 0
              ? StrokeJoin.miter
              : (eval.cmdJoin[i] == 2 ? StrokeJoin.bevel : StrokeJoin.round)
          ..strokeMiterLimit = eval.cmdMiter[i];
        canvas.drawPath(_path, _strokePaint);
      }
    }
  }
}

/// Paints evaluated [eval] commands onto [canvas] in composition space.
///
/// For hot animation loops, prefer reusing a [LottieCanvasPainter] instance to avoid
/// per-frame [Paint] and [Path] allocations.
void paintLottieCommands(Canvas canvas, LottieEvaluator eval) {
  LottieCanvasPainter().paintCommands(canvas, eval);
}
