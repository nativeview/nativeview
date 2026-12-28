/// Pure-Dart (web-safe) interface and verb constants for the single-source `nv_box_shape_*`
/// geometry kernel (`nv.res.box_shape`).
library;

import 'dart:math' as math;
import 'dart:typed_data' show ByteData, Endian, Uint8List;

import '../codec/key64.dart' show read32LE;

/// `NV_PATH_VERB_MOVE_TO`: 2 floats `(x, y)`.
const int nvPathVerbMoveTo = 0;

/// `NV_PATH_VERB_LINE_TO`: 2 floats `(x, y)`.
const int nvPathVerbLineTo = 1;

/// `NV_PATH_VERB_CUBIC_TO`: 6 floats `(c1x, c1y, c2x, c2y, x, y)`.
const int nvPathVerbCubicTo = 2;

/// `NV_PATH_VERB_CLOSE`: 0 floats.
const int nvPathVerbClose = 3;

/// Wire tag for `BoxShape::Path` with `ShapeFillRule::NonZero` (CSS `clip-path: path(...)` default).
const int nvBoxShapeTagPathNonZero = 8;

/// Returns `true` when [bytes] is a non-empty, 4-byte-aligned `nv.res.box_shape` payload whose
/// leading tag is not `BoxShape::None` (`0`).
bool nvBoxShapeBytesActive(Uint8List bytes) =>
    bytes.length >= 4 && (bytes.length & 3) == 0 && read32LE(bytes, 0) != 0;

/// Returns `true` when [bytes] encodes a `BoxShape::Path` with the `NonZero` winding fill rule.
bool nvBoxShapeIsNonZero(Uint8List bytes) =>
    bytes.length >= 4 && (bytes.length & 3) == 0 && read32LE(bytes, 0) == nvBoxShapeTagPathNonZero;

/// Single-source resolver for flat `nv.res.box_shape` bytes.
///
/// Implemented on native targets by `BoxShapeFfiResolver` (calling `nv_box_shape_resolve` and
/// `nv_box_shape_contains_point` in `libnv_runtime` via `dart:ffi`).
abstract interface class NvBoxShapeResolver {
  /// Resolves [shapeBytes] anchored at `(x, y, width, height)` with concentric [insetPx]
  /// (`> 0` shrinks inward, `< 0` expands outward) and streams cubic Bézier verbs into the
  /// callbacks. Returns `true` when valid and at least one verb was emitted.
  bool resolve(
    Uint8List shapeBytes,
    double x,
    double y,
    double width,
    double height,
    double insetPx, {
    required void Function(double x, double y) moveTo,
    required void Function(double x, double y) lineTo,
    required void Function(double c1x, double c1y, double c2x, double c2y, double x, double y) cubicTo,
    required void Function() close,
  });

  /// Evaluates whether local point `(px, py)` inside `(0..width, 0..height)` lies within [shapeBytes].
  bool containsPoint(Uint8List shapeBytes, double px, double py, double width, double height);
}

/// Encodes a sharp `BoxShape::RoundedPolygon` (`TAG_ROUNDED_POLYGON = 2`) from fractional
/// `(x, y)` vertices (`0.5` = 50% of the box extent).
Uint8List encodeBoxShapePolygon(List<(double, double)> points) {
  final out = Uint8List((2 + points.length * 6) * 4);
  final d = ByteData.sublistView(out)
    ..setUint32(0, 2, Endian.little)
    ..setUint32(4, points.length, Endian.little);
  for (var i = 0; i < points.length; i++) {
    final b = (2 + i * 6) * 4;
    d
      ..setFloat32(b, points[i].$1, Endian.little)
      ..setFloat32(b + 8, points[i].$2, Endian.little);
  }
  return out;
}

/// Encodes `BoxShape::Circle` (`TAG_CIRCLE = 4`) with fractional center and radius (`radius`
/// relative to `hypot(w, h) / sqrt(2)`, CSS `circle(50% at 50% 50%)` = `(0.5, 0.5, 0.5)`).
Uint8List encodeBoxShapeCircle(double cx, double cy, double radius) {
  final out = Uint8List(7 * 4);
  ByteData.sublistView(out)
    ..setUint32(0, 4, Endian.little)
    ..setFloat32(4, cx, Endian.little)
    ..setFloat32(12, cy, Endian.little)
    ..setFloat32(20, radius, Endian.little);
  return out;
}

/// Encodes `BoxShape::Inset` (`TAG_INSET = 6`) with logical-pixel edge insets and a uniform
/// round corner [radius] in logical pixels.
Uint8List encodeBoxShapeInset(double top, double right, double bottom, double left, [double radius = 0.0]) {
  final out = Uint8List((1 + 8 + 4 * 4) * 4);
  final d = ByteData.sublistView(out)..setUint32(0, 6, Endian.little);
  final edges = [top, right, bottom, left];
  for (var i = 0; i < 4; i++) {
    d.setFloat32(4 + i * 8 + 4, edges[i], Endian.little);  // (pct = 0, px)
  }
  for (var i = 0; i < 4; i++) {
    d.setFloat32(36 + i * 16 + 4, radius, Endian.little);  // (pct = 0, px, Round = 0, param = 0)
  }
  return out;
}

/// Fixed byte length of a flat `nv.res.box_shape` `BoxShape::Rect` payload (`1` tag + `4 × 4` words).
const int nvBoxShapeRectByteLength = 68;

NvBoxShapeResolver? _defaultBoxShapeResolver;

