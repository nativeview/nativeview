/// Opt-in [NvTableLayerPainter] for `nv.glass` ([GlassTable]) combining:
/// - Shared per-tier [BackdropKey] so multiple glass surfaces share an O(1) engine backdrop blur.
/// - Impeller [ui.FragmentProgram] (`shaders/liquid_glass.frag`) via [ui.ImageFilter.shader] for
///   lens SDF refraction, chromatic edge dispersion, saturation, smooth-union merging, and dual
///   specular rim highlights.
/// - Graceful fallback to [BackdropFilterLayer] blur + saturation color filter + translucent tint
///   wash + dual-angle specular rim stroke on Skia/web/headless runtimes (0 Hz at rest).
library;

import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart' show ChangeNotifier, Listenable;
import 'package:flutter/rendering.dart';
import 'package:nativeview_flutter/web.dart';
import 'package:nativeview_glass_dart/nativeview_glass_dart.dart';

const String _kGlassShaderAsset = 'packages/nativeview_glass_flutter/shaders/liquid_glass.frag';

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

  // One shared BackdropKey per blur tier (Clear / Regular / Tinted) so Flutter's engine shares
  // an O(1) blurred backdrop across all glass surfaces in the same tier.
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
    ui.FragmentProgram.fromAsset(_kGlassShaderAsset).then((program) {
      if (_disposed) return;
      _program = program;
      // Single repaint notification once the async shader finishes loading (0 Hz at rest).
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
    final hasTint = tint != null && tint.a > 0;
    final sharedKey = _backdropKeys[props.variant] ?? _backdropKeys[NvGlassVariant.regular]!;

    final blurFilter = optics.blurSigma > 0.0
        ? ui.ImageFilter.blur(
            sigmaX: optics.blurSigma,
            sigmaY: optics.blurSigma,
            tileMode: ui.TileMode.clamp,
          )
        : null;

    // Impeller FragmentProgram lens refraction + rim + smooth-union shader path.
    final program = _program;
    if (program != null && ui.ImageFilter.isShaderFilterSupported) {
      final shader = program.fragmentShader();
      // Indices 0..1 are reserved for `uniform vec2 uSize` (populated by Impeller).
      shader
        ..setFloat(2, rect.left)
        ..setFloat(3, rect.top)
        ..setFloat(4, rect.width)
        ..setFloat(5, rect.height)
        ..setFloat(6, clampedR)
        ..setFloat(7, props.forcesContinuousCorners ? 1.0 : 0.0)
        ..setFloat(8, optics.displacementPx)
        ..setFloat(9, optics.specular)
        ..setFloat(10, optics.saturation)
        ..setFloat(11, optics.brightness)
        ..setFloat(12, optics.baseTintAlpha)
        ..setFloat(13, props.isInteractive ? 1.0 : 0.0)
        ..setFloat(14, hasTint ? tint.r / 255.0 : 0.0)
        ..setFloat(15, hasTint ? tint.g / 255.0 : 0.0)
        ..setFloat(16, hasTint ? tint.b / 255.0 : 0.0)
        ..setFloat(17, hasTint ? tint.a / 255.0 : 0.0)
        ..setFloat(18, 0.0) // sibCount
        ..setFloat(19, 0.0); // mergeK
      for (var i = 20; i < 40; i++) {
        shader.setFloat(i, 0.0);
      }

      final shaderFilter = ui.ImageFilter.shader(shader);
      final composed = blurFilter != null
          ? ui.ImageFilter.compose(outer: shaderFilter, inner: blurFilter)
          : shaderFilter;
      final layer = BackdropFilterLayer(filter: composed)..backdropKey = sharedKey;
      context.pushLayer(layer, (_, __) {}, Offset.zero);
      return;
    }

    // Graceful Skia / headless fallback: shared O(1) BackdropKey blur + saturation + frost wash
    // + optional tint + dual opposing specular rim highlight.
    final satFilter = _saturationFilter(optics.saturation);
    final effectiveFilter = blurFilter != null
        ? ui.ImageFilter.compose(outer: satFilter, inner: blurFilter)
        : satFilter;
    final layer = BackdropFilterLayer(filter: effectiveFilter)..backdropKey = sharedKey;
    context.pushLayer(
      layer,
      (inner, _) {
        final canvas = inner.canvas;
        _washPaint.color = Color.fromRGBO(255, 255, 255, optics.baseTintAlpha.clamp(0.0, 0.45));
        canvas.drawRect(rect, _washPaint);
        if (hasTint) {
          _washPaint.color = nvColor(tint.packed);
          canvas.drawRect(rect, _washPaint);
        }
        _drawSpecularRim(canvas, rect, clampedR, optics.specular);
      },
      Offset.zero,
    );
  }

  static ui.ColorFilter _saturationFilter(double s) {
    final inv = 1.0 - s;
    const r = 0.2126;
    const g = 0.7152;
    const b = 0.0722;
    return ui.ColorFilter.matrix(<double>[
      inv * r + s, inv * g, inv * b, 0, 0,
      inv * r, inv * g + s, inv * b, 0, 0,
      inv * r, inv * g, inv * b + s, 0, 0,
      0, 0, 0, 1, 0,
    ]);
  }

  void _drawSpecularRim(Canvas canvas, Rect rect, double radius, double specular) {
    if (specular <= 0.01) return;
    final inset = rect.deflate(0.75);
    if (inset.width <= 0.0 || inset.height <= 0.0) return;
    _rimPaint
      ..strokeWidth = 1.25
      ..shader = ui.Gradient.linear(
        inset.topLeft,
        inset.bottomRight,
        <Color>[
          Color.fromRGBO(255, 255, 255, (0.72 * specular).clamp(0.0, 0.94)),
          Color.fromRGBO(255, 255, 255, (0.14 * specular).clamp(0.0, 0.40)),
          Color.fromRGBO(255, 255, 255, (0.45 * specular).clamp(0.0, 0.78)),
        ],
        const <double>[0.0, 0.48, 1.0],
      );
    final r = math.max(0.0, radius - 0.75);
    if (r > 0.0) {
      canvas.drawRRect(RRect.fromRectAndRadius(inset, Radius.circular(r)), _rimPaint);
    } else {
      canvas.drawRect(inset, _rimPaint);
    }
  }
}
