import 'dart:async';
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter/src/scene_blend_mask.dart';

import 'src/support.dart';

Uint8List _encodeLinearMask(int mode, double angleDeg, List<(double, int)> stops) {
  final words = 3 + stops.length * 2;
  final bd = ByteData(words * 4);
  bd.setUint32(0, nvMaskImageTagLinear | (mode << 8), Endian.little);
  bd.setFloat32(4, angleDeg, Endian.little);
  bd.setUint32(8, stops.length, Endian.little);
  for (var i = 0; i < stops.length; i++) {
    bd.setFloat32((3 + i * 2) * 4, stops[i].$1, Endian.little);
    bd.setUint32((3 + i * 2 + 1) * 4, stops[i].$2, Endian.little);
  }
  return bd.buffer.asUint8List();
}

Uint8List _encodeRadialMask(int mode, double cx, double cy, double rx, double ry, List<(double, int)> stops) {
  final words = 6 + stops.length * 2;
  final bd = ByteData(words * 4);
  bd.setUint32(0, nvMaskImageTagRadial | (mode << 8), Endian.little);
  bd.setFloat32(4, cx, Endian.little);
  bd.setFloat32(8, cy, Endian.little);
  bd.setFloat32(12, rx, Endian.little);
  bd.setFloat32(16, ry, Endian.little);
  bd.setUint32(20, stops.length, Endian.little);
  for (var i = 0; i < stops.length; i++) {
    bd.setFloat32((6 + i * 2) * 4, stops[i].$1, Endian.little);
    bd.setUint32((6 + i * 2 + 1) * 4, stops[i].$2, Endian.little);
  }
  return bd.buffer.asUint8List();
}

Uint8List _encodeConicMask(int mode, double cx, double cy, double startRad, List<(double, int)> stops) {
  final words = 5 + stops.length * 2;
  final bd = ByteData(words * 4);
  bd.setUint32(0, nvMaskImageTagConic | (mode << 8), Endian.little);
  bd.setFloat32(4, cx, Endian.little);
  bd.setFloat32(8, cy, Endian.little);
  bd.setFloat32(12, startRad, Endian.little);
  bd.setUint32(16, stops.length, Endian.little);
  for (var i = 0; i < stops.length; i++) {
    bd.setFloat32((5 + i * 2) * 4, stops[i].$1, Endian.little);
    bd.setUint32((5 + i * 2 + 1) * 4, stops[i].$2, Endian.little);
  }
  return bd.buffer.asUint8List();
}

Uint8List _encodeImageMask(int mode, String uri) {
  final utf8 = encodeUtf8Strict(uri);
  final uriWords = (utf8.length + 3) >>> 2;
  final out = Uint8List((2 + uriWords) * 4);
  final bd = ByteData.sublistView(out);
  bd.setUint32(0, nvMaskImageTagImage | (mode << 8), Endian.little);
  bd.setUint32(4, utf8.length, Endian.little);
  out.setRange(8, 8 + utf8.length, utf8);
  return out;
}

