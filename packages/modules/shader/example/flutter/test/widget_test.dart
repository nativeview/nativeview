import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_shader_flutter/nativeview_shader_flutter.dart';
import 'package:nativeview_shader_showcase/main.dart';

Future<Uint8List> _rasterize(
  int width,
  int height,
  void Function(Canvas canvas) paint,
) async {
  final recorder = ui.PictureRecorder();
  final canvas = Canvas(recorder);
  paint(canvas);
  final picture = recorder.endRecording();
  final image = await picture.toImage(width, height);
  try {
    final data = await image.toByteData(format: ui.ImageByteFormat.rawRgba);
    return data!.buffer.asUint8List();
  } finally {
    image.dispose();
    picture.dispose();
  }
}

(int, int, int, int) _pixelAt(Uint8List rgba, int width, int x, int y) {
  final off = (y * width + x) * 4;
  return (rgba[off], rgba[off + 1], rgba[off + 2], rgba[off + 3]);
}

bool _pixelNear((int, int, int, int) a, (int, int, int, int) b, {int tol = 2}) =>
    (a.$1 - b.$1).abs() <= tol &&
    (a.$2 - b.$2).abs() <= tol &&
    (a.$3 - b.$3).abs() <= tol &&
    (a.$4 - b.$4).abs() <= tol;

