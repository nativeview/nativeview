/// Deterministic [NvChartSpecData] builders for all 7 [NvChartKind] visualizations
/// matching `packages/modules/charts/example/src/scenes.rs`.
library;

import 'dart:math' as math;
import 'dart:typed_data';

import 'package:nativeview_charts_flutter/nativeview_charts_flutter.dart';

import 'state.dart';

/// Deterministic strictly-positive multiplier for dataset perturbation revision [rev].
double perturbChartValue(double base, int rev, int salt) {
  if (rev == 0) {
    return base;
  }
  final phase = (rev * 5 + salt * 3) % 7;
  final factor = switch (phase) {
    0 => 0.62,
    1 => 1.38,
    2 => 0.78,
    3 => 1.55,
    4 => 0.85,
    5 => 1.24,
    _ => 0.70,
  };
  return math.max(4.0, (base * factor).roundToDouble());
}

List<NvChartDataPoint> _perturbedPoints(List<double> values, int rev, int offset) =>
    <NvChartDataPoint>[
      for (var i = 0; i < values.length; i++)
        NvChartDataPoint(x: i.toDouble(), y: perturbChartValue(values[i], rev, offset + i)),
    ];

/// Counts total plotted data points, treemap tiles, or heatmap cells in [spec].
int countSpecDataPoints(NvChartSpecData spec) {
  var total = 0;
  for (final s in spec.series) {
    total += s.points.length;
  }
  for (final g in spec.treemapGroups) {
    total += g.items.length;
  }
  total += spec.heatmapCells.length;
  return total;
}

