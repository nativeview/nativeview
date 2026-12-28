/// Pure-Dart nice-tick linear/log10 axis layout, unit formatters, X-tick thinning, and plot-frame
/// geometry matching `nativeview_charts::axes` and `nativeview_charts::geometry::compute_chart_frame`.
library;

import 'dart:math' as math;

import 'model.dart';

final class ChartPlotRect {
  const ChartPlotRect(this.x, this.y, this.w, this.h);
  final double x;
  final double y;
  final double w;
  final double h;

  double get right => x + w;
  double get bottom => y + h;

  ChartPlotRect insetBounded(double dx, double dy) {
    final bx = math.min(dx, math.max(0.0, w * 0.25));
    final by = math.min(dy, math.max(0.0, h * 0.25));
    return ChartPlotRect(x + bx, y + by, math.max(0.0, w - bx * 2.0), math.max(0.0, h - by * 2.0));
  }

  @override
  bool operator ==(Object other) =>
      identical(this, other) ||
      other is ChartPlotRect && x == other.x && y == other.y && w == other.w && h == other.h;

  @override
  int get hashCode => Object.hash(x, y, w, h);
}

final class ChartFrame {
  const ChartFrame({required this.width, required this.height, required this.plot, this.legendY});
  final double width;
  final double height;
  final ChartPlotRect plot;
  final double? legendY;
}

final class ChartAxisTick {
  const ChartAxisTick({required this.value, required this.position, required this.label});
  final double value;
  final double position;
  final String label;
}

final class ChartAxisLayout {
  const ChartAxisLayout({
    required this.min,
    required this.max,
    required this.scale,
    required this.ticks,
  });
  final double min;
  final double max;
  final NvChartAxisScale scale;
  final List<ChartAxisTick> ticks;

  double map(double value) {
    if (!value.isFinite) return 0.0;
    if (scale == NvChartAxisScale.log10) {
      final lo = _log10(math.max(min, 1e-12));
      final hi = _log10(math.max(max, 1e-12));
      final span = hi - lo;
      if (!span.isFinite || span <= 0.0) return 0.0;
      final lv = _log10(math.max(value, math.max(min, 1e-12)));
      return ((lv - lo) / span).clamp(0.0, 1.0);
    }
    final span = max - min;
    if (!span.isFinite || span <= 0.0) return 0.0;
    return ((value - min) / span).clamp(0.0, 1.0);
  }
}

const double _f32Min = -3.4028234663852886e38;
const double _f32Max = 3.4028234663852886e38;
const double _maxSafeTickIdx = 9007199254740991.0; // 2^53 - 1 (exact on both VM int and dart2js double).

double _clampFiniteF32(double v) => v.clamp(_f32Min, _f32Max);

double _log10(double x) => math.log(x) / math.ln10;

bool isHorizontalBarChart(NvChartSpecData spec) =>
    spec.horizontal && (spec.kind == NvChartKind.bar || spec.kind == NvChartKind.stackedBar);

bool isCartesianChart(NvChartSpecData spec) =>
    spec.kind == NvChartKind.bar ||
    spec.kind == NvChartKind.stackedBar ||
    spec.kind == NvChartKind.line ||
    spec.kind == NvChartKind.area;

int chartCategoryCount(NvChartSpecData spec) {
  var count = spec.xLabels.length;
  for (final s in spec.series) {
    if (s.points.length > count) count = s.points.length;
  }
  return count;
}

double chartNiceNumber(double range, bool round) {
  if (!range.isFinite || range <= 0.0) return 1.0;
  final exp = _log10(range).floorToDouble();
  final pow10 = math.pow(10.0, exp).toDouble();
  final frac = range / pow10;
  final double nice;
  if (round) {
    if (frac < 1.5) {
      nice = 1.0;
    } else if (frac < 3.0) {
      nice = 2.0;
    } else if (frac < 7.0) {
      nice = 5.0;
    } else {
      nice = 10.0;
    }
  } else if (frac <= 1.0) {
    nice = 1.0;
  } else if (frac <= 2.0) {
    nice = 2.0;
  } else if (frac <= 5.0) {
    nice = 5.0;
  } else {
    nice = 10.0;
  }
  return nice * pow10;
}

String _compactDecimal(double value, int maxDecimals) {
  final v = value.abs() < 1e-15 ? 0.0 : value;
  if (v.abs() >= 9.0e18) return v.toStringAsExponential(2);
  if (maxDecimals == 0 || (v - v.roundToDouble()).abs() < 1e-6) {
    return v.round().toString();
  }
  final s = v.toStringAsFixed(maxDecimals);
  var end = s.length;
  while (end > 0 && s.codeUnitAt(end - 1) == 0x30) {
    end--;
  }
  if (end > 0 && s.codeUnitAt(end - 1) == 0x2E) {
    end--;
  }
  return s.substring(0, end);
}

