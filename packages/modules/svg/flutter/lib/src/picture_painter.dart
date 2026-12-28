import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/painting.dart';
import 'package:nativeview_flutter/web.dart' show nvColor;
import 'package:nativeview_svg_dart/nativeview_svg_dart.dart';

import 'effects.dart';

/// Paints `nv.res.svg_picture` bytes (`nv.svg`) through the generated [NvSvgPicture] decoder
/// onto `dart:ui` [Path]s ([PathFillType.evenOdd] / [PathFillType.nonZero]) and [Canvas.drawPath],
/// supporting linear/radial gradients (`Affine2D`, spread modes, focal circles), stroke dashes,
/// nested clips, and isolated opacity / Gaussian blur / drop-shadow layers. A tint reaches only
/// `currentColor` paints and never adds one ([nvSvgResolvePaint]). One painter reuses its [Path]
/// and [Paint]s across shapes and paints.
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
      ..rootCanvas = canvas
      ..rect = rect
      ..borderRadius = borderRadius
      ..tint = tint
      ..mirror = mirror;
    var completed = false;
    try {
      NvSvgPicture.streamValidated(bytes, sink);
      completed = true;
      return sink.drawable;
    } finally {
      sink.unwindScopes(composite: completed);
      if (sink.drawable) {
        canvas.restore();
      }
      sink.reset();
    }
  }
}

const int _scopeClip = 1;
const int _scopeLayerDirect = 2;
const int _scopeLayerShadow = 3;

/// One [Path] per shape; segments outside an open figure (path start, after `Close`) start at the
/// current point, as SVG defines it.
final class _PathSink implements NvSvgPictureSink {
  Canvas? rootCanvas;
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
  final SvgGradientBuilder _fillGradient = SvgGradientBuilder();
  final SvgGradientBuilder _strokeGradient = SvgGradientBuilder();
  final List<double> _dashIntervals = <double>[];
  final List<int> _scopes = <int>[];
  final List<SvgShadowLayer> _shadowLayers = <SvgShadowLayer>[];

  bool drawable = false;
  bool hasPath = false;
  bool open = false;
  double startX = 0, startY = 0, curX = 0, curY = 0;
  int _activeGradientSlot = -1;
  double _dashOffset = 0.0;
  int _morphOp = 0;
  double _morphRx = 0.0;
  double _morphRy = 0.0;
  double _shadowSpread = 0.0;
  int _overflowDepth = 0;

  Canvas? get _activeCanvas => _shadowLayers.isNotEmpty ? _shadowLayers.last.canvas : rootCanvas;

  void reset() {
    rootCanvas = null;
    rect = Rect.zero;
    borderRadius = 0.0;
    tint = null;
    mirror = false;
    drawable = false;
    _overflowDepth = 0;
    _scopes.clear();
    _shadowLayers.clear();
    _resetPath();
    _resetPendingPaint();
    fill
      ..shader = null
      ..color = const Color(0xFFFFFFFF);
    stroke
      ..shader = null
      ..color = const Color(0xFFFFFFFF);
  }

  void _resetPath() {
    path.reset();
    hasPath = false;
    open = false;
    startX = startY = curX = curY = 0;
  }

  void _resetPendingPaint() {
    _fillGradient.reset();
    _strokeGradient.reset();
    _activeGradientSlot = -1;
    _dashIntervals.clear();
    _dashOffset = 0.0;
    _morphOp = 0;
    _morphRx = 0.0;
    _morphRy = 0.0;
    _shadowSpread = 0.0;
  }

  void unwindScopes({required bool composite}) {
    while (_scopes.isNotEmpty) {
      final kind = _scopes.removeLast();
      if (kind == _scopeClip || kind == _scopeLayerDirect) {
        _activeCanvas?.restore();
      } else if (kind == _scopeLayerShadow) {
        final layer = _shadowLayers.removeLast();
        final parent = _activeCanvas;
        if (parent != null) {
          compositeSvgShadowLayer(parent, layer, draw: composite && drawable);
        } else {
          layer.recorder.endRecording().dispose();
        }
      }
    }
    _overflowDepth = 0;
  }

  @override
  void onHeader(int contentHashLo, int contentHashHi, double viewBoxX, double viewBoxY, double viewBoxWidth,
      double viewBoxHeight) {
    _resetPath();
    _resetPendingPaint();
    final t = nvSvgViewBoxTransform(viewBoxX, viewBoxY, viewBoxWidth, viewBoxHeight, rect.width, rect.height);
    if (t == null) return;
    final c = rootCanvas!;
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
    hasPath = true;
    if (open) return;
    open = true;
    startX = curX;
    startY = curY;
    path.moveTo(curX, curY);
  }

  @override
  void onMoveTo(double x, double y) {
    _activeGradientSlot = -1;
    hasPath = true;
    open = true;
    startX = curX = x;
    startY = curY = y;
    path.moveTo(x, y);
  }

  @override
  void onLineTo(double x, double y) {
    _activeGradientSlot = -1;
    _segment();
    path.lineTo(curX = x, curY = y);
  }

