import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_lottie_flutter/ffi.dart';

int _f32Bits(double v) {
  final bd = ByteData(4)..setFloat32(0, v, Endian.little);
  return bd.getUint32(0, Endian.little);
}

Uint8List _buildAnimatedTrimCheckBytes({int hashLo = 0x12345678}) {
  final floats = <double>[
    0.13, 0.77, 0.37,
    12.0,
    0.0, 100.0,
    28.0, 64.0, 0.0, 0.0, 0.0, 0.0,
    52.0, 88.0, 0.0, 0.0, 0.0, 0.0,
    96.0, 36.0, 0.0, 0.0, 0.0, 0.0,
  ];
  final w = <int>[
    NvLottieFormatPolicy.lottieAssetMagic,
    NvLottieFormatPolicy.lottieAssetVersion,
    hashLo,
    0,
    _f32Bits(120.0),
    _f32Bits(120.0),
    _f32Bits(60.0),
    _f32Bits(0.0),
    _f32Bits(60.0),
    1,
    5,
    3,
    2,
    1,
    floats.length,
    1,
    0, 1,
    NvLottieFormatPolicy.lottieLayerShape,
    NvLottieFormatPolicy.lottieNoneIndex,
    _f32Bits(0.0), _f32Bits(60.0), _f32Bits(0.0),
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    0, 5,
    0, 0, _f32Bits(1.0), 0, 0, 0,
    NvLottieFormatPolicy.lottieShapeGroupStart,
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    3, 0, 0, 0,
    NvLottieFormatPolicy.lottieShapePath,
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    0, 1, 0, 0,
    NvLottieFormatPolicy.lottieShapeStroke,
    0, NvLottieFormatPolicy.lottieNoneIndex, 1,
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    0, 0, (40 << 8) | (1 << 4) | 1, 0,
    NvLottieFormatPolicy.lottieShapeTrim,
    NvLottieFormatPolicy.lottieNoneIndex, 2, NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    0, 0, 1, 0,
    NvLottieFormatPolicy.lottieShapeGroupEnd,
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    0, 0, 0, 0,
    3, 0, 0, 0,
    1, 3, 0, 0,
    1, 0, 2, 0,
    _f32Bits(0.0), 4, _f32Bits(0.0), _f32Bits(0.0), _f32Bits(1.0), _f32Bits(1.0), 0, 0,
    _f32Bits(60.0), 5, _f32Bits(0.0), _f32Bits(0.0), _f32Bits(1.0), _f32Bits(1.0), 0, 0,
    _f32Bits(0.0), 3, 6, _f32Bits(0.0), _f32Bits(0.0), _f32Bits(1.0), _f32Bits(1.0), 0,
    for (final f in floats) _f32Bits(f),
  ];
  final bd = ByteData(w.length * 4);
  for (var i = 0; i < w.length; i++) {
    bd.setUint32(i * 4, w[i], Endian.little);
  }
  return bd.buffer.asUint8List();
}

final _lottieShape = TableShape(
  LottieTable.key,
  LottieTable.words,
  !LottieTable.dense,
  LottieTable.defaults,
);

final class _FakeResources implements NvSceneResources {
  _FakeResources(this.id, this.kind, this.bytes);
  final int id;
  final Key64 kind;
  final Uint8List bytes;
  @override
  final ResourceVersions versions = ResourceVersions();

  @override
  Uint8List? payload(int resourceId, {required Key64 expectedKind}) {
    if (resourceId != id || expectedKind != kind) return null;
    return bytes;
  }
}

Future<Uint8List> _captureWidgetRgba(WidgetTester tester, Key boundaryKey) async {
  return (await tester.runAsync(() async {
    final boundary =
        tester.renderObject<RenderRepaintBoundary>(find.byKey(boundaryKey));
    final img = await boundary.toImage(pixelRatio: 1.0);
    final raw = await img.toByteData(format: ui.ImageByteFormat.rawRgba);
    img.dispose();
    return Uint8List.fromList(raw!.buffer.asUint8List());
  }))!;
}

int _countLitPixels(Uint8List rgba) {
  var lit = 0;
  for (var i = 0; i < rgba.length; i += 4) {
    if (rgba[i + 3] > 20) lit++;
  }
  return lit;
}

