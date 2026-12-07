import 'dart:typed_data';

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_charts_flutter/nativeview_charts_flutter.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';

final _chartShape = TableShape(ChartTable.key, ChartTable.words, !ChartTable.dense, ChartTable.defaults);

NvSceneTree _parityScene(int specId, int paletteId, int frame) {
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 160, 96));
  final node = b.node(const Rect.fromLTWH(0, 0, 160, 96), parent: root);
  b
    ..pinSlot(_chartShape, 28)
    ..bits(_chartShape, node, ChartTable.spec, specId)
    ..bits(_chartShape, node, ChartTable.palette, paletteId)
    ..primarySlot(node, 28);
  return b.tree(frameId: Key64(frame, 0));
}

(int, int, int, int) _unpack(int packed) =>
    (packed & 0xFF, (packed >>> 8) & 0xFF, (packed >>> 16) & 0xFF, (packed >>> 24) & 0xFF);

(int, int, int, int) _blendOver(int dstPacked, int srcPacked, double alpha) {
  final d = _unpack(dstPacked);
  final s = _unpack(srcPacked);
  final a = (255.0 * alpha).round().clamp(0, 255);
  final inv = 255 - a;
  int mix(int sc, int dc) => (sc * a + dc * inv + 127) ~/ 255;
  return (mix(s.$1, d.$1), mix(s.$2, d.$2), mix(s.$3, d.$3), 255);
}

void _checkProbes(
  String chartName,
  Uint8List px,
  List<(String, int, int, (int, int, int, int))> probes, {
  int tol = 4,
}) {
  for (final (label, x, y, exp) in probes) {
    final got = pixelAt(px, 160, x, y);
    final ok = (got.$1 - exp.$1).abs() <= tol &&
        (got.$2 - exp.$2).abs() <= tol &&
        (got.$3 - exp.$3).abs() <= tol &&
        (got.$4 - exp.$4).abs() <= tol;
    expect(ok, isTrue, reason: '$chartName probe "$label" at ($x,$y): got $got expected $exp +/-$tol');
  }
}

void main() {
  test('canonical 160x96 cross-host chart parity matrix (StackedBar, Area, Heatmap)', () async {
    final pal = NvChartPalette.defaultDark;
    final bg = _unpack(pal.bg);
    final s0 = _unpack(pal.series[0]);
    final s1 = _unpack(pal.series[1]);
    final th = _unpack(pal.threshold);

    const stackedBar = NvChartSpecData(
      kind: NvChartKind.stackedBar,
      showAxes: false,
      showGrid: true,
      showLegend: false,
      yMin: 0.0,
      yMax: 100.0,
      series: <NvChartSeries>[
        NvChartSeries(
          colorSlot: NvChartColorSlot.series0,
          points: <NvChartDataPoint>[NvChartDataPoint(x: 0, y: 40), NvChartDataPoint(x: 1, y: 20)],
        ),
        NvChartSeries(
          colorSlot: NvChartColorSlot.series1,
          points: <NvChartDataPoint>[NvChartDataPoint(x: 0, y: 40), NvChartDataPoint(x: 1, y: 60)],
        ),
      ],
      referenceLines: <NvChartReferenceLine>[
        NvChartReferenceLine(value: 90.0, colorSlot: NvChartColorSlot.threshold, dashed: false),
      ],
    );

    const area = NvChartSpecData(
      kind: NvChartKind.area,
      showAxes: false,
      showGrid: false,
      showLegend: false,
      yMin: 0.0,
      yMax: 100.0,
      series: <NvChartSeries>[
        NvChartSeries(
          colorSlot: NvChartColorSlot.series0,
          areaFill: true,
          points: <NvChartDataPoint>[
            NvChartDataPoint(x: 0, y: 20),
            NvChartDataPoint(x: 1, y: 80),
            NvChartDataPoint(x: 2, y: 80),
          ],
        ),
      ],
    );

    const heatmap = NvChartSpecData(
      kind: NvChartKind.heatmap,
      showAxes: false,
      showGrid: false,
      showLegend: false,
      heatmapCells: <NvChartHeatmapCell>[
        NvChartHeatmapCell(row: 0, col: 0, value: 1, colorSlot: NvChartColorSlot.series0),
        NvChartHeatmapCell(row: 0, col: 1, value: 2, colorSlot: NvChartColorSlot.series1),
        NvChartHeatmapCell(row: 1, col: 0, value: 3, colorSlot: NvChartColorSlot.series2),
        NvChartHeatmapCell(row: 1, col: 1, value: 4, colorSlot: NvChartColorSlot.series4),
      ],
    );

    final resources = InMemorySceneResources(<int, (Key64, Uint8List)>{
      1: (ChartTable.specResourceKind, stackedBar.encode()),
      2: (ChartTable.specResourceKind, area.encode()),
      3: (ChartTable.specResourceKind, heatmap.encode()),
      10: (ChartTable.paletteResourceKind, pal.encode()),
    });

    final painter = NvScenePainter(tablePainters: <NvTablePainter>[NvChartTablePainter()]);
    final barPx = await rasterize(160, 96, (c) => painter.paint(c, _parityScene(1, 10, 1), Offset.zero, resources: resources));
    _checkProbes('stacked_bar_160x96', barPx, [
      ('corner_transparent', 0, 0, (0, 0, 0, 0)),
      ('top_bg_strip', 80, 4, bg),
      ('sky_above_bars', 43, 15, bg),
      ('cat0_series0', 43, 71, s0),
      ('cat0_series1', 43, 41, s1),
      ('cat1_series0', 110, 79, s0),
      ('cat1_series1', 110, 49, s1),
      ('inter_bar_bg', 77, 60, bg),
      ('threshold_line', 110, 19, th),
    ]);

    final areaPx = await rasterize(160, 96, (c) => painter.paint(c, _parityScene(2, 10, 2), Offset.zero, resources: resources));
    _checkProbes('area_160x96', areaPx, [
      ('corner_transparent', 0, 0, (0, 0, 0, 0)),
      ('top_bg_strip', 80, 4, bg),
      ('above_ramp_bg', 24, 20, bg),
      ('flat_top_stroke', 110, 26, s0),
      ('area_fill_interior', 110, 56, _blendOver(pal.bg, pal.series[0], 0.16)),
      ('below_plot_bg', 110, 91, bg),
    ]);

    final hmPx = await rasterize(160, 96, (c) => painter.paint(c, _parityScene(3, 10, 3), Offset.zero, resources: resources));
    _checkProbes('heatmap_160x96', hmPx, [
      ('corner_transparent', 0, 0, (0, 0, 0, 0)),
      ('top_bg_strip', 80, 4, bg),
      ('cell_0_0_series0', 45, 29, _blendOver(pal.bg, pal.series[0], 0.28)),
      ('cell_0_1_series1', 114, 29, _blendOver(pal.bg, pal.series[1], 0.28)),
      ('cell_1_0_series2', 45, 66, _blendOver(pal.bg, pal.series[2], 0.28)),
      ('cell_1_1_series4', 114, 66, _blendOver(pal.bg, pal.series[4], 0.28)),
      ('center_gap_bg', 79, 47, bg),
    ]);

    painter.dispose();
  });
}
