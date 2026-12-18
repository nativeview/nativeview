/// Builds an in-memory [NvSceneTree] carrying `nv.blur_surface` ([BlurSurfaceTable]) and renders
/// it through [NvScenePainter] + [NvBlurTableLayerPainter] inside a Flutter [LeafRenderObjectWidget].
library;

import 'dart:math' as math;

import 'package:flutter/widgets.dart';
import 'package:nativeview_blur_flutter/nativeview_blur_flutter.dart';
import 'package:nativeview_flutter/web.dart';

import 'state.dart';

const _blurShape = TableShape(BlurSurfaceTable.key, BlurSurfaceTable.words, !BlurSurfaceTable.dense, BlurSurfaceTable.defaults);

/// Builds a live [NvSceneTree] containing the vibrant geometric backdrop, a centered `nv.blur_surface`
/// card driven by [config], and crisp foreground typography nodes above it.
NvSceneTree buildShowcaseSceneTree(
  BlurShowcaseConfig config,
  Size stageSize, {
  int frameId = 1,
}) {
  final width = math.max(240.0, stageSize.width);
  final height = math.max(180.0, stageSize.height);
  final sx = width / ShowcaseBackdrop.referenceWidth;
  final sy = height / ShowcaseBackdrop.referenceHeight;

  final b = SceneBuilder();
  final root = b.node(Rect.fromLTWH(0, 0, width, height));
  b
    ..bits(visualShape, root, VisualTable.background, ShowcaseBackdrop.stageBackground)
    ..bits(visualShape, root, VisualTable.overflowX, NvOverflow.hidden)
    ..bits(visualShape, root, VisualTable.overflowY, NvOverflow.hidden);

  for (final shape in ShowcaseBackdrop.shapes) {
    final scaled = Rect.fromLTWH(
      shape.rect.left * sx,
      shape.rect.top * sy,
      shape.rect.width * sx,
      shape.rect.height * sy,
    );
    final node = b.node(scaled, parent: root);
    b
      ..bits(visualShape, node, VisualTable.background, shape.packedColor)
      ..f32(visualShape, node, VisualTable.borderRadius, shape.radius * math.min(sx, sy));
  }

  final cardW = math.min(math.max(220.0, width * 0.64), 420.0);
  final cardH = math.min(math.max(124.0, height * 0.72), 180.0);
  final cardRect = Rect.fromLTWH(
    (width - cardW) * 0.5,
    (height - cardH) * 0.5,
    cardW,
    cardH,
  );
  final clampedRadius = config.cornerRadius
      .clamp(0.0, math.min(cardW, cardH) * 0.5)
      .toDouble();

  final blurNode = b.node(cardRect, parent: root);
  b
    ..f32(visualShape, blurNode, VisualTable.borderRadius, clampedRadius)
    ..bits(visualShape, blurNode, VisualTable.cornerCurve, config.cornerCurve.wireValue)
    ..f32(visualShape, blurNode, VisualTable.borderWidth, 1.25)
    ..bits(visualShape, blurNode, VisualTable.borderColor, packRgba(255, 255, 255, 115))
    ..primary(_blurShape, blurNode)
    ..bits(_blurShape, blurNode, BlurSurfaceTable.material, config.material.wireValue)
    ..f32(_blurShape, blurNode, BlurSurfaceTable.intensity, config.clampedIntensity);

  final tintRgba = config.tint.packedRgba;
  if (tintRgba != null) {
    b.optBits(_blurShape, blurNode, BlurSurfaceTable.tint, tintRgba);
  }

  final pct = (config.clampedIntensity * 100.0).round();
  final sigmaStr = config.effectiveSigma.toStringAsFixed(1);
  _addText(
    b,
    parent: blurNode,
    rect: Rect.fromLTWH(cardRect.left + 20, cardRect.top + 20, cardW - 40, 28),
    text: '${config.material.label} Material',
    fontSize: 18.0,
    fontWeight: 600,
    color: packRgba(248, 250, 252),
  );
  _addText(
    b,
    parent: blurNode,
    rect: Rect.fromLTWH(cardRect.left + 20, cardRect.top + 56, cardW - 40, 38),
    text: 'Sigma ${sigmaStr}px · Intensity $pct% · Tint: ${config.tint.label} · ${config.cornerCurve.label}',
    fontSize: 12.5,
    fontWeight: 500,
    color: packRgba(226, 232, 240, 240),
  );
  _addText(
    b,
    parent: blurNode,
    rect: Rect.fromLTWH(cardRect.left + 20, cardRect.top + 102, cardW - 40, 34),
    text: 'Rendered via NvScenePainter + NvBlurTableLayerPainter (BackdropFilterLayer).',
    fontSize: 12.0,
    fontWeight: 400,
    color: packRgba(241, 245, 249, 225),
  );

  return b.tree(frameId: Key64(frameId, 0), sceneEpoch: 1);
}

