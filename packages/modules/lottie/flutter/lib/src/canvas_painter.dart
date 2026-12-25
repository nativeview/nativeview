/// Shared Flutter [Canvas] painter for evaluated `NVLT` v2 `nv.lottie` frames including
/// linear & radial gradients (with radial focal point), dashed strokes, and track mattes.
library;

import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:nativeview_lottie_dart/nativeview_lottie_dart.dart';

/// Reusable Flutter [Canvas] painter for [LottieEvaluator] command lists.
///
/// Reuses [Paint], [Path], and transform buffers across frames.
final class LottieCanvasPainter {
  final Paint _fillPaint = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = true;

  final Paint _strokePaint = Paint()
    ..style = PaintingStyle.stroke
    ..isAntiAlias = true;

  final Paint _matteLayerPaint = Paint();
  final Paint _matteMaskPaint = Paint();

  final Path _path = Path();
  final Path _dashedPath = Path();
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
      paintCommands(
        canvas,
        eval,
        compBounds: Rect.fromLTWH(0.0, 0.0, header.width, header.height),
      );
    } finally {
      canvas.restore();
    }
  }

  ui.Shader? _buildGradientShader(LottieEvaluator eval, int i) {
    final s0 = eval.cmdStopStart[i];
    final s1 = eval.cmdStopEnd[i];
    final count = s1 - s0;
    if (count <= 0) return null;

    final List<Color> colors;
    final List<double> stops;
    if (count == 1) {
      final c = Color(eval.gradStopArgb[s0]);
      colors = <Color>[c, c];
      stops = const <double>[0.0, 1.0];
    } else {
      colors = List<Color>.generate(count, (k) => Color(eval.gradStopArgb[s0 + k]), growable: false);
      stops = List<double>.generate(count, (k) => eval.gradStopOffset[s0 + k], growable: false);
    }

    final o = i * 6;
    final sx = eval.cmdGradPts[o];
    final sy = eval.cmdGradPts[o + 1];
    final ex = eval.cmdGradPts[o + 2];
    final ey = eval.cmdGradPts[o + 3];
    final fx = eval.cmdGradPts[o + 4];
    final fy = eval.cmdGradPts[o + 5];

    if (eval.cmdGradKind[i] == NvLottieFormatPolicy.lottieGradientRadial) {
      final dx = ex - sx;
      final dy = ey - sy;
      final radius = math.max(math.sqrt(dx * dx + dy * dy), 1e-4);
      final fdx = fx - sx;
      final fdy = fy - sy;
      final hasFocal = math.sqrt(fdx * fdx + fdy * fdy) > 1e-4;
      return ui.Gradient.radial(
        Offset(sx, sy),
        radius,
        colors,
        stops,
        TileMode.clamp,
        null,
        hasFocal ? Offset(fx, fy) : null,
        0.0,
      );
    }

    var endX = ex;
    var endY = ey;
    if (math.sqrt((endX - sx) * (endX - sx) + (endY - sy) * (endY - sy)) <= 1e-4) {
      endX = sx + 1.0;
      endY = sy;
    }
    return ui.Gradient.linear(Offset(sx, sy), Offset(endX, endY), colors, stops);
  }

  Path _resolveStrokePath(Path source, LottieEvaluator eval, int i) {
    final ds = eval.cmdDashStart[i];
    final de = eval.cmdDashEnd[i];
    final count = de - ds;
    if (count < 2) return source;
    final dashes = eval.dashFloats;
    var period = 0.0;
    var maxSeg = 0.0;
    for (var k = 0; k < count; k++) {
      final seg = dashes[ds + k];
      period += seg;
      if (seg > maxSeg) maxSeg = seg;
    }
    if (period <= 1e-4 || maxSeg <= 1e-5) return source;

    var phase = eval.cmdDashOffset[i] % period;
    if (phase < 0.0) phase += period;

    var startIdx = 0;
    var skip = phase;
    for (var step = 0; step < count && skip > 0.0; step++) {
      final seg = dashes[ds + startIdx];
      if (skip < seg) break;
      skip -= seg;
      startIdx = (startIdx + 1) % count;
    }
    var firstRem = dashes[ds + startIdx] - skip;
    if (firstRem <= 1e-5) {
      startIdx = (startIdx + 1) % count;
      firstRem = dashes[ds + startIdx];
    }

    _dashedPath.reset();
    for (final metric in source.computeMetrics()) {
      final len = metric.length;
      if (len <= 1e-5) continue;
      var dist = 0.0;
      var idx = startIdx;
      var segLen = firstRem;
      var cycleSteps = 0;
      var cycleStartDist = dist;
      while (dist < len) {
        if (segLen > 1e-5) {
          final end = math.min(dist + segLen, len);
          if ((idx & 1) == 0) {
            _dashedPath.addPath(metric.extractPath(dist, end), Offset.zero);
          }
          dist = end;
        }
        idx = (idx + 1) % count;
        segLen = dashes[ds + idx];
        cycleSteps++;
        if (cycleSteps >= count) {
          if (dist - cycleStartDist <= 1e-5) break;
          cycleSteps = 0;
          cycleStartDist = dist;
        }
      }
    }
    return _dashedPath;
  }

  void _configureStroke(LottieEvaluator eval, int i) {
    _strokePaint
      ..strokeWidth = eval.cmdStrokeWidth[i]
      ..strokeCap = eval.cmdCap[i] == 0
          ? StrokeCap.butt
          : (eval.cmdCap[i] == 2 ? StrokeCap.square : StrokeCap.round)
      ..strokeJoin = eval.cmdJoin[i] == 0
          ? StrokeJoin.miter
          : (eval.cmdJoin[i] == 2 ? StrokeJoin.bevel : StrokeJoin.round)
      ..strokeMiterLimit = eval.cmdMiter[i];
  }

  /// Paints evaluated [eval] commands directly onto [canvas] in composition space.
  void paintCommands(Canvas canvas, LottieEvaluator eval, {Rect? compBounds}) {
    final pb = eval.pathCmds;
    var openMatteLayers = 0;
    try {
      for (var i = 0; i < eval.cmdCount; i++) {
        final op = eval.cmdOp(i);
        if (op == LottieDrawOp.matteBegin) {
          canvas.saveLayer(compBounds, _matteLayerPaint);
          openMatteLayers++;
          continue;
        }
        if (op == LottieDrawOp.matteMask) {
          _matteMaskPaint.blendMode =
              eval.cmdMatteInverted[i] != 0 ? BlendMode.dstOut : BlendMode.dstIn;
          canvas.saveLayer(compBounds, _matteMaskPaint);
          openMatteLayers++;
          continue;
        }
        if (op == LottieDrawOp.matteEnd) {
          if (openMatteLayers >= 2) {
            canvas.restore();
            canvas.restore();
            openMatteLayers -= 2;
          }
          continue;
        }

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

        if (op == LottieDrawOp.solidFill) {
          _fillPaint
            ..shader = null
            ..color = Color(eval.cmdArgb[i]);
          canvas.drawPath(_path, _fillPaint);
        } else if (op == LottieDrawOp.solidStroke) {
          _strokePaint
            ..shader = null
            ..color = Color(eval.cmdArgb[i]);
          _configureStroke(eval, i);
          canvas.drawPath(_resolveStrokePath(_path, eval, i), _strokePaint);
        } else if (op == LottieDrawOp.gradFill) {
          final shader = _buildGradientShader(eval, i);
          if (shader != null) {
            _fillPaint
              ..color = const Color(0xFFFFFFFF)
              ..shader = shader;
            canvas.drawPath(_path, _fillPaint);
          }
        } else if (op == LottieDrawOp.gradStroke) {
          final shader = _buildGradientShader(eval, i);
          if (shader != null) {
            _strokePaint
              ..color = const Color(0xFFFFFFFF)
              ..shader = shader;
            _configureStroke(eval, i);
            canvas.drawPath(_resolveStrokePath(_path, eval, i), _strokePaint);
          }
        }
      }
    } finally {
      while (openMatteLayers > 0) {
        canvas.restore();
        openMatteLayers--;
      }
    }
  }
}

/// Paints evaluated [eval] commands onto [canvas] in composition space.
///
/// For hot animation loops, prefer reusing a [LottieCanvasPainter] instance to avoid
/// per-frame [Paint] and [Path] allocations.
void paintLottieCommands(Canvas canvas, LottieEvaluator eval, {Rect? compBounds}) {
  LottieCanvasPainter().paintCommands(canvas, eval, compBounds: compBounds);
}
