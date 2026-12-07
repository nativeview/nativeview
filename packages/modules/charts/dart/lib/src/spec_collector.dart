part of 'model.dart';

final class _MutableSeries {
  _MutableSeries(this.colorSlot);
  String name = '';
  NvChartColorSlot colorSlot;
  bool areaFill = false;
  bool dashed = false;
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
  NvChartAxisScale yScale = NvChartAxisScale.linear;
  NvChartAxisFormat yFormat = NvChartAxisFormat.auto;
  NvChartTreemapWeighting weighting = NvChartTreemapWeighting.sqrt;
  double? yMin;
  double? yMax;
  String xTitle = '';
  String yTitle = '';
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
    contentHash = Key64(hashLo, hashHi);
    kind = k;
    horizontal = (flags & chartFlagHorizontal) != 0;
    showGrid = (flags & chartFlagShowGrid) != 0;
    showAxes = (flags & chartFlagShowAxes) != 0;
    showLegend = (flags & chartFlagShowLegend) != 0;
    yScale = s;
    yFormat = f;
    weighting = w;
    yMin = (flags & chartFlagHasYMin) != 0 ? rawYMin : null;
    yMax = (flags & chartFlagHasYMax) != 0 ? rawYMax : null;
  }

  @override
  void onAxisLabel(int axis, int idx, String label) {
    if (failed) return;
    if (axis < 0 || axis > chartAxisYTitle || idx < 0 || idx >= maxAxisLabels) {
      failed = true;
      return;
    }
    switch (axis) {
      case chartAxisX:
        _setIndexed(xLabels, idx, label);
      case chartAxisY:
        _setIndexed(yLabels, idx, label);
      case chartAxisXTitle:
        xTitle = label;
      case chartAxisYTitle:
        yTitle = label;
      default:
        failed = true;
    }
  }

  @override
  void onSeriesMeta(int seriesIdx, int colorSlot, int flags, String name) {
    if (failed) return;
    if (seriesIdx < 0 ||
        seriesIdx >= maxChartSeries ||
        colorSlot < 0 ||
        colorSlot >= chartColorSlotCount ||
        (flags & ~allSeriesFlags) != 0) {
      failed = true;
      return;
    }
    final s = _ensureSeries(seriesIdx);
    s.name = name;
    s.colorSlot = NvChartColorSlot.fromWire(colorSlot);
    s.areaFill = (flags & seriesFlagAreaFill) != 0;
    s.dashed = (flags & seriesFlagDashed) != 0;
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
    if (axis < 0 ||
        axis > chartAxisY ||
        colorSlot < 0 ||
        colorSlot >= chartColorSlotCount ||
        (flags & ~allRefLineFlags) != 0) {
      failed = true;
      return;
    }
    referenceLines.add(NvChartReferenceLine(
      axis: axis,
      value: value,
      colorSlot: NvChartColorSlot.fromWire(colorSlot),
      dashed: (flags & refLineFlagDashed) != 0,
      label: label,
    ));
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
    if (row < 0 ||
        row >= maxHeatmapDim ||
        col < 0 ||
        col >= maxHeatmapDim ||
        colorSlot < 0 ||
        colorSlot >= chartColorSlotCount ||
        flags != 0) {
      failed = true;
      return;
    }
    heatmapCells.add(NvChartHeatmapCell(
      row: row,
      col: col,
      value: value,
      colorSlot: NvChartColorSlot.fromWire(colorSlot),
      label: label,
    ));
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
        yScale: yScale,
        yFormat: yFormat,
        weighting: weighting,
        yMin: yMin,
        yMax: yMax,
        xTitle: xTitle,
        yTitle: yTitle,
        xLabels: List<String>.unmodifiable(xLabels),
        yLabels: List<String>.unmodifiable(yLabels),
        series: List<NvChartSeries>.unmodifiable(<NvChartSeries>[
          for (final ms in series)
            NvChartSeries(
              name: ms.name,
              colorSlot: ms.colorSlot,
              areaFill: ms.areaFill,
              dashed: ms.dashed,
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
