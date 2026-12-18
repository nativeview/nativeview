/// Builds an in-memory [NvSceneTree] carrying `nv.canvas` ([CanvasTable]) + flat
/// `nv.res.draw_list` resources and renders it through [NvScenePainter] +
/// [NvCanvasTablePainter] inside a Flutter [LeafRenderObjectWidget].
library;

import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:nativeview_canvas_flutter/nativeview_canvas_flutter.dart';
import 'package:nativeview_flutter/web.dart';
import 'package:nativeview_showcase/nativeview_showcase.dart';

import 'scenes.dart';
import 'state.dart';

const _canvasShape = TableShape(CanvasTable.key, CanvasTable.words, !CanvasTable.dense, CanvasTable.defaults);

/// Constructed scene frame and resource table for one rendered Canvas showcase frame.
final class CanvasSceneFrame implements SceneStageFrame {
  const CanvasSceneFrame({
    required this.tree,
    required this.resources,
    required this.metrics,
    required this.drawListBytes,
  });

  @override
  final NvSceneTree tree;
  @override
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
  InMemorySceneResources? resources,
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
  InMemorySceneResources? resources,
}) {
  const resourceId = 1;
  final width = math.max(
    1.0,
    (stageSize.width.isFinite && stageSize.width > 0) ? stageSize.width : CanvasShowcaseConfig.defaultStageSize.width,
  );
  final height = math.max(
    1.0,
    (stageSize.height.isFinite && stageSize.height > 0) ? stageSize.height : CanvasShowcaseConfig.defaultStageSize.height,
  );

  final b = SceneBuilder();
  final root = b.node(Rect.fromLTWH(0, 0, width, height));
  final canvas = b.node(Rect.fromLTWH(0, 0, width, height), parent: root);
  b
    ..f32(visualShape, canvas, VisualTable.borderRadius, cornerRadius)
    ..primary(_canvasShape, canvas)
    ..bits(_canvasShape, canvas, CanvasTable.drawList, resourceId)
    ..bits(_canvasShape, canvas, CanvasTable.generation, frameId);
  final tree = b.tree(frameId: Key64(frameId, 0), sceneEpoch: 1, dirtyResources: const <int>[resourceId]);

  final sceneResources = resources ?? InMemorySceneResources();
  sceneResources.setPayload(resourceId, CanvasTable.drawListResourceKind, drawListBytes);
  return CanvasSceneFrame(
    tree: tree,
    resources: sceneResources,
    metrics: metrics,
    drawListBytes: drawListBytes,
  );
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

final class _RenderCanvasSceneStage extends SceneStageBox<CanvasShowcaseConfig, CanvasSceneFrame> {
  _RenderCanvasSceneStage(CanvasShowcaseConfig config, this.onMetrics)
      : super(config, NvScenePainter(tablePainters: <NvTablePainter>[NvCanvasTablePainter()]));

  void Function(DrawListMetrics metrics, int generation)? onMetrics;
  final InMemorySceneResources _resources = InMemorySceneResources();

  @override
  Size get preferredSize => CanvasShowcaseConfig.defaultStageSize;

  @override
  CanvasSceneFrame buildFrame(Size size, int generation) =>
      buildCanvasSceneFrame(config, size, frameId: generation, cornerRadius: 12.0, resources: _resources);

  @override
  void didPaintNewFrame(CanvasSceneFrame frame) {
    final cb = onMetrics;
    if (cb != null) afterFrame((g) => cb(frame.metrics, g));
  }
}
