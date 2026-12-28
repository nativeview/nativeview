part of 'painter.dart';

void _paintPieOrDonutSlices(
  Canvas canvas,
  NvChartSpecData spec,
  NvChartPalette palette,
  ChartPlotRect plot,
  Paint fill,
  Paint stroke,
  NvChartSelection? selected,
  Color Function(NvChartPalette, NvChartColorSlot, [double]) colorOf,
) {
  if (spec.series.isEmpty) return;
  final cx = plot.x + plot.w * 0.5;
  final cy = plot.y + plot.h * 0.5;
  final rOut = math.max(1.0, math.min(plot.w, plot.h) * 0.5 - 4.0);
  final ratio = (spec.hasPieConfig ? spec.innerRadiusRatio : (spec.kind == NvChartKind.donut ? 0.58 : 0.0)).clamp(0.0, 0.95);
  final pts = spec.series.first.points;
  var total = 0.0;
  var active = 0;
  for (final p in pts) {
    if (p.y.isFinite && p.y > 0) {
      total += p.y;
      active++;
    }
  }
  const tau = math.pi * 2;
  final padRad = active > 1 ? math.min(spec.paddingAngle.clamp(0.0, 45.0) * (math.pi / 180.0), (tau / active) * 0.45) : 0.0;
  var cur = -math.pi / 2;
  final rIn = rOut * ratio;
  final focusColor = colorOf(palette, NvChartColorSlot.focus);
  final outerRect = Rect.fromCircle(center: Offset(cx, cy), radius: rOut);
  final innerRect = Rect.fromCircle(center: Offset(cx, cy), radius: rIn);
  for (var i = 0; total > 0 && i < pts.length; i++) {
    final v = pts[i].y;
    if (!v.isFinite || v <= 0) continue;
    final sw = (v / total) * tau;
    final hp = math.min(padRad * 0.5, sw * 0.35);
    final a0 = cur + hp;
    final sweep = math.max(0.0, sw - hp * 2);
    final isSel = selected != null && selected.groupIdx == 0 && selected.itemIdx == i;
    fill.color = colorOf(palette, pts[i].colorSlot ?? NvChartColorSlot.values[i % 6]);
    if (rIn > 0.5) {
      final path = Path();
      if (active == 1 && sweep >= tau - 1e-3) {
        path
          ..fillType = PathFillType.evenOdd
          ..addOval(outerRect)
          ..addOval(innerRect);
      } else {
        path
          ..arcTo(outerRect, a0, sweep, true)
          ..arcTo(innerRect, a0 + sweep, -sweep, false)
          ..close();
      }
      canvas.drawPath(path, fill);
      if (isSel) {
        stroke
          ..color = focusColor
          ..strokeWidth = 2.25;
        canvas.drawPath(path, stroke);
      }
    } else {
      canvas.drawArc(outerRect, a0, sweep, true, fill);
      if (isSel) {
        stroke
          ..color = focusColor
          ..strokeWidth = 2.25;
        canvas.drawArc(outerRect, a0, sweep, true, stroke);
      }
    }
    cur += sw;
  }
  if (spec.centerMetric.isNotEmpty) {
    NvChartPainter._paintText(
      canvas,
      spec.centerMetric,
      colorOf(palette, NvChartColorSlot.text),
      14.0,
      (sz) => Offset(cx - sz.width * 0.5, cy - sz.height * 0.5 - (spec.centerLabel.isEmpty ? 0.0 : 6.0)),
      fontWeight: FontWeight.w600,
    );
  }
  if (spec.centerLabel.isNotEmpty) {
    NvChartPainter._paintText(
      canvas,
      spec.centerLabel,
      colorOf(palette, NvChartColorSlot.textMuted),
      10.0,
      (sz) => Offset(cx - sz.width * 0.5, cy - sz.height * 0.5 + (spec.centerMetric.isEmpty ? 0.0 : 9.0)),
    );
  }
}

void _ensureDoubles(List<double> list, int need) {
  while (list.length < need) {
    list.add(0.0);
  }
}

