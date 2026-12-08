import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_canvas_flutter/nativeview_canvas_flutter.dart';
import 'package:nativeview_canvas_showcase/main.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';

Future<Uint8List> _rasterizeFrame(CanvasSceneFrame frame, Size size) async {
  final recorder = ui.PictureRecorder();
  final canvas = Canvas(recorder);
  final painter = NvScenePainter(
    tablePainters: <NvTablePainter>[NvCanvasTablePainter()],
  );
  try {
    painter.paint(canvas, frame.tree, Offset.zero, resources: frame.resources);
    final picture = recorder.endRecording();
    try {
      final image = await picture.toImage(size.width.round(), size.height.round());
      try {
        final data = await image.toByteData(format: ui.ImageByteFormat.rawRgba);
        return data!.buffer.asUint8List();
      } finally {
        image.dispose();
      }
    } finally {
      picture.dispose();
    }
  } finally {
    painter.dispose();
  }
}

(int, int, int, int) _pixelAt(Uint8List rgba, int width, int x, int y) {
  final o = (y * width + x) * 4;
  return (rgba[o], rgba[o + 1], rgba[o + 2], rgba[o + 3]);
}

int _diffPixels(Uint8List a, Uint8List b) {
  var diff = 0;
  for (var i = 0; i < a.length; i += 4) {
    if ((a[i] - b[i]).abs() > 3 ||
        (a[i + 1] - b[i + 1]).abs() > 3 ||
        (a[i + 2] - b[i + 2]).abs() > 3) {
      diff++;
    }
  }
  return diff;
}

