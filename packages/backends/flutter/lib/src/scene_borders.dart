/// Per-side borders (`BoxBorders`), `BorderStyle` (`solid`/`dashed`/`dotted`/`double`/`none`),
/// and decoupled focus rings (`ring*`, `ring-offset-*`, `ring-inset`) for the Flutter backend.
library;

import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' show Canvas, Offset, Paint, PaintingStyle, Path, Rect, RRect, Radius, StrokeCap, StrokeJoin;

import 'package:nativeview_host/nativeview_host.dart';

import 'scene_effects.dart';
import 'scene_style.dart';
import 'scene_tree.dart';

/// Resolves [VisualTable.boxBorders] + scalar border fields for node [index] at visual row [row].
NvResolvedBoxBorders nvResolveBoxBorders(
  SceneReader scene,
  TableReader? layoutTable,
  NvSceneResources? resources,
  TableReader v,
  int row,
  int index,
) {
  final bw = v.f32(row, VisualTable.borderWidth);
  final bc = v.color(row, VisualTable.borderColor).packed;
  final bs = v.enumValue(row, VisualTable.borderStyle);
  NvBoxBordersView? bb;
  if (resources != null) {
    final id = v.resource(row, VisualTable.boxBorders);
    if (id != 0) {
      final bytes = resources.payload(id, expectedKind: VisualTable.boxBordersResourceKind);
      if (bytes != null) bb = NvBoxBordersView.tryDecode(bytes);
    }
  }
  var isRtl = false;
  if (bb != null && bb.logicalInline && layoutTable != null) {
    var cur = index;
    final cap = scene.nodeCapacity;
    for (var steps = 0; steps < cap; steps++) {
      final lr = scene.rowOf(layoutTable, cur);
      if (lr >= 0) {
        final d = layoutTable.enumValue(lr, LayoutTable.direction);
        if (d == NvDirection.rtl) { isRtl = true; break; }
        if (d == NvDirection.ltr) { break; }
      }
      final parent = scene.indexOf(scene.parentId(cur));
      if (parent < 0 || parent == cur) break;
      cur = parent;
    }
  }
  return NvBoxBordersView.resolve(baseWidth: bw, baseColor: bc, baseStyle: bs, borders: bb, isRtl: isRtl);
}

StrokeCap _strokeCap(int cap) => switch (cap) {
      nvStrokeCapRound => StrokeCap.round,
      nvStrokeCapSquare => StrokeCap.square,
      _ => StrokeCap.butt,
    };

void _strokeStyledPath(
  Canvas canvas,
  Path path,
  Paint paint,
  int style,
  double width,
  int rgba, {
  double? dashWidth,
  NvDashPattern? dashPattern,
  StrokeJoin join = StrokeJoin.miter,
}) {
  if (!width.isFinite || width <= 0.0 || style == NvBorderStyle.none || (rgba >>> 24) == 0) return;
  paint
    ..style = PaintingStyle.stroke
    ..strokeWidth = width
    ..strokeJoin = join
    ..strokeCap = StrokeCap.butt
    ..color = nvColor(rgba);
  if (style != NvBorderStyle.dashed && style != NvBorderStyle.dotted) {
    canvas.drawPath(path, paint);
    return;
  }
  final dw = dashWidth ?? width;
  for (final metric in path.computeMetrics()) {
    final len = metric.length;
    if (!len.isFinite || len <= 0.0) continue;
    final rd = NvResolvedBoxBorders.resolveDashPattern(style, dw, len, dashPattern);
    if (rd == null) {
      paint.strokeCap = StrokeCap.butt;
      canvas.drawPath(metric.extractPath(0.0, len), paint);
      continue;
    }
    paint.strokeCap = _strokeCap(rd.cap);
    final period = rd.on + rd.off;
    final drawOn = (rd.cap != nvStrokeCapButt && rd.on < 0.01) ? math.min(0.01, rd.off * 0.5) : rd.on;
    if (!(drawOn > 0.0) || !(period > 0.0)) continue;
    final out = Path();
    var dist = 0.0;
    while (dist < len - 1e-3) {
      final end = math.min(dist + drawOn, len);
      out.addPath(metric.extractPath(dist, end), Offset.zero);
      dist += period;
    }
    canvas.drawPath(out, paint);
  }
}

