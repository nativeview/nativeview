import 'dart:io';

import 'package:nativeview_charts_dart/ffi.dart';
import 'package:nativeview_host/ffi.dart';
import 'package:test/test.dart';

String _dylibName(String stem) {
  if (Platform.isMacOS) return 'lib$stem.dylib';
  if (Platform.isWindows) return '$stem.dll';
  return 'lib$stem.so';
}

String? _resolveLib(String envVar, String stem) {
  final env = Platform.environment[envVar];
  if (env != null && env.isNotEmpty && File(env).existsSync()) return env;
  final repoRoot = Platform.environment['NV_REPO_ROOT'];
  if (repoRoot != null && repoRoot.isNotEmpty) {
    final p = '$repoRoot/target/debug/${_dylibName(stem)}';
    if (File(p).existsSync()) return p;
  }
  var cur = Directory.current;
  for (var i = 0; i < 8; i++) {
    if (File('${cur.path}/Cargo.lock').existsSync()) {
      final p = '${cur.path}/target/debug/${_dylibName(stem)}';
      if (File(p).existsSync()) return p;
      break;
    }
    final parent = cur.parent;
    if (parent.path == cur.path) break;
    cur = parent;
  }
  return null;
}

ChartSpec _makeBarSpec() => const ChartSpec(
      kind: ChartKind.bar,
      horizontal: false,
      showGrid: true,
      showAxes: true,
      showLegend: true,
      showBarLabels: false,
      showCrosshair: false,
      yScale: AxisScale.linear,
      yFormat: AxisFormat.number,
      y2Scale: AxisScale.linear,
      y2Format: AxisFormat.auto,
      weighting: TreemapWeighting.sqrt,
      yMin: null,
      yMax: null,
      y2Min: null,
      y2Max: null,
      innerRadiusRatio: 0,
      paddingAngle: 0,
      centerMetric: '',
      centerLabel: '',
      xTitle: 'Quarter',
      yTitle: 'USD',
      y2Title: '',
      xLabels: <String>['Q1', 'Q2', 'Q3', 'Q4'],
      yLabels: <String>[],
      series: <ChartSeries>[
        ChartSeries(
          name: 'Revenue',
          colorSlot: ChartColorSlot.series0,
          areaFill: false,
          dashed: false,
          kind: ChartSeriesKind.inherit,
          yAxis: ChartYAxis.left,
          smooth: false,
          points: <ChartPoint>[
            ChartPoint(x: 0, y: 42, label: '', colorSlot: null),
            ChartPoint(x: 1, y: 58, label: '', colorSlot: null),
            ChartPoint(x: 2, y: 71, label: '', colorSlot: null),
            ChartPoint(x: 3, y: 84, label: '', colorSlot: null),
          ],
        ),
      ],
      referenceLines: <ChartReferenceLine>[
        ChartReferenceLine(
          axis: ChartAxis.y,
          value: 75,
          colorSlot: ChartColorSlot.threshold,
          dashed: true,
          label: 'Goal',
        ),
      ],
      treemapGroups: <ChartTreemapGroup>[],
      heatmapCells: <ChartHeatmapCell>[],
    );

