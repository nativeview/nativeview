import 'dart:math' as math;

import 'nv_media_fit_values.generated.dart';

/// Pure-Dart axis-aligned rectangle (zero `dart:ui` / Flutter dependency).
final class NvMediaRect {
  const NvMediaRect.fromLTWH(this.left, this.top, this.width, this.height);

  final double left;
  final double top;
  final double width;
  final double height;

  double get right => left + width;
  double get bottom => top + height;

  @override
  bool operator ==(Object other) =>
      other is NvMediaRect &&
      other.left == left &&
      other.top == top &&
      other.width == width &&
      other.height == height;

  @override
  int get hashCode => Object.hash(left, top, width, height);

  @override
  String toString() => 'NvMediaRect($left, $top, $width, $height)';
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

/// Resolved sampling mode matching Rust `nativeview_media_fit::ResolvedSampling`.
enum NvResolvedSampling { nearest, linear, trilinear, cubic }

/// Resolves semantic [NvImageSampling] intent into a concrete sampling mode.
NvResolvedSampling resolveSamplingMode(
  int sampling, {
  required bool isExact,
  required bool isMinifying,
}) {
  if (sampling == NvImageSampling.nearest) return NvResolvedSampling.nearest;
  if (sampling == NvImageSampling.linear) return NvResolvedSampling.linear;
  if (isExact) return NvResolvedSampling.nearest;
  if (isMinifying) return NvResolvedSampling.trilinear;
  return sampling == NvImageSampling.high
      ? NvResolvedSampling.cubic
      : NvResolvedSampling.linear;
}

/// Alignment fractions of fitted content in its box (CSS `object-position`; mirror of Rust `ObjectPosition`).
final class NvObjectPosition {
  const NvObjectPosition(this.x, this.y);

  static const center = NvObjectPosition(0.5, 0.5);

  final double x;
  final double y;

  /// `this` with non-finite components centered.
  NvObjectPosition get sanitized => NvObjectPosition(x.isFinite ? x : 0.5, y.isFinite ? y : 0.5);

  @override
  bool operator ==(Object other) => other is NvObjectPosition && other.x == x && other.y == y;

  @override
  int get hashCode => Object.hash(x, y);

  @override
  String toString() => 'NvObjectPosition($x, $y)';
}

/// Framed part of the content as fractions of its natural size (CSS `object-view-box`; mirror of Rust `ViewBox`).
final class NvViewBox {
  const NvViewBox(this.x, this.y, this.w, this.h);

  static const full = NvViewBox(0, 0, 1, 1);

  final double x;
  final double y;
  final double w;
  final double h;

  bool get _isFinite => x.isFinite && y.isFinite && w.isFinite && h.isFinite;

  /// Whether `this` frames the whole content (exactly [full], or any non-finite component).
  bool get isFull => this == full || !_isFinite;

  /// Framed pixel rect of `(natW, natH)` content; `null` when it frames nothing.
  NvMediaRect? resolve(double natW, double natH) {
    final vb = _isFinite ? this : full;
    final r = NvMediaRect.fromLTWH(vb.x * natW, vb.y * natH, vb.w * natW, vb.h * natH);
    if (!r.left.isFinite || !r.top.isFinite || !r.width.isFinite || !r.height.isFinite) return null;
    return r.width > 0 && r.height > 0 ? r : null;
  }

  /// Decoder target so the framed part fills `(dstW, dstH)` at full resolution.
  (double, double) decodeTarget(double dstW, double dstH) {
    if (isFull || !(w > 0 && h > 0)) return (dstW, dstH);
    return (dstW / math.min(w, 1.0), dstH / math.min(h, 1.0));
  }

  @override
  bool operator ==(Object other) =>
      other is NvViewBox && other.x == x && other.y == y && other.w == w && other.h == h;

  @override
  int get hashCode => Object.hash(x, y, w, h);

  @override
  String toString() => 'NvViewBox($x, $y, $w, $h)';
}

/// Fit + position + view box (mirror of Rust `Framing`); [fit] is a generated [NvImageFit] constant.
final class NvFraming {
  const NvFraming(this.fit, {this.position = NvObjectPosition.center, this.viewBox = NvViewBox.full});

  final int fit;
  final NvObjectPosition position;
  final NvViewBox viewBox;

