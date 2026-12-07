import 'dart:typed_data';

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/support.dart';

const _white = (255, 255, 255, 255);
const _red = (255, 0, 0, 255);
const _blue = (0, 0, 255, 255);

void _fill(SceneBuilder b, int node, int color) => b.bits(visualShape, node, VisualTable.background, color);

Future<Uint8List> _paint(SceneBuilder b, {Map<int, (Key64, Uint8List)> payloads = const <int, (Key64, Uint8List)>{}}) {
  final painter = NvScenePainter();
  final res = InMemorySceneResources(payloads);
  return rasterize(100, 100, (canvas) => painter.paint(canvas, b.tree(), Offset.zero, resources: res));
}

void main() {
  group('Clip, continuous corners, and fading edges', () {
    test('NvOverflow.clip clips children without marking node scrollable', () async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final clipper = b.node(const Rect.fromLTWH(10, 10, 40, 40), parent: root);
      final child = b.node(const Rect.fromLTWH(10, 10, 80, 40), parent: clipper);
      _fill(b, root, packRgba(255, 255, 255));
      _fill(b, child, packRgba(0, 0, 255));
      b.bits(visualShape, clipper, VisualTable.overflowX, NvOverflow.clip);

      final tree = b.tree();
      final clipIdx = tree.s.indexOf(clipper);
      expect(tree.clipsChildren(clipIdx), isTrue);
      expect(tree.isScrollContainer(clipIdx), isFalse);

      final px = await _paint(b);
      expect(pixelAt(px, 100, 30, 30), _blue, reason: 'inside overflow:clip bounds paints');
      expect(pixelAt(px, 100, 70, 30), _white, reason: 'outside overflow:clip bounds is clipped');
    });

    test('continuous corner curve differs from circular corner at shoulder', () async {
      Future<Uint8List> renderCurve(int curve) {
        final b = SceneBuilder();
        final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
        final box = b.node(const Rect.fromLTWH(10, 10, 80, 80), parent: root);
        _fill(b, root, packRgba(255, 255, 255));
        _fill(b, box, packRgba(255, 0, 0));
        b
          ..f32(visualShape, box, VisualTable.borderRadius, 24)
          ..bits(visualShape, box, VisualTable.cornerCurve, curve);
        return _paint(b);
      }

      final circular = await renderCurve(NvCornerCurve.circular);
      final continuous = await renderCurve(NvCornerCurve.continuous);
      expect(pixelAt(continuous, 100, 50, 50), _red, reason: 'squircle center is filled');
      expect(pixelAt(continuous, 100, 11, 11), _white, reason: 'squircle outer corner is cut out');
      var diffCount = 0;
      for (var i = 0; i < circular.length; i += 4) {
        if ((circular[i + 1] - continuous[i + 1]).abs() > 16) diffCount++;
      }
      expect(diffCount, greaterThan(0), reason: 'continuous squircle differs visibly from circular arc');
    });

    test('clip-path circle clips corners and keeps center', () async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final box = b.node(const Rect.fromLTWH(10, 10, 80, 80), parent: root);
      _fill(b, root, packRgba(255, 255, 255));
      _fill(b, box, packRgba(0, 0, 255));
      b.bits(visualShape, box, VisualTable.clipPath, 7);

      final payloads = <int, (Key64, Uint8List)>{
        7: (VisualTable.clipPathResourceKind, encodeClipShapeCircle(0.5, 0.5, 0.5)),
      };
      final px = await _paint(b, payloads: payloads);
      expect(pixelAt(px, 100, 50, 50), _blue, reason: 'center inside circle clip-path paints');
      expect(pixelAt(px, 100, 12, 12), _white, reason: 'corner outside circle clip-path is clipped');
    });

    test('clip-path inset uses logical pixel insets', () async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final box = b.node(const Rect.fromLTWH(0, 0, 100, 100), parent: root);
      _fill(b, root, packRgba(255, 255, 255));
      _fill(b, box, packRgba(0, 0, 255));
      b.bits(visualShape, box, VisualTable.clipPath, 8);

      final payloads = <int, (Key64, Uint8List)>{
        8: (VisualTable.clipPathResourceKind, encodeClipShapeInset(10, 20, 15, 5, 0)),
      };
      final px = await _paint(b, payloads: payloads);
      expect(pixelAt(px, 100, 50, 50), _blue, reason: 'inside logical-pixel inset [5..80, 10..85]');
      expect(pixelAt(px, 100, 3, 50), _white, reason: 'left of 5px inset is clipped');
      expect(pixelAt(px, 100, 82, 50), _white, reason: 'right of 20px inset is clipped');
      expect(pixelAt(px, 100, 50, 8), _white, reason: 'above 10px inset is clipped');
      expect(pixelAt(px, 100, 50, 87), _white, reason: 'below 15px inset is clipped');
    });

    test('fadingEdgeLength fades scrolled vertical edges toward background', () async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final scroller = b.node(const Rect.fromLTWH(0, 0, 100, 100), parent: root);
      final content = b.node(const Rect.fromLTWH(0, 0, 100, 300), parent: scroller);
      _fill(b, root, packRgba(255, 255, 255));
      _fill(b, content, packRgba(0, 0, 255));
      b
        ..bits(visualShape, scroller, VisualTable.overflowY, NvOverflow.scroll)
        ..scrollOffset(scroller, 0, 80)
        ..f32(scrollShape, scroller, ScrollTable.fadingEdgeLength, 24);

      final px = await _paint(b);
      final (midR, midG, midB, _) = pixelAt(px, 100, 50, 50);
      expect((midR, midG, midB), (0, 0, 255), reason: 'middle of viewport stays opaque blue');
      final (topR, topG, topB, _) = pixelAt(px, 100, 50, 2);
      expect(topR, greaterThan(150), reason: 'top edge fades toward white background ($topR,$topG,$topB)');
      final (botR, botG, botB, _) = pixelAt(px, 100, 50, 97);
      expect(botR, greaterThan(150), reason: 'bottom edge fades toward white background ($botR,$botG,$botB)');
    });
  });
}