/// Builds the [NvChartSpecData] for [config].
NvChartSpecData buildShowcaseChartSpec(ChartsShowcaseConfig config) {
  final rev = config.revision;
  return switch (config.kind) {
    NvChartKind.line => NvChartSpecData(
        kind: NvChartKind.line,
        showGrid: true,
        showAxes: true,
        showLegend: true,
        yScale: config.yScale,
        yFormat: NvChartAxisFormat.number,
        xTitle: 'Load Tier',
        yTitle: 'Req/s',
        xLabels: const <String>['T1', 'T2', 'T3', 'T4', 'T5', 'T6'],
        series: <NvChartSeries>[
          NvChartSeries(
            name: 'Edge',
            colorSlot: NvChartColorSlot.series0,
            points: _perturbedPoints(const <double>[12, 48, 155, 460, 1020, 1880], rev, 0),
          ),
          NvChartSeries(
            name: 'Origin',
            colorSlot: NvChartColorSlot.series1,
            dashed: true,
            points: _perturbedPoints(const <double>[8, 26, 88, 240, 620, 1240], rev, 11),
          ),
        ],
        referenceLines: const <NvChartReferenceLine>[
          NvChartReferenceLine(value: 500, dashed: true, label: 'SLA'),
        ],
      ),
    NvChartKind.area => NvChartSpecData(
        kind: NvChartKind.area,
        showGrid: true,
        showAxes: true,
        showLegend: true,
        yScale: config.yScale,
        yFormat: NvChartAxisFormat.auto,
        xTitle: 'Window',
        yTitle: 'Ops',
        xLabels: const <String>['00h', '04h', '08h', '12h', '16h', '20h'],
        series: <NvChartSeries>[
          NvChartSeries(
            name: 'Total',
            colorSlot: NvChartColorSlot.series0,
            areaFill: true,
            points: _perturbedPoints(const <double>[18, 64, 190, 520, 940, 1480], rev, 3),
          ),
          NvChartSeries(
            name: 'Cached',
            colorSlot: NvChartColorSlot.series3,
            areaFill: true,
            points: _perturbedPoints(const <double>[10, 36, 110, 290, 540, 880], rev, 17),
          ),
        ],
        referenceLines: const <NvChartReferenceLine>[
          NvChartReferenceLine(value: 600, dashed: true, label: 'Target'),
        ],
      ),
    NvChartKind.bar => NvChartSpecData(
        kind: NvChartKind.bar,
        showGrid: true,
        showAxes: true,
        showLegend: true,
        yScale: config.yScale,
        yFormat: NvChartAxisFormat.number,
        xTitle: 'Region',
        yTitle: 'Sessions',
        xLabels: const <String>['US-E', 'US-W', 'EU-C', 'AP-N', 'SA-E'],
        series: <NvChartSeries>[
          NvChartSeries(
            name: 'Skia',
            colorSlot: NvChartColorSlot.series0,
            points: _perturbedPoints(const <double>[24, 120, 380, 890, 1340], rev, 5),
          ),
          NvChartSeries(
            name: 'Web',
            colorSlot: NvChartColorSlot.series2,
            points: _perturbedPoints(const <double>[16, 84, 260, 640, 1020], rev, 19),
          ),
        ],
        referenceLines: const <NvChartReferenceLine>[
          NvChartReferenceLine(value: 700, dashed: true, label: 'Cap'),
        ],
      ),
    NvChartKind.stackedBar => NvChartSpecData(
        kind: NvChartKind.stackedBar,
        showGrid: true,
        showAxes: true,
        showLegend: true,
        yScale: config.yScale,
        yFormat: NvChartAxisFormat.number,
        xTitle: 'Batch',
        yTitle: 'Units',
        xLabels: const <String>['B1', 'B2', 'B3', 'B4', 'B5'],
        series: <NvChartSeries>[
          NvChartSeries(
            name: 'Layout',
            colorSlot: NvChartColorSlot.series0,
            points: _perturbedPoints(const <double>[18, 42, 95, 210, 440], rev, 7),
          ),
          NvChartSeries(
            name: 'Paint',
            colorSlot: NvChartColorSlot.series1,
            points: _perturbedPoints(const <double>[28, 68, 140, 320, 520], rev, 23),
          ),
          NvChartSeries(
            name: 'Commit',
            colorSlot: NvChartColorSlot.series4,
            points: _perturbedPoints(const <double>[14, 32, 74, 150, 260], rev, 31),
          ),
        ],
        referenceLines: const <NvChartReferenceLine>[
          NvChartReferenceLine(value: 500, dashed: true, label: 'Budget'),
        ],
      ),
    NvChartKind.sparkline => NvChartSpecData(
        kind: NvChartKind.sparkline,
        showGrid: false,
        showAxes: false,
        showLegend: false,
        series: <NvChartSeries>[
          NvChartSeries(
            name: 'FPS',
            colorSlot: NvChartColorSlot.series1,
            areaFill: true,
            points: _perturbedPoints(
              const <double>[42, 48, 45, 56, 61, 58, 72, 69, 84, 79, 92, 88, 96, 91, 108, 114],
              rev,
              9,
            ),
          ),
        ],
      ),
    NvChartKind.treemap => _buildTreemapSpec(rev),
    NvChartKind.heatmap => _buildHeatmapSpec(rev),
    NvChartKind.pie || NvChartKind.donut => NvChartSpecData(
        kind: config.kind,
        showGrid: false,
        showAxes: false,
        showLegend: true,
        series: <NvChartSeries>[
          NvChartSeries(
            name: 'Split',
            colorSlot: NvChartColorSlot.series0,
            points: _perturbedPoints(const <double>[58, 27, 15], rev, 13),
          ),
        ],
      ),
    NvChartKind.composed => NvChartSpecData(
        kind: NvChartKind.composed,
        showGrid: true,
        showAxes: true,
        showLegend: true,
        yScale: config.yScale,
        xLabels: const <String>['Q1', 'Q2', 'Q3', 'Q4'],
        series: <NvChartSeries>[
          NvChartSeries(
            name: 'Orders',
            colorSlot: NvChartColorSlot.series0,
            seriesKind: 1,
            points: _perturbedPoints(const <double>[120, 185, 210, 260], rev, 17),
          ),
          NvChartSeries(
            name: 'Conv',
            colorSlot: NvChartColorSlot.series1,
            seriesKind: 3,
            secondaryAxis: true,
            points: _perturbedPoints(const <double>[14, 22, 27, 35], rev, 21),
          ),
        ],
      ),
  };
}