void _exerciseCharts(ChartsClient client) {
  final dark = client.defaultPalette(ChartTheme.dark);
  final light = client.defaultPalette(ChartTheme.light);
  expect(dark.bg, isNot(equals(light.bg)));

  final vis = client.tileLabelVisibility(80, 48, true);
  expect(vis.showLabel, isTrue);
  expect(vis.showDetail, isTrue);
  final tiny = client.tileLabelVisibility(20, 12, true);
  expect(tiny.showLabel, isFalse);

  final bar = _makeBarSpec();
  final svgDark = client.renderStandaloneSvgThemed(bar, ChartTheme.dark, 640, 320);
  expect(svgDark.startsWith('<svg '), isTrue);
  expect(svgDark.endsWith('</svg>'), isTrue);
  expect(svgDark, contains('Revenue'));
  expect(svgDark, contains('Goal'));

  final svgLight = client.renderStandaloneSvg(bar, light, 640, 320);
  expect(svgLight, contains('#ffffff'));

  const hm = ChartSpec(
    kind: ChartKind.heatmap,
    horizontal: false,
    showGrid: false,
    showAxes: false,
    showLegend: false,
    showBarLabels: false,
    showCrosshair: false,
    yScale: AxisScale.linear,
    yFormat: AxisFormat.auto,
    y2Scale: AxisScale.linear,
    y2Format: AxisFormat.auto,
    weighting: TreemapWeighting.sqrt,
    yMin: null,
    yMax: null,
    y2Min: null,
    y2Max: null,
    innerRadiusRatio: 0,
    paddingAngle: 0,
    centerMetric: '',
    centerLabel: '',
    xTitle: '',
    yTitle: '',
    y2Title: '',
    xLabels: <String>['Mon', 'Tue'],
    yLabels: <String>['API', 'DB'],
    series: <ChartSeries>[],
    referenceLines: <ChartReferenceLine>[],
    treemapGroups: <ChartTreemapGroup>[],
    heatmapCells: <ChartHeatmapCell>[
      ChartHeatmapCell(row: 0, col: 0, value: 12, colorSlot: ChartColorSlot.series0, label: '12'),
      ChartHeatmapCell(row: 1, col: 1, value: 41, colorSlot: ChartColorSlot.series2, label: '41'),
    ],
  );
  final webSvg = client.renderWebSvg(
    hm,
    'Errors',
    'Service errors',
    320,
    180,
    const WebSvgOptions(interactive: true, selected: ChartSelection(groupIdx: 1, itemIdx: 1)),
  );
  expect(webSvg, contains('var(--nv-chart-'));
  expect(webSvg, contains('data-selected="true"'));

  final layout = client.layoutTreemap(
    const <TreemapGroupInput>[
      TreemapGroupInput(groupIdx: 0, colorSlot: ChartColorSlot.series0, label: 'Core'),
      TreemapGroupInput(groupIdx: 1, colorSlot: ChartColorSlot.series1, label: 'Modules'),
    ],
    const <TreemapTileInput>[
      TreemapTileInput(groupIdx: 0, itemIdx: 0, weight: 60, colorSlot: ChartColorSlot.series0, hatched: false, label: 'runtime', detail: '60 KB'),
      TreemapTileInput(groupIdx: 0, itemIdx: 1, weight: 30, colorSlot: ChartColorSlot.series2, hatched: true, label: 'codec', detail: '30 KB'),
      TreemapTileInput(groupIdx: 1, itemIdx: 0, weight: 45, colorSlot: ChartColorSlot.series1, hatched: false, label: 'charts', detail: '45 KB'),
    ],
    TreemapWeighting.sqrt,
    640,
    360,
  );
  expect(layout.groups.length, 2);
  expect(layout.tiles.length, 3);

  const tmSpec = ChartSpec(
    kind: ChartKind.treemap,
    horizontal: false,
    showGrid: false,
    showAxes: false,
    showLegend: false,
    showBarLabels: false,
    showCrosshair: false,
    yScale: AxisScale.linear,
    yFormat: AxisFormat.auto,
    y2Scale: AxisScale.linear,
    y2Format: AxisFormat.auto,
    weighting: TreemapWeighting.raw,
    yMin: null,
    yMax: null,
    y2Min: null,
    y2Max: null,
    innerRadiusRatio: 0,
    paddingAngle: 0,
    centerMetric: '',
    centerLabel: '',
    xTitle: '',
    yTitle: '',
    y2Title: '',
    xLabels: <String>[],
    yLabels: <String>[],
    series: <ChartSeries>[],
    referenceLines: <ChartReferenceLine>[],
    treemapGroups: <ChartTreemapGroup>[
      ChartTreemapGroup(
        label: 'All',
        colorSlot: ChartColorSlot.series0,
        items: <ChartTreemapItem>[
          ChartTreemapItem(label: 'Only', detail: '100%', weight: 100, colorSlot: ChartColorSlot.series0, hatched: false),
        ],
      ),
    ],
    heatmapCells: <ChartHeatmapCell>[],
  );
  final hit = client.hitTestChart(tmSpec, 400, 300, 200, 150);
  expect(hit?.groupIdx, 0);
  expect(hit?.itemIdx, 0);
  expect(client.hitTestChart(tmSpec, 400, 300, -5, -5), isNull);

  final axis = client.computeNiceAxis(0, 84, AxisScale.linear, AxisFormat.percent, 5, null, null);
  expect(axis.max, greaterThanOrEqualTo(84));
  expect(client.formatAxisValue(2048.0, AxisFormat.bytes), '2KB');
  final idxs = client.selectXTickIndices(10, 200, 60);
  expect(idxs.first, 0);
  expect(idxs.last, 9);
}

void main() {
  test('ChartsClient executes live Rust DirectChartsEngine over libnv_runtime and direct FFI', () {
    final rtPath = _resolveLib('NV_RUNTIME_LIB', 'nv_runtime');
    final modPath = _resolveLib('NV_CHARTS_DYLIB', 'nativeview_charts');
    if (rtPath == null || modPath == null) {
      markTestSkipped('Run `cargo xtask module build charts` to run live Dart ChartsClient test.');
      return;
    }

    final api = RuntimeApi.open(rtPath);
    final mod = ChartsModule.load(modPath);
    mod.reregister();
    final session = RuntimeSession(api, width: 390, height: 844, scaleFactor: 2);
    final router = NvRuntimeRouterTransport(api, session.rawHandle);
    try {
      _exerciseCharts(ChartsClient.transport(router));
      _exerciseCharts(ChartsClient.resolve(mod.library));
    } finally {
      mod.unregister();
      session.dispose();
    }
  });
}
