import 'dart:typed_data';

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_charts_flutter/nativeview_charts_flutter.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';

final _chartShape = TableShape(ChartTable.key, ChartTable.words, !ChartTable.dense, ChartTable.defaults);

NvSceneTree _chartScene({
  required int specId,
  int paletteId = 0,
  double borderRadius = 0.0,
  Rect chartRect = const Rect.fromLTWH(0, 0, 240, 140),
  Key64 frameId = const Key64(1, 0),
  List<int> dirtyResources = const <int>[],
  int? selectedGroup,
  int? selectedItem,
}) {
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 240, 140));
  final node = b.node(chartRect, parent: root);
  b
    ..pinSlot(_chartShape, 28)
    ..bits(_chartShape, node, ChartTable.spec, specId)
    ..bits(_chartShape, node, ChartTable.palette, paletteId)
    ..optBits(_chartShape, node, ChartTable.selectedGroup, selectedGroup)
    ..optBits(_chartShape, node, ChartTable.selectedItem, selectedItem)
    ..primarySlot(node, 28);
  if (borderRadius > 0.0) {
    b.f32(visualShape, node, VisualTable.borderRadius, borderRadius);
  }
  return b.tree(frameId: frameId, dirtyResources: dirtyResources);
}

int _countColor(Uint8List px, int width, int height, int packedRgba, {int tol = 10}) {
  final r = packedRgba & 0xFF;
  final g = (packedRgba >>> 8) & 0xFF;
  final b = (packedRgba >>> 16) & 0xFF;
  var count = 0;
  for (var y = 0; y < height; y++) {
    for (var x = 0; x < width; x++) {
      final p = pixelAt(px, width, x, y);
      if (p.$4 > 200 && (p.$1 - r).abs() <= tol && (p.$2 - g).abs() <= tol && (p.$3 - b).abs() <= tol) {
        count++;
      }
    }
  }
  return count;
}

/// Counts opaque pixels inside the chart whose RGB differs significantly from `bgRgba` (and
/// optionally `surfaceRgba`), proving non-tautological series/tile/cell strokes & fills painted.
int _countNonBg(Uint8List px, int width, int height, int bgRgba, {int? surfaceRgba, int tol = 16}) {
  bool matches(int packed, (int, int, int, int) p) {
    final r = packed & 0xFF;
    final g = (packed >>> 8) & 0xFF;
    final b = (packed >>> 16) & 0xFF;
    return (p.$1 - r).abs() <= tol && (p.$2 - g).abs() <= tol && (p.$3 - b).abs() <= tol;
  }

  var count = 0;
  for (var y = 0; y < height; y++) {
    for (var x = 0; x < width; x++) {
      final p = pixelAt(px, width, x, y);
      if (p.$4 < 200) continue;
      if (matches(bgRgba, p)) continue;
      if (surfaceRgba != null && matches(surfaceRgba, p)) continue;
      count++;
    }
  }
  return count;
}

