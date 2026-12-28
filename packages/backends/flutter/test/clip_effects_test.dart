import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart' show Listenable;
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/live_runtime.dart';
import 'src/support.dart';

const _white = (255, 255, 255, 255);
const _red = (255, 0, 0, 255);
const _blue = (0, 0, 255, 255);

const _dummyLayerTableKey = Key64(0x13572468, 0x9ABCDEF0);
final _dummyLayerShape = TableShape(_dummyLayerTableKey, 1, true, const <int>[0]);

final class _TestPaintingContext extends PaintingContext {
  _TestPaintingContext(super.containerLayer, super.estimatedBounds);
  void finish() => stopRecordingIfNeeded();
}

int _f32Bits(double v) => (ByteData(4)..setFloat32(0, v, Endian.little)).getUint32(0, Endian.little);

final class _ProbeLayerPainter implements NvTableLayerPainter {
  int painted = 0;

  @override
  Key64 get tableKey => _dummyLayerTableKey;

  @override
  Listenable? get repaint => null;

  @override
  void paintLayer(PaintingContext context, NvPaintContext ctx, TableReader table, int row, int index, Rect rect, double radius) {
    painted++;
    context.addLayer(OpacityLayer(alpha: 255));
  }
}

List<Layer> _collectLayers(ContainerLayer root) {
  final out = <Layer>[];
  void visit(Layer? node) {
    for (var cur = node; cur != null; cur = cur.nextSibling) {
      out.add(cur);
      if (cur is ContainerLayer) visit(cur.firstChild);
    }
  }
  visit(root.firstChild);
  return out;
}

void _fill(SceneBuilder b, int node, int color) => b.bits(visualShape, node, VisualTable.background, color);

/// `clip_path` shapes resolve through `libnv_runtime`'s `nv_box_shape_*` kernel.
late BoxShapeFfiResolver _boxShapes;

