import 'package:flutter/foundation.dart' show ChangeNotifier, Listenable;
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

import 'src/test_support.dart';

final class _FakeTextureLayerPainter implements NvTableLayerPainter {
  _FakeTextureLayerPainter({this.repaint});

  static final Key64 key = constId('nv.test.external_layer');
  static final FieldSpec textureIdField = FieldSpec(0, FieldKind.u32);

  final List<(int, Rect, double)> painted = <(int, Rect, double)>[];
  bool sawMatchingInnerContext = false;

  @override
  Key64 get tableKey => key;

  @override
  final Listenable? repaint;

  @override
  void paintLayer(
    PaintingContext context,
    NvPaintContext ctx,
    TableReader table,
    int row,
    int index,
    Rect rect,
    double radius,
  ) {
    final texId = table.u32(row, textureIdField);
    sawMatchingInnerContext = identical(ctx.paintingContext, context);
    painted.add((texId, rect, radius));
    context.addLayer(TextureLayer(rect: rect, textureId: texId));
  }
}

final class _TestPaintingContext extends PaintingContext {
  _TestPaintingContext(super.containerLayer, super.estimatedBounds);

  void finish() => stopRecordingIfNeeded();
}

List<Layer> _flattenLayers(Layer root) {
  final out = <Layer>[];
  void walk(Layer layer) {
    out.add(layer);
    if (layer is ContainerLayer) {
      var child = layer.firstChild;
      while (child != null) {
        walk(child);
        child = child.nextSibling;
      }
    }
  }

  walk(root);
  return out;
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('NvTableLayerPainter emits TextureLayer in exact Z-order with clips, transforms, opacity, and overlays', () {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 400, 300));
    // Background sibling painted BEFORE external texture
    final bg = b.node(const Rect.fromLTWH(0, 0, 400, 300), parent: root);
    b.bits(visualShape, bg, VisualTable.background, 0xFF102030);

    // Node carrying an external texture table with borderRadius, transform, and opacity
    final texNode = b.node(const Rect.fromLTWH(20, 30, 200, 150), parent: root);
    b
      ..f32(visualShape, texNode, VisualTable.borderRadius, 12.0)
      ..f32(visualShape, texNode, VisualTable.opacity, 0.8)
      ..f32(transformShape, texNode, TransformTable.translateX, 10.0);
    final shape = TableShape(_FakeTextureLayerPainter.key, 1, true, const <int>[0]);
    b.bits(shape, texNode, _FakeTextureLayerPainter.textureIdField, 77);

    // Foreground sibling painted AFTER external texture (e.g., HUD overlay)
    final fg = b.node(const Rect.fromLTWH(20, 30, 80, 40), parent: root);
    b.bits(visualShape, fg, VisualTable.background, 0xCCFFFFFF);

    // Top-layer overlay above everything
    final overlayNode = b.node(const Rect.fromLTWH(100, 100, 120, 60), parent: root);
    b
      ..bits(visualShape, overlayNode, VisualTable.background, 0xFF223344)
      ..overlay(overlayNode, const Rect.fromLTWH(100, 100, 120, 60), flags: 1);

    final repaint = ChangeNotifier();
    final layerPainter = _FakeTextureLayerPainter(repaint: repaint);
    expect(layerPainter.repaint, same(repaint));
    final painter = NvScenePainter(layerPainters: <NvTableLayerPainter>[layerPainter]);
    expect(painter.hasLayerPainters, isTrue);

    final container = OffsetLayer();
    final context = _TestPaintingContext(container, const Rect.fromLTWH(0, 0, 400, 300));
    painter.paintWithContext(context, b.tree(), Offset.zero);
    context.finish();

    expect(layerPainter.painted, hasLength(1));
    expect(layerPainter.sawMatchingInnerContext, isTrue, reason: 'ctx.paintingContext must match inner clip context');
    expect(layerPainter.painted.single.$1, 77);
    expect(layerPainter.painted.single.$2, const Rect.fromLTWH(20, 30, 200, 150));
    expect(layerPainter.painted.single.$3, 12.0);

    final layers = _flattenLayers(container);
    final texIdx = layers.indexWhere((l) => l is TextureLayer && l.textureId == 77);
    expect(texIdx, greaterThan(0), reason: 'TextureLayer must be emitted in the composited layer tree');
    // Wrapped by OpacityLayer, TransformLayer, and ClipRRectLayer before TextureLayer
    expect(layers.sublist(0, texIdx).any((l) => l is OpacityLayer), isTrue);
    expect(layers.sublist(0, texIdx).any((l) => l is TransformLayer), isTrue);
    expect(layers.sublist(0, texIdx).any((l) => l is ClipRRectLayer), isTrue);
    // Preceding background PictureLayer sits before TextureLayer, and following HUD/overlay PictureLayer sits AFTER it
    expect(layers.sublist(0, texIdx).any((l) => l is PictureLayer), isTrue);
    expect(layers.sublist(texIdx + 1).any((l) => l is PictureLayer), isTrue);
  });

  test('paintWithContext stays on zero-layer fast path when scene has no matching layer table', () {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 200, 100));
    b.bits(visualShape, root, VisualTable.background, 0xFF0000FF);

    final layerPainter = _FakeTextureLayerPainter();
    final painter = NvScenePainter(layerPainters: <NvTableLayerPainter>[layerPainter]);

    final container = OffsetLayer();
    final context = _TestPaintingContext(container, const Rect.fromLTWH(0, 0, 200, 100));
    painter.paintWithContext(context, b.tree(), Offset.zero);
    context.finish();

    expect(layerPainter.painted, isEmpty);
    final layers = _flattenLayers(container);
    expect(layers.whereType<TextureLayer>(), isEmpty);
    expect(layers.whereType<PictureLayer>(), hasLength(1));
  });
}
