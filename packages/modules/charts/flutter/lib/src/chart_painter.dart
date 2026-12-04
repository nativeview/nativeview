/// Flutter [Canvas] chart renderer supporting all 7 [NveChartKind] visualizations matching
/// `nve-charts-skia` geometry, palette slots, axes, reference lines, treemaps, and heatmaps.
library;

import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:nve_charts_dart/nve_charts_dart.dart';
import 'package:nve_flutter/nve_flutter.dart' show nveColor;

final class NveChartPainter {
  NveChartPainter();

  final Paint _fill = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = true;

  final Paint _stroke = Paint()
    ..style = PaintingStyle.stroke
    ..strokeCap = StrokeCap.round
    ..strokeJoin = StrokeJoin.round
    ..isAntiAlias = true;

  static Color _color(NveChartPalette pal, NveChartColorSlot slot, [double alphaScale = 1.0]) {
    final packed = pal.colorRgba(slot);
    if (alphaScale >= 0.999) {
      return nveColor(packed);
    }
    final a = ((((packed >>> 24) & 0xFF) * alphaScale).round()).clamp(0, 255);
    return nveColor((packed & 0x00FFFFFF) | (a << 24));
  }

  /// Paints [spec] with [palette] inside [bounds] on [canvas], clipped by [borderRadius].
  void paint(
    Canvas canvas,
    Rect bounds,
    NveChartSpecData spec,
    NveChartPalette palette, {
    double borderRadius = 0.0,
  }) {
    if (!bounds.width.isFinite ||
        !bounds.height.isFinite ||
        bounds.width <= 0.0 ||
        bounds.height <= 0.0) {
      return;
    }

    final frame = computeChartFrame(spec, bounds.width, bounds.height);
    final plot = frame.plot;

    canvas.save();
    try {
      if (borderRadius > 0.0) {
        canvas.clipRRect(RRect.fromRectAndRadius(bounds, Radius.circular(borderRadius)));
      } else {
        canvas.clipRect(bounds);
      }
      canvas.translate(bounds.left, bounds.top);

      _fill.color = _color(palette, NveChartColorSlot.bg);
      canvas.drawRRect(
        RRect.fromRectAndRadius(Rect.fromLTWH(0, 0, frame.width, frame.height), const Radius.circular(6.0)),
        _fill,
      );

      if (frame.legendY case final ly?) {
        _paintLegend(canvas, spec, palette, plot.x, ly, frame.width);
      }

      switch (spec.kind) {
        case NveChartKind.bar || NveChartKind.stackedBar:
          _paintBars(canvas, spec, palette, plot);
        case NveChartKind.line || NveChartKind.area || NveChartKind.sparkline:
          _paintLines(canvas, spec, palette, plot);
        case NveChartKind.treemap:
          _paintTreemap(canvas, spec, palette, plot);
        case NveChartKind.heatmap:
          _paintHeatmap(canvas, spec, palette, plot);
      }
    } finally {
      canvas.restore();
    }
  }

  static Size _drawText(
    Canvas canvas,
    String text,
    double x,
    double y,
    Color color,
    double fontSize, {
    FontWeight fontWeight = FontWeight.w400,
    double? maxWidth,
  }) {
    if (text.isEmpty) return Size.zero;
    final tp = TextPainter(
      text: TextSpan(
        text: text,
        style: TextStyle(color: color, fontSize: fontSize, fontWeight: fontWeight),
      ),
      textDirection: TextDirection.ltr,
      maxLines: 1,
    );
    try {
      tp.layout(maxWidth: maxWidth ?? double.infinity);
      tp.paint(canvas, Offset(x, y));
      return tp.size;
    } finally {
      tp.dispose();
    }
  }

  static Size _measureText(String text, double fontSize, {FontWeight fontWeight = FontWeight.w400}) {
    if (text.isEmpty) return Size.zero;
    final tp = TextPainter(
      text: TextSpan(
        text: text,
        style: TextStyle(fontSize: fontSize, fontWeight: fontWeight),
      ),
      textDirection: TextDirection.ltr,
      maxLines: 1,
    );
    try {
      tp.layout();
      return tp.size;
    } finally {
      tp.dispose();
    }
  }

