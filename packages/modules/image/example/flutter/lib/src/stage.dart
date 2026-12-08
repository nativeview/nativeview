/// Builds an in-memory web-safe [NvSceneTree] + [NvSceneResources] carrying `nv.image`
/// ([ImageTable]) and [VisualTable] border radius, rendered through [NvScenePainter] +
/// [NvImageTablePainter] + [NvSceneImageCache] inside a Flutter [LeafRenderObjectWidget].
library;

import 'dart:convert' show utf8;
import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:nativeview_flutter/web.dart';
import 'package:nativeview_image_flutter/nativeview_image_flutter.dart';

import 'state.dart';

/// Web-safe in-memory [NvSceneResources] exposing `nv.res.image_src` payloads for all 4 presets.
final class InMemoryImageResources implements NvSceneResources {
  InMemoryImageResources({this.useDataUri = false});

  final bool useDataUri;

  @override
  final ResourceVersions versions = ResourceVersions();

  /// Resource IDs `1..=4` map directly to `ImagePreset.values[id - 1]`.
  static int resourceIdFor(ImagePreset preset) => preset.index + 1;

  @override
  Uint8List? payload(int resourceId, {required Key64 expectedKind}) {
    if (expectedKind != ImageTable.srcResourceKind) {
      return null;
    }
    final idx = resourceId - 1;
    if (idx < 0 || idx >= ImagePreset.values.length) {
      return null;
    }
    final asset = ImagePreset.values[idx].asset;
    return useDataUri ? asset.uriResource : asset.encodedResource;
  }
}

/// Constructed scene frame for one rendered `nv.image` showcase viewport.
final class ImageSceneFrame {
  const ImageSceneFrame({
    required this.tree,
    required this.imageRect,
  });

  final NvSceneTree tree;
  final Rect imageRect;
}