Future<Uint8List> _paint(
  SceneBuilder b, {
  Map<int, (Key64, Uint8List)> payloads = const <int, (Key64, Uint8List)>{},
  int width = 100,
  int height = 100,
}) {
  final painter = NvScenePainter();
  final res = InMemorySceneResources(payloads);
  return rasterize(width, height, (canvas) => painter.paint(canvas, b.tree(), Offset.zero, resources: res));
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  group('Visual.mixBlendMode & Visual.maskImage (S9)', () {
    test('mix-blend-multiply, screen, difference, and plus-lighter composite exact pixels', () async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 160, 40));
      final m = b.node(const Rect.fromLTWH(0, 0, 40, 40), parent: root);
      final sc = b.node(const Rect.fromLTWH(40, 0, 40, 40), parent: root);
      final d = b.node(const Rect.fromLTWH(80, 0, 40, 40), parent: root);
      final pl = b.node(const Rect.fromLTWH(120, 0, 40, 40), parent: root);
      b.bits(visualShape, root, VisualTable.background, packRgba(200, 100, 50));
      for (final (node, mode) in <(int, int)>[
        (m, NvBlendMode.multiply),
        (sc, NvBlendMode.screen),
        (d, NvBlendMode.difference),
        (pl, NvBlendMode.plusLighter),
      ]) {
        b.bits(visualShape, node, VisualTable.background, packRgba(128, 200, 100));
        b.bits(visualShape, node, VisualTable.mixBlendMode, mode);
      }

      final px = await _paint(b, width: 160, height: 40);
      final pm = pixelAt(px, 160, 20, 20);
      expect((pm.$1 - 100).abs() <= 4 && (pm.$2 - 78).abs() <= 4 && (pm.$3 - 20).abs() <= 4, isTrue, reason: 'multiply: $pm');

      final ps = pixelAt(px, 160, 60, 20);
      expect((ps.$1 - 228).abs() <= 6 && (ps.$2 - 222).abs() <= 6 && (ps.$3 - 130).abs() <= 6, isTrue, reason: 'screen: $ps');

      final pd = pixelAt(px, 160, 100, 20);
      expect((pd.$1 - 72).abs() <= 4 && (pd.$2 - 100).abs() <= 4 && (pd.$3 - 50).abs() <= 4, isTrue, reason: 'difference: $pd');

      final pp = pixelAt(px, 160, 140, 20);
      expect(pp.$1 >= 252 && pp.$2 >= 252 && (pp.$3 - 150).abs() <= 4, isTrue, reason: 'plus-lighter: $pp');
    });

    test('linear, radial, and conic masks in alpha and luminance modes', () async {
      // 1. Linear Alpha mask (left opaque -> right transparent)
      {
        final b = SceneBuilder();
        final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
        final box = b.node(const Rect.fromLTWH(0, 0, 100, 100), parent: root);
        b.bits(visualShape, root, VisualTable.background, packRgba(255, 255, 255));
        b.bits(visualShape, box, VisualTable.background, packRgba(255, 0, 0));
        b.bits(visualShape, box, VisualTable.maskImage, 1);
        final px = await _paint(b, payloads: <int, (Key64, Uint8List)>{
          1: (VisualTable.maskImageResourceKind, _encodeLinearMask(nvMaskModeAlpha, 90.0, <(double, int)>[
            (0.0, packRgba(0, 0, 0, 255)),
            (1.0, packRgba(0, 0, 0, 0)),
          ])),
        });
        final left = pixelAt(px, 100, 2, 50);
        final right = pixelAt(px, 100, 97, 50);
        expect(left.$1 > 240 && left.$2 < 20 && left.$3 < 20, isTrue, reason: 'linear alpha left: $left');
        expect(right.$1 > 240 && right.$2 > 235 && right.$3 > 235, isTrue, reason: 'linear alpha right: $right');
      }

      // 2. Linear Luminance mask: white -> opaque black -> transparent white
      {
        final b = SceneBuilder();
        final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
        final box = b.node(const Rect.fromLTWH(0, 0, 100, 100), parent: root);
        b.bits(visualShape, root, VisualTable.background, packRgba(255, 255, 255));
        b.bits(visualShape, box, VisualTable.background, packRgba(0, 0, 255));
        b.bits(visualShape, box, VisualTable.maskImage, 2);
        final px = await _paint(b, payloads: <int, (Key64, Uint8List)>{
          2: (VisualTable.maskImageResourceKind, _encodeLinearMask(nvMaskModeLuminance, 90.0, <(double, int)>[
            (0.0, packRgba(255, 255, 255, 255)),
            (0.5, packRgba(0, 0, 0, 255)),
            (1.0, packRgba(255, 255, 255, 0)),
          ])),
        });
        final w = pixelAt(px, 100, 2, 50);
        final k = pixelAt(px, 100, 50, 50);
        final tw = pixelAt(px, 100, 97, 50);
        expect(w.$3 > 240 && w.$1 < 25, isTrue, reason: 'luminance white -> blue: $w');
        expect(k.$1 > 240 && k.$2 > 240 && k.$3 > 240, isTrue, reason: 'luminance opaque black -> 0: $k');
        expect(tw.$1 > 240 && tw.$2 > 240 && tw.$3 > 240, isTrue, reason: 'luminance transparent white -> 0: $tw');
      }

      // 3. Radial & Conic Alpha masks
      {
        final b = SceneBuilder();
        final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
        final box = b.node(const Rect.fromLTWH(0, 0, 100, 100), parent: root);
        b.bits(visualShape, root, VisualTable.background, packRgba(255, 255, 255));
        b.bits(visualShape, box, VisualTable.background, packRgba(0, 200, 0));
        b.bits(visualShape, box, VisualTable.maskImage, 3);
        final px = await _paint(b, payloads: <int, (Key64, Uint8List)>{
          3: (VisualTable.maskImageResourceKind, _encodeRadialMask(nvMaskModeAlpha, 0.5, 0.5, 0.6, 0.6, <(double, int)>[
            (0.0, packRgba(0, 0, 0, 255)),
            (1.0, packRgba(0, 0, 0, 0)),
          ])),
        });
        final c = pixelAt(px, 100, 50, 50);
        final corner = pixelAt(px, 100, 5, 5);
        expect(c.$2 > 180 && c.$1 < 30, isTrue, reason: 'radial center: $c');
        expect(corner.$1 > 240 && corner.$2 > 240 && corner.$3 > 240, isTrue, reason: 'radial corner: $corner');
      }
      {
        final b = SceneBuilder();
        final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
        final box = b.node(const Rect.fromLTWH(0, 0, 100, 100), parent: root);
        b.bits(visualShape, root, VisualTable.background, packRgba(255, 255, 255));
        b.bits(visualShape, box, VisualTable.background, packRgba(255, 0, 0));
        b.bits(visualShape, box, VisualTable.maskImage, 4);
        final px = await _paint(b, payloads: <int, (Key64, Uint8List)>{
          4: (VisualTable.maskImageResourceKind, _encodeConicMask(nvMaskModeAlpha, 0.5, 0.5, 0.0, <(double, int)>[
            (0.0, packRgba(0, 0, 0, 255)),
            (0.5, packRgba(0, 0, 0, 255)),
            (0.5, packRgba(0, 0, 0, 0)),
            (1.0, packRgba(0, 0, 0, 0)),
          ])),
        });
        final east = pixelAt(px, 100, 80, 50);
        final west = pixelAt(px, 100, 20, 50);
        expect(east.$1 > 240 && east.$2 < 25, isTrue, reason: 'conic east: $east');
        expect(west.$1 > 240 && west.$2 > 240 && west.$3 > 240, isTrue, reason: 'conic west: $west');
      }
    });

    test('async image mask decode fires repaint listener and paints on second frame', () async {
      // 1x1 transparent PNG (alpha = 0): masks out the red box completely once decoded.
      const transparentPng =
          'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVQI12NgAAIAAAUAAeImBZsAAAAASUVORK5CYII=';
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 20, 20));
      final box = b.node(const Rect.fromLTWH(0, 0, 20, 20), parent: root);
      b.bits(visualShape, root, VisualTable.background, packRgba(255, 255, 255));
      b.bits(visualShape, box, VisualTable.background, packRgba(255, 0, 0));
      b.bits(visualShape, box, VisualTable.maskImage, 10);
      final res = InMemorySceneResources(<int, (Key64, Uint8List)>{
        10: (VisualTable.maskImageResourceKind, _encodeImageMask(nvMaskModeAlpha, transparentPng)),
      });
      final painter = NvScenePainter();
      final repainted = Completer<void>();
      painter.repaint.addListener(() {
        if (!repainted.isCompleted) repainted.complete();
      });

      // Frame 1 kicks off async decode (image not cached yet -> box still draws red).
      final px1 = await rasterize(20, 20, (c) => painter.paint(c, b.tree(), Offset.zero, resources: res));
      expect(pixelAt(px1, 20, 10, 10).$1, greaterThan(240));

      // Wait for decode completion -> repaint listener MUST fire.
      await repainted.future.timeout(const Duration(seconds: 5));

      // Frame 2 applies the decoded transparent PNG mask -> white root shows through.
      final px2 = await rasterize(20, 20, (c) => painter.paint(c, b.tree(), Offset.zero, resources: res));
      final p2 = pixelAt(px2, 20, 10, 10);
      expect(p2.$1 > 240 && p2.$2 > 240 && p2.$3 > 240, isTrue, reason: 'decoded transparent image mask: $p2');
      painter.dispose();
    });

    test('NvMaskImageCache handles uppercase DATA: URIs and negatively caches invalid URIs', () async {
      const upperPng =
          'DATA:image/png;BASE64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVQI12NgAAIAAAUAAeImBZsAAAAASUVORK5CYII=';
      final cache = NvMaskImageCache();
      var notifyCount = 0;
      final decoded = Completer<void>();
      cache.repaint.addListener(() {
        notifyCount++;
        if (!decoded.isCompleted) decoded.complete();
      });

      expect(cache.lookupOrLoad(upperPng, luminance: false), isNull);
      await decoded.future.timeout(const Duration(seconds: 5));
      expect(cache.lookupOrLoad(upperPng, luminance: false), isNotNull);
      expect(notifyCount, 1);

      // Invalid URI caches negatively (null) without firing repaint or retrying every frame.
      expect(cache.lookupOrLoad('data:image/png;base64,!!!invalid!!!', luminance: false), isNull);
      await Future<void>.delayed(const Duration(milliseconds: 50));
      expect(cache.lookupOrLoad('data:image/png;base64,!!!invalid!!!', luminance: false), isNull);
      expect(notifyCount, 1);
      cache.dispose();
    });

    test('NvMaskImageCache clear() invalidates in-flight decodes and disposes stale images', () async {
      const transparentPng =
          'data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAAC0lEQVQI12NgAAIAAAUAAeImBZsAAAAASUVORK5CYII=';
      final cache = NvMaskImageCache();
      var notifyCount = 0;
      Completer<void>? nextNotify;
      cache.repaint.addListener(() {
        notifyCount++;
        final c = nextNotify;
        if (c != null && !c.isCompleted) c.complete();
      });

      // Start decode then clear() immediately before the async codec completes.
      expect(cache.lookupOrLoad(transparentPng, luminance: false), isNull);
      cache.clear();
      await Future<void>.delayed(const Duration(milliseconds: 80));
      // Stale decode MUST have been discarded (no repaint notification).
      expect(notifyCount, 0);

      // A fresh lookup after clear() decodes cleanly and notifies once.
      nextNotify = Completer<void>();
      expect(cache.lookupOrLoad(transparentPng, luminance: false), isNull);
      await nextNotify.future.timeout(const Duration(seconds: 5));
      expect(notifyCount, 1);
      expect(cache.lookupOrLoad(transparentPng, luminance: false), isNotNull);
      cache.dispose();
    });

    test('MaskImageKind.cutout punches overlapping holes with De Morgan clipPath', () async {
      // Encode 2 overlapping cutout shapes (tag=1 -> [10..50, 10..50], tag=2 -> [30..70, 10..50]).
      final cut = ByteData(7 * 4)
        ..setUint32(0, nvMaskImageTagCutout, Endian.little)
        ..setUint32(4, 0, Endian.little)
        ..setUint32(8, 2, Endian.little)
        ..setUint32(12, 6, Endian.little)
        ..setUint32(16, 7, Endian.little)
        ..setUint32(20, 1, Endian.little)
        ..setUint32(24, 2, Endian.little);
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 80));
      final box = b.node(const Rect.fromLTWH(0, 0, 100, 80), parent: root);
      b
        ..bits(visualShape, root, VisualTable.background, packRgba(255, 255, 255))
        ..bits(visualShape, box, VisualTable.background, packRgba(255, 0, 0))
        ..bits(visualShape, box, VisualTable.maskImage, 77);
      final res = InMemorySceneResources(<int, (Key64, Uint8List)>{
        77: (VisualTable.maskImageResourceKind, cut.buffer.asUint8List()),
      });
      final resolver = _TwoRectResolver();
      final painter = NvScenePainter();
      final px = await rasterize(
        100,
        80,
        (c) => painter.paint(c, b.tree(), Offset.zero, resources: res, boxShapes: resolver),
      );
      final overlap = pixelAt(px, 100, 40, 30);
      final leftHole = pixelAt(px, 100, 20, 30);
      final rightHole = pixelAt(px, 100, 60, 30);
      final outside = pixelAt(px, 100, 5, 5);
      expect(overlap.$1 > 240 && overlap.$2 > 240 && overlap.$3 > 240, isTrue, reason: 'overlap punched out: $overlap');
      expect(leftHole.$1 > 240 && leftHole.$2 > 240 && leftHole.$3 > 240, isTrue, reason: 'left hole: $leftHole');
      expect(rightHole.$1 > 240 && rightHole.$2 > 240 && rightHole.$3 > 240, isTrue, reason: 'right hole: $rightHole');
      expect(outside.$1 > 240 && outside.$2 < 20 && outside.$3 < 20, isTrue, reason: 'body red: $outside');
      painter.dispose();
    });

    test('MaskImageKind.cutout clip_to_box with protruding hole never leaks paint outside rect', () async {
      // Box rect [20..80, 20..80] with tag=3 protruding hole [-15..25, -15..25] (surface [5..45, 5..45])
      // and an overflowing blue child covering [0..100, 0..100].
      final cutBytes = _encodeCutoutMask(nvMaskCutoutFlagClipToBox, const <int>[3]);
      final resolver = _TwoRectResolver();

      // 1. Raw Canvas path (NvScenePainter.paint -> nvPaintCanvasEffects).
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final box = b.node(const Rect.fromLTWH(20, 20, 60, 60), parent: root);
      final overflowChild = b.node(const Rect.fromLTWH(0, 0, 100, 100), parent: box);
      b
        ..bits(visualShape, root, VisualTable.background, packRgba(255, 255, 255))
        ..bits(visualShape, box, VisualTable.background, packRgba(255, 0, 0))
        ..bits(visualShape, box, VisualTable.maskImage, 78)
        ..bits(visualShape, overflowChild, VisualTable.background, packRgba(0, 0, 255));
      final res = InMemorySceneResources(<int, (Key64, Uint8List)>{
        78: (VisualTable.maskImageResourceKind, cutBytes),
      });
      final painter = NvScenePainter();
      final px = await rasterize(
        100,
        100,
        (c) => painter.paint(c, b.tree(), Offset.zero, resources: res, boxShapes: resolver),
      );
      painter.dispose();
      // (10, 10) is inside (hole \ rect): must stay white, never leak overflowing blue paint!
      final leakedHoleCorner = pixelAt(px, 100, 10, 10);
      final outsideBox = pixelAt(px, 100, 90, 90);
      final insideHole = pixelAt(px, 100, 30, 30);
      final insideKept = pixelAt(px, 100, 65, 65);
      expect(leakedHoleCorner.$1 > 240 && leakedHoleCorner.$2 > 240 && leakedHoleCorner.$3 > 240, isTrue,
          reason: 'canvas protruding hole\\rect must not leak blue: $leakedHoleCorner');
      expect(outsideBox.$1 > 240 && outsideBox.$2 > 240 && outsideBox.$3 > 240, isTrue,
          reason: 'canvas clip_to_box clips outside rect: $outsideBox');
      expect(insideHole.$1 > 240 && insideHole.$2 > 240 && insideHole.$3 > 240, isTrue,
          reason: 'canvas inside hole stays punched out: $insideHole');
      expect(insideKept.$3 > 240 && insideKept.$1 < 20, isTrue,
          reason: 'canvas kept body paints blue: $insideKept');

      // 2. Composited PaintingContext path (nvPushMaskLayer).
      final maskView = NvMaskImageView.tryDecode(cutBytes)!;
      final rootLayer = OffsetLayer();
      final pc = _TestPaintingContext(rootLayer, const Rect.fromLTWH(0, 0, 100, 100));
      final imageCache = NvMaskImageCache();
      pc.canvas.drawRect(const Rect.fromLTWH(0, 0, 100, 100), Paint()..color = const Color(0xFFFFFFFF));
      nvPushMaskLayer(
        pc,
        maskView,
        const Rect.fromLTWH(20, 20, 60, 60),
        imageCache: imageCache,
        boxShapes: resolver,
        shapeCache: NvBoxShapePaths(),
        paintChild: (c, _) => c.canvas.drawRect(
          const Rect.fromLTWH(0, 0, 100, 100),
          Paint()..color = const Color(0xFF0000FF),
        ),
      );
      pc.finish();
      final sb = ui.SceneBuilder();
      rootLayer.addToScene(sb);
      final scene = sb.build();
      final img = await scene.toImage(100, 100);
      final bd = (await img.toByteData(format: ui.ImageByteFormat.rawRgba))!;
      final lpx = bd.buffer.asUint8List(bd.offsetInBytes, bd.lengthInBytes);
      img.dispose();
      scene.dispose();
      rootLayer.dispose();
      imageCache.dispose();

      final layerLeaked = pixelAt(lpx, 100, 10, 10);
      final layerOutside = pixelAt(lpx, 100, 90, 90);
      final layerHole = pixelAt(lpx, 100, 30, 30);
      final layerKept = pixelAt(lpx, 100, 65, 65);
      expect(layerLeaked.$1 > 240 && layerLeaked.$2 > 240 && layerLeaked.$3 > 240, isTrue,
          reason: 'layer protruding hole\\rect must not leak blue: $layerLeaked');
      expect(layerOutside.$1 > 240 && layerOutside.$2 > 240 && layerOutside.$3 > 240, isTrue,
          reason: 'layer clip_to_box clips outside rect: $layerOutside');
      expect(layerHole.$1 > 240 && layerHole.$2 > 240 && layerHole.$3 > 240, isTrue,
          reason: 'layer inside hole stays punched out: $layerHole');
      expect(layerKept.$3 > 240 && layerKept.$1 < 20, isTrue,
          reason: 'layer kept body paints blue: $layerKept');
    });

    test('MaskImageKind.cutout excludes punched holes and clip_to_box bounds in deepestAt hit-testing', () {
      final resolver = _TwoRectResolver();

      // 1. Overlapping cutouts without clip_to_box: punched overlap and holes fall through to root.
      {
        final b = SceneBuilder();
        final root = b.node(const Rect.fromLTWH(0, 0, 100, 80));
        final box = b.node(const Rect.fromLTWH(0, 0, 100, 80), parent: root);
        b.bits(visualShape, box, VisualTable.maskImage, 81);
        final res = InMemorySceneResources(<int, (Key64, Uint8List)>{
          81: (VisualTable.maskImageResourceKind, _encodeCutoutMask(0, const <int>[1, 2])),
        });
        final tree = NvSceneTree(b.build(), resources: res, boxShapes: resolver);
        final rootIdx = tree.s.indexOf(root);
        final boxIdx = tree.s.indexOf(box);
        expect(tree.deepestAt(const Offset(40, 30), (_) => true), rootIdx, reason: 'overlap falls through to root');
        expect(tree.deepestAt(const Offset(20, 30), (_) => true), rootIdx, reason: 'left hole falls through to root');
        expect(tree.deepestAt(const Offset(60, 30), (_) => true), rootIdx, reason: 'right hole falls through to root');
        expect(tree.deepestAt(const Offset(5, 5), (_) => true), boxIdx, reason: 'body outside holes hits box');
      }

      // 2. Protruding hole + overflowing child: clip_to_box=false vs clip_to_box=true.
      for (final clipToBox in const <bool>[false, true]) {
        final b = SceneBuilder();
        final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
        final box = b.node(const Rect.fromLTWH(20, 20, 60, 60), parent: root);
        final child = b.node(const Rect.fromLTWH(0, 0, 100, 100), parent: box);
        b.bits(visualShape, box, VisualTable.maskImage, 82);
        final res = InMemorySceneResources(<int, (Key64, Uint8List)>{
          82: (
            VisualTable.maskImageResourceKind,
            _encodeCutoutMask(clipToBox ? nvMaskCutoutFlagClipToBox : 0, const <int>[3]),
          ),
        });
        final tree = NvSceneTree(b.build(), resources: res, boxShapes: resolver);
        final rootIdx = tree.s.indexOf(root);
        final childIdx = tree.s.indexOf(child);
        expect(tree.deepestAt(const Offset(30, 30), (_) => true), rootIdx,
            reason: 'inside box∩hole misses (clipToBox=$clipToBox)');
        expect(tree.deepestAt(const Offset(10, 10), (_) => true), rootIdx,
            reason: 'protruding hole\\box misses overflowing child (clipToBox=$clipToBox)');
        expect(tree.deepestAt(const Offset(65, 65), (_) => true), childIdx,
            reason: 'inside box\\hole hits child (clipToBox=$clipToBox)');
        expect(tree.deepestAt(const Offset(90, 90), (_) => true), clipToBox ? rootIdx : childIdx,
            reason: 'overflow outside hole gated only when clipToBox=$clipToBox');
      }
    });
  });
}

