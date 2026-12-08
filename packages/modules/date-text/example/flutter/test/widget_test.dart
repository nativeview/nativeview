import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_date_text_flutter/nativeview_date_text_flutter.dart';
import 'package:nativeview_date_text_showcase/main.dart';
import 'package:nativeview_flutter/web.dart';

Future<Uint8List> _rasterizeFrame(
  DateTextSceneFrame frame,
  Size size, {
  NvDateTextTablePainter? tablePainter,
  int fixedNowEpochS = epochLeapDay2024,
}) async {
  final recorder = ui.PictureRecorder();
  final canvas = Canvas(recorder);
  final painter = NvScenePainter(
    tablePainters: <NvTablePainter>[
      tablePainter ?? NvDateTextTablePainter.fixedNow(fixedNowEpochS),
    ],
    ownsTablePainters: tablePainter == null,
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

bool _isStageCyan(int r, int g, int b, int a) => a > 200 && b > 170 && g > 130 && r < 120;

void main() {
  testWidgets(
      'mounts live NvDateTextSceneStage and switches all 6 modes, 5 presets, 3 UTC epochs, and target nudges cleanly',
      (WidgetTester tester) async {
    tester.view.physicalSize = const Size(980, 960);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    await tester.pumpWidget(
      const DateTextShowcaseApp(fixedNowEpochS: epochLeapDay2024),
    );
    await tester.pumpAndSettle();

    expect(find.byKey(const ValueKey<String>('date-text-scene-stage')), findsOneWidget);
    // Primary stage + 6 live comparison strip stages = 7 mounted NvDateTextSceneStage widgets.
    expect(find.byType(NvDateTextSceneStage), findsNWidgets(7));

    // Cycle all 6 DateTextMode chips via interactive taps.
    for (final mode in DateTextModeOption.values) {
      final chip = find.byKey(ValueKey<String>(mode.keyName));
      await tester.ensureVisible(chip);
      await tester.tap(chip);
      await tester.pumpAndSettle();

      final stage = tester.widget<NvDateTextSceneStage>(
        find.byKey(const ValueKey<String>('date-text-scene-stage')),
      );
      expect(stage.config.mode, mode);
      expect(
        find.descendant(
          of: find.byKey(const ValueKey<String>('badge-mode')),
          matching: find.text('Mode: ${mode.wireName}'),
        ),
        findsOneWidget,
      );
    }

    // Cycle all 5 timestamp presets (including ElapsedStopwatch and UnsetFallback).
    for (final preset in DateTextTimestampPreset.values) {
      final chip = find.byKey(ValueKey<String>(preset.keyName));
      await tester.ensureVisible(chip);
      await tester.tap(chip);
      await tester.pumpAndSettle();

      final stage = tester.widget<NvDateTextSceneStage>(
        find.byKey(const ValueKey<String>('date-text-scene-stage')),
      );
      expect(stage.config.preset, preset);
      expect(stage.config.nudgeS, 0);
    }

    // Switch back to RecentPast + Date mode and exercise all 3 UTC epochs including pre-1970.
    await tester.tap(find.byKey(ValueKey<String>(DateTextTimestampPreset.recentPast.keyName)));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(ValueKey<String>(DateTextModeOption.date.keyName)));
    await tester.pumpAndSettle();

    for (final epoch in DateTextEpochPreset.values) {
      final chip = find.byKey(ValueKey<String>(epoch.keyName));
      await tester.ensureVisible(chip);
      await tester.tap(chip);
      await tester.pumpAndSettle();

      final stage = tester.widget<NvDateTextSceneStage>(
        find.byKey(const ValueKey<String>('date-text-scene-stage')),
      );
      expect(stage.config.anchorEpochS, epoch.epochS);
      expect(
        find.descendant(
          of: find.byKey(const ValueKey<String>('badge-preview')),
          matching: find.text('Ref: ${epoch.label}'),
        ),
        findsOneWidget,
      );
    }

    // Exercise -60s / +60s / Reset target nudge controls.
    await tester.tap(find.byKey(ValueKey<String>(DateTextEpochPreset.leapDay2024.keyName)));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(ValueKey<String>(DateTextTimestampPreset.soonFuture.keyName)));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(ValueKey<String>(DateTextModeOption.boundedCountdown.keyName)));
    await tester.pumpAndSettle();

    await tester.tap(find.byKey(const ValueKey<String>('nudge-plus-btn')));
    await tester.pumpAndSettle();
    expect(
      tester
          .widget<NvDateTextSceneStage>(find.byKey(const ValueKey<String>('date-text-scene-stage')))
          .config
          .nudgeS,
      60,
    );

    await tester.tap(find.byKey(const ValueKey<String>('nudge-minus-btn')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey<String>('nudge-minus-btn')));
    await tester.pumpAndSettle();
    expect(
      tester
          .widget<NvDateTextSceneStage>(find.byKey(const ValueKey<String>('date-text-scene-stage')))
          .config
          .nudgeS,
      -60,
    );

    await tester.tap(find.byKey(const ValueKey<String>('reset-nudge-btn')));
    await tester.pumpAndSettle();
    expect(
      tester
          .widget<NvDateTextSceneStage>(find.byKey(const ValueKey<String>('date-text-scene-stage')))
          .config
          .nudgeS,
      0,
    );

    // Clicking a card in the 6-mode comparison strip selects that mode.
    final offsetCard = find.byKey(ValueKey<String>(DateTextModeOption.offset.compareKeyName));
    await tester.ensureVisible(offsetCard);
    await tester.tap(offsetCard);
    await tester.pumpAndSettle();
    expect(
      tester
          .widget<NvDateTextSceneStage>(find.byKey(const ValueKey<String>('date-text-scene-stage')))
          .config
          .mode,
      DateTextModeOption.offset,
    );

    // Unmount cleanly to exercise _disposed post-frame guard and painter disposal.
    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pumpAndSettle();
  });

  testWidgets('live-clock DateTextShowcaseApp attaches and cancels repaint timers cleanly on unmount',
      (WidgetTester tester) async {
    tester.view.physicalSize = const Size(980, 960);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    final liveAnchor = DateTime.now().millisecondsSinceEpoch ~/ 1000;
    await tester.pumpWidget(
      DateTextShowcaseApp(
        initialConfig: DateTextShowcaseConfig(anchorEpochS: liveAnchor),
      ),
    );
    await tester.pump();
    expect(find.byKey(const ValueKey<String>('epoch-btn-live-now')), findsOneWidget);

    // Unmount while live 1 Hz timers are armed: detach/dispose must cancel every timer cleanly.
    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pump();
  });

  test(
      'NvDateTextTablePainter rasterizes distinct pixels across all 6 modes, pre-1970 negative epoch, UTC epoch switches, and target nudges',
      () async {
    const stageSize = Size(440, 96);
    final tablePainter = NvDateTextTablePainter.fixedNow(epochLeapDay2024);
    addTearDown(tablePainter.dispose);

    // 1. All 6 DateTextModes render non-blank cyan glyph pixels and are pairwise distinct.
    // Using RecentPast with -1800s nudge gives 6 distinct formatted strings with distinct glyph
    // silhouettes even under Flutter's Ahem test font:
    // Timer="1:15:00", Countdown="0:00", Relative="1h 15m", Offset="-1h 15m", Time="12:50", Date="2024-02-29".
    final modeRasters = <DateTextModeOption, Uint8List>{};
    for (final mode in DateTextModeOption.values) {
      final cfg = DateTextShowcaseConfig(
        mode: mode,
        preset: DateTextTimestampPreset.recentPast,
        anchorEpochS: epochLeapDay2024,
        nudgeS: -1800,
      );
      final frame = buildDateTextSceneFrame(cfg, stageSize, cornerRadius: 0.0, fontSize: 28.0);
      final rgba = await _rasterizeFrame(frame, stageSize, tablePainter: tablePainter);
      final cyanCount = _countMatching(rgba, _isStageCyan);
      expect(cyanCount, greaterThan(500), reason: 'mode ${mode.label} must paint cyan glyphs');
      modeRasters[mode] = rgba;
    }

    for (var i = 0; i < DateTextModeOption.values.length; i++) {
      for (var j = i + 1; j < DateTextModeOption.values.length; j++) {
        final a = DateTextModeOption.values[i];
        final b = DateTextModeOption.values[j];
        expect(
          _diffPixels(modeRasters[a]!, modeRasters[b]!),
          greaterThan(200),
          reason: '${a.label} and ${b.label} must render distinct glyph pixels',
        );
      }
    }

    // 2. All 3 UTC reference epochs (including negative pre-1970 epoch -2701) encode signed i64
    //    accurately and render 3 pairwise distinct pixel buffers.
    final epochRasters = <DateTextEpochPreset, Uint8List>{};
    for (final epoch in DateTextEpochPreset.values) {
      final cfg = DateTextShowcaseConfig(
        mode: DateTextModeOption.offset,
        preset: DateTextTimestampPreset.recentPast,
        anchorEpochS: epoch.epochS,
      );
      final frame = buildDateTextSceneFrame(cfg, stageSize, cornerRadius: 0.0, fontSize: 24.0);
      if (epoch == DateTextEpochPreset.pre1970) {
        final table = frame.tree.s.findTable(DateTextTable.key)!;
        final row = frame.tree.s.rowOf(table, 2);
        expect(table.i64Bits(row, DateTextTable.targetEpochS).toSignedBigInt(), BigInt.from(-2701));
        expect(cfg.resolveFor(DateTextModeOption.date).formatPreview(epochLeapDay2024), '1969-12-31');
      }
      final rgba = await _rasterizeFrame(frame, stageSize, tablePainter: tablePainter);
      expect(_countMatching(rgba, _isStageCyan), greaterThan(400),
          reason: 'epoch ${epoch.label} must paint non-blank glyphs');
      epochRasters[epoch] = rgba;
    }

    for (var i = 0; i < DateTextEpochPreset.values.length; i++) {
      for (var j = i + 1; j < DateTextEpochPreset.values.length; j++) {
        final a = DateTextEpochPreset.values[i];
        final b = DateTextEpochPreset.values[j];
        expect(
          _diffPixels(epochRasters[a]!, epochRasters[b]!),
          greaterThan(200),
          reason: 'epochs ${a.label} and ${b.label} must produce distinct rasters',
        );
      }
    }

    // 3. Target nudges mutate rendered pixels cleanly and Reset restores exact baseline pixels.
    const baseCfg = DateTextShowcaseConfig(
      mode: DateTextModeOption.relative,
      preset: DateTextTimestampPreset.soonFuture,
      anchorEpochS: epochLeapDay2024,
    );
    final baseline = await _rasterizeFrame(
      buildDateTextSceneFrame(baseCfg, stageSize, cornerRadius: 0.0, fontSize: 28.0),
      stageSize,
      tablePainter: tablePainter,
    );
    // Nudging -120s (-2m) changes "2m 30s" -> "30s"; nudging +480s (+8m) changes "2m 30s" -> "10m 30s".
    final nudgedMinus = await _rasterizeFrame(
      buildDateTextSceneFrame(
        baseCfg.nudgedBy(-dateTextNudgeStepS * 2),
        stageSize,
        cornerRadius: 0.0,
        fontSize: 28.0,
      ),
      stageSize,
      tablePainter: tablePainter,
    );
    final nudgedPlus = await _rasterizeFrame(
      buildDateTextSceneFrame(
        baseCfg.nudgedBy(dateTextNudgeStepS * 8),
        stageSize,
        cornerRadius: 0.0,
        fontSize: 28.0,
      ),
      stageSize,
      tablePainter: tablePainter,
    );
    final reset = await _rasterizeFrame(
      buildDateTextSceneFrame(
        baseCfg.nudgedBy(dateTextNudgeStepS * 8).resetNudge(),
        stageSize,
        cornerRadius: 0.0,
        fontSize: 28.0,
      ),
      stageSize,
      tablePainter: tablePainter,
    );

    expect(_diffPixels(baseline, nudgedMinus), greaterThan(200),
        reason: '-60s nudges must mutate rendered pixels');
    expect(_diffPixels(baseline, nudgedPlus), greaterThan(200),
        reason: '+60s nudges must mutate rendered pixels');
    expect(_diffPixels(nudgedMinus, nudgedPlus), greaterThan(200),
        reason: '-60s and +60s nudges must differ');
    expect(_diffPixels(baseline, reset), 0, reason: 'Reset must restore exact baseline pixels');

    // 4. UnsetFallback renders distinct verbatim fallback glyphs ("<no deadline>") and omits ISO anchor.
    final fallbackCfg = baseCfg.selectPreset(DateTextTimestampPreset.unsetFallback);
    expect(fallbackCfg.primaryRow.iso8601Label, 'none');
    expect(fallbackCfg.primaryRow.isTimeVarying, isFalse);
    final fallbackRaster = await _rasterizeFrame(
      buildDateTextSceneFrame(fallbackCfg, stageSize, cornerRadius: 0.0, fontSize: 24.0),
      stageSize,
      tablePainter: tablePainter,
    );
    expect(_countMatching(fallbackRaster, _isStageCyan), greaterThan(500));
    expect(_diffPixels(baseline, fallbackRaster), greaterThan(300));
  });

  test('degenerate stage sizes safely fall back to defaultStageSize and formatting matches Rust spec', () {
    final expectedPast = <DateTextModeOption, String>{
      DateTextModeOption.timer: '45:00',
      DateTextModeOption.boundedCountdown: '0:00',
      DateTextModeOption.relative: '45m',
      DateTextModeOption.offset: '-45m',
      DateTextModeOption.time: '13:20',
      DateTextModeOption.date: '2024-02-29',
    };
    for (final entry in expectedPast.entries) {
      final cfg = DateTextShowcaseConfig(
        mode: entry.key,
        preset: DateTextTimestampPreset.recentPast,
        anchorEpochS: epochLeapDay2024,
      );
      expect(cfg.primaryRow.formatPreview(epochLeapDay2024), entry.value,
          reason: 'mode ${entry.key.label}');
    }

    const stopwatchCfg = DateTextShowcaseConfig(
      mode: DateTextModeOption.timer,
      preset: DateTextTimestampPreset.elapsedStopwatch,
      anchorEpochS: epochLeapDay2024,
    );
    expect(stopwatchCfg.primaryRow.formatPreview(epochLeapDay2024), '1:01:05');
    expect(stopwatchCfg.primaryRow.iso8601Label, '2024-02-29T13:04:04Z');

    for (final bad in const <Size>[Size.zero, Size(-10, 0), Size(double.nan, double.infinity)]) {
      final frame = buildDateTextSceneFrame(stopwatchCfg, bad, cornerRadius: 0.0);
      final rootRect = frame.tree.rectOf(1);
      expect(rootRect.width, closeTo(DateTextShowcaseConfig.defaultStageSize.width, 0.01));
      expect(rootRect.height, closeTo(DateTextShowcaseConfig.defaultStageSize.height, 0.01));
    }
  });
}
