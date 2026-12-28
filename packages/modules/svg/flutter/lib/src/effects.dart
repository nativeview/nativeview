/// Gradient shader builders, stroke dash extraction, and isolated layer compositing
/// helpers for [NvSvgPicturePainter] on `dart:ui`.
library;

import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/painting.dart';
import 'package:nativeview_flutter/web.dart' show nvColor;
import 'package:nativeview_svg_dart/nativeview_svg_dart.dart';

/// Resolved gradient paint: either a native `dart:ui` [ui.Shader] or a degenerate
/// SVG solid fallback color (last stop color when endpoints/radii collapse).
final class SvgResolvedGradient {
  const SvgResolvedGradient.shader(this.shader) : fallbackRgba = 0;
  const SvgResolvedGradient.solid(this.fallbackRgba) : shader = null;

  final ui.Shader? shader;
  final int fallbackRgba;
}

/// Reusable accumulator for one pending linear or radial gradient slot.
final class SvgGradientBuilder {
  bool active = false;
  bool isRadial = false;
  int spread = nvSvgSpreadPad;
  double x1 = 0.0, y1 = 0.0, x2 = 0.0, y2 = 0.0;
  double cx = 0.0, cy = 0.0, r = 0.0, fx = 0.0, fy = 0.0, fr = 0.0;
  double a = 1.0, b = 0.0, c = 0.0, d = 1.0, e = 0.0, f = 0.0;
  final List<Color> colors = <Color>[];
  final List<double> stops = <double>[];
  int lastRgba = 0;

  void reset() {
    active = false;
    colors.clear();
    stops.clear();
    lastRgba = 0;
  }

  void beginLinear(
    int spread,
    double x1,
    double y1,
    double x2,
    double y2,
    double a,
    double b,
    double c,
    double d,
    double e,
    double f,
  ) {
    active = true;
    isRadial = false;
    this.spread = spread;
    this.x1 = x1;
    this.y1 = y1;
    this.x2 = x2;
    this.y2 = y2;
    this.a = a;
    this.b = b;
    this.c = c;
    this.d = d;
    this.e = e;
    this.f = f;
    colors.clear();
    stops.clear();
    lastRgba = 0;
  }

  void beginRadial(
    int spread,
    double cx,
    double cy,
    double r,
    double fx,
    double fy,
    double fr,
    double a,
    double b,
    double c,
    double d,
    double e,
    double f,
  ) {
    active = true;
    isRadial = true;
    this.spread = spread;
    this.cx = cx;
    this.cy = cy;
    this.r = r;
    this.fx = fx;
    this.fy = fy;
    this.fr = fr;
    this.a = a;
    this.b = b;
    this.c = c;
    this.d = d;
    this.e = e;
    this.f = f;
    colors.clear();
    stops.clear();
    lastRgba = 0;
  }

  void addStop(double offset, int rgba) {
    if (!active || stops.length >= nvSvgMaxGradientStops) return;
    var clamped = offset.clamp(0.0, 1.0);
    if (stops.isNotEmpty && clamped < stops.last) {
      clamped = stops.last;
    }
    colors.add(nvColor(rgba));
    stops.add(clamped);
    lastRgba = rgba;
  }

  SvgResolvedGradient? resolve() {
    if (!active || stops.length < 2) return null;
    final det = a * d - b * c;
    if (!det.isFinite || det.abs() <= 1e-12) return null;
    final tileMode = _tileMode(spread);
    final stopColors = List<Color>.of(colors, growable: false);
    final stopOffsets = List<double>.of(stops, growable: false);
    if (!isRadial) {
      final dx = x2 - x1;
      final dy = y2 - y1;
      if (math.sqrt(dx * dx + dy * dy) <= 1e-6) {
        return SvgResolvedGradient.solid(lastRgba);
      }
      return SvgResolvedGradient.shader(
        ui.Gradient.linear(
          Offset(x1, y1),
          Offset(x2, y2),
          stopColors,
          stopOffsets,
          tileMode,
          _affineMatrix4(a, b, c, d, e, f),
        ),
      );
    }

    if (r <= 1e-6 && fr <= 1e-6) {
      return SvgResolvedGradient.solid(lastRgba);
    }
    final concentric = (fx - cx).abs() <= 1e-6 && (fy - cy).abs() <= 1e-6;
    if (concentric && fr <= 1e-6) {
      return SvgResolvedGradient.shader(
        ui.Gradient.radial(
          Offset(cx, cy),
          r,
          stopColors,
          stopOffsets,
          tileMode,
          _affineMatrix4(a, b, c, d, e, f),
        ),
      );
    }
    if (concentric && (fr - r).abs() <= 1e-6) {
      return SvgResolvedGradient.solid(lastRgba);
    }

    // `dart:ui` asserts `center != Offset.zero || focal != Offset.zero` on two-point conical
    // gradients. Shift both points by (+1, 0) and pre-compose T(-1, 0) into the local matrix
    // so origin-centered focal gradients (common with SVG `gradientTransform`) stay exact.
    var rcx = cx;
    var rcy = cy;
    var rfx = fx;
    var rfy = fy;
    var te = e;
    var tf = f;
    if (rcx == 0.0 && rcy == 0.0 && rfx == 0.0 && rfy == 0.0) {
      rcx = 1.0;
      rfx = 1.0;
      te = e - a;
      tf = f - b;
    }
    return SvgResolvedGradient.shader(
      ui.Gradient.radial(
        Offset(rcx, rcy),
        r,
        stopColors,
        stopOffsets,
        tileMode,
        _affineMatrix4(a, b, c, d, te, tf),
        Offset(rfx, rfy),
        fr,
      ),
    );
  }
}

