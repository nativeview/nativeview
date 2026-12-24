/// 2D affine surface transforms (matching `Transform2D::to_surface_matrix_2d`) and CSS box-shadow /
/// gradient painting over `nv.res.box_shadows` and `nv.res.background_fill` flat resources.
library;

import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'scene_style.dart';
import 'scene_transform_3d.dart';
import 'scene_tree.dart' show NvSceneResources;

export 'scene_transform_3d.dart';

/// 2D affine surface matrix `[a, b, c, d, tx, ty]` (`x' = a*x + c*y + tx`, `y' = b*x + d*y + ty`).
typedef NvAffine2D = ({double a, double b, double c, double d, double tx, double ty});

double _finVal(double v, double fallback) => v.isFinite ? v : fallback;

/// Computes `M = T(origin) * T(tx, ty) * S(sx, sy) * R(deg) * SkewX * SkewY * T(-origin)` for [rect].
NvAffine2D nvSurfaceTransformMatrix(TableReader tf, int row, Rect rect) {
  final tx = _finVal(tf.f32(row, TransformTable.translateX), 0.0);
  final ty = _finVal(tf.f32(row, TransformTable.translateY), 0.0);
  final sx = _finVal(tf.f32(row, TransformTable.scaleX), 1.0);
  final sy = _finVal(tf.f32(row, TransformTable.scaleY), 1.0);
  final deg = _finVal(tf.f32(row, TransformTable.rotateDeg), 0.0);
  final kx = nvSafeSkewTan(_finVal(tf.f32(row, TransformTable.skewX), 0.0));
  final ky = nvSafeSkewTan(_finVal(tf.f32(row, TransformTable.skewY), 0.0));
  final ox = _finVal(tf.f32(row, TransformTable.originX), 0.5).clamp(0.0, 1.0).toDouble();
  final oy = _finVal(tf.f32(row, TransformTable.originY), 0.5).clamp(0.0, 1.0).toDouble();
  final w = math.max(0.0, _finVal(rect.width, 0.0)), h = math.max(0.0, _finVal(rect.height, 0.0));
  final rx = _finVal(rect.left, 0.0), ry = _finVal(rect.top, 0.0);
  final double sinR, cosR;
  if (deg.abs() <= 1e-6) {
    sinR = 0.0;
    cosR = 1.0;
  } else {
    final rad = deg * math.pi / 180.0;
    sinR = math.sin(rad);
    cosR = math.cos(rad);
  }
  final a0 = sx * cosR, b0 = sy * sinR, c0 = -sx * sinR, d0 = sy * cosR;
  final a = a0 * (1.0 + kx * ky) + c0 * ky;
  final b = b0 * (1.0 + kx * ky) + d0 * ky;
  final c = a0 * kx + c0;
  final d = b0 * kx + d0;
  final oxPx = rx + ox * w, oyPx = ry + oy * h;
  return (a: a, b: b, c: c, d: d, tx: oxPx + tx - (a * oxPx + c * oyPx), ty: oyPx + ty - (b * oxPx + d * oyPx));
}

/// Column-major 4×4 matrix for `Canvas.transform` / `Matrix4.fromFloat64List`.
Float64List nvMatrix4FromAffine(NvAffine2D m) => Float64List.fromList(<double>[
      m.a, m.b, 0, 0, m.c, m.d, 0, 0, 0, 0, 1, 0, m.tx, m.ty, 0, 1,
    ]);

/// Composes two 2D affine transforms (`outer * inner`).
NvAffine2D nvComposeAffine(NvAffine2D o, NvAffine2D i) => (
      a: o.a * i.a + o.c * i.b,
      b: o.b * i.a + o.d * i.b,
      c: o.a * i.c + o.c * i.d,
      d: o.b * i.c + o.d * i.d,
      tx: o.a * i.tx + o.c * i.ty + o.tx,
      ty: o.b * i.tx + o.d * i.ty + o.ty,
    );

