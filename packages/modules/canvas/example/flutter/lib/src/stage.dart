/// Builds an in-memory [NvSceneTree] carrying `nv.canvas` ([CanvasTable]) + flat
/// `nv.res.draw_list` resources and renders it through [NvScenePainter] +
/// [NvCanvasTablePainter] inside a Flutter [LeafRenderObjectWidget].
library;

import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:nativeview_canvas_flutter/nativeview_canvas_flutter.dart';
import 'package:nativeview_flutter/web.dart';

import 'scenes.dart';
import 'state.dart';

/// Mutable in-memory [NvSceneResources] owned persistently by a stage so table painters
/// retain stable [Expando] / [ResourceVersions] caches across frames.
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

final class _TableSpec {
  const _TableSpec(this.key, this.words, this.sparse, this.defaults);

  final Key64 key;
  final int words;
  final bool sparse;
  final List<int> defaults;
}

final _visualSpec = _TableSpec(
  VisualTable.key,
  VisualTable.words,
  !VisualTable.dense,
  VisualTable.defaults,
);
final _canvasSpec = _TableSpec(
  CanvasTable.key,
  CanvasTable.words,
  !CanvasTable.dense,
  CanvasTable.defaults,
);

/// Constructed scene frame and resource table for one rendered Canvas showcase frame.
final class CanvasSceneFrame {
  const CanvasSceneFrame({
    required this.tree,
    required this.resources,
    required this.metrics,
    required this.drawListBytes,
  });

  final NvSceneTree tree;
  final NvSceneResources resources;
  final DrawListMetrics metrics;
  final Uint8List drawListBytes;
}

/// Builds a live [NvSceneTree] + [NvSceneResources] carrying `nv.canvas` ([CanvasTable])
/// and the encoded `nv.res.draw_list` payload for [config] and [stageSize].
CanvasSceneFrame buildCanvasSceneFrame(
  CanvasShowcaseConfig config,
  Size stageSize, {
  int frameId = 1,
  double cornerRadius = 12.0,
  ShowcaseSceneResources? resources,
}) {
  final (bytes, metrics) = encodeShowcaseScene(config, stageSize);
  return buildCanvasSceneFrameFromBytes(
    bytes,
    metrics,
    stageSize,
    frameId: frameId,
    cornerRadius: cornerRadius,
    resources: resources,
  );
}

