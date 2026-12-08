/// Flat little-endian `u32`-word `nv.res.svg_picture` encoder using single-source opcodes and
/// paint flags from `package:nativeview_svg_flutter`.
library;

import 'dart:math' as math;
import 'dart:typed_data';

import 'package:nativeview_svg_flutter/nativeview_svg_flutter.dart';

import 'state.dart';

/// Encodes validated flat `nv.res.svg_picture` payloads for [NvSvgPicturePainter] and
/// [NvSvgTablePainter].
final class SvgPictureEncoder {
  SvgPictureEncoder({
    required double viewBoxX,
    required double viewBoxY,
    required double viewBoxWidth,
    required double viewBoxHeight,
    int contentHashLo = 1,
    int contentHashHi = 0,
  }) {
    _u32(0);
    _u32(contentHashLo);
    _u32(contentHashHi);
    _f32(viewBoxX);
    _f32(viewBoxY);
    _f32(math.max(1e-3, viewBoxWidth));
    _f32(math.max(1e-3, viewBoxHeight));
  }

  final List<int> _words = <int>[];
  final ByteData _scratch = ByteData(4);
  int _opCount = 0;
  int _shapeCount = 0;
  bool _hasCurrentColor = false;

  void _u32(int v) {
    _words.add(v & 0xFFFFFFFF);
  }

  void _f32(double v) {
    _scratch.setFloat32(0, v, Endian.little);
    _words.add(_scratch.getUint32(0, Endian.little));
  }

  void moveTo(double x, double y) {
    _u32(NvSvgPicture.opMoveTo);
    _f32(x);
    _f32(y);
    _opCount++;
  }

  void lineTo(double x, double y) {
    _u32(NvSvgPicture.opLineTo);
    _f32(x);
    _f32(y);
    _opCount++;
  }

  void quadTo(double cx, double cy, double x, double y) {
    _u32(NvSvgPicture.opQuadTo);
    _f32(cx);
    _f32(cy);
    _f32(x);
    _f32(y);
    _opCount++;
  }

  void cubicTo(double c1x, double c1y, double c2x, double c2y, double x, double y) {
    _u32(NvSvgPicture.opCubicTo);
    _f32(c1x);
    _f32(c1y);
    _f32(c2x);
    _f32(c2y);
    _f32(x);
    _f32(y);
    _opCount++;
  }

  void close() {
    _u32(NvSvgPicture.opClose);
    _opCount++;
  }

  void paintPath({
    required int flags,
    int fillRgba = 0,
    int strokeRgba = 0,
    double strokeWidth = 0.0,
  }) {
    final masked = flags & NvSvgPicture.allPaintFlags;
    if ((masked & nvSvgPaintCurrentColorMask) != 0) {
      _hasCurrentColor = true;
    }
    _u32(NvSvgPicture.opPaintPath);
    _u32(masked);
    _u32(fillRgba);
    _u32(strokeRgba);
    _f32(math.max(0.0, strokeWidth));
    _opCount++;
    _shapeCount++;
  }

  void addRect(double x, double y, double w, double h) {
    moveTo(x, y);
    lineTo(x + w, y);
    lineTo(x + w, y + h);
    lineTo(x, y + h);
    close();
  }

  void addPolygon(List<(double, double)> pts) {
    if (pts.isEmpty) return;
    moveTo(pts.first.$1, pts.first.$2);
    for (var i = 1; i < pts.length; i++) {
      lineTo(pts[i].$1, pts[i].$2);
    }
    close();
  }

  /// Appends a 4-cubic Bezier circle subpath (k = 0.55228475).
  void addCircle(double cx, double cy, double r) {
    final k = 0.55228475 * r;
    moveTo(cx + r, cy);
    cubicTo(cx + r, cy + k, cx + k, cy + r, cx, cy + r);
    cubicTo(cx - k, cy + r, cx - r, cy + k, cx - r, cy);
    cubicTo(cx - r, cy - k, cx - k, cy - r, cx, cy - r);
    cubicTo(cx + k, cy - r, cx + r, cy - k, cx + r, cy);
    close();
  }

  void addStar(double cx, double cy, double outerR, double innerR, int points) {
    final pts = <(double, double)>[];
    final step = math.pi / points;
    for (var i = 0; i < points * 2; i++) {
      final r = i.isEven ? outerR : innerR;
      final angle = -math.pi * 0.5 + i * step;
      pts.add((cx + r * math.cos(angle), cy + r * math.sin(angle)));
    }
    addPolygon(pts);
  }

  (Uint8List, PictureMetrics) finish() {
    _words[0] = _opCount & 0xFFFFFFFF;
    final out = Uint8List(_words.length * 4);
    final view = ByteData.sublistView(out);
    for (var i = 0; i < _words.length; i++) {
      view.setUint32(i * 4, _words[i], Endian.little);
    }
    final metrics = PictureMetrics(
      shapeCount: _shapeCount,
      opCount: _opCount,
      byteCount: out.lengthInBytes,
      hasCurrentColor: _hasCurrentColor,
    );
    return (out, metrics);
  }
}
