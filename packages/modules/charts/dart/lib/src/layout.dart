/// Pure-Dart bar, line, Bruls–Huizing–van Wijk squarified treemap, and heatmap geometry engines
/// matching `nativeview_charts::{geometry, treemap}`.
library;

import 'dart:math' as math;

import 'axes.dart';
import 'model.dart';
import 'palette.dart';

final class ChartBarRect {
  const ChartBarRect({
    required this.seriesIdx,
    required this.pointIdx,
    required this.rect,
    required this.colorSlot,
    required this.value,
  });
  final int seriesIdx;
  final int pointIdx;
  final ChartPlotRect rect;
  final NvChartColorSlot colorSlot;
  final double value;
}

final class ChartTreemapGroupRect {
  const ChartTreemapGroupRect({
    required this.groupIdx,
    required this.normRect,
    required this.headerNormRect,
    required this.group,
    required this.showHeader,
  });
  final int groupIdx;
  final ChartPlotRect normRect;
  final ChartPlotRect headerNormRect;
  final NvChartTreemapGroup group;
  final bool showHeader;
}

final class ChartTreemapTileRect {
  const ChartTreemapTileRect({
    required this.groupIdx,
    required this.itemIdx,
    required this.normRect,
    required this.item,
    required this.showLabel,
    required this.showDetail,
  });
  final int groupIdx;
  final int itemIdx;
  final ChartPlotRect normRect;
  final NvChartTreemapItem item;
  final bool showLabel;
  final bool showDetail;
}

final class ChartTreemapLayout {
  const ChartTreemapLayout({required this.groups, required this.tiles});
  final List<ChartTreemapGroupRect> groups;
  final List<ChartTreemapTileRect> tiles;
}

final class ChartHeatmapCellRect {
  const ChartHeatmapCellRect({required this.rect, required this.cell});
  final ChartPlotRect rect;
  final NvChartHeatmapCell cell;
}

final class ChartHeatmapLayout {
  const ChartHeatmapLayout({
    required this.rows,
    required this.cols,
    required this.cellW,
    required this.cellH,
    required this.gap,
    required this.cells,
  });
  final int rows;
  final int cols;
  final double cellW;
  final double cellH;
  final double gap;
  final List<ChartHeatmapCellRect> cells;
}

