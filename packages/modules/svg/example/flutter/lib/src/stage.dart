/// Builds an in-memory [NvSceneTree] carrying `nv.svg` ([SvgTable]), inherited
/// `TypographyTable.color`, RTL `SceneFacts.layoutDirection`, and `nv.res.svg_picture`
/// resources, rendering through [NvScenePainter] + [NvSvgTablePainter].
library;

import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_svg_flutter/nativeview_svg_flutter.dart';

import 'scenes.dart';
import 'state.dart';

final class _ShowcaseSceneResources implements NvSceneResources {
  _ShowcaseSceneResources(this._payloads);

  final Map<int, (Key64, Uint8List)> _payloads;
  @override
  final ResourceVersions versions = ResourceVersions();

  @override
  Uint8List? payload(int resourceId, {required Key64 expectedKind}) {
    final entry = _payloads[resourceId];
    if (entry == null || entry.$1 != expectedKind) {
      return null;
    }
    return entry.$2;
  }
}

/// Constructed scene frame and resource table for one rendered SVG showcase frame.
final class SvgSceneFrame {
  const SvgSceneFrame({
    required this.tree,
    required this.resources,
    required this.metrics,
    required this.pictureBytes,
  });

  final NvSceneTree tree;
  final NvSceneResources resources;
  final PictureMetrics metrics;
  final Uint8List pictureBytes;
}

