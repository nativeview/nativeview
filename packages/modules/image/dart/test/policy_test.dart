import 'package:nativeview_image_dart/nativeview_image_dart.dart';
import 'package:test/test.dart';

void main() {
  group('IMAGE_CACHE_POLICY Dart helpers', () {
    test('quantizeDecodeBucket matches Rust half-octave boundaries', () {
      expect(quantizeDecodeBucket(0), 32);
      expect(quantizeDecodeBucket(32), 32);
      expect(quantizeDecodeBucket(33), 64);
      expect(quantizeDecodeBucket(4096), 4096);
      expect(quantizeDecodeBucket(4097), 0);
      for (final b in NvImageCachePolicy.imageDecodeBuckets) {
        expect(quantizeDecodeBucket(b), b);
      }
    });

    test('computeDecodeBucket skips small icons and downscales large sources', () {
      // Icons <= smallIconNaturalThresholdPx (256) never downscale.
      expect(computeDecodeBucket(256, 256, 32, 32, NvImageFit.contain), 0);
      // Large source into small box snaps up to half-octave bucket.
      expect(computeDecodeBucket(2000, 1000, 200, 200, NvImageFit.contain), 256);
      expect(computeDecodeBucket(2000, 1000, 200, 200, NvImageFit.cover), 512);
      // ImageFit.none never downscales.
      expect(computeDecodeBucket(2000, 1000, 200, 200, NvImageFit.none), 0);
      // Non-finite or non-positive destination returns natural (0).
      expect(computeDecodeBucket(2000, 1000, double.nan, 200, NvImageFit.contain), 0);
      expect(computeDecodeBucket(2000, 1000, 0, 200, NvImageFit.contain), 0);
    });

    test('isSyncInlineDecodeCandidate enforces byte and small-icon thresholds', () {
      expect(isSyncInlineDecodeCandidate(NvImageCachePolicy.syncInlineDecodeMaxBytes, 256), isTrue);
      expect(isSyncInlineDecodeCandidate(NvImageCachePolicy.syncInlineDecodeMaxBytes + 1, 256), isFalse);
      expect(isSyncInlineDecodeCandidate(128, 257), isFalse);
      expect(isSyncInlineDecodeCandidate(0, 64), isFalse);
    });

    test('defaults reflect generated policy constants', () {
      expect(nvDefaultMaxPendingDecodeJobs, NvImageCachePolicy.maxPendingDecodeJobs);
      expect(nvDefaultFailedDecodeRetryMs, NvImageCachePolicy.failedDecodeRetryMs);
    });
  });
}
