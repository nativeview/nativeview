/// 4x4 projective 3D transform math (mirroring `nativeview_tables::transform::Mat4`) for Flutter
/// painting (`Canvas.transform` / `TransformLayer`) and hit-testing (`_deepestAt`).
library;

import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' show Offset, Rect;

import 'package:nativeview_host/nativeview_host.dart';

const double _eps = 1e-6;

double _fin(double v, double fallback) => v.isFinite ? v : fallback;

bool nvTransformHasPerspective(TableReader tf, int row) {
  final p = tf.f32(row, TransformTable.perspective);
  return p.isFinite && p > _eps;
}

bool nvTransformPreserve3D(TableReader tf, int row) =>
    tf.enumValue(row, TransformTable.transformStyle) == NvTransformStyle.preserve3d;

bool nvTransformBackfaceHidden(TableReader tf, int row) =>
    tf.enumValue(row, TransformTable.backfaceVisibility) == NvBackfaceVisibility.hidden;

double nvSafeSkewDeg(double deg) {
  if (!deg.isFinite || deg.abs() <= _eps) return 0.0;
  // Truncated IEEE-754 remainder matching Rust/C++/Java/Swift/JS `%` (Dart `%` is Euclidean).
  var r = deg - (deg / 180.0).truncateToDouble() * 180.0;
  if (r > 90.0) {
    r -= 180.0;
  } else if (r < -90.0) {
    r += 180.0;
  }
  final c = r.clamp(-89.9, 89.9).toDouble();
  return c.abs() <= _eps ? 0.0 : c;
}

double nvSafeSkewTan(double deg) {
  final c = nvSafeSkewDeg(deg);
  return c.abs() <= _eps ? 0.0 : math.tan(c * math.pi / 180.0);
}

bool nvTransformHasOps(TableReader tf, int row) {
  return _fin(tf.f32(row, TransformTable.translateX), 0.0).abs() > _eps ||
      _fin(tf.f32(row, TransformTable.translateY), 0.0).abs() > _eps ||
      _fin(tf.f32(row, TransformTable.translateZ), 0.0).abs() > _eps ||
      (_fin(tf.f32(row, TransformTable.scaleX), 1.0) - 1.0).abs() > _eps ||
      (_fin(tf.f32(row, TransformTable.scaleY), 1.0) - 1.0).abs() > _eps ||
      _fin(tf.f32(row, TransformTable.rotateDeg), 0.0).abs() > _eps ||
      _fin(tf.f32(row, TransformTable.rotateX), 0.0).abs() > _eps ||
      _fin(tf.f32(row, TransformTable.rotateY), 0.0).abs() > _eps ||
      nvSafeSkewDeg(tf.f32(row, TransformTable.skewX)).abs() > _eps ||
      nvSafeSkewDeg(tf.f32(row, TransformTable.skewY)).abs() > _eps;
}

bool nvTransformHas3D(TableReader tf, int row) {
  return _fin(tf.f32(row, TransformTable.rotateX), 0.0).abs() > _eps ||
      _fin(tf.f32(row, TransformTable.rotateY), 0.0).abs() > _eps ||
      _fin(tf.f32(row, TransformTable.translateZ), 0.0).abs() > _eps ||
      nvTransformHasPerspective(tf, row) ||
      nvTransformPreserve3D(tf, row) ||
      nvTransformBackfaceHidden(tf, row);
}

Float64List nvMat4Identity() => Float64List.fromList(<double>[
      1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1,
    ]);

Float64List nvMat4Translation(double tx, double ty, [double tz = 0.0]) => Float64List.fromList(<double>[
      1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, tx, ty, tz, 1,
    ]);

Float64List nvMat4Scale(double sx, double sy, [double sz = 1.0]) => Float64List.fromList(<double>[
      sx, 0, 0, 0, 0, sy, 0, 0, 0, 0, sz, 0, 0, 0, 0, 1,
    ]);

Float64List nvMat4RotateX(double deg) {
  final r = deg * math.pi / 180.0, s = math.sin(r), c = math.cos(r);
  return Float64List.fromList(<double>[1, 0, 0, 0, 0, c, s, 0, 0, -s, c, 0, 0, 0, 0, 1]);
}

Float64List nvMat4RotateY(double deg) {
  final r = deg * math.pi / 180.0, s = math.sin(r), c = math.cos(r);
  return Float64List.fromList(<double>[c, 0, -s, 0, 0, 1, 0, 0, s, 0, c, 0, 0, 0, 0, 1]);
}