void _paintPerSideEdges(Canvas canvas, Rect rect, Paint paint, NvResolvedBoxBorders rb) {
  final sides = <NvResolvedSideBorder>[rb.top, rb.right, rb.bottom, rb.left];
  final allSolid = sides.every((s) => !s.isVisible || s.style == NvBorderStyle.solid);
  final x0 = rect.left, y0 = rect.top, x1 = rect.right, y1 = rect.bottom;
  final scratch = Path();
  if (allSolid) {
    final tw = rb.top.isVisible ? rb.top.width : 0.0;
    final rw = rb.right.isVisible ? rb.right.width : 0.0;
    final bw = rb.bottom.isVisible ? rb.bottom.width : 0.0;
    final lw = rb.left.isVisible ? rb.left.width : 0.0;
    paint.style = PaintingStyle.fill;
    void trap(NvResolvedSideBorder s, double ax, double ay, double bx, double by, double cx, double cy, double dx, double dy) {
      if (!s.isVisible) return;
      scratch..reset()..moveTo(ax, ay)..lineTo(bx, by)..lineTo(cx, cy)..lineTo(dx, dy)..close();
      canvas.drawPath(scratch, paint..color = nvColor(s.color));
    }
    trap(rb.top, x0, y0, x1, y0, x1 - rw, y0 + tw, x0 + lw, y0 + tw);
    trap(rb.right, x1, y0, x1, y1, x1 - rw, y1 - bw, x1 - rw, y0 + tw);
    trap(rb.bottom, x1, y1, x0, y1, x0 + lw, y1 - bw, x1 - rw, y1 - bw);
    trap(rb.left, x0, y1, x0, y0, x0 + lw, y0 + tw, x0 + lw, y1 - bw);
    paint.style = PaintingStyle.stroke;
  } else {
    void edge(NvResolvedSideBorder s, double ax, double ay, double bx, double by, double nx, double ny) {
      if (!s.isVisible) return;
      if (s.style == NvBorderStyle.double && s.width >= NvResolvedBoxBorders.doubleBorderMinWidth) {
        final band = s.width / 3.0;
        final off = (s.width - band) * 0.5;
        for (final k in const <double>[-1.0, 1.0]) {
          scratch..reset()..moveTo(ax + nx * off * k, ay + ny * off * k)..lineTo(bx + nx * off * k, by + ny * off * k);
          _strokeStyledPath(canvas, scratch, paint, NvBorderStyle.solid, band, s.color);
        }
        return;
      }
      scratch..reset()..moveTo(ax, ay)..lineTo(bx, by);
      _strokeStyledPath(canvas, scratch, paint, s.style, s.width, s.color, dashPattern: rb.dash);
    }
    edge(rb.top, x0, y0 + rb.top.width * 0.5, x1, y0 + rb.top.width * 0.5, 0, 1);
    edge(rb.right, x1 - rb.right.width * 0.5, y0, x1 - rb.right.width * 0.5, y1, 1, 0);
    edge(rb.bottom, x0, y1 - rb.bottom.width * 0.5, x1, y1 - rb.bottom.width * 0.5, 0, 1);
    edge(rb.left, x0 + rb.left.width * 0.5, y0, x0 + rb.left.width * 0.5, y1, 1, 0);
  }
}

