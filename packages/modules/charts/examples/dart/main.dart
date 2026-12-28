import 'dart:convert';
import 'dart:typed_data';

import 'package:nativeview_charts_dart/ffi.dart';
import 'package:nativeview_host/nativeview_host.dart';

final class _LocalChartsTransport implements NvServiceTransport {
  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    if (serviceId != ChartsDirectConstants.serviceId) {
      throw DirectException(ModStatus.unsupported.code, 'unknown service');
    }
    final w = WireWriter();
    if (methodId == ChartsDirectConstants.methodRenderStandaloneSvgThemed) {
      final r = WireReader(request);
      final spec = ChartSpec.decodeWire(r);
      r.readU32();
      r.readF32();
      r.readF32();
      r.requireEnd();
      final title = spec.series.isNotEmpty ? spec.series.first.name : 'Chart';
      return Uint8List.fromList(utf8.encode('<svg xmlns="http://www.w3.org/2000/svg"><text>$title</text></svg>'));
    }
    if (methodId == ChartsDirectConstants.methodLayoutTreemap) {
      final r = WireReader(request);
      final gn = r.readU32();
      final groups = <TreemapGroupInput>[for (var i = 0; i < gn; i++) TreemapGroupInput.decodeWire(r)];
      final tn = r.readU32();
      final tiles = <TreemapTileInput>[for (var i = 0; i < tn; i++) TreemapTileInput.decodeWire(r)];
      r.readU32();
      r.readF32();
      r.readF32();
      r.requireEnd();
      final out = TreemapLayout(
        groups: groups
            .map(
              (g) => TreemapGroupLayout(
                groupIdx: g.groupIdx,
                rect: const NormRect(x: 0, y: 0, w: 1, h: 1),
                headerRect: const NormRect(x: 0, y: 0, w: 1, h: 0.1),
                contentRect: const NormRect(x: 0, y: 0.1, w: 1, h: 0.9),
                colorSlot: g.colorSlot,
                showHeader: true,
                tileStart: 0,
                tileEnd: tiles.length,
              ),
            )
            .toList(),
        tiles: tiles
            .map(
              (t) => TreemapTileLayout(
                groupIdx: t.groupIdx,
                itemIdx: t.itemIdx,
                rect: const NormRect(x: 0, y: 0.1, w: 0.5, h: 0.9),
                colorSlot: t.colorSlot,
                hatched: t.hatched,
                showLabel: true,
                showDetail: true,
              ),
            )
            .toList(),
      );
      out.encodeWire(w);
      return w.toBytes();
    }
    if (methodId == ChartsDirectConstants.methodFormatAxisValue) {
      final r = WireReader(request);
      r.readF64();
      r.readU32();
      r.requireEnd();
      return Uint8List.fromList(utf8.encode('2KB'));
    }
    throw DirectException(ModStatus.unsupported.code, 'unknown method');
  }

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) async =>
      invokeSync(serviceId, methodId, request);

  @override
  Stream<NvRawHostEvent> events(int serviceId) => const Stream<NvRawHostEvent>.empty();
}

void main() {
  NvServiceRegistry.setDefaultTransport(_LocalChartsTransport());

  // #region quickstart
  final charts = ChartsClient();

  const spec = ChartSpec(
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
    xTitle: '',
    yTitle: '',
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
    referenceLines: <ChartReferenceLine>[],
    treemapGroups: <ChartTreemapGroup>[],
    heatmapCells: <ChartHeatmapCell>[],
  );

  final svg = charts.renderStandaloneSvgThemed(spec, ChartTheme.dark, 640, 320);
  assert(svg.startsWith('<svg ') && svg.contains('Revenue'));

  final treemap = charts.layoutTreemap(
    const <TreemapGroupInput>[
      TreemapGroupInput(groupIdx: 0, colorSlot: ChartColorSlot.series0, label: 'Core'),
    ],
    const <TreemapTileInput>[
      TreemapTileInput(groupIdx: 0, itemIdx: 0, weight: 60, colorSlot: ChartColorSlot.series0, hatched: false, label: 'runtime', detail: '60 KB'),
    ],
    TreemapWeighting.sqrt,
    640,
    360,
  );
  assert(treemap.tiles.length == 1);

  final label = charts.formatAxisValue(2048.0, AxisFormat.bytes);
  assert(label == '2KB');
  // #endregion quickstart

  print('Dart ChartsClient example passed (${svg.length} B SVG)');
}
