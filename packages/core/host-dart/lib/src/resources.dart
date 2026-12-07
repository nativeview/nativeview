/// Zero-copy decoders, encoders, and CSS geometry helpers for core flat resources
/// (`nv.res.box_shadows`, `nv.res.background_fill`), bit-identical to `nativeview_tables`.
library;

import 'dart:math' as math;
import 'dart:typed_data';

const int _maxItems = 4096;
const int _shadowStrideWords = 6;
const double nvBoxShadowSigmaPerBlur = 0.5;
const double nvMaxBoxShadowBlur = 256.0;
const double nvMaxBoxShadowReach = 4096.0;

double _clampReach(double v) => v.isFinite ? v.clamp(-nvMaxBoxShadowReach, nvMaxBoxShadowReach).toDouble() : 0.0;
double _clampBlur(double v) => v.isFinite ? v.clamp(0.0, nvMaxBoxShadowBlur).toDouble() : 0.0;

/// Immutable box shadow entry for encoding / test construction.
final class NvBoxShadow {
  const NvBoxShadow({
    this.offsetX = 0,
    this.offsetY = 0,
    this.blurRadius = 0,
    this.spreadRadius = 0,
    required this.color,
    this.inset = false,
  });

  final double offsetX, offsetY, blurRadius, spreadRadius;
  final int color;
  final bool inset;
}

/// Zero-copy view over validated `nv.res.box_shadows` payload bytes.
final class NvBoxShadowsView {
  NvBoxShadowsView._(this._data, this.length);

  final ByteData _data;
  final int length;
  bool get isEmpty => length == 0;

  static NvBoxShadowsView? tryDecode(Uint8List bytes) {
    if ((bytes.length & 3) != 0 || bytes.length < 4) return null;
    final data = ByteData.sublistView(bytes);
    final count = data.getUint32(0, Endian.little);
    if (count > _maxItems || bytes.length != (1 + count * _shadowStrideWords) * 4) return null;
    for (var i = 0; i < count; i++) {
      final b = (1 + i * _shadowStrideWords) * 4;
      final ox = data.getFloat32(b, Endian.little);
      final oy = data.getFloat32(b + 4, Endian.little);
      final blur = data.getFloat32(b + 8, Endian.little);
      final spread = data.getFloat32(b + 12, Endian.little);
      final inset = data.getUint32(b + 20, Endian.little);
      if (!ox.isFinite || !oy.isFinite || !blur.isFinite || blur < 0 || !spread.isFinite || inset > 1) return null;
    }
    return NvBoxShadowsView._(data, count);
  }

  int _off(int i) => (1 + i * _shadowStrideWords) * 4;
  double offsetX(int i) => _clampReach(_data.getFloat32(_off(i), Endian.little));
  double offsetY(int i) => _clampReach(_data.getFloat32(_off(i) + 4, Endian.little));
  double blurRadius(int i) => _clampBlur(_data.getFloat32(_off(i) + 8, Endian.little));
  double spreadRadius(int i) => _clampReach(_data.getFloat32(_off(i) + 12, Endian.little));
  int color(int i) => _data.getUint32(_off(i) + 16, Endian.little);
  bool inset(int i) => _data.getUint32(_off(i) + 20, Endian.little) != 0;
}

/// Encodes [shadows] into the canonical `nv.res.box_shadows` flat slab.
Uint8List encodeBoxShadows(List<NvBoxShadow> shadows) {
  final out = Uint8List((1 + shadows.length * _shadowStrideWords) * 4);
  final d = ByteData.sublistView(out)..setUint32(0, shadows.length, Endian.little);
  for (var i = 0; i < shadows.length; i++) {
    final s = shadows[i], b = (1 + i * _shadowStrideWords) * 4;
    d
      ..setFloat32(b, s.offsetX, Endian.little)
      ..setFloat32(b + 4, s.offsetY, Endian.little)
      ..setFloat32(b + 8, s.blurRadius, Endian.little)
      ..setFloat32(b + 12, s.spreadRadius, Endian.little)
      ..setUint32(b + 16, s.color & 0xFFFFFFFF, Endian.little)
      ..setUint32(b + 20, s.inset ? 1 : 0, Endian.little);
  }
  return out;
}

/// CSS Backgrounds 3 §7.2 outer/inset shadow shape relative to `(0, 0, width, height)`.
({double x, double y, double width, double height, double radius}) nvBoxShadowShape({
  required double offsetX,
  required double offsetY,
  required double spreadRadius,
  required bool inset,
  required double width,
  required double height,
  required double radius,
}) {
  final r = radius.isFinite ? radius.clamp(0.0, 0.5 * math.max(0.0, math.min(width, height))).toDouble() : 0.0;
  final grow = inset ? -spreadRadius : spreadRadius;
  var cornerGrow = grow;
  if (grow > 0.0 && r < grow) {
    final t = r / grow - 1.0;
    cornerGrow *= 1.0 + t * t * t;
  }
  return (x: offsetX - grow, y: offsetY - grow, width: width + 2.0 * grow, height: height + 2.0 * grow, radius: math.max(0.0, r + cornerGrow));
}

