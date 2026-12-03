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
const int nveSvgPaintFillCurrentColor = 1 << 3;
const int nveSvgPaintStrokeCurrentColor = 1 << 4;

/// `nve_svg::Paint::resolve` on packed RGBA: a `currentColor` paint ([untinted] is black at its
/// opacity) takes `tint.rgb` at `(tint.a * opacity + 127) / 255`; fixed colors never change.
int nveSvgResolvePaint(int untinted, {required bool currentColor, int? tint}) {
  if (!currentColor || tint == null) return untinted;
  final alpha = (((tint >>> 24) & 0xFF) * ((untinted >>> 24) & 0xFF) + 127) ~/ 255;
  return (tint & 0x00FFFFFF) | (alpha << 24);
}

/// `nve_svg::view_box_transform`: `(scale, dx, dy)` mapping the `viewBox` (from a validated header:
/// finite, with a positive extent) into `(0, 0, w, h)` (uniform `xMidYMid meet`); `null` when
/// nothing can be drawn.
(double, double, double)? nveSvgViewBoxTransform(double vx, double vy, double vw, double vh, double w, double h) {
  if (!w.isFinite || !h.isFinite || w <= 0 || h <= 0 || vw <= 1e-6 || vh <= 1e-6) return null;
  final scale = (w / vw) < (h / vh) ? w / vw : h / vh;
  if (!scale.isFinite || scale <= 0) return null;
  return (scale, (w - vw * scale) * 0.5 - vx * scale, (h - vh * scale) * 0.5 - vy * scale);
}

/// Paints `nve.res.svg_picture` bytes (`nve.svg`) through the generated [NveSvgPicture] decoder
/// onto `dart:ui` [Path]s ([PathFillType.evenOdd] / [PathFillType.nonZero]) and [Canvas.drawPath]
/// (fill, then round-capped stroke). A tint reaches only `currentColor` paints and never adds one
/// ([nveSvgResolvePaint]). One painter reuses its [Path] and [Paint]s across shapes and paints.
final class NveSvgPicturePainter {
  final _PathSink _sink = _PathSink();

  /// Paints [bytes] into [rect] of [canvas]; [tint] (packed `r | g << 8 | b << 16 | a << 24`) is
  /// the CSS `color` of its `currentColor` paints.
  /// Returns `false`, drawing nothing, for empty, malformed, or undrawable pictures.
  bool paint(Canvas canvas, Rect rect, Uint8List bytes, {int? tint}) {
    if (NveSvgPicture.validate(bytes) != null || !rect.left.isFinite || !rect.top.isFinite) return false;
    final sink = _sink
      ..canvas = canvas
      ..rect = rect
      ..tint = tint
      ..drawable = false;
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
  late Canvas canvas;
  Rect rect = Rect.zero;
  int? tint;
  final Paint fill = Paint()..style = PaintingStyle.fill;
  final Paint stroke = Paint()
    ..style = PaintingStyle.stroke
    ..strokeCap = StrokeCap.round
    ..strokeJoin = StrokeJoin.round;
  final Path path = Path();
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
      final rgba = nveSvgResolvePaint(fillRgba, currentColor: flags & nveSvgPaintFillCurrentColor != 0, tint: tint);
      canvas.drawPath(path, fill..color = _color(rgba));
    }
    if (drawable && flags & nveSvgPaintStroke != 0 && strokeWidth > 0) {
      final rgba = nveSvgResolvePaint(strokeRgba, currentColor: flags & nveSvgPaintStrokeCurrentColor != 0, tint: tint);
      canvas.drawPath(path, stroke
        ..color = _color(rgba)
        ..strokeWidth = strokeWidth);
    }
    path.reset();
    open = false;
    curX = curY = 0;
  }
}
