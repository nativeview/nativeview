import 'dart:typed_data';

import 'package:nve_charts_dart/nve_charts_dart.dart';
import 'package:nve_host/nve_host.dart';
import 'package:test/test.dart';

void main() {
  test('ChartTable and NveChartSpec generated mirrors match Rust spec', () {
    expect(NveChartsTables.all, hasLength(1));
    expect(ChartTable.key, constId('nve.chart'));
    expect(ChartTable.specResourceKind, NveChartSpec.kind);
    expect(ChartTable.paletteResourceKind, constId('nve.res.chart_palette'));
  });

  test('NveChartSpecData roundtrips through generated NveChartSpec decoder and rejects tampered bytes', () {
    const spec = NveChartSpecData(
      kind: NveChartKind.bar,
      showGrid: true,
      showAxes: true,
      showLegend: true,
      yFormat: NveChartAxisFormat.percent,
      xTitle: 'Quarter',
      yTitle: 'Share',
      xLabels: <String>['Q1', 'Q2'],
      series: <NveChartSeries>[
        NveChartSeries(
          name: 'Alpha',
          colorSlot: NveChartColorSlot.series1,
          points: <NveChartDataPoint>[
            NveChartDataPoint(x: 0, y: 25),
            NveChartDataPoint(x: 1, y: 75),
          ],
        ),
      ],
      referenceLines: <NveChartReferenceLine>[
        NveChartReferenceLine(value: 50, dashed: true, label: 'Target'),
      ],
    );
    final bytes = spec.encode();
    expect(NveChartSpec.validate(bytes), isNull);

    final decoded = NveChartSpecData.decode(bytes)!;
    expect(decoded.kind, NveChartKind.bar);
    expect(decoded.showLegend, isTrue);
    expect(decoded.yFormat, NveChartAxisFormat.percent);
    expect(decoded.xTitle, 'Quarter');
    expect(decoded.xLabels, <String>['Q1', 'Q2']);
    expect(decoded.series.single.name, 'Alpha');
    expect(decoded.series.single.points.map((p) => p.y), <double>[25.0, 75.0]);
    expect(decoded.referenceLines.single.dashed, isTrue);

    // Flipping a payload byte invalidates the XXH64 content hash.
    final tampered = Uint8List.fromList(bytes)..[12] ^= 1;
    expect(NveChartSpecData.decode(tampered), isNull);
    expect(NveChartSpecData.decode(Uint8List(0)), isNull);
  });

  test('NveChartPalette encode/decode roundtrips all 14 slots', () {
    final encoded = NveChartPalette.defaultLight.encode();
    final decoded = NveChartPalette.decode(encoded)!;
    expect(decoded.bg, NveChartPalette.defaultLight.bg);
    expect(decoded.series, NveChartPalette.defaultLight.series);
    expect(NveChartPalette.decode(Uint8List(12)), isNull);
  });

  test('ChartLayout computes axes, bars, treemap, and heatmap deterministically', () {
    const barSpec = NveChartSpecData(
      kind: NveChartKind.bar,
      xLabels: <String>['A', 'B', 'C'],
      series: <NveChartSeries>[
        NveChartSeries(
          points: <NveChartDataPoint>[
            NveChartDataPoint(x: 0, y: 10),
            NveChartDataPoint(x: 1, y: 40),
            NveChartDataPoint(x: 2, y: 80),
          ],
        ),
      ],
    );
    final frame = computeChartFrame(barSpec, 300, 180);
    final axis = computeChartValueAxis(barSpec);
    expect(axis.min, 0.0);
    expect(axis.max, greaterThanOrEqualTo(80.0));
    final bars = computeChartBars(barSpec, frame.plot, axis);
    expect(bars, hasLength(3));
    expect(bars[2].rect.h, greaterThan(bars[0].rect.h));

    expect(formatChartAxisValue(1500, NveChartAxisFormat.durationNs), '1.5µs');
    expect(formatChartAxisValue(2048, NveChartAxisFormat.bytes), '2KB');
    expect(truncateChartLabel('abcdef', 4), 'abc…');

    const tmSpec = NveChartSpecData(
      kind: NveChartKind.treemap,
      treemapGroups: <NveChartTreemapGroup>[
        NveChartTreemapGroup(
          label: 'Core',
          items: <NveChartTreemapItem>[
            NveChartTreemapItem(label: 'A', detail: '60%', weight: 60),
            NveChartTreemapItem(label: 'B', detail: '40%', weight: 40, hatched: true),
          ],
        ),
      ],
    );
    final tm = computeChartTreemap(tmSpec, 300, 200);
    expect(tm.groups, hasLength(1));
    expect(tm.tiles, hasLength(2));

    const hmSpec = NveChartSpecData(
      kind: NveChartKind.heatmap,
      xLabels: <String>['C0', 'C1'],
      yLabels: <String>['R0', 'R1'],
      heatmapCells: <NveChartHeatmapCell>[
        NveChartHeatmapCell(row: 0, col: 0, value: 1, label: '1'),
        NveChartHeatmapCell(row: 1, col: 1, value: 2, label: '2'),
      ],
    );
    final hm = computeChartHeatmap(hmSpec, computeChartFrame(hmSpec, 200, 160).plot);
    expect(hm.rows, 2);
    expect(hm.cols, 2);
    expect(hm.cells, hasLength(2));
  });
}
