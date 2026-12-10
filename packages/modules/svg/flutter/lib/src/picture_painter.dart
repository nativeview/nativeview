import 'dart:typed_data';

import 'package:flutter/painting.dart';
import 'package:nativeview_flutter/web.dart' show nvColor;
import 'package:nativeview_svg_dart/nativeview_svg_dart.dart';

/// Paints `nv.res.svg_picture` bytes (`nv.svg`) through the generated [NvSvgPicture] decoder
/// onto `dart:ui` [Path]s ([PathFillType.evenOdd] / [PathFillType.nonZero]) and [Canvas.drawPath]
/// (fill, then round-capped stroke). A tint reaches only `currentColor` paints and never adds one
/// ([nvSvgResolvePaint]). One painter reuses its [Path] and [Paint]s across shapes and paints.
final class NvSvgPicturePainter {
  final _PathSink _sink = _PathSink();

  /// Paints [bytes] into [rect] of [canvas]; [tint] (packed `r | g << 8 | b << 16 | a << 24`) is
  /// the CSS `color` of its `currentColor` paints.
  /// Returns `false`, drawing nothing, for empty, malformed, or undrawable pictures.
  bool paint(Canvas canvas, Rect rect, Uint8List bytes,
      {int? tint, double borderRadius = 0.0, bool mirror = false}) {
    if (NvSvgPicture.validate(bytes) != null || !rect.left.isFinite || !rect.top.isFinite) return false;
    final sink = _sink
      ..reset()
      ..canvas = canvas
      ..rect = rect
      ..borderRadius = borderRadius
      ..tint = tint
      ..mirror = mirror;
    try {
      NvSvgPicture.streamValidated(bytes, sink);
      return sink.drawable;
    } finally {
      if (sink.drawable) {
        canvas.restore();
      }
      sink.reset();
    }
  }
}

/// One [Path] per shape; segments outside an open figure (path start, after `Close`) start at the
/// current point, as SVG defines it.
final class _PathSink implements NvSvgPictureSink {
  Canvas? canvas;
  Rect rect = Rect.zero;
  double borderRadius = 0.0;
  int? tint;
  bool mirror = false;
  final Paint fill = Paint()..style = PaintingStyle.fill;
  final Paint stroke = Paint()
    ..style = PaintingStyle.stroke
    ..strokeCap = StrokeCap.round
    ..strokeJoin = StrokeJoin.round;
  final Path path = Path();
  bool drawable = false;
  bool open = false;
  double startX = 0, startY = 0, curX = 0, curY = 0;

  void reset() {
    canvas = null;
    rect = Rect.zero;
    borderRadius = 0.0;
    tint = null;
    mirror = false;
    drawable = false;
    _resetPath();
  }

  void _resetPath() {
    path.reset();
    open = false;
    startX = startY = curX = curY = 0;
  }

  @override
  void onHeader(int contentHashLo, int contentHashHi, double viewBoxX, double viewBoxY, double viewBoxWidth,
      double viewBoxHeight) {
    _resetPath();
    final t = nvSvgViewBoxTransform(viewBoxX, viewBoxY, viewBoxWidth, viewBoxHeight, rect.width, rect.height);
    if (t == null) return;
    final c = canvas!;
    drawable = true;
    c.save();
    if (borderRadius > 0.0) {
      c.clipRRect(RRect.fromRectAndRadius(rect, Radius.circular(borderRadius)));
    } else {
      c.clipRect(rect);
    }
    final tx = mirror ? (rect.width - t.$2) : t.$2;
    c
      ..translate(rect.left + tx, rect.top + t.$3)
      ..scale(mirror ? -t.$1 : t.$1, t.$1);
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
    final c = canvas;
    if (c != null && drawable && flags & nvSvgPaintFill != 0) {
      path.fillType = flags & nvSvgPaintEvenOdd != 0 ? PathFillType.evenOdd : PathFillType.nonZero;
      final rgba = nvSvgResolvePaint(fillRgba, currentColor: flags & nvSvgPaintFillCurrentColor != 0, tint: tint);
      c.drawPath(path, fill..color = nvColor(rgba));
    }
    if (c != null && drawable && flags & nvSvgPaintStroke != 0 && strokeWidth > 0) {
      final rgba = nvSvgResolvePaint(strokeRgba, currentColor: flags & nvSvgPaintStrokeCurrentColor != 0, tint: tint);
      final cap = flags & nvSvgPaintStrokeCapButt != 0
          ? StrokeCap.butt
          : (flags & nvSvgPaintStrokeCapSquare != 0 ? StrokeCap.square : StrokeCap.round);
      final join = flags & nvSvgPaintStrokeJoinMiter != 0
          ? StrokeJoin.miter
          : (flags & nvSvgPaintStrokeJoinBevel != 0 ? StrokeJoin.bevel : StrokeJoin.round);
      c.drawPath(path, stroke
        ..color = nvColor(rgba)
        ..strokeWidth = strokeWidth
        ..strokeCap = cap
        ..strokeJoin = join);
    }
    _resetPath();
  }

  @override
  void onBeginLinearGradient(int slot, int spread, double x1, double y1, double x2, double y2,
      double a, double b, double c, double d, double e, double f) {}

  @override
  void onBeginRadialGradient(int slot, int spread, double cx, double cy, double r,
      double fx, double fy, double fr,
      double a, double b, double c, double d, double e, double f) {}

  @override
  void onGradientStop(double offset, int color) {}

  @override
  void onStrokeDashPair(double on, double off) {}

  @override
  void onStrokeDashOffset(double offset) {}

  @override
  void onPushClip(int evenOdd) => _resetPath();

  @override
  void onPopClip() {}

  @override
  void onPushLayer(double opacity, double blurSigma, double shadowDx, double shadowDy,
      double shadowSigma, int shadowColor) {}

  @override
  void onPopLayer() {}
}
