part of 'model.dart';

final class _MutableSeries {
  _MutableSeries(this.colorSlot);
  String name = '';
  NvChartColorSlot colorSlot;
  bool areaFill = false;
  bool dashed = false;
  bool smooth = false;
  bool secondaryAxis = false;
  int seriesKind = 0;
  final List<NvChartDataPoint> points = <NvChartDataPoint>[];
}

final class _MutableGroup {
  _MutableGroup(this.colorSlot);
  String label = '';
  NvChartColorSlot colorSlot;
  final List<NvChartTreemapItem> items = <NvChartTreemapItem>[];
}

final class _SpecCollector implements NvChartSpecSink {
  bool failed = false;
  Key64 contentHash = Key64.zero;
  NvChartKind kind = NvChartKind.bar;
  bool horizontal = false;
  bool showGrid = false;
  bool showAxes = false;
  bool showLegend = false;
  bool showBarLabels = false;
  bool showCrosshair = false;
  NvChartAxisScale yScale = NvChartAxisScale.linear;
  NvChartAxisFormat yFormat = NvChartAxisFormat.auto;
  NvChartTreemapWeighting weighting = NvChartTreemapWeighting.sqrt;
  int headerFlags = 0;
  double? yMin;
  double? yMax;
  NvChartAxisScale y2Scale = NvChartAxisScale.linear;
  NvChartAxisFormat y2Format = NvChartAxisFormat.auto;
  double? y2Min;
  double? y2Max;
  bool hasPieConfig = false;
  double innerRadiusRatio = 0.0;
  double paddingAngle = 0.0;
  String centerMetric = '';
  String centerLabel = '';
  String xTitle = '';
  String yTitle = '';
  String y2Title = '';
  final List<String> xLabels = <String>[];
  final List<String> yLabels = <String>[];
  final List<_MutableSeries> series = <_MutableSeries>[];
  final List<NvChartReferenceLine> referenceLines = <NvChartReferenceLine>[];
  final List<_MutableGroup> groups = <_MutableGroup>[];
  final List<NvChartHeatmapCell> heatmapCells = <NvChartHeatmapCell>[];

  @override
  void onHeader(
    int hashLo,
    int hashHi,
    int rawKind,
    int flags,
    int rawScale,
    int rawFmt,
    int rawW,
    double rawYMin,
    double rawYMax,
  ) {
    final k = NvChartKind.fromWire(rawKind);
    final s = NvChartAxisScale.fromWire(rawScale);
    final f = NvChartAxisFormat.fromWire(rawFmt);
    final w = NvChartTreemapWeighting.fromWire(rawW);
    if (k == null || s == null || f == null || w == null || (flags & ~allChartFlags) != 0) {
      failed = true;
      return;
    }
    headerFlags = flags;
    contentHash = Key64(hashLo, hashHi);
    kind = k;
    horizontal = (flags & chartFlagHorizontal) != 0;
    showGrid = (flags & chartFlagShowGrid) != 0;
    showAxes = (flags & chartFlagShowAxes) != 0;
    showLegend = (flags & chartFlagShowLegend) != 0;
    showBarLabels = (flags & chartFlagShowBarLabels) != 0;
    showCrosshair = (flags & chartFlagShowCrosshair) != 0;
    yScale = s;
    yFormat = f;
    weighting = w;
    yMin = (flags & chartFlagHasYMin) != 0 ? rawYMin : null;
    yMax = (flags & chartFlagHasYMax) != 0 ? rawYMax : null;
  }

  @override
  void onAxisLabel(int axis, int idx, String label) {
    if (failed) return;
    if (axis < 0 || axis > chartAxisCenterLabel || idx < 0 || idx >= maxAxisLabels) { failed = true; return; }
    switch (axis) {
      case chartAxisX: _setIndexed(xLabels, idx, label);
      case chartAxisY: _setIndexed(yLabels, idx, label);
      case chartAxisXTitle: xTitle = label;
      case chartAxisYTitle: yTitle = label;
      case chartAxisY2Title: y2Title = label;
      case chartAxisCenterMetric: centerMetric = label;
      case chartAxisCenterLabel: centerLabel = label;
      default: break;
    }
  }