/// Axis-aligned bounding box of [r] mapped by [m].
Rect nvTransformRectBounds(NvAffine2D m, Rect r) {
  double x(double px, double py) => m.a * px + m.c * py + m.tx;
  double y(double px, double py) => m.b * px + m.d * py + m.ty;
  final x0 = x(r.left, r.top), y0 = y(r.left, r.top), x1 = x(r.right, r.top), y1 = y(r.right, r.top);
  final x2 = x(r.left, r.bottom), y2 = y(r.left, r.bottom), x3 = x(r.right, r.bottom), y3 = y(r.right, r.bottom);
  return Rect.fromLTRB(
    math.min(math.min(x0, x1), math.min(x2, x3)),
    math.min(math.min(y0, y1), math.min(y2, y3)),
    math.max(math.max(x0, x1), math.max(x2, x3)),
    math.max(math.max(y0, y1), math.max(y2, y3)),
  );
}

/// Inverse-maps [point] through node [row]'s 2D or 3D transform for [rect], or `null` when singular.
Offset? nvInverseTransformPoint(TableReader tf, int row, Rect rect, Offset point) {
  if (nvTransformHas3D(tf, row)) {
    final m = nvSurfaceTransformMatrix3D(tf, row, rect);
    if (nvTransformBackfaceHidden(tf, row) && nvMat4IsBackface(m, rect.center.dx, rect.center.dy)) return null;
    return nvMat4Unproject2D(m, point);
  }
  final m = nvSurfaceTransformMatrix(tf, row, rect);
  final det = m.a * m.d - m.b * m.c;
  if (!det.isFinite || det.abs() < 1e-8) return null;
  final dx = point.dx - m.tx, dy = point.dy - m.ty;
  final ix = (m.d * dx - m.c * dy) / det;
  final iy = (-m.b * dx + m.a * dy) / det;
  return ix.isFinite && iy.isFinite ? Offset(ix, iy) : null;
}

/// Builds a closed continuous squircle or standard rounded-rect [Path] for [rect].
Path nvBoxPath(Rect rect, double radius, bool continuous) {
  final p = Path();
  if (continuous && radius > 0.0) {
    nvEmitContinuousRRect(
      rect.left, rect.top, rect.width, rect.height, radius,
      moveTo: p.moveTo, lineTo: p.lineTo, cubicTo: p.cubicTo, close: p.close,
    );
  } else if (radius > 0.0) {
    p.addRRect(RRect.fromRectAndRadius(rect, Radius.circular(radius)));
  } else {
    p.addRect(rect);
  }
  return p;
}

/// Active `nv.res.box_shape` bytes of `Visual` resource column [col] (`VisualTable.clipPath` or
/// `VisualTable.borderShape`; both share the kind) at table row [row], or `null`.
Uint8List? nvVisualBoxShapeBytes(NvSceneResources res, TableReader visual, int row, FieldSpec col) {
  final id = visual.resource(row, col);
  if (id == 0) return null;
  final bytes = res.payload(id, expectedKind: VisualTable.borderShapeResourceKind);
  return bytes != null && nvBoxShapeBytesActive(bytes) ? bytes : null;
}

/// Builds a [Path] from flat `nv.res.box_shape` bytes via the single-source [NvBoxShapeResolver],
/// or returns `null` when inactive/invalid or empty.
Path? nvBoxShapePath(NvBoxShapeResolver? resolver, Uint8List bytes, Rect rect, {double insetPx = 0.0}) {
  if (resolver == null || !nvBoxShapeBytesActive(bytes) || !(rect.width > 0.0) || !(rect.height > 0.0)) {
    return null;
  }
  final p = Path()..fillType = PathFillType.evenOdd;
  final ok = resolver.resolve(
    bytes, rect.left, rect.top, rect.width, rect.height, insetPx,
    moveTo: p.moveTo, lineTo: p.lineTo, cubicTo: p.cubicTo, close: p.close,
  );
  return ok ? p : null;
}