/// Paints uniform or per-side borders (including `dashed`/`dotted`/`double`/`none`).
void nvPaintResolvedBorders(
  Canvas canvas,
  Rect rect,
  double radius,
  bool continuous,
  Paint borderPaint,
  NvResolvedBoxBorders rb, {
  Path? borderShapePath,
  Uint8List? borderShapeBytes,
  NvBoxShapeResolver? boxShapes,
  NvSceneEffectsPainter? effects,
}) {
  if (!rb.hasVisibleBorder || rect.width <= 0 || rect.height <= 0) return;
  if (borderShapePath != null) {
    if (!rb.isUniformBorder) {
      canvas.save();
      canvas.clipPath(borderShapePath);
      _paintPerSideEdges(canvas, rect, borderPaint, rb);
      canvas.restore();
      return;
    }
    final s = rb.top;
    if (!s.isVisible) return;
    if (s.style == NvBorderStyle.double && s.width >= NvResolvedBoxBorders.doubleBorderMinWidth) {
      final band = s.width / 3.0;
      canvas.save();
      canvas.clipPath(borderShapePath);
      _strokeStyledPath(canvas, borderShapePath, borderPaint, NvBorderStyle.solid, band * 2.0, s.color,
          join: StrokeJoin.round);
      canvas.restore();
      if (borderShapeBytes != null && boxShapes != null && effects != null) {
        final inner = effects.shapes.resolve(boxShapes, borderShapeBytes, rect, insetPx: s.width - band);
        if (inner != null) {
          canvas.save();
          canvas.clipPath(inner);
          _strokeStyledPath(canvas, inner, borderPaint, NvBorderStyle.solid, band * 2.0, s.color,
              join: StrokeJoin.round);
          canvas.restore();
        }
      }
      return;
    }
    if (s.style == NvBorderStyle.dashed || s.style == NvBorderStyle.dotted) {
      if (borderShapeBytes != null && boxShapes != null && effects != null) {
        final mid = effects.shapes.resolve(boxShapes, borderShapeBytes, rect, insetPx: s.width * 0.5);
        if (mid != null) {
          _strokeStyledPath(canvas, mid, borderPaint, s.style, s.width, s.color,
              dashPattern: rb.dash, join: StrokeJoin.round);
          return;
        }
      }
      canvas.save();
      canvas.clipPath(borderShapePath);
      _strokeStyledPath(canvas, borderShapePath, borderPaint, s.style, s.width * 2.0, s.color,
          dashWidth: s.width, dashPattern: rb.dash, join: StrokeJoin.round);
      canvas.restore();
      return;
    }
    canvas.save();
    canvas.clipPath(borderShapePath);
    _strokeStyledPath(canvas, borderShapePath, borderPaint, NvBorderStyle.solid, s.width * 2.0, s.color,
        join: StrokeJoin.round);
    canvas.restore();
    return;
  }
  if (rb.isUniformBorder) {
    final s = rb.top;
    if (!s.isVisible) return;
    if (s.style == NvBorderStyle.double && s.width >= NvResolvedBoxBorders.doubleBorderMinWidth) {
      final band = s.width / 3.0;
      for (final inset in <double>[band * 0.5, s.width - band * 0.5]) {
        final sr = rect.deflate(inset);
        if (sr.width <= 0 || sr.height <= 0) continue;
        final r = math.max(0.0, radius - inset);
        final p = (continuous && r > 0.0)
            ? nvBoxPath(sr, r, true)
            : (Path()..addRRect(RRect.fromRectAndRadius(sr, Radius.circular(r))));
        _strokeStyledPath(canvas, p, borderPaint, NvBorderStyle.solid, band, s.color);
      }
      return;
    }
    final inset = rect.width > s.width && rect.height > s.width ? s.width * 0.5 : 0.0;
    final sr = rect.deflate(inset);
    final r = math.max(0.0, radius - inset);
    if (s.style == NvBorderStyle.solid) {
      borderPaint
        ..style = PaintingStyle.stroke
        ..strokeWidth = s.width
        ..strokeJoin = StrokeJoin.miter
        ..strokeCap = StrokeCap.butt
        ..color = nvColor(s.color);
      if (continuous && r > 0.0) { canvas.drawPath(nvBoxPath(sr, r, true), borderPaint); }
      else { canvas.drawRRect(RRect.fromRectAndRadius(sr, Radius.circular(r)), borderPaint); }
    } else {
      final p = (continuous && r > 0.0)
          ? nvBoxPath(sr, r, true)
          : (Path()..addRRect(RRect.fromRectAndRadius(sr, Radius.circular(r))));
      _strokeStyledPath(canvas, p, borderPaint, s.style, s.width, s.color, dashPattern: rb.dash);
    }
    return;
  }

  if (radius > 0.0) {
    canvas.save();
    if (continuous) { canvas.clipPath(nvBoxPath(rect, radius, true)); }
    else { canvas.clipRRect(RRect.fromRectAndRadius(rect, Radius.circular(radius))); }
    _paintPerSideEdges(canvas, rect, borderPaint, rb);
    canvas.restore();
  } else {
    _paintPerSideEdges(canvas, rect, borderPaint, rb);
  }
}

