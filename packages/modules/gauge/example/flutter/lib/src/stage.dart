/// Builds an in-memory web-safe [NvSceneTree] carrying `nv.gauge` ([GaugeTable]) + ancestor
/// [TypographyTable] color inheritance and renders it through [NvScenePainter] +
/// [NvGaugeTablePainter] inside a Flutter [LeafRenderObjectWidget].
library;

import 'dart:convert';
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:nativeview_flutter/web.dart';
import 'package:nativeview_gauge_flutter/nativeview_gauge_flutter.dart';

import 'state.dart';

int _rgba(int r, int g, int b, [int a = 0xFF]) =>
    (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);

/// Constructed scene frame for one rendered gauge showcase frame.
final class GaugeSceneFrame {
  const GaugeSceneFrame({
    required this.tree,
    required this.gaugeRect,
  });

  final NvSceneTree tree;
  final Rect gaugeRect;
}

/// Builds a live [NvSceneTree] carrying `nv.gauge` ([GaugeTable]) and ancestor [TypographyTable]
/// for [config] and [stageSize].
GaugeSceneFrame buildGaugeSceneFrame(
  GaugeShowcaseConfig config,
  Size stageSize, {
  int frameId = 1,
  double cornerRadius = 12.0,
}) {
  const schema = Key64(0x1234, 0x5678);
  final width = math.max(
    1.0,
    (stageSize.width.isFinite && stageSize.width > 0)
        ? stageSize.width
        : GaugeShowcaseConfig.defaultStageSize.width,
  );
  final height = math.max(
    1.0,
    (stageSize.height.isFinite && stageSize.height > 0)
        ? stageSize.height
        : GaugeShowcaseConfig.defaultStageSize.height,
  );

  final Rect gaugeRect;
  if (config.style.isCircular) {
    final side = math.max(24.0, math.min(width - 48.0, height - 32.0));
    gaugeRect = Rect.fromLTWH((width - side) * 0.5, (height - side) * 0.5, side, side);
  } else {
    final barW = math.max(32.0, width - 80.0);
    final barH = math.min(24.0, math.max(12.0, height * 0.14));
    gaugeRect = Rect.fromLTWH((width - barW) * 0.5, (height - barH) * 0.5, barW, barH);
  }

  // Nodes: 0 = null sentinel, 1 = root, 2 = gauge node.
  const cap = 3;
  final rows = Uint32List(cap * nodeRowWords);
  final rects = Float32List(cap * layoutRectFloats);

  // Slot 0 = Visual, Slot 1 = Typography, Slot 2 = Gauge.
  // Root (index 1): Visual + Typography (inherited warm gold), child [2].
  rows[1 * nodeRowWords + 0] = (1 << 0) | (1 << 1);
  rows[1 * nodeRowWords + 4] = 0;
  rows[1 * nodeRowWords + 5] = 0;
  rows[1 * nodeRowWords + 6] = 1;
  rows[1 * nodeRowWords + 7] = ((primarySlotNone & 0xFF) << 8) | (1 << 24);
  rects.setAll(1 * layoutRectFloats, <double>[0.0, 0.0, width, height]);

  // Gauge node (index 2), parent 1, Gauge primary slot 2.
  rows[2 * nodeRowWords + 0] = 1 << 2;
  rows[2 * nodeRowWords + 4] = 1;
  rows[2 * nodeRowWords + 5] = 1;
  rows[2 * nodeRowWords + 6] = 0;
  rows[2 * nodeRowWords + 7] = ((2 & 0xFF) << 8) | (1 << 24);
  rects.setAll(
    2 * layoutRectFloats,
    <double>[gaugeRect.left, gaugeRect.top, gaugeRect.width, gaugeRect.height],
  );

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

  final labelSpan = intern(config.metricLabel);
  final valueSpan = intern(config.valueText);

  final rootVisual = Uint32List.fromList(VisualTable.defaults);
  _writeBits(rootVisual, VisualTable.background, _rgba(15, 23, 42));
  _writeF32(rootVisual, VisualTable.borderRadius, cornerRadius);

  final visualTable = !VisualTable.dense
      ? TableReader.sparse(
          key: VisualTable.key,
          slot: 0,
          words: VisualTable.words,
          rows: ByteData.sublistView(rootVisual),
          owners: const <int>[1],
        )
      : TableReader(
          key: VisualTable.key,
          slot: 0,
          words: VisualTable.words,
          rowCount: cap,
          rows: ByteData.sublistView(
            Uint32List.fromList(<int>[...VisualTable.defaults, ...rootVisual, ...VisualTable.defaults]),
          ),
        );

  final rootTypo = Uint32List.fromList(TypographyTable.defaults);
  _writeBits(rootTypo, TypographyTable.color, gaugeInheritedTextColorRgba);
  rootTypo[0] = (1 << TypographyTable.color.explicitBit) & 0xFFFFFFFF;

  final typoTable = !TypographyTable.dense
      ? TableReader.sparse(
          key: TypographyTable.key,
          slot: 1,
          words: TypographyTable.words,
          rows: ByteData.sublistView(rootTypo),
          owners: const <int>[1],
        )
      : TableReader(
          key: TypographyTable.key,
          slot: 1,
          words: TypographyTable.words,
          rowCount: cap,
          rows: ByteData.sublistView(
            Uint32List.fromList(<int>[...TypographyTable.defaults, ...rootTypo, ...TypographyTable.defaults]),
          ),
        );

  final gaugeRow = Uint32List.fromList(GaugeTable.defaults);
  _writeF32(gaugeRow, GaugeTable.value, config.value);
  _writeF32(gaugeRow, GaugeTable.min, config.min);
  _writeF32(gaugeRow, GaugeTable.max, config.max);
  _writeBits(gaugeRow, GaugeTable.style, config.style.wireValue);
  _writeStr(gaugeRow, GaugeTable.label, labelSpan.$1, labelSpan.$2);
  _writeStr(gaugeRow, GaugeTable.valueText, valueSpan.$1, valueSpan.$2);
  final tint = config.tint.packedRgba;
  if (tint != null) {
    _writeOptWide(gaugeRow, GaugeTable.tint, tint);
  }

  final gaugeTable = TableReader.sparse(
    key: GaugeTable.key,
    slot: 2,
    words: GaugeTable.words,
    rows: ByteData.sublistView(gaugeRow),
    owners: const <int>[2],
  );

  final tree = NvSceneTree(
    SceneReader(
      expectedSchema: schema,
      schemaHash: schema,
      frameId: Key64(frameId, 0),
      sceneEpoch: 1,
      dirtyResources: Uint32List(0),
      nodeCapacity: cap,
      rows: rows,
      rects: rects,
      textSlab: Uint8List.fromList(textBytes),
      childrenSlab: Uint32List.fromList(const <int>[2]),
      dirtyIndices: Uint32List(0),
      removedIds: Uint32List(0),
      tables: <TableReader>[visualTable, typoTable, gaugeTable],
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

  return GaugeSceneFrame(tree: tree, gaugeRect: gaugeRect);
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

void _writeOptWide(Uint32List row, FieldSpec f, int value) {
  row[f.valWord] = value;
  _writeBits(row, f, 1);
}

/// Live web-safe Flutter stage widget painting `nv.gauge` scenes via [NvScenePainter] +
/// [NvGaugeTablePainter].
final class NvGaugeSceneStage extends LeafRenderObjectWidget {
  const NvGaugeSceneStage({
    super.key,
    required this.config,
    this.onFrameBuilt,
  });

  final GaugeShowcaseConfig config;
  final void Function(int generation)? onFrameBuilt;

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderGaugeSceneStage(config, onFrameBuilt);

  @override
  void updateRenderObject(
    BuildContext context,
    covariant _RenderGaugeSceneStage renderObject,
  ) {
    renderObject
      ..onFrameBuilt = onFrameBuilt
      ..config = config;
  }
}

final class _RenderGaugeSceneStage extends RenderBox {
  _RenderGaugeSceneStage(this._config, this.onFrameBuilt);

  GaugeShowcaseConfig _config;
  void Function(int generation)? onFrameBuilt;
  int _generation = 0;
  int _lastReportedGen = 0;
  bool _disposed = false;

  final NvScenePainter _painter = NvScenePainter(
    tablePainters: <NvTablePainter>[NvGaugeTablePainter()],
  );

  GaugeSceneFrame? _cachedFrame;
  GaugeShowcaseConfig? _cachedConfig;
  Size? _cachedSize;

  GaugeShowcaseConfig get config => _config;
  set config(GaugeShowcaseConfig value) {
    if (_config == value) {
      return;
    }
    _config = value;
    _cachedFrame = null;
    markNeedsPaint();
  }

  @override
  void performLayout() {
    final nextSize = constraints.constrain(GaugeShowcaseConfig.defaultStageSize);
    if (nextSize != _cachedSize) {
      _cachedFrame = null;
    }
    size = nextSize;
  }

  GaugeSceneFrame _ensureFrame(Size stageSize) {
    final existing = _cachedFrame;
    if (existing != null && _cachedConfig == _config && _cachedSize == stageSize) {
      return existing;
    }
    _generation++;
    final built = buildGaugeSceneFrame(
      _config,
      stageSize,
      frameId: _generation,
      cornerRadius: 12.0,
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
    _painter.paint(context.canvas, frame.tree, offset);
    if (onFrameBuilt != null && _lastReportedGen != _generation) {
      _lastReportedGen = _generation;
      final g = _generation;
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (_disposed || !attached) {
          return;
        }
        onFrameBuilt?.call(g);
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
