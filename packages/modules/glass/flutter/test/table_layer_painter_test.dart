import 'dart:io';
import 'dart:ui' as ui;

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

  test('renders Regular, Clear, and Tinted glass cards over rich colorful backdrop', () async {
    final b = SceneBuilder();
    final root = b.node(const Rect.fromLTWH(0, 0, 480, 200));
    final band1 = b.node(const Rect.fromLTWH(0, 0, 160, 200), parent: root);
    final band2 = b.node(const Rect.fromLTWH(160, 0, 160, 200), parent: root);
    final band3 = b.node(const Rect.fromLTWH(320, 0, 160, 200), parent: root);
    final orb = b.node(const Rect.fromLTWH(110, 45, 110, 110), parent: root);
    final orb2 = b.node(const Rect.fromLTWH(275, 35, 120, 120), parent: root);
    final regular = b.node(const Rect.fromLTWH(20, 30, 136, 140), parent: root);
    final clear = b.node(const Rect.fromLTWH(172, 30, 136, 140), parent: root);
    final tinted = b.node(const Rect.fromLTWH(324, 30, 136, 140), parent: root);
    b
      ..bits(visualShape, band1, VisualTable.background, packRgba(79, 70, 229))
      ..bits(visualShape, band2, VisualTable.background, packRgba(217, 70, 239))
      ..bits(visualShape, band3, VisualTable.background, packRgba(255, 140, 82))
      ..bits(visualShape, orb, VisualTable.background, packRgba(34, 211, 238))
      ..f32(visualShape, orb, VisualTable.borderRadius, 55.0)
      ..bits(visualShape, orb2, VisualTable.background, packRgba(16, 185, 129))
      ..f32(visualShape, orb2, VisualTable.borderRadius, 60.0)
      ..pinSlot(_glassShape, 29)
      ..bits(_glassShape, regular, GlassTable.variant, NvGlassVariant.regular)
      ..bits(_glassShape, regular, GlassTable.glassFlags, NvGlassPolicy.glassFlagContinuousCorners)
      ..f32(visualShape, regular, VisualTable.borderRadius, 22.0)
      ..primarySlot(regular, 29)
      ..bits(_glassShape, clear, GlassTable.variant, NvGlassVariant.clear)
      ..bits(_glassShape, clear, GlassTable.glassFlags, NvGlassPolicy.glassFlagContinuousCorners)
      ..f32(visualShape, clear, VisualTable.borderRadius, 22.0)
      ..primarySlot(clear, 29)
      ..bits(_glassShape, tinted, GlassTable.variant, NvGlassVariant.tinted)
      ..bits(_glassShape, tinted, GlassTable.glassFlags, NvGlassPolicy.glassFlagInteractive | NvGlassPolicy.glassFlagContinuousCorners)
      ..optBits(_glassShape, tinted, GlassTable.tint, packRgba(56, 189, 248, 96))
      ..f32(visualShape, tinted, VisualTable.borderRadius, 22.0)
      ..primarySlot(tinted, 29);

    final glassPainter = NvGlassTableLayerPainter(preloadShader: false);
    final painter = NvScenePainter(layerPainters: <NvTableLayerPainter>[glassPainter]);
    final rootLayer = OffsetLayer();
    final pc = PaintingContext(rootLayer, const Rect.fromLTWH(0, 0, 480, 200));
    painter.paintWithContext(pc, b.tree(), Offset.zero);
    pc.stopRecordingIfNeeded();

    final builder = ui.SceneBuilder();
    rootLayer.addToScene(builder);
    final scene = builder.build();
    final image = await scene.toImage(480, 200);
    final png = await image.toByteData(format: ui.ImageByteFormat.png);
    expect(png, isNotNull);
    expect(png!.lengthInBytes, greaterThan(1000));

    final outPath = Platform.environment['NV_GLASS_FLUTTER_SHOT'];
    if (outPath != null && outPath.isNotEmpty) {
      File(outPath).writeAsBytesSync(png.buffer.asUint8List());
    }
    image.dispose();
    scene.dispose();
    rootLayer.dispose();
    painter.dispose();
    glassPainter.dispose();
  });
}
