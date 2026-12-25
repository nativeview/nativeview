import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_lottie_flutter/ffi.dart';

int _f32Bits(double v) => LottieHeader.f32ToBits(v);

const int _none = NvLottieFormatPolicy.lottieNoneIndex;

Uint8List _wordsToBytes(List<int> w) {
  final bd = ByteData(w.length * 4);
  for (var i = 0; i < w.length; i++) {
    bd.setUint32(i * 4, w[i], Endian.little);
  }
  return bd.buffer.asUint8List();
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
  final markers = <(Key64, double, double)>[
    (Key64.of('intro'), 0.0, 20.0),
    (Key64.of('action'), 20.0, 40.0),
  ]..sort((a, b) => a.$1.compareTo(b.$1));

  return _wordsToBytes(<int>[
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
    markers.length,
    0,
    0,
    0,
    0, 1,
    NvLottieFormatPolicy.lottieLayerShape,
    _none,
    _f32Bits(0.0), _f32Bits(60.0), _f32Bits(0.0),
    _none, _none, _none, _none, _none,
    0, 5,
    0, 0, _f32Bits(1.0), 0, 0, _none,
    NvLottieFormatPolicy.lottieShapeGroupStart, _none, _none, _none, _none, _none, _none, _none, 3, 0, 0, 0,
    NvLottieFormatPolicy.lottieShapePath, _none, _none, _none, _none, _none, _none, _none, 0, 1, 0, 0,
    NvLottieFormatPolicy.lottieShapeStroke, 0, _none, 1, _none, _none, _none, _none, 0, 0, (40 << 8) | (1 << 4) | 1, 0,
    NvLottieFormatPolicy.lottieShapeTrim, _none, 2, _none, _none, _none, _none, _none, 0, 0, 1, 0,
    NvLottieFormatPolicy.lottieShapeGroupEnd, _none, _none, _none, _none, _none, _none, _none, 0, 0, 0, 0,
    3, 0, 0, _none,
    1, 3, 0, _none,
    1, 0, 2, _none,
    _f32Bits(0.0), 4, _f32Bits(0.0), _f32Bits(0.0), _f32Bits(1.0), _f32Bits(1.0), 0, 0,
    _f32Bits(60.0), 5, _f32Bits(0.0), _f32Bits(0.0), _f32Bits(1.0), _f32Bits(1.0), 0, 0,
    _f32Bits(0.0), 3, 6, _f32Bits(0.0), _f32Bits(0.0), _f32Bits(1.0), _f32Bits(1.0), 0,
    for (final m in markers) ...[m.$1.lo, m.$1.hi, _f32Bits(m.$2), _f32Bits(m.$3)],
    for (final f in floats) _f32Bits(f),
  ]);
}