  @override
  void onQuadTo(double cx, double cy, double x, double y) {
    _activeGradientSlot = -1;
    _segment();
    path.quadraticBezierTo(cx, cy, curX = x, curY = y);
  }

  @override
  void onCubicTo(double c1x, double c1y, double c2x, double c2y, double x, double y) {
    _activeGradientSlot = -1;
    _segment();
    path.cubicTo(c1x, c1y, c2x, c2y, curX = x, curY = y);
  }

  @override
  void onClose() {
    _activeGradientSlot = -1;
    if (!open) return;
    path.close();
    open = false;
    curX = startX;
    curY = startY;
  }

  @override
  void onPaintPath(int flags, int fillRgba, int strokeRgba, double strokeWidth) {
    final c = _activeCanvas;
    if (c != null && drawable && hasPath) {
      if (flags & nvSvgPaintFill != 0) {
        path.fillType = flags & nvSvgPaintEvenOdd != 0 ? PathFillType.evenOdd : PathFillType.nonZero;
        if (flags & nvSvgPaintFillGradient != 0) {
          final grad = _fillGradient.resolve();
          if (grad != null) {
            if (grad.shader != null) {
              c.drawPath(
                path,
                fill
                  ..color = const Color(0xFFFFFFFF)
                  ..shader = grad.shader,
              );
              fill.shader = null;
            } else if (((grad.fallbackRgba >>> 24) & 0xFF) > 0) {
              c.drawPath(
                path,
                fill
                  ..shader = null
                  ..color = nvColor(grad.fallbackRgba),
              );
            }
          }
        } else {
          final rgba = nvSvgResolvePaint(
            fillRgba,
            currentColor: flags & nvSvgPaintFillCurrentColor != 0,
            tint: tint,
          );
          c.drawPath(
            path,
            fill
              ..shader = null
              ..color = nvColor(rgba),
          );
        }
      }
      if (flags & nvSvgPaintStroke != 0 && strokeWidth > 0.0) {
        final cap = flags & nvSvgPaintStrokeCapButt != 0
            ? StrokeCap.butt
            : (flags & nvSvgPaintStrokeCapSquare != 0 ? StrokeCap.square : StrokeCap.round);
        final join = flags & nvSvgPaintStrokeJoinMiter != 0
            ? StrokeJoin.miter
            : (flags & nvSvgPaintStrokeJoinBevel != 0 ? StrokeJoin.bevel : StrokeJoin.round);
        final strokePath =
            _dashIntervals.isEmpty ? path : svgDashPath(path, _dashIntervals, _dashOffset, cap: cap);
        stroke
          ..strokeWidth = strokeWidth
          ..strokeCap = cap
          ..strokeJoin = join;
        if (flags & nvSvgPaintStrokeGradient != 0) {
          final grad = _strokeGradient.resolve();
          if (grad != null) {
            if (grad.shader != null) {
              c.drawPath(
                strokePath,
                stroke
                  ..color = const Color(0xFFFFFFFF)
                  ..shader = grad.shader,
              );
              stroke.shader = null;
            } else if (((grad.fallbackRgba >>> 24) & 0xFF) > 0) {
              c.drawPath(
                strokePath,
                stroke
                  ..shader = null
                  ..color = nvColor(grad.fallbackRgba),
              );
            }
          }
        } else {
          final rgba = nvSvgResolvePaint(
            strokeRgba,
            currentColor: flags & nvSvgPaintStrokeCurrentColor != 0,
            tint: tint,
          );
          c.drawPath(
            strokePath,
            stroke
              ..shader = null
              ..color = nvColor(rgba),
          );
        }
      }
    }
    _resetPendingPaint();
    _resetPath();
  }

  @override
  void onBeginLinearGradient(int slot, int spread, double x1, double y1, double x2, double y2,
      double a, double b, double c, double d, double e, double f) {
    if (slot == nvSvgGradientSlotFill) {
      _fillGradient.beginLinear(spread, x1, y1, x2, y2, a, b, c, d, e, f);
      _activeGradientSlot = nvSvgGradientSlotFill;
    } else if (slot == nvSvgGradientSlotStroke) {
      _strokeGradient.beginLinear(spread, x1, y1, x2, y2, a, b, c, d, e, f);
      _activeGradientSlot = nvSvgGradientSlotStroke;
    } else {
      _activeGradientSlot = -1;
    }
  }

  @override
  void onBeginRadialGradient(int slot, int spread, double cx, double cy, double r,
      double fx, double fy, double fr,
      double a, double b, double c, double d, double e, double f) {
    if (slot == nvSvgGradientSlotFill) {
      _fillGradient.beginRadial(spread, cx, cy, r, fx, fy, fr, a, b, c, d, e, f);
      _activeGradientSlot = nvSvgGradientSlotFill;
    } else if (slot == nvSvgGradientSlotStroke) {
      _strokeGradient.beginRadial(spread, cx, cy, r, fx, fy, fr, a, b, c, d, e, f);
      _activeGradientSlot = nvSvgGradientSlotStroke;
    } else {
      _activeGradientSlot = -1;
    }
  }