Future<Uint8List> _paint(SceneBuilder b, {Map<int, (Key64, Uint8List)> payloads = const <int, (Key64, Uint8List)>{}}) {
  final painter = NvScenePainter();
  final res = InMemorySceneResources(payloads);
  return rasterize(
    100, 100, (canvas) => painter.paint(canvas, b.tree(), Offset.zero, resources: res, boxShapes: _boxShapes));
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();
  setUpAll(() => _boxShapes = BoxShapeFfiResolver(RuntimeApi.open(runtimeLib('NV_RUNTIME_LIB', 'nv_runtime'))));
  tearDownAll(() => _boxShapes.dispose());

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
        7: (VisualTable.clipPathResourceKind, encodeBoxShapeCircle(0.5, 0.5, 0.5)),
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
        8: (VisualTable.clipPathResourceKind, encodeBoxShapeInset(10, 20, 15, 5, 0)),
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

    test('clip-path polygon uses EvenOdd fill and gates deepestAt hit-testing', () async {
      // Classic 5-point self-intersecting star: center (0.5, 0.5) has winding 2 (excluded by EvenOdd).
      const star = <(double, double)>[
        (0.50, 0.00),
        (0.20, 1.00),
        (1.00, 0.38),
        (0.00, 0.38),
        (0.80, 1.00),
      ];
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final box = b.node(const Rect.fromLTWH(0, 0, 100, 100), parent: root);
      _fill(b, root, packRgba(255, 255, 255));
      _fill(b, box, packRgba(0, 0, 255));
      b.bits(visualShape, box, VisualTable.clipPath, 9);

      final payloads = <int, (Key64, Uint8List)>{
        9: (VisualTable.clipPathResourceKind, encodeBoxShapePolygon(star)),
      };
      final px = await _paint(b, payloads: payloads);
      expect(pixelAt(px, 100, 50, 50), _white, reason: 'EvenOdd star center hole is clipped out');
      expect(pixelAt(px, 100, 50, 18), _blue, reason: 'EvenOdd star top arm stays filled');

      final res = InMemorySceneResources(payloads);
      final tree = NvSceneTree(b.build(), resources: res, boxShapes: _boxShapes);
      final boxIdx = tree.s.indexOf(box);
      final rootIdx = tree.s.indexOf(root);
      expect(tree.deepestAt(const Offset(50, 50), (_) => true), rootIdx,
          reason: 'EvenOdd star center hole misses clipped box and falls through to root');
      expect(tree.deepestAt(const Offset(50, 18), (_) => true), boxIdx,
          reason: 'point inside star top arm hits clipped box');
    });

    test('clip-path BoxShape::Path honors NonZero vs EvenOdd fill rule in paint and hit-test', () async {
      // Same 5-point self-intersecting star in pixel coordinates: NonZero fills & hits center (50, 52),
      // EvenOdd clips out center to white & misses box.
      const starPx = <(double, double)>[
        (50.0, 0.0),
        (80.0, 100.0),
        (0.0, 38.0),
        (100.0, 38.0),
        (20.0, 100.0),
      ];
      final nzBytes = encodeBoxShapePathPoints(starPx, nonZero: true);
      final eoBytes = encodeBoxShapePathPoints(starPx, nonZero: false);
      expect(nvBoxShapeIsNonZero(nzBytes), isTrue);
      expect(nvBoxShapeIsNonZero(eoBytes), isFalse);

      Future<(Uint8List, NvSceneTree, int, int)> runCase(Uint8List bytes) async {
        final b = SceneBuilder();
        final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
        final box = b.node(const Rect.fromLTWH(0, 0, 100, 100), parent: root);
        _fill(b, root, packRgba(255, 255, 255));
        _fill(b, box, packRgba(0, 0, 255));
        b.bits(visualShape, box, VisualTable.clipPath, 15);
        final payloads = <int, (Key64, Uint8List)>{
          15: (VisualTable.clipPathResourceKind, bytes),
        };
        final px = await _paint(b, payloads: payloads);
        final res = InMemorySceneResources(payloads);
        final tree = NvSceneTree(b.build(), resources: res, boxShapes: _boxShapes);
        return (px, tree, tree.s.indexOf(root), tree.s.indexOf(box));
      }

      final (nzPx, nzTree, nzRoot, nzBox) = await runCase(nzBytes);
      expect(pixelAt(nzPx, 100, 50, 52), _blue, reason: 'NonZero SVG path star center is filled');
      expect(pixelAt(nzPx, 100, 50, 18), _blue, reason: 'NonZero SVG path star arm is filled');
      expect(pixelAt(nzPx, 100, 5, 5), _white, reason: 'Outside star stays white');
      expect(nzTree.deepestAt(const Offset(50, 52), (_) => true), nzBox, reason: 'NonZero center hits');

      final (eoPx, eoTree, eoRoot, eoBox) = await runCase(eoBytes);
      expect(pixelAt(eoPx, 100, 50, 52), _white, reason: 'EvenOdd SVG path star center is clipped out');
      expect(pixelAt(eoPx, 100, 50, 18), _blue, reason: 'EvenOdd SVG path star arm is filled');
      expect(eoTree.deepestAt(const Offset(50, 52), (_) => true), eoRoot, reason: 'EvenOdd center misses');
      expect(eoTree.deepestAt(const Offset(50, 18), (_) => true), eoBox, reason: 'EvenOdd arm hits');
    });

    test('contentSize honors ScrollTable virtualTotalWidth and virtualTotalHeight', () {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final scroller = b.node(const Rect.fromLTWH(0, 0, 100, 100), parent: root);
      b.node(const Rect.fromLTWH(0, 0, 100, 40), parent: scroller);
      b
        ..bits(visualShape, scroller, VisualTable.overflowY, NvOverflow.scroll)
        ..optBits(scrollShape, scroller, ScrollTable.virtualTotalWidth, _f32Bits(420))
        ..optBits(scrollShape, scroller, ScrollTable.virtualTotalHeight, _f32Bits(1200));

      final tree = b.tree();
      final size = tree.contentSize(tree.s.indexOf(scroller));
      expect(size.width, closeTo(420.0, 1e-3));
      expect(size.height, closeTo(1200.0, 1e-3));
    });

    test('paintWithContext uses ClipPathLayer and ShaderMaskLayer without unbalanced Canvas saves', () {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final scroller = b.node(const Rect.fromLTWH(0, 0, 100, 100), parent: root);
      final child = b.node(const Rect.fromLTWH(0, 0, 100, 260), parent: scroller);
      _fill(b, root, packRgba(255, 255, 255));
      _fill(b, child, packRgba(0, 0, 255));
      b
        ..bits(visualShape, scroller, VisualTable.overflowY, NvOverflow.scroll)
        ..bits(visualShape, scroller, VisualTable.clipPath, 11)
        ..scrollOffset(scroller, 0, 60)
        ..f32(scrollShape, scroller, ScrollTable.fadingEdgeLength, 20)
        ..f32(visualShape, child, VisualTable.opacity, 0.5)
        ..f32(transformShape, child, TransformTable.translateX, 4)
        ..attach(_dummyLayerShape, child);

      final payloads = <int, (Key64, Uint8List)>{
        11: (VisualTable.clipPathResourceKind, encodeBoxShapeCircle(0.5, 0.5, 0.5)),
      };
      final probe = _ProbeLayerPainter();
      final painter = NvScenePainter(layerPainters: [probe]);
      final res = InMemorySceneResources(payloads);
      final rootLayer = OffsetLayer();
      final pc = _TestPaintingContext(rootLayer, const Rect.fromLTWH(0, 0, 100, 100));
      painter.paintWithContext(pc, NvSceneTree(b.build(), resources: res, boxShapes: _boxShapes), Offset.zero, resources: res);
      pc.finish();

      expect(probe.painted, 1, reason: 'layer painter executed under composited PaintingContext');
      final layers = _collectLayers(rootLayer);
      expect(layers.whereType<ClipPathLayer>(), isNotEmpty, reason: 'clip-path pushed a ClipPathLayer');
      expect(layers.whereType<ShaderMaskLayer>(), isNotEmpty, reason: 'fadingEdgeLength pushed a ShaderMaskLayer');
      expect(layers.whereType<OpacityLayer>(), isNotEmpty, reason: 'child opacity layer pushed cleanly');
      expect(layers.whereType<TransformLayer>(), isNotEmpty, reason: 'child transform layer pushed cleanly');

      // Ensure SceneBuilder can materialize the whole layer tree with zero engine assertions.
      final sb = ui.SceneBuilder();
      rootLayer.addToScene(sb);
      final scene = sb.build();
      scene.dispose();
    });
  });
}
