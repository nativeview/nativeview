import 'dart:async';
import 'dart:typed_data';

import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter/src/scene_blend_mask.dart';

import 'src/support.dart';

Uint8List _encodeLinearMask(int mode, double angleDeg, List<(double, int)> stops) {
  final words = nvMaskImageLinearHdrWords + stops.length * 2;
  final bd = ByteData(words * 4);
  bd.setUint32(0, nvMaskImageTagLinear | (mode << nvMaskImageModeShift), Endian.little);
  bd.setFloat32(4, angleDeg, Endian.little);
  bd.setUint32(8, stops.length, Endian.little);
  for (var i = 0; i < stops.length; i++) {
    bd.setFloat32((nvMaskImageLinearHdrWords + i * 2) * 4, stops[i].$1, Endian.little);
    bd.setUint32((nvMaskImageLinearHdrWords + i * 2 + 1) * 4, stops[i].$2, Endian.little);
  }
  return bd.buffer.asUint8List();
}

Uint8List _encodeRadialMask(int mode, double cx, double cy, double rx, double ry, List<(double, int)> stops) {
  final words = nvMaskImageRadialHdrWords + stops.length * 2;
  final bd = ByteData(words * 4);
  bd.setUint32(0, nvMaskImageTagRadial | (mode << nvMaskImageModeShift), Endian.little);
  bd.setFloat32(4, cx, Endian.little);
  bd.setFloat32(8, cy, Endian.little);
  bd.setFloat32(12, rx, Endian.little);
  bd.setFloat32(16, ry, Endian.little);
  bd.setUint32(20, stops.length, Endian.little);
  for (var i = 0; i < stops.length; i++) {
    bd.setFloat32((nvMaskImageRadialHdrWords + i * 2) * 4, stops[i].$1, Endian.little);
    bd.setUint32((nvMaskImageRadialHdrWords + i * 2 + 1) * 4, stops[i].$2, Endian.little);
  }
  return bd.buffer.asUint8List();
}

Uint8List _encodeConicMask(int mode, double cx, double cy, double startRad, List<(double, int)> stops) {
  final words = nvMaskImageConicHdrWords + stops.length * 2;
  final bd = ByteData(words * 4);
  bd.setUint32(0, nvMaskImageTagConic | (mode << nvMaskImageModeShift), Endian.little);
  bd.setFloat32(4, cx, Endian.little);
  bd.setFloat32(8, cy, Endian.little);
  bd.setFloat32(12, startRad, Endian.little);
  bd.setUint32(16, stops.length, Endian.little);
  for (var i = 0; i < stops.length; i++) {
    bd.setFloat32((nvMaskImageConicHdrWords + i * 2) * 4, stops[i].$1, Endian.little);
    bd.setUint32((nvMaskImageConicHdrWords + i * 2 + 1) * 4, stops[i].$2, Endian.little);
  }
  return bd.buffer.asUint8List();
}

Uint8List _encodeImageMask(int mode, String uri) {
  final utf8 = encodeUtf8Strict(uri);
  final uriWords = (utf8.length + 3) >>> 2;
  final out = Uint8List((nvMaskImageImageHdrWords + uriWords) * 4);
  final bd = ByteData.sublistView(out);
  bd.setUint32(0, nvMaskImageTagImage | (mode << nvMaskImageModeShift), Endian.little);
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
  });
}