List<ChartBarRect> computeChartBars(
  NvChartSpecData spec,
  ChartPlotRect plot,
  ChartAxisLayout axis, {
  ChartAxisLayout? axis2,
}) {
  final cats = chartCategoryCount(spec);
  final nSeries = spec.series.length;
  if (cats == 0 || nSeries == 0) return const <ChartBarRect>[];
  final composed = spec.kind == NvChartKind.composed;
  var hasLStack = false;
  var hasRStack = false;
  var groupedCount = 0;
  for (var si = 0; si < nSeries; si++) {
    final s = spec.series[si];
    if (composed) {
      if (!s.isBarInComposed) continue;
      if (s.isStackedBarInComposed) {
        if (s.secondaryAxis) { hasRStack = true; } else { hasLStack = true; }
      } else {
        groupedCount++;
      }
    } else if (spec.kind != NvChartKind.stackedBar) {
      groupedCount++;
    }
  }
  final stacked = spec.kind == NvChartKind.stackedBar;
  final barLanes = stacked ? 1 : (groupedCount + (hasLStack ? 1 : 0) + (hasRStack ? 1 : 0));
  if (barLanes == 0) return const <ChartBarRect>[];
  final out = <ChartBarRect>[];
  final horiz = isHorizontalBarChart(spec) && !composed;

  for (var ci = 0; ci < cats; ci++) {
    final slot = (horiz ? plot.h : plot.w) / cats;
    final pad = (slot * 0.16).clamp(2.0, horiz ? 10.0 : 12.0);
    final avail = math.max(2.0, slot - pad * 2.0);
    final base = (horiz ? plot.y : plot.x) + ci * slot + pad;
    if (stacked) {
      final isLog = axis.scale == NvChartAxisScale.log10;
      var posAcc = 0.0;
      var negAcc = 0.0;
      for (var si = 0; si < nSeries; si++) {
        final s = spec.series[si];
        if (ci >= s.points.length) continue;
        final pt = s.points[ci];
        final y = pt.y;
        if (!y.isFinite || (isLog ? y <= 0.0 : y == 0.0)) continue;
        final v0 = y >= 0.0 ? (isLog && posAcc == 0.0 ? axis.min : posAcc) : negAcc + y;
        final v1 = y >= 0.0 ? posAcc + y : negAcc;
        if (y >= 0.0) {
          posAcc += y;
        } else {
          negAcc += y;
        }
        final col = pt.colorSlot ?? s.colorSlot;
        if (horiz) {
          final x0 = plot.x + axis.map(v0) * plot.w;
          final x1 = plot.x + axis.map(v1) * plot.w;
          out.add(ChartBarRect(
            seriesIdx: si,
            pointIdx: ci,
            rect: ChartPlotRect(math.min(x0, x1), base, math.max(1.0, (x1 - x0).abs()), avail),
            colorSlot: col,
            value: y,
          ));
        } else {
          final y0 = plot.bottom - axis.map(v0) * plot.h;
          final y1 = plot.bottom - axis.map(v1) * plot.h;
          out.add(ChartBarRect(
            seriesIdx: si,
            pointIdx: ci,
            rect: ChartPlotRect(base, math.min(y0, y1), avail, math.max(1.0, (y1 - y0).abs())),
            colorSlot: col,
            value: y,
          ));
        }
      }
    } else {
      final gap = barLanes > 1 ? 2.0 : 0.0;
      final bw = math.max(2.0, (avail - gap * (barLanes - 1)) / barLanes);
      var lane = 0;
      if (hasLStack) {
        final lx = base + (lane++) * (bw + gap);
        final isLog = axis.scale == NvChartAxisScale.log10;
        var pos = 0.0, neg = 0.0;
        for (var si = 0; si < nSeries; si++) {
          final s = spec.series[si];
          if (!s.isStackedBarInComposed || s.secondaryAxis || ci >= s.points.length) continue;
          final pt = s.points[ci];
          final y = pt.y;
          if (!y.isFinite || (isLog ? y <= 0.0 : y == 0.0)) continue;
          final v0 = y >= 0.0 ? (isLog && pos == 0.0 ? axis.min : pos) : neg + y, v1 = y >= 0.0 ? pos + y : neg;
          if (y >= 0.0) { pos += y; } else { neg += y; }
          final y0 = plot.bottom - axis.map(v0) * plot.h, y1 = plot.bottom - axis.map(v1) * plot.h;
          out.add(ChartBarRect(seriesIdx: si, pointIdx: ci, rect: ChartPlotRect(lx, math.min(y0, y1), bw, math.max(1.0, (y1 - y0).abs())), colorSlot: pt.colorSlot ?? s.colorSlot, value: y));
        }
      }
      if (hasRStack) {
        final rx = base + (lane++) * (bw + gap);
        final ax = axis2 ?? axis;
        final isLog = ax.scale == NvChartAxisScale.log10;
        var pos = 0.0, neg = 0.0;
        for (var si = 0; si < nSeries; si++) {
          final s = spec.series[si];
          if (!s.isStackedBarInComposed || !s.secondaryAxis || ci >= s.points.length) continue;
          final pt = s.points[ci];
          final y = pt.y;
          if (!y.isFinite || (isLog ? y <= 0.0 : y == 0.0)) continue;
          final v0 = y >= 0.0 ? (isLog && pos == 0.0 ? ax.min : pos) : neg + y, v1 = y >= 0.0 ? pos + y : neg;
          if (y >= 0.0) { pos += y; } else { neg += y; }
          final y0 = plot.bottom - ax.map(v0) * plot.h, y1 = plot.bottom - ax.map(v1) * plot.h;
          out.add(ChartBarRect(seriesIdx: si, pointIdx: ci, rect: ChartPlotRect(rx, math.min(y0, y1), bw, math.max(1.0, (y1 - y0).abs())), colorSlot: pt.colorSlot ?? s.colorSlot, value: y));
        }
      }
      for (var si = 0; si < nSeries; si++) {
        final s = spec.series[si];
        if (composed && (!s.isBarInComposed || s.isStackedBarInComposed)) continue;
        final myLane = lane++;
        if (ci >= s.points.length) continue;
        final pt = s.points[ci];
        final y = pt.y;
        final ax = (composed && s.secondaryAxis && axis2 != null) ? axis2 : axis;
        final isLog = ax.scale == NvChartAxisScale.log10;
        if (!y.isFinite || (isLog && y <= 0.0)) continue;
        final zeroFrac = isLog ? 0.0 : ax.map(0.0);
        final col = pt.colorSlot ?? s.colorSlot;
        if (horiz) {
          final zx = plot.x + zeroFrac * plot.w;
          final vx = plot.x + ax.map(y) * plot.w;
          final minW = y == 0.0 ? 0.0 : 3.0;
          final w = math.max(minW, (vx - zx).abs());
          final x = y >= 0.0 ? zx : math.max(plot.x, zx - w);
          out.add(ChartBarRect(
            seriesIdx: si,
            pointIdx: ci,
            rect: ChartPlotRect(x, base + myLane * (bw + gap), w, bw),
            colorSlot: col,
            value: y,
          ));
        } else {
          final zy = plot.bottom - zeroFrac * plot.h;
          final vy = plot.bottom - ax.map(y) * plot.h;
          final minH = y == 0.0 ? 0.0 : 3.0;
          final h = math.max(minH, (vy - zy).abs());
          final top = y >= 0.0 ? math.max(plot.y, zy - h) : zy;
          out.add(ChartBarRect(
            seriesIdx: si,
            pointIdx: ci,
            rect: ChartPlotRect(base + myLane * (bw + gap), top, bw, h),
            colorSlot: col,
            value: y,
          ));
        }
      }
    }
  }
  return out;
}