Float64List nvMat4RotateZ(double deg) {
  final r = deg * math.pi / 180.0, s = math.sin(r), c = math.cos(r);
  return Float64List.fromList(<double>[c, s, 0, 0, -s, c, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]);
}

Float64List nvMat4SkewX(double deg) {
  final t = nvSafeSkewTan(deg);
  return Float64List.fromList(<double>[1, 0, 0, 0, t, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]);
}

Float64List nvMat4SkewY(double deg) {
  final t = nvSafeSkewTan(deg);
  return Float64List.fromList(<double>[1, t, 0, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1]);
}

Float64List nvMat4Perspective(double d) {
  final m = nvMat4Identity();
  if (d.isFinite && d > _eps) m[11] = -1.0 / d;
  return m;
}

Float64List nvMat4Mul(Float64List a, Float64List b) {
  final out = Float64List(16);
  for (var col = 0; col < 4; col++) {
    final b0 = b[col * 4], b1 = b[col * 4 + 1], b2 = b[col * 4 + 2], b3 = b[col * 4 + 3];
    out[col * 4] = a[0] * b0 + a[4] * b1 + a[8] * b2 + a[12] * b3;
    out[col * 4 + 1] = a[1] * b0 + a[5] * b1 + a[9] * b2 + a[13] * b3;
    out[col * 4 + 2] = a[2] * b0 + a[6] * b1 + a[10] * b2 + a[14] * b3;
    out[col * 4 + 3] = a[3] * b0 + a[7] * b1 + a[11] * b2 + a[15] * b3;
  }
  return out;
}

Float64List nvMat4FlattenZ(Float64List m) {
  final out = Float64List.fromList(m);
  out[8] = out[9] = out[10] = out[11] = 0.0;
  return out;
}

Float64List nvMat4FlattenZPrefix() => Float64List.fromList(<double>[
      1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1,
    ]);

/// Computes this node's own 4x4 projective surface matrix for [rect].
Float64List nvSurfaceTransformMatrix3D(TableReader tf, int row, Rect rect) {
  if (!nvTransformHasOps(tf, row)) return nvMat4Identity();
  final tx = _fin(tf.f32(row, TransformTable.translateX), 0.0);
  final ty = _fin(tf.f32(row, TransformTable.translateY), 0.0);
  final tz = _fin(tf.f32(row, TransformTable.translateZ), 0.0);
  final sx = _fin(tf.f32(row, TransformTable.scaleX), 1.0);
  final sy = _fin(tf.f32(row, TransformTable.scaleY), 1.0);
  final rz = _fin(tf.f32(row, TransformTable.rotateDeg), 0.0);
  final rxDeg = _fin(tf.f32(row, TransformTable.rotateX), 0.0);
  final ryDeg = _fin(tf.f32(row, TransformTable.rotateY), 0.0);
  final kxDeg = nvSafeSkewDeg(tf.f32(row, TransformTable.skewX));
  final kyDeg = nvSafeSkewDeg(tf.f32(row, TransformTable.skewY));
  final ox = _fin(tf.f32(row, TransformTable.originX), 0.5).clamp(0.0, 1.0).toDouble();
  final oy = _fin(tf.f32(row, TransformTable.originY), 0.5).clamp(0.0, 1.0).toDouble();
  final w = math.max(0.0, _fin(rect.width, 0.0)), h = math.max(0.0, _fin(rect.height, 0.0));
  final oxPx = _fin(rect.left, 0.0) + ox * w, oyPx = _fin(rect.top, 0.0) + oy * h;

  var m = nvMat4Translation(oxPx, oyPx);
  if (nvTransformHasPerspective(tf, row)) {
    m = nvMat4Mul(m, nvMat4Perspective(tf.f32(row, TransformTable.perspective)));
  }
  if (tx.abs() > _eps || ty.abs() > _eps || tz.abs() > _eps) m = nvMat4Mul(m, nvMat4Translation(tx, ty, tz));
  if ((sx - 1.0).abs() > _eps || (sy - 1.0).abs() > _eps) m = nvMat4Mul(m, nvMat4Scale(sx, sy));
  if (rz.abs() > _eps) m = nvMat4Mul(m, nvMat4RotateZ(rz));
  if (rxDeg.abs() > _eps) m = nvMat4Mul(m, nvMat4RotateX(rxDeg));
  if (ryDeg.abs() > _eps) m = nvMat4Mul(m, nvMat4RotateY(ryDeg));
  if (kxDeg.abs() > _eps) m = nvMat4Mul(m, nvMat4SkewX(kxDeg));
  if (kyDeg.abs() > _eps) m = nvMat4Mul(m, nvMat4SkewY(kyDeg));
  return nvMat4Mul(m, nvMat4Translation(-oxPx, -oyPx));
}