void main() {
  testWidgets('mounts live NvCanvasSceneStage and switches scenes, palettes, clip, zoom, and animation cleanly',
      (WidgetTester tester) async {
    tester.view.physicalSize = const Size(900, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    await tester.pumpWidget(const CanvasShowcaseApp());
    await tester.pumpAndSettle();

    expect(find.byKey(const ValueKey<String>('canvas-scene-stage')), findsOneWidget);
    expect(find.byType(NvCanvasSceneStage), findsOneWidget);

    for (final scene in ShowcaseScene.values) {
      final chip = find.byKey(ValueKey<String>(scene.keyName));
      await tester.ensureVisible(chip);
      await tester.tap(chip);
      await tester.pumpAndSettle();

      final stage = tester.widget<NvCanvasSceneStage>(find.byType(NvCanvasSceneStage));
      expect(stage.config.scene, scene);
      expect(
        find.descendant(
          of: find.byKey(const ValueKey<String>('badge-scene')),
          matching: find.text(scene.label),
        ),
        findsOneWidget,
      );
    }

    await tester.tap(find.byKey(ValueKey<String>(ShowcasePalette.sunset.keyName)));
    await tester.pumpAndSettle();
    expect(
      tester.widget<NvCanvasSceneStage>(find.byType(NvCanvasSceneStage)).config.palette,
      ShowcasePalette.sunset,
    );

    await tester.tap(find.byKey(ValueKey<String>(ShowcaseZoom.enlarged.keyName)));
    await tester.pumpAndSettle();
    expect(
      tester.widget<NvCanvasSceneStage>(find.byType(NvCanvasSceneStage)).config.zoom,
      ShowcaseZoom.enlarged,
    );

    await tester.tap(find.byKey(const ValueKey<String>('toggle-clip')));
    await tester.pumpAndSettle();
    expect(
      tester.widget<NvCanvasSceneStage>(find.byType(NvCanvasSceneStage)).config.clipEnabled,
      isTrue,
    );

    await tester.tap(find.byKey(const ValueKey<String>('action-step-frame')));
    await tester.pumpAndSettle();
    expect(
      tester.widget<NvCanvasSceneStage>(find.byType(NvCanvasSceneStage)).config.phaseStep,
      1,
    );

    // Enable animation timer, advance a frame, then unmount to verify clean timer & painter disposal.
    await tester.tap(find.byKey(const ValueKey<String>('toggle-animate')));
    await tester.pump(const Duration(milliseconds: 300));
    expect(
      tester.widget<NvCanvasSceneStage>(find.byType(NvCanvasSceneStage)).config.phaseStep,
      greaterThanOrEqualTo(2),
    );

    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pumpAndSettle();
  });

  test('NvCanvasTablePainter rasterizes all 4 scenes with distinct non-empty pixels and canonical 96x96 parity',
      () async {
    // 1. Canonical 96x96 parity verification (all 12 probes from packages/modules/canvas/src/parity.rs).
    final (parityBytes, parityMetrics) = encodeCanonicalParity96x96();
    expect(parityMetrics.opCount, 12);
    expect(parityMetrics.wordCount, 68);
    expect(parityMetrics.byteCount, 272);
    expect(NvDrawListPainter.validate(parityBytes).isOk, isTrue);

    const paritySize = Size(96, 96);
    final parityFrame = buildCanvasSceneFrameFromBytes(
      parityBytes,
      parityMetrics,
      paritySize,
      cornerRadius: 0.0,
    );
    final parityRgba = await _rasterizeFrame(parityFrame, paritySize);
    expect(_pixelAt(parityRgba, 96, 2, 2), (10, 20, 30, 255));
    expect(_pixelAt(parityRgba, 96, 16, 16), (220, 38, 38, 255));
    expect(_pixelAt(parityRgba, 96, 46, 16), (16, 185, 129, 255));
    expect(_pixelAt(parityRgba, 96, 34, 4), (10, 20, 30, 255));
    expect(_pixelAt(parityRgba, 96, 76, 16), (37, 99, 235, 255));
    final (tr, tg, tb, ta) = _pixelAt(parityRgba, 96, 16, 34);
    expect((tr - 133).abs(), lessThanOrEqualTo(2));
    expect((tg - 138).abs(), lessThanOrEqualTo(2));
    expect((tb - 143).abs(), lessThanOrEqualTo(2));
    expect(ta, 255);
    expect(_pixelAt(parityRgba, 96, 48, 42), (245, 158, 11, 255));
    final (pr, _, pb, pa) = _pixelAt(parityRgba, 96, 48, 52);
    expect(pr, greaterThanOrEqualTo(201));
    expect(pb, greaterThanOrEqualTo(121));
    expect(pa, 255);
    expect(_pixelAt(parityRgba, 96, 84, 80), (251, 146, 60, 255));
    expect(_pixelAt(parityRgba, 96, 25, 80), (255, 255, 255, 255));
    expect(_pixelAt(parityRgba, 96, 50, 80), (10, 20, 30, 255));
    expect(_pixelAt(parityRgba, 96, 60, 80), (56, 189, 248, 255));

    // 2. All 4 scenes produce valid streams and distinct non-empty pixel buffers.
    const stageSize = Size(320, 180);
    final rasters = <ShowcaseScene, Uint8List>{};
    for (final scene in ShowcaseScene.values) {
      final frame = buildCanvasSceneFrame(
        CanvasShowcaseConfig(scene: scene, palette: ShowcasePalette.ocean),
        stageSize,
        cornerRadius: 0.0,
      );
      final check = NvDrawListPainter.validate(frame.drawListBytes);
      expect(check.isOk, isTrue);
      expect(check.opCount, frame.metrics.opCount);

      final rgba = await _rasterizeFrame(frame, stageSize);
      var opaqueCount = 0;
      for (var i = 3; i < rgba.length; i += 4) {
        if (rgba[i] > 0) opaqueCount++;
      }
      expect(opaqueCount, greaterThan(10000), reason: 'scene ${scene.label} must paint non-empty pixels');
      rasters[scene] = rgba;
    }

    for (var i = 0; i < ShowcaseScene.values.length; i++) {
      for (var j = i + 1; j < ShowcaseScene.values.length; j++) {
        final a = ShowcaseScene.values[i];
        final b = ShowcaseScene.values[j];
        expect(
          _diffPixels(rasters[a]!, rasters[b]!),
          greaterThan(1500),
          reason: '${a.label} and ${b.label} must produce distinct pixels',
        );
      }
    }

    // 3. Control mutations (clip mask, palette, zoom, wash opacity, phase step) visibly update output.
    final base = rasters[ShowcaseScene.primitives]!;
    final clipped = await _rasterizeFrame(
      buildCanvasSceneFrame(
        const CanvasShowcaseConfig(scene: ShowcaseScene.primitives, clipEnabled: true),
        stageSize,
        cornerRadius: 0.0,
      ),
      stageSize,
    );
    expect(_diffPixels(base, clipped), greaterThan(1000));

    final sunset = await _rasterizeFrame(
      buildCanvasSceneFrame(
        const CanvasShowcaseConfig(
          scene: ShowcaseScene.primitives,
          palette: ShowcasePalette.sunset,
        ),
        stageSize,
        cornerRadius: 0.0,
      ),
      stageSize,
    );
    expect(_diffPixels(base, sunset), greaterThan(1000));

    final zoomed = await _rasterizeFrame(
      buildCanvasSceneFrame(
        const CanvasShowcaseConfig(
          scene: ShowcaseScene.primitives,
          zoom: ShowcaseZoom.enlarged,
        ),
        stageSize,
        cornerRadius: 0.0,
      ),
      stageSize,
    );
    expect(_diffPixels(base, zoomed), greaterThan(1000));

    final highWash = await _rasterizeFrame(
      buildCanvasSceneFrame(
        const CanvasShowcaseConfig(
          scene: ShowcaseScene.primitives,
          washOpacity: 0.9,
        ),
        stageSize,
        cornerRadius: 0.0,
      ),
      stageSize,
    );
    expect(_diffPixels(base, highWash), greaterThan(500));

    final stepped = await _rasterizeFrame(
      buildCanvasSceneFrame(
        const CanvasShowcaseConfig(scene: ShowcaseScene.primitives, phaseStep: 2),
        stageSize,
        cornerRadius: 0.0,
      ),
      stageSize,
    );
    expect(_diffPixels(base, stepped), greaterThan(200));
  });

  test('small 64x48 viewport builds valid draw lists and rasterizes cleanly across all scenes', () async {
    const smallSize = Size(64, 48);
    for (final scene in ShowcaseScene.values) {
      final config = CanvasShowcaseConfig(
        scene: scene,
        palette: ShowcasePalette.ocean,
        clipEnabled: true,
        zoom: ShowcaseZoom.compact,
      );
      final frame = buildCanvasSceneFrame(config, smallSize, cornerRadius: 0.0);
      final check = NvDrawListPainter.validate(frame.drawListBytes);
      expect(check.isOk, isTrue, reason: 'scene ${scene.label} must produce a valid draw list at 64x48');
      final rect = frame.tree.rectOf(2);
      expect(rect.width, closeTo(64.0, 0.01));
      expect(rect.height, closeTo(48.0, 0.01));

      final rgba = await _rasterizeFrame(frame, smallSize);
      var opaqueCount = 0;
      for (var i = 3; i < rgba.length; i += 4) {
        if (rgba[i] > 0) opaqueCount++;
      }
      expect(opaqueCount, greaterThan(500), reason: 'scene ${scene.label} must render pixels at 64x48');
    }
  });

  test('zero and negative stageSize fall back to defaultStageSize matching encodeShowcaseScene', () {
    const config = CanvasShowcaseConfig(scene: ShowcaseScene.primitives);
    for (final degenerate in const <Size>[Size.zero, Size(-12, 0), Size(double.nan, double.infinity)]) {
      final frame = buildCanvasSceneFrame(config, degenerate, cornerRadius: 0.0);
      final rect = frame.tree.rectOf(2);
      expect(rect.width, closeTo(CanvasShowcaseConfig.defaultStageSize.width, 0.01));
      expect(rect.height, closeTo(CanvasShowcaseConfig.defaultStageSize.height, 0.01));
    }
  });
}
