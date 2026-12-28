import 'dart:typed_data';

import 'package:nativeview_charts_dart/nativeview_charts_dart.dart';
import 'package:nativeview_host/nativeview_host.dart';

/// Minimal zero-dependency assertion recorder (runs on both Dart VM and `dart2js`).
final class ChartsCheck {
  int passed = 0;
  int failed = 0;
  final List<String> failures = <String>[];

  void that(bool cond, String what) {
    if (cond) {
      passed++;
    } else {
      failed++;
      failures.add(what);
    }
  }

  void eq(Object? actual, Object? expected, String what) =>
      that(actual == expected, '$what: expected $expected, got $actual');

  void throwsArg(void Function() fn, String what) {
    try {
      fn();
      failed++;
      failures.add('$what: expected ArgumentError, none thrown');
    } on ArgumentError {
      passed++;
    } catch (e) {
      failed++;
      failures.add('$what: expected ArgumentError, got $e');
    }
  }
}

Uint8List _rehash(Uint8List raw) {
  final out = Uint8List.fromList(raw);
  final view = ByteData.sublistView(out);
  final hash = (Xxh64Hasher()..update(out, 12, out.length)).digest();
  view.setUint32(4, hash.lo, Endian.little);
  view.setUint32(8, hash.hi, Endian.little);
  return out;
}