/// Zero-copy view over validated flat gradient stops `[(f32 offset, u32 rgba)*]`.
final class NvGradientStopsView {
  const NvGradientStopsView._(this._data, this._byteOffset, this.length);

  final ByteData? _data;
  final int _byteOffset;
  final int length;
  bool get isEmpty => length == 0;
  double offset(int i) => _data!.getFloat32(_byteOffset + i * 8, Endian.little);
  int color(int i) => _data!.getUint32(_byteOffset + i * 8 + 4, Endian.little);

  /// Returns `true` when stops are already clamped to `[0, 1]` and non-decreasing.
  bool get isNormalized {
    var prev = 0.0;
    for (var i = 0; i < length; i++) {
      final o = offset(i);
      if (!o.isFinite || o < 0.0 || o > 1.0 || o < prev) return false;
      prev = o;
    }
    return true;
  }

  /// Returns stably sorted, `[0, 1]`-clamped `(offset, rgba)` stops.
  List<(double, int)> normalized() {
    final list = <(double, int)>[
      for (var i = 0; i < length; i++) (offset(i).isFinite ? offset(i).clamp(0.0, 1.0).toDouble() : 0.0, color(i)),
    ];
    if (!isNormalized) {
      final order = List<int>.generate(length, (i) => i);
      order.sort((a, b) {
        final cmp = list[a].$1.compareTo(list[b].$1);
        return cmp != 0 ? cmp : a.compareTo(b);
      });
      return [for (final i in order) list[i]];
    }
    return list;
  }
}

enum NvBackgroundFillKind { solid, linear, radial }

/// Zero-copy view over a validated `nv.res.background_fill` payload.
final class NvBackgroundFillView {
  const NvBackgroundFillView._({
    required this.kind,
    this.solidColor = 0,
    this.angleDeg = 180.0,
    this.centerX = 0.5,
    this.centerY = 0.5,
    this.radius = 1.0,
    this.stops = const NvGradientStopsView._(null, 0, 0),
  });

  final NvBackgroundFillKind kind;
  final int solidColor;
  final double angleDeg, centerX, centerY, radius;
  final NvGradientStopsView stops;

  static NvBackgroundFillView? tryDecode(Uint8List bytes) {
    if ((bytes.length & 3) != 0 || bytes.length < 8) return null;
    final d = ByteData.sublistView(bytes);
    switch (d.getUint32(0, Endian.little)) {
      case 0:
        if (bytes.length != 8) return null;
        return NvBackgroundFillView._(kind: NvBackgroundFillKind.solid, solidColor: d.getUint32(4, Endian.little));
      case 1:
        if (bytes.length < 12) return null;
        final angle = d.getFloat32(4, Endian.little);
        final count = d.getUint32(8, Endian.little);
        if (!angle.isFinite || count > _maxItems || bytes.length != (3 + count * 2) * 4) return null;
        if (!_finiteStops(d, 12, count)) return null;
        return NvBackgroundFillView._(kind: NvBackgroundFillKind.linear, angleDeg: angle, stops: NvGradientStopsView._(d, 12, count));
      case 2:
        if (bytes.length < 20) return null;
        final cx = d.getFloat32(4, Endian.little), cy = d.getFloat32(8, Endian.little), r = d.getFloat32(12, Endian.little);
        final count = d.getUint32(16, Endian.little);
        if (!cx.isFinite || !cy.isFinite || !r.isFinite || r < 0 || count > _maxItems || bytes.length != (5 + count * 2) * 4) return null;
        if (!_finiteStops(d, 20, count)) return null;
        return NvBackgroundFillView._(kind: NvBackgroundFillKind.radial, centerX: cx, centerY: cy, radius: r, stops: NvGradientStopsView._(d, 20, count));
      default:
        return null;
    }
  }

  static bool _finiteStops(ByteData d, int off, int count) {
    for (var i = 0; i < count; i++) {
      if (!d.getFloat32(off + i * 8, Endian.little).isFinite) return false;
    }
    return true;
  }

  /// CSS Images 3/4 linear gradient line endpoints `(x0, y0, x1, y1)` for box `(x, y, width, height)`.
  ({double x0, double y0, double x1, double y1}) linearEndpoints(double x, double y, double width, double height) {
    final rad = (angleDeg.isFinite ? angleDeg : 180.0) * math.pi / 180.0;
    final sinA = math.sin(rad), cosA = math.cos(rad);
    final ux = sinA, uy = -cosA;
    final w = math.max(0.0, width), h = math.max(0.0, height);
    final half = 0.5 * ((w * sinA).abs() + (h * cosA).abs());
    final cx = x + w * 0.5, cy = y + h * 0.5;
    return (x0: cx - ux * half, y0: cy - uy * half, x1: cx + ux * half, y1: cy + uy * half);
  }

  /// Pixel-space `(cx, cy, rx, ry)` radial gradient geometry for box `(x, y, width, height)`.
  ({double cx, double cy, double rx, double ry}) radialGeometry(double x, double y, double width, double height) {
    final w = math.max(0.0, width), h = math.max(0.0, height);
    final r = radius.isFinite ? math.max(0.0, radius) : 1.0;
    return (
      cx: x + (centerX.isFinite ? centerX : 0.5) * w,
      cy: y + (centerY.isFinite ? centerY : 0.5) * h,
      rx: r * w * 0.5,
      ry: r * h * 0.5,
    );
  }
}