/// Bounded cache of resolved `nv.res.box_shape` paths keyed by shape content, rect, and inset.
///
/// Cached [Path]s are never mutated, so they are safe to retain in layers (`pushClipPath`);
/// steady frames resolve nothing and allocate no [Path] or path-sink tear-offs.
final class NvBoxShapePaths {
  NvBoxShapePaths({this.capacity = 128});

  final int capacity;
  final Map<_ShapeKey, Path?> _paths = <_ShapeKey, Path?>{};
  NvBoxShapeResolver? _resolver;

  int get length => _paths.length;

  /// [nvBoxShapePath], cached; `null` when inactive, invalid, or collapsed by [insetPx].
  Path? resolve(NvBoxShapeResolver? resolver, Uint8List bytes, Rect rect, {double insetPx = 0.0}) {
    if (resolver == null) return null;
    if (!identical(resolver, _resolver)) {
      _paths.clear();
      _resolver = resolver;
    }
    final key = _ShapeKey(bytes, rect, insetPx);
    if (_paths.containsKey(key)) {
      // Re-insert: most recently used entries survive eviction.
      final hit = _paths.remove(key);
      return _paths[key] = hit;
    }
    if (_paths.length >= capacity) _paths.remove(_paths.keys.first);
    return _paths[_ShapeKey.owned(key)] = nvBoxShapePath(resolver, bytes, rect, insetPx: insetPx);
  }
}

final class _ShapeKey {
  _ShapeKey(this.bytes, this.rect, this.inset) : hash = Object.hash(rect, inset, _contentHash(bytes));
  _ShapeKey.owned(_ShapeKey k) : bytes = Uint8List.fromList(k.bytes), rect = k.rect, inset = k.inset, hash = k.hash;

  final Uint8List bytes;
  final Rect rect;
  final double inset;
  final int hash;

  static int _contentHash(Uint8List b) {
    var h = b.length;
    for (var i = 0; i < b.length; i++) {
      h = 0x1fffffff & (h * 31 + b[i]);
    }
    return h;
  }

  @override
  int get hashCode => hash;

  @override
  bool operator ==(Object other) {
    if (other is! _ShapeKey || other.hash != hash || other.rect != rect || other.inset != inset) return false;
    final a = bytes, b = other.bytes;
    if (a.length != b.length) return false;
    for (var i = 0; i < a.length; i++) {
      if (a[i] != b[i]) return false;
    }
    return true;
  }
}

/// Builds a linear alpha-mask [ui.Shader] from [stops] spanning [p0] to [p1].
ui.Shader nvFadingEdgeShader(Offset p0, Offset p1, NvFadingEdgeStops stops) => ui.Gradient.linear(
      p0,
      p1,
      [for (final a in stops.alphas) Color.fromRGBO(0, 0, 0, a)],
      stops.positions,
      TileMode.clamp,
    );

/// Reusable zero-per-node-`Paint` helper for outer/inset box shadows, gradients, and fading edges.
final class NvSceneEffectsPainter {
  final Paint _shadow = Paint()..isAntiAlias = true;
  final Paint _grad = Paint()..isAntiAlias = true;
  final Paint _fadeMask = Paint()..blendMode = BlendMode.dstIn;

  /// Resolved `border_shape` paths shared by the scene painter and these effects.
  final NvBoxShapePaths shapes = NvBoxShapePaths();

  /// Scratch for shadow clip / ring paths: drawn straight onto a canvas (which copies them),
  /// never retained by a layer, so one instance is rebuilt per shadow.
  final Path _scratch = Path();

  Path _evenOddRectMinus(Rect outer, Path hole) => _scratch
    ..reset()
    ..fillType = PathFillType.evenOdd
    ..addRect(outer)
    ..addPath(hole, Offset.zero);

  void paintFadingEdgeMask(
    Canvas canvas,
    Rect rect, {
    required NvFadingEdgeStops? stopsX,
    required NvFadingEdgeStops? stopsY,
  }) {
    if (stopsY != null) {
      _fadeMask.shader = nvFadingEdgeShader(rect.topLeft, rect.bottomLeft, stopsY);
      canvas.drawRect(rect, _fadeMask);
    }
    if (stopsX != null) {
      _fadeMask.shader = nvFadingEdgeShader(rect.topLeft, rect.topRight, stopsX);
      canvas.drawRect(rect, _fadeMask);
    }
    _fadeMask.shader = null;
  }

