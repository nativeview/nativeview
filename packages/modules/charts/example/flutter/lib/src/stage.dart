/// Builds an in-memory web-safe [NvSceneTree] carrying `nv.chart` ([ChartTable]) + flat
/// `nv.res.chart_spec` / `nv.res.chart_palette` resources and renders it through [NvScenePainter]
/// + [NvChartTablePainter] inside a Flutter [LeafRenderObjectWidget].
library;

import 'dart:convert';
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:nativeview_charts_flutter/nativeview_charts_flutter.dart';
import 'package:nativeview_flutter/web.dart';

import 'scenes.dart';
import 'state.dart';

/// Mutable in-memory [NvSceneResources] owned persistently by a stage so [NvChartTablePainter]
/// retains stable [ResourceVersions] caches across frames.
final class ShowcaseSceneResources implements NvSceneResources {
  ShowcaseSceneResources([Map<int, (Key64, Uint8List)>? initial])
      : _payloads = initial ?? <int, (Key64, Uint8List)>{};

  final Map<int, (Key64, Uint8List)> _payloads;
  @override
  final ResourceVersions versions = ResourceVersions();

  void setPayload(int resourceId, Key64 kind, Uint8List bytes) {
    _payloads[resourceId] = (kind, bytes);
  }

  @override
  Uint8List? payload(int resourceId, {required Key64 expectedKind}) {
    final entry = _payloads[resourceId];
    if (entry == null || entry.$1 != expectedKind) {
      return null;
    }
    return entry.$2;
  }
}

/// Constructed scene frame and resource table for one rendered charts showcase frame.
final class ChartSceneFrame {
  const ChartSceneFrame({
    required this.tree,
    required this.resources,
    required this.metrics,
    required this.specBytes,
    required this.paletteBytes,
  });

  final NvSceneTree tree;
  final NvSceneResources resources;
  final ChartSpecMetrics metrics;
  final Uint8List specBytes;
  final Uint8List paletteBytes;
}

const int chartSpecResourceId = 1;
const int chartPaletteResourceId = 2;

