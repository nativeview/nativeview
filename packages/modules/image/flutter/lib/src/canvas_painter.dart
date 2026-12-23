/// Shared Flutter [Canvas] image painter for `nv.image`, used by both the standalone
/// [NvImage] widget and the [NvImageTablePainter] scene adapter.
library;

import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:nativeview_media_fit_dart/nativeview_media_fit_dart.dart';

/// Maps shared `NvImageSampling` + scale geometry to Flutter [FilterQuality].
FilterQuality resolveImageFilterQuality(
  int sampling, {
  required double srcW,
  required double srcH,
  required double dstW,
  required double dstH,
}) {
  final isExact = (srcW - dstW).abs() < 0.5 && (srcH - dstH).abs() < 0.5;
  final isMinifying = dstW < srcW || dstH < srcH;
  return switch (resolveSamplingMode(sampling, isExact: isExact, isMinifying: isMinifying)) {
    NvResolvedSampling.nearest => FilterQuality.none,
    NvResolvedSampling.linear => FilterQuality.low,
    NvResolvedSampling.trilinear => FilterQuality.medium,
    NvResolvedSampling.cubic => FilterQuality.high,
  };
}

/// Paints a decoded [ui.Image] into [rect] using shared [NvImagePlacement] framing, sampling,
/// optional [tint], and optional [borderRadius] clipping.
final class ImageCanvasPainter {
  final Paint _paint = Paint()..isAntiAlias = true;

  void paint({
    required Canvas canvas,
    required Rect rect,
    required ui.Image image,
    required NvFraming framing,
    int sampling = NvImageSampling.auto,
    Color? tint,
    double borderRadius = 0.0,
  }) {
    if (!rect.width.isFinite || !rect.height.isFinite || rect.width <= 0.0 || rect.height <= 0.0) {
      return;
    }
    final placement = NvImagePlacement.compute(
      NvMediaRect.fromLTWH(rect.left, rect.top, rect.width, rect.height),
      image.width.toDouble(),
      image.height.toDouble(),
      framing,
    );
    if (placement == null) {
      return;
    }
    final srcRect = Rect.fromLTWH(
      placement.srcRect.left,
      placement.srcRect.top,
      placement.srcRect.width,
      placement.srcRect.height,
    );
    final dstRect = Rect.fromLTWH(
      placement.dstRect.left,
      placement.dstRect.top,
      placement.dstRect.width,
      placement.dstRect.height,
    );
    _paint
      ..filterQuality = resolveImageFilterQuality(
        sampling,
        srcW: srcRect.width,
        srcH: srcRect.height,
        dstW: dstRect.width,
        dstH: dstRect.height,
      )
      ..colorFilter = tint != null ? ColorFilter.mode(tint, BlendMode.srcIn) : null;

    canvas.save();
    if (borderRadius > 0.0) {
      canvas.clipRRect(RRect.fromRectAndRadius(rect, Radius.circular(borderRadius)));
    } else {
      canvas.clipRect(rect);
    }
    canvas.drawImageRect(image, srcRect, dstRect, _paint);
    canvas.restore();
  }
}
