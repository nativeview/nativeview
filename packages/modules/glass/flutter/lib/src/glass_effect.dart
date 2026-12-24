/// Shared Flutter Liquid Glass rendering primitives (Impeller [ui.FragmentProgram] filter,
/// saturation [ui.ColorFilter], translucent frost wash, and dual opposing specular rim stroke)
/// used by both standalone [NvGlass] and the [NvGlassTableLayerPainter] Scene Adapter.
library;

import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:nativeview_glass_dart/nativeview_glass_dart.dart';
import 'package:nativeview_host/nativeview_host.dart';

const String kGlassShaderAsset = 'packages/nativeview_glass_flutter/shaders/liquid.frag';

/// Builds a 4x5 saturation [ui.ColorFilter] matrix matching Rec. 709 luma weights.
ui.ColorFilter buildGlassSaturationFilter(double saturation) {
  final inv = 1.0 - saturation;
  const r = 0.2126;
  const g = 0.7152;
  const b = 0.0722;
  return ui.ColorFilter.matrix(<double>[
    inv * r + saturation, inv * g, inv * b, 0, 0,
    inv * r, inv * g + saturation, inv * b, 0, 0,
    inv * r, inv * g, inv * b + saturation, 0, 0,
    0, 0, 0, 1, 0,
  ]);
}

/// Builds the Impeller [ui.ImageFilter] combining optional Gaussian blur with the `liquid.frag`
/// lens refraction + specular rim shader. Returns `null` when [program] is null or shader filters
/// are unsupported on the current raster backend.
ui.ImageFilter? buildGlassShaderImageFilter({
  required ui.FragmentProgram? program,
  required GlassProps props,
  required GlassOptics optics,
  required Rect rect,
  required double clampedRadius,
  required double effectiveBlurSigma,
  required Color? effectiveTintColor,
}) {
  if (program == null || !ui.ImageFilter.isShaderFilterSupported) return null;
  final shader = program.fragmentShader();
  final hasTint = effectiveTintColor != null && effectiveTintColor.a > 0.0;
  // Indices 0..1 are reserved for `uniform vec2 uSize` (populated by Impeller).
  shader
    ..setFloat(2, rect.left)
    ..setFloat(3, rect.top)
    ..setFloat(4, rect.width)
    ..setFloat(5, rect.height)
    ..setFloat(6, clampedRadius)
    ..setFloat(7, props.forcesContinuousCorners ? 1.0 : 0.0)
    ..setFloat(8, optics.displacementPx)
    ..setFloat(9, optics.specular)
    ..setFloat(10, optics.saturation)
    ..setFloat(11, optics.brightness)
    ..setFloat(12, optics.baseTintAlpha)
    ..setFloat(13, props.isInteractive ? 1.0 : 0.0)
    ..setFloat(14, hasTint ? effectiveTintColor.r : 0.0)
    ..setFloat(15, hasTint ? effectiveTintColor.g : 0.0)
    ..setFloat(16, hasTint ? effectiveTintColor.b : 0.0)
    ..setFloat(17, hasTint ? effectiveTintColor.a : 0.0)
    ..setFloat(18, 0.0) // sibCount
    ..setFloat(19, 0.0); // mergeK
  for (var i = 20; i < 40; i++) {
    shader.setFloat(i, 0.0);
  }
  final shaderFilter = ui.ImageFilter.shader(shader);
  if (effectiveBlurSigma > 0.0) {
    final blurFilter = ui.ImageFilter.blur(
      sigmaX: effectiveBlurSigma,
      sigmaY: effectiveBlurSigma,
      tileMode: ui.TileMode.clamp,
    );
    return ui.ImageFilter.compose(outer: shaderFilter, inner: blurFilter);
  }
  return shaderFilter;
}

/// Builds the Skia / web / headless backdrop [ui.ImageFilter] (Gaussian blur + saturation lift).
ui.ImageFilter buildGlassFallbackImageFilter({
  required double effectiveBlurSigma,
  required double saturation,
}) {
  final satFilter = buildGlassSaturationFilter(saturation);
  if (effectiveBlurSigma > 0.0) {
    final blurFilter = ui.ImageFilter.blur(
      sigmaX: effectiveBlurSigma,
      sigmaY: effectiveBlurSigma,
      tileMode: ui.TileMode.clamp,
    );
    return ui.ImageFilter.compose(outer: satFilter, inner: blurFilter);
  }
  return satFilter;
}

/// Paints the translucent frost wash, optional tint color, and dual opposing specular rim stroke.
void paintGlassOverlay({
  required Canvas canvas,
  required Rect rect,
  required double clampedRadius,
  required double baseTintAlpha,
  required Color? effectiveTintColor,
  required double specular,
  required Paint washPaint,
  required Paint rimPaint,
}) {
  washPaint.color = Color.fromRGBO(255, 255, 255, baseTintAlpha.clamp(0.0, 0.45));
  if (clampedRadius > 0.0) {
    final rrect = RRect.fromRectAndRadius(rect, Radius.circular(clampedRadius));
    canvas.drawRRect(rrect, washPaint);
    if (effectiveTintColor != null && effectiveTintColor.a > 0.0) {
      washPaint.color = effectiveTintColor;
      canvas.drawRRect(rrect, washPaint);
    }
  } else {
    canvas.drawRect(rect, washPaint);
    if (effectiveTintColor != null && effectiveTintColor.a > 0.0) {
      washPaint.color = effectiveTintColor;
      canvas.drawRect(rect, washPaint);
    }
  }
  paintGlassSpecularRim(canvas, rect, clampedRadius, specular, rimPaint);
}

/// Paints the dual opposing specular rim border highlight (top-left key, bottom-right fill).
void paintGlassSpecularRim(
  Canvas canvas,
  Rect rect,
  double radius,
  double specular,
  Paint rimPaint,
) {
  if (specular <= 0.01) return;
  final inset = rect.deflate(0.75);
  if (inset.width <= 0.0 || inset.height <= 0.0) return;
  rimPaint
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
    canvas.drawRRect(RRect.fromRectAndRadius(inset, Radius.circular(r)), rimPaint);
  } else {
    canvas.drawRect(inset, rimPaint);
  }
}

/// Converts a packed [Rgba] into a Flutter [Color].
Color rgbaToFlutterColor(Rgba c) => Color.fromARGB(c.a, c.r, c.g, c.b);

/// Converts a Flutter [Color] into a packed [Rgba].
Rgba flutterColorToRgba(Color c) {
  final r = (c.r * 255.0).round().clamp(0, 255);
  final g = (c.g * 255.0).round().clamp(0, 255);
  final b = (c.b * 255.0).round().clamp(0, 255);
  final a = (c.a * 255.0).round().clamp(0, 255);
  return Rgba((a << 24) | (b << 16) | (g << 8) | r);
}
