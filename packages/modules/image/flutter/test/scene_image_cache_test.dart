import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_image_flutter/nativeview_image_flutter.dart';

const (int, int, int, int) _blue = (0, 0, 255, 255);
const (int, int, int, int) _green = (0, 255, 0, 255);

Uint8List _imageSrcBytes(int tag, List<int> payload) {
  final pad = (4 - (payload.length & 3)) & 3;
  final out = Uint8List(8 + payload.length + pad);
  final bd = ByteData.sublistView(out);
  bd
    ..setUint32(0, tag, Endian.little)
    ..setUint32(4, payload.length, Endian.little);
  out.setRange(8, 8 + payload.length, payload);
  return out;
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  group('NvSceneImageCache & NvImagePlacement', () {
    test('decodes PNG data URI, raw RGBA data URI, file:// PNG, and enforces LRU eviction', () async {
      final cache = NvSceneImageCache(maxEntries: 2);
      addTearDown(cache.dispose);

      final pngRed = makeSolidPngBytes(255, 0, 0, width: 4, height: 2);
      final pngRedUri = 'data:image/png;base64,${base64.encode(pngRed)}';
      final img1 = await cache.load(pngRedUri);
      expect(img1, isNotNull);
      expect(img1!.width, 4);
      expect(img1.height, 2);
      expect(cache.length, 1);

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

      expect(identical(cache.getCached(pngRedUri), img1), isTrue);

      final tempDir = await Directory.systemTemp.createTemp('nv_flutter_img_test_');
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

      final badRgba = 'data:image/rgba;width=4;height=4;base64,${base64.encode(Uint8List(4))}';
      expect(await cache.load(badRgba), isNull);
    });

    test('evict and clear dispose stale in-flight decodes and never invoke onDecoded', () async {
      final cache = NvSceneImageCache(maxEntries: 8);
      addTearDown(cache.dispose);

      Future<ui.Image> makeImage(int r, int g, int b) async =>
          (await NvSceneImageCache.decodeEncodedBytes(makeSolidPngBytes(r, g, b, width: 2, height: 2)))!;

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
      expect(staleImg.debugDisposed, isTrue);
      expect(staleDecoded, 0);
      expect(cache.containsKey('res:a'), isFalse);
      expect(cache.isInFlight('res:a'), isTrue);

      freshCompleter.complete(freshImg);
      unrelatedCompleter.complete(unrelatedImg);
      await Future<void>.delayed(Duration.zero);
      expect(freshImg.debugDisposed, isFalse);
      expect(identical(cache.getCached('res:a'), freshImg), isTrue);
      expect(freshDecoded, 1);
      expect(identical(cache.getCached('res:b'), unrelatedImg), isTrue);
      expect(unrelatedDecoded, 1);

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
          expect(cache.resolveOrRequest(key, onDecoded: () => retryDecoded++, decode: () => retry.future), isNull);
          expect(cache.isInFlight(key), isTrue, reason: '$key must not be poisoned in _failedUris');
          final img = await makeImage(64, 128, 255);
          retry.complete(img);
          await Future<void>.delayed(Duration.zero);
          expect(identical(cache.getCached(key), img), isTrue);
          expect(retryDecoded, 1);
        }
      }

      // 4. Overlapping-generation stale null/throw completion while a newer generation is in-flight
      //    never clobbers the newer in-flight entry or poisons _failedUris.
      for (final useClear in <bool>[false, true]) {
        for (final failWithThrow in <bool>[false, true]) {
          final key = 'res:overlap_${useClear ? "clear" : "evict"}_${failWithThrow ? "err" : "null"}';
          final stale = Completer<ui.Image?>();
          expect(cache.resolveOrRequest(key, decode: () => stale.future), isNull);
          if (useClear) {
            cache.clear();
          } else {
            cache.evict(key);
          }
          final fresh = Completer<ui.Image?>();
          var freshDecoded = 0;
          expect(cache.resolveOrRequest(key, onDecoded: () => freshDecoded++, decode: () => fresh.future), isNull);
          if (failWithThrow) {
            stale.completeError(StateError('stale overlapping decode failed'));
          } else {
            stale.complete(null);
          }
          await Future<void>.delayed(Duration.zero);
          expect(cache.isInFlight(key), isTrue, reason: 'stale completion must not remove newer in-flight entry');
          expect(freshDecoded, 0);

          final freshImg = await makeImage(32, 192, 96);
          fresh.complete(freshImg);
          await Future<void>.delayed(Duration.zero);
          expect(freshImg.debugDisposed, isFalse);
          expect(identical(cache.getCached(key), freshImg), isTrue);
          expect(freshDecoded, 1);
        }
      }
    });

    test('computes exact cover/contain/fill/none/scaleDown placement geometry via nativeview_media_fit', () {
      const dst = NvMediaRect.fromLTWH(10, 20, 100, 50);

      final fill = NvImagePlacement.compute(dst, 200, 200, const NvFraming(NvImageFit.fill))!;
      expect(fill.srcRect, const NvMediaRect.fromLTWH(0, 0, 200, 200));
      expect(fill.dstRect, dst);

      final contain = NvImagePlacement.compute(dst, 200, 200, const NvFraming(NvImageFit.contain))!;
      expect(contain.srcRect, const NvMediaRect.fromLTWH(0, 0, 200, 200));
      expect(contain.dstRect.left, closeTo(35, 0.01));
      expect(contain.dstRect.top, closeTo(20, 0.01));
      expect(contain.dstRect.width, closeTo(50, 0.01));
      expect(contain.dstRect.height, closeTo(50, 0.01));

      final cover = NvImagePlacement.compute(dst, 200, 200, const NvFraming(NvImageFit.cover))!;
      expect(cover.dstRect, dst);
      expect(cover.srcRect.left, closeTo(0, 0.01));
      expect(cover.srcRect.top, closeTo(50, 0.01));
      expect(cover.srcRect.width, closeTo(200, 0.01));
      expect(cover.srcRect.height, closeTo(100, 0.01));

      final noneSmall = NvImagePlacement.compute(dst, 40, 20, const NvFraming(NvImageFit.none))!;
      expect(noneSmall.srcRect, const NvMediaRect.fromLTWH(0, 0, 40, 20));
      expect(noneSmall.dstRect, const NvMediaRect.fromLTWH(40, 35, 40, 20));

      final noneLarge = NvImagePlacement.compute(dst, 200, 100, const NvFraming(NvImageFit.none))!;
      expect(noneLarge.srcRect, const NvMediaRect.fromLTWH(50, 25, 100, 50));
      expect(noneLarge.dstRect, dst);

      // Bottom-right quarter as the view box, aligned top-left.
      final crop = NvImagePlacement.compute(
        dst,
        200,
        200,
        const NvFraming(NvImageFit.cover, position: NvObjectPosition(0, 0), viewBox: NvViewBox(0.5, 0.5, 0.5, 0.5)),
      )!;
      expect(crop.dstRect, dst);
      expect(crop.srcRect, const NvMediaRect.fromLTWH(100, 100, 100, 50));
      expect(crop.imageRect, const NvMediaRect.fromLTWH(-90, -80, 200, 200));
    });
  });

  group('NvImageTablePainter', () {
    final imageShape = TableShape(ImageTable.key, ImageTable.words, !ImageTable.dense, ImageTable.defaults);

    testWidgets('inline encoded image bytes decode, notify repaint Listenable, and paint', (tester) async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final img = b.node(const Rect.fromLTWH(0, 0, 40, 40), parent: root);
      b
        ..pinSlot(imageShape, 12)
        ..bits(imageShape, img, ImageTable.src, 9)
        ..bits(imageShape, img, ImageTable.fit, NvImageFit.fill)
        ..primarySlot(img, 12);
      final png = makeSolidPngBytes(0, 0, 255, width: 4, height: 4);
      final resources = InMemorySceneResources(<int, (Key64, Uint8List)>{
        9: (ImageTable.srcResourceKind, _imageSrcBytes(1, png)),
      });
      final imagePainter = NvImageTablePainter();
      final painter = NvScenePainter(tablePainters: <NvTablePainter>[imagePainter]);
      var decoded = 0;
      imagePainter.repaint.addListener(() => decoded++);
      await tester.runAsync(() async {
        final first = await rasterize(100, 100, (canvas) => painter.paint(canvas, b.tree(), Offset.zero, resources: resources));
        expect(pixelAt(first, 100, 20, 20).$4, 0, reason: 'decode pending on first paint');
        for (var i = 0; i < 50 && decoded == 0; i++) {
          await Future<void>.delayed(const Duration(milliseconds: 10));
        }
        expect(decoded, 1);
        final second = await rasterize(100, 100, (canvas) => painter.paint(canvas, b.tree(), Offset.zero, resources: resources));
        expect(pixelAt(second, 100, 20, 20), _blue);
        expect(imagePainter.imageCache.length, 1);
      });
      expect(decoded, 1);
      painter.dispose();
    });

    testWidgets('dirty_resources rewrite evicts superseded decode and isolates sessions', (tester) async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final img = b.node(const Rect.fromLTWH(0, 0, 40, 40), parent: root);
      b
        ..pinSlot(imageShape, 12)
        ..bits(imageShape, img, ImageTable.src, 9)
        ..bits(imageShape, img, ImageTable.fit, NvImageFit.fill)
        ..primarySlot(img, 12);
      final blue = makeSolidPngBytes(0, 0, 255, width: 4, height: 4);
      final green = makeSolidPngBytes(0, 255, 0, width: 4, height: 4);
      expect(green.length, blue.length);
      final resources = InMemorySceneResources(<int, (Key64, Uint8List)>{
        9: (ImageTable.srcResourceKind, _imageSrcBytes(1, Uint8List.fromList(List<int>.filled(blue.length, 7)))),
      });
      final imagePainter = NvImageTablePainter();
      final painter = NvScenePainter(tablePainters: <NvTablePainter>[imagePainter]);
      var decoded = 0;
      imagePainter.repaint.addListener(() => decoded++);

      await tester.runAsync(() async {
        Future<(int, int, int, int)> paintFrame(int frame, List<int> dirty, {int epoch = 0}) async {
          final tree = b.tree(frameId: Key64(frame, 0), dirtyResources: dirty, sceneEpoch: epoch);
          final before = decoded;
          await rasterize(100, 100, (canvas) => painter.paint(canvas, tree, Offset.zero, resources: resources));
          for (var j = 0; j < 30 && decoded == before; j++) {
            await Future<void>.delayed(const Duration(milliseconds: 10));
          }
          final px = await rasterize(100, 100, (canvas) => painter.paint(canvas, tree, Offset.zero, resources: resources));
          return pixelAt(px, 100, 20, 20);
        }

        expect((await paintFrame(1, [])).$4, 0, reason: 'garbage bytes fail cleanly');
        resources.map[9] = (ImageTable.srcResourceKind, _imageSrcBytes(1, blue));
        expect(await paintFrame(2, [9]), _blue);
        resources.map[9] = (ImageTable.srcResourceKind, _imageSrcBytes(1, green));
        expect(await paintFrame(3, [9]), _green);
        expect(imagePainter.imageCache.length, 1);
        expect(await paintFrame(4, []), _green);
        resources.map[9] = (ImageTable.srcResourceKind, _imageSrcBytes(1, blue));
        expect(await paintFrame(6, []), _blue, reason: 'frame gap re-decodes');
        resources.map[9] = (ImageTable.srcResourceKind, _imageSrcBytes(1, green));
        expect(await paintFrame(7, [], epoch: 1), _green, reason: 'new scene epoch re-decodes');
      });
      painter.dispose();
    });

    test('rejects foreign resource kinds and empty encoded bytes without caching', () async {
      final foreignKind = constId('nv.res.foreign_test');
      final bluePngSrc = _imageSrcBytes(1, makeSolidPngBytes(0, 0, 255, width: 4, height: 4));
      final resources = InMemorySceneResources(<int, (Key64, Uint8List)>{
        4: (foreignKind, bluePngSrc),
        5: (ImageTable.srcResourceKind, _imageSrcBytes(1, <int>[])),
      });
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final badImage = b.node(const Rect.fromLTWH(50, 0, 50, 50), parent: root);
      final emptyImage = b.node(const Rect.fromLTWH(0, 50, 50, 50), parent: root);
      b
        ..pinSlot(imageShape, 12)
        ..bits(imageShape, badImage, ImageTable.src, 4)
        ..bits(imageShape, emptyImage, ImageTable.src, 5)
        ..primarySlot(badImage, 12)
        ..primarySlot(emptyImage, 12);
      final imagePainter = NvImageTablePainter();
      final painter = NvScenePainter(tablePainters: <NvTablePainter>[imagePainter]);
      final px = await rasterize(100, 100, (c) => painter.paint(c, b.tree(), Offset.zero, resources: resources));
      expect(pixelAt(px, 100, 75, 25).$4, 0);
      expect(pixelAt(px, 100, 25, 75).$4, 0);
      expect(imagePainter.imageCache.length, 0);
      painter.dispose();
    });

    test('resolveFilterQuality maps all sampling modes and scale geometries', () {
      expect(NvImageTablePainter.resolveFilterQuality(NvImageSampling.nearest, srcW: 100, srcH: 100, dstW: 50, dstH: 50), FilterQuality.none);
      expect(NvImageTablePainter.resolveFilterQuality(NvImageSampling.linear, srcW: 100, srcH: 100, dstW: 50, dstH: 50), FilterQuality.low);
      expect(NvImageTablePainter.resolveFilterQuality(NvImageSampling.high, srcW: 64, srcH: 64, dstW: 64, dstH: 64), FilterQuality.none);
      expect(NvImageTablePainter.resolveFilterQuality(NvImageSampling.high, srcW: 100, srcH: 100, dstW: 50, dstH: 50), FilterQuality.medium);
      expect(NvImageTablePainter.resolveFilterQuality(NvImageSampling.high, srcW: 50, srcH: 50, dstW: 100, dstH: 100), FilterQuality.high);
      expect(NvImageTablePainter.resolveFilterQuality(NvImageSampling.auto, srcW: 64, srcH: 64, dstW: 64, dstH: 64), FilterQuality.none);
      expect(NvImageTablePainter.resolveFilterQuality(NvImageSampling.auto, srcW: 128, srcH: 128, dstW: 64, dstH: 64), FilterQuality.medium);
      expect(NvImageTablePainter.resolveFilterQuality(NvImageSampling.auto, srcW: 64, srcH: 64, dstW: 128, dstH: 128), FilterQuality.low);
    });

    testWidgets('tint, ImageFit modes, and rounded radius clipping paint accurately', (tester) async {
      final whitePng = makeSolidPngBytes(255, 255, 255, width: 10, height: 10);
      final resources = InMemorySceneResources(<int, (Key64, Uint8List)>{
        1: (ImageTable.srcResourceKind, _imageSrcBytes(1, whitePng)),
      });
      final imagePainter = NvImageTablePainter();
      final painter = NvScenePainter(tablePainters: <NvTablePainter>[imagePainter]);
      var decoded = 0;
      imagePainter.repaint.addListener(() => decoded++);

      await tester.runAsync(() async {
        // 1. Tint + rounded radius clipping.
        final b1 = SceneBuilder();
        final r1 = b1.node(const Rect.fromLTWH(0, 0, 100, 100));
        final n1 = b1.node(const Rect.fromLTWH(0, 0, 60, 60), parent: r1);
        b1
          ..pinSlot(imageShape, 12)
          ..bits(imageShape, n1, ImageTable.src, 1)
          ..bits(imageShape, n1, ImageTable.fit, NvImageFit.fill)
          ..optBits(imageShape, n1, ImageTable.tint, packRgba(255, 0, 0))
          ..f32(visualShape, n1, VisualTable.borderRadius, 20)
          ..primarySlot(n1, 12);
        await rasterize(100, 100, (c) => painter.paint(c, b1.tree(frameId: const Key64(1, 0)), Offset.zero, resources: resources));
        for (var i = 0; i < 50 && decoded == 0; i++) {
          await Future<void>.delayed(const Duration(milliseconds: 10));
        }
        final px1 = await rasterize(100, 100, (c) => painter.paint(c, b1.tree(frameId: const Key64(1, 0)), Offset.zero, resources: resources));
        expect(pixelAt(px1, 100, 30, 30), (255, 0, 0, 255), reason: 'tint applies srcIn color filter');
        expect(pixelAt(px1, 100, 1, 1).$4, 0, reason: 'rounded radius clips corner pixels');

        // 2. Contain (10x10 inside 80x40 -> centered 40x40 at x=20..60) vs none (centered 10x10 at x=35..45, y=15..25).
        for (final (frame, fit, inside, outside) in <(int, int, (int, int), (int, int))>[
          (2, NvImageFit.contain, (40, 20), (5, 20)),
          (3, NvImageFit.none, (40, 20), (25, 20)),
          (4, NvImageFit.scaleDown, (40, 20), (25, 20)),
          (5, NvImageFit.cover, (5, 20), (90, 20)),
        ]) {
          final bf = SceneBuilder();
          final rf = bf.node(const Rect.fromLTWH(0, 0, 100, 100));
          final nf = bf.node(const Rect.fromLTWH(0, 0, 80, 40), parent: rf);
          bf
            ..pinSlot(imageShape, 12)
            ..bits(imageShape, nf, ImageTable.src, 1)
            ..bits(imageShape, nf, ImageTable.fit, fit)
            ..primarySlot(nf, 12);
          final pxf = await rasterize(100, 100, (c) => painter.paint(c, bf.tree(frameId: Key64(frame, 0)), Offset.zero, resources: resources));
          expect(pixelAt(pxf, 100, inside.$1, inside.$2), (255, 255, 255, 255), reason: 'fit=$fit paints inside');
          expect(pixelAt(pxf, 100, outside.$1, outside.$2).$4, 0, reason: 'fit=$fit leaves outside transparent');
        }
      });
      painter.dispose();
    });

    testWidgets('zero-image frames preserve cache and multiple observers + sessions stay isolated', (tester) async {
      final blue = makeSolidPngBytes(0, 0, 255, width: 4, height: 4);
      final green = makeSolidPngBytes(0, 255, 0, width: 4, height: 4);
      final sharedCache = NvSceneImageCache();

      SceneBuilder imgScene() {
        final b = SceneBuilder();
        final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
        final n = b.node(const Rect.fromLTWH(0, 0, 40, 40), parent: root);
        b
          ..pinSlot(imageShape, 12)
          ..bits(imageShape, n, ImageTable.src, 9)
          ..bits(imageShape, n, ImageTable.fit, NvImageFit.fill)
          ..primarySlot(n, 12);
        return b;
      }

      SceneBuilder emptyScene() {
        final b = SceneBuilder();
        b.node(const Rect.fromLTWH(0, 0, 100, 100));
        return b;
      }

      final sessionA = InMemorySceneResources(<int, (Key64, Uint8List)>{9: (ImageTable.srcResourceKind, _imageSrcBytes(1, blue))});
      final sessionB = InMemorySceneResources(<int, (Key64, Uint8List)>{9: (ImageTable.srcResourceKind, _imageSrcBytes(1, green))});
      final p1 = NvImageTablePainter(sharedCache);
      final p2 = NvImageTablePainter();
      final sceneA = NvScenePainter(tablePainters: <NvTablePainter>[p1], ownsTablePainters: false);
      final sceneB = NvScenePainter(tablePainters: <NvTablePainter>[p2]);
      var dec1 = 0, dec2 = 0;
      p1.repaint.addListener(() => dec1++);
      p2.repaint.addListener(() => dec2++);

      await tester.runAsync(() async {
        // Multi-session isolation: same cache, same resource id 9, two sessions never collide.
        await rasterize(100, 100, (c) => sceneA.paint(c, imgScene().tree(frameId: const Key64(1, 0)), Offset.zero, resources: sessionA));
        await rasterize(100, 100, (c) => sceneA.paint(c, imgScene().tree(frameId: const Key64(1, 0)), Offset.zero, resources: sessionB));
        for (var i = 0; i < 50 && dec1 < 2; i++) {
          await Future<void>.delayed(const Duration(milliseconds: 10));
        }
        expect(sharedCache.length, 2, reason: 'distinct sessions get distinct version keys');
        final pxA = await rasterize(100, 100, (c) => sceneA.paint(c, imgScene().tree(frameId: const Key64(1, 0)), Offset.zero, resources: sessionA));
        final pxB = await rasterize(100, 100, (c) => sceneA.paint(c, imgScene().tree(frameId: const Key64(1, 0)), Offset.zero, resources: sessionB));
        expect(pixelAt(pxA, 100, 20, 20), _blue);
        expect(pixelAt(pxB, 100, 20, 20), _green);

        // Zero-image frame 2 between frame 1 and frame 3 must NOT evict sessionA's cached decode.
        final decBeforeGap = dec1;
        await rasterize(100, 100, (c) => sceneA.paint(c, emptyScene().tree(frameId: const Key64(2, 0)), Offset.zero, resources: sessionA));
        expect(sharedCache.length, 2, reason: 'onFrame observes 0-image frame without evicting');
        final pxA3 = await rasterize(100, 100, (c) => sceneA.paint(c, imgScene().tree(frameId: const Key64(3, 0)), Offset.zero, resources: sessionA));
        expect(pixelAt(pxA3, 100, 20, 20), _blue);
        expect(dec1, decBeforeGap, reason: 'no spurious re-decode after 0-image frame');

        // Multi-observer isolation: p2 observes the same sessionA independently and both receive dirty retirement.
        await rasterize(100, 100, (c) => sceneB.paint(c, imgScene().tree(frameId: const Key64(3, 0)), Offset.zero, resources: sessionA));
        for (var i = 0; i < 50 && dec2 == 0; i++) {
          await Future<void>.delayed(const Duration(milliseconds: 10));
        }
        expect(p2.imageCache.length, 1);
        sessionA.map[9] = (ImageTable.srcResourceKind, _imageSrcBytes(1, green));
        await rasterize(100, 100, (c) => sceneA.paint(c, imgScene().tree(frameId: const Key64(4, 0), dirtyResources: const [9]), Offset.zero, resources: sessionA));
        await rasterize(100, 100, (c) => sceneB.paint(c, imgScene().tree(frameId: const Key64(4, 0), dirtyResources: const [9]), Offset.zero, resources: sessionA));
        for (var i = 0; i < 50 && dec2 < 2; i++) {
          await Future<void>.delayed(const Duration(milliseconds: 10));
        }
        final pxB4 = await rasterize(100, 100, (c) => sceneB.paint(c, imgScene().tree(frameId: const Key64(4, 0)), Offset.zero, resources: sessionA));
        expect(pixelAt(pxB4, 100, 20, 20), _green, reason: 'second observer independently evicted stale version');
      });

      // Dispose semantics: caller-supplied cache survives painter.dispose(); owned cache is disposed.
      p1.dispose();
      expect(sharedCache.length, greaterThan(0), reason: 'caller-supplied cache is not disposed by painter');
      sceneA.dispose();
      sceneB.dispose();
      expect(p2.imageCache.length, 0, reason: 'owned cache disposed with painter');
      sharedCache.dispose();
    });

    test('dispose safely ignores late async decode notifications', () async {
      final cache = NvSceneImageCache();
      addTearDown(cache.dispose);
      final completer = Completer<ui.Image?>();
      final painter = NvImageTablePainter(cache);
      var notified = 0;
      painter.repaint.addListener(() => notified++);
      expect(cache.resolveOrRequest('late:key', onDecoded: () {
        // Trigger painter's callback path via real URI resolve before dispose.
      }, decode: () => completer.future), isNull);

      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 40, 40));
      final img = b.node(const Rect.fromLTWH(0, 0, 40, 40), parent: root);
      b
        ..pinSlot(imageShape, 12)
        ..bits(imageShape, img, ImageTable.src, 7)
        ..primarySlot(img, 12);
      final png = makeSolidPngBytes(255, 0, 0, width: 4, height: 4);
      final resources = InMemorySceneResources(<int, (Key64, Uint8List)>{
        7: (ImageTable.srcResourceKind, _imageSrcBytes(1, png)),
      });
      final scenePainter = NvScenePainter(tablePainters: <NvTablePainter>[painter]);
      await rasterize(40, 40, (c) => scenePainter.paint(c, b.tree(), Offset.zero, resources: resources));
      // Dispose immediately while decode is in flight; late completion must not throw.
      scenePainter.dispose();
      completer.complete(null);
      await Future<void>.delayed(const Duration(milliseconds: 50));
      expect(notified, 0);
    });

    test('NvCanvasSemanticsAssembler exposes Image.alt and isImage with Accessibility.label override', () {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 200, 200));
      final altImg = b.node(const Rect.fromLTWH(0, 0, 40, 40), parent: root);
      final ariaImg = b.node(const Rect.fromLTWH(50, 0, 40, 40), parent: root);
      final decorativeImg = b.node(const Rect.fromLTWH(100, 0, 40, 40), parent: root);
      b
        ..pinSlot(imageShape, 12)
        ..str(imageShape, altImg, ImageTable.alt, 'Hero banner')
        ..str(imageShape, ariaImg, ImageTable.alt, 'Fallback alt')
        ..str(a11yShape, ariaImg, AccessibilityTable.label, 'Explicit aria')
        ..str(imageShape, decorativeImg, ImageTable.alt, 'Hidden ornament')
        ..optBits(a11yShape, decorativeImg, AccessibilityTable.role, NvAriaRole.presentation);
      final imgPainter = NvImageTablePainter();
      addTearDown(imgPainter.dispose);
      final asm = NvCanvasSemanticsAssembler();
      final nodes = asm.build(
        b.tree(),
        const Rect.fromLTWH(0, 0, 200, 200),
        (_, __) {},
        tablePainters: <NvTablePainter>[imgPainter],
      );
      final byLabel = <String, SemanticsData>{for (final n in nodes) n.getSemanticsData().label: n.getSemanticsData()};
      expect(byLabel.keys, <String>['Hero banner', 'Explicit aria']);
      expect(byLabel['Hero banner']!.flagsCollection.isImage, isTrue);
      expect(byLabel['Explicit aria']!.flagsCollection.isImage, isTrue);
    });

    test('trimMemory evicts LRU entries idempotently by capacity and disposes evicted ui.Images', () async {
      final cache = NvSceneImageCache(maxEntries: 4);
      addTearDown(cache.dispose);

      final imgs = <ui.Image>[];
      for (var i = 0; i < 4; i++) {
        final png = makeSolidPngBytes(i * 40, 20, 200, width: 2, height: 2);
        final uri = 'data:image/png;base64,${base64.encode(png)}';
        final img = await cache.load(uri);
        expect(img, isNotNull);
        imgs.add(img!);
      }
      expect(cache.length, 4);

      // Moderate trims down to maxEntries ~/ 2 == 2 (oldest 2 evicted and disposed, newest 2 kept).
      cache.trimMemory(NvMemoryPressureLevel.moderate);
      expect(cache.length, 2);
      expect(imgs[0].debugDisposed, isTrue);
      expect(imgs[1].debugDisposed, isTrue);
      expect(imgs[2].debugDisposed, isFalse);
      expect(imgs[3].debugDisposed, isFalse);

      // Repeated Moderate trim is idempotent (stays at maxEntries ~/ 2 == 2).
      cache.trimMemory(NvMemoryPressureLevel.moderate);
      expect(cache.length, 2);
      expect(imgs[2].debugDisposed, isFalse);
      expect(imgs[3].debugDisposed, isFalse);

      // Background trims down to maxEntries ~/ 4 == 1 via NvScenePainter -> NvImageTablePainter.
      final imgPainter = NvImageTablePainter(cache);
      final scenePainter = NvScenePainter(tablePainters: <NvTablePainter>[imgPainter], ownsTablePainters: false);
      addTearDown(() {
        scenePainter.dispose();
        imgPainter.dispose();
      });
      scenePainter.trimMemory(NvMemoryPressureLevel.background);
      expect(cache.length, 1);
      expect(imgs[2].debugDisposed, isTrue);
      expect(imgs[3].debugDisposed, isFalse);

      // Repeated Background trim is idempotent (stays at maxEntries ~/ 4 == 1).
      scenePainter.trimMemory(NvMemoryPressureLevel.background);
      expect(cache.length, 1);
      expect(imgs[3].debugDisposed, isFalse);

      // Critical clears remaining entries and disposes their GPU handles.
      scenePainter.trimMemory(NvMemoryPressureLevel.critical);
      expect(cache.length, 0);
      expect(imgs[3].debugDisposed, isTrue);
    });
  });
}