/// Active default [NvBoxShapeResolver] (bound automatically by `BoxShapeFfiResolver` on native
/// targets, `null` on pure-Dart / Web targets without `dart:ffi`).
NvBoxShapeResolver? get nvDefaultBoxShapeResolver => _defaultBoxShapeResolver;

/// Sets or clears [nvDefaultBoxShapeResolver].
void nvSetDefaultBoxShapeResolver(NvBoxShapeResolver? resolver) {
  _defaultBoxShapeResolver = resolver;
}

/// Encodes `BoxShape::Rect` (`TAG_RECT = 1`) with four uniform `CornerKind::Squircle` (`kind = 1`)
/// corners of logical [radius] into [out] (or a fresh 68-byte [Uint8List] when omitted).
Uint8List encodeBoxShapeContinuousRRect(double radius, [Uint8List? out]) {
  final buf = (out != null && out.length >= nvBoxShapeRectByteLength)
      ? out
      : Uint8List(nvBoxShapeRectByteLength);
  final r = (radius.isFinite && radius > 0.0) ? radius : 0.0;
  final d = ByteData.sublistView(buf, 0, nvBoxShapeRectByteLength)..setUint32(0, 1, Endian.little);
  for (var i = 0; i < 4; i++) {
    final base = (1 + i * 4) * 4;
    d
      ..setFloat32(base, 0.0, Endian.little)
      ..setFloat32(base + 4, r, Endian.little)
      ..setUint32(base + 8, 1, Endian.little)
      ..setFloat32(base + 12, 0.0, Endian.little);
  }
  return buf.length == nvBoxShapeRectByteLength
      ? buf
      : Uint8List.sublistView(buf, 0, nvBoxShapeRectByteLength);
}

double _clampContinuousRadius(double w, double h, double radius) {
  if (radius.isNaN || radius <= 0.0) return 0.0;
  final maxR = math.min(w * 0.5, h * 0.5);
  return radius > maxR ? maxR : radius;
}

/// Resolves a G2 continuous rounded rectangle at `(x, y, w, h)` with uniform [radius] through
/// single-sourced [resolver] (`nv_box_shape_resolve`).
bool nvResolveContinuousRRect(
  NvBoxShapeResolver resolver,
  double x,
  double y,
  double w,
  double h,
  double radius, {
  required void Function(double x, double y) moveTo,
  required void Function(double x, double y) lineTo,
  required void Function(double c1x, double c1y, double c2x, double c2y, double x, double y) cubicTo,
  required void Function() close,
  Uint8List? scratch,
}) {
  if (!x.isFinite || !y.isFinite || !w.isFinite || !h.isFinite || w <= 0.0 || h <= 0.0) {
    return false;
  }
  final r = _clampContinuousRadius(w, h, radius);
  if (r <= 0.0) {
    moveTo(x, y);
    lineTo(x + w, y);
    lineTo(x + w, y + h);
    lineTo(x, y + h);
    close();
    return true;
  }
  final bytes = encodeBoxShapeContinuousRRect(r, scratch);
  return resolver.resolve(
    bytes, x, y, w, h, 0.0,
    moveTo: moveTo, lineTo: lineTo, cubicTo: cubicTo, close: close,
  );
}

/// Evaluates whether `(px, py)` lies inside a continuous rounded rectangle at `(x, y, w, h)`
/// with uniform [radius] via single-sourced [resolver] (`nv_box_shape_contains_point`).
bool nvContinuousRRectContainsPoint(
  NvBoxShapeResolver resolver,
  double x,
  double y,
  double w,
  double h,
  double radius,
  double px,
  double py, {
  Uint8List? scratch,
}) {
  if (!x.isFinite || !y.isFinite || !w.isFinite || !h.isFinite || !px.isFinite || !py.isFinite || w <= 0.0 || h <= 0.0) {
    return false;
  }
  if (px < x || px > x + w || py < y || py > y + h) return false;
  final r = _clampContinuousRadius(w, h, radius);
  if (r <= 0.0) return true;
  final bytes = encodeBoxShapeContinuousRRect(r, scratch);
  return resolver.containsPoint(bytes, px - x, py - y, w, h);
}

/// Encodes a closed `BoxShape::Path` (`TAG_PATH = 7` for evenodd, `TAG_PATH_NONZERO = 8` for
/// nonzero) from logical-pixel `(x, y)` vertices (`MoveTo`, `LineTo`..., `Close`).
Uint8List encodeBoxShapePathPoints(List<(double, double)> points, {bool nonZero = true}) {
  if (points.isEmpty) return Uint8List(4);
  final cmdCount = points.length + 1;
  final out = Uint8List((2 + points.length * 5 + 1) * 4);
  final d = ByteData.sublistView(out)
    ..setUint32(0, nonZero ? nvBoxShapeTagPathNonZero : 7, Endian.little)
    ..setUint32(4, cmdCount, Endian.little);
  var w = 2;
  for (var i = 0; i < points.length; i++) {
    d
      ..setUint32(w * 4, i == 0 ? 0 : 1, Endian.little) // CMD_MOVE_TO / CMD_LINE_TO
      ..setFloat32((w + 2) * 4, points[i].$1, Endian.little) // x.px
      ..setFloat32((w + 4) * 4, points[i].$2, Endian.little); // y.px
    w += 5;
  }
  d.setUint32(w * 4, 4, Endian.little); // CMD_CLOSE
  return out;
}