void main() {
  testWidgets('NvLottie renders scrubbed frames 0%/50%/100% and stays at 0 Hz idle', (tester) async {
    final bytes = _buildAnimatedTrimCheckBytes();
    final key = GlobalKey();

    Future<int> pumpAndCount(double progress) async {
      await tester.pumpWidget(
        Directionality(
          textDirection: TextDirection.ltr,
          child: Center(
            child: RepaintBoundary(
              key: key,
              child: NvLottie(
                assetBytes: bytes,
                width: 160,
                height: 160,
                progress: progress,
                semanticsLabel: 'Checkmark animation',
              ),
            ),
          ),
        ),
      );
      final state = tester.state<NvLottieState>(find.byType(NvLottie));
      expect(state.isTickerActive, isFalse);
      expect(state.isPlaybackActive, isFalse);
      final rgba = await _captureWidgetRgba(tester, key);
      return _countLitPixels(rgba);
    }

    final px0 = await pumpAndCount(0.0);
    final px50 = await pumpAndCount(0.5);
    final px100 = await pumpAndCount(1.0);

    expect(px50, greaterThan(px0 + 100));
    expect(px100, greaterThan(px50 + 100));
    expect(find.bySemanticsLabel('Checkmark animation'), findsOneWidget);
  });

  testWidgets('NvLottie stops Ticker (0 Hz) when paused, speed==0, or reducedMotion', (tester) async {
    final bytes = _buildAnimatedTrimCheckBytes();

    Widget buildHost({
      required bool playing,
      bool? reducedMotion,
      double reducedMotionFrame = -1.0,
      double speed = 1.0,
      bool disableAnimations = false,
    }) {
      return Directionality(
        textDirection: TextDirection.ltr,
        child: MediaQuery(
          data: MediaQueryData(disableAnimations: disableAnimations),
          child: NvLottie(
            assetBytes: bytes,
            playing: playing,
            reducedMotion: reducedMotion,
            reducedMotionFrame: reducedMotionFrame,
            speed: speed,
            width: 120,
            height: 120,
          ),
        ),
      );
    }

    await tester.pumpWidget(buildHost(playing: false));
    final state = tester.state<NvLottieState>(find.byType(NvLottie));
    expect(state.isTickerActive, isFalse);

    // Resume playing -> ticker starts.
    await tester.pumpWidget(buildHost(playing: true));
    expect(state.isTickerActive, isTrue);

    // Reduced motion via prop -> ticker stops and jumps to poster frame.
    await tester.pumpWidget(buildHost(playing: true, reducedMotion: true, reducedMotionFrame: 30.0));
    expect(state.isTickerActive, isFalse);
    expect(state.currentFrame, closeTo(30.0, 1e-4));

    // Reduced motion via MediaQuery(disableAnimations: true) -> ticker stays stopped via didChangeDependencies.
    await tester.pumpWidget(buildHost(playing: true, disableAnimations: true, reducedMotionFrame: 45.0));
    expect(state.isTickerActive, isFalse);
    expect(state.currentFrame, closeTo(45.0, 1e-4));

    // Speed == 0 -> ticker stays stopped.
    await tester.pumpWidget(buildHost(playing: true, speed: 0.0));
    expect(state.isTickerActive, isFalse);
  });

  testWidgets('NvLottie Once playback calls onComplete once, idles at 0 Hz, and restarts on playSeq',
      (tester) async {
    final bytes = _buildAnimatedTrimCheckBytes();
    var completions = 0;

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: NvLottie(
          assetBytes: bytes,
          playing: true,
          loopMode: NvLottieLoopMode.once,
          playSeq: 0,
          width: 120,
          height: 120,
          onComplete: () => completions++,
        ),
      ),
    );

    final state = tester.state<NvLottieState>(find.byType(NvLottie));
    expect(state.isTickerActive, isTrue);
    expect(completions, 0);

    // Step 1.5s in 50ms increments (composition is 1.0s at 60fps).
    for (var i = 0; i < 30; i++) {
      await tester.pump(const Duration(milliseconds: 50));
    }
    expect(completions, 1);
    expect(state.isTickerActive, isFalse);
    expect(state.isPlaybackActive, isFalse);
    expect(state.currentFrame, closeTo(60.0, 1e-4));

    // Extra pumps must not fire onComplete again.
    await tester.pump(const Duration(milliseconds: 200));
    expect(completions, 1);
    expect(state.isTickerActive, isFalse);

    // Incrementing playSeq restarts playback and fires onComplete a second time.
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: NvLottie(
          assetBytes: bytes,
          playing: true,
          loopMode: NvLottieLoopMode.once,
          playSeq: 1,
          width: 120,
          height: 120,
          onComplete: () => completions++,
        ),
      ),
    );
    expect(state.isTickerActive, isTrue);
    expect(state.currentFrame, closeTo(0.0, 1e-4));

    for (var i = 0; i < 30; i++) {
      await tester.pump(const Duration(milliseconds: 50));
    }
    expect(completions, 2);
    expect(state.isTickerActive, isFalse);
  });

  testWidgets('NvLottie.json compiles once per JSON string and reuses cached asset across prop updates',
      (tester) async {
    final bytesA = _buildAnimatedTrimCheckBytes(hashLo: 0x11111111);
    final bytesB = _buildAnimatedTrimCheckBytes(hashLo: 0x22222222);
    var compileCalls = 0;

    Uint8List compile(String json) {
      compileCalls++;
      return json == 'A' ? bytesA : bytesB;
    }

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: NvLottie.json(
          json: 'A',
          compileJson: compile,
          progress: 0.25,
          width: 120,
          height: 120,
        ),
      ),
    );
    expect(compileCalls, 1);
    final state = tester.state<NvLottieState>(find.byType(NvLottie));
    expect(state.decodedAsset?.hashLo, 0x11111111);

    // Updating progress must not recompile JSON.
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: NvLottie.json(
          json: 'A',
          compileJson: compile,
          progress: 0.75,
          width: 120,
          height: 120,
        ),
      ),
    );
    expect(compileCalls, 1);

    // Changing JSON string triggers recompile.
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: NvLottie.json(
          json: 'B',
          compileJson: compile,
          progress: 0.75,
          width: 120,
          height: 120,
        ),
      ),
    );
    expect(compileCalls, 2);
    expect(state.decodedAsset?.hashLo, 0x22222222);
  });

  testWidgets('Standalone NvLottie and NvLottieTablePainter produce identical pixels', (tester) async {
    final bytes = _buildAnimatedTrimCheckBytes();
    final key = GlobalKey();

    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: Center(
          child: RepaintBoundary(
            key: key,
            child: NvLottie(
              assetBytes: bytes,
              width: 160,
              height: 160,
              progress: 0.65,
              fit: NvLottieFit.contain,
            ),
          ),
        ),
      ),
    );
    final widgetRgba = await _captureWidgetRgba(tester, key);

    final tableRgba = (await tester.runAsync(() async {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 160, 160));
      final player = b.node(const Rect.fromLTWH(0, 0, 160, 160), parent: root);
      b
        ..pinSlot(_lottieShape, 31)
        ..bits(_lottieShape, player, LottieTable.asset, 1)
        ..bits(_lottieShape, player, LottieTable.playing, 0)
        ..bits(_lottieShape, player, LottieTable.fit, NvLottieFit.contain)
        ..bits(_lottieShape, player, LottieTable.progress, _f32Bits(0.65))
        ..primarySlot(player, 31);
      final tree = b.tree();

      final painter = NvLottieTablePainter(liveTickerEnabled: false);
      final scenePainter = NvScenePainter(tablePainters: <NvTablePainter>[painter]);
      final res = _FakeResources(1, LottieTable.assetResourceKind, bytes);

      final recorder = ui.PictureRecorder();
      final canvas = Canvas(recorder);
      scenePainter.paint(canvas, tree, Offset.zero, resources: res);
      final pic = recorder.endRecording();
      final img = await pic.toImage(160, 160);
      final raw = await img.toByteData(format: ui.ImageByteFormat.rawRgba);
      img.dispose();
      pic.dispose();
      scenePainter.dispose();
      return Uint8List.fromList(raw!.buffer.asUint8List());
    }))!;

    expect(_countLitPixels(widgetRgba), greaterThan(100));
    expect(widgetRgba, equals(tableRgba));
  });
}
