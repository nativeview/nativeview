/// Builds an in-memory [NvSceneTree] carrying `nv.shader` ([ShaderTable]) and renders it
/// through [NvScenePainter] + [NvShaderTablePainter] inside a Flutter [LeafRenderObjectWidget].
library;

import 'dart:math' as math;
import 'dart:typed_data';

import 'package:flutter/foundation.dart' show listEquals;
import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';
import 'package:nativeview_flutter/web.dart';
import 'package:nativeview_shader_flutter/nativeview_shader_flutter.dart';

import 'state.dart';

/// Resource ID used for the showcase's `nv.res.shader_uniforms` payload.
const int showcaseUniformsResourceId = 1;

const _shaderShape = TableShape(ShaderTable.key, ShaderTable.words, !ShaderTable.dense, ShaderTable.defaults);

/// Builds a live [NvSceneTree] containing a dark slate root and a `nv.shader` node driven by [config].
NvSceneTree buildShowcaseSceneTree(
  ShaderShowcaseConfig config,
  Size stageSize, {
  int frameId = 1,
  List<int> dirtyResources = const <int>[],
}) {
  final width = math.max(
    1.0,
    stageSize.width.isFinite ? stageSize.width : ShaderShowcaseConfig.referenceWidth,
  );
  final height = math.max(
    1.0,
    stageSize.height.isFinite ? stageSize.height : ShaderShowcaseConfig.referenceHeight,
  );

  final b = SceneBuilder();
  final root = b.node(Rect.fromLTWH(0, 0, width, height));
  b.bits(visualShape, root, VisualTable.background, packShaderRgba(15, 23, 42));

  final radius = config.clipToBounds
      ? config.cornerRadius.clamp(0.0, math.min(width, height) * 0.5).toDouble()
      : 0.0;
  final shaderNode = b.node(Rect.fromLTWH(0, 0, width, height), parent: root);
  b
    ..f32(visualShape, shaderNode, VisualTable.borderRadius, radius)
    ..bits(visualShape, shaderNode, VisualTable.cornerCurve, config.cornerCurve.wireValue)
    ..f32(visualShape, shaderNode, VisualTable.borderWidth, 1.5)
    ..bits(visualShape, shaderNode, VisualTable.borderColor, packShaderRgba(148, 163, 184, 96))
    ..primary(_shaderShape, shaderNode)
    ..bits(_shaderShape, shaderNode, ShaderTable.preset, config.preset.wireValue)
    ..bits(_shaderShape, shaderNode, ShaderTable.source, 0)
    ..bits(_shaderShape, shaderNode, ShaderTable.uniforms, showcaseUniformsResourceId)
    ..f32(_shaderShape, shaderNode, ShaderTable.timeS, config.sanitizedTimeS)
    ..bits(_shaderShape, shaderNode, ShaderTable.shaderFlags, config.shaderFlags);

  return b.tree(frameId: Key64(frameId, 0), sceneEpoch: 1, dirtyResources: dirtyResources);
}

/// Live stage widget painting [NvShaderTablePainter] via [NvScenePainter].
final class NvShaderSceneStage extends LeafRenderObjectWidget {
  const NvShaderSceneStage({
    super.key,
    required this.config,
  });

  final ShaderShowcaseConfig config;

  @override
  RenderObject createRenderObject(BuildContext context) {
    final dpr = MediaQuery.maybeDevicePixelRatioOf(context) ?? 1.0;
    return _RenderShaderSceneStage(config, dpr)
      .._shaderPainter.setReducedMotion(MediaQuery.maybeDisableAnimationsOf(context) ?? false);
  }

  @override
  void updateRenderObject(
    BuildContext context,
    covariant _RenderShaderSceneStage renderObject,
  ) {
    renderObject
      .._shaderPainter.setReducedMotion(MediaQuery.maybeDisableAnimationsOf(context) ?? false)
      ..config = config
      ..devicePixelRatio = MediaQuery.maybeDevicePixelRatioOf(context) ?? 1.0;
  }
}

final class _RenderShaderSceneStage extends RenderBox {
  _RenderShaderSceneStage(this._config, this._devicePixelRatio) {
    _shaderPainter = NvShaderTablePainter();
    _painter = NvScenePainter(tablePainters: <NvTablePainter>[_shaderPainter]);
    _syncUniformResource();
  }

  ShaderShowcaseConfig _config;
  double _devicePixelRatio;
  int _frameId = 1;
  Uint8List? _lastUniformBytes;
  List<int> _pendingDirtyResources = const <int>[];
  NvSceneTree? _cachedTree;
  Size? _cachedTreeSize;
  final InMemorySceneResources _resources = InMemorySceneResources();
  late final NvShaderTablePainter _shaderPainter;
  late final NvScenePainter _painter;

  ShaderShowcaseConfig get config => _config;
  set config(ShaderShowcaseConfig value) {
    if (_config == value) {
      return;
    }
    _config = value;
    _frameId++;
    _cachedTree = null;
    _syncUniformResource();
    markNeedsPaint();
  }

  double get devicePixelRatio => _devicePixelRatio;
  set devicePixelRatio(double value) {
    if (_devicePixelRatio == value) {
      return;
    }
    _devicePixelRatio = value;
    markNeedsPaint();
  }

  void _syncUniformResource() {
    final bytes = _config.encodeUniformBytes();
    final changed = _lastUniformBytes != null && !listEquals(_lastUniformBytes, bytes);
    _lastUniformBytes = bytes;
    _resources.setPayload(
      showcaseUniformsResourceId,
      ShaderTable.uniformsResourceKind,
      bytes,
    );
    if (changed) {
      _pendingDirtyResources = const <int>[showcaseUniformsResourceId];
    }
  }

  void _onPainterRepaint() {
    markNeedsPaint();
  }

  @override
  void attach(PipelineOwner owner) {
    super.attach(owner);
    _shaderPainter.repaint.addListener(_onPainterRepaint);
  }

  @override
  void detach() {
    _shaderPainter.repaint.removeListener(_onPainterRepaint);
    super.detach();
  }

  @override
  void performLayout() {
    size = constraints.constrain(
      const Size(
        ShaderShowcaseConfig.referenceWidth,
        ShaderShowcaseConfig.referenceHeight,
      ),
    );
  }

  @override
  void paint(PaintingContext context, Offset offset) {
    if (size.isEmpty) {
      return;
    }
    final dirty = _pendingDirtyResources;
    if (_cachedTree == null || _cachedTreeSize != size || dirty.isNotEmpty) {
      _cachedTree = buildShowcaseSceneTree(
        _config,
        size,
        frameId: _frameId,
        dirtyResources: dirty,
      );
      _cachedTreeSize = size;
      _pendingDirtyResources = const <int>[];
    }
    _painter.paint(
      context.canvas,
      _cachedTree!,
      offset,
      resources: _resources,
      devicePixelRatio: _devicePixelRatio,
    );
  }

  @override
  void dispose() {
    _shaderPainter.repaint.removeListener(_onPainterRepaint);
    _painter.dispose();
    super.dispose();
  }
}