TileMode _tileMode(int spread) => switch (spread) {
      nvSvgSpreadReflect => TileMode.mirror,
      nvSvgSpreadRepeat => TileMode.repeated,
      _ => TileMode.clamp,
    };

/// Column-major 4x4 matrix matching SVG `matrix(a b c d e f)`:
/// `x' = a*x + c*y + e`, `y' = b*x + d*y + f`. Returns `null` for identity.
Float64List? _affineMatrix4(double a, double b, double c, double d, double e, double f) {
  if (a == 1.0 && b == 0.0 && c == 0.0 && d == 1.0 && e == 0.0 && f == 0.0) {
    return null;
  }
  return Float64List.fromList(<double>[
    a, b, 0.0, 0.0,
    c, d, 0.0, 0.0,
    0.0, 0.0, 1.0, 0.0,
    e, f, 0.0, 1.0,
  ]);
}

/// Extracts dashed subpaths from [source] matching SVG `stroke-dasharray` and
/// `stroke-dashoffset` across all contours, bounded against pathological intervals.
Path svgDashPath(
  Path source,
  List<double> intervals,
  double offset, {
  StrokeCap cap = StrokeCap.round,
}) {
  if (intervals.isEmpty) return source;
  var total = 0.0;
  for (var i = 0; i < intervals.length; i++) {
    total += intervals[i];
  }
  if (!total.isFinite || total <= 1e-6) return source;

  // Dart `%` is Euclidean remainder, wrapping negative offsets cleanly into `[0, total)`.
  var phase = offset % total;
  if (!phase.isFinite || phase < 0.0 || phase >= total) {
    phase = 0.0;
  }

  var startIdx = 0;
  var startRemaining = intervals[0];
  var rem = phase;
  for (var i = 0; i < intervals.length; i++) {
    final seg = intervals[i];
    if (rem < seg) {
      startIdx = i;
      startRemaining = seg - rem;
      break;
    }
    rem -= seg;
  }

  final dashed = Path();
  const maxStepsPerContour = 65536;
  for (final ui.PathMetric metric in source.computeMetrics()) {
    final length = metric.length;
    if (!length.isFinite || length <= 0.0) continue;
    if (length / total > 16384.0) return source;

    var distance = 0.0;
    var idx = startIdx;
    var segLen = startRemaining;
    var steps = 0;
    while (distance < length && steps < maxStepsPerContour) {
      steps++;
      final draw = (idx & 1) == 0;
      if (segLen <= 0.0) {
        if (draw && cap != StrokeCap.butt) {
          final pos = metric.getTangentForOffset(distance)?.position;
          if (pos != null) {
            dashed
              ..moveTo(pos.dx, pos.dy)
              ..lineTo(pos.dx, pos.dy);
          }
        }
      } else {
        final next = distance + segLen;
        final end = next < length ? next : length;
        if (draw && end > distance) {
          dashed.addPath(metric.extractPath(distance, end), Offset.zero);
        }
        distance = end;
      }
      idx++;
      if (idx == intervals.length) idx = 0;
      segLen = intervals[idx];
    }
  }
  return dashed;
}

/// Alpha-modulating [Color] for `Canvas.saveLayer` opacity.
Color svgOpacityColor(double opacity) =>
    Color.fromARGB((opacity.clamp(0.0, 1.0) * 255.0).round().clamp(0, 255), 0xFF, 0xFF, 0xFF);

/// Canonical maximum morphology / spread radius in `viewBox` units (matches Rust `MAX_SVG_MORPHOLOGY_RADIUS`).
const double _nvSvgMaxMorphologyRadius = 128.0;