void _addText(
  SceneBuilder b, {
  required int parent,
  required Rect rect,
  required String text,
  required double fontSize,
  required int fontWeight,
  required int color,
}) {
  final node = b.node(rect, parent: parent);
  b
    ..str(textShape, node, TextTable.text, text)
    ..f32(typographyShape, node, TypographyTable.fontSize, fontSize)
    ..bits(typographyShape, node, TypographyTable.fontWeight, fontWeight)
    ..bits(typographyShape, node, TypographyTable.color, color)
    ..explicit(typographyShape, node, <FieldSpec>[
      TypographyTable.fontSize,
      TypographyTable.fontWeight,
      TypographyTable.color,
    ]);
}

/// Custom clipper using NativeView's [nvBoxPath] so Flutter `BackdropFilter` widgets render exact
/// `Circular` vs `Continuous` squircle corners.
final class BoxCurveClipper extends CustomClipper<Path> {
  const BoxCurveClipper({required this.radius, required this.continuous});

  final double radius;
  final bool continuous;

  @override
  Path getClip(Size size) =>
      nvBoxPath(Offset.zero & size, radius, continuous);

  @override
  bool shouldReclip(BoxCurveClipper oldClipper) =>
      radius != oldClipper.radius || continuous != oldClipper.continuous;
}

/// Foreground border painter stroking NativeView's [nvBoxPath] so selection borders match the
/// exact `Circular` vs `Continuous` corner curve of [BoxCurveClipper].
final class BoxCurveBorderPainter extends CustomPainter {
  const BoxCurveBorderPainter({
    required this.radius,
    required this.continuous,
    required this.color,
    required this.strokeWidth,
  });

  final double radius;
  final bool continuous;
  final Color color;
  final double strokeWidth;

  @override
  void paint(Canvas canvas, Size size) {
    if (size.isEmpty || strokeWidth <= 0) {
      return;
    }
    final inset = strokeWidth * 0.5;
    final rect = (Offset.zero & size).deflate(inset);
    if (rect.isEmpty) {
      return;
    }
    final innerRadius = math.max(0.0, radius - inset);
    final paint = Paint()
      ..style = PaintingStyle.stroke
      ..color = color
      ..strokeWidth = strokeWidth
      ..isAntiAlias = true;
    canvas.drawPath(nvBoxPath(rect, innerRadius, continuous), paint);
  }

  @override
  bool shouldRepaint(BoxCurveBorderPainter oldDelegate) =>
      radius != oldDelegate.radius ||
      continuous != oldDelegate.continuous ||
      color != oldDelegate.color ||
      strokeWidth != oldDelegate.strokeWidth;
}

/// Live composited stage widget painting [NvBlurTableLayerPainter] via [NvScenePainter].
final class NvBlurSceneStage extends LeafRenderObjectWidget {
  const NvBlurSceneStage({
    super.key,
    required this.config,
  });

  final BlurShowcaseConfig config;

  @override
  RenderObject createRenderObject(BuildContext context) =>
      _RenderBlurSceneStage(config);

  @override
  void updateRenderObject(BuildContext context, covariant _RenderBlurSceneStage renderObject) {
    renderObject.config = config;
  }
}

final class _RenderBlurSceneStage extends RenderBox {
  _RenderBlurSceneStage(this._config);

  BlurShowcaseConfig _config;
  int _frameId = 0;
  NvSceneTree? _cachedTree;
  BlurShowcaseConfig? _cachedConfig;
  Size? _cachedSize;
  final NvScenePainter _painter = NvScenePainter(
    layerPainters: <NvTableLayerPainter>[NvBlurTableLayerPainter()],
  );

  BlurShowcaseConfig get config => _config;
  set config(BlurShowcaseConfig value) {
    if (_config == value) {
      return;
    }
    _config = value;
    _cachedTree = null;
    markNeedsPaint();
  }

  @override
  bool get alwaysNeedsCompositing => true;

  @override
  void performLayout() {
    final nextSize = constraints.constrain(
      const Size(ShowcaseBackdrop.referenceWidth, ShowcaseBackdrop.referenceHeight),
    );
    if (nextSize != _cachedSize) {
      _cachedTree = null;
    }
    size = nextSize;
  }

  @override
  void paint(PaintingContext context, Offset offset) {
    if (size.isEmpty) {
      return;
    }
    var tree = _cachedTree;
    if (tree == null || _cachedConfig != _config || _cachedSize != size) {
      _frameId++;
      tree = buildShowcaseSceneTree(_config, size, frameId: _frameId);
      _cachedTree = tree;
      _cachedConfig = _config;
      _cachedSize = size;
    }
    _painter.paintWithContext(context, tree, offset);
  }

  @override
  void dispose() {
    _painter.dispose();
    super.dispose();
  }
}