void runChartsSuite(ChartsCheck c) {
  // Generated table + codec metadata.
  c.eq(NvChartsTables.all.length, 1, 'NvChartsTables.all length');
  c.eq(ChartTable.key, constId('nv.chart'), 'ChartTable.key');
  c.eq(ChartTable.specResourceKind, NvChartSpec.kind, 'specResourceKind');
  c.eq(ChartTable.paletteResourceKind, constId('nv.res.chart_palette'), 'paletteResourceKind');
  c.eq(ChartTable.selectedGroup.opt, OptEncoding.bit0Present, 'selectedGroup opt encoding');
  c.eq(ChartTable.selectedItem.opt, OptEncoding.bit0Present, 'selectedItem opt encoding');
  c.eq(ChartTable.eventSelect, 0, 'eventSelect wire id');
  c.eq(NvChartEventSet.select, ChartTable.listenerSelect, 'NvChartEventSet.select');

  // NvChartSelection value equality, hashCode, and toString.
  const selA = NvChartSelection(1, 2);
  const selB = NvChartSelection(1, 2);
  const selDiffGroup = NvChartSelection(0, 2);
  const selDiffItem = NvChartSelection(1, 3);
  c.eq(selA.groupIdx, 1, 'selection groupIdx');
  c.eq(selA.itemIdx, 2, 'selection itemIdx');
  c.that(selA == selB, 'equal selections compare equal');
  c.eq(selA.hashCode, selB.hashCode, 'equal selections have equal hashCode');
  c.that(selA != selDiffGroup, 'different groupIdx not equal');
  c.that(selA != selDiffItem, 'different itemIdx not equal');
  c.that(<NvChartSelection>{selA}.contains(selB), 'selection usable in Set');
  c.eq(selA.toString(), 'NvChartSelection(1, 2)', 'selection toString');

  // Roundtrip & XXH64 tamper rejection.
  const spec = NvChartSpecData(
    kind: NvChartKind.bar,
    showGrid: true,
    showAxes: true,
    showLegend: true,
    yFormat: NvChartAxisFormat.percent,
    xTitle: 'Quarter',
    yTitle: 'Share',
    xLabels: <String>['Q1', 'Q2'],
    series: <NvChartSeries>[
      NvChartSeries(
        name: 'Alpha',
        colorSlot: NvChartColorSlot.series1,
        points: <NvChartDataPoint>[
          NvChartDataPoint(x: 0, y: 25),
          NvChartDataPoint(x: 1, y: 75),
        ],
      ),
    ],
    referenceLines: <NvChartReferenceLine>[
      NvChartReferenceLine(value: 50, dashed: true, label: 'Target'),
    ],
  );
  final bytes = spec.encode();
  c.eq(NvChartSpec.validate(bytes), null, 'encoded spec validates');

  final decoded = NvChartSpecData.decode(bytes);
  c.that(decoded != null, 'decode succeeds');
  if (decoded != null) {
    c.eq(decoded.kind, NvChartKind.bar, 'kind');
    c.eq(decoded.showLegend, true, 'showLegend');
    c.eq(decoded.yFormat, NvChartAxisFormat.percent, 'yFormat');
    c.eq(decoded.xTitle, 'Quarter', 'xTitle');
    c.eq(decoded.xLabels.length, 2, 'xLabels length');
    c.eq(decoded.series.single.name, 'Alpha', 'series name');
    c.eq(decoded.series.single.points[0].y, 25.0, 'pt0.y');
    c.eq(decoded.series.single.points[1].y, 75.0, 'pt1.y');
    c.eq(decoded.referenceLines.single.dashed, true, 'refLine dashed');
  }

  final tampered = Uint8List.fromList(bytes)..[12] ^= 1;
  c.eq(NvChartSpecData.decode(tampered), null, 'tampered hash rejected');
  c.eq(NvChartSpecData.decode(Uint8List(0)), null, 'empty buffer rejected');

  // O(1) header scalar pre-validation rejects invalid kind/flags/yScale/yFormat/weighting
  // even when the XXH64 hash matches the corrupted header words.
  for (final (label, byteOff, badVal) in <(String, int, int)>[
    ('invalid kind', 12, 99),
    ('invalid flags', 16, 1 << 10),
    ('invalid yScale', 20, 7),
    ('invalid yFormat', 24, 9),
    ('invalid weighting', 28, 5),
  ]) {
    final bad = Uint8List.fromList(bytes);
    ByteData.sublistView(bad).setUint32(byteOff, badVal, Endian.little);
    c.eq(NvChartSpecData.decode(_rehash(bad)), null, 'decode rejects $label');
  }

  // encode() wire-spec validation matching Rust ChartSpec::write_words.
  c.throwsArg(() => const NvChartSpecData(kind: NvChartKind.bar, yMin: double.nan).encode(), 'NaN yMin');
  c.throwsArg(() => const NvChartSpecData(kind: NvChartKind.bar, yMax: double.infinity).encode(), 'Inf yMax');
  c.throwsArg(() => const NvChartSpecData(kind: NvChartKind.bar, yMax: 1e40).encode(), 'f32 overflow yMax');
  c.throwsArg(
    () => const NvChartSpecData(
      kind: NvChartKind.line,
      series: <NvChartSeries>[
        NvChartSeries(points: <NvChartDataPoint>[NvChartDataPoint(x: 0, y: double.nan)]),
      ],
    ).encode(),
    'NaN point.y',
  );
  c.throwsArg(
    () => const NvChartSpecData(
      kind: NvChartKind.bar,
      referenceLines: <NvChartReferenceLine>[NvChartReferenceLine(axis: 9, value: 10)],
    ).encode(),
    'invalid refLine axis',
  );
  c.throwsArg(
    () => const NvChartSpecData(
      kind: NvChartKind.bar,
      referenceLines: <NvChartReferenceLine>[NvChartReferenceLine(value: double.negativeInfinity)],
    ).encode(),
    'non-finite refLine value',
  );
  c.throwsArg(
    () => const NvChartSpecData(
      kind: NvChartKind.treemap,
      treemapGroups: <NvChartTreemapGroup>[
        NvChartTreemapGroup(items: <NvChartTreemapItem>[NvChartTreemapItem(label: 'x', weight: -1.0)]),
      ],
    ).encode(),
    'negative treemap weight',
  );
  c.throwsArg(
    () => const NvChartSpecData(
      kind: NvChartKind.heatmap,
      heatmapCells: <NvChartHeatmapCell>[NvChartHeatmapCell(row: maxHeatmapDim, col: 0, value: 1.0)],
    ).encode(),
    'heatmap row out of range',
  );
  c.throwsArg(
    () => NvChartSpecData(kind: NvChartKind.bar, xTitle: 'a' * (maxChartLabelBytes + 1)).encode(),
    'chart label > 256 bytes',
  );
  c.throwsArg(
    () => NvChartSpecData(
      kind: NvChartKind.heatmap,
      heatmapCells: <NvChartHeatmapCell>[
        NvChartHeatmapCell(row: 0, col: 0, value: 1.0, label: 'h' * (maxHeatmapLabelBytes + 1)),
      ],
    ).encode(),
    'heatmap label > 128 bytes',
  );
  c.throwsArg(
    () => NvChartSpecData(
      kind: NvChartKind.bar,
      series: List<NvChartSeries>.filled(maxChartSeries + 1, const NvChartSeries()),
    ).encode(),
    'series count > maxChartSeries',
  );

  // Palette encode/decode roundtrip.
  final encodedPal = NvChartPalette.defaultLight.encode();
  final decodedPal = NvChartPalette.decode(encodedPal);
  c.that(decodedPal != null, 'palette decode');
  if (decodedPal != null) {
    c.eq(decodedPal.bg, NvChartPalette.defaultLight.bg, 'palette bg');
    c.eq(decodedPal.series.length, 6, 'palette 6 series');
    c.eq(decodedPal.series[0], NvChartPalette.defaultLight.series[0], 'palette series0');
  }
  c.eq(NvChartPalette.decode(Uint8List(12)), null, 'short palette rejected');

  // Axis regression checks (Finding 1): reversed bounds, equal bounds, huge 1e16 / 1e20 bounds
  // under both Dart VM and dart2js.
  final reversedAxis = computeChartValueAxis(const NvChartSpecData(kind: NvChartKind.bar, yMin: 100, yMax: 20));
  c.that(reversedAxis.min < reversedAxis.max, 'reversed bounds produce min < max');
  c.eq(reversedAxis.min, 20.0, 'reversed bounds swap lo to 20');
  c.eq(reversedAxis.max, 100.0, 'reversed bounds swap hi to 100');
  c.that(reversedAxis.ticks.length >= 2, 'reversed bounds emit >= 2 ticks');

  final equalAxis = computeChartValueAxis(const NvChartSpecData(kind: NvChartKind.bar, yMin: 50, yMax: 50));
  c.that(equalAxis.min < equalAxis.max, 'equal bounds produce min < max');
  c.that(equalAxis.min < 50.0 && equalAxis.max > 50.0, 'equal bounds pad around 50');
  c.that(equalAxis.ticks.length >= 2, 'equal bounds emit >= 2 ticks');

  final equalZeroAxis = computeChartValueAxis(const NvChartSpecData(kind: NvChartKind.bar, yMin: 0, yMax: 0));
  c.that(equalZeroAxis.min < equalZeroAxis.max, 'equal zero bounds produce min < max');

  final hugeAxis = computeChartValueAxis(
    const NvChartSpecData(kind: NvChartKind.line, yMin: 1e16, yMax: 1e16 + 100.0),
  );
  c.that(hugeAxis.min.isFinite && hugeAxis.max.isFinite, '1e16 bounds finite');
  c.that(hugeAxis.min < hugeAxis.max, '1e16 bounds min < max');
  c.that(hugeAxis.ticks.length >= 2 && hugeAxis.ticks.length <= 32, '1e16 bounds terminate cleanly');

  final beyond53Axis = computeChartValueAxis(
    const NvChartSpecData(kind: NvChartKind.line, yMin: 1e20, yMax: 1e20 + 1e5),
  );
  c.that(beyond53Axis.min.isFinite && beyond53Axis.max.isFinite, '>2^53 tick idx bounds finite');
  c.that(beyond53Axis.min < beyond53Axis.max, '>2^53 bounds min < max');
  c.that(beyond53Axis.ticks.length >= 2 && beyond53Axis.ticks.length <= 16, '>2^53 bounds do not stall');

  final logAxis = computeChartValueAxis(
    const NvChartSpecData(
      kind: NvChartKind.line,
      yScale: NvChartAxisScale.log10,
      series: <NvChartSeries>[
        NvChartSeries(
          points: <NvChartDataPoint>[
            NvChartDataPoint(x: 0, y: 1),
            NvChartDataPoint(x: 1, y: 1000),
          ],
        ),
      ],
    ),
  );
  c.eq(logAxis.scale, NvChartAxisScale.log10, 'log10 scale');
  c.that(logAxis.min > 0 && logAxis.max >= 1000.0, 'log10 decades cover data');

  // Layout geometry checks: bars, treemap, heatmap, formatters.
  const barSpec = NvChartSpecData(
    kind: NvChartKind.bar,
    xLabels: <String>['A', 'B', 'C'],
    series: <NvChartSeries>[
      NvChartSeries(
        points: <NvChartDataPoint>[
          NvChartDataPoint(x: 0, y: 10),
          NvChartDataPoint(x: 1, y: 40),
          NvChartDataPoint(x: 2, y: 80),
        ],
      ),
    ],
  );
  final frame = computeChartFrame(barSpec, 300, 180);
  final axis = computeChartValueAxis(barSpec);
  c.eq(axis.min, 0.0, 'bar axis min');
  c.that(axis.max >= 80.0, 'bar axis max >= 80');
  final bars = computeChartBars(barSpec, frame.plot, axis);
  c.eq(bars.length, 3, 'bar count');
  c.that(bars[2].rect.h > bars[0].rect.h, 'taller bar for larger y');

  c.eq(formatChartAxisValue(1500, NvChartAxisFormat.durationNs), '1.5µs', 'durationNs format');
  c.eq(formatChartAxisValue(2048, NvChartAxisFormat.bytes), '2KB', 'bytes format');
  c.eq(truncateChartLabel('abcdef', 4), 'abc…', 'truncateChartLabel');

  const tmSpec = NvChartSpecData(
    kind: NvChartKind.treemap,
    treemapGroups: <NvChartTreemapGroup>[
      NvChartTreemapGroup(
        label: 'Core',
        items: <NvChartTreemapItem>[
          NvChartTreemapItem(label: 'A', detail: '60%', weight: 60),
          NvChartTreemapItem(label: 'B', detail: '40%', weight: 40, hatched: true),
        ],
      ),
      NvChartTreemapGroup(
        label: 'Mods',
        items: <NvChartTreemapItem>[
          NvChartTreemapItem(label: 'C', detail: '50%', weight: 50),
        ],
      ),
    ],
  );
  final tmFrame = computeChartFrame(tmSpec, 300, 200);
  final tm = computeChartTreemap(tmSpec, tmFrame.plot.w, tmFrame.plot.h);
  c.eq(tm.groups.length, 2, 'treemap groups');
  c.eq(tm.tiles.length, 3, 'treemap tiles');

  // hitTestChart: treemap center of every tile, out-of-bounds, and NaN/Inf.
  for (final tile in tm.tiles) {
    final tx = tmFrame.plot.x + tile.normRect.x * tmFrame.plot.w;
    final ty = tmFrame.plot.y + tile.normRect.y * tmFrame.plot.h;
    final tw = tile.normRect.w * tmFrame.plot.w;
    final th = tile.normRect.h * tmFrame.plot.h;
    c.eq(
      hitTestChart(tmSpec, 300, 200, tx + tw * 0.5, ty + th * 0.5),
      NvChartSelection(tile.groupIdx, tile.itemIdx),
      'treemap hitTest (${tile.groupIdx}, ${tile.itemIdx})',
    );
  }
  c.eq(hitTestChart(tmSpec, 300, 200, double.nan, 50), null, 'treemap hitTest NaN x');
  c.eq(hitTestChart(tmSpec, 300, 200, 50, double.nan), null, 'treemap hitTest NaN y');
  c.eq(hitTestChart(tmSpec, 300, 200, double.infinity, 50), null, 'treemap hitTest Inf x');
  c.eq(hitTestChart(tmSpec, 300, 200, 50, double.negativeInfinity), null, 'treemap hitTest -Inf y');
  c.eq(hitTestChart(tmSpec, 300, 200, -1, 50), null, 'treemap hitTest negative x');
  c.eq(hitTestChart(tmSpec, 300, 200, 50, -1), null, 'treemap hitTest negative y');
  c.eq(hitTestChart(tmSpec, 300, 200, 305, 50), null, 'treemap hitTest x > width');
  c.eq(hitTestChart(tmSpec, 300, 200, 50, 205), null, 'treemap hitTest y > height');
  c.eq(hitTestChart(tmSpec, 300, 200, 1, 1), null, 'treemap hitTest outer frame margin');
  c.eq(
    hitTestChart(const NvChartSpecData(kind: NvChartKind.treemap), 300, 200, 150, 100),
    null,
    'treemap hitTest empty spec',
  );

  const hmSpec = NvChartSpecData(
    kind: NvChartKind.heatmap,
    xLabels: <String>['C0', 'C1'],
    yLabels: <String>['R0', 'R1'],
    heatmapCells: <NvChartHeatmapCell>[
      NvChartHeatmapCell(row: 0, col: 0, value: 1, label: '1'),
      NvChartHeatmapCell(row: 1, col: 1, value: 2, label: '2'),
    ],
  );
  final hmPlot = computeChartFrame(hmSpec, 200, 160).plot;
  final hm = computeChartHeatmap(hmSpec, hmPlot);
  c.eq(hm.rows, 2, 'heatmap rows');
  c.eq(hm.cols, 2, 'heatmap cols');
  c.eq(hm.cells.length, 2, 'heatmap cells');

  // hitTestChart: heatmap populated cells, empty cell slot, out-of-bounds, and NaN.
  for (final cell in hm.cells) {
    c.eq(
      hitTestChart(hmSpec, 200, 160, cell.rect.x + cell.rect.w * 0.5, cell.rect.y + cell.rect.h * 0.5),
      NvChartSelection(cell.cell.row, cell.cell.col),
      'heatmap hitTest (${cell.cell.row}, ${cell.cell.col})',
    );
  }
  // Cell (0, 1) is absent from heatmapCells.
  c.eq(
    hitTestChart(hmSpec, 200, 160, hmPlot.x + (hm.cellW + hm.gap) + hm.cellW * 0.5, hmPlot.y + hm.cellH * 0.5),
    null,
    'heatmap hitTest unpopulated cell (0, 1)',
  );
  c.eq(hitTestChart(hmSpec, 200, 160, double.nan, 40), null, 'heatmap hitTest NaN x');
  c.eq(hitTestChart(hmSpec, 200, 160, 100, double.nan), null, 'heatmap hitTest NaN y');
  c.eq(hitTestChart(hmSpec, 200, 160, 2, 2), null, 'heatmap hitTest label margin');
  c.eq(hitTestChart(hmSpec, 200, 160, 250, 80), null, 'heatmap hitTest x > width');
  c.eq(
    hitTestChart(const NvChartSpecData(kind: NvChartKind.heatmap), 200, 160, 100, 80),
    null,
    'heatmap hitTest empty spec',
  );

  // Populated bar hits interior element; empty cartesian/sparkline specs return null.
  c.eq(hitTestChart(barSpec, 300, 180, 150, 90) != null, true, 'populated bar hitTest returns selection');
  c.eq(hitTestChart(barSpec, 300, 180, -5, -5), null, 'bar out-of-bounds hitTest returns null');
  c.eq(
    hitTestChart(const NvChartSpecData(kind: NvChartKind.line), 300, 180, 150, 90),
    null,
    'empty line hitTest returns null',
  );
  c.eq(
    hitTestChart(const NvChartSpecData(kind: NvChartKind.sparkline), 300, 180, 150, 90),
    null,
    'empty sparkline hitTest returns null',
  );

  // Expanded schema encode/decode round-trip: Composed Y2 + point colors + Donut explicit 0.0 hole.
  final composed = const NvChartSpecData(
    kind: NvChartKind.composed,
    showBarLabels: true,
    showCrosshair: true,
    y2Scale: NvChartAxisScale.linear,
    y2Format: NvChartAxisFormat.percent,
    y2Min: 0.0,
    y2Max: 100.0,
    y2Title: 'Rate',
    xLabels: <String>['Q1', 'Q2'],
    series: <NvChartSeries>[
      NvChartSeries(
        name: 'Orders',
        seriesKind: 1,
        points: <NvChartDataPoint>[
          NvChartDataPoint(x: 0, y: 100, colorSlot: NvChartColorSlot.series3),
          NvChartDataPoint(x: 1, y: 200),
        ],
      ),
      NvChartSeries(
        name: 'Conv',
        seriesKind: 3,
        smooth: true,
        secondaryAxis: true,
        points: <NvChartDataPoint>[NvChartDataPoint(x: 0, y: 25), NvChartDataPoint(x: 1, y: 75)],
      ),
    ],
    referenceLines: <NvChartReferenceLine>[
      NvChartReferenceLine(axis: chartAxisY2, value: 50.0, label: 'Target'),
    ],
  );
  final decComposed = NvChartSpecData.decode(composed.encode());
  c.eq(decComposed?.showBarLabels, true, 'showBarLabels round-trip');
  c.eq(decComposed?.showCrosshair, true, 'showCrosshair round-trip');
  c.eq(decComposed?.y2Format, NvChartAxisFormat.percent, 'y2Format round-trip');
  c.eq(decComposed?.y2Title, 'Rate', 'y2Title round-trip');
  c.eq(decComposed?.series[0].seriesKind, 1, 'bar seriesKind round-trip');
  c.eq(decComposed?.series[0].points[0].colorSlot, NvChartColorSlot.series3, 'point color round-trip');
  c.eq(decComposed?.series[1].smooth, true, 'smooth round-trip');
  c.eq(decComposed?.series[1].secondaryAxis, true, 'secondaryAxis round-trip');

  final donut = const NvChartSpecData(
    kind: NvChartKind.donut,
    hasPieConfig: true,
    innerRadiusRatio: 0.0,
    paddingAngle: 4.0,
    centerMetric: '42',
    centerLabel: 'Total',
    series: <NvChartSeries>[
      NvChartSeries(points: <NvChartDataPoint>[NvChartDataPoint(x: 0, y: 60), NvChartDataPoint(x: 1, y: 40)]),
    ],
  );
  final decDonut = NvChartSpecData.decode(donut.encode());
  c.eq(decDonut?.hasPieConfig, true, 'hasPieConfig round-trip');
  c.eq(decDonut?.innerRadiusRatio, 0.0, 'explicit 0.0 innerRadiusRatio round-trip');
  c.eq(decDonut?.paddingAngle, 4.0, 'paddingAngle round-trip');
  c.eq(decDonut?.centerMetric, '42', 'centerMetric round-trip');

  // Pie config validation rejects out-of-range innerRadiusRatio & paddingAngle (Rust parity).
  bool badInnerRejected = false;
  try {
    const NvChartSpecData(kind: NvChartKind.donut, hasPieConfig: true, innerRadiusRatio: 0.99).encode();
  } on ArgumentError {
    badInnerRejected = true;
  }
  c.eq(badInnerRejected, true, 'pie innerRadiusRatio > 0.95 rejected');

  bool badPadRejected = false;
  try {
    const NvChartSpecData(kind: NvChartKind.pie, hasPieConfig: true, paddingAngle: 60.0).encode();
  } on ArgumentError {
    badPadRejected = true;
  }
  c.eq(badPadRejected, true, 'pie paddingAngle > 45.0 rejected');

  // ChartPlotRect value equality enables steady-state Cartesian cache hits.
  final pA = ChartPlotRect(10.0, 20.0, 300.0, 180.0);
  final pB = ChartPlotRect(10.0, 20.0, 300.0, 180.0);
  final pC = ChartPlotRect(10.0, 20.0, 301.0, 180.0);
  c.eq(pA == pB, true, 'ChartPlotRect value equality');
  c.eq(pA.hashCode == pB.hashCode, true, 'ChartPlotRect hashCode parity');
  c.eq(pA == pC, false, 'ChartPlotRect inequality on width change');
}