void _ensureOffsets(List<Offset> list, int need) {
  while (list.length < need) {
    list.add(Offset.zero);
  }
}

int _computeMonotoneCubicsInto(
  List<Offset> pts,
  List<double> h,
  List<double> d,
  List<double> m,
  List<Offset> c1Out,
  List<Offset> c2Out,
) {
  final n = pts.length;
  final segs = n - 1;
  _ensureDoubles(h, segs);
  _ensureDoubles(d, segs);
  _ensureDoubles(m, n);
  _ensureOffsets(c1Out, segs);
  _ensureOffsets(c2Out, segs);
  for (var i = 0; i < segs; i++) {
    final dx = pts[i + 1].dx - pts[i].dx;
    h[i] = dx;
    d[i] = dx.abs() > 1e-6 ? (pts[i + 1].dy - pts[i].dy) / dx : 0.0;
  }
  m[0] = d[0];
  m[n - 1] = d[segs - 1];
  for (var i = 1; i < segs; i++) {
    if (d[i - 1] == 0.0 || d[i] == 0.0 || (d[i - 1] > 0.0) != (d[i] > 0.0)) {
      m[i] = 0.0;
    } else {
      final w1 = 2.0 * h[i] + h[i - 1], w2 = h[i] + 2.0 * h[i - 1];
      final den = w1 / d[i - 1] + w2 / d[i];
      m[i] = den.abs() > 1e-9 ? (w1 + w2) / den : 0.0;
    }
  }
  for (var i = 0; i < segs; i++) {
    if (d[i].abs() <= 1e-9) { m[i] = m[i + 1] = 0.0; continue; }
    final a = m[i] / d[i], b = m[i + 1] / d[i];
    if (a < 0.0 || b < 0.0) { m[i] = m[i + 1] = 0.0; continue; }
    final sq = a * a + b * b;
    if (sq > 9.0) { final t = 3.0 / math.sqrt(sq); m[i] = t * a * d[i]; m[i + 1] = t * b * d[i]; }
  }
  for (var i = 0; i < segs; i++) {
    c1Out[i] = Offset(pts[i].dx + h[i] / 3.0, pts[i].dy + m[i] * h[i] / 3.0);
    c2Out[i] = Offset(pts[i + 1].dx - h[i] / 3.0, pts[i + 1].dy - m[i + 1] * h[i] / 3.0);
  }
  return segs;
}

void _appendPolyline(Path path, List<Offset> pts, int cubicSegs, List<Offset> c1, List<Offset> c2) {
  if (cubicSegs > 0) {
    for (var i = 0; i < cubicSegs; i++) {
      path.cubicTo(c1[i].dx, c1[i].dy, c2[i].dx, c2[i].dy, pts[i + 1].dx, pts[i + 1].dy);
    }
  } else {
    for (var i = 1; i < pts.length; i++) { path.lineTo(pts[i].dx, pts[i].dy); }
  }
}

void _sampleCubicsInto(List<Offset> pts, int cubicSegs, List<Offset> c1, List<Offset> c2, List<Offset> out) {
  out
    ..clear()
    ..add(pts.first);
  for (var i = 0; i < cubicSegs; i++) {
    final p0 = pts[i], p1 = pts[i + 1], a = c1[i], b = c2[i];
    for (var s = 1; s <= 4; s++) {
      final t = s * 0.25, u = 1.0 - t;
      out.add(Offset(
        u*u*u*p0.dx + 3*u*u*t*a.dx + 3*u*t*t*b.dx + t*t*t*p1.dx,
        u*u*u*p0.dy + 3*u*u*t*a.dy + 3*u*t*t*b.dy + t*t*t*p1.dy,
      ));
    }
  }
}

