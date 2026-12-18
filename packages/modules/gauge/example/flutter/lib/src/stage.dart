/// Builds an in-memory web-safe [NvSceneTree] carrying `nv.gauge` ([GaugeTable]) + ancestor
/// [TypographyTable] color inheritance and renders it through [NvScenePainter] +
/// [NvGaugeTablePainter] inside a Flutter [LeafRenderObjectWidget].
library;

import 'dart:math' as math;

import 'package:flutter/widgets.dart';
import 'package:nativeview_flutter/web.dart';
import 'package:nativeview_gauge_flutter/nativeview_gauge_flutter.dart';
import 'package:nativeview_showcase/nativeview_showcase.dart';

import 'state.dart';

int _rgba(int r, int g, int b, [int a = 0xFF]) =>
    (r & 0xFF) | ((g & 0xFF) << 8) | ((b & 0xFF) << 16) | ((a & 0xFF) << 24);

const _gaugeShape = TableShape(GaugeTable.key, GaugeTable.words, !GaugeTable.dense, GaugeTable.defaults);

/// Constructed scene frame for one rendered gauge showcase frame.
final class GaugeSceneFrame implements SceneStageFrame {
  const GaugeSceneFrame({
    required this.tree,
    required this.gaugeRect,
  });

  @override
  final NvSceneTree tree;
  final Rect gaugeRect;

  @override
  NvSceneResources? get resources => null;
}

/// Builds a live [NvSceneTree] carrying `nv.gauge` ([GaugeTable]) and ancestor [TypographyTable]
/// for [config] and [stageSize].
GaugeSceneFrame buildGaugeSceneFrame(
  GaugeShowcaseConfig config,
  Size stageSize, {
  int frameId = 1,
  double cornerRadius = 12.0,
}) {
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

  final b = SceneBuilder();
  final root = b.node(Rect.fromLTWH(0, 0, width, height));
  b
    ..bits(visualShape, root, VisualTable.background, _rgba(15, 23, 42))
    ..f32(visualShape, root, VisualTable.borderRadius, cornerRadius)
    // Inherited warm-gold text color for the gauge's label and value text.
    ..bits(typographyShape, root, TypographyTable.color, gaugeInheritedTextColorRgba)
    ..explicit(typographyShape, root, <FieldSpec>[TypographyTable.color]);

  final gauge = b.node(gaugeRect, parent: root);
  b
    ..primary(_gaugeShape, gauge)
    ..f32(_gaugeShape, gauge, GaugeTable.value, config.value)
    ..f32(_gaugeShape, gauge, GaugeTable.min, config.min)
    ..f32(_gaugeShape, gauge, GaugeTable.max, config.max)
    ..bits(_gaugeShape, gauge, GaugeTable.style, config.style.wireValue)
    ..str(_gaugeShape, gauge, GaugeTable.label, config.metricLabel)
    ..str(_gaugeShape, gauge, GaugeTable.valueText, config.valueText);
  final tint = config.tint.packedRgba;
  if (tint != null) {
    b.optBits(_gaugeShape, gauge, GaugeTable.tint, tint);
  }
  final tree = b.tree(frameId: Key64(frameId, 0), sceneEpoch: 1);

  return GaugeSceneFrame(tree: tree, gaugeRect: gaugeRect);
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

final class _RenderGaugeSceneStage extends SceneStageBox<GaugeShowcaseConfig, GaugeSceneFrame> {
  _RenderGaugeSceneStage(GaugeShowcaseConfig config, this.onFrameBuilt)
      : super(config, NvScenePainter(tablePainters: <NvTablePainter>[NvGaugeTablePainter()]));

  void Function(int generation)? onFrameBuilt;

  @override
  Size get preferredSize => GaugeShowcaseConfig.defaultStageSize;

  @override
  GaugeSceneFrame buildFrame(Size size, int generation) =>
      buildGaugeSceneFrame(config, size, frameId: generation, cornerRadius: 12.0);

  @override
  void didPaintNewFrame(GaugeSceneFrame frame) {
    if (onFrameBuilt != null) afterFrame((g) => onFrameBuilt?.call(g));
  }
}