  void paintOuterShadows(
    Canvas canvas,
    Rect rect,
    RRect rrect,
    double radius,
    NvBoxShadowsView shadows, {
    Path? shapePath,
    Uint8List? shapeBytes,
    NvBoxShapeResolver? boxShapes,
  }) {
    if (shapePath != null && shapeBytes != null && boxShapes != null) {
      for (var i = shadows.shadowCount - 1; i >= 0; i--) {
        if (shadows.shadowInset(i)) continue;
        final rgba = shadows.shadowColor(i);
        if ((rgba >>> 24) == 0) continue;
        final blur = shadows.shadowBlurRadius(i);
        final sigma = blur > 0.5 ? blur * nvBoxShadowSigmaPerBlur : 0.0;
        final shadowPath = shapes.resolve(
          boxShapes,
          shapeBytes,
          rect.shift(Offset(shadows.shadowOffsetX(i), shadows.shadowOffsetY(i))),
          insetPx: -shadows.shadowSpreadRadius(i),
        );
        if (shadowPath == null) continue;
        final reach = sigma * 3.0 + 2.0;
        final outerClip = shadowPath.getBounds().inflate(reach).expandToInclude(rect);
        canvas.save();
        canvas.clipPath(_evenOddRectMinus(outerClip, shapePath));
        _shadow
          ..color = nvColor(rgba)
          ..maskFilter = sigma > 0 ? MaskFilter.blur(BlurStyle.normal, sigma) : null;
        canvas.drawPath(shadowPath, _shadow);
        _shadow.maskFilter = null;
        canvas.restore();
      }
      return;
    }
    for (var i = shadows.shadowCount - 1; i >= 0; i--) {
      if (shadows.shadowInset(i)) continue;
      final rgba = shadows.shadowColor(i);
      if ((rgba >>> 24) == 0) continue;
      final sh = nvBoxShadowShape(
        offsetX: shadows.shadowOffsetX(i),
        offsetY: shadows.shadowOffsetY(i),
        spreadRadius: shadows.shadowSpreadRadius(i),
        inset: false,
        width: rect.width,
        height: rect.height,
        radius: radius,
      );
      if (sh.width <= 0 || sh.height <= 0) continue;
      final blur = shadows.shadowBlurRadius(i);
      final sigma = blur > 0.5 ? blur * nvBoxShadowSigmaPerBlur : 0.0;
      final shapeRect = Rect.fromLTWH(rect.left + sh.x, rect.top + sh.y, sh.width, sh.height);
      final sr = math.min(sh.radius, math.min(sh.width, sh.height) * 0.5);
      final shapeRRect = RRect.fromRectAndRadius(shapeRect, Radius.circular(sr));
      final reach = sigma * 3.0 + 2.0;
      final outerClip = shapeRect.inflate(reach).expandToInclude(rect);
      final outside = Path()
        ..fillType = PathFillType.evenOdd
        ..addRect(outerClip)
        ..addRRect(rrect);
      canvas.save();
      canvas.clipPath(outside);
      _shadow
        ..color = nvColor(rgba)
        ..maskFilter = sigma > 0 ? MaskFilter.blur(BlurStyle.normal, sigma) : null;
      canvas.drawRRect(shapeRRect, _shadow);
      _shadow.maskFilter = null;
      canvas.restore();
    }
  }

