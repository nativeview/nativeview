/// Builds an in-memory [NvSceneTree] carrying `nv.svg` ([SvgTable]), inherited
/// `TypographyTable.color`, RTL `SceneFacts.layoutDirection`, and `nv.res.svg_picture`
/// resources, rendering through [NvScenePainter] + [NvSvgTablePainter].
library;

import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:nativeview_flutter/web.dart';
import 'package:nativeview_showcase/nativeview_showcase.dart';
import 'package:nativeview_svg_flutter/nativeview_svg_flutter.dart';

import 'scenes.dart';
import 'state.dart';

const _svgShape = TableShape(SvgTable.key, SvgTable.words, !SvgTable.dense, SvgTable.defaults);

/// Constructed scene frame and resource table for one rendered SVG showcase frame.
final class SvgSceneFrame implements SceneStageFrame {
  const SvgSceneFrame({
    required this.tree,
    required this.resources,
    required this.metrics,
    required this.pictureBytes,
  });

  @override
  final NvSceneTree tree;
  @override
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
  InMemorySceneResources? resources,
  Uint8List? cachedPictureBytes,
  PictureMetrics? cachedMetrics,
  bool markResourceDirty = true,
}) {
  const resourceId = 1;
  final Uint8List pictureBytes;
  final PictureMetrics metrics;
  if (cachedPictureBytes != null && cachedMetrics != null) {
    pictureBytes = cachedPictureBytes;
    metrics = cachedMetrics;
  } else {
    (pictureBytes, metrics) = encodeShowcasePicture(config);
  }

  final width = math.max(1.0, stageSize.width.isFinite ? stageSize.width : SvgShowcaseConfig.defaultStageSize.width);
  final height = math.max(1.0, stageSize.height.isFinite ? stageSize.height : SvgShowcaseConfig.defaultStageSize.height);
  final svgRect = config.fitMode.svgRect(Size(width, height));

  final b = SceneBuilder();
  final root = b.node(Rect.fromLTWH(0, 0, width, height));
  b
    ..bits(visualShape, root, VisualTable.background, packRgba(13, 21, 36))
    // Inherited text color the picture's `currentColor` paints resolve against.
    ..bits(typographyShape, root, TypographyTable.color, inheritedTextColorRgba)
    ..explicit(typographyShape, root, <FieldSpec>[TypographyTable.color]);

  final svg = b.node(svgRect, parent: root);
  b
    ..bits(visualShape, svg, VisualTable.background, packRgba(20, 31, 52))
    ..f32(visualShape, svg, VisualTable.borderRadius, cornerRadius)
    ..f32(visualShape, svg, VisualTable.borderWidth, 1.0)
    ..bits(visualShape, svg, VisualTable.borderColor, packRgba(148, 163, 184, 68))
    ..primary(_svgShape, svg)
    ..bits(_svgShape, svg, SvgTable.picture, resourceId)
    ..optBits(_svgShape, svg, SvgTable.tint, config.tint.packedRgba)
    ..bits(_svgShape, svg, SvgTable.mirrorDirectional, config.mirrorDirectional ? 1 : 0);
  if (config.isRtl) {
    b
      ..layoutDirection(root, nvLayoutDirRtl)
      ..layoutDirection(svg, nvLayoutDirRtl);
  }
  final tree = b.tree(
    frameId: Key64(frameId, 0),
    sceneEpoch: 1,
    dirtyResources: markResourceDirty ? const <int>[resourceId] : const <int>[],
  );

  final sceneResources = resources ?? InMemorySceneResources();
  sceneResources.setPayload(resourceId, SvgTable.pictureResourceKind, pictureBytes);
  return SvgSceneFrame(
    tree: tree,
    resources: sceneResources,
    metrics: metrics,
    pictureBytes: pictureBytes,
  );
}

/// Live Flutter stage widget painting `nv.svg` scenes via [NvScenePainter] + [NvSvgTablePainter].
final class NvSvgSceneStage extends LeafRenderObjectWidget {
  const NvSvgSceneStage({
    super.key,
    required this.config,
    this.onMetrics,
  });

  final SvgShowcaseConfig config;
  final void Function(PictureMetrics metrics)? onMetrics;

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderSvgSceneStage(config, onMetrics);

  @override
  void updateRenderObject(
    BuildContext context,
    covariant _RenderSvgSceneStage renderObject,
  ) {
    renderObject
      ..onMetrics = onMetrics
      ..config = config;
  }
}

final class _RenderSvgSceneStage extends SceneStageBox<SvgShowcaseConfig, SvgSceneFrame> {
  _RenderSvgSceneStage(SvgShowcaseConfig config, this.onMetrics)
      : super(config, NvScenePainter(tablePainters: <NvTablePainter>[NvSvgTablePainter()]));

  void Function(PictureMetrics metrics)? onMetrics;
  final InMemorySceneResources _resources = InMemorySceneResources();
  ShowcaseScene? _pictureScene;
  ShowcaseZoom? _pictureZoom;
  Uint8List? _pictureBytes;
  PictureMetrics? _pictureMetrics;
  PictureMetrics? _lastReportedMetrics;

  @override
  Size get preferredSize => SvgShowcaseConfig.defaultStageSize;

  @override
  SvgSceneFrame buildFrame(Size size, int generation) {
    // Re-encode (and mark dirty) the picture only when its scene or zoom changed.
    final pictureChanged = _pictureBytes == null || _pictureScene != config.scene || _pictureZoom != config.zoom;
    if (pictureChanged) {
      final (bytes, metrics) = encodeShowcasePicture(config);
      _pictureBytes = bytes;
      _pictureMetrics = metrics;
      _pictureScene = config.scene;
      _pictureZoom = config.zoom;
    }
    return buildSvgSceneFrame(
      config,
      size,
      frameId: generation,
      cornerRadius: 10.0,
      resources: _resources,
      cachedPictureBytes: _pictureBytes,
      cachedMetrics: _pictureMetrics,
      markResourceDirty: pictureChanged,
    );
  }

  @override
  void didPaintNewFrame(SvgSceneFrame frame) {
    final cb = onMetrics;
    if (cb == null || _lastReportedMetrics == frame.metrics) return;
    _lastReportedMetrics = frame.metrics;
    afterFrame((_) => cb(frame.metrics));
  }
}
