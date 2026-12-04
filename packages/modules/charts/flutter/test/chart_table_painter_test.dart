import 'dart:typed_data';

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nve_charts_flutter/nve_charts_flutter.dart';
import 'package:nve_flutter/nve_flutter.dart';
import 'package:nve_flutter_test_support/nve_flutter_test_support.dart';

final _chartShape = TableShape(ChartTable.key, ChartTable.words, !ChartTable.dense, ChartTable.defaults);

NveSceneTree _chartScene({
  required int specId,
  int paletteId = 0,
  double borderRadius = 0.0,
  Rect chartRect = const Rect.fromLTWH(0, 0, 240, 140),
}) {
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 240, 140));
  final node = b.node(chartRect, parent: root);
  b
    ..pinSlot(_chartShape, 28)
    ..bits(_chartShape, node, ChartTable.spec, specId)
    ..bits(_chartShape, node, ChartTable.palette, paletteId)
    ..primarySlot(node, 28);
  if (borderRadius > 0.0) {
    b.f32(visualShape, node, VisualTable.borderRadius, borderRadius);
  }
  return b.tree();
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

void main() {
  test('bar, line, area, treemap, and heatmap render distinct series pixels via NveChartTablePainter', () async {
    final painter = NveScenePainter(tablePainters: <NveTablePainter>[NveChartTablePainter()]);
    final dark = NveChartPalette.defaultDark;
    final light = NveChartPalette.defaultLight;

    const barSpec = NveChartSpecData(
      kind: NveChartKind.bar,
      showLegend: true,
      xLabels: <String>['Jan', 'Feb', 'Mar'],
      series: <NveChartSeries>[
        NveChartSeries(
          name: 'CPU',
          colorSlot: NveChartColorSlot.series0,
          points: <NveChartDataPoint>[
            NveChartDataPoint(x: 0, y: 20),
            NveChartDataPoint(x: 1, y: 60),
            NveChartDataPoint(x: 2, y: 100),
          ],
        ),
      ],
      referenceLines: <NveChartReferenceLine>[
        NveChartReferenceLine(value: 75, dashed: true, label: 'SLA'),
      ],
    );
    const lineSpec = NveChartSpecData(
      kind: NveChartKind.area,
      xLabels: <String>['T0', 'T1', 'T2'],
      series: <NveChartSeries>[
        NveChartSeries(
          name: 'RPS',
          colorSlot: NveChartColorSlot.series1,
          areaFill: true,
          points: <NveChartDataPoint>[
            NveChartDataPoint(x: 0, y: 10),
            NveChartDataPoint(x: 1, y: 90),
            NveChartDataPoint(x: 2, y: 50),
          ],
        ),
      ],
    );
    const tmSpec = NveChartSpecData(
      kind: NveChartKind.treemap,
      treemapGroups: <NveChartTreemapGroup>[
        NveChartTreemapGroup(
          label: 'Engine',
          colorSlot: NveChartColorSlot.series2,
          items: <NveChartTreemapItem>[
            NveChartTreemapItem(label: 'Core', detail: '60%', weight: 60, colorSlot: NveChartColorSlot.series0),
            NveChartTreemapItem(
                label: 'GPU', detail: '40%', weight: 40, colorSlot: NveChartColorSlot.series4, hatched: true),
          ],
        ),
      ],
    );
    const hmSpec = NveChartSpecData(
      kind: NveChartKind.heatmap,
      xLabels: <String>['A', 'B'],
      yLabels: <String>['R0', 'R1'],
      heatmapCells: <NveChartHeatmapCell>[
        NveChartHeatmapCell(row: 0, col: 0, value: 1, colorSlot: NveChartColorSlot.series0, label: '1'),
        NveChartHeatmapCell(row: 1, col: 1, value: 9, colorSlot: NveChartColorSlot.series4, label: '9'),
      ],
    );

    final resources = InMemorySceneResources(<int, (Key64, Uint8List)>{
      1: (ChartTable.specResourceKind, barSpec.encode()),
      2: (ChartTable.specResourceKind, lineSpec.encode()),
      3: (ChartTable.specResourceKind, tmSpec.encode()),
      4: (ChartTable.specResourceKind, hmSpec.encode()),
      10: (ChartTable.paletteResourceKind, light.encode()),
    });

    final barPx = await rasterize(240, 140, (c) {
      final saves = c.getSaveCount();
      painter.paint(c, _chartScene(specId: 1), Offset.zero, resources: resources);
      expect(c.getSaveCount(), saves);
    });
    expect(_countColor(barPx, 240, 140, dark.colorRgba(NveChartColorSlot.series0)), greaterThan(100),
        reason: 'bar chart painted series0 bars');

    final lightBarPx = await rasterize(240, 140, (c) {
      painter.paint(c, _chartScene(specId: 1, paletteId: 10), Offset.zero, resources: resources);
    });
    expect(_countColor(lightBarPx, 240, 140, light.bg), greaterThan(1000), reason: 'custom light palette applied');
    expect(_countColor(lightBarPx, 240, 140, light.colorRgba(NveChartColorSlot.series0)), greaterThan(100));

    final linePx = await rasterize(240, 140, (c) {
      painter.paint(c, _chartScene(specId: 2), Offset.zero, resources: resources);
    });
    expect(_countColor(linePx, 240, 140, dark.colorRgba(NveChartColorSlot.series1), tol: 24), greaterThan(40),
        reason: 'area/line chart painted series1 stroke');

    final tmPx = await rasterize(240, 140, (c) {
      painter.paint(c, _chartScene(specId: 3), Offset.zero, resources: resources);
    });
    expect(tmPx, isNot(equals(barPx)));
    expect(pixelAt(tmPx, 240, 120, 70).$4, 255);

    final hmPx = await rasterize(240, 140, (c) {
      painter.paint(c, _chartScene(specId: 4), Offset.zero, resources: resources);
    });
    expect(hmPx, isNot(equals(tmPx)));
    expect(pixelAt(hmPx, 240, 100, 40).$4, 255);
    painter.dispose();
  });

  test('clips borderRadius and rejects invalid, empty, or foreign chart payloads cleanly', () async {
    final painter = NveScenePainter(tablePainters: <NveTablePainter>[NveChartTablePainter()]);
    const spec = NveChartSpecData(
      kind: NveChartKind.sparkline,
      series: <NveChartSeries>[
        NveChartSeries(
          points: <NveChartDataPoint>[NveChartDataPoint(x: 0, y: 1), NveChartDataPoint(x: 1, y: 5)],
        ),
      ],
    );
    final good = spec.encode();
    final tampered = Uint8List.fromList(good)..[12] ^= 0xFF;

    final resources = InMemorySceneResources(<int, (Key64, Uint8List)>{
      1: (ChartTable.specResourceKind, good),
      2: (ChartTable.specResourceKind, tampered),
      3: (ChartTable.specResourceKind, Uint8List(0)),
      4: (constId('nve.res.foreign'), good),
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
}
