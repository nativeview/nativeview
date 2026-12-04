import 'dart:math' as math;

import 'nve_media_fit_values.generated.dart';

/// Pure-Dart axis-aligned rectangle (zero `dart:ui` / Flutter dependency).
final class NveMediaRect {
  const NveMediaRect.fromLTWH(this.left, this.top, this.width, this.height);

  final double left;
  final double top;
  final double width;
  final double height;

  double get right => left + width;
  double get bottom => top + height;

  @override
  bool operator ==(Object other) =>
      other is NveMediaRect &&
      other.left == left &&
      other.top == top &&
      other.width == width &&
      other.height == height;

  @override
  int get hashCode => Object.hash(left, top, width, height);

  @override
  String toString() => 'NveMediaRect($left, $top, $width, $height)';
}

/// Computes aspect-preserving target dimensions for scaling `(natW, natH)` down to `maxEdge`
/// (never upscaling; `maxEdge <= 0` returns `(natW, natH)`). Matches Rust `compute_scaled_dimensions`.
(int, int) computeScaledDimensions(int natW, int natH, int maxEdge) {
  if (maxEdge <= 0 || natW <= 0 || natH <= 0) {
    return (natW, natH);
  }
  final natMax = natW >= natH ? natW : natH;
  if (natMax <= maxEdge) {
    return (natW, natH);
  }
  int scaleAxis(int minor, int major) {
    final int scaled;
    if (major > 65535 || maxEdge > 65535) {
      final num = BigInt.from(minor) * BigInt.from(maxEdge) + BigInt.from(major ~/ 2);
      scaled = (num ~/ BigInt.from(major)).toInt();
    } else {
      scaled = ((minor * maxEdge) + (major ~/ 2)) ~/ major;
    }
    return scaled == 0 ? 1 : scaled;
  }

  if (natW >= natH) {
    return (maxEdge, scaleAxis(natH, natW));
  }
  return (scaleAxis(natW, natH), maxEdge);
}

/// Resolved sampling mode matching Rust `nve_media_fit::ResolvedSampling`.
enum NveResolvedSampling { nearest, linear, trilinear, cubic }

/// Resolves semantic [NveImageSampling] intent into a concrete sampling mode.
NveResolvedSampling resolveSamplingMode(
  int sampling, {
  required bool isExact,
  required bool isMinifying,
}) {
  if (sampling == NveImageSampling.nearest) return NveResolvedSampling.nearest;
  if (sampling == NveImageSampling.linear) return NveResolvedSampling.linear;
  if (isExact) return NveResolvedSampling.nearest;
  if (isMinifying) return NveResolvedSampling.trilinear;
  return sampling == NveImageSampling.high
      ? NveResolvedSampling.cubic
      : NveResolvedSampling.linear;
}

/// Exact source-crop and destination placement for painting an image into a box.
final class NveImagePlacement {
  const NveImagePlacement({required this.srcRect, required this.dstRect});

  final NveMediaRect srcRect;
  final NveMediaRect dstRect;

