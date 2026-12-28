/// Outer and inset CSS box-shadow painting for [NvSceneEffectsPainter], supporting
/// `Visual::border_shape`, circular `border_radius`, and `CornerCurve::Continuous` G2 squircles.
library;

import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' show BlurStyle, Canvas, MaskFilter, Offset, Paint, Path, PathFillType, RRect, Radius, Rect;

import 'package:nativeview_host/nativeview_host.dart';

import 'scene_effects.dart' show NvBoxShapePaths, nvBoxPath;
import 'scene_style.dart';

Path _evenOddRectMinus(Path scratch, Rect outer, Path hole) => scratch
  ..reset()
  ..fillType = PathFillType.evenOdd
  ..addRect(outer)
  ..addPath(hole, Offset.zero);

/// Paints outer drop shadows (back to front) for `border_shape`, G2 continuous squircles, or circular RRects.
void nvPaintOuterShadows(
  Canvas canvas,
  Rect rect,
  RRect rrect,
  double radius,
  NvBoxShadowsView shadows, {
  required Paint shadowPaint,
  required Path scratch,
  required NvBoxShapePaths shapes,
  bool continuous = false,
  Path? shapePath,
  Uint8List? shapeBytes,
  NvBoxShapeResolver? boxShapes,
}) {
  if (shapePath != null && shapeBytes != null && boxShapes != null) {
    for (var i = shadows.shadowCount - 1; i >= 0; i--) {
      if (shadows.shadowInset(i)) continue;
      final rgba = shadows.shadowColor(i);
      if ((rgba >>> 24) == 0) continue;
      final blur = shadows.shadowBlurRadius(i);
      final sigma = blur > 0.5 ? blur * nvBoxShadowSigmaPerBlur : 0.0;
      final shadowPath = shapes.resolve(
        boxShapes,
        shapeBytes,
        rect.shift(Offset(shadows.shadowOffsetX(i), shadows.shadowOffsetY(i))),
        insetPx: -shadows.shadowSpreadRadius(i),
      );
      if (shadowPath == null) continue;
      final reach = sigma * 3.0 + 2.0;
      final outerClip = shadowPath.getBounds().inflate(reach).expandToInclude(rect);
      canvas.save();
      canvas.clipPath(_evenOddRectMinus(scratch, outerClip, shapePath));
      shadowPaint
        ..color = nvColor(rgba)
        ..maskFilter = sigma > 0 ? MaskFilter.blur(BlurStyle.normal, sigma) : null;
      canvas.drawPath(shadowPath, shadowPaint);
      shadowPaint.maskFilter = null;
      canvas.restore();
    }
    return;
  }

  final useContinuous = continuous && radius > 0.0;
  Path? bodyPath;
  for (var i = shadows.shadowCount - 1; i >= 0; i--) {
    if (shadows.shadowInset(i)) continue;
    final rgba = shadows.shadowColor(i);
    if ((rgba >>> 24) == 0) continue;
    final sh = nvBoxShadowShape(
      offsetX: shadows.shadowOffsetX(i),
      offsetY: shadows.shadowOffsetY(i),
      spreadRadius: shadows.shadowSpreadRadius(i),
      inset: false,
      width: rect.width,
      height: rect.height,
      radius: radius,
    );
    if (sh.width <= 0 || sh.height <= 0) continue;
    final blur = shadows.shadowBlurRadius(i);
    final sigma = blur > 0.5 ? blur * nvBoxShadowSigmaPerBlur : 0.0;
    final shapeRect = Rect.fromLTWH(rect.left + sh.x, rect.top + sh.y, sh.width, sh.height);
    final sr = math.min(sh.radius, math.min(sh.width, sh.height) * 0.5);
    final reach = sigma * 3.0 + 2.0;
    final outerClip = shapeRect.inflate(reach).expandToInclude(rect);
    canvas.save();
    shadowPaint
      ..color = nvColor(rgba)
      ..maskFilter = sigma > 0 ? MaskFilter.blur(BlurStyle.normal, sigma) : null;
    if (useContinuous) {
      bodyPath ??= nvBoxPath(rect, radius, true);
      canvas.clipPath(_evenOddRectMinus(scratch, outerClip, bodyPath));
      canvas.drawPath(nvBoxPath(shapeRect, sr, true), shadowPaint);
    } else {
      scratch
        ..reset()
        ..fillType = PathFillType.evenOdd
        ..addRect(outerClip)
        ..addRRect(rrect);
      canvas.clipPath(scratch);
      canvas.drawRRect(RRect.fromRectAndRadius(shapeRect, Radius.circular(sr)), shadowPaint);
    }
    shadowPaint.maskFilter = null;
    canvas.restore();
  }
}