/// Child-only stage perspective matrix when `hasPerspective && !hasTransformOps`.
Float64List? nvChildPerspectiveMatrix(TableReader tf, int row, Rect rect) {
  if (!nvTransformHasPerspective(tf, row) || nvTransformHasOps(tf, row)) return null;
  final pox = _fin(tf.f32(row, TransformTable.perspectiveOriginX), 0.5).clamp(0.0, 1.0).toDouble();
  final poy = _fin(tf.f32(row, TransformTable.perspectiveOriginY), 0.5).clamp(0.0, 1.0).toDouble();
  final cx = _fin(rect.left, 0.0) + pox * math.max(0.0, _fin(rect.width, 0.0));
  final cy = _fin(rect.top, 0.0) + poy * math.max(0.0, _fin(rect.height, 0.0));
  final d = tf.f32(row, TransformTable.perspective);
  return nvMat4Mul(nvMat4Mul(nvMat4Translation(cx, cy), nvMat4Perspective(d)), nvMat4Translation(-cx, -cy));
}

/// CSS Transforms Level 2 backface check on column-major 4x4 matrix [m].
bool nvMat4IsBackface(Float64List m, double cx, double cy) {
  final wCenter = m[3] * cx + m[7] * cy + m[15];
  if (!wCenter.isFinite || wCenter <= _eps) return true;
  final h00 = m[0], h01 = m[4], h02 = m[12];
  final h10 = m[1], h11 = m[5], h12 = m[13];
  final h20 = m[3], h21 = m[7], h22 = m[15];
  final c22 = h00 * (h11 * h22 - h12 * h21) - h01 * (h10 * h22 - h12 * h20) + h02 * (h10 * h21 - h11 * h20);
  final s0 = m[0] * m[5] - m[1] * m[4], s1 = m[0] * m[6] - m[2] * m[4], s2 = m[0] * m[7] - m[3] * m[4];
  final s3 = m[1] * m[6] - m[2] * m[5], s4 = m[1] * m[7] - m[3] * m[5], s5 = m[2] * m[7] - m[3] * m[6];
  final c5 = m[10] * m[15] - m[11] * m[14], c4 = m[9] * m[15] - m[11] * m[13], c3 = m[9] * m[14] - m[10] * m[13];
  final c2 = m[8] * m[15] - m[11] * m[12], c1 = m[8] * m[14] - m[10] * m[12], c0 = m[8] * m[13] - m[9] * m[12];
  final det = s0 * c5 - s1 * c4 + s2 * c3 + s3 * c2 - s4 * c1 + s5 * c0;
  if (!det.isFinite || det.abs() < 1e-10) return !c22.isFinite || c22 <= _eps;
  final inv22 = c22 / det;
  return !inv22.isFinite || inv22 <= _eps;
}

/// Exact 3x3 projective homography unprojection for hit-testing (`z = 0` plane).
Offset? nvMat4Unproject2D(Float64List m, Offset p) {
  final h00 = m[0], h01 = m[4], h02 = m[12];
  final h10 = m[1], h11 = m[5], h12 = m[13];
  final h20 = m[3], h21 = m[7], h22 = m[15];
  final c00 = h11 * h22 - h12 * h21, c01 = -(h01 * h22 - h02 * h21), c02 = h01 * h12 - h02 * h11;
  final c10 = -(h10 * h22 - h12 * h20), c11 = h00 * h22 - h02 * h20, c12 = -(h00 * h12 - h02 * h10);
  final c20 = h10 * h21 - h11 * h20, c21 = -(h00 * h21 - h01 * h20), c22 = h00 * h11 - h01 * h10;
  final det = h00 * c00 + h01 * c10 + h02 * c20;
  if (!det.isFinite || det.abs() < 1e-10) return null;
  final rw = c20 * p.dx + c21 * p.dy + c22;
  if (!rw.isFinite || rw.abs() < 1e-10) return null;
  final lx = (c00 * p.dx + c01 * p.dy + c02) / rw;
  final ly = (c10 * p.dx + c11 * p.dy + c12) / rw;
  final wFwd = h20 * lx + h21 * ly + h22;
  if (!lx.isFinite || !ly.isFinite || !wFwd.isFinite || wFwd <= _eps) return null;
  return Offset(lx, ly);
}