double chartLineXAt(int idx, int count, ChartPlotRect plot) =>
    count <= 1 ? plot.x + plot.w * 0.5 : plot.x + (idx / (count - 1)) * plot.w;

double _effectiveWeight(NvChartTreemapWeighting w, double raw) {
  if (!raw.isFinite || raw <= 0.0) return 0.0;
  return switch (w) {
    NvChartTreemapWeighting.raw => raw,
    NvChartTreemapWeighting.sqrt => math.sqrt(raw),
    NvChartTreemapWeighting.equal => 1.0,
  };
}

double _worstAspect(List<double> areas, int start, int end, double sum, double shortSide) {
  if (start >= end || sum <= 0.0 || shortSide <= 0.0) return double.infinity;
  final s2 = sum * sum;
  final w2 = shortSide * shortSide;
  var minA = double.infinity;
  var maxA = 0.0;
  for (var i = start; i < end; i++) {
    final a = areas[i];
    if (a > 0.0) {
      minA = math.min(minA, a);
      maxA = math.max(maxA, a);
    }
  }
  if (!minA.isFinite || minA <= 0.0) return double.infinity;
  return math.max((w2 * maxA) / s2, s2 / (w2 * minA));
}

List<ChartPlotRect> _squarify(List<double> weights, ChartPlotRect bounds, double wPx, double hPx) {
  final n = weights.length;
  final out = List<ChartPlotRect>.filled(n, const ChartPlotRect(0, 0, 0, 0));
  if (n == 0 || bounds.w <= 0.0 || bounds.h <= 0.0) return out;
  var total = 0.0;
  for (final w in weights) {
    total += math.max(0.0, w);
  }
  if (total <= 0.0) return out;

  var rx = bounds.x * wPx;
  var ry = bounds.y * hPx;
  var rw = bounds.w * wPx;
  var rh = bounds.h * hPx;
  final totalArea = rw * rh;
  final areas = <double>[for (final w in weights) (math.max(0.0, w) / total) * totalArea];

  var i = 0;
  while (i < n && rw > 1e-6 && rh > 1e-6) {
    final shortSide = math.min(rw, rh);
    var rowEnd = i + 1;
    var rowSum = areas[i];
    var bestWorst = _worstAspect(areas, i, rowEnd, rowSum, shortSide);
    while (rowEnd < n) {
      final candSum = rowSum + areas[rowEnd];
      final candWorst = _worstAspect(areas, i, rowEnd + 1, candSum, shortSide);
      if (candWorst <= bestWorst) {
        rowSum = candSum;
        bestWorst = candWorst;
        rowEnd++;
      } else {
        break;
      }
    }
    if (rw >= rh) {
      final colW = math.min(rowSum / rh, rw);
      var cy = ry;
      for (var k = i; k < rowEnd; k++) {
        final ch = colW > 1e-9 ? math.min(areas[k] / colW, ry + rh - cy) : 0.0;
        out[k] = ChartPlotRect(rx / wPx, cy / hPx, colW / wPx, ch / hPx);
        cy += ch;
      }
      rx += colW;
      rw = math.max(0.0, rw - colW);
    } else {
      final rowH = math.min(rowSum / rw, rh);
      var cx = rx;
      for (var k = i; k < rowEnd; k++) {
        final cw = rowH > 1e-9 ? math.min(areas[k] / rowH, rx + rw - cx) : 0.0;
        out[k] = ChartPlotRect(cx / wPx, ry / hPx, cw / wPx, rowH / hPx);
        cx += cw;
      }
      ry += rowH;
      rh = math.max(0.0, rh - rowH);
    }
    i = rowEnd;
  }
  return out;
}

