import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/rendering.dart';
import 'package:nativeview_canvas_dart/nativeview_canvas_dart.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart' show nvColor;

/// Zero-copy flat `nv.res.draw_list` (`u32`-word) Flutter [Canvas] painter driven by the
/// generated [NvDrawList] validator and balanced streaming decoder.
class NvDrawListPainter {
  NvDrawListPainter();

  final _FlutterDrawListSink _sink = _FlutterDrawListSink();

  /// Strictly validates a flat `nv.res.draw_list` (`u32`-word) buffer zero-copy via the
  /// generated [NvDrawList.validateView] decoder without allocating per-op objects.
  static NvDrawListResult validate(Uint8List bytes) => validateNvDrawList(bytes);

  /// Validates and paints raw flat `nv.res.draw_list` word bytes onto [canvas] within [bounds]
  /// (with local origin translated to `bounds.topLeft` and clipped).
  NvDrawListResult paint(
    Canvas canvas,
    Rect bounds,
    Uint8List rawBytes, {
    double borderRadius = 0.0,
  }) {
    if (rawBytes.lengthInBytes < nvDrawHeaderSize) {
      return mapNvDrawListError(NvDrawListError.truncated);
    }
    final ByteData view = ByteData.sublistView(rawBytes);
    final NvDrawListError? err = NvDrawList.validateView(view);
    if (err != null) {
      return mapNvDrawListError(err);
    }
    final NvDrawListResult check = NvDrawListResult.ok(
      opCount: view.getUint32(0, Endian.little),
    );
    if (bounds.width <= 0.0 || bounds.height <= 0.0) {
      return check;
    }

    canvas.save();
    try {
      if (borderRadius > 0.0) {
        canvas.clipRRect(RRect.fromRectAndRadius(bounds, Radius.circular(borderRadius)));
      } else {
        canvas.clipRect(bounds);
      }
      canvas.translate(bounds.left, bounds.top);
      _sink.bind(canvas, Rect.fromLTWH(0.0, 0.0, bounds.width, bounds.height));
      try {
        NvDrawList.streamValidatedView(view, _sink);
      } finally {
        _sink.unbind();
      }
    } finally {
      canvas.restore();
    }

    return check;
  }
}

final class _FlutterDrawListSink implements NvDrawListSink {
  final Paint _fillPaint = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = true;

  final Paint _strokePaint = Paint()
    ..style = PaintingStyle.stroke
    ..strokeCap = StrokeCap.round
    ..strokeJoin = StrokeJoin.round
    ..isAntiAlias = true;

  final Path _polylinePath = Path();

  Canvas? _canvas;
  Rect _localBounds = Rect.zero;
  bool _polyDrawn = false;
  bool _polySingleDot = false;
  double _polyDotRadius = 0.0;

  void bind(Canvas canvas, Rect localBounds) {
    _canvas = canvas;
    _localBounds = localBounds;
  }

  void unbind() {
    _canvas = null;
    _polyDrawn = false;
    _polySingleDot = false;
  }

  @override
  void onClear(int color) {
    if (((color >>> 24) & 0xFF) > 0) {
      _fillPaint.color = nvColor(color);
      _canvas!.drawRect(_localBounds, _fillPaint);
    }
  }

  @override
  void onFillRect(double x, double y, double w, double h, int color) {
    if (w > 0.0 && h > 0.0 && ((color >>> 24) & 0xFF) > 0) {
      _fillPaint.color = nvColor(color);
      _canvas!.drawRect(Rect.fromLTWH(x, y, w, h), _fillPaint);
    }
  }

  @override
  void onFillRoundedRect(double x, double y, double w, double h, double radius, int color) {
    if (w > 0.0 && h > 0.0 && ((color >>> 24) & 0xFF) > 0) {
      _fillPaint.color = nvColor(color);
      final Rect rect = Rect.fromLTWH(x, y, w, h);
      final double r = math.max(0.0, radius);
      if (r > 0.0) {
        _canvas!.drawRRect(RRect.fromRectAndRadius(rect, Radius.circular(r)), _fillPaint);
      } else {
        _canvas!.drawRect(rect, _fillPaint);
      }
    }
  }

  @override
  void onFillCircle(double cx, double cy, double radius, int color) {
    if (radius > 0.0 && ((color >>> 24) & 0xFF) > 0) {
      _fillPaint.color = nvColor(color);
      _canvas!.drawCircle(Offset(cx, cy), radius, _fillPaint);
    }
  }

  @override
  void onStrokeLine(double x0, double y0, double x1, double y1, double width, int color) {
    if (width > 0.0 && ((color >>> 24) & 0xFF) > 0) {
      _strokePaint
        ..color = nvColor(color)
        ..strokeWidth = width;
      _canvas!.drawLine(Offset(x0, y0), Offset(x1, y1), _strokePaint);
    }
  }

  @override
  void onStrokePolylineStart(int count, double width, int color) {
    final bool visible = width > 0.0 && ((color >>> 24) & 0xFF) > 0;
    _polySingleDot = count == 1 && visible;
    _polyDrawn = count >= 2 && visible;
    if (_polySingleDot) {
      _fillPaint.color = nvColor(color);
      _polyDotRadius = math.max(width * 0.5, 0.5);
      return;
    }
    if (!_polyDrawn) {
      return;
    }
    _polylinePath.reset();
    _strokePaint
      ..color = nvColor(color)
      ..strokeWidth = width;
  }

  @override
  void onStrokePolylinePoint(int index, double x, double y) {
    if (_polySingleDot) {
      if (index == 0) {
        _canvas!.drawCircle(Offset(x, y), _polyDotRadius, _fillPaint);
      }
      return;
    }
    if (!_polyDrawn) {
      return;
    }
    if (index == 0) {
      _polylinePath.moveTo(x, y);
    } else {
      _polylinePath.lineTo(x, y);
    }
  }

  @override
  void onStrokePolylineEnd() {
    if (_polyDrawn) {
      _canvas!.drawPath(_polylinePath, _strokePaint);
    }
    _polySingleDot = false;
  }

  @override
  void onClipRect(double x, double y, double w, double h) {
    final Canvas c = _canvas!;
    c.save();
    c.clipRect(Rect.fromLTWH(x, y, math.max(0.0, w), math.max(0.0, h)));
  }

  @override
  void onRestoreClip() {
    _canvas!.restore();
  }
}
