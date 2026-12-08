import 'dart:math' as math;
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/web.dart';
import 'package:nativeview_gauge_flutter/nativeview_gauge_flutter.dart';
import 'package:nativeview_gauge_showcase/main.dart';

Future<Uint8List> _rasterizeFrame(GaugeSceneFrame frame, Size size) async {
  final recorder = ui.PictureRecorder();
  final canvas = Canvas(recorder);
  final painter = NvScenePainter(
    tablePainters: <NvTablePainter>[NvGaugeTablePainter()],
  );
  try {
    painter.paint(canvas, frame.tree, Offset.zero);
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
    if ((a[i] - b[i]).abs() > 3 ||
        (a[i + 1] - b[i + 1]).abs() > 3 ||
        (a[i + 2] - b[i + 2]).abs() > 3) {
      diff++;
    }
  }
  return diff;
}

int _countMatching(Uint8List rgba, bool Function(int r, int g, int b, int a) pred) {
  var count = 0;
  for (var i = 0; i < rgba.length; i += 4) {
    if (pred(rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3])) {
      count++;
    }
  }
  return count;
}

int _countMatchingAt(
  Uint8List rgba,
  int width,
  bool Function(int x, int y, int r, int g, int b, int a) pred,
) {
  var count = 0;
  for (var i = 0; i < rgba.length; i += 4) {
    final px = i ~/ 4;
    if (pred(px % width, px ~/ width, rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3])) {
      count++;
    }
  }
  return count;
}