  @override
  void onGradientStop(double offset, int color) {
    if (_activeGradientSlot == nvSvgGradientSlotFill) {
      _fillGradient.addStop(offset, color);
    } else if (_activeGradientSlot == nvSvgGradientSlotStroke) {
      _strokeGradient.addStop(offset, color);
    }
  }

  @override
  void onStrokeDashPair(double on, double off) {
    _activeGradientSlot = -1;
    if (_dashIntervals.length + 2 <= nvSvgMaxDashPairs * 2) {
      _dashIntervals
        ..add(on)
        ..add(off);
    }
  }

  @override
  void onStrokeDashOffset(double offset) {
    _activeGradientSlot = -1;
    _dashOffset = offset;
  }

  @override
  void onPushClip(int evenOdd) {
    _resetPendingPaint();
    final c = _activeCanvas;
    if (c == null || !drawable) {
      _resetPath();
      return;
    }
    if (_scopes.length >= nvSvgMaxScopeDepth) {
      _overflowDepth++;
      _resetPath();
      return;
    }
    _scopes.add(_scopeClip);
    c.save();
    if (hasPath) {
      path.fillType = evenOdd != 0 ? PathFillType.evenOdd : PathFillType.nonZero;
      c.clipPath(path);
    }
    _resetPath();
  }

  @override
  void onPopClip() {
    _resetPendingPaint();
    if (_overflowDepth > 0) {
      _overflowDepth--;
      return;
    }
    if (_scopes.isNotEmpty && _scopes.last == _scopeClip) {
      _scopes.removeLast();
      _activeCanvas?.restore();
    }
  }

  @override
  void onSetLayerMorphology(int morphOp, double rx, double ry, double shadowSpread) {
    _activeGradientSlot = -1;
    _morphOp = morphOp;
    _morphRx = rx;
    _morphRy = ry;
    _shadowSpread = shadowSpread;
  }

  @override
  void onPushLayer(double opacity, double blurSigma, double shadowDx, double shadowDy,
      double shadowSigma, int shadowColor) {
    final mop = _morphOp;
    final mrx = _morphRx;
    final mry = _morphRy;
    final mspread = _shadowSpread;
    _resetPendingPaint();
    final c = _activeCanvas;
    if (c == null || !drawable) return;
    if (_scopes.length >= nvSvgMaxScopeDepth) {
      _overflowDepth++;
      return;
    }
    final shadowAlpha = (shadowColor >>> 24) & 0xFF;
    if (shadowAlpha > 0) {
      final recorder = ui.PictureRecorder();
      final layerCanvas = Canvas(recorder);
      _shadowLayers.add(
        SvgShadowLayer(
          recorder: recorder,
          canvas: layerCanvas,
          opacity: opacity,
          blurSigma: blurSigma,
          shadowDx: shadowDx,
          shadowDy: shadowDy,
          shadowSigma: shadowSigma,
          shadowColor: shadowColor,
          morphOp: mop,
          morphRx: mrx,
          morphRy: mry,
          shadowSpread: mspread,
        ),
      );
      _scopes.add(_scopeLayerShadow);
      return;
    }
    final clampedOpacity = opacity.clamp(0.0, 1.0);
    final clampedBlur = blurSigma.isFinite ? blurSigma.clamp(0.0, nvSvgMaxFilterSigma) : 0.0;
    final morphFilter = svgMorphologyFilter(mop, mrx, mry);
    final hasOpacity = clampedOpacity < 1.0;
    final hasBlur = clampedBlur > 0.0;
    _scopes.add(_scopeLayerDirect);
    if (!hasOpacity && !hasBlur && morphFilter == null) {
      c.save();
      return;
    }
    final layerPaint = Paint();
    if (hasOpacity) {
      layerPaint.color = svgOpacityColor(clampedOpacity);
    }
    if (hasBlur && morphFilter != null) {
      layerPaint.imageFilter = ui.ImageFilter.compose(
        outer: ui.ImageFilter.blur(sigmaX: clampedBlur, sigmaY: clampedBlur, tileMode: TileMode.decal),
        inner: morphFilter,
      );
    } else if (hasBlur) {
      layerPaint.imageFilter = ui.ImageFilter.blur(
        sigmaX: clampedBlur,
        sigmaY: clampedBlur,
        tileMode: TileMode.decal,
      );
    } else if (morphFilter != null) {
      layerPaint.imageFilter = morphFilter;
    }
    c.saveLayer(null, layerPaint);
  }

  @override
  void onPopLayer() {
    _resetPendingPaint();
    if (_overflowDepth > 0) {
      _overflowDepth--;
      return;
    }
    if (_scopes.isEmpty) return;
    final top = _scopes.last;
    if (top == _scopeLayerDirect) {
      _scopes.removeLast();
      _activeCanvas?.restore();
    } else if (top == _scopeLayerShadow) {
      _scopes.removeLast();
      final layer = _shadowLayers.removeLast();
      final parent = _activeCanvas;
      if (parent != null) {
        compositeSvgShadowLayer(parent, layer, draw: drawable);
      } else {
        layer.recorder.endRecording().dispose();
      }
    }
  }
}