ChartTreemapLayout computeChartTreemap(NvChartSpecData spec, double refW, double refH) {
  final wPx = refW.isFinite && refW > 1.0 ? refW : 640.0;
  final hPx = refH.isFinite && refH > 1.0 ? refH : 360.0;
  final entries = <(int, NvChartTreemapGroup, double, List<(int, NvChartTreemapItem, double)>)>[];
  for (var gi = 0; gi < spec.treemapGroups.length; gi++) {
    final g = spec.treemapGroups[gi];
    final items = <(int, NvChartTreemapItem, double)>[];
    var total = 0.0;
    for (var ii = 0; ii < g.items.length; ii++) {
      final eff = _effectiveWeight(spec.weighting, g.items[ii].weight);
      if (eff > 0.0) {
        total += eff;
        items.add((ii, g.items[ii], eff));
      }
    }
    if (total > 0.0) entries.add((gi, g, total, items));
  }
  if (entries.isEmpty) {
    return const ChartTreemapLayout(groups: <ChartTreemapGroupRect>[], tiles: <ChartTreemapTileRect>[]);
  }
  entries.sort((a, b) {
    final cmp = b.$3.compareTo(a.$3);
    return cmp != 0 ? cmp : a.$1.compareTo(b.$1);
  });
  final gRects = _squarify([for (final e in entries) e.$3], const ChartPlotRect(0, 0, 1, 1), wPx, hPx);
  final gGapX = math.min(3.0 / wPx, 0.02);
  final gGapY = math.min(3.0 / hPx, 0.02);
  final tGapX = math.min(1.5 / wPx, 0.01);
  final tGapY = math.min(1.5 / hPx, 0.01);
  final hdrH = math.min(22.0 / hPx, 0.18);

  final outGroups = <ChartTreemapGroupRect>[];
  final outTiles = <ChartTreemapTileRect>[];
  for (var i = 0; i < entries.length; i++) {
    final (gi, group, _, items) = entries[i];
    final r = entries.length > 1 ? gRects[i].insetBounded(gGapX, gGapY) : gRects[i];
    final showHeader = group.label.isNotEmpty && r.w * wPx >= 54.0 && r.h * hPx >= 44.0;
    final ChartPlotRect headerRect;
    final ChartPlotRect content;
    if (showHeader) {
      final hh = math.min(hdrH, r.h * 0.35);
      headerRect = ChartPlotRect(r.x, r.y, r.w, hh);
      content = ChartPlotRect(r.x, r.y + hh, r.w, math.max(0.0, r.h - hh));
    } else {
      headerRect = const ChartPlotRect(0, 0, 0, 0);
      content = r;
    }
    items.sort((a, b) {
      final cmp = b.$3.compareTo(a.$3);
      return cmp != 0 ? cmp : a.$1.compareTo(b.$1);
    });
    final tRects = _squarify([for (final it in items) it.$3], content, wPx, hPx);
    for (var k = 0; k < items.length; k++) {
      final tr = tRects[k].insetBounded(tGapX, tGapY);
      final (ii, item, _) = items[k];
      final showLabel = tr.w * wPx >= 34.0 && tr.h * hPx >= 20.0;
      final showDetail = showLabel && item.detail.isNotEmpty && tr.w * wPx >= 68.0 && tr.h * hPx >= 40.0;
      outTiles.add(ChartTreemapTileRect(
        groupIdx: gi,
        itemIdx: ii,
        normRect: tr,
        item: item,
        showLabel: showLabel,
        showDetail: showDetail,
      ));
    }
    outGroups.add(ChartTreemapGroupRect(
      groupIdx: gi,
      normRect: r,
      headerNormRect: headerRect,
      group: group,
      showHeader: showHeader,
    ));
  }
  return ChartTreemapLayout(groups: outGroups, tiles: outTiles);
}

