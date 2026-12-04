/// Opt-in [NveTableLayerPainter] for `nve.blur_surface` ([BlurSurfaceTable]) emitting composited
/// [BackdropFilterLayer] Gaussian blur + optional tint overlays in exact scene Z-order.
library;

import 'dart:ui' as ui;

import 'package:flutter/foundation.dart' show Listenable;
import 'package:flutter/rendering.dart';
import 'package:nve_blur_dart/nve_blur_dart.dart';
import 'package:nve_flutter/nve_flutter.dart';

/// `nve.blur_surface` (`packages/modules/blur`): emits a [BackdropFilterLayer] with
/// `ui.ImageFilter.blur` inside the clip already pushed by [NveScenePainter] (respecting `rect`
/// and `VisualTable.borderRadius`), followed by any optional `tint` overlay.
final class NveBlurTableLayerPainter implements NveTableLayerPainter {
  NveBlurTableLayerPainter();

  final Paint _tintPaint = Paint()
    ..style = PaintingStyle.fill
    ..isAntiAlias = true;

  @override
  Key64 get tableKey => BlurSurfaceTable.key;

  @override
  Listenable? get repaint => null;

  @override
  void paintLayer(
    PaintingContext context,
    NvePaintContext ctx,
    TableReader table,
    int row,
    int index,
    Rect rect,
    double radius,
  ) {
    if (!rect.width.isFinite || !rect.height.isFinite || rect.width <= 0.0 || rect.height <= 0.0) {
      return;
    }
    final material = table.enumValue(row, BlurSurfaceTable.material);
    final intensity = table.f32(row, BlurSurfaceTable.intensity);
    final sigma = nveBlurSigma(material, intensity);
    final tint = table.optColor(row, BlurSurfaceTable.tint);
    final hasTint = tint != null && tint.a > 0;

    if (sigma > 0.0) {
      context.pushLayer(
        BackdropFilterLayer(
          filter: ui.ImageFilter.blur(sigmaX: sigma, sigmaY: sigma, tileMode: ui.TileMode.clamp),
        ),
        (inner, _) {
          if (hasTint) {
            _tintPaint.color = nveColor(tint.packed);
            inner.canvas.drawRect(rect, _tintPaint);
          }
        },
        Offset.zero,
      );
    } else if (hasTint) {
      _tintPaint.color = nveColor(tint.packed);
      context.canvas.drawRect(rect, _tintPaint);
    }
  }
}