  void paintBackgroundFill(Canvas canvas, Rect rect, RRect rrect, NvBackgroundFillView fill, Paint solid, {Path? continuousPath}) {
    void drawShape(Paint p) => continuousPath != null ? canvas.drawPath(continuousPath, p) : canvas.drawRRect(rrect, p);
    switch (fill.kind) {
      case NvBackgroundFillKind.solid:
        if ((fill.solidColor >>> 24) != 0) drawShape(solid..color = nvColor(fill.solidColor));
      case NvBackgroundFillKind.wideSolid:
        if (fill.wideA > 0.0) {
          final ch = wideSolidToHostChannels(fill);
          final cs = ch.isDisplayP3 ? ui.ColorSpace.displayP3 : ui.ColorSpace.extendedSRGB;
          drawShape(solid..color = Color.from(alpha: ch.a, red: ch.r, green: ch.g, blue: ch.b, colorSpace: cs));
        }
      case NvBackgroundFillKind.linear:
        final stops = fill.stops;
        if (stops.isEmpty) return;
        if (stops.length == 1) {
          final c = stops.color(0);
          if ((c >>> 24) != 0) drawShape(solid..color = nvColor(c));
          return;
        }
        final norm = stops.normalized();
        final ep = fill.linearEndpoints(rect.left, rect.top, rect.width, rect.height);
        _grad.shader = ui.Gradient.linear(
          Offset(ep.x0, ep.y0),
          Offset(ep.x1, ep.y1),
          [for (final s in norm) nvColor(s.$2)],
          [for (final s in norm) s.$1],
          TileMode.clamp,
        );
        drawShape(_grad);
        _grad.shader = null;
      case NvBackgroundFillKind.radial:
        final stops = fill.stops;
        if (stops.isEmpty) return;
        if (stops.length == 1) {
          final c = stops.color(0);
          if ((c >>> 24) != 0) drawShape(solid..color = nvColor(c));
          return;
        }
        final norm = stops.normalized();
        final g = fill.radialGeometry(rect.left, rect.top, rect.width, rect.height);
        if (g.rx <= 1e-6 || g.ry <= 1e-6) {
          final c = norm.last.$2;
          if ((c >>> 24) != 0) drawShape(solid..color = nvColor(c));
          return;
        }
        final r = math.max(g.rx, g.ry);
        Float64List? m4;
        if ((g.rx - g.ry).abs() > 1e-4 && r > 0) {
          final sx = g.rx / r, sy = g.ry / r;
          m4 = Float64List.fromList(<double>[
            sx, 0, 0, 0, //
            0, sy, 0, 0, //
            0, 0, 1, 0, //
            g.cx * (1.0 - sx), g.cy * (1.0 - sy), 0, 1,
          ]);
        }
        _grad.shader = ui.Gradient.radial(
          Offset(g.cx, g.cy),
          r,
          [for (final s in norm) nvColor(s.$2)],
          [for (final s in norm) s.$1],
          TileMode.clamp,
          m4,
        );
        drawShape(_grad);
        _grad.shader = null;
      case NvBackgroundFillKind.conic:
        final stops = fill.stops;
        if (stops.isEmpty) return;
        if (stops.length == 1) {
          final c = stops.color(0);
          if ((c >>> 24) != 0) drawShape(solid..color = nvColor(c));
          return;
        }
        final norm = stops.normalized();
        final g = fill.conicGeometry(rect.left, rect.top, rect.width, rect.height);
        // Flutter sweep gradient starts at 3 o'clock clockwise; CSS conic 0° is 12 o'clock clockwise.
        final rot = g.startAngleRad - math.pi * 0.5;
        final cosR = math.cos(rot), sinR = math.sin(rot);
        final m4 = Float64List.fromList(<double>[
          cosR, sinR, 0, 0, //
          -sinR, cosR, 0, 0, //
          0, 0, 1, 0, //
          g.cx - (cosR * g.cx - sinR * g.cy), g.cy - (sinR * g.cx + cosR * g.cy), 0, 1,
        ]);
        _grad.shader = ui.Gradient.sweep(
          Offset(g.cx, g.cy),
          [for (final s in norm) nvColor(s.$2)],
          [for (final s in norm) s.$1],
          TileMode.clamp,
          0.0,
          2.0 * math.pi,
          m4,
        );
        drawShape(_grad);
        _grad.shader = null;
    }
  }

