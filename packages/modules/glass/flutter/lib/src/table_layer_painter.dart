/// Thin Flutter [NvTableLayerPainter] Scene Adapter for `nv.glass` ([GlassTable]), delegating
/// filter construction and overlay painting to shared `glass_effect.dart` primitives.
library;

import 'dart:ui' as ui;

import 'package:flutter/foundation.dart' show ChangeNotifier, Listenable;
import 'package:flutter/rendering.dart';
import 'package:nativeview_flutter/web.dart';
import 'package:nativeview_glass_dart/nativeview_glass_dart.dart';

import 'glass_effect.dart';

/// `nv.glass` (`packages/modules/glass`): renders Liquid Glass inside the node clip pushed by
/// [NvScenePainter] with shared O(1) [BackdropKey] blur grouping and 0 Hz at rest.
final class NvGlassTableLayerPainter extends ChangeNotifier implements NvTableLayerPainter {
  NvGlassTableLayerPainter({bool preloadShader = true}) {
    if (preloadShader && ui.ImageFilter.isShaderFilterSupported) {
      _loadProgram();
    }
  }

  final Paint _washPaint = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = true;

  final Paint _rimPaint = Paint()
    ..style = PaintingStyle.stroke
    ..isAntiAlias = true;

  final Map<int, BackdropKey> _backdropKeys = <int, BackdropKey>{
    NvGlassVariant.clear: BackdropKey(),
    NvGlassVariant.regular: BackdropKey(),
    NvGlassVariant.tinted: BackdropKey(),
  };

  ui.FragmentProgram? _program;
  bool _programLoadStarted = false;
  bool _disposed = false;

  /// Exposed for tests verifying shader readiness.
  bool get isShaderLoaded => _program != null;

  void _loadProgram() {
    if (_programLoadStarted) return;
    _programLoadStarted = true;
    ui.FragmentProgram.fromAsset(kGlassShaderAsset).then((program) {
      if (_disposed) return;
      _program = program;
      notifyListeners();
    }).catchError((_) {
      // Headless or asset-less test host: stay on clean blur + rim fallback.
    });
  }

  @override
  Key64 get tableKey => GlassTable.key;

  @override
  Listenable get repaint => this;

  @override
  void dispose() {
    _disposed = true;
    super.dispose();
  }

  @override
  void paintLayer(
    PaintingContext context,
    NvPaintContext ctx,
    TableReader table,
    int row,
    int index,
    Rect rect,
    double radius,
  ) {
    if (!rect.width.isFinite || !rect.height.isFinite || rect.width <= 0.0 || rect.height <= 0.0) {
      return;
    }
    final props = GlassProps.decode(table, row);
    if (props.isContainer) return;

    final optics = props.optics;
    final clampedR = props.resolvedCornerRadius(radius, rect.width, rect.height);
    final tint = props.effectiveTint;
    final tintColor = tint != null && tint.a > 0 ? nvColor(tint.packed) : null;
    final sharedKey = _backdropKeys[props.variant] ?? _backdropKeys[NvGlassVariant.regular]!;

    final shaderFilter = buildGlassShaderImageFilter(
      program: _program,
      props: props,
      optics: optics,
      rect: rect,
      clampedRadius: clampedR,
      effectiveBlurSigma: optics.blurSigma,
      effectiveTintColor: tintColor,
    );
    if (shaderFilter != null) {
      final layer = BackdropFilterLayer(filter: shaderFilter)..backdropKey = sharedKey;
      context.pushLayer(layer, (_, __) {}, Offset.zero);
      return;
    }

    final effectiveFilter = buildGlassFallbackImageFilter(
      effectiveBlurSigma: optics.blurSigma,
      saturation: optics.saturation,
    );
    final layer = BackdropFilterLayer(filter: effectiveFilter)..backdropKey = sharedKey;
    context.pushLayer(
      layer,
      (inner, _) {
        paintGlassOverlay(
          canvas: inner.canvas,
          rect: rect,
          clampedRadius: clampedR,
          baseTintAlpha: optics.baseTintAlpha,
          effectiveTintColor: tintColor,
          specular: optics.specular,
          washPaint: _washPaint,
          rimPaint: _rimPaint,
        );
      },
      Offset.zero,
    );
  }
}