/// Builds a bounded morphology [ui.ImageFilter] (`morphOp == 1` dilates, `0` erodes), or `null`.
ui.ImageFilter? svgMorphologyFilter(int morphOp, double rx, double ry) {
  final crx = rx.isFinite ? rx.clamp(0.0, _nvSvgMaxMorphologyRadius) : 0.0;
  final cry = ry.isFinite ? ry.clamp(0.0, _nvSvgMaxMorphologyRadius) : 0.0;
  if (crx <= 0.0 && cry <= 0.0) return null;
  return morphOp == 1
      ? ui.ImageFilter.dilate(radiusX: crx, radiusY: cry)
      : ui.ImageFilter.erode(radiusX: crx, radiusY: cry);
}

/// Active drop-shadow layer recorded into a nested [ui.PictureRecorder].
final class SvgShadowLayer {
  SvgShadowLayer({
    required this.recorder,
    required this.canvas,
    required this.opacity,
    required this.blurSigma,
    required this.shadowDx,
    required this.shadowDy,
    required this.shadowSigma,
    required this.shadowColor,
    this.morphOp = 0,
    this.morphRx = 0.0,
    this.morphRy = 0.0,
    this.shadowSpread = 0.0,
  });

  final ui.PictureRecorder recorder;
  final Canvas canvas;
  final double opacity;
  final double blurSigma;
  final double shadowDx;
  final double shadowDy;
  final double shadowSigma;
  final int shadowColor;
  final int morphOp;
  final double morphRx;
  final double morphRy;
  final double shadowSpread;
}

/// Finishes [layer]'s recording, composites its offset tinted/blurred drop shadow behind
/// the (optionally blurred/morphed) foreground onto [parent] under [layer.opacity], and always
/// disposes the recorded [ui.Picture].
void compositeSvgShadowLayer(Canvas parent, SvgShadowLayer layer, {required bool draw}) {
  final ui.Picture picture = layer.recorder.endRecording();
  try {
    final opacity = layer.opacity.clamp(0.0, 1.0);
    if (!draw || opacity <= 0.0) return;
    final hasOpacity = opacity < 1.0;
    if (hasOpacity) {
      parent.saveLayer(null, Paint()..color = svgOpacityColor(opacity));
    }
    try {
      // Canonical filter order (matches Skia): fg morphology -> fg blur -> tint -> signed shadow spread -> shadow blur -> composite -> opacity.
      final blurSigma = layer.blurSigma.isFinite ? layer.blurSigma.clamp(0.0, nvSvgMaxFilterSigma) : 0.0;
      final shadowSigma = layer.shadowSigma.isFinite ? layer.shadowSigma.clamp(0.0, nvSvgMaxFilterSigma) : 0.0;
      final morphFilter = svgMorphologyFilter(layer.morphOp, layer.morphRx, layer.morphRy);
      final spread = layer.shadowSpread.isFinite
          ? layer.shadowSpread.clamp(-_nvSvgMaxMorphologyRadius, _nvSvgMaxMorphologyRadius)
          : 0.0;
      final spreadFilter = spread > 0.0
          ? ui.ImageFilter.dilate(radiusX: spread, radiusY: spread)
          : (spread < 0.0 ? ui.ImageFilter.erode(radiusX: -spread, radiusY: -spread) : null);

      ui.ImageFilter? fgFilter = morphFilter;
      if (blurSigma > 0.0) {
        final blurF = ui.ImageFilter.blur(sigmaX: blurSigma, sigmaY: blurSigma, tileMode: TileMode.decal);
        fgFilter = fgFilter != null ? ui.ImageFilter.compose(outer: blurF, inner: fgFilter) : blurF;
      }

      // Apply fg morphology + fg blur BEFORE tint and nonlinear shadow spread, then shadow blur.
      ui.ImageFilter shadowFilter = ColorFilter.mode(nvColor(layer.shadowColor), BlendMode.srcIn);
      if (fgFilter != null) shadowFilter = ui.ImageFilter.compose(outer: shadowFilter, inner: fgFilter);
      if (spreadFilter != null) shadowFilter = ui.ImageFilter.compose(outer: spreadFilter, inner: shadowFilter);
      if (shadowSigma > 0.0) {
        shadowFilter = ui.ImageFilter.compose(
          outer: ui.ImageFilter.blur(sigmaX: shadowSigma, sigmaY: shadowSigma, tileMode: TileMode.decal),
          inner: shadowFilter,
        );
      }

      parent.save();
      parent.translate(layer.shadowDx, layer.shadowDy);
      parent.saveLayer(null, Paint()..imageFilter = shadowFilter);
      parent.drawPicture(picture);
      parent.restore();
      parent.restore();

      if (fgFilter != null) {
        parent.saveLayer(null, Paint()..imageFilter = fgFilter);
        parent.drawPicture(picture);
        parent.restore();
      } else {
        parent.drawPicture(picture);
      }
    } finally {
      if (hasOpacity) {
        parent.restore();
      }
    }
  } finally {
    picture.dispose();
  }
}
