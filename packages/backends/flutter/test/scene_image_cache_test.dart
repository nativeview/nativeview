import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nve_flutter/nve_flutter.dart';

import 'src/test_support.dart';

void main() {
  group('NveSceneImageCache & NveImagePlacement', () {
    test('decodes PNG data URI, raw RGBA data URI, file:// PNG, and enforces LRU eviction', () async {
      final cache = NveSceneImageCache(maxEntries: 2);
      addTearDown(cache.dispose);

      // 1. data:image/png;base64,...
      final pngRed = makeSolidPngBytes(255, 0, 0, width: 4, height: 2);
      final pngRedUri = 'data:image/png;base64,${base64.encode(pngRed)}';
      final img1 = await cache.load(pngRedUri);
      expect(img1, isNotNull);
      expect(img1!.width, 4);
      expect(img1.height, 2);
      expect(cache.length, 1);

      // 2. data:image/rgba;width=2;height=2;base64,...
      final rawPixels = Uint8List.fromList(<int>[
        0, 255, 0, 255, 0, 255, 0, 255,
        0, 255, 0, 255, 0, 255, 0, 255,
      ]);
      final rgbaUri = 'data:image/rgba;width=2;height=2;base64,${base64.encode(rawPixels)}';
      final img2 = await cache.load(rgbaUri);
      expect(img2, isNotNull);
      expect(img2!.width, 2);
      expect(img2.height, 2);
      expect(cache.length, 2);

      // Touch img1 so img2 becomes LRU.
      expect(identical(cache.getCached(pngRedUri), img1), isTrue);

      // 3. file://... PNG -> evicts img2, keeps img1.
      final tempDir = await Directory.systemTemp.createTemp('nve_flutter_img_test_');
      addTearDown(() => tempDir.delete(recursive: true));
      final pngFile = File('${tempDir.path}/blue.png');
      await pngFile.writeAsBytes(makeSolidPngBytes(0, 0, 255, width: 3, height: 3));
      final fileUri = pngFile.uri.toString();

      final img3 = await cache.load(fileUri);
      expect(img3, isNotNull);
      expect(img3!.width, 3);
      expect(img3.height, 3);
      expect(cache.length, 2);
      expect(cache.containsKey(pngRedUri), isTrue);
      expect(cache.containsKey(fileUri), isTrue);
      expect(cache.containsKey(rgbaUri), isFalse);

      // Corrupt / mismatched RGBA length fails cleanly.
      final badRgba = 'data:image/rgba;width=4;height=4;base64,${base64.encode(Uint8List(4))}';
      expect(await cache.load(badRgba), isNull);
    });

    test('evict and clear dispose stale in-flight decodes and never invoke onDecoded', () async {
      final cache = NveSceneImageCache(maxEntries: 8);
      addTearDown(cache.dispose);

      Future<ui.Image> makeImage(int r, int g, int b) async =>
          (await NveSceneImageCache.decodeEncodedBytes(makeSolidPngBytes(r, g, b, width: 2, height: 2)))!;

      // 1. evict() while in flight: stale image is disposed, not cached, and onDecoded never fires.
      final staleCompleter = Completer<ui.Image?>();
      final unrelatedCompleter = Completer<ui.Image?>();
      var staleDecoded = 0;
      var unrelatedDecoded = 0;
      expect(
        cache.resolveOrRequest('res:a', onDecoded: () => staleDecoded++, decode: () => staleCompleter.future),
        isNull,
      );
      expect(
        cache.resolveOrRequest('res:b', onDecoded: () => unrelatedDecoded++, decode: () => unrelatedCompleter.future),
        isNull,
      );
      expect(cache.isInFlight('res:a'), isTrue);
      cache.evict('res:a');
      expect(cache.isInFlight('res:a'), isFalse);

      // Re-request the evicted key before the stale decode finishes: fresh decode must win.
      final freshCompleter = Completer<ui.Image?>();
      var freshDecoded = 0;
      expect(
        cache.resolveOrRequest('res:a', onDecoded: () => freshDecoded++, decode: () => freshCompleter.future),
        isNull,
      );

      final staleImg = await makeImage(255, 0, 0);
      final freshImg = await makeImage(0, 255, 0);
      final unrelatedImg = await makeImage(0, 0, 255);
      staleCompleter.complete(staleImg);
      await Future<void>.delayed(Duration.zero);
      expect(staleImg.debugDisposed, isTrue, reason: 'stale evicted image must be disposed');
      expect(staleDecoded, 0, reason: 'evicted decode must not invoke onDecoded');
      expect(cache.containsKey('res:a'), isFalse, reason: 'stale image must not populate cache');
      expect(cache.isInFlight('res:a'), isTrue, reason: 'stale completion must not clear newer in-flight');

      freshCompleter.complete(freshImg);
      unrelatedCompleter.complete(unrelatedImg);
      await Future<void>.delayed(Duration.zero);
      expect(freshImg.debugDisposed, isFalse);
      expect(identical(cache.getCached('res:a'), freshImg), isTrue);
      expect(freshDecoded, 1);
      expect(identical(cache.getCached('res:b'), unrelatedImg), isTrue);
      expect(unrelatedDecoded, 1);

      // 2. clear() while in flight: disposes and discards stale completion without invoking onDecoded.
      final clearedCompleter = Completer<ui.Image?>();
      var clearedDecoded = 0;
      expect(
        cache.resolveOrRequest('res:c', onDecoded: () => clearedDecoded++, decode: () => clearedCompleter.future),
        isNull,
      );
      cache.clear();
      final clearedImg = await makeImage(128, 128, 0);
      clearedCompleter.complete(clearedImg);
      await Future<void>.delayed(Duration.zero);
      expect(clearedImg.debugDisposed, isTrue);
      expect(clearedDecoded, 0);
      expect(cache.containsKey('res:c'), isFalse);

      // 3. Stale decode returning null or throwing after evict()/clear() must NOT poison _failedUris.
      for (final useClear in <bool>[false, true]) {
        for (final failWithThrow in <bool>[false, true]) {
          final key = 'res:stale_${useClear ? "clear" : "evict"}_${failWithThrow ? "err" : "null"}';
          final stale = Completer<ui.Image?>();
          expect(cache.resolveOrRequest(key, decode: () => stale.future), isNull);
          expect(cache.isInFlight(key), isTrue);
          if (useClear) {
            cache.clear();
          } else {
            cache.evict(key);
          }
          if (failWithThrow) {
            stale.completeError(StateError('stale decode failed'));
          } else {
            stale.complete(null);
          }
          await Future<void>.delayed(Duration.zero);

          final retry = Completer<ui.Image?>();
          var retryDecoded = 0;
          expect(
            cache.resolveOrRequest(key, onDecoded: () => retryDecoded++, decode: () => retry.future),
            isNull,
          );
          expect(cache.isInFlight(key), isTrue, reason: '$key must not be poisoned in _failedUris');
          final img = await makeImage(64, 128, 255);
          retry.complete(img);
          await Future<void>.delayed(Duration.zero);
          expect(identical(cache.getCached(key), img), isTrue);
          expect(retryDecoded, 1);
        }
      }

      // 4. Overlapping-generation stale null/throw completion while a newer generation is actively
      //    in-flight (`_inFlight[key]?.gen != gen`): never clobbers the newer in-flight entry or
      //    poisons `_failedUris`, and the newer decode succeeds.
      for (final useClear in <bool>[false, true]) {
        for (final failWithThrow in <bool>[false, true]) {
          final key = 'res:overlap_${useClear ? "clear" : "evict"}_${failWithThrow ? "err" : "null"}';
          final stale = Completer<ui.Image?>();
          expect(cache.resolveOrRequest(key, decode: () => stale.future), isNull);
          expect(cache.isInFlight(key), isTrue);
          if (useClear) {
            cache.clear();
          } else {
            cache.evict(key);
          }
          final fresh = Completer<ui.Image?>();
          var freshDecoded = 0;
          expect(
            cache.resolveOrRequest(key, onDecoded: () => freshDecoded++, decode: () => fresh.future),
            isNull,
          );
          expect(cache.isInFlight(key), isTrue);

          if (failWithThrow) {
            stale.completeError(StateError('stale overlapping decode failed'));
          } else {
            stale.complete(null);
          }
          await Future<void>.delayed(Duration.zero);
          expect(
            cache.isInFlight(key),
            isTrue,
            reason: 'stale completion must not remove newer in-flight entry for $key',
          );
          expect(freshDecoded, 0);

          final freshImg = await makeImage(32, 192, 96);
          fresh.complete(freshImg);
          await Future<void>.delayed(Duration.zero);
          expect(freshImg.debugDisposed, isFalse);
          expect(identical(cache.getCached(key), freshImg), isTrue);
          expect(freshDecoded, 1);
          expect(cache.isInFlight(key), isFalse);

          final lruCache = NveSceneImageCache(maxEntries: 1);
          try {
            final staleLate = Completer<ui.Image?>();
            expect(lruCache.resolveOrRequest(key, decode: () => staleLate.future), isNull);
            if (useClear) {
              lruCache.clear();
            } else {
              lruCache.evict(key);
            }
            final winner = Completer<ui.Image?>();
            expect(lruCache.resolveOrRequest(key, decode: () => winner.future), isNull);
            winner.complete(await makeImage(16, 64, 128));
            await Future<void>.delayed(Duration.zero);
            if (failWithThrow) {
              staleLate.completeError(StateError('late stale failure'));
            } else {
              staleLate.complete(null);
            }
            await Future<void>.delayed(Duration.zero);
            final other = Completer<ui.Image?>();
            expect(lruCache.resolveOrRequest('res:other', decode: () => other.future), isNull);
            other.complete(await makeImage(200, 100, 50));
            await Future<void>.delayed(Duration.zero);
            expect(lruCache.containsKey(key), isFalse);
            final afterLru = Completer<ui.Image?>();
            expect(lruCache.resolveOrRequest(key, decode: () => afterLru.future), isNull);
            expect(lruCache.isInFlight(key), isTrue, reason: '$key must not be poisoned in _failedUris');
            afterLru.complete(await makeImage(90, 180, 200));
            await Future<void>.delayed(Duration.zero);
            expect(lruCache.containsKey(key), isTrue);
          } finally {
            lruCache.dispose();
          }
        }
      }
    });

    test('computes exact cover/contain/stretch/center placement geometry', () {
      const dst = Rect.fromLTWH(10, 20, 100, 50);

      final stretch = NveImagePlacement.compute(dst, 200, 200, NveImageResizeMode.stretch)!;
      expect(stretch.srcRect, const Rect.fromLTWH(0, 0, 200, 200));
      expect(stretch.dstRect, dst);

      final contain = NveImagePlacement.compute(dst, 200, 200, NveImageResizeMode.contain)!;
      expect(contain.srcRect, const Rect.fromLTWH(0, 0, 200, 200));
      expect(contain.dstRect.left, closeTo(35, 0.01));
      expect(contain.dstRect.top, closeTo(20, 0.01));
      expect(contain.dstRect.width, closeTo(50, 0.01));
      expect(contain.dstRect.height, closeTo(50, 0.01));

      final cover = NveImagePlacement.compute(dst, 200, 200, NveImageResizeMode.cover)!;
      expect(cover.dstRect, dst);
      expect(cover.srcRect.left, closeTo(0, 0.01));
      expect(cover.srcRect.top, closeTo(50, 0.01));
      expect(cover.srcRect.width, closeTo(200, 0.01));
      expect(cover.srcRect.height, closeTo(100, 0.01));

      final centerSmall = NveImagePlacement.compute(dst, 40, 20, NveImageResizeMode.center)!;
      expect(centerSmall.srcRect, const Rect.fromLTWH(0, 0, 40, 20));
      expect(centerSmall.dstRect, const Rect.fromLTWH(40, 35, 40, 20));

      final centerLarge = NveImagePlacement.compute(dst, 200, 100, NveImageResizeMode.center)!;
      expect(centerLarge.srcRect, const Rect.fromLTWH(50, 25, 100, 50));
      expect(centerLarge.dstRect, dst);
    });
  });
}
