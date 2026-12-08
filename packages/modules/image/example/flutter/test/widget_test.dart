import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/material.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/web.dart';
import 'package:nativeview_image_flutter/nativeview_image_flutter.dart';
import 'package:nativeview_image_showcase/main.dart';

Future<Uint8List> _rasterizeConfig(
  ImageShowcaseConfig config,
  Size size,
  NvImageTablePainter tablePainter,
  NvScenePainter scenePainter,
  InMemoryImageResources resources,
  int Function() nextFrameId, {
  bool expectDecode = false,
}) async {
  var decoded = 0;
  void onDecoded() => decoded++;
  tablePainter.repaint.addListener(onDecoded);

  Future<Uint8List> drawOnce() async {
    final frame = buildImageSceneFrame(config, size, frameId: nextFrameId());
    final recorder = ui.PictureRecorder();
    final canvas = Canvas(recorder);
    scenePainter.paint(canvas, frame.tree, Offset.zero, resources: resources);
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
  }

  try {
    var px = await drawOnce();
    if (expectDecode) {
      for (var i = 0; i < 40 && decoded == 0; i++) {
        await Future<void>.delayed(const Duration(milliseconds: 10));
      }
      expect(decoded, greaterThan(0), reason: 'cold inline PNG resource must decode asynchronously');
      px = await drawOnce();
    }
    return px;
  } finally {
    tablePainter.repaint.removeListener(onDecoded);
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

(int, int, int, int) _sample(Uint8List rgba, int w, int x, int y) {
  final i = (y * w + x) * 4;
  return (rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]);
}

void main() {
  testWidgets('mounts ImageShowcaseApp and toggles presets, fits, sampling, tints, stage, and radius cleanly',
      (WidgetTester tester) async {
    tester.view.physicalSize = const Size(980, 900);
    tester.view.devicePixelRatio = 1.0;
    addTearDown(tester.view.resetPhysicalSize);
    addTearDown(tester.view.resetDevicePixelRatio);

    await tester.pumpWidget(const ImageShowcaseApp());
    await tester.pumpAndSettle();

    expect(find.byKey(const ValueKey<String>('primary-image-stage')), findsOneWidget);
    for (final fit in FitOption.values) {
      expect(find.byKey(ValueKey<String>('compare-stage-${fit.label}')), findsOneWidget);
    }

    await tester.tap(find.byKey(const ValueKey<String>('preset-Alpha Badge')));
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey<String>('tint-Cyan')));
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey<String>('fit-Fill')));
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey<String>('toggle-rounded')));
    await tester.pump();

    final readout = tester.widget<Text>(find.byKey(const ValueKey<String>('showcase-alt-readout')));
    expect(readout.data, contains('Alpha-transparent diamond badge'));
    expect(readout.data, contains('Fill'));
    expect(readout.data, contains('Cyan'));
  });

  testWidgets('NvImageTablePainter pixel verification across 4 presets, 5 fits, sampling, tints, and rounded clip',
      (WidgetTester tester) async {
    await tester.runAsync(() async {
      final cache = NvSceneImageCache(maxEntries: 16);
      final resources = InMemoryImageResources();
      final tablePainter = NvImageTablePainter(cache);
      final scenePainter = NvScenePainter(
        tablePainters: <NvTablePainter>[tablePainter],
        ownsTablePainters: false,
      );
      addTearDown(() {
        scenePainter.dispose();
        tablePainter.dispose();
        cache.dispose();
      });

      // Verify data URI decoding path works for all 4 presets.
      for (final p in ImagePreset.values) {
        final decoded = await cache.load(p.asset.dataUri);
        expect(decoded, isNotNull);
        expect(decoded!.width, p.width);
        expect(decoded.height, p.height);
      }

      const sz = Size(180, 180);
      var fid = 0;
      int nextFid() => ++fid;

      // 1. All 4 presets render pairwise-distinct pixels through inline encoded PNG resources.
      final presetPx = <Uint8List>[];
      for (final p in ImagePreset.values) {
        presetPx.add(await _rasterizeConfig(
          ImageShowcaseConfig(preset: p, fit: FitOption.contain),
          sz,
          tablePainter,
          scenePainter,
          resources,
          nextFid,
          expectDecode: true,
        ));
      }
      for (var i = 0; i < presetPx.length; i++) {
        for (var j = i + 1; j < presetPx.length; j++) {
          expect(_diffPixels(presetPx[i], presetPx[j]), greaterThan(64));
        }
      }

      // 2. All 5 fits diverge: Cover vs Contain vs Fill vs None on 180x180, and None vs ScaleDown on 48x48.
      final cover = await _rasterizeConfig(
        const ImageShowcaseConfig(fit: FitOption.cover),
        sz,
        tablePainter,
        scenePainter,
        resources,
        nextFid,
      );
      final contain = await _rasterizeConfig(
        const ImageShowcaseConfig(fit: FitOption.contain),
        sz,
        tablePainter,
        scenePainter,
        resources,
        nextFid,
      );
      final fill = await _rasterizeConfig(
        const ImageShowcaseConfig(fit: FitOption.fill),
        sz,
        tablePainter,
        scenePainter,
        resources,
        nextFid,
      );
      final none = await _rasterizeConfig(
        const ImageShowcaseConfig(fit: FitOption.none),
        sz,
        tablePainter,
        scenePainter,
        resources,
        nextFid,
      );
      expect(_diffPixels(cover, contain), greaterThan(500));
      expect(_diffPixels(contain, fill), greaterThan(500));
      expect(_diffPixels(cover, fill), greaterThan(500));
      expect(_diffPixels(contain, none), greaterThan(500));

      // Contain leaves dark stage backdrop (11,17,32) at top center (90,6); Cover fills it.
      final cTop = _sample(contain, 180, 90, 6);
      final vTop = _sample(cover, 180, 90, 6);
      expect((cTop.$1, cTop.$2, cTop.$3), (11, 17, 32));
      expect((vTop.$1, vTop.$2, vTop.$3), isNot((11, 17, 32)));

      final cNone = await _rasterizeConfig(
        const ImageShowcaseConfig(fit: FitOption.none, stage: StageShapeOption.compact),
        const Size(48, 48),
        tablePainter,
        scenePainter,
        resources,
        nextFid,
      );
      final cScale = await _rasterizeConfig(
        const ImageShowcaseConfig(fit: FitOption.scaleDown, stage: StageShapeOption.compact),
        const Size(48, 48),
        tablePainter,
        scenePainter,
        resources,
        nextFid,
      );
      expect(_diffPixels(cNone, cScale), greaterThan(128));

      // 3. PixelSprite Nearest vs Linear divergence.
      final nearPx = await _rasterizeConfig(
        const ImageShowcaseConfig(
          preset: ImagePreset.pixelSprite,
          fit: FitOption.fill,
          sampling: SamplingOption.nearest,
        ),
        sz,
        tablePainter,
        scenePainter,
        resources,
        nextFid,
      );
      final linPx = await _rasterizeConfig(
        const ImageShowcaseConfig(
          preset: ImagePreset.pixelSprite,
          fit: FitOption.fill,
          sampling: SamplingOption.linear,
        ),
        sz,
        tablePainter,
        scenePainter,
        resources,
        nextFid,
      );
      expect(_diffPixels(nearPx, linPx), greaterThan(100));

      // 4. AlphaBadge preserves transparent corners while Cyan and Rose tint the opaque center.
      final cyanPx = await _rasterizeConfig(
        const ImageShowcaseConfig(
          preset: ImagePreset.alphaBadge,
          fit: FitOption.contain,
          tint: TintOption.cyan,
        ),
        sz,
        tablePainter,
        scenePainter,
        resources,
        nextFid,
      );
      final rosePx = await _rasterizeConfig(
        const ImageShowcaseConfig(
          preset: ImagePreset.alphaBadge,
          fit: FitOption.contain,
          tint: TintOption.rose,
        ),
        sz,
        tablePainter,
        scenePainter,
        resources,
        nextFid,
      );
      expect(_diffPixels(cyanPx, rosePx), greaterThan(200));
      final cornerCyan = _sample(cyanPx, 180, 4, 4);
      expect((cornerCyan.$1, cornerCyan.$2, cornerCyan.$3), (11, 17, 32));
      final centerCyan = _sample(cyanPx, 180, 90, 90);
      final centerRose = _sample(rosePx, 180, 90, 90);
      expect(centerCyan.$3, greaterThan(centerCyan.$1));
      expect(centerRose.$1, greaterThan(centerRose.$3));

      // 5. Rounded 18px clip masks corner pixel (1,1) back to dark stage backdrop.
      final sharpPx = await _rasterizeConfig(
        const ImageShowcaseConfig(fit: FitOption.fill, rounded: false),
        sz,
        tablePainter,
        scenePainter,
        resources,
        nextFid,
      );
      final roundPx = await _rasterizeConfig(
        const ImageShowcaseConfig(fit: FitOption.fill, rounded: true),
        sz,
        tablePainter,
        scenePainter,
        resources,
        nextFid,
      );
      expect(_diffPixels(sharpPx, roundPx), greaterThan(40));
      final roundCorner = _sample(roundPx, 180, 1, 1);
      final sharpCorner = _sample(sharpPx, 180, 1, 1);
      expect((roundCorner.$1, roundCorner.$2, roundCorner.$3), (11, 17, 32));
      expect((sharpCorner.$1, sharpCorner.$2, sharpCorner.$3), isNot((11, 17, 32)));
    });
  });
}