  void _drawDashedLine(Canvas canvas, Offset a, Offset b, double dashLen, double gapLen) {
    final dx = b.dx - a.dx;
    final dy = b.dy - a.dy;
    final total = math.sqrt(dx * dx + dy * dy);
    if (total <= 1e-6) return;
    final ux = dx / total;
    final uy = dy / total;
    var dist = 0.0;
    while (dist < total) {
      final end = math.min(dist + dashLen, total);
      canvas.drawLine(
        Offset(a.dx + ux * dist, a.dy + uy * dist),
        Offset(a.dx + ux * end, a.dy + uy * end),
        _stroke,
      );
      dist += dashLen + gapLen;
    }
  }

  void _paintLegend(Canvas canvas, NveChartSpecData spec, NveChartPalette pal, double startX, double y, double w) {
    var cx = startX;
    final textColor = _color(pal, NveChartColorSlot.textMuted);
    for (final s in spec.series) {
      if (s.name.isEmpty || cx > w - 16.0) continue;
      _fill.color = _color(pal, s.colorSlot);
      canvas.drawRRect(
        RRect.fromRectAndRadius(Rect.fromLTWH(cx, y - 4.0, 8.0, 8.0), const Radius.circular(2.0)),
        _fill,
      );
      cx += 12.0;
      final sz = _measureText(s.name, 11.0, fontWeight: FontWeight.w500);
      _drawText(canvas, s.name, cx, y - sz.height * 0.5, textColor, 11.0, fontWeight: FontWeight.w500);
      cx += sz.width + 14.0;
    }
  }

  void _paintAxes(
    Canvas canvas,
    NveChartSpecData spec,
    NveChartPalette pal,
    ChartPlotRect plot,
    ChartAxisLayout axis,
    bool isBar,
  ) {
    final gridColor = _color(pal, NveChartColorSlot.grid);
    final axisColor = _color(pal, NveChartColorSlot.axis);
    final muted = _color(pal, NveChartColorSlot.textMuted);

    if (spec.horizontal && isBar) {
      for (final tick in axis.ticks) {
        final x = plot.x + tick.position * plot.w;
        if (spec.showGrid) {
          _stroke
            ..color = gridColor
            ..strokeWidth = 1.0;
          canvas.drawLine(Offset(x, plot.y), Offset(x, plot.bottom), _stroke);
        }
        if (spec.showAxes) {
          final sz = _measureText(tick.label, 10.0);
          _drawText(canvas, tick.label, x - sz.width * 0.5, plot.bottom + 4.0, muted, 10.0);
        }
      }
      if (spec.showAxes) {
        final cats = chartCategoryCount(spec);
        final slotH = cats > 0 ? plot.h / cats : plot.h;
        for (var ci = 0; ci < spec.xLabels.length; ci++) {
          final short = truncateChartLabel(spec.xLabels[ci], 12);
          final sz = _measureText(short, 11.0);
          final cy = plot.y + (ci + 0.5) * slotH - sz.height * 0.5;
          _drawText(canvas, short, math.max(2.0, plot.x - 8.0 - sz.width), cy, muted, 11.0);
        }
        _paintAxisTitles(canvas, spec, pal, plot);
      }
      return;
    }

    for (final tick in axis.ticks) {
      final y = plot.bottom - tick.position * plot.h;
      if (spec.showGrid) {
        _stroke
          ..color = gridColor
          ..strokeWidth = 1.0;
        canvas.drawLine(Offset(plot.x, y), Offset(plot.right, y), _stroke);
      }
      if (spec.showAxes) {
        final sz = _measureText(tick.label, 10.0);
        _drawText(canvas, tick.label, math.max(2.0, plot.x - 8.0 - sz.width), y - sz.height * 0.5, muted, 10.0);
      }
    }

    if (spec.showAxes) {
      _stroke
        ..color = axisColor
        ..strokeWidth = 1.0;
      canvas.drawLine(Offset(plot.x, plot.bottom), Offset(plot.right, plot.bottom), _stroke);
      final cats = chartCategoryCount(spec);
      for (final i in selectChartXTickIndices(cats, plot.w, 64.0)) {
        if (i >= spec.xLabels.length || spec.xLabels[i].isEmpty) continue;
        final lbl = spec.xLabels[i];
        final cx = isBar
            ? plot.x + (i + 0.5) * (plot.w / math.max(1, cats))
            : chartLineXAt(i, cats, plot);
        final sz = _measureText(lbl, 10.0);
        final double tx = !isBar && i == 0
            ? cx
            : !isBar && i + 1 == cats
                ? math.max(plot.x, cx - sz.width)
                : (cx - sz.width * 0.5).clamp(plot.x, math.max(plot.x, plot.right - sz.width)).toDouble();
        _drawText(canvas, lbl, tx, plot.bottom + 4.0, muted, 10.0);
      }
      _paintAxisTitles(canvas, spec, pal, plot);
    }
  }