void main() {
  testWidgets(
      'mounts live NvGaugeSceneStage and switches all 4 styles, steps, custom range, and tints cleanly',
      (WidgetTester tester) async {
    tester.view.physicalSize = const Size(920, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    await tester.pumpWidget(const GaugeShowcaseApp());
    await tester.pumpAndSettle();

    expect(find.byKey(const ValueKey<String>('gauge-scene-stage')), findsOneWidget);
    expect(find.byType(NvGaugeSceneStage), findsOneWidget);
    expect(find.bySemanticsLabel('System Load (Circular)'), findsOneWidget);

    // Cycle all 4 gauge styles via taps.
    for (final style in GaugeStyleOption.values) {
      final chip = find.byKey(ValueKey<String>(style.keyName));
      await tester.ensureVisible(chip);
      await tester.tap(chip);
      await tester.pumpAndSettle();

      final stage = tester.widget<NvGaugeSceneStage>(find.byType(NvGaugeSceneStage));
      expect(stage.config.style, style);
      expect(
        find.descendant(
          of: find.byKey(const ValueKey<String>('badge-style')),
          matching: find.text(style.label),
        ),
        findsOneWidget,
      );
    }

    // Switch to custom thermal range (-20..120 °C) and verify formatted labels across steps.
    await tester.tap(find.byKey(ValueKey<String>(GaugeRangePreset.thermal.keyName)));
    await tester.pumpAndSettle();
    expect(
      tester.widget<NvGaugeSceneStage>(find.byType(NvGaugeSceneStage)).config.valueText,
      '50°C',
    );
    expect(find.bySemanticsLabel('Core Temperature (LinearCapacity)'), findsOneWidget);

    for (final step in GaugeStep.values) {
      await tester.tap(find.byKey(ValueKey<String>(step.keyName)));
      await tester.pumpAndSettle();
      final stage = tester.widget<NvGaugeSceneStage>(find.byType(NvGaugeSceneStage));
      expect(stage.config.step, step);
      expect(
        find.descendant(
          of: find.byKey(const ValueKey<String>('badge-value')),
          matching: find.text(GaugeRangePreset.thermal.formatValue(step)),
        ),
        findsOneWidget,
      );
    }

    // Step forward wraps 100% -> 0% (-20°C).
    await tester.tap(find.byKey(const ValueKey<String>('action-step-forward')));
    await tester.pumpAndSettle();
    expect(
      tester.widget<NvGaugeSceneStage>(find.byType(NvGaugeSceneStage)).config.step,
      GaugeStep.p0,
    );

    // Exercise explicit tints and Inherited tint.
    for (final tint in GaugeTintPreset.values) {
      await tester.tap(find.byKey(ValueKey<String>(tint.keyName)));
      await tester.pumpAndSettle();
      expect(
        tester.widget<NvGaugeSceneStage>(find.byType(NvGaugeSceneStage)).config.tint,
        tint,
      );
      expect(
        find.descendant(
          of: find.byKey(const ValueKey<String>('badge-tint')),
          matching: find.text(tint.label),
        ),
        findsOneWidget,
      );
    }

    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pumpAndSettle();
  });

  test('NvGaugeTablePainter rasterizes all 4 styles, value steps, thermal range, and explicit vs inherited tints',
      () async {
    const stageSize = Size(320, 180);

    // 1. All 4 styles paint visible Ocean cyan pixels; Circular vs Linear are visually distinct.
    final styleRasters = <GaugeStyleOption, Uint8List>{};
    for (final style in GaugeStyleOption.values) {
      final frame = buildGaugeSceneFrame(
        GaugeShowcaseConfig(
          style: style,
          step: GaugeStep.p75,
          range: GaugeRangePreset.percent,
          tint: GaugeTintPreset.ocean,
        ),
        stageSize,
        cornerRadius: 0.0,
      );
      final rgba = await _rasterizeFrame(frame, stageSize);
      final cyanCount = _countMatching(
        rgba,
        (r, g, b, a) => a > 200 && b > 180 && g > 140 && r < 100,
      );
      expect(cyanCount, greaterThan(200), reason: 'style ${style.label} must paint Ocean fill');
      styleRasters[style] = rgba;
    }
    expect(_diffPixels(styleRasters[GaugeStyleOption.circular]!, styleRasters[GaugeStyleOption.linear]!),
        greaterThan(1000));
    expect(
      _diffPixels(
        styleRasters[GaugeStyleOption.circularCapacity]!,
        styleRasters[GaugeStyleOption.linearCapacity]!,
      ),
      greaterThan(1000),
    );

    // 2. Stepping 0% -> 100% strictly increases filled pixel counts on both Linear and Circular gauges,
    //    with exact 0 fill at p0 (-20°C) and ~25% linear fill ratio at p25 (15°C) proving signed lower bound.
    bool isEmerald(int r, int g, int b, int a) => a > 200 && g > 150 && b > 90 && r < 60;
    final linearFillByStep = <GaugeStep, int>{};
    late Uint8List thermalCircularP50;
    var thermalCircularP50Fill = 0;
    for (final style in const <GaugeStyleOption>[GaugeStyleOption.linear, GaugeStyleOption.circular]) {
      var prevFill = -1;
      Uint8List? prevRaster;
      for (final step in GaugeStep.values) {
        final frame = buildGaugeSceneFrame(
          GaugeShowcaseConfig(
            style: style,
            step: step,
            range: GaugeRangePreset.thermal,
            tint: GaugeTintPreset.emerald,
          ),
          stageSize,
          cornerRadius: 0.0,
        );
        final rgba = await _rasterizeFrame(frame, stageSize);
        final emeraldFill = _countMatching(rgba, isEmerald);
        if (step == GaugeStep.p0) {
          expect(emeraldFill, 0, reason: 'p0 (-20°C) must paint zero emerald fill pixels for ${style.label}');
        }
        expect(emeraldFill, greaterThan(prevFill),
            reason: 'step ${step.label} must strictly increase fill for ${style.label}');
        if (prevRaster != null) {
          expect(_diffPixels(prevRaster, rgba), greaterThan(100));
        }
        if (style == GaugeStyleOption.linear) {
          linearFillByStep[step] = emeraldFill;
        } else if (step == GaugeStep.p50) {
          thermalCircularP50 = rgba;
          thermalCircularP50Fill = emeraldFill;
        }
        prevFill = emeraldFill;
        prevRaster = rgba;
      }
    }
    final p25LinearRatio = linearFillByStep[GaugeStep.p25]! / linearFillByStep[GaugeStep.p100]!;
    expect(
      p25LinearRatio,
      closeTo(0.25, 0.05),
      reason: 'p25 (15°C in -20..120) linear fill ratio must match ~25% rather than 0-clamped 12.5%',
    );

    // 2b. At p50, percent ("50%") vs thermal ("50°C") circular gauges share identical arc fill
    //     while rendering distinct centered valueText pixels.
    final percentCircularP50 = await _rasterizeFrame(
      buildGaugeSceneFrame(
        const GaugeShowcaseConfig(
          style: GaugeStyleOption.circular,
          step: GaugeStep.p50,
          range: GaugeRangePreset.percent,
          tint: GaugeTintPreset.emerald,
        ),
        stageSize,
        cornerRadius: 0.0,
      ),
      stageSize,
    );
    expect(
      _countMatching(percentCircularP50, isEmerald),
      thermalCircularP50Fill,
      reason: 'p50 percent and thermal circular gauges must paint identical 50% emerald arc fill',
    );
    expect(
      _diffPixels(percentCircularP50, thermalCircularP50),
      greaterThan(20),
      reason: 'p50 percent ("50%") and thermal ("50°C") must render distinct circular valueText pixels',
    );

    // 3. Explicit tints vs Inherited tint (warm gold ancestor Typography.color) produce distinct pixels
    //    on both Linear and Circular gauges (circular arc fill + centered valueText both inherit warm gold).
    bool isWarmGold(int r, int g, int b, int a) => a > 200 && r > 220 && g > 180 && b < 60;
    final tintRasters = <GaugeTintPreset, Uint8List>{};
    for (final tint in GaugeTintPreset.values) {
      final frame = buildGaugeSceneFrame(
        GaugeShowcaseConfig(
          style: GaugeStyleOption.linear,
          step: GaugeStep.p75,
          range: GaugeRangePreset.percent,
          tint: tint,
        ),
        stageSize,
        cornerRadius: 0.0,
      );
      tintRasters[tint] = await _rasterizeFrame(frame, stageSize);
    }

    final inheritedGold = _countMatching(tintRasters[GaugeTintPreset.inherited]!, isWarmGold);
    expect(inheritedGold, greaterThan(500),
        reason: 'Inherited tint must paint warm gold from ancestor Typography.color');

    for (var i = 0; i < GaugeTintPreset.values.length; i++) {
      for (var j = i + 1; j < GaugeTintPreset.values.length; j++) {
        final a = GaugeTintPreset.values[i];
        final b = GaugeTintPreset.values[j];
        expect(
          _diffPixels(tintRasters[a]!, tintRasters[b]!),
          greaterThan(400),
          reason: '${a.label} and ${b.label} must produce visually distinct rasters',
        );
      }
    }

    // Circular Inherited vs Ocean: both inherit warm gold valueText in center, and Inherited also paints gold arc.
    final circularInheritedFrame = buildGaugeSceneFrame(
      const GaugeShowcaseConfig(
        style: GaugeStyleOption.circular,
        step: GaugeStep.p75,
        range: GaugeRangePreset.percent,
        tint: GaugeTintPreset.inherited,
      ),
      stageSize,
      cornerRadius: 0.0,
    );
    final circularInherited = await _rasterizeFrame(circularInheritedFrame, stageSize);
    final cx = stageSize.width * 0.5;
    final cy = stageSize.height * 0.5;
    final width = stageSize.width.round();
    final innerRingRadius = (circularInheritedFrame.gaugeRect.width - 24.0) * 0.5;
    final circularInheritedRingGold = _countMatchingAt(
      circularInherited,
      width,
      (x, y, r, g, b, a) =>
          math.sqrt((x - cx) * (x - cx) + (y - cy) * (y - cy)) >= innerRingRadius - 2.0 && isWarmGold(r, g, b, a),
    );
    final circularInheritedTextGold = _countMatchingAt(
      circularInherited,
      width,
      (x, y, r, g, b, a) =>
          math.sqrt((x - cx) * (x - cx) + (y - cy) * (y - cy)) < innerRingRadius - 4.0 && isWarmGold(r, g, b, a),
    );
    expect(
      circularInheritedRingGold,
      greaterThan(400),
      reason: 'Circular Inherited gauge arc fill must inherit warm gold from ancestor Typography.color',
    );
    expect(
      circularInheritedTextGold,
      greaterThan(30),
      reason: 'Circular Inherited gauge centered valueText must inherit warm gold from ancestor Typography.color',
    );

    final circularOcean = styleRasters[GaugeStyleOption.circular]!;
    final circularOceanRingGold = _countMatchingAt(
      circularOcean,
      width,
      (x, y, r, g, b, a) =>
          math.sqrt((x - cx) * (x - cx) + (y - cy) * (y - cy)) >= innerRingRadius - 2.0 && isWarmGold(r, g, b, a),
    );
    final circularOceanTextGold = _countMatchingAt(
      circularOcean,
      width,
      (x, y, r, g, b, a) =>
          math.sqrt((x - cx) * (x - cx) + (y - cy) * (y - cy)) < innerRingRadius - 4.0 && isWarmGold(r, g, b, a),
    );
    expect(circularOceanRingGold, 0, reason: 'Circular Ocean gauge arc must use explicit Ocean tint, not gold');
    expect(circularOceanTextGold, greaterThan(30),
        reason: 'Circular Ocean gauge centered valueText must inherit warm gold');
    expect(_diffPixels(circularOcean, circularInherited), greaterThan(400));
  });

  test('degenerate stage sizes safely fall back to defaultStageSize and normalizeGaugeFraction matches bounds', () {
    const config = GaugeShowcaseConfig(
      style: GaugeStyleOption.circular,
      step: GaugeStep.p50,
      range: GaugeRangePreset.thermal,
    );
    expect(config.value, closeTo(50.0, 1e-6));
    expect(config.normalizedFraction, closeTo(0.5, 1e-6));

    for (final bad in const <Size>[Size.zero, Size(-10, 0), Size(double.nan, double.infinity)]) {
      final frame = buildGaugeSceneFrame(config, bad, cornerRadius: 0.0);
      final rootRect = frame.tree.rectOf(1);
      expect(rootRect.width, closeTo(GaugeShowcaseConfig.defaultStageSize.width, 0.01));
      expect(rootRect.height, closeTo(GaugeShowcaseConfig.defaultStageSize.height, 0.01));
    }
  });
}
