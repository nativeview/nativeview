import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_charts_flutter/nativeview_charts_flutter.dart';

void main() {
  testWidgets('NvChart renders standalone from spec and flat bytes without NvScenePainter',
      (WidgetTester tester) async {
    const barSpec = NvChartSpecData(
      kind: NvChartKind.bar,
      showLegend: true,
      xLabels: <String>['Q1', 'Q2'],
      series: <NvChartSeries>[
        NvChartSeries(
          name: 'Revenue',
          colorSlot: NvChartColorSlot.series0,
          points: <NvChartDataPoint>[
            NvChartDataPoint(x: 0, y: 40),
            NvChartDataPoint(x: 1, y: 80),
          ],
        ),
      ],
    );

    await tester.pumpWidget(
      const Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 240,
          height: 140,
          child: NvChart(
            spec: barSpec,
            title: 'Revenue',
          ),
        ),
      ),
    );

    expect(find.byType(NvChart), findsOneWidget);
    expect(find.bySemanticsLabel('Revenue'), findsOneWidget);

    final encoded = barSpec.encode();
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 240,
          height: 140,
          child: NvChart.fromBytes(
            specBytes: encoded,
            palette: NvChartPalette.defaultLight,
            ariaLabel: 'Quarterly revenue',
            borderRadius: 8.0,
          ),
        ),
      ),
    );
    expect(find.bySemanticsLabel('Quarterly revenue'), findsOneWidget);

    // Malformed bytes degrade cleanly without throwing.
    final bad = Uint8List.fromList(encoded)..[4] ^= 0xFF;
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SizedBox(
          width: 120,
          height: 80,
          child: NvChart.fromBytes(specBytes: bad),
        ),
      ),
    );
    expect(find.byType(NvChart), findsOneWidget);
  });

  testWidgets('NvChart dispatches onSelect when tapping heatmap cell', (WidgetTester tester) async {
    const hmSpec = NvChartSpecData(
      kind: NvChartKind.heatmap,
      xLabels: <String>['C0', 'C1'],
      yLabels: <String>['R0', 'R1'],
      heatmapCells: <NvChartHeatmapCell>[
        NvChartHeatmapCell(row: 0, col: 0, value: 1, colorSlot: NvChartColorSlot.series0, label: '1'),
        NvChartHeatmapCell(row: 0, col: 1, value: 5, colorSlot: NvChartColorSlot.series1, label: '5'),
        NvChartHeatmapCell(row: 1, col: 0, value: 7, colorSlot: NvChartColorSlot.series2, label: '7'),
        NvChartHeatmapCell(row: 1, col: 1, value: 9, colorSlot: NvChartColorSlot.series4, label: '9'),
      ],
    );

    NvChartSelection? selected;
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Align(
          alignment: Alignment.topLeft,
          child: SizedBox(
            width: 200,
            height: 120,
            child: NvChart(
              spec: hmSpec,
              selected: selected,
              onSelect: (sel) => selected = sel,
            ),
          ),
        ),
      ),
    );

    final frame = computeChartFrame(hmSpec, 200, 120);
    // Cell (row=0, col=1) sits in the upper-right quadrant of the 2x2 heatmap plot.
    final tapPos = Offset(
      frame.plot.x + frame.plot.w * 0.75,
      frame.plot.y + frame.plot.h * 0.25,
    );

    await tester.tapAt(tapPos);
    await tester.pump();
    expect(selected, const NvChartSelection(0, 1));
  });

  testWidgets('NvChart tap selection works inside unbounded SingleChildScrollView', (WidgetTester tester) async {
    const barSpec = NvChartSpecData(
      kind: NvChartKind.bar,
      xLabels: <String>['A', 'B'],
      series: <NvChartSeries>[
        NvChartSeries(
          name: 'Count',
          points: <NvChartDataPoint>[
            NvChartDataPoint(x: 0, y: 40),
            NvChartDataPoint(x: 1, y: 80),
          ],
        ),
      ],
    );

    NvChartSelection? selected;
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: SingleChildScrollView(
          child: Align(
            alignment: Alignment.topLeft,
            child: SizedBox(
              width: 240,
              height: 160,
              child: NvChart(
                spec: barSpec,
                onSelect: (sel) => selected = sel,
              ),
            ),
          ),
        ),
      ),
    );
    await tester.tapAt(const Offset(180, 90));
    await tester.pump();
    expect(selected, const NvChartSelection(0, 1));
  });
}
