import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_svg_flutter/nativeview_svg_flutter.dart';
import 'package:nativeview_svg_showcase/main.dart';

Future<Uint8List> _rasterizeFrame(SvgSceneFrame frame, Size size) async {
  final recorder = ui.PictureRecorder();
  final canvas = Canvas(recorder);
  final painter = NvScenePainter(
    tablePainters: <NvTablePainter>[NvSvgTablePainter()],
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

int _diffPixels(Uint8List a, Uint8List b) {
  var diff = 0;
  for (var i = 0; i < a.length; i += 4) {
    if ((a[i] - b[i]).abs() > 4 ||
        (a[i + 1] - b[i + 1]).abs() > 4 ||
        (a[i + 2] - b[i + 2]).abs() > 4) {
      diff++;
    }
  }
  return diff;
}

int _countCyan(Uint8List rgba, int width, int height, int xStart, int xEnd) {
  var count = 0;
  for (var y = 0; y < height; y++) {
    for (var x = xStart; x < xEnd; x++) {
      final o = (y * width + x) * 4;
      final r = rgba[o];
      final g = rgba[o + 1];
      final b = rgba[o + 2];
      if (b > 170 && g > 120 && r < 110) {
        count++;
      }
    }
  }
  return count;
}

void main() {
  testWidgets('mounts live NvSvgSceneStage and switches scenes, tints, RTL, mirror, zoom, and fit cleanly',
      (WidgetTester tester) async {
    tester.view.physicalSize = const Size(900, 960);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    await tester.pumpWidget(const SvgShowcaseApp());
    await tester.pumpAndSettle();

    expect(find.byKey(const ValueKey<String>('svg-scene-stage')), findsOneWidget);
    expect(find.byType(NvSvgSceneStage), findsOneWidget);

    for (final scene in ShowcaseScene.values) {
      final chip = find.byKey(ValueKey<String>(scene.keyName));
      await tester.ensureVisible(chip);
      await tester.tap(chip);
      await tester.pumpAndSettle();

      final stage = tester.widget<NvSvgSceneStage>(find.byType(NvSvgSceneStage));
      expect(stage.config.scene, scene);
      expect(stage.config.mirrorDirectional, scene.defaultMirrorDirectional);
      expect(
        find.descendant(
          of: find.byKey(const ValueKey<String>('badge-scene')),
          matching: find.text(scene.label),
        ),
        findsOneWidget,
      );
    }

    for (final tint in ShowcaseTint.values) {
      final chip = find.byKey(ValueKey<String>(tint.keyName));
      await tester.ensureVisible(chip);
      await tester.tap(chip);
      await tester.pumpAndSettle();
      expect(
        tester.widget<NvSvgSceneStage>(find.byType(NvSvgSceneStage)).config.tint,
        tint,
      );
    }

    await tester.tap(find.byKey(const ValueKey<String>('toggle-rtl')));
    await tester.pumpAndSettle();
    expect(
      tester.widget<NvSvgSceneStage>(find.byType(NvSvgSceneStage)).config.isRtl,
      isTrue,
    );
    expect(
      find.descendant(
        of: find.byKey(const ValueKey<String>('badge-dir')),
        matching: find.text('RTL'),
      ),
      findsOneWidget,
    );

    await tester.tap(find.byKey(ValueKey<String>(ShowcaseFitMode.square.keyName)));
    await tester.pumpAndSettle();
    expect(
      tester.widget<NvSvgSceneStage>(find.byType(NvSvgSceneStage)).config.fitMode,
      ShowcaseFitMode.square,
    );

    await tester.tap(find.byKey(ValueKey<String>(ShowcaseZoom.enlarged.keyName)));
    await tester.pumpAndSettle();
    expect(
      tester.widget<NvSvgSceneStage>(find.byType(NvSvgSceneStage)).config.zoom,
      ShowcaseZoom.enlarged,
    );

    // Clean disposal on unmount.
    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pumpAndSettle();
  });

  test('NvSvgTablePainter rasterizes all 4 scenes, tint overrides, inherited color, and RTL mirroring',
      () async {
    const size = Size(320, 160);
    final rasters = <ShowcaseScene, Uint8List>{};

    for (final scene in ShowcaseScene.values) {
      final frame = buildSvgSceneFrame(
        SvgShowcaseConfig(scene: scene, tint: ShowcaseTint.ocean),
        size,
        cornerRadius: 0.0,
      );
      expect(NvSvgPicture.validate(frame.pictureBytes), isNull);
      expect(frame.metrics.hasCurrentColor, isTrue);
      rasters[scene] = await _rasterizeFrame(frame, size);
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

    // Explicit tints + Inherited (`tint == null`) recolor currentColor distinctly.
    final tintRasters = <ShowcaseTint, Uint8List>{};
    for (final tint in ShowcaseTint.values) {
      final frame = buildSvgSceneFrame(
        SvgShowcaseConfig(scene: ShowcaseScene.iconsTint, tint: tint),
        size,
        cornerRadius: 0.0,
      );
      tintRasters[tint] = await _rasterizeFrame(frame, size);
    }
    for (var i = 0; i < ShowcaseTint.values.length; i++) {
      for (var j = i + 1; j < ShowcaseTint.values.length; j++) {
        final a = ShowcaseTint.values[i];
        final b = ShowcaseTint.values[j];
        expect(
          _diffPixels(tintRasters[a]!, tintRasters[b]!),
          greaterThan(800),
          reason: '${a.label} and ${b.label} tints must recolor currentColor distinctly',
        );
      }
    }

    // RTL mirroring flips the directional chevron from left half to right half only when mirrorDirectional is true.
    final ltr = await _rasterizeFrame(
      buildSvgSceneFrame(
        const SvgShowcaseConfig(
          scene: ShowcaseScene.rtlMirroring,
          tint: ShowcaseTint.ocean,
          isRtl: false,
          mirrorDirectional: true,
        ),
        size,
        cornerRadius: 0.0,
      ),
      size,
    );
    expect(_countCyan(ltr, 320, 160, 16, 160), greaterThan(1000));
    expect(_countCyan(ltr, 320, 160, 160, 304), lessThan(100));

    final rtlMirrored = await _rasterizeFrame(
      buildSvgSceneFrame(
        const SvgShowcaseConfig(
          scene: ShowcaseScene.rtlMirroring,
          tint: ShowcaseTint.ocean,
          isRtl: true,
          mirrorDirectional: true,
        ),
        size,
        cornerRadius: 0.0,
      ),
      size,
    );
    expect(_countCyan(rtlMirrored, 320, 160, 160, 304), greaterThan(1000));
    expect(_countCyan(rtlMirrored, 320, 160, 16, 160), lessThan(100));

    final rtlUnmirrored = await _rasterizeFrame(
      buildSvgSceneFrame(
        const SvgShowcaseConfig(
          scene: ShowcaseScene.rtlMirroring,
          tint: ShowcaseTint.ocean,
          isRtl: true,
          mirrorDirectional: false,
        ),
        size,
        cornerRadius: 0.0,
      ),
      size,
    );
    expect(_countCyan(rtlUnmirrored, 320, 160, 16, 160), greaterThan(1000));
    expect(_countCyan(rtlUnmirrored, 320, 160, 160, 304), lessThan(100));
  });

  test('persistent ShowcaseSceneResources preserves NvSvgTablePainter validation cache across repaints and tint/RTL updates',
      () {
    const size = Size(320, 160);
    final resources = ShowcaseSceneResources();
    final svgPainter = NvSvgTablePainter();
    final scenePainter = NvScenePainter(tablePainters: <NvTablePainter>[svgPainter]);

    void paintOnce(SvgSceneFrame frame) {
      final recorder = ui.PictureRecorder();
      final canvas = Canvas(recorder);
      scenePainter.paint(canvas, frame.tree, Offset.zero, resources: frame.resources);
      recorder.endRecording().dispose();
    }

    try {
      const baseCfg = SvgShowcaseConfig(scene: ShowcaseScene.iconsTint, tint: ShowcaseTint.ocean);
      final (baseBytes, baseMetrics) = encodeShowcasePicture(baseCfg);
      final f1 = buildSvgSceneFrame(
        baseCfg,
        size,
        frameId: 1,
        resources: resources,
        cachedPictureBytes: baseBytes,
        cachedMetrics: baseMetrics,
        markResourceDirty: true,
      );
      paintOnce(f1);
      expect(svgPainter.validateCount, 1);

      // Repainting the same frame hits the cache with zero re-validation.
      paintOnce(f1);
      expect(svgPainter.validateCount, 1);

      // Updating tint / RTL without mutating the picture resource keeps cache warm.
      final f2 = buildSvgSceneFrame(
        baseCfg.copyWith(tint: ShowcaseTint.sunset, isRtl: true),
        size,
        frameId: 2,
        resources: resources,
        cachedPictureBytes: baseBytes,
        cachedMetrics: baseMetrics,
        markResourceDirty: false,
      );
      paintOnce(f2);
      expect(svgPainter.validateCount, 1);
      expect(svgPainter.cacheLength, 1);

      // Switching scene marks resource dirty, retiring the old cache entry and validating once.
      const nextCfg = SvgShowcaseConfig(scene: ShowcaseScene.bezierFillRules);
      final f3 = buildSvgSceneFrame(
        nextCfg,
        size,
        frameId: 3,
        resources: resources,
        markResourceDirty: true,
      );
      paintOnce(f3);
      expect(svgPainter.validateCount, 2);
      expect(svgPainter.cacheLength, 1);
    } finally {
      scenePainter.dispose();
    }
  });
}