  void _paintAxisTitles(Canvas canvas, NveChartSpecData spec, NveChartPalette pal, ChartPlotRect plot) {
    final muted = _color(pal, NveChartColorSlot.textMuted);
    if (spec.xTitle.isNotEmpty) {
      final sz = _measureText(spec.xTitle, 11.0, fontWeight: FontWeight.w500);
      _drawText(canvas, spec.xTitle, plot.x + (plot.w - sz.width) * 0.5, plot.bottom + 20.0, muted, 11.0,
          fontWeight: FontWeight.w500);
    }
    if (spec.yTitle.isNotEmpty) {
      final sz = _measureText(spec.yTitle, 11.0, fontWeight: FontWeight.w500);
      canvas.save();
      try {
        canvas.translate(13.0, plot.y + plot.h * 0.5);
        canvas.rotate(-math.pi * 0.5);
        _drawText(canvas, spec.yTitle, -sz.width * 0.5, -sz.height * 0.5, muted, 11.0, fontWeight: FontWeight.w500);
      } finally {
        canvas.restore();
      }
    }
  }

  void _paintReferenceLines(
    Canvas canvas,
    NveChartSpecData spec,
    NveChartPalette pal,
    ChartPlotRect plot,
    ChartAxisLayout axis,
  ) {
    for (final r in spec.referenceLines) {
      if (r.axis != chartAxisY || !r.value.isFinite) continue;
      final color = _color(pal, r.colorSlot);
      _stroke
        ..color = color
        ..strokeWidth = 1.5;
      if (isHorizontalBarChart(spec)) {
        final x = plot.x + axis.map(r.value) * plot.w;
        final a = Offset(x, plot.y);
        final b = Offset(x, plot.bottom);
        r.dashed ? _drawDashedLine(canvas, a, b, 5.0, 4.0) : canvas.drawLine(a, b, _stroke);
        if (r.label.isNotEmpty) {
          _drawText(canvas, r.label, math.min(x + 4.0, plot.right - 40.0), plot.y + 2.0, color, 10.0,
              fontWeight: FontWeight.w500);
        }
      } else {
        final y = plot.bottom - axis.map(r.value) * plot.h;
        final a = Offset(plot.x, y);
        final b = Offset(plot.right, y);
        r.dashed ? _drawDashedLine(canvas, a, b, 5.0, 4.0) : canvas.drawLine(a, b, _stroke);
        if (r.label.isNotEmpty) {
          final sz = _measureText(r.label, 10.0, fontWeight: FontWeight.w500);
          _drawText(canvas, r.label, math.max(plot.x, plot.right - 4.0 - sz.width),
              math.max(plot.y, y - sz.height - 2.0), color, 10.0,
              fontWeight: FontWeight.w500);
        }
      }
    }
  }

  void _paintBars(Canvas canvas, NveChartSpecData spec, NveChartPalette pal, ChartPlotRect plot) {
    final axis = computeChartValueAxis(spec);
    _paintAxes(canvas, spec, pal, plot, axis, true);
    for (final b in computeChartBars(spec, plot, axis)) {
      if (b.rect.w <= 0.0 || b.rect.h <= 0.0) continue;
      final rx = math.min(math.min(b.rect.w, b.rect.h), 3.0);
      _fill.color = _color(pal, b.colorSlot);
      canvas.drawRRect(
        RRect.fromRectAndRadius(Rect.fromLTWH(b.rect.x, b.rect.y, b.rect.w, b.rect.h), Radius.circular(rx)),
        _fill,
      );
    }
    _paintReferenceLines(canvas, spec, pal, plot, axis);
  }