/// Paints inset shadows inside the border-inset padding box for `border_shape`, G2 continuous squircles, or circular RRects.
void nvPaintInsetShadows(
  Canvas canvas,
  Rect rect,
  double radius,
  double borderWidth,
  NvBoxShadowsView shadows, {
  required Paint shadowPaint,
  required Path scratch,
  required NvBoxShapePaths shapes,
  bool continuous = false,
  Path? innerShapePath,
  Uint8List? shapeBytes,
  NvBoxShapeResolver? boxShapes,
}) {
  final bw = borderWidth.isFinite ? math.max(0.0, borderWidth) : 0.0;
  if (innerShapePath != null && shapeBytes != null && boxShapes != null) {
    for (var i = shadows.shadowCount - 1; i >= 0; i--) {
      if (!shadows.shadowInset(i)) continue;
      final rgba = shadows.shadowColor(i);
      if ((rgba >>> 24) == 0) continue;
      final blur = shadows.shadowBlurRadius(i);
      final sigma = blur > 0.5 ? blur * nvBoxShadowSigmaPerBlur : 0.0;
      final holePath = shapes.resolve(
        boxShapes,
        shapeBytes,
        rect.shift(Offset(shadows.shadowOffsetX(i), shadows.shadowOffsetY(i))),
        insetPx: bw + shadows.shadowSpreadRadius(i),
      );
      canvas.save();
      canvas.clipPath(innerShapePath);
      if (holePath == null) {
        shadowPaint
          ..color = nvColor(rgba)
          ..maskFilter = null;
        canvas.drawPath(innerShapePath, shadowPaint);
      } else {
        final outset = sigma * 4.0 + 4.0;
        final outerRect = rect.expandToInclude(holePath.getBounds()).inflate(outset);
        shadowPaint
          ..color = nvColor(rgba)
          ..maskFilter = sigma > 0 ? MaskFilter.blur(BlurStyle.normal, sigma) : null;
        canvas.drawPath(_evenOddRectMinus(scratch, outerRect, holePath), shadowPaint);
        shadowPaint.maskFilter = null;
      }
      canvas.restore();
    }
    return;
  }

  final innerW = rect.width - 2.0 * bw, innerH = rect.height - 2.0 * bw;
  if (innerW <= 0 || innerH <= 0) return;
  final innerRect = Rect.fromLTWH(rect.left + bw, rect.top + bw, innerW, innerH);
  final safeR = radius.isFinite ? math.max(0.0, radius) : 0.0;
  final innerR = math.max(0.0, safeR - bw).clamp(0.0, math.min(innerW, innerH) * 0.5).toDouble();
  final useContinuous = continuous && innerR > 0.0;
  final paddingRRect = useContinuous ? null : RRect.fromRectAndRadius(innerRect, Radius.circular(innerR));
  Path? paddingPath;

  for (var i = shadows.shadowCount - 1; i >= 0; i--) {
    if (!shadows.shadowInset(i)) continue;
    final rgba = shadows.shadowColor(i);
    if ((rgba >>> 24) == 0) continue;
    final blur = shadows.shadowBlurRadius(i);
    final sigma = blur > 0.5 ? blur * nvBoxShadowSigmaPerBlur : 0.0;
    final margin = sigma > 0 ? sigma * 4.0 + 2.0 : 1.0;
    final sh = nvBoxShadowShape(
      offsetX: shadows.shadowOffsetX(i),
      offsetY: shadows.shadowOffsetY(i),
      spreadRadius: shadows.shadowSpreadRadius(i),
      inset: true,
      width: innerW,
      height: innerH,
      radius: innerR,
    );
    void fillSolid() {
      shadowPaint
        ..color = nvColor(rgba)
        ..maskFilter = null;
      if (useContinuous) {
        paddingPath ??= nvBoxPath(innerRect, innerR, true);
        canvas.drawPath(paddingPath!, shadowPaint);
      } else {
        canvas.drawRRect(paddingRRect!, shadowPaint);
      }
    }
    if (sh.width <= 0 || sh.height <= 0) {
      fillSolid();
      continue;
    }
    final holeRect = Rect.fromLTWH(innerRect.left + sh.x, innerRect.top + sh.y, sh.width, sh.height);
    if (holeRect.left >= innerRect.right + margin ||
        holeRect.right <= innerRect.left - margin ||
        holeRect.top >= innerRect.bottom + margin ||
        holeRect.bottom <= innerRect.top - margin) {
      fillSolid();
      continue;
    }
    final holeR = math.min(sh.radius, math.min(sh.width, sh.height) * 0.5);
    final cover = math.min(
      math.min(innerRect.left - holeRect.left, innerRect.top - holeRect.top),
      math.min(holeRect.right - innerRect.right, holeRect.bottom - innerRect.bottom),
    );
    if (cover >= margin && holeR <= innerR + cover + 1e-4) continue;
    final outset = sigma * 4.0 + 4.0;
    final outerRect = innerRect.expandToInclude(holeRect).inflate(outset);
    canvas.save();
    shadowPaint
      ..color = nvColor(rgba)
      ..maskFilter = sigma > 0 ? MaskFilter.blur(BlurStyle.normal, sigma) : null;
    if (useContinuous) {
      paddingPath ??= nvBoxPath(innerRect, innerR, true);
      canvas.clipPath(paddingPath!);
      canvas.drawPath(_evenOddRectMinus(scratch, outerRect, nvBoxPath(holeRect, holeR, true)), shadowPaint);
    } else {
      canvas.clipRRect(paddingRRect!);
      canvas.drawDRRect(
        RRect.fromRectXY(outerRect, 0, 0),
        RRect.fromRectAndRadius(holeRect, Radius.circular(holeR)),
        shadowPaint,
      );
    }
    shadowPaint.maskFilter = null;
    canvas.restore();
  }
}
