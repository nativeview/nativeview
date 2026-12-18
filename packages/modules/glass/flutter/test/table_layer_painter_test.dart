import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_glass_flutter/nativeview_glass_flutter.dart';

final _glassShape = TableShape(
  GlassTable.key,
  GlassTable.words,
  !GlassTable.dense,
  GlassTable.defaults,
);

NvSceneTree _glassScene({
  int variant = NvGlassVariant.regular,
  int flags = 0,
  int? tint,
  double borderRadius = 16.0,
  Rect glassRect = const Rect.fromLTWH(20, 20, 60, 60),
}) {
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
  final leftBg = b.node(const Rect.fromLTWH(0, 0, 50, 100), parent: root);
  final rightBg = b.node(const Rect.fromLTWH(50, 0, 50, 100), parent: root);
  final glassNode = b.node(glassRect, parent: root);
  b
    ..bits(visualShape, leftBg, VisualTable.background, packRgba(230, 30, 120))
    ..bits(visualShape, rightBg, VisualTable.background, packRgba(20, 180, 240))
    ..pinSlot(_glassShape, 29)
    ..bits(_glassShape, glassNode, GlassTable.variant, variant)
    ..bits(_glassShape, glassNode, GlassTable.glassFlags, flags)
    ..primarySlot(glassNode, 29);
  if (tint != null) {
    b.optBits(_glassShape, glassNode, GlassTable.tint, tint);
  }
  if (borderRadius > 0.0) {
    b.f32(visualShape, glassNode, VisualTable.borderRadius, borderRadius);
  }
  return b.tree();
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('NvGlassTableLayerPainter blurs, tints, and paints specular rim over split backdrop', () async {
    final glassPainter = NvGlassTableLayerPainter(preloadShader: false);
    final painter = NvScenePainter(layerPainters: <NvTableLayerPainter>[glassPainter]);

    final px = await rasterizeWithContext(
      100,
      100,
      (pc) => painter.paintWithContext(
        pc,
        _glassScene(flags: NvGlassPolicy.glassFlagInteractive),
        Offset.zero,
      ),
    );
    // Outside glass remains pure magenta / cyan.
    expect(pixelAt(px, 100, 5, 5), (230, 30, 120, 255));
    expect(pixelAt(px, 100, 95, 5), (20, 180, 240, 255));

    // Inside glass at the seam blends across the split and lifts luminosity.
    final seam = pixelAt(px, 100, 50, 50);
    expect(seam.$1, greaterThan(60), reason: 'magenta bled into glass seam: $seam');
    expect(seam.$3, greaterThan(100), reason: 'cyan bled into glass seam: $seam');

    // Container variant does not paint a solid backdrop plate.
    final containerPx = await rasterizeWithContext(
      100,
      100,
      (pc) => painter.paintWithContext(
        pc,
        _glassScene(variant: NvGlassVariant.container),
        Offset.zero,
      ),
    );
    expect(pixelAt(containerPx, 100, 48, 50), (230, 30, 120, 255));
    expect(pixelAt(containerPx, 100, 52, 50), (20, 180, 240, 255));

    painter.dispose();
    glassPainter.dispose();
  });
}