/// Builds a live [NvSceneTree] carrying `nv.image` ([ImageTable]) + [VisualTable] for [config].
ImageSceneFrame buildImageSceneFrame(
  ImageShowcaseConfig config,
  Size stageSize, {
  int frameId = 1,
  FitOption? fitOverride,
  double? cornerRadiusOverride,
}) {
  const schema = Key64(0x1234, 0x5678);
  final width = math.max(
    1.0,
    (stageSize.width.isFinite && stageSize.width > 0) ? stageSize.width : 180.0,
  );
  final height = math.max(
    1.0,
    (stageSize.height.isFinite && stageSize.height > 0) ? stageSize.height : 180.0,
  );
  final imageRect = Rect.fromLTWH(0.0, 0.0, width, height);
  final radius = cornerRadiusOverride ?? config.cornerRadius;
  final fit = fitOverride ?? config.fit;

  // Nodes: 0 = null sentinel, 1 = root backdrop, 2 = nv.image node.
  const cap = 3;
  final rows = Uint32List(cap * nodeRowWords);
  final rects = Float32List(cap * layoutRectFloats);

  // Slot 0 = Visual, Slot 1 = Image.
  rows[1 * nodeRowWords + 0] = 1 << 0;
  rows[1 * nodeRowWords + 4] = 0;
  rows[1 * nodeRowWords + 5] = 0;
  rows[1 * nodeRowWords + 6] = 1;
  rows[1 * nodeRowWords + 7] = ((primarySlotNone & 0xFF) << 8) | (1 << 24);
  rects.setAll(1 * layoutRectFloats, <double>[0.0, 0.0, width, height]);

  rows[2 * nodeRowWords + 0] = (1 << 0) | (1 << 1);
  rows[2 * nodeRowWords + 4] = 1;
  rows[2 * nodeRowWords + 5] = 1;
  rows[2 * nodeRowWords + 6] = 0;
  rows[2 * nodeRowWords + 7] = ((1 & 0xFF) << 8) | (1 << 24);
  rects.setAll(
    2 * layoutRectFloats,
    <double>[imageRect.left, imageRect.top, imageRect.width, imageRect.height],
  );

  final altBytes = utf8.encode(config.altText);

  final rootVisual = Uint32List.fromList(VisualTable.defaults);
  _writeBits(rootVisual, VisualTable.background, stageBackdropRgba);

  final imgVisual = Uint32List.fromList(VisualTable.defaults);
  _writeF32(imgVisual, VisualTable.borderRadius, radius);

  final visualTable = !VisualTable.dense
      ? TableReader.sparse(
          key: VisualTable.key,
          slot: 0,
          words: VisualTable.words,
          rows: ByteData.sublistView(
            Uint32List.fromList(<int>[...rootVisual, ...imgVisual]),
          ),
          owners: const <int>[1, 2],
        )
      : TableReader(
          key: VisualTable.key,
          slot: 0,
          words: VisualTable.words,
          rowCount: cap,
          rows: ByteData.sublistView(
            Uint32List.fromList(<int>[...VisualTable.defaults, ...rootVisual, ...imgVisual]),
          ),
        );

  final imageRow = Uint32List.fromList(ImageTable.defaults);
  _writeBits(imageRow, ImageTable.src, InMemoryImageResources.resourceIdFor(config.preset));
  _writeStr(imageRow, ImageTable.alt, 0, altBytes.length);
  _writeBits(imageRow, ImageTable.fit, fit.value);
  _writeBits(imageRow, ImageTable.sampling, config.sampling.value);
  final tintRgba = config.tint.rgba;
  if (tintRgba != null) {
    _writeBits(imageRow, ImageTable.tint, 1);
    imageRow[ImageTable.tint.valWord] = tintRgba;
  }

  final imageTable = TableReader.sparse(
    key: ImageTable.key,
    slot: 1,
    words: ImageTable.words,
    rows: ByteData.sublistView(imageRow),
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
      textSlab: Uint8List.fromList(altBytes),
      childrenSlab: Uint32List.fromList(const <int>[2]),
      dirtyIndices: Uint32List(0),
      removedIds: Uint32List(0),
      tables: <TableReader>[visualTable, imageTable],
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

  return ImageSceneFrame(tree: tree, imageRect: imageRect);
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

/// Live web-safe Flutter stage widget painting `nv.image` scenes via [NvScenePainter] +
/// [NvImageTablePainter] + [NvSceneImageCache].
final class NvImageSceneStage extends LeafRenderObjectWidget {
  const NvImageSceneStage({
    super.key,
    required this.config,
    required this.resources,
    required this.imageCache,
    this.fitOverride,
    this.cornerRadiusOverride,
  });

  final ImageShowcaseConfig config;
  final NvSceneResources resources;
  final NvSceneImageCache imageCache;
  final FitOption? fitOverride;
  final double? cornerRadiusOverride;

  @override
  RenderObject createRenderObject(BuildContext context) => _RenderNvImageStage(
        config: config,
        resources: resources,
        imageCache: imageCache,
        fitOverride: fitOverride,
        cornerRadiusOverride: cornerRadiusOverride,
      );

  @override
  void updateRenderObject(BuildContext context, covariant RenderObject renderObject) {
    (renderObject as _RenderNvImageStage).updateProps(
      config: config,
      resources: resources,
      imageCache: imageCache,
      fitOverride: fitOverride,
      cornerRadiusOverride: cornerRadiusOverride,
    );
  }
}

final class _RenderNvImageStage extends RenderBox {
  _RenderNvImageStage({
    required ImageShowcaseConfig config,
    required NvSceneResources resources,
    required NvSceneImageCache imageCache,
    required FitOption? fitOverride,
    required double? cornerRadiusOverride,
  })  : _config = config,
        _resources = resources,
        _imageCache = imageCache,
        _fitOverride = fitOverride,
        _cornerRadiusOverride = cornerRadiusOverride {
    _rebuildPainters();
  }

  ImageShowcaseConfig _config;
  NvSceneResources _resources;
  NvSceneImageCache _imageCache;
  FitOption? _fitOverride;
  double? _cornerRadiusOverride;

  late NvImageTablePainter _tablePainter;
  late NvScenePainter _scenePainter;
  int _frameId = 1;

  void _onDecoded() {
    markNeedsPaint();
  }

  void _rebuildPainters() {
    _tablePainter = NvImageTablePainter(_imageCache);
    _tablePainter.repaint.addListener(_onDecoded);
    _scenePainter = NvScenePainter(
      tablePainters: <NvTablePainter>[_tablePainter],
      ownsTablePainters: false,
    );
  }

  void updateProps({
    required ImageShowcaseConfig config,
    required NvSceneResources resources,
    required NvSceneImageCache imageCache,
    required FitOption? fitOverride,
    required double? cornerRadiusOverride,
  }) {
    final cacheChanged = !identical(imageCache, _imageCache);
    _config = config;
    _resources = resources;
    _fitOverride = fitOverride;
    _cornerRadiusOverride = cornerRadiusOverride;
    if (cacheChanged) {
      _tablePainter.repaint.removeListener(_onDecoded);
      _scenePainter.dispose();
      _tablePainter.dispose();
      _imageCache = imageCache;
      _rebuildPainters();
    }
    _frameId++;
    markNeedsPaint();
  }

  @override
  bool get sizedByParent => true;

  @override
  Size computeDryLayout(BoxConstraints constraints) => constraints.biggest;

  @override
  void paint(PaintingContext context, Offset offset) {
    if (size.isEmpty) {
      return;
    }
    final frame = buildImageSceneFrame(
      _config,
      size,
      frameId: _frameId,
      fitOverride: _fitOverride,
      cornerRadiusOverride: _cornerRadiusOverride,
    );
    _scenePainter.paint(
      context.canvas,
      frame.tree,
      offset,
      resources: _resources,
    );
  }

  @override
  void dispose() {
    _tablePainter.repaint.removeListener(_onDecoded);
    _scenePainter.dispose();
    _tablePainter.dispose();
    super.dispose();
  }
}
