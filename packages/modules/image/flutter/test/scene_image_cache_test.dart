import 'dart:async';
import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nve_flutter/nve_flutter.dart' hide ImageTable, NveImageFit, NveImageSampling;
import 'package:nve_flutter_test_support/nve_flutter_test_support.dart';
import 'package:nve_image_flutter/nve_image_flutter.dart';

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

  group('NveSceneImageCache & NveImagePlacement', () {
    test('decodes PNG data URI, raw RGBA data URI, file:// PNG, and enforces LRU eviction', () async {
      final cache = NveSceneImageCache(maxEntries: 2);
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

      final badRgba = 'data:image/rgba;width=4;height=4;base64,${base64.encode(Uint8List(4))}';
      expect(await cache.load(badRgba), isNull);
    });

    test('evict and clear dispose stale in-flight decodes and never invoke onDecoded', () async {
      final cache = NveSceneImageCache(maxEntries: 8);
      addTearDown(cache.dispose);

      Future<ui.Image> makeImage(int r, int g, int b) async =>
          (await NveSceneImageCache.decodeEncodedBytes(makeSolidPngBytes(r, g, b, width: 2, height: 2)))!;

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
    });

    test('computes exact cover/contain/fill/none/scaleDown placement geometry via nve_media_fit', () {
      const dst = NveMediaRect.fromLTWH(10, 20, 100, 50);

      final fill = NveImagePlacement.compute(dst, 200, 200, NveImageFit.fill)!;
      expect(fill.srcRect, const NveMediaRect.fromLTWH(0, 0, 200, 200));
      expect(fill.dstRect, dst);

      final contain = NveImagePlacement.compute(dst, 200, 200, NveImageFit.contain)!;
      expect(contain.srcRect, const NveMediaRect.fromLTWH(0, 0, 200, 200));
      expect(contain.dstRect.left, closeTo(35, 0.01));
      expect(contain.dstRect.top, closeTo(20, 0.01));
      expect(contain.dstRect.width, closeTo(50, 0.01));
      expect(contain.dstRect.height, closeTo(50, 0.01));

      final cover = NveImagePlacement.compute(dst, 200, 200, NveImageFit.cover)!;
      expect(cover.dstRect, dst);
      expect(cover.srcRect.left, closeTo(0, 0.01));
      expect(cover.srcRect.top, closeTo(50, 0.01));
      expect(cover.srcRect.width, closeTo(200, 0.01));
      expect(cover.srcRect.height, closeTo(100, 0.01));

      final noneSmall = NveImagePlacement.compute(dst, 40, 20, NveImageFit.none)!;
      expect(noneSmall.srcRect, const NveMediaRect.fromLTWH(0, 0, 40, 20));
      expect(noneSmall.dstRect, const NveMediaRect.fromLTWH(40, 35, 40, 20));

      final noneLarge = NveImagePlacement.compute(dst, 200, 100, NveImageFit.none)!;
      expect(noneLarge.srcRect, const NveMediaRect.fromLTWH(50, 25, 100, 50));
      expect(noneLarge.dstRect, dst);
    });
  });

  group('NveImageTablePainter', () {
    final imageShape = TableShape(ImageTable.key, ImageTable.words, !ImageTable.dense, ImageTable.defaults);

    testWidgets('inline encoded image bytes decode, notify repaint Listenable, and paint', (tester) async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final img = b.node(const Rect.fromLTWH(0, 0, 40, 40), parent: root);
      b
        ..pinSlot(imageShape, 12)
        ..bits(imageShape, img, ImageTable.src, 9)
        ..bits(imageShape, img, ImageTable.fit, NveImageFit.fill)
        ..primarySlot(img, 12);
      final png = makeSolidPngBytes(0, 0, 255, width: 4, height: 4);
      final resources = InMemorySceneResources(<int, (Key64, Uint8List)>{
        9: (ImageTable.srcResourceKind, _imageSrcBytes(1, png)),
      });
      final imagePainter = NveImageTablePainter();
      final painter = NveScenePainter(tablePainters: <NveTablePainter>[imagePainter]);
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
        ..bits(imageShape, img, ImageTable.fit, NveImageFit.fill)
        ..primarySlot(img, 12);
      final blue = makeSolidPngBytes(0, 0, 255, width: 4, height: 4);
      final green = makeSolidPngBytes(0, 255, 0, width: 4, height: 4);
      expect(green.length, blue.length);
      final resources = InMemorySceneResources(<int, (Key64, Uint8List)>{
        9: (ImageTable.srcResourceKind, _imageSrcBytes(1, Uint8List.fromList(List<int>.filled(blue.length, 7)))),
      });
      final imagePainter = NveImageTablePainter();
      final painter = NveScenePainter(tablePainters: <NveTablePainter>[imagePainter]);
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
      final foreignKind = constId('nve.res.foreign_test');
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
      final imagePainter = NveImageTablePainter();
      final painter = NveScenePainter(tablePainters: <NveTablePainter>[imagePainter]);
      final px = await rasterize(100, 100, (c) => painter.paint(c, b.tree(), Offset.zero, resources: resources));
      expect(pixelAt(px, 100, 75, 25).$4, 0);
      expect(pixelAt(px, 100, 25, 75).$4, 0);
      expect(imagePainter.imageCache.length, 0);
      painter.dispose();
    });
  });
}
