/// Shared zero-allocation Canvas painter for [ParticlePool] used by both standalone [NvParticles]
/// and the [NvParticlesTablePainter] Scene Adapter.
library;

import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:nativeview_particles_dart/nativeview_particles_dart.dart';

/// Reusable scratch paints and path for drawing a [ParticlePool] onto a Flutter [Canvas].
final class ParticleCanvasPainter {
  final Paint _fillPaint = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = true;
  final Paint _strokePaint = Paint()
    ..style = PaintingStyle.stroke
    ..isAntiAlias = true;
  final Path _path = Path();

  void paintPool(Canvas canvas, ParticlePool pool, int count) {
    for (var i = 0; i < count; i++) {
      final packed = pool.color[i];
      final baseA = (packed >> 24) & 0xFF;
      final a = (pool.alphaAt(i) * baseA).round().clamp(0, 255);
      if (a == 0) continue;
      final sz = pool.size[i] * pool.lifeScaleAt(i);
      if (sz <= 0.25) continue;

      final r = packed & 0xFF;
      final g = (packed >> 8) & 0xFF;
      final b = (packed >> 16) & 0xFF;

      canvas.save();
      canvas.translate(pool.x[i], pool.y[i]);
      canvas.rotate(pool.rotation[i]);

      switch (pool.shape[i]) {
        case NvParticleShape.confetti:
          final tumble = pool.tumbleScaleXAt(i);
          final shade = 0.72 + 0.28 * tumble;
          _fillPaint.color = Color.fromARGB(
            a,
            (r * shade).round(),
            (g * shade).round(),
            (b * shade).round(),
          );
          final hw = sz * 0.34 * tumble;
          final hh = sz * 0.62;
          canvas.drawRect(Rect.fromLTRB(-hw, -hh, hw, hh), _fillPaint);
        case NvParticleShape.circle:
          _fillPaint.color = Color.fromARGB(a, r, g, b);
          final rad = sz * 0.5;
          canvas.drawCircle(Offset.zero, rad, _fillPaint);
          if (rad >= 3.0) {
            _fillPaint.color = Color.fromARGB((a * 0.45).round().clamp(1, 255), 255, 255, 255);
            canvas.drawCircle(Offset(-rad * 0.28, -rad * 0.28), rad * 0.25, _fillPaint);
          }
        case NvParticleShape.star:
          _fillPaint.color = Color.fromARGB(a, r, g, b);
          _drawPolygon(canvas, 5, sz * 0.62, sz * 0.62 * 0.42, -math.pi * 0.5);
        case NvParticleShape.sparkle:
          _fillPaint.color = Color.fromARGB(a, r, g, b);
          final outer = sz * 0.68;
          final inner = outer * 0.22;
          _drawPolygon(canvas, 4, outer, inner, 0.0);
          _fillPaint.color = Color.fromARGB((a * 0.7).round().clamp(1, 255), 255, 255, 255);
          canvas.drawCircle(Offset.zero, inner * 0.85, _fillPaint);
        case NvParticleShape.ring:
          _strokePaint
            ..color = Color.fromARGB(a, r, g, b)
            ..strokeWidth = math.max(1.5, sz * 0.18);
          canvas.drawCircle(Offset.zero, sz * 0.52, _strokePaint);
      }

      canvas.restore();
    }
  }

  void _drawPolygon(Canvas canvas, int points, double outer, double inner, double startAngle) {
    _path.reset();
    final total = points * 2;
    final step = math.pi / points;
    for (var i = 0; i < total; i++) {
      final rad = i.isEven ? outer : inner;
      final th = startAngle + i * step;
      final px = math.cos(th) * rad;
      final py = math.sin(th) * rad;
      if (i == 0) {
        _path.moveTo(px, py);
      } else {
        _path.lineTo(px, py);
      }
    }
    _path.close();
    canvas.drawPath(_path, _fillPaint);
  }
}
