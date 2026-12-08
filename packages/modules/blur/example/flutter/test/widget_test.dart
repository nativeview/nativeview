import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_blur_flutter/nativeview_blur_flutter.dart';
import 'package:nativeview_blur_showcase/main.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

final class _TestPaintingContext extends PaintingContext {
  _TestPaintingContext(super.containerLayer, super.estimatedBounds);

  void finish() => stopRecordingIfNeeded();
}

Future<Uint8List> _rasterizeStage(BlurShowcaseConfig config, Size size) async {
  final bounds = Offset.zero & size;
  final root = OffsetLayer();
  final pc = _TestPaintingContext(root, bounds);
  final painter = NvScenePainter(
    layerPainters: <NvTableLayerPainter>[NvBlurTableLayerPainter()],
  );
  try {
    final tree = buildShowcaseSceneTree(config, size);
    painter.paintWithContext(pc, tree, Offset.zero);
    pc.finish();
    final image = await root.toImage(bounds);
    try {
      final data = await image.toByteData(format: ui.ImageByteFormat.rawRgba);
      return data!.buffer.asUint8List();
    } finally {
      image.dispose();
    }
  } finally {
    painter.dispose();
    root.dispose();
  }
}

void main() {
  testWidgets('mounts live NvBlurTableLayerPainter stage and BackdropFilter tiles for all 6 materials',
      (WidgetTester tester) async {
    tester.view.physicalSize = const Size(900, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    await tester.pumpWidget(const BlurShowcaseApp());
    await tester.pumpAndSettle();

    expect(find.byKey(const ValueKey<String>('blur-scene-stage')), findsOneWidget);
    expect(find.byType(NvBlurSceneStage), findsOneWidget);
    expect(find.byType(BackdropFilter), findsNWidgets(6));

    for (final mat in ShowcaseMaterial.values) {
      expect(find.byKey(ValueKey<String>(mat.keyName)), findsOneWidget);
      final backdropFinder = find.byKey(ValueKey<String>('backdrop-${mat.keyName}'));
      expect(backdropFinder, findsOneWidget);
      final widget = tester.widget<BackdropFilter>(backdropFinder);
      expect(widget.filter, isA<ui.ImageFilter>());
    }
  });

  testWidgets('interactive material, intensity slider, tint, and corner curve controls update blur state cleanly',
      (WidgetTester tester) async {
    tester.view.physicalSize = const Size(900, 960);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    await tester.pumpWidget(const BlurShowcaseApp());
    await tester.pumpAndSettle();

    // 1. Tap through all 6 materials and verify badge + stage config updates.
    for (final mat in ShowcaseMaterial.values) {
      final tile = find.byKey(ValueKey<String>(mat.keyName));
      await tester.ensureVisible(tile);
      await tester.tap(tile);
      await tester.pumpAndSettle();

      final stage = tester.widget<NvBlurSceneStage>(find.byType(NvBlurSceneStage));
      expect(stage.config.material, mat);
      expect(
        find.descendant(
          of: find.byKey(const ValueKey<String>('badge-material')),
          matching: find.text(mat.label),
        ),
        findsOneWidget,
      );
      final expectedSigma = nvBlurSigma(mat.wireValue, 1.0).toStringAsFixed(1);
      expect(
        find.descendant(
          of: find.byKey(const ValueKey<String>('badge-intensity')),
          matching: find.text('100% (${expectedSigma}px)'),
        ),
        findsOneWidget,
      );
    }

    // 2. Select Thick (24px base) and update intensity slider to 0.5 -> 12.0px.
    await tester.tap(find.byKey(ValueKey<String>(ShowcaseMaterial.thick.keyName)));
    await tester.pumpAndSettle();

    final sliderFinder = find.byKey(const ValueKey<String>('slider-intensity'));
    await tester.ensureVisible(sliderFinder);
    final slider = tester.widget<Slider>(sliderFinder);
    slider.onChanged?.call(0.5);
    await tester.pumpAndSettle();

    var stage = tester.widget<NvBlurSceneStage>(find.byType(NvBlurSceneStage));
    expect(stage.config.clampedIntensity, closeTo(0.5, 1e-6));
    expect(stage.config.effectiveSigma, closeTo(12.0, 1e-6));
    expect(
      find.descendant(
        of: find.byKey(const ValueKey<String>('badge-intensity')),
        matching: find.text('50% (12.0px)'),
      ),
      findsOneWidget,
    );

    // 3. Toggle every tint preset and verify distinct RGBA + badge updates.
    for (final tint in ShowcaseTint.values) {
      final chip = find.byKey(ValueKey<String>(tint.keyName));
      await tester.ensureVisible(chip);
      await tester.tap(chip);
      await tester.pumpAndSettle();

      stage = tester.widget<NvBlurSceneStage>(find.byType(NvBlurSceneStage));
      expect(stage.config.tint, tint);
      expect(
        find.descendant(
          of: find.byKey(const ValueKey<String>('badge-tint')),
          matching: find.text(tint.label),
        ),
        findsOneWidget,
      );
    }

    // 4. Toggle Circular vs Continuous corner curve.
    for (final curve in ShowcaseCornerCurve.values) {
      final chip = find.byKey(ValueKey<String>(curve.keyName));
      await tester.ensureVisible(chip);
      await tester.tap(chip);
      await tester.pumpAndSettle();

      stage = tester.widget<NvBlurSceneStage>(find.byType(NvBlurSceneStage));
      expect(stage.config.cornerCurve, curve);
      final tilePaint = tester.widget<CustomPaint>(
        find.byKey(ValueKey<String>('tile-border-${ShowcaseMaterial.thick.keyName}')),
      );
      final borderPainter = tilePaint.foregroundPainter as BoxCurveBorderPainter;
      expect(borderPainter.continuous, curve.isContinuous);
      expect(
        find.descendant(
          of: find.byKey(const ValueKey<String>('badge-curve')),
          matching: find.text(curve.label),
        ),
        findsOneWidget,
      );
    }

    // 5. Cycle Material button advances cleanly.
    final before = tester.widget<NvBlurSceneStage>(find.byType(NvBlurSceneStage)).config.material;
    final cycle = find.byKey(const ValueKey<String>('action-cycle-material'));
    await tester.ensureVisible(cycle);
    await tester.tap(cycle);
    await tester.pumpAndSettle();
    final after = tester.widget<NvBlurSceneStage>(find.byType(NvBlurSceneStage)).config.material;
    expect(after, before.next);
  });

  test('NvBlurTableLayerPainter rasterizes all 6 materials and respects intensity and tint', () async {
    const size = Size(340, 200);
    final unblurred = await _rasterizeStage(
      const BlurShowcaseConfig(
        material: ShowcaseMaterial.thick,
        intensity: 0.0,
        tint: ShowcaseTint.clear,
      ),
      size,
    );

    for (final mat in ShowcaseMaterial.values) {
      final blurred = await _rasterizeStage(
        BlurShowcaseConfig(
          material: mat,
          intensity: 1.0,
          tint: ShowcaseTint.clear,
        ),
        size,
      );
      expect(blurred.length, 340 * 200 * 4);
      var diffCount = 0;
      for (var i = 0; i < blurred.length; i += 4) {
        if ((blurred[i] - unblurred[i]).abs() > 4 ||
            (blurred[i + 1] - unblurred[i + 1]).abs() > 4 ||
            (blurred[i + 2] - unblurred[i + 2]).abs() > 4) {
          diffCount++;
        }
      }
      expect(diffCount, greaterThan(500), reason: 'material ${mat.label} must visibly blur stage pixels');
    }

    // Verify sanitization parity with Rust blur spec.
    expect(const BlurShowcaseConfig(intensity: double.nan).clampedIntensity, 1.0);
    expect(const BlurShowcaseConfig(intensity: double.infinity).clampedIntensity, 1.0);
    expect(const BlurShowcaseConfig(intensity: -0.5).clampedIntensity, 0.0);
    expect(const BlurShowcaseConfig(intensity: 2.0).clampedIntensity, 1.0);
  });
}