  /// Whole content, centered: expressible by a platform's built-in scale mode alone.
  bool get isPlain => viewBox.isFull && position.sanitized == NvObjectPosition.center;

  (double, double) _fittedSize(double bw, double bh, double cw, double ch) {
    switch (fit) {
      case NvImageFit.fill:
        return (bw, bh);
      case NvImageFit.contain:
        final s = math.min(bw / cw, bh / ch);
        return (cw * s, ch * s);
      case NvImageFit.none:
        return (cw, ch);
      case NvImageFit.scaleDown:
        final s = math.min(math.min(bw / cw, bh / ch), 1.0);
        return (cw * s, ch * s);
      case NvImageFit.cover:
      default:
        final s = math.max(bw / cw, bh / ch);
        return (cw * s, ch * s);
    }
  }

  @override
  bool operator ==(Object other) =>
      other is NvFraming && other.fit == fit && other.position == position && other.viewBox == viewBox;

  @override
  int get hashCode => Object.hash(fit, position, viewBox);

  @override
  String toString() => 'NvFraming($fit, $position, $viewBox)';
}

/// Smallest visible extent [NvImagePlacement.compute] draws (mirror of Rust `MIN_VISIBLE`).
const double nvMinVisible = 1e-4;

/// Where framed content lands in its box (mirror of Rust `ImagePlacement`): draw [srcRect] into
/// [dstRect], or the whole image into [imageRect] clipped to [dstRect].
final class NvImagePlacement {
  const NvImagePlacement({required this.srcRect, required this.dstRect, required this.imageRect});

  final NvMediaRect srcRect;
  final NvMediaRect dstRect;
  final NvMediaRect imageRect;

  /// Frames an `(imgW, imgH)` image into [dstBounds] (mirror of Rust `compute_placement`).
  static NvImagePlacement? compute(NvMediaRect dstBounds, double imgW, double imgH, NvFraming framing) {
    final b = dstBounds;
    if (![b.left, b.top, b.width, b.height, imgW, imgH].every((v) => v.isFinite) ||
        b.width <= 0 ||
        b.height <= 0 ||
        imgW <= 0 ||
        imgH <= 0) {
      return null;
    }
    final c = framing.viewBox.resolve(imgW, imgH);
    if (c == null) return null;
    final (fw, fh) = framing._fittedSize(b.width, b.height, c.width, c.height);
    final pos = framing.position.sanitized;
    final ux = b.left + (b.width - fw) * pos.x;
    final uy = b.top + (b.height - fh) * pos.y;
    final sx = fw / c.width;
    final sy = fh / c.height;
    final image = NvMediaRect.fromLTWH(ux - c.left * sx, uy - c.top * sy, imgW * sx, imgH * sy);
    final x0 = math.max(math.max(b.left, ux), image.left);
    final y0 = math.max(math.max(b.top, uy), image.top);
    final x1 = math.min(math.min(b.right, ux + fw), image.right);
    final y1 = math.min(math.min(b.bottom, uy + fh), image.bottom);
    final visW = x1 - x0;
    final visH = y1 - y0;
    if (!(visW > nvMinVisible && visH > nvMinVisible)) return null;
    final srcX = math.min(math.max((x0 - image.left) / sx, 0.0), imgW);
    final srcY = math.min(math.max((y0 - image.top) / sy, 0.0), imgH);
    final src = NvMediaRect.fromLTWH(
      srcX,
      srcY,
      math.min(math.max(visW / sx, 0.0), imgW - srcX),
      math.min(math.max(visH / sy, 0.0), imgH - srcY),
    );
    final dst = NvMediaRect.fromLTWH(x0, y0, visW, visH);
    final all = [src, dst, image].expand((r) => [r.left, r.top, r.width, r.height]);
    if (!all.every((v) => v.isFinite) || !(src.width > 0 && src.height > 0)) return null;
    return NvImagePlacement(srcRect: src, dstRect: dst, imageRect: image);
  }

  @override
  bool operator ==(Object other) =>
      other is NvImagePlacement && other.srcRect == srcRect && other.dstRect == dstRect && other.imageRect == imageRect;

  @override
  int get hashCode => Object.hash(srcRect, dstRect, imageRect);

  @override
  String toString() => 'NvImagePlacement(src: $srcRect, dst: $dstRect, image: $imageRect)';
}