Uint8List _buildSlotRectAssetBytes() {
  final kPrimary = Key64.of('color.primary');
  final floats = <double>[
    25.0, 50.0,
    40.0, 80.0,
    0.0, 0.0, 1.0,
  ];
  return _wordsToBytes(<int>[
    NvLottieFormatPolicy.lottieAssetMagic,
    NvLottieFormatPolicy.lottieAssetVersion,
    0x51070002,
    0,
    _f32Bits(100.0),
    _f32Bits(100.0),
    _f32Bits(60.0),
    _f32Bits(0.0),
    _f32Bits(60.0),
    1, 2, 3, 0, 0, floats.length, 1, 0, 1, 0, 0,
    0, 1,
    NvLottieFormatPolicy.lottieLayerShape, _none, _f32Bits(0.0), _f32Bits(60.0), _f32Bits(0.0),
    _none, _none, _none, _none, _none, 0, 2, 0, 0, _f32Bits(1.0), 0, 0, _none,
    NvLottieFormatPolicy.lottieShapeRect, 0, 1, _none, _none, _none, _none, _none, 0, 0, 0, 0,
    NvLottieFormatPolicy.lottieShapeFill, 2, _none, _none, _none, _none, _none, _none, 0, 0, 1, 0,
    2, 0, 0, _none,
    2, 2, 0, _none,
    3, 4, 0, 0,
    kPrimary.lo, kPrimary.hi, NvLottieFormatPolicy.lottieSlotColor, 2,
    for (final f in floats) _f32Bits(f),
  ]);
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

(int r, int g, int b, int a) _pixelAt(Uint8List rgba, int w, int x, int y) {
  final o = (y * w + x) * 4;
  return (rgba[o], rgba[o + 1], rgba[o + 2], rgba[o + 3]);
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

    await tester.pumpWidget(buildHost(playing: true));
    expect(state.isTickerActive, isTrue);

    await tester.pumpWidget(buildHost(playing: true, reducedMotion: true, reducedMotionFrame: 30.0));
    expect(state.isTickerActive, isFalse);
    expect(state.currentFrame, closeTo(30.0, 1e-4));

    await tester.pumpWidget(buildHost(playing: true, disableAnimations: true, reducedMotionFrame: 45.0));
    expect(state.isTickerActive, isFalse);
    expect(state.currentFrame, closeTo(45.0, 1e-4));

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

    for (var i = 0; i < 30; i++) {
      await tester.pump(const Duration(milliseconds: 50));
    }
    expect(completions, 1);
    expect(state.isTickerActive, isFalse);
    expect(state.isPlaybackActive, isFalse);
    expect(state.currentFrame, closeTo(60.0, 1e-4));

    await tester.pump(const Duration(milliseconds: 200));
    expect(completions, 1);
    expect(state.isTickerActive, isFalse);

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

  testWidgets('NvLottie supports marker segment, tint, slots, inheritTextColor, and RTL mirroring',
      (tester) async {
    final trimBytes = _buildAnimatedTrimCheckBytes();
    await tester.pumpWidget(
      Directionality(
        textDirection: TextDirection.ltr,
        child: NvLottie(
          assetBytes: trimBytes,
          marker: 'action',
          progress: 0.5,
          width: 120,
          height: 120,
        ),
      ),
    );
    final trimState = tester.state<NvLottieState>(find.byType(NvLottie));
    expect(trimState.findMarker('action')?.time, closeTo(20.0, 1e-4));
    expect(trimState.currentFrame, closeTo(40.0, 1e-4));

    final slotAsset = _buildSlotRectAssetBytes();
    final key = GlobalKey();
    final slots = LottieSlotOverridesBuilder().withColor('color.primary', 255, 0, 128).build();

    Future<Uint8List> pumpSlotWidget({
      required TextDirection dir,
      Color? tint,
      LottieSlotOverridesView? slotOv,
      bool inheritTextColor = false,
      bool mirrorDirectional = false,
      Color textColor = const Color(0xFF10C040),
    }) async {
      await tester.pumpWidget(
        Directionality(
          textDirection: dir,
          child: DefaultTextStyle(
            style: TextStyle(color: textColor),
            child: Center(
              child: RepaintBoundary(
                key: key,
                child: NvLottie(
                  assetBytes: slotAsset,
                  width: 100,
                  height: 100,
                  progress: 0.0,
                  tint: tint,
                  slots: slotOv,
                  inheritTextColor: inheritTextColor,
                  mirrorDirectional: mirrorDirectional,
                ),
              ),
            ),
          ),
        ),
      );
      return _captureWidgetRgba(tester, key);
    }

    // Explicit slots beats tint.
    final rgbaSlot = await pumpSlotWidget(
      dir: TextDirection.ltr,
      tint: const Color(0xFF00FF00),
      slotOv: slots,
    );
    expect(_pixelAt(rgbaSlot, 100, 25, 50).$1, greaterThan(240));
    expect(_pixelAt(rgbaSlot, 100, 25, 50).$3, inInclusiveRange(120, 136));

    // inheritTextColor reads ambient DefaultTextStyle color.
    final rgbaInherit = await pumpSlotWidget(
      dir: TextDirection.ltr,
      inheritTextColor: true,
      textColor: const Color(0xFF10C040),
    );
    final pInh = _pixelAt(rgbaInherit, 100, 25, 50);
    expect(pInh.$1, inInclusiveRange(10, 24));
    expect(pInh.$2, inInclusiveRange(184, 200));
    expect(pInh.$3, inInclusiveRange(56, 72));

    // mirrorDirectional under TextDirection.rtl flips x=25 to x=75.
    final rgbaRtl = await pumpSlotWidget(
      dir: TextDirection.rtl,
      tint: const Color(0xFFFF0000),
      mirrorDirectional: true,
    );
    expect(_pixelAt(rgbaRtl, 100, 25, 50).$4, 0);
    expect(_pixelAt(rgbaRtl, 100, 75, 50).$1, greaterThan(240));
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