  void _paintLines(Canvas canvas, NveChartSpecData spec, NveChartPalette pal, ChartPlotRect plot) {
    final axis = computeChartValueAxis(spec);
    if (spec.kind != NveChartKind.sparkline) {
      _paintAxes(canvas, spec, pal, plot, axis, false);
    }
    final cats = chartCategoryCount(spec);
    final strokeW = spec.kind == NveChartKind.sparkline ? 1.75 : 2.0;

    for (final s in spec.series) {
      final pts = <Offset>[];
      final count = math.max(cats, s.points.length);
      for (var i = 0; i < s.points.length; i++) {
        final y = s.points[i].y;
        if (!y.isFinite) continue;
        pts.add(Offset(chartLineXAt(i, count, plot), plot.bottom - axis.map(y) * plot.h));
      }
      if (pts.isEmpty) continue;
      final color = _color(pal, s.colorSlot);
      if ((spec.kind == NveChartKind.area || s.areaFill) && pts.length >= 2) {
        final area = Path()..moveTo(pts.first.dx, plot.bottom);
        for (final pt in pts) {
          area.lineTo(pt.dx, pt.dy);
        }
        area
          ..lineTo(pts.last.dx, plot.bottom)
          ..close();
        _fill.color = _color(pal, s.colorSlot, 0.16);
        canvas.drawPath(area, _fill);
      }
      if (pts.length >= 2) {
        _stroke
          ..color = color
          ..strokeWidth = strokeW;
        if (s.dashed) {
          for (var i = 1; i < pts.length; i++) {
            _drawDashedLine(canvas, pts[i - 1], pts[i], 5.0, 3.0);
          }
        } else {
          final path = Path()..moveTo(pts.first.dx, pts.first.dy);
          for (var i = 1; i < pts.length; i++) {
            path.lineTo(pts[i].dx, pts[i].dy);
          }
          canvas.drawPath(path, _stroke);
        }
      } else {
        _fill.color = color;
        canvas.drawCircle(pts.first, 3.0, _fill);
      }
    }
    if (spec.kind != NveChartKind.sparkline) {
      _paintReferenceLines(canvas, spec, pal, plot, axis);
    }
  }

  void _paintTreemap(Canvas canvas, NveChartSpecData spec, NveChartPalette pal, ChartPlotRect plot) {
    final layout = computeChartTreemap(spec, plot.w, plot.h);
    final surfaceColor = _color(pal, NveChartColorSlot.surface);
    final gridColor = _color(pal, NveChartColorSlot.grid);
    final textColor = _color(pal, NveChartColorSlot.text);
    final mutedColor = _color(pal, NveChartColorSlot.textMuted);

    for (final g in layout.groups) {
      final gx = plot.x + g.normRect.x * plot.w;
      final gy = plot.y + g.normRect.y * plot.h;
      final gw = g.normRect.w * plot.w;
      final gh = g.normRect.h * plot.h;
      if (gw < 1.0 || gh < 1.0) continue;
      final rr = RRect.fromRectAndRadius(Rect.fromLTWH(gx, gy, gw, gh), const Radius.circular(6.0));
      _fill.color = surfaceColor;
      canvas.drawRRect(rr, _fill);
      _stroke
        ..color = gridColor
        ..strokeWidth = 1.0;
      canvas.drawRRect(rr, _stroke);
      if (g.showHeader) {
        final hx = plot.x + g.headerNormRect.x * plot.w;
        final hy = plot.y + g.headerNormRect.y * plot.h;
        final hw = g.headerNormRect.w * plot.w;
        final hh = g.headerNormRect.h * plot.h;
        final maxC = math.max(1, ((hw - 16.0) / 6.5).floor());
        final lbl = truncateChartLabel(g.group.label, maxC);
        final sz = _measureText(lbl, 10.0, fontWeight: FontWeight.w600);
        final maxH = math.max(1.0, hh - 2.0);
        final pillH = math.max(math.min(10.0, maxH), math.min(math.min(hh - 4.0, 18.0), maxH));
        final pillY = hy + math.max(0.0, (hh - pillH) * 0.5);
        final pillW = math.min(sz.width + 14.0, math.max(20.0, hw - 6.0));
        final pillRect = Rect.fromLTWH(hx + 4.0, pillY, pillW, pillH);
        _fill.color = _color(pal, g.group.colorSlot, 0.20);
        canvas.drawRRect(RRect.fromRectAndRadius(pillRect, Radius.circular(pillH * 0.5)), _fill);
        canvas.save();
        try {
          canvas.clipRect(pillRect);
          _drawText(canvas, lbl, hx + 11.0, pillY + (pillH - sz.height) * 0.5, textColor, 10.0,
              fontWeight: FontWeight.w600);
        } finally {
          canvas.restore();
        }
      }
    }

    for (final tile in layout.tiles) {
      final tx = plot.x + tile.normRect.x * plot.w;
      final ty = plot.y + tile.normRect.y * plot.h;
      final tw = tile.normRect.w * plot.w;
      final th = tile.normRect.h * plot.h;
      if (tw < 1.0 || th < 1.0) continue;
      final rect = Rect.fromLTWH(tx, ty, tw, th);
      final rr = RRect.fromRectAndRadius(rect, const Radius.circular(4.0));
      _fill.color = _color(pal, tile.item.colorSlot, 0.22);
      canvas.drawRRect(rr, _fill);
      if (tile.item.hatched) {
        _stroke
          ..color = _color(pal, tile.item.colorSlot, 0.38)
          ..strokeWidth = 1.5;
        canvas.save();
        try {
          canvas.clipRRect(rr);
          for (var offset = -th; offset < tw + th; offset += 10.0) {
            canvas.drawLine(Offset(tx + offset, ty + th), Offset(tx + offset + th, ty), _stroke);
          }
        } finally {
          canvas.restore();
        }
      }
      _stroke
        ..color = _color(pal, tile.item.colorSlot, 0.75)
        ..strokeWidth = 1.0;
      canvas.drawRRect(rr, _stroke);
      if (tile.showLabel || tile.showDetail) {
        canvas.save();
        try {
          canvas.clipRect(rect);
          final maxC = math.max(1, ((tw - 10.0) / 6.5).floor());
          if (tile.showLabel) {
            _drawText(canvas, truncateChartLabel(tile.item.label, maxC), tx + 6.0, ty + 4.0, textColor, 11.0,
                fontWeight: FontWeight.w600);
          }
          if (tile.showDetail) {
            _drawText(canvas, truncateChartLabel(tile.item.detail, maxC), tx + 6.0, ty + 18.0, mutedColor, 10.0);
          }
        } finally {
          canvas.restore();
        }
      }
    }
  }