  @override
  void onSeriesMeta(int seriesIdx, int colorSlot, int flags, String name) {
    if (failed) return;
    if (seriesIdx < 0 ||
        seriesIdx >= maxChartSeries ||
        colorSlot < 0 ||
        colorSlot >= chartColorSlotCount ||
        (flags & ~allSeriesFlags) != 0 ||
        ((flags >> 4) & 0x7) > 4) {
      failed = true;
      return;
    }
    final s = _ensureSeries(seriesIdx);
    s.name = name;
    s.colorSlot = NvChartColorSlot.fromWire(colorSlot);
    s.areaFill = (flags & seriesFlagAreaFill) != 0;
    s.dashed = (flags & seriesFlagDashed) != 0;
    s.smooth = (flags & seriesFlagSmooth) != 0;
    s.secondaryAxis = (flags & seriesFlagSecondaryAxis) != 0;
    s.seriesKind = (flags >> 4) & 0x7;
  }

  @override
  void onDataPoint(int seriesIdx, double x, double y, String label) {
    if (failed) return;
    if (seriesIdx < 0 || seriesIdx >= maxChartSeries) {
      failed = true;
      return;
    }
    _ensureSeries(seriesIdx).points.add(NvChartDataPoint(x: x, y: y, label: label));
  }

  @override
  void onReferenceLine(int axis, double value, int colorSlot, int flags, String label) {
    if (failed) return;
    if ((axis != chartAxisX && axis != chartAxisY && axis != chartAxisY2) || colorSlot < 0 || colorSlot >= chartColorSlotCount || (flags & ~allRefLineFlags) != 0) { failed = true; return; }
    referenceLines.add(NvChartReferenceLine(axis: axis, value: value, colorSlot: NvChartColorSlot.fromWire(colorSlot), dashed: (flags & refLineFlagDashed) != 0, label: label));
  }

  @override
  void onTreemapGroup(int groupIdx, int colorSlot, int flags, String label) {
    if (failed) return;
    if (groupIdx < 0 ||
        groupIdx >= maxTreemapGroups ||
        colorSlot < 0 ||
        colorSlot >= chartColorSlotCount ||
        flags != 0) {
      failed = true;
      return;
    }
    final g = _ensureGroup(groupIdx);
    g.label = label;
    g.colorSlot = NvChartColorSlot.fromWire(colorSlot);
  }

  @override
  void onTreemapTile(int groupIdx, double weight, int colorSlot, int flags, String label, String detail) {
    if (failed) return;
    if (groupIdx < 0 ||
        groupIdx >= maxTreemapGroups ||
        colorSlot < 0 ||
        colorSlot >= chartColorSlotCount ||
        (flags & ~allTileFlags) != 0) {
      failed = true;
      return;
    }
    _ensureGroup(groupIdx).items.add(NvChartTreemapItem(
          label: label,
          detail: detail,
          weight: weight,
          colorSlot: NvChartColorSlot.fromWire(colorSlot),
          hatched: (flags & tileFlagHatched) != 0,
        ));
  }