/// Paints a decoupled focus ring (plus optional offset band & inset polarity) AND styled CSS outline.
void nvPaintRingAndStyledOutline(
  Canvas canvas,
  NvSceneEffectsPainter effects,
  Rect rect,
  double radius,
  bool continuous,
  Paint outlinePaint,
  NvResolvedRing? ring,
  double ow,
  double rawOff,
  int oc,
  int outlineStyle, {
  Uint8List? borderShapeBytes,
  NvBoxShapeResolver? boxShapes,
}) {
  void strokeBand(double w, double off, int rgba, int style) {
    if (!w.isFinite || w <= 0.0 || style == NvBorderStyle.none || (rgba >>> 24) == 0) return;
    final mid = off + w * 0.5;
    if (borderShapeBytes != null && boxShapes != null) {
      final path = effects.shapes.resolve(boxShapes, borderShapeBytes, rect, insetPx: -mid);
      if (path != null) _strokeStyledPath(canvas, path, outlinePaint, style, w, rgba, join: StrokeJoin.round);
      return;
    }
    final sw = rect.width + 2.0 * mid, sh = rect.height + 2.0 * mid;
    if (!sw.isFinite || !sh.isFinite || sw <= 0.0 || sh <= 0.0) return;
    final br = radius.isFinite && radius > 0.0 ? math.min(radius, math.min(rect.width, rect.height) * 0.5) : 0.0;
    final oRad = br > 0.0 ? math.min(math.max(0.0, br + mid), math.min(sw, sh) * 0.5) : 0.0;
    final oRect = Rect.fromLTWH(rect.left - mid, rect.top - mid, sw, sh);
    final p = (continuous && oRad > 0.0)
        ? nvBoxPath(oRect, oRad, true)
        : (Path()..addRRect(RRect.fromRectAndRadius(oRect, Radius.circular(oRad))));
    _strokeStyledPath(canvas, p, outlinePaint, style, w, rgba);
  }

  if (ring != null && ring.isVisible) {
    if (ring.offsetWidth > 0.0 && (ring.offsetColor >>> 24) != 0) {
      strokeBand(ring.offsetWidth, ring.inset ? -ring.offsetWidth : 0.0, ring.offsetColor, NvBorderStyle.solid);
    }
    strokeBand(ring.width, ring.inset ? -(ring.offsetWidth + ring.width) : ring.offsetWidth, ring.color, NvBorderStyle.solid);
  }

  if (outlineStyle == NvBorderStyle.none || !ow.isFinite || ow <= 0.0 || (oc >>> 24) == 0) return;
  final off = rawOff.isFinite ? rawOff : 0.0;
  if (outlineStyle == NvBorderStyle.solid) {
    effects.paintBoxOutline(canvas, rect, radius, continuous, outlinePaint, ow, off, oc,
        borderShapeBytes: borderShapeBytes, boxShapes: boxShapes);
  } else if (outlineStyle == NvBorderStyle.double && ow >= NvResolvedBoxBorders.doubleBorderMinWidth) {
    final band = ow / 3.0;
    strokeBand(band, off, oc, NvBorderStyle.solid);
    strokeBand(band, off + ow - band, oc, NvBorderStyle.solid);
  } else {
    strokeBand(ow, off, oc, outlineStyle);
  }
}