  void paintInsetShadows(
    Canvas canvas,
    Rect rect,
    double radius,
    double borderWidth,
    NvBoxShadowsView shadows, {
    Path? innerShapePath,
    Uint8List? shapeBytes,
    NvBoxShapeResolver? boxShapes,
  }) {
    final bw = borderWidth.isFinite ? math.max(0.0, borderWidth) : 0.0;
    if (innerShapePath != null && shapeBytes != null && boxShapes != null) {
      for (var i = shadows.shadowCount - 1; i >= 0; i--) {
        if (!shadows.shadowInset(i)) continue;
        final rgba = shadows.shadowColor(i);
        if ((rgba >>> 24) == 0) continue;
        final blur = shadows.shadowBlurRadius(i);
        final sigma = blur > 0.5 ? blur * nvBoxShadowSigmaPerBlur : 0.0;
        final holePath = shapes.resolve(
          boxShapes,
          shapeBytes,
          rect.shift(Offset(shadows.shadowOffsetX(i), shadows.shadowOffsetY(i))),
          insetPx: bw + shadows.shadowSpreadRadius(i),
        );
        canvas.save();
        canvas.clipPath(innerShapePath);
        if (holePath == null) {
          _shadow
            ..color = nvColor(rgba)
            ..maskFilter = null;
          canvas.drawPath(innerShapePath, _shadow);
        } else {
          final outset = sigma * 4.0 + 4.0;
          final outerRect = rect.expandToInclude(holePath.getBounds()).inflate(outset);
          _shadow
            ..color = nvColor(rgba)
            ..maskFilter = sigma > 0 ? MaskFilter.blur(BlurStyle.normal, sigma) : null;
          canvas.drawPath(_evenOddRectMinus(outerRect, holePath), _shadow);
          _shadow.maskFilter = null;
        }
        canvas.restore();
      }
      return;
    }
    final innerW = rect.width - 2.0 * bw, innerH = rect.height - 2.0 * bw;
    if (innerW <= 0 || innerH <= 0) return;
    final innerRect = Rect.fromLTWH(rect.left + bw, rect.top + bw, innerW, innerH);
    final safeR = radius.isFinite ? math.max(0.0, radius) : 0.0;
    final innerR = math.max(0.0, safeR - bw).clamp(0.0, math.min(innerW, innerH) * 0.5).toDouble();
    final paddingRRect = RRect.fromRectAndRadius(innerRect, Radius.circular(innerR));

    for (var i = shadows.shadowCount - 1; i >= 0; i--) {
      if (!shadows.shadowInset(i)) continue;
      final rgba = shadows.shadowColor(i);
      if ((rgba >>> 24) == 0) continue;
      final blur = shadows.shadowBlurRadius(i);
      final sigma = blur > 0.5 ? blur * nvBoxShadowSigmaPerBlur : 0.0;
      final margin = sigma > 0 ? sigma * 4.0 + 2.0 : 1.0;
      final sh = nvBoxShadowShape(
        offsetX: shadows.shadowOffsetX(i),
        offsetY: shadows.shadowOffsetY(i),
        spreadRadius: shadows.shadowSpreadRadius(i),
        inset: true,
        width: innerW,
        height: innerH,
        radius: innerR,
      );
      if (sh.width <= 0 || sh.height <= 0) {
        _shadow
          ..color = nvColor(rgba)
          ..maskFilter = null;
        canvas.drawRRect(paddingRRect, _shadow);
        continue;
      }
      final holeRect = Rect.fromLTWH(innerRect.left + sh.x, innerRect.top + sh.y, sh.width, sh.height);
      if (holeRect.left >= innerRect.right + margin ||
          holeRect.right <= innerRect.left - margin ||
          holeRect.top >= innerRect.bottom + margin ||
          holeRect.bottom <= innerRect.top - margin) {
        _shadow
          ..color = nvColor(rgba)
          ..maskFilter = null;
        canvas.drawRRect(paddingRRect, _shadow);
        continue;
      }
      final holeR = math.min(sh.radius, math.min(sh.width, sh.height) * 0.5);
      final cover = math.min(
        math.min(innerRect.left - holeRect.left, innerRect.top - holeRect.top),
        math.min(holeRect.right - innerRect.right, holeRect.bottom - innerRect.bottom),
      );
      if (cover >= margin && holeR <= innerR + cover + 1e-4) continue;
      final outset = sigma * 4.0 + 4.0;
      final outerRect = innerRect.expandToInclude(holeRect).inflate(outset);
      canvas.save();
      canvas.clipRRect(paddingRRect);
      _shadow
        ..color = nvColor(rgba)
        ..maskFilter = sigma > 0 ? MaskFilter.blur(BlurStyle.normal, sigma) : null;
      canvas.drawDRRect(
        RRect.fromRectXY(outerRect, 0, 0),
        RRect.fromRectAndRadius(holeRect, Radius.circular(holeR)),
        _shadow,
      );
      _shadow.maskFilter = null;
      canvas.restore();
    }
  }