extension _NvChartPainterRefs on NvChartPainter {
  void _ensureCartesianCache(NvChartSpecData spec, ChartPlotRect plot, bool needBars) {
    if (identical(_cachedSpec, spec) && _cachedPlot == plot && _cachedAxis != null) {
      if (needBars && _cachedBars == null) {
        _cachedBars = computeChartBars(spec, plot, _cachedAxis!, axis2: _cachedAxis2);
      }
      return;
    }
    _cachedSpec = spec;
    _cachedPlot = plot;
    _cachedAxis = computeChartValueAxisFor(spec, secondary: false);
    _cachedAxis2 = spec.hasSecondaryYAxis ? computeChartValueAxisFor(spec, secondary: true) : null;
    _cachedBars = needBars ? computeChartBars(spec, plot, _cachedAxis!, axis2: _cachedAxis2) : null;
    _cartesianCacheRebuilds++;
  }

  void _paintBars(
    Canvas canvas,
    NvChartSpecData spec,
    NvChartPalette pal,
    ChartPlotRect plot,
    NvChartSelection? selected,
  ) {
    _ensureCartesianCache(spec, plot, true);
    final axis = _cachedAxis!;
    final axis2 = _cachedAxis2;
    final hasBars = spec.kind != NvChartKind.composed || spec.series.any((s) => s.isBarInComposed);
    _paintAxes(canvas, spec, pal, plot, axis, hasBars);
    final focusColor = NvChartPainter._color(pal, NvChartColorSlot.focus);
    for (final b in _cachedBars!) {
      if (b.rect.w <= 0.0 || b.rect.h <= 0.0) continue;
      final rx = math.min(math.min(b.rect.w, b.rect.h), 3.0);
      final rr = RRect.fromRectAndRadius(Rect.fromLTWH(b.rect.x, b.rect.y, b.rect.w, b.rect.h), Radius.circular(rx));
      _fill.color = NvChartPainter._color(pal, b.colorSlot);
      canvas.drawRRect(rr, _fill);
      if (selected != null && selected.groupIdx == b.seriesIdx && selected.itemIdx == b.pointIdx) {
        _stroke
          ..color = focusColor
          ..strokeWidth = 2.25;
        canvas.drawRRect(rr, _stroke);
      }
    }
    if (spec.kind != NvChartKind.composed) {
      _paintReferenceLinesExt(canvas, spec, pal, plot, axis, axis2);
    }
  }

  void _paintReferenceLinesExt(
    Canvas canvas,
    NvChartSpecData spec,
    NvChartPalette pal,
    ChartPlotRect plot,
    ChartAxisLayout axis, [
    ChartAxisLayout? axis2,
  ]) {
    for (final r in spec.referenceLines) {
      if ((r.axis != chartAxisY && r.axis != chartAxisY2) || !r.value.isFinite) continue;
      final ax = (r.axis == chartAxisY2 && axis2 != null) ? axis2 : axis;
      final color = NvChartPainter._color(pal, r.colorSlot);
      _stroke
        ..color = color
        ..strokeWidth = 1.5;
      if (isHorizontalBarChart(spec)) {
        final x = plot.x + ax.map(r.value) * plot.w;
        final a = Offset(x, plot.y);
        final b = Offset(x, plot.bottom);
        r.dashed ? _drawDashedLine(canvas, a, b, 5.0, 4.0) : canvas.drawLine(a, b, _stroke);
        if (r.label.isNotEmpty) {
          NvChartPainter._paintText(
            canvas,
            r.label,
            color,
            10.0,
            (_) => Offset(math.min(x + 4.0, plot.right - 40.0), plot.y + 2.0),
            fontWeight: FontWeight.w500,
          );
        }
      } else {
        final y = plot.bottom - ax.map(r.value) * plot.h;
        final a = Offset(plot.x, y);
        final b = Offset(plot.right, y);
        r.dashed ? _drawDashedLine(canvas, a, b, 5.0, 4.0) : canvas.drawLine(a, b, _stroke);
        if (r.label.isNotEmpty) {
          NvChartPainter._paintText(
            canvas,
            r.label,
            color,
            10.0,
            (sz) => Offset(math.max(plot.x, plot.right - 4.0 - sz.width), math.max(plot.y, y - sz.height - 2.0)),
            fontWeight: FontWeight.w500,
          );
        }
      }
    }
  }
}