void main() {
  testWidgets(
      'pumps ShaderShowcaseApp, switches all 5 presets, cycles palettes, steps time, toggles animate/pause, and disposes cleanly',
      (WidgetTester tester) async {
    tester.view.physicalSize = const Size(960, 1080);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    await tester.pumpWidget(const ShaderShowcaseApp());
    await tester.pump();

    expect(find.byKey(const ValueKey<String>('shader-scene-stage')), findsOneWidget);
    expect(find.byType(NvShaderSceneStage), findsOneWidget);
    expect(find.byKey(const ValueKey<String>('uniform-readout-card')), findsOneWidget);

    // 1. Switch across all 5 built-in presets and verify stage config + badge updates.
    for (final preset in ShowcasePreset.values) {
      final chip = find.byKey(ValueKey<String>(preset.keyName));
      await tester.ensureVisible(chip);
      await tester.tap(chip);
      await tester.pump();

      final stage =
          tester.widget<NvShaderSceneStage>(find.byType(NvShaderSceneStage));
      expect(stage.config.preset, preset);
      expect(
        find.descendant(
          of: find.byKey(const ValueKey<String>('badge-preset')),
          matching: find.text(preset.label),
        ),
        findsOneWidget,
      );
    }

    // 2. Return to MeshGradient and cycle palettes through Oceanic -> Sunset -> Emerald.
    await tester.tap(find.byKey(ValueKey<String>(ShowcasePreset.meshGradient.keyName)));
    await tester.pump();

    for (final palette in ShowcasePalette.values) {
      final chip = find.byKey(ValueKey<String>(palette.keyName));
      await tester.ensureVisible(chip);
      await tester.tap(chip);
      await tester.pump();

      final stage =
          tester.widget<NvShaderSceneStage>(find.byType(NvShaderSceneStage));
      expect(stage.config.palette, palette);
      expect(
        find.descendant(
          of: find.byKey(const ValueKey<String>('badge-palette')),
          matching: find.text(palette.label),
        ),
        findsOneWidget,
      );
      expect(find.byKey(const ValueKey<String>('uniform-uColorA')), findsOneWidget);
    }

    // 3. Cycle Palette action advances cyclically.
    final beforePalette = tester
        .widget<NvShaderSceneStage>(find.byType(NvShaderSceneStage))
        .config
        .palette;
    final cycleBtn = find.byKey(const ValueKey<String>('action-cycle-palette'));
    await tester.ensureVisible(cycleBtn);
    await tester.tap(cycleBtn);
    await tester.pump();
    final afterPalette = tester
        .widget<NvShaderSceneStage>(find.byType(NvShaderSceneStage))
        .config
        .palette;
    expect(afterPalette, beforePalette.next);

    // 4. Step time (+0.25s) and Reset Time (0.00s).
    final stepBtn = find.byKey(const ValueKey<String>('action-step-time'));
    await tester.ensureVisible(stepBtn);
    await tester.tap(stepBtn);
    await tester.pump();
    expect(
      tester
          .widget<NvShaderSceneStage>(find.byType(NvShaderSceneStage))
          .config
          .sanitizedTimeS,
      closeTo(1.0, 1e-5),
    );
    expect(
      find.descendant(
        of: find.byKey(const ValueKey<String>('badge-time')),
        matching: find.text('t=1.00s'),
      ),
      findsOneWidget,
    );

    final resetBtn = find.byKey(const ValueKey<String>('action-reset-time'));
    await tester.ensureVisible(resetBtn);
    await tester.tap(resetBtn);
    await tester.pump();
    expect(
      tester
          .widget<NvShaderSceneStage>(find.byType(NvShaderSceneStage))
          .config
          .sanitizedTimeS,
      closeTo(0.0, 1e-5),
    );

    // 5. Toggle Animate On -> Pause -> Resume -> verify running flags & badge, then dispose while animating!
    final animateBtn = find.byKey(const ValueKey<String>('action-toggle-animate'));
    await tester.ensureVisible(animateBtn);
    await tester.tap(animateBtn);
    await tester.pump(const Duration(milliseconds: 24));
    var stage =
        tester.widget<NvShaderSceneStage>(find.byType(NvShaderSceneStage));
    expect(stage.config.animate, isTrue);
    expect(stage.config.isRunning, isTrue);
    expect(
      find.descendant(
        of: find.byKey(const ValueKey<String>('badge-playback')),
        matching: find.text('Animating'),
      ),
      findsOneWidget,
    );

    final pauseBtn = find.byKey(const ValueKey<String>('action-toggle-pause'));
    await tester.ensureVisible(pauseBtn);
    await tester.tap(pauseBtn);
    await tester.pump();
    stage = tester.widget<NvShaderSceneStage>(find.byType(NvShaderSceneStage));
    expect(stage.config.paused, isTrue);
    expect(stage.config.isRunning, isFalse);
    expect(
      find.descendant(
        of: find.byKey(const ValueKey<String>('badge-playback')),
        matching: find.text('Paused'),
      ),
      findsOneWidget,
    );

    // Resume animation and immediately unmount widget to prove NvShaderTablePainter timer disposes cleanly.
    await tester.tap(pauseBtn);
    await tester.pump(const Duration(milliseconds: 20));
    expect(
      tester
          .widget<NvShaderSceneStage>(find.byType(NvShaderSceneStage))
          .config
          .isRunning,
      isTrue,
    );

    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pump();
  });

  test('NvShaderTablePainter rasterizes all 5 presets and palette changes with exact CPU parity',
      () async {
    const width = 160;
    const height = 120;
    const size = Size(160, 120);

    final shaderPainter = NvShaderTablePainter(liveTickerEnabled: false);
    final scenePainter = NvScenePainter(
      tablePainters: <NvTablePainter>[shaderPainter],
    );
    final resources = InMemoryShaderResources();
    var frameId = 1;

    try {
      for (final preset in ShowcasePreset.values) {
        final config = ShaderShowcaseConfig(
          preset: preset,
          palette: ShowcasePalette.oceanic,
          timeS: 0.75,
          clipToBounds: false,
        );
        final uniformBytes = config.encodeUniformBytes();
        final uniformsView = NvShaderUniformsView.tryDecode(uniformBytes);
        expect(uniformsView, isNotNull);
        resources.setResource(
          showcaseUniformsResourceId,
          ShaderTable.uniformsResourceKind,
          uniformBytes,
        );

        final tree = buildShowcaseSceneTree(
          config,
          size,
          frameId: frameId++,
          dirtyResources: const <int>[showcaseUniformsResourceId],
        );

        await _rasterize(width, height, (canvas) {
          scenePainter.paint(canvas, tree, Offset.zero, resources: resources);
        });
        await shaderPainter.imageCache.drainPending();

        final px = await _rasterize(width, height, (canvas) {
          scenePainter.paint(canvas, tree, Offset.zero, resources: resources);
        });

        for (final (x, y) in const <(int, int)>[(16, 16), (64, 48), (112, 80)]) {
          final got = _pixelAt(px, width, x, y);
          final expected = evalShaderPresetRgba(
            preset.wireValue,
            (x + 0.5) / width,
            (y + 0.5) / height,
            0.75,
            uniformsView,
          );
          expect(got.$4, 255, reason: '${preset.label} must render opaque pixels');
          expect(
            _pixelNear(got, expected),
            isTrue,
            reason: '${preset.label} at ($x,$y): got=$got expected=$expected',
          );
        }
      }

      // Verify palette change visibly alters rendered MeshGradient pixels.
      final sunset = const ShaderShowcaseConfig(
        preset: ShowcasePreset.meshGradient,
        palette: ShowcasePalette.sunset,
        timeS: 0.75,
        clipToBounds: false,
      );
      final sunsetBytes = sunset.encodeUniformBytes();
      resources.setResource(
        showcaseUniformsResourceId,
        ShaderTable.uniformsResourceKind,
        sunsetBytes,
      );
      final sunsetTree = buildShowcaseSceneTree(
        sunset,
        size,
        frameId: frameId++,
        dirtyResources: const <int>[showcaseUniformsResourceId],
      );
      await _rasterize(width, height, (canvas) {
        scenePainter.paint(canvas, sunsetTree, Offset.zero, resources: resources);
      });
      await shaderPainter.imageCache.drainPending();
      final sunsetPx = await _rasterize(width, height, (canvas) {
        scenePainter.paint(canvas, sunsetTree, Offset.zero, resources: resources);
      });

      final oceanicPx = evalShaderPresetRgba(
        ShowcasePreset.meshGradient.wireValue,
        64.5 / width,
        48.5 / height,
        0.75,
        NvShaderUniformsView.tryDecode(
          const ShaderShowcaseConfig(
            preset: ShowcasePreset.meshGradient,
            palette: ShowcasePalette.oceanic,
            timeS: 0.75,
          ).encodeUniformBytes(),
        ),
      );
      expect(
        _pixelAt(sunsetPx, width, 64, 48),
        isNot(equals(oceanicPx)),
        reason: 'Sunset palette must produce distinct pixels from Oceanic',
      );
    } finally {
      scenePainter.dispose();
    }
  });

  test('buildShowcaseSceneTree honors small viewports without 120x100 clamping', () {
    const smallSize = Size(96, 64);
    final tree = buildShowcaseSceneTree(const ShaderShowcaseConfig(), smallSize);
    expect(tree.rectOf(1), const Rect.fromLTWH(0, 0, 96, 64));
    expect(tree.rectOf(2), const Rect.fromLTWH(0, 0, 96, 64));
  });
}
