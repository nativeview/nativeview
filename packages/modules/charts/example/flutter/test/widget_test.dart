import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_charts_flutter/nativeview_charts_flutter.dart';
import 'package:nativeview_charts_showcase/main.dart';
import 'package:nativeview_flutter/web.dart';

Future<Uint8List> _rasterizeFrame(
  ChartSceneFrame frame,
  Size size, {
  NvChartTablePainter? tablePainter,
}) async {
  final recorder = ui.PictureRecorder();
  final canvas = Canvas(recorder);
  final painter = NvScenePainter(
    tablePainters: <NvTablePainter>[tablePainter ?? NvChartTablePainter()],
    ownsTablePainters: tablePainter == null,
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

void main() {
  testWidgets(
      'mounts live NvChartSceneStage and switches all 7 kinds, palettes, scale, and data updates',
      (WidgetTester tester) async {
    tester.view.physicalSize = const Size(960, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    await tester.pumpWidget(const ChartsShowcaseApp());
    await tester.pumpAndSettle();

    expect(find.byKey(const ValueKey<String>('chart-scene-stage')), findsOneWidget);
    expect(find.byType(NvChartSceneStage), findsOneWidget);
    expect(
      find.bySemanticsLabel(
        'Request Throughput (Linear / Log10) (Line, Dark palette)',
      ),
      findsOneWidget,
    );

    // Cycle through all 7 chart kinds via interactive taps.
    for (final kind in allChartKinds) {
      final chip = find.byKey(ValueKey<String>(kind.keyName));
      await tester.ensureVisible(chip);
      await tester.tap(chip);
      await tester.pumpAndSettle();

      final stage = tester.widget<NvChartSceneStage>(find.byType(NvChartSceneStage));
      expect(stage.config.kind, kind);
      expect(
        find.descendant(
          of: find.byKey(const ValueKey<String>('badge-kind')),
          matching: find.text(kind.label),
        ),
        findsOneWidget,
      );
    }

    // Switch back to Line and toggle Log10 scale.
    await tester.tap(find.byKey(ValueKey<String>(NvChartKind.line.keyName)));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(ValueKey<String>(NvChartAxisScale.log10.keyName)));
    await tester.pumpAndSettle();
    expect(
      tester.widget<NvChartSceneStage>(find.byType(NvChartSceneStage)).config.yScale,
      NvChartAxisScale.log10,
    );
    expect(
      find.descendant(
        of: find.byKey(const ValueKey<String>('badge-scale')),
        matching: find.text('Log10'),
      ),
      findsOneWidget,
    );

    // Switch palettes: Light -> Ocean.
    for (final preset in ChartPalettePreset.values) {
      await tester.tap(find.byKey(ValueKey<String>(preset.keyName)));
      await tester.pumpAndSettle();
      expect(
        tester.widget<NvChartSceneStage>(find.byType(NvChartSceneStage)).config.palette,
        preset,
      );
      expect(
        find.descendant(
          of: find.byKey(const ValueKey<String>('badge-palette')),
          matching: find.text(preset.label),
        ),
        findsOneWidget,
      );
    }

    // Trigger live data update and reset.
    await tester.tap(find.byKey(const ValueKey<String>('action-update-data')));
    await tester.pumpAndSettle();
    expect(
      tester.widget<NvChartSceneStage>(find.byType(NvChartSceneStage)).config.revision,
      1,
    );
    expect(
      find.descendant(
        of: find.byKey(const ValueKey<String>('badge-rev')),
        matching: find.text('rev #1'),
      ),
      findsOneWidget,
    );

    await tester.tap(find.byKey(const ValueKey<String>('action-reset')));
    await tester.pumpAndSettle();
    expect(
      tester.widget<NvChartSceneStage>(find.byType(NvChartSceneStage)).config.revision,
      0,
    );

    await tester.pumpWidget(const SizedBox.shrink());
    await tester.pumpAndSettle();
  });

  test('NvChartTablePainter rasterizes all 7 chart kinds with pairwise distinct non-empty pixels',
      () async {
    const stageSize = Size(360, 180);
    final rasters = <NvChartKind, Uint8List>{};

    for (final kind in allChartKinds) {
      final frame = buildChartSceneFrame(
        ChartsShowcaseConfig(kind: kind, palette: ChartPalettePreset.dark),
        stageSize,
        cornerRadius: 0.0,
      );
      final decoded = NvChartSpecData.decode(frame.specBytes);
      expect(decoded, isNotNull, reason: 'kind ${kind.label} spec must decode cleanly');
      expect(decoded!.kind, kind);

      final rgba = await _rasterizeFrame(frame, stageSize);
      final nonBg = _countMatching(
        rgba,
        (r, g, b, a) => a > 200 && ((r - 9).abs() > 14 || (g - 9).abs() > 14 || (b - 11).abs() > 14),
      );
      expect(nonBg, greaterThan(300), reason: 'kind ${kind.label} must paint data pixels');
      rasters[kind] = rgba;
    }

    for (var i = 0; i < allChartKinds.length; i++) {
      for (var j = i + 1; j < allChartKinds.length; j++) {
        final a = allChartKinds[i];
        final b = allChartKinds[j];
        expect(
          _diffPixels(rasters[a]!, rasters[b]!),
          greaterThan(300),
          reason: '${a.label} and ${b.label} must produce visually distinct rasters',
        );
      }
    }
  });

  test('palette switch, Log10 scale, and live data updates alter pixels and honor resource caching',
      () async {
    const stageSize = Size(360, 180);
    final resources = ShowcaseSceneResources();
    final tablePainter = NvChartTablePainter();
    addTearDown(tablePainter.dispose);

    final darkFrame = buildChartSceneFrame(
      const ChartsShowcaseConfig(
        kind: NvChartKind.line,
        yScale: NvChartAxisScale.linear,
        palette: ChartPalettePreset.dark,
        revision: 0,
      ),
      stageSize,
      frameId: 1,
      cornerRadius: 0.0,
      resources: resources,
      specDirty: true,
      paletteDirty: true,
    );
    final darkPx = await _rasterizeFrame(darkFrame, stageSize, tablePainter: tablePainter);
    expect(tablePainter.decodeCount, 1);

    // Warm frame with identical config hits cache cleanly (0 extra decodes).
    final warmFrame = buildChartSceneFrame(
      const ChartsShowcaseConfig(
        kind: NvChartKind.line,
        yScale: NvChartAxisScale.linear,
        palette: ChartPalettePreset.dark,
        revision: 0,
      ),
      stageSize,
      frameId: 2,
      cornerRadius: 0.0,
      resources: resources,
      specDirty: false,
      paletteDirty: false,
      cachedSpecBytes: darkFrame.specBytes,
      cachedMetrics: darkFrame.metrics,
      cachedPaletteBytes: darkFrame.paletteBytes,
    );
    await _rasterizeFrame(warmFrame, stageSize, tablePainter: tablePainter);
    expect(tablePainter.decodeCount, 1);

    // Switch palette to Light & Ocean.
    final lightFrame = buildChartSceneFrame(
      const ChartsShowcaseConfig(
        kind: NvChartKind.line,
        yScale: NvChartAxisScale.linear,
        palette: ChartPalettePreset.light,
        revision: 0,
      ),
      stageSize,
      frameId: 3,
      cornerRadius: 0.0,
      resources: resources,
      specDirty: false,
      paletteDirty: true,
      cachedSpecBytes: darkFrame.specBytes,
      cachedMetrics: darkFrame.metrics,
    );
    final lightPx = await _rasterizeFrame(lightFrame, stageSize, tablePainter: tablePainter);
    expect(_diffPixels(darkPx, lightPx), greaterThan(30000));
    expect(
      _countMatching(lightPx, (r, g, b, a) => a > 220 && r > 240 && g > 240 && b > 240),
      greaterThan(25000),
    );

    final oceanFrame = buildChartSceneFrame(
      const ChartsShowcaseConfig(
        kind: NvChartKind.line,
        yScale: NvChartAxisScale.linear,
        palette: ChartPalettePreset.ocean,
        revision: 0,
      ),
      stageSize,
      frameId: 4,
      cornerRadius: 0.0,
      resources: resources,
      specDirty: false,
      paletteDirty: true,
      cachedSpecBytes: darkFrame.specBytes,
      cachedMetrics: darkFrame.metrics,
    );
    final oceanPx = await _rasterizeFrame(oceanFrame, stageSize, tablePainter: tablePainter);
    expect(_diffPixels(darkPx, oceanPx), greaterThan(20000));
    expect(_diffPixels(lightPx, oceanPx), greaterThan(30000));

    // Switch scale to Log10.
    final logFrame = buildChartSceneFrame(
      const ChartsShowcaseConfig(
        kind: NvChartKind.line,
        yScale: NvChartAxisScale.log10,
        palette: ChartPalettePreset.dark,
        revision: 0,
      ),
      stageSize,
      frameId: 5,
      cornerRadius: 0.0,
      resources: resources,
      specDirty: true,
      paletteDirty: true,
    );
    final logPx = await _rasterizeFrame(logFrame, stageSize, tablePainter: tablePainter);
    expect(_diffPixels(darkPx, logPx), greaterThan(300));

    // Bump live data revision to 1.
    final revFrame = buildChartSceneFrame(
      const ChartsShowcaseConfig(
        kind: NvChartKind.line,
        yScale: NvChartAxisScale.linear,
        palette: ChartPalettePreset.dark,
        revision: 1,
      ),
      stageSize,
      frameId: 6,
      cornerRadius: 0.0,
      resources: resources,
      specDirty: true,
      paletteDirty: false,
      cachedPaletteBytes: darkFrame.paletteBytes,
    );
    final revPx = await _rasterizeFrame(revFrame, stageSize, tablePainter: tablePainter);
    expect(_diffPixels(darkPx, revPx), greaterThan(250));
  });

  test('degenerate stage sizes safely fall back to defaultStageSize', () {
    const config = ChartsShowcaseConfig(kind: NvChartKind.bar);
    for (final bad in const <Size>[Size.zero, Size(-10, 0), Size(double.nan, double.infinity)]) {
      final frame = buildChartSceneFrame(config, bad, cornerRadius: 0.0);
      final rect = frame.tree.rectOf(2);
      expect(rect.width, closeTo(ChartsShowcaseConfig.defaultStageSize.width, 0.01));
      expect(rect.height, closeTo(ChartsShowcaseConfig.defaultStageSize.height, 0.01));
    }
  });
}