  void _paintHeatmap(Canvas canvas, NveChartSpecData spec, NveChartPalette pal, ChartPlotRect plot) {
    final layout = computeChartHeatmap(spec, plot);
    if (layout.rows == 0 || layout.cols == 0) return;
    final muted = _color(pal, NveChartColorSlot.textMuted);
    final textColor = _color(pal, NveChartColorSlot.text);

    for (var ri = 0; ri < math.min(spec.yLabels.length, layout.rows); ri++) {
      final short = truncateChartLabel(spec.yLabels[ri], 10);
      final sz = _measureText(short, 10.0);
      final cy = plot.y + ri * (layout.cellH + layout.gap) + (layout.cellH - sz.height) * 0.5;
      _drawText(canvas, short, math.max(2.0, plot.x - 8.0 - sz.width), cy, muted, 10.0);
    }
    for (var ci = 0; ci < math.min(spec.xLabels.length, layout.cols); ci++) {
      final short = truncateChartLabel(spec.xLabels[ci], 8);
      final sz = _measureText(short, 10.0);
      final cx = plot.x + ci * (layout.cellW + layout.gap) + (layout.cellW - sz.width) * 0.5;
      _drawText(canvas, short, cx, plot.bottom + 4.0, muted, 10.0);
    }
    for (final c in layout.cells) {
      final rect = Rect.fromLTWH(c.rect.x, c.rect.y, c.rect.w, c.rect.h);
      final rr = RRect.fromRectAndRadius(rect, const Radius.circular(4.0));
      _fill.color = _color(pal, c.cell.colorSlot, 0.28);
      canvas.drawRRect(rr, _fill);
      _stroke
        ..color = _color(pal, c.cell.colorSlot, 0.80)
        ..strokeWidth = 1.0;
      canvas.drawRRect(rr, _stroke);
      if (c.cell.label.isNotEmpty && c.rect.w >= 26.0 && c.rect.h >= 18.0) {
        final maxC = math.max(1, ((c.rect.w - 6.0) / 6.0).floor());
        final short = truncateChartLabel(c.cell.label, maxC);
        final sz = _measureText(short, 10.0, fontWeight: FontWeight.w600);
        _drawText(
          canvas,
          short,
          c.rect.x + (c.rect.w - sz.width) * 0.5,
          c.rect.y + (c.rect.h - sz.height) * 0.5,
          textColor,
          10.0,
          fontWeight: FontWeight.w600,
        );
      }
    }
    _paintAxisTitles(canvas, spec, pal, plot);
  }
}