  /// Computes source and destination rectangles for `(imgW, imgH)` inside `dstBounds`
  /// under a generated [NveImageFit] constant (`cover`, `contain`, `fill`, `none`, `scaleDown`).
  static NveImagePlacement? compute(
    NveMediaRect dstBounds,
    double imgW,
    double imgH,
    int fit,
  ) {
    if (!dstBounds.left.isFinite ||
        !dstBounds.top.isFinite ||
        !dstBounds.width.isFinite ||
        !dstBounds.height.isFinite ||
        !imgW.isFinite ||
        !imgH.isFinite ||
        dstBounds.width <= 0.0 ||
        dstBounds.height <= 0.0 ||
        imgW <= 0.0 ||
        imgH <= 0.0) {
      return null;
    }
    final dw = dstBounds.width;
    final dh = dstBounds.height;
    final effectiveFit = fit == NveImageFit.scaleDown
        ? (imgW > dw || imgH > dh ? NveImageFit.contain : NveImageFit.none)
        : fit;

    final NveImagePlacement candidate;
    switch (effectiveFit) {
      case NveImageFit.fill:
        candidate = NveImagePlacement(
          srcRect: NveMediaRect.fromLTWH(0.0, 0.0, imgW, imgH),
          dstRect: dstBounds,
        );
      case NveImageFit.contain:
        final scale = math.min(dw / imgW, dh / imgH);
        final outW = math.max(0.0, imgW * scale);
        final outH = math.max(0.0, imgH * scale);
        candidate = NveImagePlacement(
          srcRect: NveMediaRect.fromLTWH(0.0, 0.0, imgW, imgH),
          dstRect: NveMediaRect.fromLTWH(
            dstBounds.left + (dw - outW) * 0.5,
            dstBounds.top + (dh - outH) * 0.5,
            outW,
            outH,
          ),
        );
      case NveImageFit.none:
        final unclippedLeft = dstBounds.left + (dw - imgW) * 0.5;
        final unclippedTop = dstBounds.top + (dh - imgH) * 0.5;
        final clipLeft = math.max(unclippedLeft, dstBounds.left);
        final clipTop = math.max(unclippedTop, dstBounds.top);
        final visW = math.min(unclippedLeft + imgW, dstBounds.right) - clipLeft;
        final visH = math.min(unclippedTop + imgH, dstBounds.bottom) - clipTop;
        if (!(visW > 0.0 && visH > 0.0) || !visW.isFinite || !visH.isFinite) return null;
        candidate = NveImagePlacement(
          srcRect: NveMediaRect.fromLTWH(
            (clipLeft - unclippedLeft).clamp(0.0, imgW).toDouble(),
            (clipTop - unclippedTop).clamp(0.0, imgH).toDouble(),
            math.min(visW, imgW),
            math.min(visH, imgH),
          ),
          dstRect: NveMediaRect.fromLTWH(clipLeft, clipTop, visW, visH),
        );
      case NveImageFit.cover:
      default:
        final scale = math.max(dw / imgW, dh / imgH);
        if (!scale.isFinite || scale <= 0.0) return null;
        final srcW = (dw / scale).clamp(0.0, imgW).toDouble();
        final srcH = (dh / scale).clamp(0.0, imgH).toDouble();
        candidate = NveImagePlacement(
          srcRect: NveMediaRect.fromLTWH((imgW - srcW) * 0.5, (imgH - srcH) * 0.5, srcW, srcH),
          dstRect: dstBounds,
        );
    }
    final s = candidate.srcRect;
    final d = candidate.dstRect;
    if (!s.left.isFinite ||
        !s.top.isFinite ||
        !s.width.isFinite ||
        !s.height.isFinite ||
        !d.left.isFinite ||
        !d.top.isFinite ||
        !d.width.isFinite ||
        !d.height.isFinite) {
      return null;
    }
    return candidate;
  }

  /// Computes unclipped destination rect relative to `(0, 0, dw, dh)` for natural `(nw, nh)`.
  static NveMediaRect? unclippedDestRect(
    double dw,
    double dh,
    double nw,
    double nh,
    int fit,
  ) {
    if (!dw.isFinite ||
        !dh.isFinite ||
        !nw.isFinite ||
        !nh.isFinite ||
        dw <= 0.0 ||
        dh <= 0.0 ||
        nw <= 0.0 ||
        nh <= 0.0) {
      return null;
    }
    final (double w, double h) = switch (fit) {
      NveImageFit.fill => (dw, dh),
      NveImageFit.contain => () {
          final s = math.min(dw / nw, dh / nh);
          return (nw * s, nh * s);
        }(),
      NveImageFit.none => (nw, nh),
      NveImageFit.scaleDown => () {
          final s = math.min(math.min(dw / nw, dh / nh), 1.0);
          return (nw * s, nh * s);
        }(),
      _ => () {
          final s = math.max(dw / nw, dh / nh);
          return (nw * s, nh * s);
        }(),
    };
    final x = (dw - w) * 0.5;
    final y = (dh - h) * 0.5;
    if (!x.isFinite || !y.isFinite || !w.isFinite || !h.isFinite) return null;
    return NveMediaRect.fromLTWH(x, y, w, h);
  }
}
