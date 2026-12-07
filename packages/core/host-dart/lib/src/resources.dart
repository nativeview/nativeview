/// Zero-copy decoders, encoders, and CSS geometry helpers for core flat resources
/// (`nv.res.box_shadows`, `nv.res.background_fill`), bit-identical to `nativeview_tables`.
library;

import 'dart:math' as math;
import 'dart:typed_data';

export 'font_variations.dart';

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

enum NvColorSpace { srgb, displayP3, rec2020, linearSrgb, linearDisplayP3 }

enum NvBackgroundFillKind { solid, linear, radial, wideSolid }

/// Zero-copy view over a validated `nv.res.background_fill` payload.
final class NvBackgroundFillView {
  const NvBackgroundFillView._({
    required this.kind,
    this.solidColor = 0,
    this.wideSpace = NvColorSpace.srgb,
    this.wideR = 0.0,
    this.wideG = 0.0,
    this.wideB = 0.0,
    this.wideA = 0.0,
    this.angleDeg = 180.0,
    this.centerX = 0.5,
    this.centerY = 0.5,
    this.radius = 1.0,
    this.stops = const NvGradientStopsView._(null, 0, 0),
  });

  final NvBackgroundFillKind kind;
  final int solidColor;
  final NvColorSpace wideSpace;
  final double wideR, wideG, wideB, wideA;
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
      case 3:
        if (bytes.length != 24) return null;
        final spaceId = d.getUint32(4, Endian.little);
        if (spaceId >= NvColorSpace.values.length) return null;
        const negZero = 0x80000000;
        for (var off = 8; off < 24; off += 4) {
          if (d.getUint32(off, Endian.little) == negZero) return null;
        }
        final r = d.getFloat32(8, Endian.little), g = d.getFloat32(12, Endian.little);
        final b = d.getFloat32(16, Endian.little), a = d.getFloat32(20, Endian.little);
        if (!r.isFinite || !g.isFinite || !b.isFinite || !a.isFinite || a < 0.0 || a > 1.0) return null;
        return NvBackgroundFillView._(
          kind: NvBackgroundFillKind.wideSolid,
          wideSpace: NvColorSpace.values[spaceId],
          wideR: r,
          wideG: g,
          wideB: b,
          wideA: a,
        );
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

/// Encodes a wide-gamut / HDR solid fill (`tag = 3`, 6 words matching `BackgroundFillRes`).
Uint8List encodeWideSolidBackgroundFill(NvColorSpace space, double r, double g, double b, double a) {
  double c(double v) => v == 0.0 ? 0.0 : v;
  final out = Uint8List(24);
  ByteData.sublistView(out)
    ..setUint32(0, 3, Endian.little)
    ..setUint32(4, space.index, Endian.little)
    ..setFloat32(8, c(r), Endian.little)
    ..setFloat32(12, c(g), Endian.little)
    ..setFloat32(16, c(b), Endian.little)
    ..setFloat32(20, c(a), Endian.little);
  return out;
}

double _linToSrgb(double x) {
  final s = x < 0.0 ? -1.0 : 1.0;
  final a = x.abs();
  return s * (a <= 0.0031308 ? 12.92 * a : 1.055 * math.pow(a, 1.0 / 2.4) - 0.055);
}

double _rec2020ToLin(double x) {
  const alpha = 1.09929682680944;
  const beta = 0.018053968510807;
  final s = x < 0.0 ? -1.0 : 1.0;
  final a = x.abs();
  return s * (a < 4.5 * beta ? a / 4.5 : math.pow((a + alpha - 1.0) / alpha, 1.0 / 0.45));
}

/// Converts a wide-solid fill into `(r, g, b, a, isDisplayP3)` channels for extended-sRGB or
/// Display P3 host color APIs (e.g. Flutter `Color.from`).
({double r, double g, double b, double a, bool isDisplayP3}) wideSolidToHostChannels(NvBackgroundFillView fill) {
  switch (fill.wideSpace) {
    case NvColorSpace.displayP3:
      return (r: fill.wideR, g: fill.wideG, b: fill.wideB, a: fill.wideA, isDisplayP3: true);
    case NvColorSpace.linearDisplayP3:
      return (r: _linToSrgb(fill.wideR), g: _linToSrgb(fill.wideG), b: _linToSrgb(fill.wideB), a: fill.wideA, isDisplayP3: true);
    case NvColorSpace.linearSrgb:
      return (r: _linToSrgb(fill.wideR), g: _linToSrgb(fill.wideG), b: _linToSrgb(fill.wideB), a: fill.wideA, isDisplayP3: false);
    case NvColorSpace.srgb:
      return (r: fill.wideR, g: fill.wideG, b: fill.wideB, a: fill.wideA, isDisplayP3: false);
    case NvColorSpace.rec2020:
      final lr = _rec2020ToLin(fill.wideR);
      final lg = _rec2020ToLin(fill.wideG);
      final lb = _rec2020ToLin(fill.wideB);
      // CSS Color 4 D65 matrices: linear Rec.2020 -> XYZ -> linear sRGB -> extended sRGB.
      final x = 0.6369580483012914 * lr + 0.14461690358620832 * lg + 0.1688809751641721 * lb;
      final y = 0.2627002120112671 * lr + 0.6779980715188708 * lg + 0.05930171646986196 * lb;
      final z = 0.028072693049087428 * lg + 1.060985057710791 * lb;
      final sr = 3.2409699419045213 * x - 1.5373831775700935 * y - 0.4986107602930033 * z;
      final sg = -0.9692436362808798 * x + 1.8759675015077206 * y + 0.04155505740717561 * z;
      final sb = 0.05563007969699361 * x - 0.20397695888897657 * y + 1.0569715142428786 * z;
      return (r: _linToSrgb(sr), g: _linToSrgb(sg), b: _linToSrgb(sb), a: fill.wideA, isDisplayP3: false);
  }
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

enum NvClipShapeKind { none, inset, circle, ellipse, polygon }

/// Zero-copy view over a validated `nv.res.clip_path` payload.
final class NvClipShapeView {
  const NvClipShapeView._({
    required this.kind,
    this.a = 0.0,
    this.b = 0.0,
    this.c = 0.0,
    this.d = 0.0,
    this.radius = 0.0,
    this.pointCount = 0,
    ByteData? data,
  }) : _data = data;

  final NvClipShapeKind kind;
  final double a, b, c, d, radius;
  final int pointCount;
  final ByteData? _data;

  bool get isActive => kind != NvClipShapeKind.none;
  double pointX(int i) => _data!.getFloat32(8 + i * 8, Endian.little);
  double pointY(int i) => _data!.getFloat32(12 + i * 8, Endian.little);

  static NvClipShapeView? tryDecode(Uint8List bytes) {
    if ((bytes.length & 3) != 0 || bytes.length < 4) return null;
    final d = ByteData.sublistView(bytes);
    switch (d.getUint32(0, Endian.little)) {
      case 0:
        return bytes.length == 4 ? const NvClipShapeView._(kind: NvClipShapeKind.none) : null;
      case 1:
        if (bytes.length != 24) return null;
        final t = d.getFloat32(4, Endian.little), r = d.getFloat32(8, Endian.little);
        final bot = d.getFloat32(12, Endian.little), l = d.getFloat32(16, Endian.little);
        final rad = d.getFloat32(20, Endian.little);
        if (!t.isFinite || !r.isFinite || !bot.isFinite || !l.isFinite || !rad.isFinite || rad < 0) return null;
        return NvClipShapeView._(kind: NvClipShapeKind.inset, a: t, b: r, c: bot, d: l, radius: rad);
      case 2:
        if (bytes.length != 16) return null;
        final cx = d.getFloat32(4, Endian.little), cy = d.getFloat32(8, Endian.little), rad = d.getFloat32(12, Endian.little);
        if (!cx.isFinite || !cy.isFinite || !rad.isFinite || rad < 0) return null;
        return NvClipShapeView._(kind: NvClipShapeKind.circle, a: cx, b: cy, c: rad);
      case 3:
        if (bytes.length != 20) return null;
        final cx = d.getFloat32(4, Endian.little), cy = d.getFloat32(8, Endian.little);
        final rx = d.getFloat32(12, Endian.little), ry = d.getFloat32(16, Endian.little);
        if (!cx.isFinite || !cy.isFinite || !rx.isFinite || !ry.isFinite || rx < 0 || ry < 0) return null;
        return NvClipShapeView._(kind: NvClipShapeKind.ellipse, a: cx, b: cy, c: rx, d: ry);
      case 4:
        if (bytes.length < 8) return null;
        final count = d.getUint32(4, Endian.little);
        if (count > _maxItems || bytes.length != (2 + count * 2) * 4) return null;
        for (var i = 0; i < count; i++) {
          if (!d.getFloat32(8 + i * 8, Endian.little).isFinite || !d.getFloat32(12 + i * 8, Endian.little).isFinite) {
            return null;
          }
        }
        return NvClipShapeView._(kind: NvClipShapeKind.polygon, pointCount: count, data: d);
      default:
        return null;
    }
  }

  /// Resolves CSS Shapes normalized circle radius against `hypot(w, h) / sqrt(2)`.
  static double resolveCircleRadiusPx(double radiusNorm, double w, double h) {
    if (!radiusNorm.isFinite || !w.isFinite || !h.isFinite || radiusNorm <= 0.0) return 0.0;
    final cw = math.max(0.0, w), ch = math.max(0.0, h);
    return radiusNorm * math.sqrt(cw * cw + ch * ch) * 0.7071067811865475;
  }

  /// Resolves `NvClipShapeKind.inset` inside `(w, h)`, or `null` when empty/non-inset.
  ({double x, double y, double w, double h, double radius})? resolveInsetRect(double w, double h) {
    if (kind != NvClipShapeKind.inset || !w.isFinite || !h.isFinite || w <= 0.0 || h <= 0.0) return null;
    final iw = w - d - b, ih = h - a - c;
    if (!iw.isFinite || !ih.isFinite || iw <= 0.0 || ih <= 0.0) return null;
    final cr = radius.isFinite && radius > 0.0 ? math.min(radius, math.min(iw * 0.5, ih * 0.5)) : 0.0;
    return (x: d, y: a, w: iw, h: ih, radius: cr);
  }

  /// Point-in-shape test matching `nativeview_tables::ClipShape::contains_point` (EvenOdd polygon).
  bool containsPoint(double x, double y, double w, double h) {
    if (!x.isFinite || !y.isFinite || !w.isFinite || !h.isFinite || w <= 0.0 || h <= 0.0) return false;
    switch (kind) {
      case NvClipShapeKind.none:
        return true;
      case NvClipShapeKind.inset:
        final ir = resolveInsetRect(w, h);
        return ir != null && nvRRectContainsPoint(x, y, ir.x, ir.y, ir.x + ir.w, ir.y + ir.h, ir.radius);
      case NvClipShapeKind.circle:
        final r = resolveCircleRadiusPx(c, w, h);
        if (r <= 0.0) return false;
        final dx = x - a * w, dy = y - b * h;
        return dx * dx + dy * dy <= r * r;
      case NvClipShapeKind.ellipse:
        final rx = c * w, ry = d * h;
        if (rx <= 0.0 || ry <= 0.0) return false;
        final nx = (x - a * w) / rx, ny = (y - b * h) / ry;
        return nx * nx + ny * ny <= 1.0;
      case NvClipShapeKind.polygon:
        if (pointCount < 3) return false;
        var inside = false;
        for (var i = 0, j = pointCount - 1; i < pointCount; j = i++) {
          final xi = pointX(i) * w, yi = pointY(i) * h;
          final xj = pointX(j) * w, yj = pointY(j) * h;
          if (((yi > y) != (yj > y)) && (x < xi + (y - yi) * (xj - xi) / (yj - yi))) inside = !inside;
        }
        return inside;
    }
  }
}

/// Point-in-rounded-rect test matching `nativeview_tables::rrect_contains_point`.
bool nvRRectContainsPoint(double px, double py, double x0, double y0, double x1, double y1, double radius) {
  if (!px.isFinite || !py.isFinite || x1 <= x0 || y1 <= y0) return false;
  if (px < x0 || px > x1 || py < y0 || py > y1) return false;
  if (!radius.isFinite || radius <= 0.0) return true;
  final r = math.min(radius, math.min((x1 - x0) * 0.5, (y1 - y0) * 0.5));
  final dx = px < x0 + r ? (x0 + r) - px : (px > x1 - r ? px - (x1 - r) : 0.0);
  final dy = py < y0 + r ? (y0 + r) - py : (py > y1 - r ? py - (y1 - r) : 0.0);
  return dx * dx + dy * dy <= r * r;
}

/// Convenience alias matching cross-host naming (`clip_shape_contains_point`).
bool nvClipShapeContainsPoint(NvClipShapeView shape, double x, double y, double w, double h) =>
    shape.containsPoint(x, y, w, h);

Uint8List encodeClipShapeInset(double top, double right, double bottom, double left, [double radius = 0.0]) {
  final out = Uint8List(24);
  ByteData.sublistView(out)
    ..setUint32(0, 1, Endian.little)
    ..setFloat32(4, top, Endian.little)
    ..setFloat32(8, right, Endian.little)
    ..setFloat32(12, bottom, Endian.little)
    ..setFloat32(16, left, Endian.little)
    ..setFloat32(20, radius, Endian.little);
  return out;
}

Uint8List encodeClipShapeCircle(double cx, double cy, double radius) {
  final out = Uint8List(16);
  ByteData.sublistView(out)
    ..setUint32(0, 2, Endian.little)
    ..setFloat32(4, cx, Endian.little)
    ..setFloat32(8, cy, Endian.little)
    ..setFloat32(12, radius, Endian.little);
  return out;
}

Uint8List encodeClipShapeEllipse(double cx, double cy, double rx, double ry) {
  final out = Uint8List(20);
  ByteData.sublistView(out)
    ..setUint32(0, 3, Endian.little)
    ..setFloat32(4, cx, Endian.little)
    ..setFloat32(8, cy, Endian.little)
    ..setFloat32(12, rx, Endian.little)
    ..setFloat32(16, ry, Endian.little);
  return out;
}

Uint8List encodeClipShapePolygon(List<(double, double)> points) {
  final out = Uint8List((2 + points.length * 2) * 4);
  final d = ByteData.sublistView(out)
    ..setUint32(0, 4, Endian.little)
    ..setUint32(4, points.length, Endian.little);
  for (var i = 0; i < points.length; i++) {
    d
      ..setFloat32(8 + i * 8, points[i].$1, Endian.little)
      ..setFloat32(12 + i * 8, points[i].$2, Endian.little);
  }
  return out;
}

/// Single-axis scroll fading-edge extents `(startPx, endPx)`.
(double, double) nvComputeFadingEdgeExtents(double scrollOffset, double contentExtent, double viewportExtent, double length) {
  if (!scrollOffset.isFinite || !contentExtent.isFinite || !viewportExtent.isFinite || !length.isFinite ||
      viewportExtent <= 0.0 || length <= 0.0) {
    return (0.0, 0.0);
  }
  final maxScroll = contentExtent - viewportExtent;
  if (maxScroll <= 0.5) return (0.0, 0.0);
  final clamped = scrollOffset.clamp(0.0, maxScroll).toDouble();
  final cap = math.min(length, viewportExtent * 0.5);
  return (math.min(clamped, cap), math.min(maxScroll - clamped, cap));
}

/// Normalized 4-stop alpha mask `(positions, alphas)`, or `null` when inactive.
typedef NvFadingEdgeStops = ({List<double> positions, List<double> alphas});

NvFadingEdgeStops? nvFadingEdgeMaskStops(double startPx, double endPx, double viewportExtent) {
  if (!viewportExtent.isFinite || viewportExtent <= 0.0) return null;
  final s = startPx.isFinite && startPx > 0.0 ? (startPx / viewportExtent).clamp(0.0, 0.5).toDouble() : 0.0;
  final e = endPx.isFinite && endPx > 0.0 ? (endPx / viewportExtent).clamp(0.0, 0.5).toDouble() : 0.0;
  if (s <= 0.0 && e <= 0.0) return null;
  return (positions: <double>[0.0, s, 1.0 - e, 1.0], alphas: <double>[s > 0.0 ? 0.0 : 1.0, 1.0, 1.0, e > 0.0 ? 0.0 : 1.0]);
}

/// Resolves horizontal and vertical scroll fading-edge stop masks in one call.
({NvFadingEdgeStops? x, NvFadingEdgeStops? y}) nvResolveScrollFadingStops({
  required double scrollX,
  required double scrollY,
  required double contentW,
  required double contentH,
  required double viewportW,
  required double viewportH,
  required double fadingEdgeLength,
  required bool allowX,
  required bool allowY,
}) {
  if (!fadingEdgeLength.isFinite || fadingEdgeLength <= 0.0) return (x: null, y: null);
  NvFadingEdgeStops? sx, sy;
  if (allowX && viewportW > 0.0) {
    final (ls, rs) = nvComputeFadingEdgeExtents(scrollX, contentW, viewportW, fadingEdgeLength);
    sx = nvFadingEdgeMaskStops(ls, rs, viewportW);
  }
  if (allowY && viewportH > 0.0) {
    final (ts, bs) = nvComputeFadingEdgeExtents(scrollY, contentH, viewportH, fadingEdgeLength);
    sy = nvFadingEdgeMaskStops(ts, bs, viewportH);
  }
  return (x: sx, y: sy);
}

const double nvContinuousCornerExtension = 1.528665;
const double _maxClothoidRad = 27.0 * math.pi / 180.0;

/// Emits a closed clockwise G2 continuous rounded-rectangle contour (matching `nativeview_tables`).
void nvEmitContinuousRRect(
  double x,
  double y,
  double w,
  double h,
  double radius, {
  required void Function(double x, double y) moveTo,
  required void Function(double x, double y) lineTo,
  required void Function(double c1x, double c1y, double c2x, double c2y, double x, double y) cubicTo,
  required void Function() close,
}) {
  if (!x.isFinite || !y.isFinite || !w.isFinite || !h.isFinite || w <= 0.0 || h <= 0.0) return;
  final maxP = math.min(w * 0.5, h * 0.5);
  final r = radius.isFinite ? radius.clamp(0.0, maxP).toDouble() : 0.0;
  if (r <= 0.0) {
    moveTo(x, y); lineTo(x + w, y); lineTo(x + w, y + h); lineTo(x, y + h); close();
    return;
  }
  final s = ((maxP / r - 1.0) / (nvContinuousCornerExtension - 1.0)).clamp(0.0, 1.0).toDouble();
  final circular = s <= 1e-4;
  final double p, c1a, c1b, p1x, p1y, c2ax, c2ay, c2bx, c2by, p2x, p2y;
  if (circular) {
    final k = r * 0.5522848;
    p = r; c1a = r; c1b = r; p1x = r; p1y = 0.0;
    c2ax = r - k; c2ay = 0.0; c2bx = 0.0; c2by = r - k; p2x = 0.0; p2y = r;
  } else {
    final alpha = s * _maxClothoidRad;
    final sinA = math.sin(alpha), cosA = math.cos(alpha);
    final u1x = 1.0 - sinA, u1y = 1.0 - cosA;
    final d = math.tan(alpha * 0.5);
    final xb = u1x + d * cosA;
    final xa = xb + 1.5 * d * d / sinA;
    final delta = math.pi * 0.5 - 2.0 * alpha;
    final arcK = (4.0 / 3.0) * math.tan(delta * 0.25);
    p = (1.0 + (nvContinuousCornerExtension - 1.0) * s) * r;
    c1a = xa * r; c1b = xb * r; p1x = u1x * r; p1y = u1y * r;
    c2ax = (u1x - arcK * cosA) * r; c2ay = (u1y + arcK * sinA) * r;
    c2bx = c2ay; c2by = c2ax; p2x = p1y; p2y = p1x;
  }
  void corner(double ox, double oy, double ux, double uy, double vx, double vy) {
    if (circular) {
      cubicTo(ox + ux * c2ax + vx * c2ay, oy + uy * c2ax + vy * c2ay,
              ox + ux * c2bx + vx * c2by, oy + uy * c2bx + vy * c2by,
              ox + ux * p2x + vx * p2y, oy + uy * p2x + vy * p2y);
    } else {
      cubicTo(ox + ux * c1a, oy + uy * c1a, ox + ux * c1b, oy + uy * c1b,
              ox + ux * p1x + vx * p1y, oy + uy * p1x + vy * p1y);
      cubicTo(ox + ux * c2ax + vx * c2ay, oy + uy * c2ax + vy * c2ay,
              ox + ux * c2bx + vx * c2by, oy + uy * c2bx + vy * c2by,
              ox + ux * p2x + vx * p2y, oy + uy * p2x + vy * p2y);
      cubicTo(ox + vx * c1b, oy + vy * c1b, ox + vx * c1a, oy + vy * c1a, ox + vx * p, oy + vy * p);
    }
  }
  final l = x, t = y, ri = x + w, b = y + h;
  moveTo(l + p, t);
  lineTo(ri - p, t); corner(ri, t, -1.0, 0.0, 0.0, 1.0);
  lineTo(ri, b - p); corner(ri, b, 0.0, -1.0, -1.0, 0.0);
  lineTo(l + p, b); corner(l, b, 1.0, 0.0, 0.0, -1.0);
  lineTo(l, t + p); corner(l, t, 0.0, 1.0, 1.0, 0.0);
  close();
}