NvChartSpecData _buildTreemapSpec(int rev) {
  NvChartTreemapItem tile(
    String name,
    double base,
    int salt,
    NvChartColorSlot slot, {
    bool hatched = false,
  }) {
    final w = perturbChartValue(base, rev, salt);
    return NvChartTreemapItem(
      label: name,
      detail: '${w.round()} KB',
      weight: w,
      colorSlot: slot,
      hatched: hatched,
    );
  }

  return NvChartSpecData(
    kind: NvChartKind.treemap,
    showGrid: false,
    showAxes: false,
    showLegend: false,
    treemapGroups: <NvChartTreemapGroup>[
      NvChartTreemapGroup(
        label: 'Core',
        colorSlot: NvChartColorSlot.series0,
        items: <NvChartTreemapItem>[
          tile('store', 120, 1, NvChartColorSlot.series0),
          tile('layout', 92, 2, NvChartColorSlot.series1),
          tile('abi', 58, 3, NvChartColorSlot.series5, hatched: true),
        ],
      ),
      NvChartTreemapGroup(
        label: 'Backends',
        colorSlot: NvChartColorSlot.series2,
        items: <NvChartTreemapItem>[
          tile('skia', 145, 4, NvChartColorSlot.series2),
          tile('web', 84, 5, NvChartColorSlot.series3),
        ],
      ),
      NvChartTreemapGroup(
        label: 'Modules',
        colorSlot: NvChartColorSlot.series4,
        items: <NvChartTreemapItem>[
          tile('charts', 76, 6, NvChartColorSlot.series4),
          tile('gauge', 38, 7, NvChartColorSlot.series1),
        ],
      ),
    ],
  );
}

NvChartSpecData _buildHeatmapSpec(int rev) {
  const rows = <String>['Line', 'Bar', 'Tree', 'Heat'];
  const cols = <String>['Skia', 'Web', 'Apple', 'Qt', 'GTK'];
  const baseVals = <List<double>>[
    <double>[12, 18, 14, 22, 26],
    <double>[16, 15, 19, 28, 31],
    <double>[34, 29, 38, 44, 48],
    <double>[21, 24, 27, 36, 41],
  ];
  final cells = <NvChartHeatmapCell>[];
  for (var r = 0; r < baseVals.length; r++) {
    for (var c = 0; c < baseVals[r].length; c++) {
      final val = perturbChartValue(baseVals[r][c], rev, r * 5 + c);
      final slot = val < 20
          ? NvChartColorSlot.series1
          : val < 32
              ? NvChartColorSlot.series0
              : val < 44
                  ? NvChartColorSlot.series2
                  : NvChartColorSlot.series4;
      cells.add(
        NvChartHeatmapCell(
          row: r,
          col: c,
          value: val,
          colorSlot: slot,
          label: '${val.round()}ms',
        ),
      );
    }
  }
  return NvChartSpecData(
    kind: NvChartKind.heatmap,
    showGrid: false,
    showAxes: false,
    showLegend: false,
    xTitle: 'Host',
    yTitle: 'Kind',
    xLabels: cols,
    yLabels: rows,
    heatmapCells: cells,
  );
}

/// Encodes [config]'s `nv.res.chart_spec` payload and computes its telemetry metrics.
(Uint8List, ChartSpecMetrics) encodeShowcaseChartSpec(ChartsShowcaseConfig config) {
  final spec = buildShowcaseChartSpec(config);
  final bytes = spec.encode();
  return (bytes, ChartSpecMetrics(pointCount: countSpecDataPoints(spec), byteCount: bytes.length));
}