ChartHeatmapLayout computeChartHeatmap(NvChartSpecData spec, ChartPlotRect plot) {
  var rows = spec.yLabels.length;
  var cols = spec.xLabels.length;
  for (final c in spec.heatmapCells) {
    rows = math.max(rows, c.row + 1);
    cols = math.max(cols, c.col + 1);
  }
  if (rows == 0 || cols == 0) {
    return const ChartHeatmapLayout(
      rows: 0,
      cols: 0,
      cellW: 0,
      cellH: 0,
      gap: 2,
      cells: <ChartHeatmapCellRect>[],
    );
  }
  const gap = 2.0;
  final cw = math.max(2.0, (plot.w - gap * (cols - 1)) / cols);
  final ch = math.max(2.0, (plot.h - gap * (rows - 1)) / rows);
  return ChartHeatmapLayout(
    rows: rows,
    cols: cols,
    cellW: cw,
    cellH: ch,
    gap: gap,
    cells: <ChartHeatmapCellRect>[
      for (final c in spec.heatmapCells)
        ChartHeatmapCellRect(
          rect: ChartPlotRect(plot.x + c.col * (cw + gap), plot.y + c.row * (ch + gap), cw, ch),
          cell: c,
        ),
    ],
  );
}

/// Hit-tests a treemap or heatmap chart at chart-local pixel coordinates `(x, y)` inside
/// `(width, height)`, returning the matching [NvChartSelection] (matching
/// `nativeview_charts::geometry::hit_test_chart`).
NvChartSelection? hitTestChart(
  NvChartSpecData spec,
  double width,
  double height,
  double x,
  double y,
) {
  if (!width.isFinite || !height.isFinite || width <= 1.0 || height <= 1.0 || !x.isFinite || !y.isFinite) {
    return null;
  }
  final frame = computeChartFrame(spec, width, height);
  final plot = frame.plot;
  switch (spec.kind) {
    case NvChartKind.treemap:
      final layout = computeChartTreemap(spec, plot.w, plot.h);
      for (final tile in layout.tiles) {
        final tx = plot.x + tile.normRect.x * plot.w;
        final ty = plot.y + tile.normRect.y * plot.h;
        final tw = tile.normRect.w * plot.w;
        final th = tile.normRect.h * plot.h;
        if (tw >= 1.0 &&
            th >= 1.0 &&
            x >= tx &&
            x <= tx + tw &&
            y >= ty &&
            y <= ty + th &&
            tile.groupIdx >= 0 &&
            tile.groupIdx <= 0xFFFF &&
            tile.itemIdx >= 0 &&
            tile.itemIdx <= 0xFFFF) {
          return NvChartSelection(tile.groupIdx, tile.itemIdx);
        }
      }
      return null;
    case NvChartKind.heatmap:
      final layout = computeChartHeatmap(spec, plot);
      for (final c in layout.cells) {
        final r = c.rect;
        if (x >= r.x &&
            x <= r.x + r.w &&
            y >= r.y &&
            y <= r.y + r.h &&
            c.cell.row >= 0 &&
            c.cell.row <= 0xFFFF &&
            c.cell.col >= 0 &&
            c.cell.col <= 0xFFFF) {
          return NvChartSelection(c.cell.row, c.cell.col);
        }
      }
      return null;
    case NvChartKind.pie || NvChartKind.donut:
      if (spec.series.isEmpty) return null;
      final cx = plot.x + plot.w * 0.5, cy = plot.y + plot.h * 0.5;
      final rOut = math.max(1.0, math.min(plot.w, plot.h) * 0.5 - 4.0);
      final ratio = (spec.hasPieConfig ? spec.innerRadiusRatio : (spec.kind == NvChartKind.donut ? 0.58 : 0.0)).clamp(0.0, 0.95);
      final rIn = rOut * ratio;
      final dist = math.sqrt((x - cx) * (x - cx) + (y - cy) * (y - cy));
      if (dist < rIn || dist > rOut) return null;
      final pts = spec.series.first.points;
      var tot = 0.0;
      var active = 0;
      for (final p in pts) {
        if (p.y.isFinite && p.y > 0) { tot += p.y; active++; }
      }
      if (tot <= 0.0) return null;
      const tau = math.pi * 2.0;
      final padRad = active > 1 ? math.min(spec.paddingAngle.clamp(0.0, 45.0) * (math.pi / 180.0), (tau / active) * 0.45) : 0.0;
      final ang = (math.atan2(y - cy, x - cx) + math.pi * 0.5 + tau) % tau;
      var acc = 0.0;
      for (var i = 0; i < pts.length; i++) {
        final v = pts[i].y;
        if (!v.isFinite || v <= 0.0) continue;
        final sw = (v / tot) * tau;
        final hp = math.min(padRad * 0.5, sw * 0.35);
        if (ang >= acc + hp && ang <= acc + sw - hp) return NvChartSelection(0, i);
        acc += sw;
      }
      return null;
    case NvChartKind.bar || NvChartKind.stackedBar || NvChartKind.line || NvChartKind.area || NvChartKind.sparkline || NvChartKind.composed:
      if (spec.series.isEmpty) return null;
      final cats = chartCategoryCount(spec);
      if (cats <= 0) return null;
      final axis = computeChartValueAxisFor(spec, secondary: false);
      final hasY2 = spec.series.any((s) => s.secondaryAxis);
      final axis2 = hasY2 ? computeChartValueAxisFor(spec, secondary: true) : null;
      final composed = spec.kind == NvChartKind.composed;
      final hasBars = composed && spec.series.any((s) => s.isBarInComposed);
      NvChartSelection? findLine(double? maxDist) {
        const m = 6.0;
        if (x < plot.x - m || x > plot.right + m || y < plot.y - m || y > plot.bottom + m) return null;
        var bestDx = double.infinity, bestD2 = double.infinity;
        NvChartSelection? best;
        for (var si = 0; si < spec.series.length; si++) {
          final s = spec.series[si];
          if (composed && s.isBarInComposed) continue;
          final ax = (composed && s.secondaryAxis && axis2 != null) ? axis2 : axis;
          final cnt = math.max(cats, s.points.length);
          for (var pi = 0; pi < s.points.length; pi++) {
            final yv = s.points[pi].y;
            if (!yv.isFinite || (ax.scale == NvChartAxisScale.log10 && yv <= 0.0)) continue;
            final px = hasBars ? (plot.x + (pi + 0.5) * (plot.w / cats)) : chartLineXAt(pi, cnt, plot);
            final py = plot.bottom - ax.map(yv) * plot.h;
            final dx = (x - px).abs(), dy = (y - py).abs(), d2 = dx * dx + dy * dy;
            if (maxDist != null && d2 > maxDist * maxDist) continue;
            final better = maxDist != null ? (d2 < bestD2) : (dx + 1e-3 < bestDx || ((dx - bestDx).abs() <= 1e-3 && d2 < bestD2));
            if (better) { bestDx = dx; bestD2 = d2; best = NvChartSelection(si, pi); }
          }
        }
        return best;
      }
      NvChartSelection? findBar() {
        final bars = computeChartBars(spec, plot, axis, axis2: axis2);
        for (var bi = bars.length - 1; bi >= 0; bi--) {
          final b = bars[bi];
          if (b.rect.w > 0 && b.rect.h > 0 && x >= b.rect.x && x <= b.rect.right && y >= b.rect.y && y <= b.rect.bottom) {
            return NvChartSelection(b.seriesIdx, b.pointIdx);
          }
        }
        if (bars.isEmpty || x < plot.x || x > plot.right || y < plot.y || y > plot.bottom) return null;
        final horiz = isHorizontalBarChart(spec);
        final cat = (((horiz ? (y - plot.y) / plot.h : (x - plot.x) / plot.w) * cats).floor()).clamp(0, cats - 1);
        var bestD2 = double.infinity;
        NvChartSelection? best;
        for (final b in bars) {
          if (b.pointIdx != cat || b.rect.w <= 0 || b.rect.h <= 0) continue;
          final cx = b.rect.x + b.rect.w * 0.5, cy = b.rect.y + b.rect.h * 0.5;
          final d2 = (x - cx) * (x - cx) + (y - cy) * (y - cy);
          if (d2 < bestD2) { bestD2 = d2; best = NvChartSelection(b.seriesIdx, b.pointIdx); }
        }
        return best;
      }
      if (composed) return findLine(14.0) ?? findBar() ?? findLine(null);
      if (spec.kind == NvChartKind.bar || spec.kind == NvChartKind.stackedBar) return findBar();
      return findLine(null);
  }
}