  /// Concave-safe inner border: clip to [outerPath] and stroke at `2 * borderWidth` with round join.
  void paintBorderShapeInnerBorder(Canvas canvas, Path outerPath, Paint borderPaint, double bw, int bc) {
    if (!bw.isFinite || bw <= 0.0 || (bc >>> 24) == 0) return;
    canvas.save();
    canvas.clipPath(outerPath);
    borderPaint
      ..strokeWidth = bw * 2.0
      ..strokeJoin = StrokeJoin.round
      ..strokeCap = StrokeCap.round
      ..color = nvColor(bc);
    canvas.drawPath(outerPath, borderPaint);
    canvas.restore();
  }

  /// Concentric focus outline around a box (either `Visual::border_shape` or rounded-rect).
  void paintBoxOutline(
    Canvas canvas,
    Rect rect,
    double radius,
    bool continuous,
    Paint outlinePaint,
    double ow,
    double rawOff,
    int oc, {
    Uint8List? borderShapeBytes,
    NvBoxShapeResolver? boxShapes,
  }) {
    if (!rect.left.isFinite || !rect.top.isFinite || !rect.width.isFinite || !rect.height.isFinite ||
        rect.width <= 0 || rect.height <= 0 || !ow.isFinite || ow <= 0 || (oc >>> 24) == 0) {
      return;
    }
    final off = rawOff.isFinite ? rawOff : 0.0;
    final mid = off + ow * 0.5;
    if (borderShapeBytes != null && boxShapes != null) {
      final path = shapes.resolve(boxShapes, borderShapeBytes, rect, insetPx: -mid);
      if (path == null) return;
      outlinePaint
        ..strokeWidth = ow
        ..strokeJoin = StrokeJoin.round
        ..color = nvColor(oc);
      canvas.drawPath(path, outlinePaint);
      return;
    }
    final outset = off + ow;
    final ox = rect.left - mid, oy = rect.top - mid;
    final sw = rect.width + 2.0 * mid, sh = rect.height + 2.0 * mid;
    if (!outset.isFinite || !(rect.left - outset).isFinite || !(rect.top - outset).isFinite ||
        !(rect.width + 2.0 * outset).isFinite || !(rect.height + 2.0 * outset).isFinite ||
        !mid.isFinite || !ox.isFinite || !oy.isFinite || !sw.isFinite || !sh.isFinite || sw <= 0 || sh <= 0) {
      return;
    }
    final br = radius.isFinite && radius > 0.0 ? math.min(radius, math.min(rect.width, rect.height) * 0.5) : 0.0;
    final oRad = br > 0.0 ? math.min(math.max(0.0, br + mid), math.min(sw, sh) * 0.5) : 0.0;
    if (!oRad.isFinite) return;
    final oRect = Rect.fromLTWH(ox, oy, sw, sh);
    outlinePaint
      ..strokeWidth = ow
      ..strokeJoin = StrokeJoin.miter
      ..color = nvColor(oc);
    if (continuous && oRad > 0.0) { canvas.drawPath(nvBoxPath(oRect, oRad, true), outlinePaint); }
    else { canvas.drawRRect(RRect.fromRectAndRadius(oRect, Radius.circular(oRad)), outlinePaint); }
  }
}