Uint8List _encodeCutoutMask(int flags, List<int> shapeTags) {
  final count = shapeTags.length;
  final dataStart = 3 + count;
  final bd = ByteData((dataStart + count) * 4)
    ..setUint32(0, nvMaskImageTagCutout, Endian.little)
    ..setUint32(4, flags, Endian.little)
    ..setUint32(8, count, Endian.little);
  for (var i = 0; i < count; i++) {
    bd.setUint32((3 + i) * 4, dataStart + i + 1, Endian.little);
    bd.setUint32((dataStart + i) * 4, shapeTags[i], Endian.little);
  }
  return bd.buffer.asUint8List();
}

final class _TestPaintingContext extends PaintingContext {
  _TestPaintingContext(super.containerLayer, super.estimatedBounds);
  void finish() => stopRecordingIfNeeded();
}

final class _TwoRectResolver implements NvBoxShapeResolver {
  static (double, double, double, double) _bounds(Uint8List shapeBytes) {
    final tag = shapeBytes.isEmpty ? 0 : shapeBytes[0];
    return switch (tag) {
      1 => (10.0, 10.0, 50.0, 50.0),
      3 => (-15.0, -15.0, 25.0, 25.0),
      _ => (30.0, 10.0, 70.0, 50.0),
    };
  }

  @override
  bool resolve(
    Uint8List shapeBytes,
    double x,
    double y,
    double w,
    double h,
    double insetPx, {
    required void Function(double x, double y) moveTo,
    required void Function(double x, double y) lineTo,
    required void Function(double c1x, double c1y, double c2x, double c2y, double x, double y) cubicTo,
    required void Function() close,
  }) {
    final (l, t, r, b) = _bounds(shapeBytes);
    moveTo(x + l, y + t);
    lineTo(x + r, y + t);
    lineTo(x + r, y + b);
    lineTo(x + l, y + b);
    close();
    return true;
  }

  @override
  bool containsPoint(Uint8List shapeBytes, double px, double py, double w, double h) {
    final (l, t, r, b) = _bounds(shapeBytes);
    return px >= l && px <= r && py >= t && py <= b;
  }
}
