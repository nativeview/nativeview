/// Pure-Dart image-cache policy helpers matching Rust `nativeview_image::policy`.
library;

import 'dart:math' as math;

import 'package:nativeview_media_fit_dart/nativeview_media_fit_dart.dart' show NvImageFit;

import 'nv_image_cache_policy.generated.dart' show NvImageCachePolicy;

/// Default concurrent decode job limit (single-sourced from `IMAGE_CACHE_POLICY`).
const int nvDefaultMaxPendingDecodeJobs = NvImageCachePolicy.maxPendingDecodeJobs;

/// Default failed-decode retry backoff in milliseconds (`IMAGE_CACHE_POLICY`).
const int nvDefaultFailedDecodeRetryMs = NvImageCachePolicy.failedDecodeRetryMs;

/// Snaps [maxEdgePx] up to the smallest half-octave bucket in [NvImageCachePolicy.imageDecodeBuckets],
/// or `0` (natural/uncapped) when [maxEdgePx] exceeds the largest bucket.
int quantizeDecodeBucket(int maxEdgePx) {
  final buckets = NvImageCachePolicy.imageDecodeBuckets;
  if (maxEdgePx <= 0) {
    return buckets.first;
  }
  for (var i = 0; i < buckets.length; i++) {
    final b = buckets[i];
    if (b >= maxEdgePx) {
      return b;
    }
  }
  return 0;
}

/// Computes the quantized max-edge decode bucket (`0` = natural size) required to draw a
/// `(natW, natH)` image into physical destination `(dstWPx, dstHPx)` under [fit].
int computeDecodeBucket(int natW, int natH, double dstWPx, double dstHPx, int fit) {
  if (natW <= 0 || natH <= 0 || !dstWPx.isFinite || !dstHPx.isFinite || dstWPx <= 0.0 || dstHPx <= 0.0) {
    return 0;
  }
  final natMax = natW >= natH ? natW : natH;
  if (natMax <= NvImageCachePolicy.smallIconNaturalThresholdPx) {
    return 0;
  }
  final nw = natW.toDouble();
  final nh = natH.toDouble();
  final double scale;
  switch (fit) {
    case NvImageFit.none:
      scale = 1.0;
    case NvImageFit.cover:
    case NvImageFit.fill:
      scale = math.min(math.max(dstWPx / nw, dstHPx / nh), 1.0);
    case NvImageFit.contain:
    case NvImageFit.scaleDown:
    default:
      scale = math.min(math.min(dstWPx / nw, dstHPx / nh), 1.0);
  }
  if (scale >= 1.0) {
    return 0;
  }
  final neededMax = math.max((natMax * scale).ceil(), 1);
  if (neededMax >= natMax) {
    return 0;
  }
  final bucket = quantizeDecodeBucket(neededMax);
  return (bucket == 0 || bucket >= natMax) ? 0 : bucket;
}

/// Returns whether an inline encoded image payload qualifies for synchronous decode under
/// `IMAGE_CACHE_POLICY` (`encodedBytes <= syncInlineDecodeMaxBytes` and small natural dimensions).
bool isSyncInlineDecodeCandidate(int encodedBytes, int maxNaturalEdgePx) =>
    encodedBytes > 0 &&
    encodedBytes <= NvImageCachePolicy.syncInlineDecodeMaxBytes &&
    maxNaturalEdgePx > 0 &&
    maxNaturalEdgePx <= NvImageCachePolicy.smallIconNaturalThresholdPx;
