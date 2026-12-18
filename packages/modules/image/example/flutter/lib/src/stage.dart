/// Builds an in-memory web-safe [NvSceneTree] + [NvSceneResources] carrying `nv.image`
/// ([ImageTable]) and [VisualTable] border radius, rendered through [NvScenePainter] +
/// [NvImageTablePainter] + [NvSceneImageCache] inside a Flutter [LeafRenderObjectWidget].
library;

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

const _imageShape = TableShape(ImageTable.key, ImageTable.words, !ImageTable.dense, ImageTable.defaults);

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

  final b = SceneBuilder();
  final root = b.node(Rect.fromLTWH(0, 0, width, height));
  b.bits(visualShape, root, VisualTable.background, stageBackdropRgba);
  final image = b.node(imageRect, parent: root);
  b
    ..f32(visualShape, image, VisualTable.borderRadius, radius)
    ..primary(_imageShape, image)
    ..bits(_imageShape, image, ImageTable.src, InMemoryImageResources.resourceIdFor(config.preset))
    ..str(_imageShape, image, ImageTable.alt, config.altText)
    ..bits(_imageShape, image, ImageTable.fit, fit.value)
    ..bits(_imageShape, image, ImageTable.sampling, config.sampling.value);
  final tintRgba = config.tint.rgba;
  if (tintRgba != null) {
    b.optBits(_imageShape, image, ImageTable.tint, tintRgba);
  }
  final tree = b.tree(frameId: Key64(frameId, 0), sceneEpoch: 1);

  return ImageSceneFrame(tree: tree, imageRect: imageRect);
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
