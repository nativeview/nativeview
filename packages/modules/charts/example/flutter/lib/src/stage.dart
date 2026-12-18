/// Builds an in-memory web-safe [NvSceneTree] carrying `nv.chart` ([ChartTable]) + flat
/// `nv.res.chart_spec` / `nv.res.chart_palette` resources and renders it through [NvScenePainter]
/// + [NvChartTablePainter] inside a Flutter [LeafRenderObjectWidget].
library;

import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:nativeview_charts_flutter/nativeview_charts_flutter.dart';
import 'package:nativeview_flutter/web.dart';
import 'package:nativeview_showcase/nativeview_showcase.dart';

import 'scenes.dart';
import 'state.dart';

/// Constructed scene frame and resource table for one rendered charts showcase frame.
final class ChartSceneFrame implements SceneStageFrame {
  const ChartSceneFrame({
    required this.tree,
    required this.resources,
    required this.metrics,
    required this.specBytes,
    required this.paletteBytes,
  });

  @override
  final NvSceneTree tree;
  @override
  final NvSceneResources resources;
  final ChartSpecMetrics metrics;
  final Uint8List specBytes;
  final Uint8List paletteBytes;
}

const _chartShape = TableShape(ChartTable.key, ChartTable.words, !ChartTable.dense, ChartTable.defaults);

const int chartSpecResourceId = 1;
const int chartPaletteResourceId = 2;

/// Builds a live [NvSceneTree] + [NvSceneResources] carrying `nv.chart` ([ChartTable])
/// and encoded `nv.res.chart_spec` / `nv.res.chart_palette` payloads for [config] and [stageSize].
ChartSceneFrame buildChartSceneFrame(
  ChartsShowcaseConfig config,
  Size stageSize, {
  int frameId = 1,
  double cornerRadius = 12.0,
  InMemorySceneResources? resources,
  bool specDirty = true,
  bool paletteDirty = true,
  Uint8List? cachedSpecBytes,
  ChartSpecMetrics? cachedMetrics,
  Uint8List? cachedPaletteBytes,
}) {
  final width = math.max(
    1.0,
    (stageSize.width.isFinite && stageSize.width > 0)
        ? stageSize.width
        : ChartsShowcaseConfig.defaultStageSize.width,
  );
  final height = math.max(
    1.0,
    (stageSize.height.isFinite && stageSize.height > 0)
        ? stageSize.height
        : ChartsShowcaseConfig.defaultStageSize.height,
  );

  final Uint8List specBytes;
  final ChartSpecMetrics metrics;
  if (cachedSpecBytes != null && cachedMetrics != null) {
    specBytes = cachedSpecBytes;
    metrics = cachedMetrics;
  } else {
    final encoded = encodeShowcaseChartSpec(config);
    specBytes = encoded.$1;
    metrics = encoded.$2;
  }
  final paletteBytes = cachedPaletteBytes ?? config.palette.palette.encode();

  final b = SceneBuilder();
  final root = b.node(Rect.fromLTWH(0, 0, width, height));
  final chart = b.node(Rect.fromLTWH(0, 0, width, height), parent: root);
  b
    ..f32(visualShape, chart, VisualTable.borderRadius, cornerRadius)
    ..primary(_chartShape, chart)
    ..bits(_chartShape, chart, ChartTable.spec, chartSpecResourceId)
    ..bits(_chartShape, chart, ChartTable.palette, chartPaletteResourceId)
    ..str(_chartShape, chart, ChartTable.title, config.kind.title)
    ..str(_chartShape, chart, ChartTable.ariaLabel, config.kind.title);
  final sel = config.selected;
  if (sel != null) {
    b
      ..optBits(_chartShape, chart, ChartTable.selectedGroup, sel.groupIdx)
      ..optBits(_chartShape, chart, ChartTable.selectedItem, sel.itemIdx);
  }
  final tree = b.tree(
    frameId: Key64(frameId, 0),
    sceneEpoch: 1,
    dirtyResources: <int>[
      if (specDirty) chartSpecResourceId,
      if (paletteDirty) chartPaletteResourceId,
    ],
  );

  final sceneResources = resources ?? InMemorySceneResources();
  sceneResources
    ..setPayload(chartSpecResourceId, ChartTable.specResourceKind, specBytes)
    ..setPayload(chartPaletteResourceId, ChartTable.paletteResourceKind, paletteBytes);

  return ChartSceneFrame(
    tree: tree,
    resources: sceneResources,
    metrics: metrics,
    specBytes: specBytes,
    paletteBytes: paletteBytes,
  );
}

/// Live web-safe Flutter stage widget painting `nv.chart` scenes via [NvScenePainter] +
/// [NvChartTablePainter].
final class NvChartSceneStage extends LeafRenderObjectWidget {
  const NvChartSceneStage({
    super.key,
    required this.config,
    this.onMetrics,
  });

  final ChartsShowcaseConfig config;
  final void Function(ChartSpecMetrics metrics, int generation)? onMetrics;

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderChartSceneStage(config, onMetrics);

  @override
  void updateRenderObject(
    BuildContext context,
    covariant _RenderChartSceneStage renderObject,
  ) {
    renderObject
      ..onMetrics = onMetrics
      ..config = config;
  }
}

final class _RenderChartSceneStage extends SceneStageBox<ChartsShowcaseConfig, ChartSceneFrame> {
  _RenderChartSceneStage(ChartsShowcaseConfig config, this.onMetrics)
      : super(config, NvScenePainter(tablePainters: <NvTablePainter>[NvChartTablePainter()]));

  void Function(ChartSpecMetrics metrics, int generation)? onMetrics;
  final InMemorySceneResources _resources = InMemorySceneResources();
  ChartsShowcaseConfig? _encodedConfig;
  Uint8List? _specBytes;
  ChartSpecMetrics? _metrics;
  Uint8List? _paletteBytes;

  @override
  Size get preferredSize => ChartsShowcaseConfig.defaultStageSize;

  @override
  ChartSceneFrame buildFrame(Size size, int generation) {
    // Re-encode (and mark dirty) only the resources whose inputs changed since the last frame.
    final prev = _encodedConfig;
    final specDirty = prev == null || !prev.sameSpecAs(config) || _specBytes == null;
    final paletteDirty = prev == null || prev.palette != config.palette || _paletteBytes == null;
    if (specDirty) {
      final (bytes, metrics) = encodeShowcaseChartSpec(config);
      _specBytes = bytes;
      _metrics = metrics;
    }
    if (paletteDirty) {
      _paletteBytes = config.palette.palette.encode();
    }
    _encodedConfig = config;
    return buildChartSceneFrame(
      config,
      size,
      frameId: generation,
      cornerRadius: 12.0,
      resources: _resources,
      specDirty: specDirty,
      paletteDirty: paletteDirty,
      cachedSpecBytes: _specBytes,
      cachedMetrics: _metrics,
      cachedPaletteBytes: _paletteBytes,
    );
  }

  @override
  void didPaintNewFrame(ChartSceneFrame frame) {
    final cb = onMetrics;
    if (cb != null) afterFrame((g) => cb(frame.metrics, g));
  }
}