String formatChartAxisValue(double value, NvChartAxisFormat format) {
  if (!value.isFinite) return '0';
  final v = value.abs() < 1e-15 ? 0.0 : value;
  final av = v.abs();
  return switch (format) {
    NvChartAxisFormat.percent => '${_compactDecimal(v, 1)}%',
    NvChartAxisFormat.durationNs => av > 0.0 && av < 1.0
        ? '${_compactDecimal(v, 2)}ns'
        : av < 1000.0
            ? '${_compactDecimal(v, 0)}ns'
            : av < 1000000.0
                ? '${_compactDecimal(v / 1000.0, 1)}µs'
                : av < 1000000000.0
                    ? '${_compactDecimal(v / 1000000.0, 1)}ms'
                    : '${_compactDecimal(v / 1000000000.0, 2)}s',
    NvChartAxisFormat.bytes => av < 1024.0
        ? '${_compactDecimal(v, 0)}B'
        : av < 1048576.0
            ? '${_compactDecimal(v / 1024.0, 1)}KB'
            : av < 1073741824.0
                ? '${_compactDecimal(v / 1048576.0, 1)}MB'
                : '${_compactDecimal(v / 1073741824.0, 2)}GB',
    NvChartAxisFormat.number || NvChartAxisFormat.auto => av >= 1.0e15
        ? v.toStringAsExponential(2)
        : av >= 1000000.0
            ? '${_compactDecimal(v / 1000000.0, 1)}M'
            : av >= 10000.0
                ? '${_compactDecimal(v / 1000.0, 1)}k'
                : av > 0.0 && av < 1.0e-3
                    ? v.toStringAsExponential(0)
                    : av > 0.0 && av < 1.0e-2
                        ? _compactDecimal(v, 3)
                        : _compactDecimal(v, 2),
  };
}

String truncateChartLabel(String text, int maxChars) {
  if (maxChars <= 0 || text.isEmpty) return '';
  final runes = text.runes.toList(growable: false);
  if (runes.length <= maxChars) return text;
  if (maxChars == 1) return '…';
  return '${String.fromCharCodes(runes.sublist(0, maxChars - 1))}…';
}

List<int> selectChartXTickIndices(int count, double availableWidth, double minSlotPx) {
  if (count <= 0) return const <int>[];
  if (count == 1) return const <int>[0];
  final minSlot = minSlotPx.isFinite && minSlotPx > 1.0 ? minSlotPx : 56.0;
  final width = availableWidth.isFinite && availableWidth > 0.0 ? availableWidth : minSlot;
  final maxLabels = (width / minSlot).floor().clamp(2, count);
  if (maxLabels >= count) return <int>[for (var i = 0; i < count; i++) i];
  final stride = math.max(1, ((count - 1) + (maxLabels - 2)) ~/ (maxLabels - 1));
  final out = <int>[];
  for (var i = 0; i < count; i += stride) {
    out.add(i);
  }
  if (out.isNotEmpty && out.last != count - 1) {
    final gap = (count - 1 - out.last) * (width / (count - 1));
    if (gap < minSlot * 0.9 && out.length > 1) {
      out.removeLast();
    }
    out.add(count - 1);
  }
  return out;
}

ChartFrame computeChartFrame(NvChartSpecData spec, double width, double height) {
  final w = width.isFinite && width > 1.0 ? width : 640.0;
  final h = height.isFinite && height > 1.0 ? height : 320.0;
  if (spec.kind == NvChartKind.sparkline) {
    final pad = math.min(2.0, math.min(w * 0.1, h * 0.1));
    return ChartFrame(
      width: w,
      height: h,
      plot: ChartPlotRect(pad, pad, math.max(1.0, w - pad * 2.0), math.max(1.0, h - pad * 2.0)),
    );
  }
  final isPolar = spec.kind == NvChartKind.pie || spec.kind == NvChartKind.donut;
  final hasY2 = spec.kind == NvChartKind.composed && spec.hasSecondaryYAxis;
  final hasLegend = spec.showLegend && spec.series.isNotEmpty && (isCartesianChart(spec) || isPolar);
  final top = hasLegend ? 28.0 : 12.0;
  final double left;
  final double right;
  final double bottom;
  if (spec.kind == NvChartKind.treemap) {
    left = 4.0;
    right = 4.0;
    bottom = 4.0;
  } else if (isPolar) {
    left = 12.0;
    right = 12.0;
    bottom = 12.0;
  } else if (spec.kind == NvChartKind.heatmap) {
    left = (spec.yLabels.isEmpty ? 12.0 : 72.0) + (spec.yTitle.isNotEmpty ? 14.0 : 0.0);
    right = 12.0;
    bottom = (spec.xLabels.isEmpty ? 12.0 : 26.0) + (spec.xTitle.isNotEmpty ? 14.0 : 0.0);
  } else if (isHorizontalBarChart(spec)) {
    left = (spec.showAxes ? (spec.xLabels.isEmpty ? 44.0 : 84.0) : 12.0) +
        (spec.showAxes && spec.yTitle.isNotEmpty ? 14.0 : 0.0);
    right = 20.0;
    bottom = spec.showAxes ? (spec.xTitle.isNotEmpty ? 40.0 : 26.0) : 10.0;
  } else {
    left = spec.showAxes ? (spec.yTitle.isNotEmpty ? 68.0 : 54.0) : 10.0;
    right = (spec.showAxes && hasY2) ? 54.0 : 16.0;
    bottom = spec.showAxes ? (spec.xTitle.isNotEmpty ? 40.0 : 28.0) : 10.0;
  }
  return ChartFrame(
    width: w,
    height: h,
    plot: ChartPlotRect(left, top, math.max(1.0, w - left - right), math.max(1.0, h - top - bottom)),
    legendY: hasLegend ? 14.0 : null,
  );
}

