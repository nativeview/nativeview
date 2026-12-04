import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_blur_flutter/nativeview_blur_flutter.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';

final _blurShape = TableShape(
  BlurSurfaceTable.key,
  BlurSurfaceTable.words,
  !BlurSurfaceTable.dense,
  BlurSurfaceTable.defaults,
);

/// Builds a 100x100 scene with a sharp red (x=0..50) / blue (x=50..100) split backdrop and a
/// `BlurSurface` overlay node centered at `blurRect`.
NvSceneTree _blurScene({
  int material = NvBlurMaterial.regular,
  double intensity = 1.0,
  int? tint,
  double borderRadius = 0.0,
  Rect blurRect = const Rect.fromLTWH(20, 20, 60, 60),
}) {
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
  final leftBg = b.node(const Rect.fromLTWH(0, 0, 50, 100), parent: root);
  final rightBg = b.node(const Rect.fromLTWH(50, 0, 50, 100), parent: root);
  final blurNode = b.node(blurRect, parent: root);
  b
    ..bits(visualShape, leftBg, VisualTable.background, packRgba(255, 0, 0))
    ..bits(visualShape, rightBg, VisualTable.background, packRgba(0, 0, 255))
    ..pinSlot(_blurShape, 29)
    ..bits(_blurShape, blurNode, BlurSurfaceTable.material, material)
    ..f32(_blurShape, blurNode, BlurSurfaceTable.intensity, intensity)
    ..primarySlot(blurNode, 29);
  if (tint != null) {
    b.optBits(_blurShape, blurNode, BlurSurfaceTable.tint, tint);
  }
  if (borderRadius > 0.0) {
    b.f32(visualShape, blurNode, VisualTable.borderRadius, borderRadius);
  }
  return b.tree();
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('NvBlurTableLayerPainter blurs backdrop across sharp split and applies tint overlay', () async {
    final painter = NvScenePainter(layerPainters: <NvTableLayerPainter>[NvBlurTableLayerPainter()]);

    final blurredPx = await rasterizeWithContext(
      100,
      100,
      (pc) => painter.paintWithContext(pc, _blurScene(intensity: 1.0), Offset.zero),
    );
    // Outside blur rect remains sharp red / sharp blue.
    expect(pixelAt(blurredPx, 100, 5, 5), (255, 0, 0, 255), reason: 'outside blur stays pure red');
    expect(pixelAt(blurredPx, 100, 95, 5), (0, 0, 255, 255), reason: 'outside blur stays pure blue');
    // Inside blur rect at the red/blue seam (50, 50), BackdropFilter blends both channels.
    final seam = pixelAt(blurredPx, 100, 50, 50);
    expect(seam.$1, greaterThan(30), reason: 'red bled into blurred seam: $seam');
    expect(seam.$3, greaterThan(30), reason: 'blue bled into blurred seam: $seam');

    // Intensity 0 leaves the sharp red/blue seam completely unblurred.
    final sharpPx = await rasterizeWithContext(
      100,
      100,
      (pc) => painter.paintWithContext(pc, _blurScene(intensity: 0.0), Offset.zero),
    );
    expect(pixelAt(sharpPx, 100, 48, 50), (255, 0, 0, 255), reason: 'zero intensity stays sharp left');
    expect(pixelAt(sharpPx, 100, 52, 50), (0, 0, 255, 255), reason: 'zero intensity stays sharp right');

    // Tint overlay adds green channel across the blurred surface.
    final tintedPx = await rasterizeWithContext(
      100,
      100,
      (pc) => painter.paintWithContext(
        pc,
        _blurScene(intensity: 0.8, tint: packRgba(0, 255, 0, 128)),
        Offset.zero,
      ),
    );
    expect(pixelAt(tintedPx, 100, 50, 50).$2, greaterThan(80), reason: 'green tint applied over blur');
    expect(pixelAt(tintedPx, 100, 5, 5).$2, 0, reason: 'tint clipped strictly to blur rect');
    painter.dispose();
  });

  test('borderRadius clips blur corners, empty rect is safe, and bare NvScenePainter does not blur', () async {
    final painter = NvScenePainter(layerPainters: <NvTableLayerPainter>[NvBlurTableLayerPainter()]);

    final clippedPx = await rasterizeWithContext(
      100,
      100,
      (pc) => painter.paintWithContext(
        pc,
        _blurScene(
          intensity: 1.0,
          tint: packRgba(0, 255, 0, 200),
          borderRadius: 28.0,
          blurRect: const Rect.fromLTWH(20, 20, 60, 60),
        ),
        Offset.zero,
      ),
    );
    // Corner (21, 21) is inside bounding box but outside radius=28 rounded rect -> pure red, zero green.
    expect(pixelAt(clippedPx, 100, 21, 21), (255, 0, 0, 255), reason: 'rounded corner clipped outside blur');
    expect(pixelAt(clippedPx, 100, 50, 50).$2, greaterThan(100), reason: 'center receives blur + green tint');

    final emptyPx = await rasterizeWithContext(
      100,
      100,
      (pc) => painter.paintWithContext(pc, _blurScene(blurRect: Rect.zero), Offset.zero),
    );
    expect(pixelAt(emptyPx, 100, 48, 50), (255, 0, 0, 255));

    final bare = NvScenePainter();
    final barePx = await rasterizeWithContext(
      100,
      100,
      (pc) => bare.paintWithContext(pc, _blurScene(intensity: 1.0), Offset.zero),
    );
    expect(pixelAt(barePx, 100, 48, 50), (255, 0, 0, 255), reason: 'bare painter ignores BlurSurface');
    expect(pixelAt(barePx, 100, 52, 50), (0, 0, 255, 255));
    bare.dispose();
    painter.dispose();
  });
}