/// Builds a live [NvSceneTree] + [NvSceneResources] carrying `nv.chart` ([ChartTable])
/// and encoded `nv.res.chart_spec` / `nv.res.chart_palette` payloads for [config] and [stageSize].
ChartSceneFrame buildChartSceneFrame(
  ChartsShowcaseConfig config,
  Size stageSize, {
  int frameId = 1,
  double cornerRadius = 12.0,
  ShowcaseSceneResources? resources,
  bool specDirty = true,
  bool paletteDirty = true,
  Uint8List? cachedSpecBytes,
  ChartSpecMetrics? cachedMetrics,
  Uint8List? cachedPaletteBytes,
}) {
  const schema = Key64(0x1234, 0x5678);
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

  // Nodes: 0 = null sentinel, 1 = root, 2 = chart node.
  const cap = 3;
  final rows = Uint32List(cap * nodeRowWords);
  final rects = Float32List(cap * layoutRectFloats);

  // Root (index 1) -> child [2].
  rows[1 * nodeRowWords + 4] = 0;
  rows[1 * nodeRowWords + 5] = 0;
  rows[1 * nodeRowWords + 6] = 1;
  rows[1 * nodeRowWords + 7] = ((primarySlotNone & 0xFF) << 8) | (1 << 24);
  rects.setAll(1 * layoutRectFloats, <double>[0.0, 0.0, width, height]);

  // Chart node (index 2), parent 1, visual slot 0, chart primary slot 1.
  rows[2 * nodeRowWords + 0] = (1 << 0) | (1 << 1);
  rows[2 * nodeRowWords + 4] = 1;
  rows[2 * nodeRowWords + 5] = 1;
  rows[2 * nodeRowWords + 6] = 0;
  rows[2 * nodeRowWords + 7] = ((1 & 0xFF) << 8) | (1 << 24);
  rects.setAll(2 * layoutRectFloats, <double>[0.0, 0.0, width, height]);

  final textBytes = <int>[];
  (int, int) intern(String text) {
    if (text.isEmpty) {
      return (0, 0);
    }
    final off = textBytes.length;
    final encoded = utf8.encode(text);
    textBytes.addAll(encoded);
    return (off, encoded.length);
  }

  final titleSpan = intern(config.kind.title);

  final visualRow = Uint32List.fromList(VisualTable.defaults);
  _writeF32(visualRow, VisualTable.borderRadius, cornerRadius);

  final chartRow = Uint32List.fromList(ChartTable.defaults);
  _writeBits(chartRow, ChartTable.spec, chartSpecResourceId);
  _writeBits(chartRow, ChartTable.palette, chartPaletteResourceId);
  _writeStr(chartRow, ChartTable.title, titleSpan.$1, titleSpan.$2);
  _writeStr(chartRow, ChartTable.ariaLabel, titleSpan.$1, titleSpan.$2);
  final sel = config.selected;
  if (sel != null) {
    _writeOptBits(chartRow, ChartTable.selectedGroup, sel.groupIdx);
    _writeOptBits(chartRow, ChartTable.selectedItem, sel.itemIdx);
  }

  final visualTable = !VisualTable.dense
      ? TableReader.sparse(
          key: VisualTable.key,
          slot: 0,
          words: VisualTable.words,
          rows: ByteData.sublistView(visualRow),
          owners: const <int>[2],
        )
      : TableReader(
          key: VisualTable.key,
          slot: 0,
          words: VisualTable.words,
          rowCount: cap,
          rows: ByteData.sublistView(
            Uint32List.fromList(<int>[...VisualTable.defaults, ...VisualTable.defaults, ...visualRow]),
          ),
        );

  final chartTable = TableReader.sparse(
    key: ChartTable.key,
    slot: 1,
    words: ChartTable.words,
    rows: ByteData.sublistView(chartRow),
    owners: const <int>[2],
  );

  final dirty = <int>[
    if (specDirty) chartSpecResourceId,
    if (paletteDirty) chartPaletteResourceId,
  ];

  final tree = NvSceneTree(
    SceneReader(
      expectedSchema: schema,
      schemaHash: schema,
      frameId: Key64(frameId, 0),
      sceneEpoch: 1,
      dirtyResources: Uint32List.fromList(dirty),
      nodeCapacity: cap,
      rows: rows,
      rects: rects,
      textSlab: Uint8List.fromList(textBytes),
      childrenSlab: Uint32List.fromList(const <int>[2]),
      dirtyIndices: Uint32List(0),
      removedIds: Uint32List(0),
      tables: <TableReader>[visualTable, chartTable],
      scrollOffsets: Uint32List(0),
      facts: sceneFactEntries(
        topLayerStates: Uint8List(cap),
        boxKinds: Uint8List(cap),
        layoutDirection: Uint8List(cap),
        closeTarget: 0,
        topmostModal: 0,
      ),
    ),
  );

  final sceneResources = resources ?? ShowcaseSceneResources();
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

void _writeBits(Uint32List row, FieldSpec f, int value) {
  final mask = f.bits >= 32 ? 0xFFFFFFFF : ((1 << f.bits) - 1) << f.shift;
  row[f.word] = (row[f.word] & ~mask & 0xFFFFFFFF) | ((value << f.shift) & mask);
}

void _writeF32(Uint32List row, FieldSpec f, double value) {
  final bits = (ByteData(4)..setFloat32(0, value, Endian.little)).getUint32(0, Endian.little);
  _writeBits(row, f, bits);
}

void _writeStr(Uint32List row, FieldSpec f, int off, int len) {
  row[f.word] = off;
  row[f.word + 1] = len;
}

void _writeOptBits(Uint32List row, FieldSpec f, int value) {
  final encoded = switch (f.opt) {
    OptEncoding.bit0Present => (value << 1) | 1,
    OptEncoding.plusOne => value + 1,
    OptEncoding.wideBit => () {
        row[f.valWord] = value;
        return 1;
      }(),
    _ => value,
  };
  _writeBits(row, f, encoded);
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

final class _RenderChartSceneStage extends RenderBox {
  _RenderChartSceneStage(this._config, this.onMetrics);

  ChartsShowcaseConfig _config;
  void Function(ChartSpecMetrics metrics, int generation)? onMetrics;
  int _frameId = 0;
  ChartSpecMetrics? _lastReportedMetrics;
  int _lastReportedFrameId = 0;
  bool _disposed = false;

  final ShowcaseSceneResources _resources = ShowcaseSceneResources();
  final NvChartTablePainter _chartPainter = NvChartTablePainter();
  late final NvScenePainter _painter = NvScenePainter(
    tablePainters: <NvTablePainter>[_chartPainter],
  );

  ChartSceneFrame? _cachedFrame;
  ChartsShowcaseConfig? _cachedConfig;
  Size? _cachedSize;
  Uint8List? _cachedSpecBytes;
  ChartSpecMetrics? _cachedMetrics;
  Uint8List? _cachedPaletteBytes;

  ChartsShowcaseConfig get config => _config;
  set config(ChartsShowcaseConfig value) {
    if (_config == value) {
      return;
    }
    _config = value;
    _cachedFrame = null;
    markNeedsPaint();
  }

  @override
  void performLayout() {
    final nextSize = constraints.constrain(ChartsShowcaseConfig.defaultStageSize);
    if (nextSize != _cachedSize) {
      _cachedFrame = null;
    }
    size = nextSize;
  }

  ChartSceneFrame _ensureFrame(Size stageSize) {
    final existing = _cachedFrame;
    if (existing != null && _cachedConfig == _config && _cachedSize == stageSize) {
      return existing;
    }
    final prev = _cachedConfig;
    final specDirty = prev == null || !prev.sameSpecAs(_config) || _cachedSpecBytes == null;
    final paletteDirty = prev == null || prev.palette != _config.palette || _cachedPaletteBytes == null;

    if (specDirty) {
      final encoded = encodeShowcaseChartSpec(_config);
      _cachedSpecBytes = encoded.$1;
      _cachedMetrics = encoded.$2;
    }
    if (paletteDirty) {
      _cachedPaletteBytes = _config.palette.palette.encode();
    }

    _frameId++;
    final built = buildChartSceneFrame(
      _config,
      stageSize,
      frameId: _frameId,
      cornerRadius: 12.0,
      resources: _resources,
      specDirty: specDirty,
      paletteDirty: paletteDirty,
      cachedSpecBytes: _cachedSpecBytes,
      cachedMetrics: _cachedMetrics,
      cachedPaletteBytes: _cachedPaletteBytes,
    );
    _cachedFrame = built;
    _cachedConfig = _config;
    _cachedSize = stageSize;
    return built;
  }

  @override
  void paint(PaintingContext context, Offset offset) {
    if (size.isEmpty) {
      return;
    }
    final frame = _ensureFrame(size);
    _painter.paint(context.canvas, frame.tree, offset, resources: frame.resources);
    if (onMetrics != null &&
        (_lastReportedMetrics != frame.metrics || _lastReportedFrameId != _frameId)) {
      _lastReportedMetrics = frame.metrics;
      _lastReportedFrameId = _frameId;
      final m = frame.metrics;
      final g = _frameId;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (_disposed || !attached) {
          return;
        }
        onMetrics?.call(m, g);
      });
    }
  }

  @override
  void dispose() {
    _disposed = true;
    _painter.dispose();
    super.dispose();
  }
}