ChartAxisLayout computeChartValueAxis(NvChartSpecData spec, [int maxTicks = 5]) =>
    computeChartValueAxisFor(spec, secondary: false, maxTicks: maxTicks);

ChartAxisLayout computeChartValueAxisFor(NvChartSpecData spec, {required bool secondary, int maxTicks = 5}) {
  final target = maxTicks.clamp(2, 12);
  final scale = secondary ? spec.y2Scale : spec.yScale;
  final fmt = secondary ? spec.y2Format : spec.yFormat;
  final rawMin = secondary ? spec.y2Min : spec.yMin;
  final rawMax = secondary ? spec.y2Max : spec.yMax;
  final refAxis = secondary ? chartAxisY2 : chartAxisY;
  final isLog = scale == NvChartAxisScale.log10;
  var lo = double.infinity;
  var hi = double.negativeInfinity;

  final isComposed = spec.kind == NvChartKind.composed;
  bool matchesAxis(NvChartSeries s) => isComposed ? (s.secondaryAxis == secondary) : !secondary;

  final hasStacked = (spec.kind == NvChartKind.stackedBar && !secondary) ||
      (isComposed && spec.series.any((s) => s.secondaryAxis == secondary && s.isStackedBarInComposed));
  if (hasStacked) {
    final count = chartCategoryCount(spec);
    for (var i = 0; i < count; i++) {
      var pos = 0.0;
      var neg = 0.0;
      var minPos = double.infinity;
      var anyS = false;
      for (final s in spec.series) {
        if (!matchesAxis(s)) continue;
        if (isComposed && !s.isStackedBarInComposed) continue;
        if (i < s.points.length && s.points[i].y.isFinite) {
          anyS = true;
          final y = s.points[i].y;
          if (y > 0.0) { minPos = math.min(minPos, y); pos += y; } else if (y < 0.0) { neg += y; }
        }
      }
      if (anyS) {
        if (isLog) {
          if (pos > 0.0) {
            lo = math.min(lo, minPos.isFinite ? minPos * 0.5 : pos * 0.5);
            hi = math.max(hi, pos);
          }
        } else {
          lo = math.min(lo, neg);
          hi = math.max(hi, pos);
        }
      }
    }
  }
  for (final s in spec.series) {
    if (!matchesAxis(s)) continue;
    if (spec.kind == NvChartKind.stackedBar || (isComposed && s.isStackedBarInComposed)) {
      continue;
    }
    for (final pt in s.points) {
      if (pt.y.isFinite && (!isLog || pt.y > 0.0)) {
        lo = math.min(lo, pt.y);
        hi = math.max(hi, pt.y);
      }
    }
  }
  for (final r in spec.referenceLines) {
    if (r.axis == refAxis && r.value.isFinite && (!isLog || r.value > 0.0)) {
      lo = math.min(lo, r.value);
      hi = math.max(hi, r.value);
    }
  }
  if (!lo.isFinite || !hi.isFinite) {
    lo = isLog ? 1.0 : 0.0;
    hi = isLog ? 10.0 : 1.0;
  }
  final forcedMin = rawMin != null && rawMin.isFinite ? rawMin : null;
  final forcedMax = rawMax != null && rawMax.isFinite ? rawMax : null;
  if (forcedMin != null) lo = forcedMin;
  if (forcedMax != null) hi = forcedMax;
  if (hi < lo) {
    final t = lo;
    lo = hi;
    hi = t;
  }

  if (isLog) {
    const minLog = 1e-12;
    final minPos = lo > 0.0 ? math.max(lo, minLog) : (hi > 0.0 ? math.max(math.max(hi, minLog) / 10.0, minLog) : 1.0);
    final maxPos = math.max(hi, minPos * 10.0);
    final expLo = (_log10(minPos) + 1e-6).floor().clamp(-12, 37);
    final expHi = (_log10(maxPos) - 1e-6).ceil().clamp(expLo + 1, 38);
    final niceMin = math.pow(10.0, expLo).toDouble();
    final niceMax = math.pow(10.0, expHi).toDouble();
    final span = math.max(1.0, (expHi - expLo).toDouble());
    final stride = math.max(1, ((expHi - expLo + 1) + target - 1) ~/ target);
    final ticks = <ChartAxisTick>[];
    for (var e = expLo; e <= expHi; e += stride) {
      final val = math.pow(10.0, e).toDouble();
      ticks.add(ChartAxisTick(
        value: val,
        position: ((e - expLo) / span).clamp(0.0, 1.0),
        label: formatChartAxisValue(val, fmt),
      ));
    }
    if (ticks.isEmpty || (ticks.last.position - 1.0).abs() > 1e-3) {
      ticks.add(ChartAxisTick(
        value: niceMax,
        position: 1.0,
        label: formatChartAxisValue(niceMax, fmt),
      ));
    }
    return ChartAxisLayout(min: niceMin, max: niceMax, scale: NvChartAxisScale.log10, ticks: ticks);
  }

  if (forcedMin == null && lo > 0.0) lo = 0.0;
  if ((hi - lo).abs() < 1e-9) {
    if (hi == 0.0) {
      hi = fmt == NvChartAxisFormat.percent ? 100.0 : 1.0;
    } else {
      final pad = hi.abs() * 0.2;
      lo -= pad;
      hi += pad;
    }
  }
  final niceRange = chartNiceNumber(hi - lo, false);
  final step = math.max(1e-9, chartNiceNumber(niceRange / (target - 1), true));
  final niceMin = _clampFiniteF32(forcedMin != null ? lo : (lo / step).floorToDouble() * step);
  final niceMax = _clampFiniteF32(forcedMax != null ? hi : (hi / step).ceilToDouble() * step);
  final span = math.max(1e-9, niceMax - niceMin);
  final startIdxD = (niceMin / step).ceilToDouble();
  final endIdxD = (niceMax / step).floorToDouble();
  final ticks = <ChartAxisTick>[];
  final idxSafe = startIdxD.isFinite &&
      endIdxD.isFinite &&
      startIdxD.abs() <= _maxSafeTickIdx &&
      endIdxD.abs() <= _maxSafeTickIdx;
  if (!idxSafe) {
    final count = math.max(2, target);
    for (var i = 0; i < count; i++) {
      final frac = i / (count - 1);
      final raw = _clampFiniteF32(niceMin + frac * (niceMax - niceMin));
      final val = raw.abs() < step * 1e-6 ? 0.0 : raw;
      ticks.add(ChartAxisTick(
        value: val,
        position: frac,
        label: formatChartAxisValue(val, spec.yFormat),
      ));
    }
    return ChartAxisLayout(min: niceMin, max: niceMax, scale: NvChartAxisScale.linear, ticks: ticks);
  }
  final startIdx = startIdxD.toInt();
  final endIdx = endIdxD.toInt();
  final rawCountD = endIdxD - startIdxD + 1.0;
  if (rawCountD <= 1.0) {
    ticks.add(ChartAxisTick(value: niceMin, position: 0.0, label: formatChartAxisValue(niceMin, spec.yFormat)));
    ticks.add(ChartAxisTick(value: niceMax, position: 1.0, label: formatChartAxisValue(niceMax, spec.yFormat)));
  } else {
    final stride = rawCountD > 24.0 ? math.max(1, ((rawCountD - 1.0) / 23.0).ceil()) : 1;
    var lastEmitted = startIdx;
    var idx = startIdx;
    while (idx <= endIdx) {
      var val = _clampFiniteF32(idx * step);
      if (val.abs() < step * 1e-6) val = 0.0;
      ticks.add(ChartAxisTick(
        value: val,
        position: ((val - niceMin) / span).clamp(0.0, 1.0),
        label: formatChartAxisValue(val, spec.yFormat),
      ));
      lastEmitted = idx;
      final next = idx + stride;
      if (next <= idx) break;
      idx = next;
    }
    if (stride > 1 && lastEmitted < endIdx) {
      var val = _clampFiniteF32(endIdx * step);
      if (val.abs() < step * 1e-6) val = 0.0;
      ticks.add(ChartAxisTick(
        value: val,
        position: ((val - niceMin) / span).clamp(0.0, 1.0),
        label: formatChartAxisValue(val, spec.yFormat),
      ));
    }
  }
  return ChartAxisLayout(min: niceMin, max: niceMax, scale: NvChartAxisScale.linear, ticks: ticks);
}
