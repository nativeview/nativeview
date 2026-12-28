/// Flutter [Canvas] chart renderer supporting all 10 [NvChartKind] visualizations matching
/// `nativeview-charts-skia` geometry, palette slots, axes, reference lines, treemaps, and heatmaps.
library;

import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:nativeview_charts_dart/nativeview_charts_dart.dart';
import 'package:nativeview_flutter/web.dart' show nvColor;

part 'painter_pie.dart';

final class NvChartPainter {
  NvChartPainter();

  final Paint _fill = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = true;

  final Paint _stroke = Paint()
    ..style = PaintingStyle.stroke
    ..strokeCap = StrokeCap.round
    ..strokeJoin = StrokeJoin.round
    ..isAntiAlias = true;

  final Path _linePath = Path();
  final Path _areaPath = Path();
  final List<Offset> _pts = <Offset>[];
  final List<double> _cubicH = <double>[];
  final List<double> _cubicD = <double>[];
  final List<double> _cubicM = <double>[];
  final List<Offset> _cubicC1 = <Offset>[];
  final List<Offset> _cubicC2 = <Offset>[];
  final List<Offset> _sampled = <Offset>[];
  NvChartSpecData? _cachedSpec;
  ChartPlotRect? _cachedPlot;
  ChartAxisLayout? _cachedAxis;
  ChartAxisLayout? _cachedAxis2;
  List<ChartBarRect>? _cachedBars;
  int _cartesianCacheRebuilds = 0;

  /// Number of Cartesian axis/bar cache rebuilds (for steady-state reuse tests).
  int get debugCartesianCacheRebuilds => _cartesianCacheRebuilds;

  static Color _color(NvChartPalette pal, NvChartColorSlot slot, [double alphaScale = 1.0]) {
    final packed = pal.colorRgba(slot);
    if (alphaScale >= 0.999) {
      return nvColor(packed);
    }
    final a = ((((packed >>> 24) & 0xFF) * alphaScale).round()).clamp(0, 255);
    return nvColor((packed & 0x00FFFFFF) | (a << 24));
  }

  /// Paints [spec] with [palette] inside [bounds] on [canvas], clipped by [borderRadius],
  /// optionally highlighting [selected] treemap tile or heatmap cell.
  void paint(
    Canvas canvas,
    Rect bounds,
    NvChartSpecData spec,
    NvChartPalette palette, {
    double borderRadius = 0.0,
    NvChartSelection? selected,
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

      _fill.color = _color(palette, NvChartColorSlot.bg);
      canvas.drawRRect(
        RRect.fromRectAndRadius(Rect.fromLTWH(0, 0, frame.width, frame.height), const Radius.circular(6.0)),
        _fill,
      );

      if (frame.legendY case final ly?) {
        _paintLegend(canvas, spec, palette, plot.x, ly, frame.width);
      }

      switch (spec.kind) {
        case NvChartKind.bar || NvChartKind.stackedBar || NvChartKind.composed:
          _paintBars(canvas, spec, palette, plot, selected);
          if (spec.kind == NvChartKind.composed) _paintLines(canvas, spec, palette, plot, selected);
        case NvChartKind.line || NvChartKind.area || NvChartKind.sparkline:
          _paintLines(canvas, spec, palette, plot, selected);
        case NvChartKind.pie || NvChartKind.donut:
          _paintPieOrDonutSlices(canvas, spec, palette, plot, _fill, _stroke, selected, _color);
        case NvChartKind.treemap:
          _paintTreemap(canvas, spec, palette, plot, selected);
        case NvChartKind.heatmap:
          _paintHeatmap(canvas, spec, palette, plot, selected);
      }
    } finally {
      canvas.restore();
    }
  }