/// A Gaussian of deviation [sigma] along [angleDeg]: rotate the direction onto x, blur x only,
/// rotate back.
ui.ImageFilter _directionalBlur(double sigma, double angleDeg, ui.TileMode tile) {
  final a = angleDeg * math.pi / 180.0;
  Float64List rotation(double r) => (Matrix4.identity()..rotateZ(r)).storage;
  return ui.ImageFilter.compose(
    outer: ui.ImageFilter.matrix(rotation(a)),
    inner: ui.ImageFilter.compose(
      outer: ui.ImageFilter.blur(sigmaX: sigma, sigmaY: 0, tileMode: tile),
      inner: ui.ImageFilter.matrix(rotation(-a)),
    ),
  );
}

/// The `ui.ImageFilter` of the `Visual` filter list in resource column [col] (`VisualTable.filter`
/// or `VisualTable.backdropFilter`) of [row]: blur (`TileMode.decal` for content,
/// `TileMode.clamp` for backdrops), `ColorFilter.matrix`, dilate / erode and directional blur
/// stages composed in order. Drop-shadow stages have no Flutter image filter and are skipped. `null` without an effect.
ui.ImageFilter? nvVisualImageFilter(NvSceneResources? res, TableReader v, int row, FieldSpec col) {
  if (res == null) return null;
  final id = v.resource(row, col);
  if (id == 0) return null;
  final bytes = res.payload(id, expectedKind: VisualTable.filterResourceKind);
  final stages = bytes == null ? null : NvFilterListView.tryDecode(bytes);
  if (stages == null || stages.stageCount == 0) return null;
  final tile = col == VisualTable.backdropFilter ? ui.TileMode.clamp : ui.TileMode.decal;
  ui.ImageFilter? chain;
  for (var i = 0; i < stages.stageCount; i++) {
    final ui.ImageFilter? stage = switch (stages.stageKind(i)) {
      nvFilterStageBlur when stages.stageF(i, 0) > 0 =>
        ui.ImageFilter.blur(sigmaX: stages.stageF(i, 0), sigmaY: stages.stageF(i, 0), tileMode: tile),
      // Flutter's bias column is in 0..255.
      nvFilterStageMatrix => ui.ColorFilter.matrix(List<double>.generate(20, (k) => stages.stageF(i, k) * (k % 5 == 4 ? 255.0 : 1.0))),
      nvFilterStageMorphology => stages.stageF(i, 0) == 0
          ? ui.ImageFilter.dilate(radiusX: stages.stageF(i, 1), radiusY: stages.stageF(i, 2))
          : ui.ImageFilter.erode(radiusX: stages.stageF(i, 1), radiusY: stages.stageF(i, 2)),
      nvFilterStageDirectionalBlur => _directionalBlur(stages.stageF(i, 0), stages.stageF(i, 1), tile),
      _ => null,
    };
    if (stage == null) continue;
    chain = chain == null ? stage : ui.ImageFilter.compose(outer: stage, inner: chain);
  }
  return chain;
}

/// Paints the `Visual.backdropFilter` of [row] behind [rrect]: a `BackdropFilterLayer` clipped to
/// the rounded box. Needs the layer tree ([pc]); a plain `Canvas` cannot sample the backdrop.
void nvPaintBackdropFilter(PaintingContext? pc, NvSceneResources? res, TableReader v, int row, RRect rrect) {
  if (pc == null) return;
  final filter = nvVisualImageFilter(res, v, row, VisualTable.backdropFilter);
  if (filter == null) return;
  pc.pushClipRRect(true, Offset.zero, rrect.outerRect, rrect,
      (c, o) => c.pushLayer(BackdropFilterLayer(filter: filter), (_, __) {}, o));
}
