import 'dart:typed_data';

import 'package:flutter/painting.dart';
import 'package:nve_host/nve_host.dart';
import 'package:nve_host/nve_svg_picture.generated.dart';

/// Resource kind of `nve.svg` pictures (`nve.res.svg_picture`).
final Key64 svgPictureResourceKind = NveSvgPicture.kind;

/// `PaintPath.flags` bits (`nve_svg::PAINT_*`).
const int nveSvgPaintFill = 1;
const int nveSvgPaintStroke = 1 << 1;
const int nveSvgPaintEvenOdd = 1 << 2;

/// `nve_svg::view_box_transform`: `(scale, dx, dy)` mapping the `viewBox` into `(0, 0, w, h)`
/// (uniform `xMidYMid meet`); `null` when nothing can be drawn.
(double, double, double)? nveSvgViewBoxTransform(double vx, double vy, double vw, double vh, double w, double h) {
  vx = vx.isFinite ? vx : 0;
  vy = vy.isFinite ? vy : 0;
  vw = vw.isFinite && vw > 0 ? vw : 24;
  vh = vh.isFinite && vh > 0 ? vh : 24;
  if (!w.isFinite || !h.isFinite || w <= 0 || h <= 0 || vw <= 1e-6 || vh <= 1e-6) return null;
  final scale = (w / vw) < (h / vh) ? w / vw : h / vh;
  if (!scale.isFinite || scale <= 0) return null;
  return (scale, (w - vw * scale) * 0.5 - vx * scale, (h - vh * scale) * 0.5 - vy * scale);
}

/// Paints `nve.res.svg_picture` bytes (`nve.svg`) through the generated [NveSvgPicture] decoder
/// onto `dart:ui` [Path]s ([PathFillType.evenOdd] / [PathFillType.nonZero]) and [Canvas.drawPath]
/// (fill, then round-capped stroke). A tint recolors the paints a shape has, never adds one
/// (`VectorShape::effective_colors`).
final class NveSvgPicturePainter {
  final Paint _fill = Paint()..style = PaintingStyle.fill;
  final Paint _stroke = Paint()
    ..style = PaintingStyle.stroke
    ..strokeCap = StrokeCap.round
    ..strokeJoin = StrokeJoin.round;

  /// Paints [bytes] into [rect] of [canvas], recolored by [tint] (packed `r | g << 8 | b << 16 | a << 24`).
  /// Returns `false`, drawing nothing, for empty, malformed, or undrawable pictures.
  bool paint(Canvas canvas, Rect rect, Uint8List bytes, {int? tint}) {
    if (NveSvgPicture.validate(bytes) != null || !rect.left.isFinite || !rect.top.isFinite) return false;
    final sink = _PathSink(canvas, rect, tint, _fill, _stroke);
    NveSvgPicture.streamValidated(bytes, sink);
    if (sink.drawable) canvas.restore();
    return sink.drawable;
  }
}

Color _color(int rgba) =>
    Color.fromARGB((rgba >>> 24) & 0xFF, rgba & 0xFF, (rgba >>> 8) & 0xFF, (rgba >>> 16) & 0xFF);

/// One [Path] per shape; segments outside an open figure (path start, after `Close`) start at the
/// current point, as SVG defines it.
final class _PathSink implements NveSvgPictureSink {
  _PathSink(this.canvas, this.rect, this.tint, this.fill, this.stroke);

  final Canvas canvas;
  final Rect rect;
  final int? tint;
  final Paint fill;
  final Paint stroke;
  Path path = Path();
  bool drawable = false;
  bool open = false;
  double startX = 0, startY = 0, curX = 0, curY = 0;

  @override
  void onHeader(int contentHashLo, int contentHashHi, double viewBoxX, double viewBoxY, double viewBoxWidth,
      double viewBoxHeight) {
    final t = nveSvgViewBoxTransform(viewBoxX, viewBoxY, viewBoxWidth, viewBoxHeight, rect.width, rect.height);
    if (t == null) return;
    drawable = true;
    canvas
      ..save()
      ..clipRect(rect)
      ..translate(rect.left + t.$2, rect.top + t.$3)
      ..scale(t.$1);
  }

  void _segment() {
    if (open) return;
    open = true;
    startX = curX;
    startY = curY;
    path.moveTo(curX, curY);
  }

  @override
  void onMoveTo(double x, double y) {
    open = true;
    startX = curX = x;
    startY = curY = y;
    path.moveTo(x, y);
  }

  @override
  void onLineTo(double x, double y) {
    _segment();
    path.lineTo(curX = x, curY = y);
  }

  @override
  void onQuadTo(double cx, double cy, double x, double y) {
    _segment();
    path.quadraticBezierTo(cx, cy, curX = x, curY = y);
  }

  @override
  void onCubicTo(double c1x, double c1y, double c2x, double c2y, double x, double y) {
    _segment();
    path.cubicTo(c1x, c1y, c2x, c2y, curX = x, curY = y);
  }

  @override
  void onClose() {
    if (!open) return;
    path.close();
    open = false;
    curX = startX;
    curY = startY;
  }

  @override
  void onPaintPath(int flags, int fillRgba, int strokeRgba, double strokeWidth) {
    if (drawable && flags & nveSvgPaintFill != 0) {
      path.fillType = flags & nveSvgPaintEvenOdd != 0 ? PathFillType.evenOdd : PathFillType.nonZero;
      canvas.drawPath(path, fill..color = _color(tint ?? fillRgba));
    }
    if (drawable && flags & nveSvgPaintStroke != 0 && strokeWidth > 0) {
      canvas.drawPath(path, stroke
        ..color = _color(tint ?? strokeRgba)
        ..strokeWidth = strokeWidth);
    }
    path = Path();
    open = false;
    curX = curY = 0;
  }
}