  static T _withText<T>(
    String text,
    Color color,
    double fontSize,
    T Function(TextPainter tp) body, {
    FontWeight fontWeight = FontWeight.w400,
    double? maxWidth,
  }) {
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
      return body(tp);
    } finally {
      tp.dispose();
    }
  }

  static Size _paintText(
    Canvas canvas,
    String text,
    Color color,
    double fontSize,
    Offset Function(Size size) position, {
    FontWeight fontWeight = FontWeight.w400,
    double? maxWidth,
  }) {
    if (text.isEmpty) return Size.zero;
    return _withText(
      text,
      color,
      fontSize,
      (tp) {
        tp.paint(canvas, position(tp.size));
        return tp.size;
      },
      fontWeight: fontWeight,
      maxWidth: maxWidth,
    );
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

  void _paintLegend(Canvas canvas, NvChartSpecData spec, NvChartPalette pal, double startX, double y, double w) {
    var cx = startX;
    final textColor = _color(pal, NvChartColorSlot.textMuted);
    void item(String name, NvChartColorSlot slot) {
      if (name.isEmpty || cx > w - 16.0) return;
      _fill.color = _color(pal, slot);
      canvas.drawRRect(RRect.fromRectAndRadius(Rect.fromLTWH(cx, y - 4.0, 8.0, 8.0), const Radius.circular(2.0)), _fill);
      cx += 12.0;
      cx += _paintText(canvas, name, textColor, 11.0, (sz) => Offset(cx, y - sz.height * 0.5), fontWeight: FontWeight.w500).width + 14.0;
    }
    if ((spec.kind == NvChartKind.pie || spec.kind == NvChartKind.donut) && spec.series.isNotEmpty) {
      final pts = spec.series.first.points;
      for (var i = 0; i < pts.length; i++) {
        final lbl = pts[i].label.isNotEmpty ? pts[i].label : (i < spec.xLabels.length ? spec.xLabels[i] : '');
        item(lbl, pts[i].colorSlot ?? NvChartColorSlot.values[i % 6]);
      }
    } else {
      for (final s in spec.series) {
        item(s.name, s.colorSlot);
      }
    }
  }

  void _paintAxes(
    Canvas canvas,
    NvChartSpecData spec,
    NvChartPalette pal,
    ChartPlotRect plot,
    ChartAxisLayout axis,
    bool isBar,
  ) {
    final gridColor = _color(pal, NvChartColorSlot.grid);
    final axisColor = _color(pal, NvChartColorSlot.axis);
    final muted = _color(pal, NvChartColorSlot.textMuted);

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
          _paintText(canvas, tick.label, muted, 10.0, (sz) => Offset(x - sz.width * 0.5, plot.bottom + 4.0));
        }
      }
      if (spec.showAxes) {
        final cats = chartCategoryCount(spec);
        final slotH = cats > 0 ? plot.h / cats : plot.h;
        for (var ci = 0; ci < spec.xLabels.length; ci++) {
          final short = truncateChartLabel(spec.xLabels[ci], 12);
          _paintText(
            canvas,
            short,
            muted,
            11.0,
            (sz) => Offset(math.max(2.0, plot.x - 8.0 - sz.width), plot.y + (ci + 0.5) * slotH - sz.height * 0.5),
          );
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
        _paintText(
          canvas,
          tick.label,
          muted,
          10.0,
          (sz) => Offset(math.max(2.0, plot.x - 8.0 - sz.width), y - sz.height * 0.5),
        );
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
        _paintText(
          canvas,
          lbl,
          muted,
          10.0,
          (sz) {
            final double tx = !isBar && i == 0
                ? cx
                : !isBar && i + 1 == cats
                    ? math.max(plot.x, cx - sz.width)
                    : (cx - sz.width * 0.5).clamp(plot.x, math.max(plot.x, plot.right - sz.width)).toDouble();
            return Offset(tx, plot.bottom + 4.0);
          },
        );
      }
      _paintAxisTitles(canvas, spec, pal, plot);
    }
  }

  void _paintAxisTitles(Canvas canvas, NvChartSpecData spec, NvChartPalette pal, ChartPlotRect plot) {
    final muted = _color(pal, NvChartColorSlot.textMuted);
    if (spec.xTitle.isNotEmpty) {
      _paintText(
        canvas,
        spec.xTitle,
        muted,
        11.0,
        (sz) => Offset(plot.x + (plot.w - sz.width) * 0.5, plot.bottom + 20.0),
        fontWeight: FontWeight.w500,
      );
    }
    if (spec.yTitle.isNotEmpty) {
      canvas.save();
      try {
        canvas.translate(13.0, plot.y + plot.h * 0.5);
        canvas.rotate(-math.pi * 0.5);
        _paintText(canvas, spec.yTitle, muted, 11.0, (sz) => Offset(-sz.width * 0.5, -sz.height * 0.5), fontWeight: FontWeight.w500);
      } finally {
        canvas.restore();
      }
    }
    if (spec.y2Title.isNotEmpty && spec.hasSecondaryYAxis) {
      canvas.save();
      try {
        canvas.translate(plot.right + 44.0, plot.y + plot.h * 0.5);
        canvas.rotate(-math.pi * 0.5);
        _paintText(canvas, spec.y2Title, muted, 11.0, (sz) => Offset(-sz.width * 0.5, -sz.height * 0.5), fontWeight: FontWeight.w500);
      } finally {
        canvas.restore();
      }
    }
  }

  void _paintLines(
    Canvas canvas,
    NvChartSpecData spec,
    NvChartPalette pal,
    ChartPlotRect plot,
    NvChartSelection? selected,
  ) {
    _ensureCartesianCache(spec, plot, false);
    final axis = _cachedAxis!;
    final axis2 = _cachedAxis2;
    final composed = spec.kind == NvChartKind.composed;
    if (spec.kind != NvChartKind.sparkline && !composed) {
      _paintAxes(canvas, spec, pal, plot, axis, false);
    }
    if (composed && spec.showAxes && axis2 != null) {
      final muted = _color(pal, NvChartColorSlot.textMuted);
      for (final tk in axis2.ticks) {
        final y = plot.bottom - tk.position * plot.h;
        _paintText(canvas, tk.label, muted, 10.0, (sz) => Offset(plot.right + 4.0, y - sz.height * 0.5));
      }
    }
    final cats = chartCategoryCount(spec);
    final hasBars = composed && spec.series.any((s) => s.isBarInComposed);
    final strokeW = spec.kind == NvChartKind.sparkline ? 1.75 : 2.0;
    final focusColor = _color(pal, NvChartColorSlot.focus);
    final surfaceColor = _color(pal, NvChartColorSlot.surface);

    for (var si = 0; si < spec.series.length; si++) {
      final s = spec.series[si];
      if (composed && s.isBarInComposed) continue;
      final ax = (composed && s.secondaryAxis && axis2 != null) ? axis2 : axis;
      _pts.clear();
      Offset? selPt;
      final count = math.max(cats, s.points.length);
      for (var i = 0; i < s.points.length; i++) {
        final y = s.points[i].y;
        if (!y.isFinite || (ax.scale == NvChartAxisScale.log10 && y <= 0.0)) continue;
        final px = hasBars ? (plot.x + (i + 0.5) * (plot.w / math.max(cats, 1))) : chartLineXAt(i, count, plot);
        final pt = Offset(px, plot.bottom - ax.map(y) * plot.h);
        _pts.add(pt);
        if (selected != null && selected.groupIdx == si && selected.itemIdx == i) selPt = pt;
      }
      if (_pts.isEmpty) continue;
      final color = _color(pal, s.colorSlot);
      final cubicSegs = (s.smooth && _pts.length >= 3)
          ? _computeMonotoneCubicsInto(_pts, _cubicH, _cubicD, _cubicM, _cubicC1, _cubicC2)
          : 0;
      if ((spec.kind == NvChartKind.area || s.seriesKind == 4 || s.areaFill) && _pts.length >= 2) {
        _areaPath
          ..reset()
          ..moveTo(_pts.first.dx, plot.bottom)
          ..lineTo(_pts.first.dx, _pts.first.dy);
        _appendPolyline(_areaPath, _pts, cubicSegs, _cubicC1, _cubicC2);
        _areaPath
          ..lineTo(_pts.last.dx, plot.bottom)
          ..close();
        _fill.color = _color(pal, s.colorSlot, 0.16);
        canvas.drawPath(_areaPath, _fill);
      }
      if (_pts.length >= 2) {
        _stroke
          ..color = color
          ..strokeWidth = strokeW;
        if (s.dashed) {
          final List<Offset> sampled;
          if (cubicSegs > 0) {
            _sampleCubicsInto(_pts, cubicSegs, _cubicC1, _cubicC2, _sampled);
            sampled = _sampled;
          } else {
            sampled = _pts;
          }
          for (var i = 1; i < sampled.length; i++) {
            _drawDashedLine(canvas, sampled[i - 1], sampled[i], 5.0, 3.0);
          }
        } else {
          _linePath
            ..reset()
            ..moveTo(_pts.first.dx, _pts.first.dy);
          _appendPolyline(_linePath, _pts, cubicSegs, _cubicC1, _cubicC2);
          canvas.drawPath(_linePath, _stroke);
        }
      } else {
        _fill.color = color;
        canvas.drawCircle(_pts.first, 3.0, _fill);
      }
      if (selPt != null) {
        _fill.color = focusColor;
        canvas.drawCircle(selPt, 5.0, _fill);
        _fill.color = surfaceColor;
        canvas.drawCircle(selPt, 2.5, _fill);
      }
    }
    if (spec.kind != NvChartKind.sparkline) {
      _paintReferenceLinesExt(canvas, spec, pal, plot, axis, axis2);
    }
  }

  void _paintTreemap(
    Canvas canvas,
    NvChartSpecData spec,
    NvChartPalette pal,
    ChartPlotRect plot,
    NvChartSelection? selected,
  ) {
    final layout = computeChartTreemap(spec, plot.w, plot.h);
    final surfaceColor = _color(pal, NvChartColorSlot.surface);
    final gridColor = _color(pal, NvChartColorSlot.grid);
    final textColor = _color(pal, NvChartColorSlot.text);
    final mutedColor = _color(pal, NvChartColorSlot.textMuted);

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
        final maxH = math.max(1.0, hh - 2.0);
        final pillH = math.max(math.min(10.0, maxH), math.min(math.min(hh - 4.0, 18.0), maxH));
        final pillY = hy + math.max(0.0, (hh - pillH) * 0.5);
        _withText(
          lbl,
          textColor,
          10.0,
          (tp) {
            final sz = tp.size;
            final pillW = math.min(sz.width + 14.0, math.max(20.0, hw - 6.0));
            final pillRect = Rect.fromLTWH(hx + 4.0, pillY, pillW, pillH);
            _fill.color = _color(pal, g.group.colorSlot, 0.20);
            canvas.drawRRect(RRect.fromRectAndRadius(pillRect, Radius.circular(pillH * 0.5)), _fill);
            canvas.save();
            try {
              canvas.clipRect(pillRect);
              tp.paint(canvas, Offset(hx + 11.0, pillY + (pillH - sz.height) * 0.5));
            } finally {
              canvas.restore();
            }
          },
          fontWeight: FontWeight.w600,
        );
      }
    }

    for (final tile in layout.tiles) {
      final tx = plot.x + tile.normRect.x * plot.w;
      final ty = plot.y + tile.normRect.y * plot.h;
      final tw = tile.normRect.w * plot.w;
      final th = tile.normRect.h * plot.h;
      if (tw < 1.0 || th < 1.0) continue;
      final isSelected = selected != null &&
          tile.groupIdx >= 0 &&
          tile.groupIdx <= 0xFFFF &&
          tile.itemIdx >= 0 &&
          tile.itemIdx <= 0xFFFF &&
          selected.groupIdx == tile.groupIdx &&
          selected.itemIdx == tile.itemIdx;
      final rect = Rect.fromLTWH(tx, ty, tw, th);
      final rr = RRect.fromRectAndRadius(rect, const Radius.circular(4.0));
      _fill.color = _color(pal, tile.item.colorSlot, isSelected ? 0.38 : 0.22);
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
      if (isSelected) {
        _stroke
          ..color = _color(pal, NvChartColorSlot.focus)
          ..strokeWidth = 2.25;
      } else {
        _stroke
          ..color = _color(pal, tile.item.colorSlot, 0.75)
          ..strokeWidth = 1.0;
      }
      canvas.drawRRect(rr, _stroke);
      if (tile.showLabel || tile.showDetail) {
        canvas.save();
        try {
          canvas.clipRect(rect);
          if (tile.showLabel) {
            final maxLabelC = math.max(1, ((tw - 10.0) / 6.5).floor());
            _paintText(
              canvas,
              truncateChartLabel(tile.item.label, maxLabelC),
              textColor,
              11.0,
              (_) => Offset(tx + 6.0, ty + 4.0),
              fontWeight: FontWeight.w600,
            );
          }
          if (tile.showDetail) {
            final maxDetailC = math.max(1, ((tw - 10.0) / 6.0).floor());
            _paintText(
              canvas,
              truncateChartLabel(tile.item.detail, maxDetailC),
              mutedColor,
              10.0,
              (_) => Offset(tx + 6.0, ty + 18.0),
            );
          }
        } finally {
          canvas.restore();
        }
      }
    }
  }

  void _paintHeatmap(
    Canvas canvas,
    NvChartSpecData spec,
    NvChartPalette pal,
    ChartPlotRect plot,
    NvChartSelection? selected,
  ) {
    final layout = computeChartHeatmap(spec, plot);
    if (layout.rows == 0 || layout.cols == 0) return;
    final muted = _color(pal, NvChartColorSlot.textMuted);
    final textColor = _color(pal, NvChartColorSlot.text);

    for (var ri = 0; ri < math.min(spec.yLabels.length, layout.rows); ri++) {
      final short = truncateChartLabel(spec.yLabels[ri], 10);
      _paintText(
        canvas,
        short,
        muted,
        10.0,
        (sz) => Offset(
          math.max(2.0, plot.x - 8.0 - sz.width),
          plot.y + ri * (layout.cellH + layout.gap) + (layout.cellH - sz.height) * 0.5,
        ),
      );
    }
    for (var ci = 0; ci < math.min(spec.xLabels.length, layout.cols); ci++) {
      final short = truncateChartLabel(spec.xLabels[ci], 8);
      _paintText(
        canvas,
        short,
        muted,
        10.0,
        (sz) => Offset(
          plot.x + ci * (layout.cellW + layout.gap) + (layout.cellW - sz.width) * 0.5,
          plot.bottom + 4.0,
        ),
      );
    }
    for (final c in layout.cells) {
      final isSelected = selected != null &&
          c.cell.row >= 0 &&
          c.cell.row <= 0xFFFF &&
          c.cell.col >= 0 &&
          c.cell.col <= 0xFFFF &&
          selected.groupIdx == c.cell.row &&
          selected.itemIdx == c.cell.col;
      final rect = Rect.fromLTWH(c.rect.x, c.rect.y, c.rect.w, c.rect.h);
      final rr = RRect.fromRectAndRadius(rect, const Radius.circular(4.0));
      _fill.color = _color(pal, c.cell.colorSlot, isSelected ? 0.42 : 0.28);
      canvas.drawRRect(rr, _fill);
      if (isSelected) {
        _stroke
          ..color = _color(pal, NvChartColorSlot.focus)
          ..strokeWidth = 2.25;
      } else {
        _stroke
          ..color = _color(pal, c.cell.colorSlot, 0.80)
          ..strokeWidth = 1.0;
      }
      canvas.drawRRect(rr, _stroke);
      if (c.cell.label.isNotEmpty && c.rect.w >= 26.0 && c.rect.h >= 18.0) {
        final maxC = math.max(1, ((c.rect.w - 6.0) / 6.0).floor());
        final short = truncateChartLabel(c.cell.label, maxC);
        _paintText(
          canvas,
          short,
          textColor,
          10.0,
          (sz) => Offset(
            c.rect.x + (c.rect.w - sz.width) * 0.5,
            c.rect.y + (c.rect.h - sz.height) * 0.5,
          ),
          fontWeight: FontWeight.w600,
        );
      }
    }
    _paintAxisTitles(canvas, spec, pal, plot);
  }
}
