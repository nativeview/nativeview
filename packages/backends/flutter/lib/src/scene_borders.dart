/// Per-side borders (`BoxBorders`), `BorderCornerJoin` (`flatClip` / `followCurve`), `EdgeStripe`,
/// `BorderStyle` (`solid`/`dashed`/`dotted`/`double`/`none`), and decoupled focus rings
/// (`ring*`, `ring-offset-*`, `ring-inset`) for the Flutter backend.
library;

import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui'
    show Canvas, Offset, Paint, PaintingStyle, Path, PathFillType, Rect, RRect, Radius, StrokeCap, StrokeJoin;

import 'package:nativeview_host/nativeview_host.dart';

import 'scene_effects.dart';
import 'scene_style.dart';
import 'scene_tree.dart';

// Reusable scratch paths/buffers for synchronous canvas draws (zero steady-state allocations).
final Path _bandPath = Path();
final Path _wedgePath = Path();
final Path _auxPath = Path();
final Path _dashPath = Path();
final Float64List _basePts = Float64List(8);
final Float64List _cornerPts = Float64List(8);
final Float64List _outerPts = Float64List(8);
final Float64List _innerPts = Float64List(8);
final Float64List _affineMat = Float64List(16);

/// Resolves [VisualTable.boxBorders] + scalar border fields for node [index] at visual row [row].
NvResolvedBoxBorders nvResolveBoxBorders(
  SceneReader scene, TableReader? layoutTable, NvSceneResources? resources, TableReader v, int row, int index,
) {
  final bw = v.f32(row, VisualTable.borderWidth);
  final bc = v.color(row, VisualTable.borderColor).packed;
  final bs = v.enumValue(row, VisualTable.borderStyle);
  final followCurve = v.enumValue(row, VisualTable.borderCornerJoin) == NvBorderCornerJoin.followCurve;
  NvBoxBordersView? bb;
  if (resources != null) {
    final id = v.resource(row, VisualTable.boxBorders);
    if (id != 0) {
      final bytes = resources.payload(id, expectedKind: VisualTable.boxBordersResourceKind);
      if (bytes != null) bb = NvBoxBordersView.tryDecode(bytes);
    }
  }
  var isRtl = false;
  if (bb != null && (bb.logicalInline || bb.hasStripe)) {
    if (scene.facts.layoutDirectionAt(index) == nvLayoutDirRtl) {
      isRtl = true;
    } else if (layoutTable != null) {
      var cur = index;
      for (var steps = 0, cap = scene.nodeCapacity; steps < cap; steps++) {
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
  }
  return NvBoxBordersView.resolve(
    baseWidth: bw, baseColor: bc, baseStyle: bs, borders: bb, isRtl: isRtl, followCurve: followCurve,
  );
}

NvResolvedSideBorder _sideAt(NvResolvedBoxBorders rb, int idx) =>
    switch (idx) { 0 => rb.top, 1 => rb.right, 2 => rb.bottom, _ => rb.left };

double _sideWidth(NvResolvedBoxBorders rb, int idx) => rb.sidePresent(idx) ? _sideAt(rb, idx).width : 0.0;

double _clampedRadius(Rect rect, double radius) =>
    radius.isFinite && radius > 0.0 ? math.min(radius, math.min(rect.width, rect.height) * 0.5) : 0.0;

Rect _edgeStripRect(Rect b, int side, double w) => switch (side) {
      0 => Rect.fromLTRB(b.left, b.top, b.right, math.min(b.top + w, b.bottom)),
      1 => Rect.fromLTRB(math.max(b.right - w, b.left), b.top, b.right, b.bottom),
      2 => Rect.fromLTRB(b.left, math.max(b.bottom - w, b.top), b.right, b.bottom),
      _ => Rect.fromLTRB(b.left, b.top, math.min(b.left + w, b.right), b.bottom),
    };

void _addBoxContour(Path dst, Rect rect, double clampedR, bool continuous, {NvBoxShapeResolver? boxShapes}) {
  if (continuous && clampedR > 0.0) {
    nvEmitContinuousRRect(rect.left, rect.top, rect.width, rect.height, clampedR,
        moveTo: dst.moveTo, lineTo: dst.lineTo, cubicTo: dst.cubicTo, close: dst.close, resolver: boxShapes);
  } else if (clampedR > 0.0) {
    dst.addRRect(RRect.fromRectAndRadius(rect, Radius.circular(clampedR)));
  } else {
    dst.addRect(rect);
  }
}

void _setBoxPath(Path dst, Rect rect, double clampedR, bool continuous, {NvBoxShapeResolver? boxShapes}) {
  dst..reset()..fillType = PathFillType.nonZero;
  _addBoxContour(dst, rect, clampedR, continuous, boxShapes: boxShapes);
}

void _clipOuterContour(
  Canvas canvas, Rect rect, double clampedR, bool continuous, Path? borderShapePath, NvBoxShapeResolver? boxShapes,
) {
  if (borderShapePath != null) {
    canvas.clipPath(borderShapePath);
  } else if (continuous && clampedR > 0.0) {
    _setBoxPath(_auxPath, rect, clampedR, true, boxShapes: boxShapes);
    canvas.clipPath(_auxPath);
  } else if (clampedR > 0.0) {
    canvas.clipRRect(RRect.fromRectAndRadius(rect, Radius.circular(clampedR)));
  }
}

RRect _innerRRect(Rect innerRect, double r, double wt, double wr, double wb, double wl) => RRect.fromRectAndCorners(
      innerRect,
      topLeft: Radius.elliptical(math.max(0.0, r - wl), math.max(0.0, r - wt)),
      topRight: Radius.elliptical(math.max(0.0, r - wr), math.max(0.0, r - wt)),
      bottomRight: Radius.elliptical(math.max(0.0, r - wr), math.max(0.0, r - wb)),
      bottomLeft: Radius.elliptical(math.max(0.0, r - wl), math.max(0.0, r - wb)),
    );

StrokeCap _strokeCap(int cap) =>
    switch (cap) { nvStrokeCapRound => StrokeCap.round, nvStrokeCapSquare => StrokeCap.square, _ => StrokeCap.butt };

void _strokeStyledPath(
  Canvas canvas, Path path, Paint paint, int style, double width, int rgba, {
  double? dashWidth, NvDashPattern? dashPattern, StrokeJoin join = StrokeJoin.miter,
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
    _dashPath..reset()..fillType = PathFillType.nonZero;
    for (var dist = 0.0; dist < len - 1e-3; dist += period) {
      _dashPath.addPath(metric.extractPath(dist, math.min(dist + drawOn, len)), Offset.zero);
    }
    canvas.drawPath(_dashPath, paint);
  }
}

void _setCorner(int idx, double dx, double dy, double bw, double bh, double cornerExt) {
  final o = idx * 2;
  _basePts[o] = dx;
  _basePts[o + 1] = dy;
  if (cornerExt <= 0.0 || (dx == 0.0 && dy == 0.0)) {
    _cornerPts[o] = dx; _cornerPts[o + 1] = dy;
  } else if (dx == 0.0) {
    _cornerPts[o] = 0.0; _cornerPts[o + 1] = math.min(bh, math.max(dy, cornerExt));
  } else if (dy == 0.0) {
    _cornerPts[o] = math.min(bw, math.max(dx, cornerExt)); _cornerPts[o + 1] = 0.0;
  } else {
    final maxD = math.max(dx, dy);
    final scale = maxD < cornerExt ? cornerExt / maxD : 1.0;
    _cornerPts[o] = dx * scale; _cornerPts[o + 1] = dy * scale;
  }
}

void _clampEdge(int a, int b, int axis, double span) {
  final ai = a * 2 + axis, bi = b * 2 + axis;
  if (_cornerPts[ai] + _cornerPts[bi] <= span) return;
  final ba = _basePts[ai], bb = _basePts[bi];
  final extraSum = (_cornerPts[ai] - ba) + (_cornerPts[bi] - bb);
  if (extraSum <= 0.0) return;
  final f = math.max(0.0, (span - ba - bb) / extraSum);
  for (final k in <int>[a * 2, a * 2 + 1, b * 2, b * 2 + 1]) {
    _cornerPts[k] = _basePts[k] + (_cornerPts[k] - _basePts[k]) * f;
  }
}

void _computeWedgeGeometry(Rect b, double wt, double wr, double wb, double wl, double cornerExt) {
  final x0 = b.left, y0 = b.top, x1 = b.right, y1 = b.bottom, bw = b.width, bh = b.height;
  final sx = (wl + wr > bw && wl + wr > 0.0) ? bw / (wl + wr) : 1.0;
  final sy = (wt + wb > bh && wt + wb > 0.0) ? bh / (wt + wb) : 1.0;
  _setCorner(0, wl * sx, wt * sy, bw, bh, cornerExt);
  _setCorner(1, wr * sx, wt * sy, bw, bh, cornerExt);
  _setCorner(2, wr * sx, wb * sy, bw, bh, cornerExt);
  _setCorner(3, wl * sx, wb * sy, bw, bh, cornerExt);
  _clampEdge(0, 1, 0, bw); _clampEdge(3, 2, 0, bw);
  _clampEdge(0, 3, 1, bh); _clampEdge(1, 2, 1, bh);
  _outerPts[0] = x0; _outerPts[1] = y0; _outerPts[2] = x1; _outerPts[3] = y0;
  _outerPts[4] = x1; _outerPts[5] = y1; _outerPts[6] = x0; _outerPts[7] = y1;
  _innerPts[0] = x0 + _cornerPts[0]; _innerPts[1] = y0 + _cornerPts[1];
  _innerPts[2] = x1 - _cornerPts[2]; _innerPts[3] = y0 + _cornerPts[3];
  _innerPts[4] = x1 - _cornerPts[4]; _innerPts[5] = y1 - _cornerPts[5];
  _innerPts[6] = x0 + _cornerPts[6]; _innerPts[7] = y1 - _cornerPts[7];
}

Path _buildWedgeRun(int start, int count) {
  _wedgePath..reset()..fillType = PathFillType.nonZero;
  final s0 = start & 3;
  _wedgePath.moveTo(_outerPts[s0 * 2], _outerPts[s0 * 2 + 1]);
  for (var step = 1; step <= count; step++) {
    final idx = (start + step) & 3;
    _wedgePath.lineTo(_outerPts[idx * 2], _outerPts[idx * 2 + 1]);
  }
  for (var step = count; step >= 0; step--) {
    final idx = (start + step) & 3;
    _wedgePath.lineTo(_innerPts[idx * 2], _innerPts[idx * 2 + 1]);
  }
  _wedgePath.close();
  return _wedgePath;
}

bool _isCurvedSolidSide(NvResolvedBoxBorders rb, int idx) {
  final s = _sideAt(rb, idx);
  return s.isVisible && !rb.isFlatClippedSide(idx) &&
      (s.style == NvBorderStyle.solid ||
          (s.style == NvBorderStyle.double && s.width < NvResolvedBoxBorders.doubleBorderMinWidth));
}

bool _matchesSolidRun(NvResolvedBoxBorders rb, int ref, int cand, bool matchWidth) {
  if (!_isCurvedSolidSide(rb, cand)) return false;
  final sr = _sideAt(rb, ref), sc = _sideAt(rb, cand);
  return sc.color == sr.color && (!matchWidth || sc.width == sr.width);
}

void _paintContourStyled(
  Canvas canvas, Rect rect, double clampedR, bool continuous, Paint borderPaint,
  NvResolvedSideBorder s, NvDashPattern? dash, {
  Path? borderShapePath, Uint8List? borderShapeBytes, NvBoxShapeResolver? boxShapes, NvSceneEffectsPainter? effects,
}) {
  if (!s.isVisible) return;
  if (borderShapePath != null) {
    if (s.style == NvBorderStyle.double && s.width >= NvResolvedBoxBorders.doubleBorderMinWidth) {
      final band = s.width / 3.0;
      canvas.save();
      canvas.clipPath(borderShapePath);
      _strokeStyledPath(canvas, borderShapePath, borderPaint, NvBorderStyle.solid, band * 2.0, s.color, join: StrokeJoin.round);
      canvas.restore();
      if (borderShapeBytes != null && boxShapes != null && effects != null) {
        final inner = effects.shapes.resolve(boxShapes, borderShapeBytes, rect, insetPx: s.width - band);
        if (inner != null) {
          canvas.save();
          canvas.clipPath(inner);
          _strokeStyledPath(canvas, inner, borderPaint, NvBorderStyle.solid, band * 2.0, s.color, join: StrokeJoin.round);
          canvas.restore();
        }
      }
      return;
    }
    if (s.style == NvBorderStyle.dashed || s.style == NvBorderStyle.dotted) {
      if (borderShapeBytes != null && boxShapes != null && effects != null) {
        final mid = effects.shapes.resolve(boxShapes, borderShapeBytes, rect, insetPx: s.width * 0.5);
        if (mid != null) {
          _strokeStyledPath(canvas, mid, borderPaint, s.style, s.width, s.color, dashPattern: dash, join: StrokeJoin.round);
          return;
        }
      }
      canvas.save();
      canvas.clipPath(borderShapePath);
      _strokeStyledPath(canvas, borderShapePath, borderPaint, s.style, s.width * 2.0, s.color,
          dashWidth: s.width, dashPattern: dash, join: StrokeJoin.round);
      canvas.restore();
      return;
    }
    canvas.save();
    canvas.clipPath(borderShapePath);
    _strokeStyledPath(canvas, borderShapePath, borderPaint, NvBorderStyle.solid, s.width * 2.0, s.color, join: StrokeJoin.round);
    canvas.restore();
    return;
  }

  if (s.style == NvBorderStyle.double && s.width >= NvResolvedBoxBorders.doubleBorderMinWidth) {
    final band = s.width / 3.0;
    for (final inset in <double>[band * 0.5, s.width - band * 0.5]) {
      final sr = rect.deflate(inset);
      if (sr.width <= 0.0 || sr.height <= 0.0) continue;
      _setBoxPath(_auxPath, sr, math.max(0.0, clampedR - inset), continuous, boxShapes: boxShapes);
      _strokeStyledPath(canvas, _auxPath, borderPaint, NvBorderStyle.solid, band, s.color);
    }
    return;
  }
  final inset = s.width * 0.5;
  final sr = rect.deflate(inset);
  if (sr.width <= 0.0 || sr.height <= 0.0) {
    borderPaint..style = PaintingStyle.fill..color = nvColor(s.color);
    if (continuous && clampedR > 0.0) {
      _setBoxPath(_auxPath, rect, clampedR, true, boxShapes: boxShapes);
      canvas.drawPath(_auxPath, borderPaint);
    } else {
      canvas.drawRRect(RRect.fromRectAndRadius(rect, Radius.circular(clampedR)), borderPaint);
    }
    return;
  }
  final r = math.max(0.0, clampedR - inset);
  if (s.style == NvBorderStyle.solid) {
    borderPaint
      ..style = PaintingStyle.stroke
      ..strokeWidth = s.width
      ..strokeJoin = StrokeJoin.miter
      ..strokeCap = StrokeCap.butt
      ..color = nvColor(s.color);
    if (continuous && r > 0.0) {
      _setBoxPath(_auxPath, sr, r, true, boxShapes: boxShapes);
      canvas.drawPath(_auxPath, borderPaint);
    } else {
      canvas.drawRRect(RRect.fromRectAndRadius(sr, Radius.circular(r)), borderPaint);
    }
  } else {
    _setBoxPath(_auxPath, sr, r, continuous, boxShapes: boxShapes);
    _strokeStyledPath(canvas, _auxPath, borderPaint, s.style, s.width, s.color, dashPattern: dash);
  }
}

/// Paints the flush layout-neutral accent `EdgeStripe` clipped to the padding-box contour
/// (inset by active border widths, or flush to outer contour when borderless), above background
/// fill and below borders and focus rings.
void nvPaintEdgeStripe(
  Canvas canvas, Rect rect, double radius, bool continuous, Paint fillPaint, NvResolvedBoxBorders rb, {
  Path? borderShapePath, Uint8List? borderShapeBytes, NvBoxShapeResolver? boxShapes, NvSceneEffectsPainter? effects,
}) {
  if (!rb.hasVisibleStripe || rect.width <= 0.0 || rect.height <= 0.0) return;
  final stripe = rb.stripe!;
  final wt = _sideWidth(rb, 0), wr = _sideWidth(rb, 1), wb = _sideWidth(rb, 2), wl = _sideWidth(rb, 3);
  final hasInset = wt > 0.0 || wr > 0.0 || wb > 0.0 || wl > 0.0;
  final uniformInset = wt == wr && wt == wb && wt == wl;
  final clampedR = _clampedRadius(rect, radius);

  canvas.save();
  try {
    Rect bounds;
    if (borderShapePath != null) {
      if (!hasInset) {
        canvas.clipPath(borderShapePath);
        bounds = borderShapePath.getBounds();
      } else if (uniformInset && borderShapeBytes != null && boxShapes != null && effects != null) {
        final padPath = effects.shapes.resolve(boxShapes, borderShapeBytes, rect, insetPx: wt);
        if (padPath == null) return;
        canvas.clipPath(padPath);
        bounds = padPath.getBounds();
      } else {
        final ob = borderShapePath.getBounds();
        bounds = Rect.fromLTRB(ob.left + wl, ob.top + wt, ob.right - wr, ob.bottom - wb);
        if (bounds.width <= 0.0 || bounds.height <= 0.0) return;
        final minB = math.min(math.min(wt, wr), math.min(wb, wl));
        final basePath = (minB > 0.0 && borderShapeBytes != null && boxShapes != null && effects != null)
            ? effects.shapes.resolve(boxShapes, borderShapeBytes, rect, insetPx: minB)
            : borderShapePath;
        if (basePath == null) return;
        canvas.clipPath(basePath);
        canvas.clipRect(bounds);
      }
    } else if (!hasInset) {
      if (clampedR > 0.0) _clipOuterContour(canvas, rect, clampedR, continuous, null, boxShapes);
      bounds = rect;
    } else {
      bounds = Rect.fromLTRB(rect.left + wl, rect.top + wt, rect.right - wr, rect.bottom - wb);
      if (bounds.width <= 0.0 || bounds.height <= 0.0) return;
      if (clampedR > 0.0) {
        if (continuous && uniformInset) {
          final padR = math.max(0.0, clampedR - wt);
          if (padR > 0.0) {
            _setBoxPath(_auxPath, bounds, padR, true, boxShapes: boxShapes);
            canvas.clipPath(_auxPath);
          } else {
            canvas.clipRect(bounds);
          }
        } else if (rb.hasAnyFlatClippedSide) {
          _clipOuterContour(canvas, rect, clampedR, continuous, null, boxShapes);
          canvas.clipRect(bounds);
        } else {
          if (continuous) _clipOuterContour(canvas, rect, clampedR, true, null, boxShapes);
          canvas.clipRRect(_innerRRect(bounds, clampedR, wt, wr, wb, wl));
        }
      }
    }
    if (bounds.width <= 0.0 || bounds.height <= 0.0) return;
    fillPaint..style = PaintingStyle.fill..color = nvColor(stripe.color);
    canvas.drawRect(_edgeStripRect(bounds, stripe.side, stripe.width), fillPaint);
  } finally {
    canvas.restore();
  }
}

void _paintSharpNonUniform(Canvas canvas, Rect rect, Paint paint, NvResolvedBoxBorders rb) {
  _computeWedgeGeometry(rect, _sideWidth(rb, 0), _sideWidth(rb, 1), _sideWidth(rb, 2), _sideWidth(rb, 3), 0.0);
  for (var i = 0; i < 4; i++) {
    final s = _sideAt(rb, i);
    if (!s.isVisible || rb.isFlatClippedSide(i)) continue;
    if (_isCurvedSolidSide(rb, i)) {
      paint..style = PaintingStyle.fill..color = nvColor(s.color);
      canvas.drawPath(_buildWedgeRun(i, 1), paint);
      continue;
    }
    final hw = s.width * 0.5;
    final (ax, ay, bx, by, nx, ny) = switch (i) {
      0 => (rect.left, rect.top + hw, rect.right, rect.top + hw, 0.0, 1.0),
      1 => (rect.right - hw, rect.top, rect.right - hw, rect.bottom, 1.0, 0.0),
      2 => (rect.left, rect.bottom - hw, rect.right, rect.bottom - hw, 0.0, 1.0),
      _ => (rect.left + hw, rect.top, rect.left + hw, rect.bottom, 1.0, 0.0),
    };
    if (s.style == NvBorderStyle.double && s.width >= NvResolvedBoxBorders.doubleBorderMinWidth) {
      final band = s.width / 3.0, off = (s.width - band) * 0.5;
      for (final k in const <double>[-1.0, 1.0]) {
        _auxPath..reset()..moveTo(ax + nx * off * k, ay + ny * off * k)..lineTo(bx + nx * off * k, by + ny * off * k);
        _strokeStyledPath(canvas, _auxPath, paint, NvBorderStyle.solid, band, s.color);
      }
    } else {
      _auxPath..reset()..moveTo(ax, ay)..lineTo(bx, by);
      _strokeStyledPath(canvas, _auxPath, paint, s.style, s.width, s.color, dashPattern: rb.dash);
    }
  }
}

void _buildRRectBandPath(
  Rect rect, double clampedR, bool continuous, double wt, double wr, double wb, double wl,
  {NvBoxShapeResolver? boxShapes}
) {
  _bandPath..reset()..fillType = PathFillType.evenOdd;
  _addBoxContour(_bandPath, rect, clampedR, continuous, boxShapes: boxShapes);
  final iw = rect.width - wl - wr, ih = rect.height - wt - wb;
  if (iw <= 0.0 || ih <= 0.0) return;
  final innerRect = Rect.fromLTWH(rect.left + wl, rect.top + wt, iw, ih);
  if (continuous && wt == wr && wt == wb && wt == wl) {
    _addBoxContour(_bandPath, innerRect, math.max(0.0, clampedR - wt), true, boxShapes: boxShapes);
  } else {
    _bandPath.addRRect(_innerRRect(innerRect, clampedR, wt, wr, wb, wl));
  }
}

void _buildShapeBandPath(
  Path outer, Rect b, Rect rect, double wt, double wr, double wb, double wl, double sideWidth, bool all4Present, {
  Uint8List? borderShapeBytes, NvBoxShapeResolver? boxShapes, NvSceneEffectsPainter? effects,
}) {
  _bandPath..reset()..fillType = PathFillType.evenOdd..addPath(outer, Offset.zero);
  if (all4Present) {
    if (borderShapeBytes != null && boxShapes != null && effects != null) {
      final inner = effects.shapes.resolve(boxShapes, borderShapeBytes, rect, insetPx: sideWidth);
      if (inner != null) _bandPath.addPath(inner, Offset.zero);
    }
    return;
  }
  final iw = b.width - wl - wr, ih = b.height - wt - wb;
  if (iw <= 0.0 || ih <= 0.0) return;
  final sx = iw / b.width, sy = ih / b.height;
  _affineMat
    ..fillRange(0, 16, 0.0)
    ..[0] = sx ..[5] = sy ..[10] = 1.0 ..[15] = 1.0
    ..[12] = b.left + wl - b.left * sx ..[13] = b.top + wt - b.top * sy;
  _bandPath.addPath(outer, Offset.zero, matrix4: _affineMat);
}

/// Paints uniform or per-side borders (including flat-clipped isolated sides, curved `evenOdd`
/// bands with miter wedges, and `dashed`/`dotted`/`double`/`none`).
void nvPaintResolvedBorders(
  Canvas canvas, Rect rect, double radius, bool continuous, Paint borderPaint, NvResolvedBoxBorders rb, {
  Path? borderShapePath, Uint8List? borderShapeBytes, NvBoxShapeResolver? boxShapes, NvSceneEffectsPainter? effects,
}) {
  if (!rb.hasVisibleBorder || rect.width <= 0.0 || rect.height <= 0.0) return;
  final clampedR = _clampedRadius(rect, radius);
  if (rb.isUniformBorder) {
    _paintContourStyled(canvas, rect, clampedR, continuous, borderPaint, rb.top, rb.dash,
        borderShapePath: borderShapePath, borderShapeBytes: borderShapeBytes, boxShapes: boxShapes, effects: effects);
    return;
  }

  final b = borderShapePath != null ? borderShapePath.getBounds() : rect;
  if (b.width <= 0.0 || b.height <= 0.0) return;

  // 1. Flat-clipped isolated solid sides: clip to outer contour and fill axis-aligned strip rects.
  if (rb.hasAnyFlatClippedSide) {
    final fwt = rb.isFlatClippedSide(0) ? rb.top.width : 0.0, fwr = rb.isFlatClippedSide(1) ? rb.right.width : 0.0;
    final fwb = rb.isFlatClippedSide(2) ? rb.bottom.width : 0.0, fwl = rb.isFlatClippedSide(3) ? rb.left.width : 0.0;
    final fsx = (fwl + fwr > b.width && fwl + fwr > 0.0) ? b.width / (fwl + fwr) : 1.0;
    final fsy = (fwt + fwb > b.height && fwt + fwb > 0.0) ? b.height / (fwt + fwb) : 1.0;
    final needClip = borderShapePath != null || clampedR > 0.0;
    if (needClip) {
      canvas.save();
      _clipOuterContour(canvas, rect, clampedR, continuous, borderShapePath, boxShapes);
    }
    borderPaint.style = PaintingStyle.fill;
    for (var i = 0; i < 4; i++) {
      if (!rb.isFlatClippedSide(i)) continue;
      final s = _sideAt(rb, i);
      canvas.drawRect(_edgeStripRect(b, i, (i == 0 || i == 2) ? s.width * fsy : s.width * fsx),
          borderPaint..color = nvColor(s.color));
    }
    if (needClip) canvas.restore();
  }

  var hasCurved = false, hasCurvedSolid = false;
  for (var i = 0; i < 4; i++) {
    final s = _sideAt(rb, i);
    if (s.isVisible && !rb.isFlatClippedSide(i)) {
      hasCurved = true;
      if (_isCurvedSolidSide(rb, i)) hasCurvedSolid = true;
    }
  }
  if (!hasCurved) return;
  if (borderShapePath == null && clampedR <= 0.0) {
    _paintSharpNonUniform(canvas, rect, borderPaint, rb);
    return;
  }

  // 2. Curved rounded-rect / continuous squircle / BoxShape non-uniform sides.
  final wt = _sideWidth(rb, 0), wr = _sideWidth(rb, 1), wb = _sideWidth(rb, 2), wl = _sideWidth(rb, 3);
  final halfMin = math.min(b.width, b.height) * 0.5;
  final cornerExt = borderShapePath != null
      ? halfMin
      : (continuous ? math.min(clampedR * nvContinuousCornerExtension, halfMin) : clampedR);
  _computeWedgeGeometry(b, wt, wr, wb, wl, cornerExt);

  if (hasCurvedSolid) {
    final isShape = borderShapePath != null;
    final all4Present = rb.sidePresent(0) && rb.sidePresent(1) && rb.sidePresent(2) && rb.sidePresent(3);
    final matchWidth = isShape && all4Present;
    final needOuterClip = isShape || (continuous && !(wt == wr && wt == wb && wt == wl));
    if (!isShape) {
      _buildRRectBandPath(rect, clampedR, continuous, wt, wr, wb, wl, boxShapes: boxShapes);
    } else if (!all4Present) {
      _buildShapeBandPath(borderShapePath, b, rect, wt, wr, wb, wl, 0.0, false);
    }
    var doneMask = 0;
    for (var s = 0; s < 4; s++) {
      if ((doneMask & (1 << s)) != 0 || !_isCurvedSolidSide(rb, s)) continue;
      var start = s;
      while ((doneMask & (1 << ((start + 3) & 3))) == 0 && _matchesSolidRun(rb, start, (start + 3) & 3, matchWidth)) {
        start = (start + 3) & 3;
        if (start == s) break;
      }
      var count = 0;
      for (var cur = start; count < 4 && (doneMask & (1 << cur)) == 0 && _matchesSolidRun(rb, start, cur, matchWidth);
          cur = (cur + 1) & 3, count++) {
        doneMask |= 1 << cur;
      }
      final refSide = _sideAt(rb, start);
      if (matchWidth) {
        _buildShapeBandPath(borderShapePath, b, rect, wt, wr, wb, wl, refSide.width, true,
            borderShapeBytes: borderShapeBytes, boxShapes: boxShapes, effects: effects);
      }
      canvas.save();
      if (needOuterClip) _clipOuterContour(canvas, rect, clampedR, continuous, borderShapePath, boxShapes);
      if (count < 4) canvas.clipPath(_buildWedgeRun(start, count));
      borderPaint..style = PaintingStyle.fill..color = nvColor(refSide.color);
      canvas.drawPath(_bandPath, borderPaint);
      canvas.restore();
    }
  }

  for (var i = 0; i < 4; i++) {
    final s = _sideAt(rb, i);
    if (!s.isVisible || rb.isFlatClippedSide(i) || _isCurvedSolidSide(rb, i)) continue;
    canvas.save();
    canvas.clipPath(_buildWedgeRun(i, 1));
    _paintContourStyled(canvas, rect, clampedR, continuous, borderPaint, s, rb.dash,
        borderShapePath: borderShapePath, borderShapeBytes: borderShapeBytes, boxShapes: boxShapes, effects: effects);
    canvas.restore();
  }
}

/// Paints a decoupled focus ring (plus optional offset band & inset polarity) AND styled CSS outline.
void nvPaintRingAndStyledOutline(
  Canvas canvas, NvSceneEffectsPainter effects, Rect rect, double radius, bool continuous, Paint outlinePaint,
  NvResolvedRing? ring, double ow, double rawOff, int oc, int outlineStyle, {
  Uint8List? borderShapeBytes, NvBoxShapeResolver? boxShapes,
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
    final br = _clampedRadius(rect, radius);
    final oRad = br > 0.0 ? math.min(math.max(0.0, br + mid), math.min(sw, sh) * 0.5) : 0.0;
    _setBoxPath(_auxPath, Rect.fromLTWH(rect.left - mid, rect.top - mid, sw, sh), oRad, continuous && oRad > 0.0,
        boxShapes: boxShapes);
    _strokeStyledPath(canvas, _auxPath, outlinePaint, style, w, rgba);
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
