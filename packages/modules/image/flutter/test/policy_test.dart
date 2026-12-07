import 'dart:async';
import 'dart:ui' as ui;

import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_image_flutter/nativeview_image_flutter.dart';

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  group('NvSceneImageCache IMAGE_CACHE_POLICY parity', () {
    test('defaults match generated NvImageCachePolicy constants', () {
      final cache = NvSceneImageCache();
      addTearDown(cache.dispose);
      expect(cache.maxPendingJobs, NvImageCachePolicy.maxPendingDecodeJobs);
      expect(cache.failedRetryMs, NvImageCachePolicy.failedDecodeRetryMs);
    });

    test('suppresses failed URI until failedDecodeRetryMs elapses, then retries', () async {
      var now = 1000;
      final cache = NvSceneImageCache(maxEntries: 8, nowMs: () => now);
      addTearDown(cache.dispose);

      var attempts = 0;
      var shouldSucceed = false;
      Future<ui.Image?> decode() async {
        attempts++;
        if (!shouldSucceed) return null;
        return NvSceneImageCache.decodeEncodedBytes(makeSolidPngBytes(10, 200, 30, width: 2, height: 2));
      }

      // First attempt fails and enters backoff.
      expect(cache.resolveOrRequest('asset://flaky.png', decode: decode), isNull);
      await Future<void>.delayed(Duration.zero);
      expect(attempts, 1);

      // Still inside failedDecodeRetryMs: suppressed without re-invoking decode.
      now += NvImageCachePolicy.failedDecodeRetryMs - 1;
      expect(cache.resolveOrRequest('asset://flaky.png', decode: decode), isNull);
      await Future<void>.delayed(Duration.zero);
      expect(attempts, 1);

      // Once failedDecodeRetryMs elapses, retries and caches the recovered image.
      now += 1;
      shouldSucceed = true;
      final decodedDone = Completer<void>();
      var decodedCount = 0;
      expect(
        cache.resolveOrRequest(
          'asset://flaky.png',
          onDecoded: () {
            decodedCount++;
            if (!decodedDone.isCompleted) decodedDone.complete();
          },
          decode: decode,
        ),
        isNull,
      );
      await decodedDone.future.timeout(const Duration(seconds: 5));
      expect(attempts, 2);
      expect(decodedCount, 1);
      expect(cache.containsKey('asset://flaky.png'), isTrue);
    });

    test('enforces maxPendingJobs backpressure and resumes once slots free', () async {
      final cache = NvSceneImageCache(maxEntries: 8, maxPendingJobs: 2);
      addTearDown(cache.dispose);

      final c1 = Completer<ui.Image?>();
      final c2 = Completer<ui.Image?>();
      final c3 = Completer<ui.Image?>();
      var started = 0;

      expect(cache.resolveOrRequest('k1', decode: () { started++; return c1.future; }), isNull);
      expect(cache.resolveOrRequest('k2', decode: () { started++; return c2.future; }), isNull);
      // Queue full (2 == maxPendingJobs): k3 is deferred without invoking decode.
      expect(cache.resolveOrRequest('k3', decode: () { started++; return c3.future; }), isNull);
      expect(started, 2);
      expect(cache.isInFlight('k3'), isFalse);

      // Completing k1 frees a slot so k3 can start.
      final img1 = (await NvSceneImageCache.decodeEncodedBytes(makeSolidPngBytes(255, 0, 0, width: 2, height: 2)))!;
      c1.complete(img1);
      await Future<void>.delayed(Duration.zero);

      expect(cache.resolveOrRequest('k3', decode: () { started++; return c3.future; }), isNull);
      expect(started, 3);
      expect(cache.isInFlight('k3'), isTrue);

      c2.complete(null);
      c3.complete(null);
      await Future<void>.delayed(Duration.zero);
    });
  });
}
