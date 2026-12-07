/// 2D affine surface transforms (matching `Transform2D::to_surface_matrix_2d`) and CSS box-shadow /
/// gradient painting over `nv.res.box_shadows` and `nv.res.background_fill` flat resources.
library;

import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:nativeview_host/nativeview_host.dart';

import 'scene_style.dart';

/// Computes `M = T(origin) * T(tx, ty) * S(sx, sy) * R(deg) * T(-origin)` for [rect].
NvAffine2D nvSurfaceTransformMatrix(TableReader tf, int row, Rect rect) => nvAffineFromTransform(
      translateX: tf.f32(row, TransformTable.translateX),
      translateY: tf.f32(row, TransformTable.translateY),
      scaleX: tf.f32(row, TransformTable.scaleX),
      scaleY: tf.f32(row, TransformTable.scaleY),
      rotateDeg: tf.f32(row, TransformTable.rotateDeg),
      originX: tf.f32(row, TransformTable.originX),
      originY: tf.f32(row, TransformTable.originY),
      left: rect.left,
      top: rect.top,
      width: rect.width,
      height: rect.height,
    );

/// Axis-aligned bounding box of [r] mapped by [m].
Rect nvTransformRectBounds(NvAffine2D m, Rect r) {
  final (l, t, rt, b) = nvTransformBounds(m, r.left, r.top, r.right, r.bottom);
  return Rect.fromLTRB(l, t, rt, b);
}

/// Inverse-maps [point] through node [row]'s transform for [rect], or `null` when singular.
Offset? nvInverseTransformPoint(TableReader tf, int row, Rect rect, Offset point) {
  final inv = nvInverseAffinePoint(nvSurfaceTransformMatrix(tf, row, rect), point.dx, point.dy);
  return inv == null ? null : Offset(inv.$1, inv.$2);
}

/// Reusable zero-per-node-`Paint` helper for outer/inset box shadows and gradient fills.
final class NvSceneEffectsPainter {
  final Paint _shadow = Paint()..isAntiAlias = true;
  final Paint _grad = Paint()..isAntiAlias = true;

  void paintOuterShadows(Canvas canvas, Rect rect, RRect rrect, double radius, NvBoxShadowsView shadows) {
    for (var i = shadows.length - 1; i >= 0; i--) {
      if (shadows.inset(i)) continue;
      final rgba = shadows.color(i);
      if ((rgba >>> 24) == 0) continue;
      final sh = nvBoxShadowShape(
        offsetX: shadows.offsetX(i),
        offsetY: shadows.offsetY(i),
        spreadRadius: shadows.spreadRadius(i),
        inset: false,
        width: rect.width,
        height: rect.height,
        radius: radius,
      );
      if (sh.width <= 0 || sh.height <= 0) continue;
      final blur = shadows.blurRadius(i);
      final sigma = blur > 0.5 ? blur * nvBoxShadowSigmaPerBlur : 0.0;
      final shapeRect = Rect.fromLTWH(rect.left + sh.x, rect.top + sh.y, sh.width, sh.height);
      final sr = math.min(sh.radius, math.min(sh.width, sh.height) * 0.5);
      final shapeRRect = RRect.fromRectAndRadius(shapeRect, Radius.circular(sr));
      final reach = sigma * 3.0 + 2.0;
      final outerClip = shapeRect.inflate(reach).expandToInclude(rect);
      final outside = Path()
        ..fillType = PathFillType.evenOdd
        ..addRect(outerClip)
        ..addRRect(rrect);
      canvas.save();
      canvas.clipPath(outside);
      _shadow
        ..color = nvColor(rgba)
        ..maskFilter = sigma > 0 ? MaskFilter.blur(BlurStyle.normal, sigma) : null;
      canvas.drawRRect(shapeRRect, _shadow);
      _shadow.maskFilter = null;
      canvas.restore();
    }
  }