/// Builds a live [NvSceneTree] + [NvSceneResources] from an explicit flat `nv.res.draw_list` buffer.
CanvasSceneFrame buildCanvasSceneFrameFromBytes(
  Uint8List drawListBytes,
  DrawListMetrics metrics,
  Size stageSize, {
  int frameId = 1,
  double cornerRadius = 0.0,
  ShowcaseSceneResources? resources,
}) {
  const schema = Key64(0x1234, 0x5678);
  const resourceId = 1;
  final width = math.max(
    1.0,
    (stageSize.width.isFinite && stageSize.width > 0) ? stageSize.width : CanvasShowcaseConfig.defaultStageSize.width,
  );
  final height = math.max(
    1.0,
    (stageSize.height.isFinite && stageSize.height > 0) ? stageSize.height : CanvasShowcaseConfig.defaultStageSize.height,
  );

  // Nodes: 0 = null sentinel, 1 = root, 2 = canvas node.
  const cap = 3;
  final rows = Uint32List(cap * nodeRowWords);
  final rects = Float32List(cap * layoutRectFloats);

  // Root (index 1) -> child [2].
  rows[1 * nodeRowWords + 4] = 0;
  rows[1 * nodeRowWords + 5] = 0;
  rows[1 * nodeRowWords + 6] = 1;
  rows[1 * nodeRowWords + 7] = ((primarySlotNone & 0xFF) << 8) | (1 << 24);
  rects.setAll(1 * layoutRectFloats, <double>[0.0, 0.0, width, height]);

  // Canvas node (index 2), parent 1, visual slot 0, canvas primary slot 1.
  rows[2 * nodeRowWords + 0] = (1 << 0) | (1 << 1);
  rows[2 * nodeRowWords + 4] = 1;
  rows[2 * nodeRowWords + 5] = 1;
  rows[2 * nodeRowWords + 6] = 0;
  rows[2 * nodeRowWords + 7] = ((1 & 0xFF) << 8) | (1 << 24);
  rects.setAll(2 * layoutRectFloats, <double>[0.0, 0.0, width, height]);

  final visualRow = Uint32List.fromList(_visualSpec.defaults);
  final radiusBits = (ByteData(4)..setFloat32(0, cornerRadius, Endian.little)).getUint32(0, Endian.little);
  _writeBits(visualRow, VisualTable.borderRadius, radiusBits);

  final canvasRow = Uint32List.fromList(_canvasSpec.defaults);
  _writeBits(canvasRow, CanvasTable.drawList, resourceId);
  _writeBits(canvasRow, CanvasTable.generation, frameId);

  final visualWords = Uint32List(cap * _visualSpec.words);
  for (var i = 0; i < cap; i++) {
    visualWords.setAll(i * _visualSpec.words, i == 2 ? visualRow : _visualSpec.defaults);
  }

  final tables = <TableReader>[
    _visualSpec.sparse
        ? TableReader.sparse(
            key: _visualSpec.key,
            slot: 0,
            words: _visualSpec.words,
            rows: ByteData.sublistView(visualRow),
            owners: const <int>[2],
          )
        : TableReader(
            key: _visualSpec.key,
            slot: 0,
            words: _visualSpec.words,
            rowCount: cap,
            rows: ByteData.sublistView(visualWords),
          ),
    TableReader.sparse(
      key: _canvasSpec.key,
      slot: 1,
      words: _canvasSpec.words,
      rows: ByteData.sublistView(canvasRow),
      owners: const <int>[2],
    ),
  ];

  final tree = NvSceneTree(
    SceneReader(
      expectedSchema: schema,
      schemaHash: schema,
      frameId: Key64(frameId, 0),
      sceneEpoch: 1,
      dirtyResources: Uint32List.fromList(const <int>[resourceId]),
      nodeCapacity: cap,
      rows: rows,
      rects: rects,
      textSlab: Uint8List(0),
      childrenSlab: Uint32List.fromList(const <int>[2]),
      dirtyIndices: Uint32List(0),
      removedIds: Uint32List(0),
      tables: tables,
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
  sceneResources.setPayload(resourceId, CanvasTable.drawListResourceKind, drawListBytes);
  return CanvasSceneFrame(
    tree: tree,
    resources: sceneResources,
    metrics: metrics,
    drawListBytes: drawListBytes,
  );
}

void _writeBits(Uint32List row, FieldSpec f, int value) {
  final mask = f.bits >= 32 ? 0xFFFFFFFF : ((1 << f.bits) - 1) << f.shift;
  row[f.word] = (row[f.word] & ~mask & 0xFFFFFFFF) | ((value << f.shift) & mask);
}

/// Live Flutter stage widget painting `nv.canvas` scenes via [NvScenePainter] +
/// [NvCanvasTablePainter].
final class NvCanvasSceneStage extends LeafRenderObjectWidget {
  const NvCanvasSceneStage({
    super.key,
    required this.config,
    this.onMetrics,
  });

  final CanvasShowcaseConfig config;
  final void Function(DrawListMetrics metrics, int generation)? onMetrics;

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderCanvasSceneStage(config, onMetrics);

  @override
  void updateRenderObject(
    BuildContext context,
    covariant _RenderCanvasSceneStage renderObject,
  ) {
    renderObject
      ..onMetrics = onMetrics
      ..config = config;
  }
}

final class _RenderCanvasSceneStage extends RenderBox {
  _RenderCanvasSceneStage(this._config, this.onMetrics);

  CanvasShowcaseConfig _config;
  void Function(DrawListMetrics metrics, int generation)? onMetrics;
  int _generation = 0;
  DrawListMetrics? _lastReportedMetrics;
  int _lastReportedGen = 0;

  final ShowcaseSceneResources _resources = ShowcaseSceneResources();
  CanvasSceneFrame? _cachedFrame;
  CanvasShowcaseConfig? _cachedConfig;
  Size? _cachedSize;

  final NvScenePainter _painter = NvScenePainter(
    tablePainters: <NvTablePainter>[NvCanvasTablePainter()],
  );

  CanvasShowcaseConfig get config => _config;
  set config(CanvasShowcaseConfig value) {
    if (_config == value) {
      return;
    }
    _config = value;
    _cachedFrame = null;
    markNeedsPaint();
  }

  @override
  void performLayout() {
    final nextSize = constraints.constrain(CanvasShowcaseConfig.defaultStageSize);
    if (nextSize != _cachedSize) {
      _cachedFrame = null;
    }
    size = nextSize;
  }

  CanvasSceneFrame _ensureFrame(Size stageSize) {
    final existing = _cachedFrame;
    if (existing != null && _cachedConfig == _config && _cachedSize == stageSize) {
      return existing;
    }
    _generation++;
    final built = buildCanvasSceneFrame(
      _config,
      stageSize,
      frameId: _generation,
      cornerRadius: 12.0,
      resources: _resources,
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
        (_lastReportedMetrics != frame.metrics || _lastReportedGen != _generation)) {
      _lastReportedMetrics = frame.metrics;
      _lastReportedGen = _generation;
      final cb = onMetrics!;
      final m = frame.metrics;
      final g = _generation;
      WidgetsBinding.instance.addPostFrameCallback((_) => cb(m, g));
    }
  }

  @override
  void dispose() {
    _painter.dispose();
    super.dispose();
  }
}