void main() {
  test('all 7 chart kinds render non-bg series/tile/cell pixels via NvChartTablePainter', () async {
    final chartTablePainter = NvChartTablePainter();
    final painter = NvScenePainter(tablePainters: <NvTablePainter>[chartTablePainter]);
    final dark = NvChartPalette.defaultDark;
    final light = NvChartPalette.defaultLight;

    const barSpec = NvChartSpecData(
      kind: NvChartKind.bar,
      showLegend: true,
      xTitle: 'Month',
      yTitle: 'Load',
      xLabels: <String>['Jan', 'Feb', 'Mar'],
      series: <NvChartSeries>[
        NvChartSeries(
          name: 'CPU',
          colorSlot: NvChartColorSlot.series0,
          points: <NvChartDataPoint>[
            NvChartDataPoint(x: 0, y: 20),
            NvChartDataPoint(x: 1, y: 60),
            NvChartDataPoint(x: 2, y: 100),
          ],
        ),
      ],
      referenceLines: <NvChartReferenceLine>[
        NvChartReferenceLine(value: 75, dashed: true, label: 'SLA'),
      ],
    );
    const stackedSpec = NvChartSpecData(
      kind: NvChartKind.stackedBar,
      xLabels: <String>['Q1', 'Q2'],
      series: <NvChartSeries>[
        NvChartSeries(
          name: 'A',
          colorSlot: NvChartColorSlot.series0,
          points: <NvChartDataPoint>[NvChartDataPoint(x: 0, y: 30), NvChartDataPoint(x: 1, y: 50)],
        ),
        NvChartSeries(
          name: 'B',
          colorSlot: NvChartColorSlot.series2,
          points: <NvChartDataPoint>[NvChartDataPoint(x: 0, y: 40), NvChartDataPoint(x: 1, y: 60)],
        ),
      ],
    );
    const lineSpec = NvChartSpecData(
      kind: NvChartKind.line,
      xLabels: <String>['T0', 'T1', 'T2'],
      series: <NvChartSeries>[
        NvChartSeries(
          name: 'RPS',
          colorSlot: NvChartColorSlot.series1,
          points: <NvChartDataPoint>[
            NvChartDataPoint(x: 0, y: 10),
            NvChartDataPoint(x: 1, y: 90),
            NvChartDataPoint(x: 2, y: 50),
          ],
        ),
      ],
    );
    const areaSpec = NvChartSpecData(
      kind: NvChartKind.area,
      xLabels: <String>['T0', 'T1', 'T2'],
      series: <NvChartSeries>[
        NvChartSeries(
          name: 'RPS',
          colorSlot: NvChartColorSlot.series1,
          areaFill: true,
          points: <NvChartDataPoint>[
            NvChartDataPoint(x: 0, y: 10),
            NvChartDataPoint(x: 1, y: 90),
            NvChartDataPoint(x: 2, y: 50),
          ],
        ),
      ],
    );
    const sparkSpec = NvChartSpecData(
      kind: NvChartKind.sparkline,
      series: <NvChartSeries>[
        NvChartSeries(
          colorSlot: NvChartColorSlot.series3,
          points: <NvChartDataPoint>[
            NvChartDataPoint(x: 0, y: 5),
            NvChartDataPoint(x: 1, y: 35),
            NvChartDataPoint(x: 2, y: 15),
            NvChartDataPoint(x: 3, y: 60),
          ],
        ),
      ],
    );
    const tmSpec = NvChartSpecData(
      kind: NvChartKind.treemap,
      treemapGroups: <NvChartTreemapGroup>[
        NvChartTreemapGroup(
          label: 'Engine',
          colorSlot: NvChartColorSlot.series2,
          items: <NvChartTreemapItem>[
            NvChartTreemapItem(label: 'Core', detail: '60%', weight: 60, colorSlot: NvChartColorSlot.series0),
            NvChartTreemapItem(
                label: 'GPU', detail: '40%', weight: 40, colorSlot: NvChartColorSlot.series4, hatched: true),
          ],
        ),
      ],
    );
    const hmSpec = NvChartSpecData(
      kind: NvChartKind.heatmap,
      xLabels: <String>['A', 'B'],
      yLabels: <String>['R0', 'R1'],
      heatmapCells: <NvChartHeatmapCell>[
        NvChartHeatmapCell(row: 0, col: 0, value: 1, colorSlot: NvChartColorSlot.series0, label: '1'),
        NvChartHeatmapCell(row: 1, col: 1, value: 9, colorSlot: NvChartColorSlot.series4, label: '9'),
      ],
    );

    final resources = InMemorySceneResources(<int, (Key64, Uint8List)>{
      1: (ChartTable.specResourceKind, barSpec.encode()),
      2: (ChartTable.specResourceKind, stackedSpec.encode()),
      3: (ChartTable.specResourceKind, lineSpec.encode()),
      4: (ChartTable.specResourceKind, areaSpec.encode()),
      5: (ChartTable.specResourceKind, sparkSpec.encode()),
      6: (ChartTable.specResourceKind, tmSpec.encode()),
      7: (ChartTable.specResourceKind, hmSpec.encode()),
      10: (ChartTable.paletteResourceKind, light.encode()),
    });

    final barPx = await rasterize(240, 140, (c) {
      final saves = c.getSaveCount();
      painter.paint(c, _chartScene(specId: 1), Offset.zero, resources: resources);
      expect(c.getSaveCount(), saves);
    });
    expect(_countColor(barPx, 240, 140, dark.colorRgba(NvChartColorSlot.series0)), greaterThan(100),
        reason: 'bar chart painted series0 bars');

    final lightBarPx = await rasterize(240, 140, (c) {
      painter.paint(c, _chartScene(specId: 1, paletteId: 10), Offset.zero, resources: resources);
    });
    expect(_countColor(lightBarPx, 240, 140, light.bg), greaterThan(1000), reason: 'custom light palette applied');
    expect(_countColor(lightBarPx, 240, 140, light.colorRgba(NvChartColorSlot.series0)), greaterThan(100));

    final stackedPx = await rasterize(240, 140, (c) {
      painter.paint(c, _chartScene(specId: 2), Offset.zero, resources: resources);
    });
    expect(_countColor(stackedPx, 240, 140, dark.colorRgba(NvChartColorSlot.series0)), greaterThan(80),
        reason: 'stackedBar painted series0');
    expect(_countColor(stackedPx, 240, 140, dark.colorRgba(NvChartColorSlot.series2)), greaterThan(80),
        reason: 'stackedBar painted series2');

    final linePx = await rasterize(240, 140, (c) {
      painter.paint(c, _chartScene(specId: 3), Offset.zero, resources: resources);
    });
    expect(_countColor(linePx, 240, 140, dark.colorRgba(NvChartColorSlot.series1), tol: 24), greaterThan(40),
        reason: 'line chart painted series1 stroke');

    final areaPx = await rasterize(240, 140, (c) {
      painter.paint(c, _chartScene(specId: 4), Offset.zero, resources: resources);
    });
    expect(_countColor(areaPx, 240, 140, dark.colorRgba(NvChartColorSlot.series1), tol: 24), greaterThan(40));
    expect(_countNonBg(areaPx, 240, 140, dark.bg), greaterThan(_countNonBg(linePx, 240, 140, dark.bg) + 100),
        reason: 'area fill paints tinted interior beyond bare line stroke');

    final sparkPx = await rasterize(240, 140, (c) {
      painter.paint(c, _chartScene(specId: 5), Offset.zero, resources: resources);
    });
    expect(_countColor(sparkPx, 240, 140, dark.colorRgba(NvChartColorSlot.series3), tol: 24), greaterThan(40),
        reason: 'sparkline painted series3 stroke');

    final tmPx = await rasterize(240, 140, (c) {
      painter.paint(c, _chartScene(specId: 6), Offset.zero, resources: resources);
    });
    expect(_countNonBg(tmPx, 240, 140, dark.bg, surfaceRgba: dark.surface), greaterThan(500),
        reason: 'treemap painted tinted tiles, hatching, and header pill');

    final hmPx = await rasterize(240, 140, (c) {
      painter.paint(c, _chartScene(specId: 7), Offset.zero, resources: resources);
    });
    expect(_countNonBg(hmPx, 240, 140, dark.bg), greaterThan(400),
        reason: 'heatmap painted colored cells and labels');
    painter.dispose();
  });

  test('horizontal bars, log10, dashed lines, negative/empty/single-point, reversed/equal bounds render cleanly',
      () async {
    final painter = NvScenePainter(tablePainters: <NvTablePainter>[NvChartTablePainter()]);
    final dark = NvChartPalette.defaultDark;

    final specs = <int, NvChartSpecData>{
      1: const NvChartSpecData(
        kind: NvChartKind.bar,
        horizontal: true,
        xLabels: <String>['Alpha', 'Beta'],
        series: <NvChartSeries>[
          NvChartSeries(
            colorSlot: NvChartColorSlot.series0,
            points: <NvChartDataPoint>[NvChartDataPoint(x: 0, y: 40), NvChartDataPoint(x: 1, y: 90)],
          ),
        ],
        referenceLines: <NvChartReferenceLine>[NvChartReferenceLine(value: 60, dashed: true, label: 'Cap')],
      ),
      2: const NvChartSpecData(
        kind: NvChartKind.line,
        yScale: NvChartAxisScale.log10,
        series: <NvChartSeries>[
          NvChartSeries(
            colorSlot: NvChartColorSlot.series1,
            dashed: true,
            points: <NvChartDataPoint>[
              NvChartDataPoint(x: 0, y: 1),
              NvChartDataPoint(x: 1, y: 100),
              NvChartDataPoint(x: 2, y: 1000),
            ],
          ),
        ],
      ),
      3: const NvChartSpecData(
        kind: NvChartKind.bar,
        xLabels: <String>['Neg', 'Pos'],
        series: <NvChartSeries>[
          NvChartSeries(
            colorSlot: NvChartColorSlot.series4,
            points: <NvChartDataPoint>[NvChartDataPoint(x: 0, y: -40), NvChartDataPoint(x: 1, y: 60)],
          ),
        ],
      ),
      4: const NvChartSpecData(kind: NvChartKind.line, series: <NvChartSeries>[]),
      5: const NvChartSpecData(
        kind: NvChartKind.line,
        series: <NvChartSeries>[
          NvChartSeries(
            colorSlot: NvChartColorSlot.series2,
            points: <NvChartDataPoint>[NvChartDataPoint(x: 0, y: 42)],
          ),
        ],
      ),
      6: const NvChartSpecData(
        kind: NvChartKind.bar,
        yMin: 100,
        yMax: 20,
        series: <NvChartSeries>[
          NvChartSeries(
            colorSlot: NvChartColorSlot.series0,
            points: <NvChartDataPoint>[NvChartDataPoint(x: 0, y: 50), NvChartDataPoint(x: 1, y: 80)],
          ),
        ],
      ),
      7: const NvChartSpecData(
        kind: NvChartKind.line,
        yMin: 50,
        yMax: 50,
        series: <NvChartSeries>[
          NvChartSeries(
            colorSlot: NvChartColorSlot.series1,
            points: <NvChartDataPoint>[NvChartDataPoint(x: 0, y: 50), NvChartDataPoint(x: 1, y: 50)],
          ),
        ],
      ),
    };

    final resources = InMemorySceneResources(<int, (Key64, Uint8List)>{
      for (final e in specs.entries) e.key: (ChartTable.specResourceKind, e.value.encode()),
    });

    final hBarPx = await rasterize(240, 140, (c) => painter.paint(c, _chartScene(specId: 1), Offset.zero, resources: resources));
    expect(_countColor(hBarPx, 240, 140, dark.colorRgba(NvChartColorSlot.series0)), greaterThan(100),
        reason: 'horizontal bar painted series0');

    final logDashedPx = await rasterize(240, 140, (c) => painter.paint(c, _chartScene(specId: 2), Offset.zero, resources: resources));
    expect(_countColor(logDashedPx, 240, 140, dark.colorRgba(NvChartColorSlot.series1), tol: 24), greaterThan(20),
        reason: 'log10 dashed line painted series1');

    final negPx = await rasterize(240, 140, (c) => painter.paint(c, _chartScene(specId: 3), Offset.zero, resources: resources));
    expect(_countColor(negPx, 240, 140, dark.colorRgba(NvChartColorSlot.series4)), greaterThan(100),
        reason: 'negative/positive bar painted series4');

    final emptyPx = await rasterize(240, 140, (c) => painter.paint(c, _chartScene(specId: 4), Offset.zero, resources: resources));
    expect(_countColor(emptyPx, 240, 140, dark.bg), greaterThan(1000), reason: 'empty series renders cleanly');

    final singlePx = await rasterize(240, 140, (c) => painter.paint(c, _chartScene(specId: 5), Offset.zero, resources: resources));
    expect(_countColor(singlePx, 240, 140, dark.colorRgba(NvChartColorSlot.series2), tol: 24), greaterThan(12),
        reason: 'single-point series renders marker circle');

    final revPx = await rasterize(240, 140, (c) => painter.paint(c, _chartScene(specId: 6), Offset.zero, resources: resources));
    expect(_countColor(revPx, 240, 140, dark.colorRgba(NvChartColorSlot.series0)), greaterThan(100),
        reason: 'reversed yMin/yMax still renders bars');

    final eqPx = await rasterize(240, 140, (c) => painter.paint(c, _chartScene(specId: 7), Offset.zero, resources: resources));
    expect(_countColor(eqPx, 240, 140, dark.colorRgba(NvChartColorSlot.series1), tol: 24), greaterThan(40),
        reason: 'equal yMin/yMax still renders line');

    painter.dispose();
  });

  test('caches decoded ChartSpec/ChartPalette across warm frames and invalidates on dirtyResources', () async {
    final chartTablePainter = NvChartTablePainter();
    final painter = NvScenePainter(tablePainters: <NvTablePainter>[chartTablePainter]);
    final dark = NvChartPalette.defaultDark;

    final specA = const NvChartSpecData(
      kind: NvChartKind.bar,
      series: <NvChartSeries>[
        NvChartSeries(
          colorSlot: NvChartColorSlot.series0,
          points: <NvChartDataPoint>[NvChartDataPoint(x: 0, y: 100)],
        ),
      ],
    ).encode();
    final specB = const NvChartSpecData(
      kind: NvChartKind.bar,
      series: <NvChartSeries>[
        NvChartSeries(
          colorSlot: NvChartColorSlot.series4,
          points: <NvChartDataPoint>[NvChartDataPoint(x: 0, y: 100)],
        ),
      ],
    ).encode();

    final resources = InMemorySceneResources(<int, (Key64, Uint8List)>{
      1: (ChartTable.specResourceKind, specA),
    });

    final px1 = await rasterize(240, 140, (c) {
      painter.paint(c, _chartScene(specId: 1, frameId: const Key64(1, 0)), Offset.zero, resources: resources);
    });
    expect(chartTablePainter.decodeCount, 1);
    expect(_countColor(px1, 240, 140, dark.colorRgba(NvChartColorSlot.series0)), greaterThan(100));

    // Warm frame 2 (no dirty resources): zero re-decodes!
    await rasterize(240, 140, (c) {
      painter.paint(c, _chartScene(specId: 1, frameId: const Key64(2, 0)), Offset.zero, resources: resources);
    });
    expect(chartTablePainter.decodeCount, 1, reason: 'warm frame hits decoded spec cache');

    // Frame 3 marks resource 1 dirty with new bytes: cache misses once and paints series4!
    resources.map[1] = (ChartTable.specResourceKind, specB);
    final px3 = await rasterize(240, 140, (c) {
      painter.paint(
        c,
        _chartScene(specId: 1, frameId: const Key64(3, 0), dirtyResources: const <int>[1]),
        Offset.zero,
        resources: resources,
      );
    });
    expect(chartTablePainter.decodeCount, 2, reason: 'dirty resource invalidates cached spec');
    expect(_countColor(px3, 240, 140, dark.colorRgba(NvChartColorSlot.series4)), greaterThan(100));
    painter.dispose();
  });

  test('clips borderRadius and rejects invalid, empty, or foreign chart payloads cleanly', () async {
    final painter = NvScenePainter(tablePainters: <NvTablePainter>[NvChartTablePainter()]);
    const spec = NvChartSpecData(
      kind: NvChartKind.sparkline,
      series: <NvChartSeries>[
        NvChartSeries(
          points: <NvChartDataPoint>[NvChartDataPoint(x: 0, y: 1), NvChartDataPoint(x: 1, y: 5)],
        ),
      ],
    );
    final good = spec.encode();
    final tampered = Uint8List.fromList(good)..[12] ^= 0xFF;

    final resources = InMemorySceneResources(<int, (Key64, Uint8List)>{
      1: (ChartTable.specResourceKind, good),
      2: (ChartTable.specResourceKind, tampered),
      3: (ChartTable.specResourceKind, Uint8List(0)),
      4: (constId('nv.res.foreign'), good),
    });

    final clippedPx = await rasterize(240, 140, (c) {
      painter.paint(c, _chartScene(specId: 1, borderRadius: 24.0), Offset.zero, resources: resources);
    });
    expect(pixelAt(clippedPx, 240, 1, 1).$4, 0, reason: 'corner clipped by borderRadius');
    expect(pixelAt(clippedPx, 240, 120, 70).$4, 255, reason: 'interior painted');

    for (final badId in <int>[2, 3, 4, 99]) {
      final px = await rasterize(240, 140, (c) {
        final saves = c.getSaveCount();
        painter.paint(c, _chartScene(specId: badId), Offset.zero, resources: resources);
        expect(c.getSaveCount(), saves);
      });
      expect(pixelAt(px, 240, 120, 70).$4, 0, reason: 'bad resource $badId paints nothing');
    }
    painter.dispose();
  });

  test('renders selected treemap tile & heatmap cell with palette.focus and 0 extra spec decodes', () async {
    final chartTablePainter = NvChartTablePainter();
    final painter = NvScenePainter(tablePainters: <NvTablePainter>[chartTablePainter]);

    // Use a distinct magenta focus color so focus border pixels cannot collide with any series slot.
    final customPalette = NvChartPalette(
      bg: NvChartPalette.defaultDark.bg,
      surface: NvChartPalette.defaultDark.surface,
      grid: NvChartPalette.defaultDark.grid,
      axis: NvChartPalette.defaultDark.axis,
      text: NvChartPalette.defaultDark.text,
      textMuted: NvChartPalette.defaultDark.textMuted,
      focus: packRgba(255, 0, 220),
      threshold: NvChartPalette.defaultDark.threshold,
      series: NvChartPalette.defaultDark.series,
    );

    const tmSpec = NvChartSpecData(
      kind: NvChartKind.treemap,
      treemapGroups: <NvChartTreemapGroup>[
        NvChartTreemapGroup(
          label: 'Engine',
          colorSlot: NvChartColorSlot.series2,
          items: <NvChartTreemapItem>[
            NvChartTreemapItem(label: 'Core', detail: '60%', weight: 60, colorSlot: NvChartColorSlot.series1),
            NvChartTreemapItem(label: 'GPU', detail: '40%', weight: 40, colorSlot: NvChartColorSlot.series4),
          ],
        ),
      ],
    );
    const hmSpec = NvChartSpecData(
      kind: NvChartKind.heatmap,
      xLabels: <String>['A', 'B'],
      yLabels: <String>['R0', 'R1'],
      heatmapCells: <NvChartHeatmapCell>[
        NvChartHeatmapCell(row: 0, col: 0, value: 1, colorSlot: NvChartColorSlot.series1, label: '1'),
        NvChartHeatmapCell(row: 1, col: 1, value: 9, colorSlot: NvChartColorSlot.series4, label: '9'),
      ],
    );

    final resources = InMemorySceneResources(<int, (Key64, Uint8List)>{
      1: (ChartTable.specResourceKind, tmSpec.encode()),
      2: (ChartTable.specResourceKind, hmSpec.encode()),
      10: (ChartTable.paletteResourceKind, customPalette.encode()),
    });

    // Treemap unselected -> 0 focus pixels, 1 decode.
    final tmNone = await rasterize(240, 140, (c) {
      painter.paint(c, _chartScene(specId: 1, paletteId: 10, frameId: const Key64(1, 0)), Offset.zero,
          resources: resources);
    });
    expect(chartTablePainter.decodeCount, 1);
    expect(_countColor(tmNone, 240, 140, customPalette.focus, tol: 24), 0,
        reason: 'unselected treemap paints no focus border');

    // Treemap select (0, 0) (verifies 0-index optU32 bit0Present) -> focus border pixels, 0 extra decodes.
    final tmSel00 = await rasterize(240, 140, (c) {
      painter.paint(
        c,
        _chartScene(specId: 1, paletteId: 10, frameId: const Key64(2, 0), selectedGroup: 0, selectedItem: 0),
        Offset.zero,
        resources: resources,
      );
    });
    expect(chartTablePainter.decodeCount, 1, reason: 'selection change must not re-decode spec');
    expect(_countColor(tmSel00, 240, 140, customPalette.focus, tol: 24), greaterThan(80),
        reason: 'selected treemap tile (0, 0) paints palette.focus stroke');

    // Treemap select (0, 1) -> focus border pixels move, still 0 extra decodes.
    final tmSel01 = await rasterize(240, 140, (c) {
      painter.paint(
        c,
        _chartScene(specId: 1, paletteId: 10, frameId: const Key64(3, 0), selectedGroup: 0, selectedItem: 1),
        Offset.zero,
        resources: resources,
      );
    });
    expect(chartTablePainter.decodeCount, 1, reason: 'switching selected tile must not re-decode spec');
    expect(_countColor(tmSel01, 240, 140, customPalette.focus, tol: 24), greaterThan(60),
        reason: 'selected treemap tile (0, 1) paints palette.focus stroke');
    expect(tmSel00, isNot(equals(tmSel01)), reason: 'selecting different tiles changes rendered pixels');

    // Partial selection (only selectedGroup or only selectedItem) -> no selection highlight, 0 extra decodes.
    final tmPartialGroup = await rasterize(240, 140, (c) {
      painter.paint(
        c,
        _chartScene(specId: 1, paletteId: 10, frameId: const Key64(4, 0), selectedGroup: 0),
        Offset.zero,
        resources: resources,
      );
    });
    final tmPartialItem = await rasterize(240, 140, (c) {
      painter.paint(
        c,
        _chartScene(specId: 1, paletteId: 10, frameId: const Key64(5, 0), selectedItem: 0),
        Offset.zero,
        resources: resources,
      );
    });
    expect(chartTablePainter.decodeCount, 1);
    expect(_countColor(tmPartialGroup, 240, 140, customPalette.focus, tol: 24), 0,
        reason: 'partial selectedGroup without selectedItem paints no selection');
    expect(_countColor(tmPartialItem, 240, 140, customPalette.focus, tol: 24), 0,
        reason: 'partial selectedItem without selectedGroup paints no selection');

    // Heatmap unselected -> 0 focus pixels, decodeCount increments to 2 for heatmap spec.
    final hmNone = await rasterize(240, 140, (c) {
      painter.paint(c, _chartScene(specId: 2, paletteId: 10, frameId: const Key64(6, 0)), Offset.zero,
          resources: resources);
    });
    expect(chartTablePainter.decodeCount, 2);
    expect(_countColor(hmNone, 240, 140, customPalette.focus, tol: 24), 0,
        reason: 'unselected heatmap paints no focus border');

    // Heatmap select (1, 1) -> focus border pixels, still decodeCount == 2.
    final hmSel11 = await rasterize(240, 140, (c) {
      painter.paint(
        c,
        _chartScene(specId: 2, paletteId: 10, frameId: const Key64(7, 0), selectedGroup: 1, selectedItem: 1),
        Offset.zero,
        resources: resources,
      );
    });
    expect(chartTablePainter.decodeCount, 2, reason: 'heatmap selection change must not re-decode spec');
    expect(_countColor(hmSel11, 240, 140, customPalette.focus, tol: 24), greaterThan(60),
        reason: 'selected heatmap cell (1, 1) paints palette.focus stroke');

    // Heatmap select (0, 0) -> distinct raster with focus border, still decodeCount == 2.
    final hmSel00 = await rasterize(240, 140, (c) {
      painter.paint(
        c,
        _chartScene(specId: 2, paletteId: 10, frameId: const Key64(8, 0), selectedGroup: 0, selectedItem: 0),
        Offset.zero,
        resources: resources,
      );
    });
    expect(chartTablePainter.decodeCount, 2);
    expect(_countColor(hmSel00, 240, 140, customPalette.focus, tol: 24), greaterThan(60));
    expect(hmSel00, isNot(equals(hmSel11)));

    painter.dispose();
  });

  test('NvChartPainter reuses Cartesian axis/bar cache across selection-only repaints', () async {
    const spec = NvChartSpecData(
      kind: NvChartKind.bar,
      xLabels: <String>['Q1', 'Q2', 'Q3'],
      series: <NvChartSeries>[
        NvChartSeries(
          name: 'Rev',
          points: <NvChartDataPoint>[
            NvChartDataPoint(x: 0, y: 40),
            NvChartDataPoint(x: 1, y: 80),
            NvChartDataPoint(x: 2, y: 60),
          ],
        ),
      ],
    );
    final p = NvChartPainter();
    const bounds = Rect.fromLTWH(0, 0, 240, 140);
    await rasterize(240, 140, (c) => p.paint(c, bounds, spec, NvChartPalette.defaultDark));
    expect(p.debugCartesianCacheRebuilds, 1);
    await rasterize(
      240,
      140,
      (c) => p.paint(c, bounds, spec, NvChartPalette.defaultDark, selected: const NvChartSelection(0, 1)),
    );
    await rasterize(
      240,
      140,
      (c) => p.paint(c, bounds, spec, NvChartPalette.defaultDark, selected: const NvChartSelection(0, 2)),
    );
    expect(p.debugCartesianCacheRebuilds, 1, reason: 'selection-only repaints must hit Cartesian cache');
  });
}