  void paintBackgroundFill(Canvas canvas, Rect rect, RRect rrect, NvBackgroundFillView fill, Paint solid) {
    switch (fill.kind) {
      case NvBackgroundFillKind.solid:
        if ((fill.solidColor >>> 24) != 0) canvas.drawRRect(rrect, solid..color = nvColor(fill.solidColor));
      case NvBackgroundFillKind.linear:
        final stops = fill.stops;
        if (stops.isEmpty) return;
        if (stops.length == 1) {
          final c = stops.color(0);
          if ((c >>> 24) != 0) canvas.drawRRect(rrect, solid..color = nvColor(c));
          return;
        }
        final norm = stops.normalized();
        final ep = fill.linearEndpoints(rect.left, rect.top, rect.width, rect.height);
        _grad.shader = ui.Gradient.linear(
          Offset(ep.x0, ep.y0),
          Offset(ep.x1, ep.y1),
          [for (final s in norm) nvColor(s.$2)],
          [for (final s in norm) s.$1],
          TileMode.clamp,
        );
        canvas.drawRRect(rrect, _grad);
        _grad.shader = null;
      case NvBackgroundFillKind.radial:
        final stops = fill.stops;
        if (stops.isEmpty) return;
        if (stops.length == 1) {
          final c = stops.color(0);
          if ((c >>> 24) != 0) canvas.drawRRect(rrect, solid..color = nvColor(c));
          return;
        }
        final norm = stops.normalized();
        final g = fill.radialGeometry(rect.left, rect.top, rect.width, rect.height);
        if (g.rx <= 1e-6 || g.ry <= 1e-6) {
          final c = norm.last.$2;
          if ((c >>> 24) != 0) canvas.drawRRect(rrect, solid..color = nvColor(c));
          return;
        }
        final r = math.max(g.rx, g.ry);
        Float64List? m4;
        if ((g.rx - g.ry).abs() > 1e-4 && r > 0) {
          final sx = g.rx / r, sy = g.ry / r;
          m4 = Float64List.fromList(<double>[
            sx, 0, 0, 0, //
            0, sy, 0, 0, //
            0, 0, 1, 0, //
            g.cx * (1.0 - sx), g.cy * (1.0 - sy), 0, 1,
          ]);
        }
        _grad.shader = ui.Gradient.radial(
          Offset(g.cx, g.cy),
          r,
          [for (final s in norm) nvColor(s.$2)],
          [for (final s in norm) s.$1],
          TileMode.clamp,
          m4,
        );
        canvas.drawRRect(rrect, _grad);
        _grad.shader = null;
    }
  }

  void paintInsetShadows(Canvas canvas, Rect rect, double radius, double borderWidth, NvBoxShadowsView shadows) {
    final bw = borderWidth.isFinite ? math.max(0.0, borderWidth) : 0.0;
    final innerW = rect.width - 2.0 * bw, innerH = rect.height - 2.0 * bw;
    if (innerW <= 0 || innerH <= 0) return;
    final innerRect = Rect.fromLTWH(rect.left + bw, rect.top + bw, innerW, innerH);
    final safeR = radius.isFinite ? math.max(0.0, radius) : 0.0;
    final innerR = math.max(0.0, safeR - bw).clamp(0.0, math.min(innerW, innerH) * 0.5).toDouble();
    final paddingRRect = RRect.fromRectAndRadius(innerRect, Radius.circular(innerR));

    for (var i = shadows.length - 1; i >= 0; i--) {
      if (!shadows.inset(i)) continue;
      final rgba = shadows.color(i);
      if ((rgba >>> 24) == 0) continue;
      final blur = shadows.blurRadius(i);
      final sigma = blur > 0.5 ? blur * nvBoxShadowSigmaPerBlur : 0.0;
      final margin = sigma > 0 ? sigma * 4.0 + 2.0 : 1.0;
      final sh = nvBoxShadowShape(
        offsetX: shadows.offsetX(i),
        offsetY: shadows.offsetY(i),
        spreadRadius: shadows.spreadRadius(i),
        inset: true,
        width: innerW,
        height: innerH,
        radius: innerR,
      );
      if (sh.width <= 0 || sh.height <= 0) {
        _shadow
          ..color = nvColor(rgba)
          ..maskFilter = null;
        canvas.drawRRect(paddingRRect, _shadow);
        continue;
      }
      final holeRect = Rect.fromLTWH(innerRect.left + sh.x, innerRect.top + sh.y, sh.width, sh.height);
      if (holeRect.left >= innerRect.right + margin ||
          holeRect.right <= innerRect.left - margin ||
          holeRect.top >= innerRect.bottom + margin ||
          holeRect.bottom <= innerRect.top - margin) {
        _shadow
          ..color = nvColor(rgba)
          ..maskFilter = null;
        canvas.drawRRect(paddingRRect, _shadow);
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
      canvas.clipRRect(paddingRRect);
      _shadow
        ..color = nvColor(rgba)
        ..maskFilter = sigma > 0 ? MaskFilter.blur(BlurStyle.normal, sigma) : null;
      canvas.drawDRRect(
        RRect.fromRectXY(outerRect, 0, 0),
        RRect.fromRectAndRadius(holeRect, Radius.circular(holeR)),
        _shadow,
      );
      _shadow.maskFilter = null;
      canvas.restore();
    }
  }
}