/// Builds a live [NvSceneTree] + [NvSceneResources] carrying `nv.svg` ([SvgTable]),
/// inherited `TypographyTable.color`, RTL `layoutDirection` facts, and the encoded
/// `nv.res.svg_picture` payload for [config] and [stageSize].
SvgSceneFrame buildSvgSceneFrame(
  SvgShowcaseConfig config,
  Size stageSize, {
  int frameId = 1,
  double cornerRadius = 10.0,
}) {
  const schema = Key64(0x1234, 0x5678);
  const resourceId = 1;
  final (pictureBytes, metrics) = encodeShowcasePicture(config);

  final width = math.max(96.0, stageSize.width.isFinite ? stageSize.width : SvgShowcaseConfig.defaultStageSize.width);
  final height = math.max(96.0, stageSize.height.isFinite ? stageSize.height : SvgShowcaseConfig.defaultStageSize.height);
  final svgRect = config.fitMode.svgRect(Size(width, height));

  // Nodes: 0 = null sentinel, 1 = root, 2 = svg node.
  const cap = 3;
  final rows = Uint32List(cap * nodeRowWords);
  final rects = Float32List(cap * layoutRectFloats);

  // Slot 0 = Visual, Slot 1 = Typography, Slot 2 = Svg.
  // Root (index 1): Visual + Typography (inherited color), child [2].
  rows[1 * nodeRowWords + 0] = (1 << 0) | (1 << 1);
  rows[1 * nodeRowWords + 4] = 0;
  rows[1 * nodeRowWords + 5] = 0;
  rows[1 * nodeRowWords + 6] = 1;
  rows[1 * nodeRowWords + 7] = ((primarySlotNone & 0xFF) << 8) | (1 << 24);
  rects.setAll(1 * layoutRectFloats, <double>[0.0, 0.0, width, height]);

  // SVG node (index 2): Visual + Svg (primary slot 2).
  rows[2 * nodeRowWords + 0] = (1 << 0) | (1 << 2);
  rows[2 * nodeRowWords + 4] = 1;
  rows[2 * nodeRowWords + 5] = 1;
  rows[2 * nodeRowWords + 6] = 0;
  rows[2 * nodeRowWords + 7] = ((2 & 0xFF) << 8) | (1 << 24);
  rects.setAll(2 * layoutRectFloats, <double>[svgRect.left, svgRect.top, svgRect.width, svgRect.height]);

  final rootVisual = Uint32List.fromList(VisualTable.defaults);
  _writeBits(rootVisual, VisualTable.background, packRgba(13, 21, 36));

  final svgVisual = Uint32List.fromList(VisualTable.defaults);
  _writeBits(svgVisual, VisualTable.background, packRgba(20, 31, 52));
  _writeF32(svgVisual, VisualTable.borderRadius, cornerRadius);
  _writeF32(svgVisual, VisualTable.borderWidth, 1.0);
  _writeBits(svgVisual, VisualTable.borderColor, packRgba(148, 163, 184, 68));

  final visualTable = !VisualTable.dense
      ? TableReader.sparse(
          key: VisualTable.key,
          slot: 0,
          words: VisualTable.words,
          rows: ByteData.sublistView(Uint32List.fromList(<int>[...rootVisual, ...svgVisual])),
          owners: const <int>[1, 2],
        )
      : TableReader(
          key: VisualTable.key,
          slot: 0,
          words: VisualTable.words,
          rowCount: cap,
          rows: ByteData.sublistView(
            Uint32List.fromList(<int>[...VisualTable.defaults, ...rootVisual, ...svgVisual]),
          ),
        );

  final rootTypo = Uint32List.fromList(TypographyTable.defaults);
  _writeBits(rootTypo, TypographyTable.color, inheritedTextColorRgba);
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

  final svgRow = Uint32List.fromList(SvgTable.defaults);
  _writeBits(svgRow, SvgTable.picture, resourceId);
  _writeOptWide(svgRow, SvgTable.tint, config.tint.packedRgba);
  _writeBits(svgRow, SvgTable.mirrorDirectional, config.mirrorDirectional ? 1 : 0);

  final svgTable = TableReader.sparse(
    key: SvgTable.key,
    slot: 2,
    words: SvgTable.words,
    rows: ByteData.sublistView(svgRow),
    owners: const <int>[2],
  );

  final dirBytes = Uint8List(cap);
  if (config.isRtl) {
    for (var i = 0; i < cap; i++) {
      dirBytes[i] = nvLayoutDirRtl;
    }
  }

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
      tables: <TableReader>[visualTable, typoTable, svgTable],
      scrollOffsets: Uint32List(0),
      facts: sceneFactEntries(
        topLayerStates: Uint8List(cap),
        boxKinds: Uint8List(cap),
        layoutDirection: dirBytes,
        closeTarget: 0,
        topmostModal: 0,
      ),
    ),
  );

  final resources = _ShowcaseSceneResources(<int, (Key64, Uint8List)>{
    resourceId: (SvgTable.pictureResourceKind, pictureBytes),
  });
  return SvgSceneFrame(
    tree: tree,
    resources: resources,
    metrics: metrics,
    pictureBytes: pictureBytes,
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

void _writeOptWide(Uint32List row, FieldSpec f, int? value) {
  if (value == null) {
    _writeBits(row, f, 0);
    row[f.valWord] = 0;
  } else {
    _writeBits(row, f, 1);
    row[f.valWord] = value & 0xFFFFFFFF;
  }
}

/// Live Flutter stage widget painting `nv.svg` scenes via [NvScenePainter] + [NvSvgTablePainter].
final class NvSvgSceneStage extends LeafRenderObjectWidget {
  const NvSvgSceneStage({
    super.key,
    required this.config,
  });

  final SvgShowcaseConfig config;

  @override
  RenderObject createRenderObject(BuildContext context) => _RenderSvgSceneStage(config);

  @override
  void updateRenderObject(
    BuildContext context,
    covariant _RenderSvgSceneStage renderObject,
  ) {
    renderObject.config = config;
  }
}

final class _RenderSvgSceneStage extends RenderBox {
  _RenderSvgSceneStage(this._config);

  SvgShowcaseConfig _config;
  int _frameId = 1;
  final NvScenePainter _painter = NvScenePainter(
    tablePainters: <NvTablePainter>[NvSvgTablePainter()],
  );

  SvgShowcaseConfig get config => _config;
  set config(SvgShowcaseConfig value) {
    if (_config == value) {
      return;
    }
    _config = value;
    _frameId++;
    markNeedsPaint();
  }

  @override
  void performLayout() {
    size = constraints.constrain(SvgShowcaseConfig.defaultStageSize);
  }

  @override
  void paint(PaintingContext context, Offset offset) {
    if (size.isEmpty) {
      return;
    }
    final frame = buildSvgSceneFrame(_config, size, frameId: _frameId, cornerRadius: 10.0);
    _painter.paint(context.canvas, frame.tree, offset, resources: frame.resources);
  }

  @override
  void dispose() {
    _painter.dispose();
    super.dispose();
  }
}