Uint8List encodeSolidBackgroundFill(int rgba) {
  final out = Uint8List(8);
  ByteData.sublistView(out)
    ..setUint32(0, 0, Endian.little)
    ..setUint32(4, rgba & 0xFFFFFFFF, Endian.little);
  return out;
}

Uint8List encodeLinearBackgroundFill(double angleDeg, List<(double, int)> stops) {
  final out = Uint8List((3 + stops.length * 2) * 4);
  final d = ByteData.sublistView(out)
    ..setUint32(0, 1, Endian.little)
    ..setFloat32(4, angleDeg, Endian.little)
    ..setUint32(8, stops.length, Endian.little);
  for (var i = 0; i < stops.length; i++) {
    d
      ..setFloat32(12 + i * 8, stops[i].$1, Endian.little)
      ..setUint32(16 + i * 8, stops[i].$2 & 0xFFFFFFFF, Endian.little);
  }
  return out;
}

Uint8List encodeRadialBackgroundFill(double centerX, double centerY, double radius, List<(double, int)> stops) {
  final out = Uint8List((5 + stops.length * 2) * 4);
  final d = ByteData.sublistView(out)
    ..setUint32(0, 2, Endian.little)
    ..setFloat32(4, centerX, Endian.little)
    ..setFloat32(8, centerY, Endian.little)
    ..setFloat32(12, radius, Endian.little)
    ..setUint32(16, stops.length, Endian.little);
  for (var i = 0; i < stops.length; i++) {
    d
      ..setFloat32(20 + i * 8, stops[i].$1, Endian.little)
      ..setUint32(24 + i * 8, stops[i].$2 & 0xFFFFFFFF, Endian.little);
  }
  return out;
}

/// 2D affine surface matrix `[a, b, c, d, tx, ty]` (`x' = a*x + c*y + tx`, `y' = b*x + d*y + ty`).
typedef NvAffine2D = ({double a, double b, double c, double d, double tx, double ty});

double _finVal(double v, double fallback) => v.isFinite ? v : fallback;

/// Computes `M = T(origin) * T(tx, ty) * S(sx, sy) * R(deg) * T(-origin)` matching `Transform2D`.
NvAffine2D nvAffineFromTransform({
  required double translateX,
  required double translateY,
  required double scaleX,
  required double scaleY,
  required double rotateDeg,
  required double originX,
  required double originY,
  required double left,
  required double top,
  required double width,
  required double height,
}) {
  final tx = _finVal(translateX, 0.0), ty = _finVal(translateY, 0.0);
  final sx = _finVal(scaleX, 1.0), sy = _finVal(scaleY, 1.0);
  final deg = _finVal(rotateDeg, 0.0);
  final ox = _finVal(originX, 0.5).clamp(0.0, 1.0).toDouble();
  final oy = _finVal(originY, 0.5).clamp(0.0, 1.0).toDouble();
  final w = math.max(0.0, _finVal(width, 0.0)), h = math.max(0.0, _finVal(height, 0.0));
  final rx = _finVal(left, 0.0), ry = _finVal(top, 0.0);
  final double sinR, cosR;
  if (deg.abs() <= 1e-6) {
    sinR = 0.0;
    cosR = 1.0;
  } else {
    final rad = deg * math.pi / 180.0;
    sinR = math.sin(rad);
    cosR = math.cos(rad);
  }
  final a = sx * cosR, b = sy * sinR, c = -sx * sinR, d = sy * cosR;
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

/// Inverse-maps `(px, py)` through [m], returning `null` when singular.
(double, double)? nvInverseAffinePoint(NvAffine2D m, double px, double py) {
  final det = m.a * m.d - m.b * m.c;
  if (!det.isFinite || det.abs() < 1e-8) return null;
  final dx = px - m.tx, dy = py - m.ty;
  final ix = (m.d * dx - m.c * dy) / det;
  final iy = (-m.b * dx + m.a * dy) / det;
  return ix.isFinite && iy.isFinite ? (ix, iy) : null;
}

/// Axis-aligned bounding box `(left, top, right, bottom)` of `(l, t, r, b)` mapped by [m].
(double, double, double, double) nvTransformBounds(NvAffine2D m, double l, double t, double r, double b) {
  double x(double px, double py) => m.a * px + m.c * py + m.tx;
  double y(double px, double py) => m.b * px + m.d * py + m.ty;
  final x0 = x(l, t), y0 = y(l, t), x1 = x(r, t), y1 = y(r, t);
  final x2 = x(l, b), y2 = y(l, b), x3 = x(r, b), y3 = y(r, b);
  return (
    math.min(math.min(x0, x1), math.min(x2, x3)),
    math.min(math.min(y0, y1), math.min(y2, y3)),
    math.max(math.max(x0, x1), math.max(x2, x3)),
    math.max(math.max(y0, y1), math.max(y2, y3)),
  );
}