  @override
  void onHeatmapCell(int row, int col, double value, int colorSlot, int flags, String label) {
    if (failed) return;
    if (row < 0 || row >= maxHeatmapDim || col < 0 || col >= maxHeatmapDim || colorSlot < 0 || colorSlot >= chartColorSlotCount || flags != 0) { failed = true; return; }
    heatmapCells.add(NvChartHeatmapCell(row: row, col: col, value: value, colorSlot: NvChartColorSlot.fromWire(colorSlot), label: label));
  }
  @override
  void onSecondaryAxis(int y2Scale, int y2Format, double y2Min, double y2Max) {
    final s = NvChartAxisScale.fromWire(y2Scale);
    final f = NvChartAxisFormat.fromWire(y2Format);
    if (s == null || f == null) { failed = true; return; }
    this.y2Scale = s;
    this.y2Format = f;
    if ((headerFlags & chartFlagHasY2Min) != 0 && y2Min.isFinite) this.y2Min = y2Min;
    if ((headerFlags & chartFlagHasY2Max) != 0 && y2Max.isFinite) this.y2Max = y2Max;
  }
  @override
  void onPieConfig(double innerRadiusRatio, double paddingAngle) {
    if (innerRadiusRatio < 0.0 || innerRadiusRatio > 0.95 || paddingAngle < 0.0 || paddingAngle > 45.0) { failed = true; return; }
    hasPieConfig = true;
    this.innerRadiusRatio = innerRadiusRatio;
    this.paddingAngle = paddingAngle;
  }
  @override
  void onPointColor(int seriesIdx, int pointIdx, int colorSlot) {
    if (seriesIdx < 0 || seriesIdx >= maxChartSeries || colorSlot < 0 || colorSlot >= chartColorSlotCount) { failed = true; return; }
    if (seriesIdx < series.length && pointIdx >= 0 && pointIdx < series[seriesIdx].points.length) {
      final p = series[seriesIdx].points[pointIdx];
      series[seriesIdx].points[pointIdx] = NvChartDataPoint(x: p.x, y: p.y, label: p.label, colorSlot: NvChartColorSlot.fromWire(colorSlot));
    }
  }

  static void _setIndexed(List<String> list, int idx, String val) {
    while (list.length <= idx) {
      list.add('');
    }
    list[idx] = val;
  }

  _MutableSeries _ensureSeries(int idx) {
    while (series.length <= idx) {
      series.add(_MutableSeries(NvChartColorSlot.series(series.length)));
    }
    return series[idx];
  }

  _MutableGroup _ensureGroup(int idx) {
    while (groups.length <= idx) {
      groups.add(_MutableGroup(NvChartColorSlot.series(groups.length)));
    }
    return groups[idx];
  }

  NvChartSpecData build() => NvChartSpecData(
        contentHash: contentHash,
        kind: kind,
        horizontal: horizontal,
        showGrid: showGrid,
        showAxes: showAxes,
        showLegend: showLegend,
        showBarLabels: showBarLabels,
        showCrosshair: showCrosshair,
        yScale: yScale,
        yFormat: yFormat,
        weighting: weighting,
        yMin: yMin,
        yMax: yMax,
        y2Scale: y2Scale,
        y2Format: y2Format,
        y2Min: y2Min,
        y2Max: y2Max,
        hasPieConfig: hasPieConfig,
        innerRadiusRatio: innerRadiusRatio,
        paddingAngle: paddingAngle,
        centerMetric: centerMetric,
        centerLabel: centerLabel,
        xTitle: xTitle,
        yTitle: yTitle,
        y2Title: y2Title,
        xLabels: List<String>.unmodifiable(xLabels),
        yLabels: List<String>.unmodifiable(yLabels),
        series: List<NvChartSeries>.unmodifiable(<NvChartSeries>[
          for (final ms in series)
            NvChartSeries(
              name: ms.name,
              colorSlot: ms.colorSlot,
              areaFill: ms.areaFill,
              dashed: ms.dashed,
              smooth: ms.smooth,
              secondaryAxis: ms.secondaryAxis,
              seriesKind: ms.seriesKind,
              points: List<NvChartDataPoint>.unmodifiable(ms.points),
            ),
        ]),
        referenceLines: List<NvChartReferenceLine>.unmodifiable(referenceLines),
        treemapGroups: List<NvChartTreemapGroup>.unmodifiable(<NvChartTreemapGroup>[
          for (final mg in groups)
            NvChartTreemapGroup(
              label: mg.label,
              colorSlot: mg.colorSlot,
              items: List<NvChartTreemapItem>.unmodifiable(mg.items),
            ),
        ]),
        heatmapCells: List<NvChartHeatmapCell>.unmodifiable(heatmapCells),
      );
}
