import 'dart:io';
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_lottie_flutter/nativeview_lottie_flutter.dart';

int _f32Bits(double v) => LottieHeader.f32ToBits(v);

const int _none = NvLottieFormatPolicy.lottieNoneIndex;

Uint8List _wordsToBytes(List<int> w) {
  final bd = ByteData(w.length * 4);
  for (var i = 0; i < w.length; i++) {
    bd.setUint32(i * 4, w[i], Endian.little);
  }
  return bd.buffer.asUint8List();
}

Uint8List _buildAnimatedTrimCheckBytes() {
  final floats = <double>[
    0.13, 0.77, 0.37,
    12.0,
    0.0, 100.0,
    28.0, 64.0, 0.0, 0.0, 0.0, 0.0,
    52.0, 88.0, 0.0, 0.0, 0.0, 0.0,
    96.0, 36.0, 0.0, 0.0, 0.0, 0.0,
  ];
  return _wordsToBytes(<int>[
    // Header (20 words, NVLT v2)
    NvLottieFormatPolicy.lottieAssetMagic,
    NvLottieFormatPolicy.lottieAssetVersion,
    0x12345678,
    0,
    _f32Bits(120.0),
    _f32Bits(120.0),
    _f32Bits(60.0),
    _f32Bits(0.0),
    _f32Bits(60.0),
    1, // layers
    5, // shapes
    3, // tracks
    2, // keyframes
    1, // path_kfs
    floats.length,
    1, // comps
    0, 0, 0, 0, // markers, slots, gradients, dashes
    // Comp 0
    0, 1,
    // Layer 0 (18 words)
    NvLottieFormatPolicy.lottieLayerShape,
    _none,
    _f32Bits(0.0), _f32Bits(60.0), _f32Bits(0.0),
    _none, _none, _none, _none, _none,
    0, 5,
    0, 0, _f32Bits(1.0), 0, 0, _none,
    // Shapes (5 * 12 words)
    NvLottieFormatPolicy.lottieShapeGroupStart, _none, _none, _none, _none, _none, _none, _none, 3, 0, 0, 0,
    NvLottieFormatPolicy.lottieShapePath, _none, _none, _none, _none, _none, _none, _none, 0, 1, 0, 0,
    NvLottieFormatPolicy.lottieShapeStroke, 0, _none, 1, _none, _none, _none, _none, 0, 0, (40 << 8) | (1 << 4) | 1, 0,
    NvLottieFormatPolicy.lottieShapeTrim, _none, 2, _none, _none, _none, _none, _none, 0, 0, 1, 0,
    NvLottieFormatPolicy.lottieShapeGroupEnd, _none, _none, _none, _none, _none, _none, _none, 0, 0, 0, 0,
    // Tracks (3 * 4 words)
    3, 0, 0, _none,
    1, 3, 0, _none,
    1, 0, 2, _none,
    // Keyframes (2 * 8 words)
    _f32Bits(0.0), 4, _f32Bits(0.0), _f32Bits(0.0), _f32Bits(1.0), _f32Bits(1.0), 0, 0,
    _f32Bits(60.0), 5, _f32Bits(0.0), _f32Bits(0.0), _f32Bits(1.0), _f32Bits(1.0), 0, 0,
    // PathKeyframes (1 * 8 words)
    _f32Bits(0.0), 3, 6, _f32Bits(0.0), _f32Bits(0.0), _f32Bits(1.0), _f32Bits(1.0), 0,
    // Floats
    for (final f in floats) _f32Bits(f),
  ]);
}

/// 100x100 asset with a left-side 40x80 rect centered at (25, 50) bound to `color.primary`.
Uint8List _buildSlotRectAssetBytes({int hashLo = 0x51070001}) {
  final kPrimary = Key64.of('color.primary');
  final floats = <double>[
    25.0, 50.0, // track 0: pos
    40.0, 80.0, // track 1: size
    0.0, 0.0, 1.0, // track 2: default blue
  ];
  return _wordsToBytes(<int>[
    NvLottieFormatPolicy.lottieAssetMagic,
    NvLottieFormatPolicy.lottieAssetVersion,
    hashLo,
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
    3, 4, 0, 0, // bound to slot 0
    kPrimary.lo, kPrimary.hi, NvLottieFormatPolicy.lottieSlotColor, 2,
    for (final f in floats) _f32Bits(f),
  ]);
}

/// 100x100 asset with a 100x100 linear gradient fill (red -> blue) matted by a centered 40x40 square.
Uint8List _buildMattedGradientAssetBytes({required int matteMode, required int hashLo}) {
  final floats = <double>[
    50.0, 50.0, // track 0: center
    40.0, 40.0, // track 1: mask size
    100.0, 100.0, // track 2: full size
    1.0, 1.0, 1.0, // track 3: white mask
    0.0, 50.0, // track 4: grad start
    100.0, 50.0, // track 5: grad end
    // gradient 0 stops (2 * 5 floats): red at 0, blue at 1
    0.0, 1.0, 0.0, 0.0, 1.0,
    1.0, 0.0, 0.0, 1.0, 1.0,
  ];
  return _wordsToBytes(<int>[
    NvLottieFormatPolicy.lottieAssetMagic,
    NvLottieFormatPolicy.lottieAssetVersion,
    hashLo,
    0,
    _f32Bits(100.0),
    _f32Bits(100.0),
    _f32Bits(60.0),
    _f32Bits(0.0),
    _f32Bits(60.0),
    2, 4, 6, 0, 0, floats.length, 1, 0, 0, 1, 0,
    0, 2,
    // Layer 0: matte source (centered 40x40 white square)
    NvLottieFormatPolicy.lottieLayerShape, _none, _f32Bits(0.0), _f32Bits(60.0), _f32Bits(0.0),
    _none, _none, _none, _none, _none, 0, 2, 0, 0, _f32Bits(1.0),
    NvLottieFormatPolicy.lottieLayerFlagMatteSource, 0, _none,
    // Layer 1: full-bleed linear gradient matted by layer 0
    NvLottieFormatPolicy.lottieLayerShape, _none, _f32Bits(0.0), _f32Bits(60.0), _f32Bits(0.0),
    _none, _none, _none, _none, _none, 2, 2, 0, 0, _f32Bits(1.0),
    0, matteMode, 0,
    // Shapes
    NvLottieFormatPolicy.lottieShapeRect, 0, 1, _none, _none, _none, _none, _none, 0, 0, 0, 0,
    NvLottieFormatPolicy.lottieShapeFill, 3, _none, _none, _none, _none, _none, _none, 0, 0, 1, 0,
    NvLottieFormatPolicy.lottieShapeRect, 0, 2, _none, _none, _none, _none, _none, 0, 0, 0, 0,
    NvLottieFormatPolicy.lottieShapeGradientFill, 4, 5, _none, _none, _none, _none, _none,
    0, NvLottieFormatPolicy.lottieGradientLinear, 1, 0,
    // Tracks
    2, 0, 0, _none,
    2, 2, 0, _none,
    2, 4, 0, _none,
    3, 6, 0, _none,
    2, 9, 0, _none,
    2, 11, 0, _none,
    // Gradient 0
    2, 13, 0, 0,
    for (final f in floats) _f32Bits(f),
  ]);
}

/// 100x100 horizontal line stroke at y=50 from x=10..90, solid or dashed [10, 10].
Uint8List _buildLineStrokeAssetBytes({required bool dashed, required int hashLo}) {
  final floats = <double>[
    1.0, 0.0, 0.0, // track 0: red
    8.0, // track 1: width
    10.0, // track 2: dash 10
    10.0, // track 3: gap 10
    // path kf 0: 2 vertices * 6 floats
    10.0, 50.0, 0.0, 0.0, 0.0, 0.0,
    90.0, 50.0, 0.0, 0.0, 0.0, 0.0,
  ];
  return _wordsToBytes(<int>[
    NvLottieFormatPolicy.lottieAssetMagic,
    NvLottieFormatPolicy.lottieAssetVersion,
    hashLo,
    0,
    _f32Bits(100.0),
    _f32Bits(100.0),
    _f32Bits(60.0),
    _f32Bits(0.0),
    _f32Bits(60.0),
    1, 2, 4, 0, 1, floats.length, 1, 0, 0, 0, dashed ? 2 : 0,
    0, 1,
    NvLottieFormatPolicy.lottieLayerShape, _none, _f32Bits(0.0), _f32Bits(60.0), _f32Bits(0.0),
    _none, _none, _none, _none, _none, 0, 2, 0, 0, _f32Bits(1.0), 0, 0, _none,
    NvLottieFormatPolicy.lottieShapePath, _none, _none, _none, _none, _none, _none, _none, 0, 1, 0, 0,
    NvLottieFormatPolicy.lottieShapeStroke, 0, _none, 1, _none, _none, _none, _none, 0, dashed ? 2 : 0, 40 << 8, 0,
    3, 0, 0, _none,
    1, 3, 0, _none,
    1, 4, 0, _none,
    1, 5, 0, _none,
    _f32Bits(0.0), 2, 6, _f32Bits(0.0), _f32Bits(0.0), _f32Bits(1.0), _f32Bits(1.0), 0,
    if (dashed) ...[
      NvLottieFormatPolicy.lottieDashLength, 2,
      NvLottieFormatPolicy.lottieDashGap, 3,
    ],
    for (final f in floats) _f32Bits(f),
  ]);
}

final _lottieShape = TableShape(
  LottieTable.key,
  LottieTable.words,
  !LottieTable.dense,
  LottieTable.defaults,
);

final _typoShape = TableShape(
  TypographyTable.key,
  TypographyTable.words,
  !TypographyTable.dense,
  TypographyTable.defaults,
);

final class _MapResources implements NvSceneResources {
  _MapResources(this.entries);
  final Map<int, (Key64, Uint8List)> entries;
  @override
  final ResourceVersions versions = ResourceVersions();

  @override
  Uint8List? payload(int resourceId, {required Key64 expectedKind}) {
    final hit = entries[resourceId];
    if (hit == null || hit.$1 != expectedKind) return null;
    return hit.$2;
  }
}

Future<Uint8List> _renderRawRgba(
  NvScenePainter scenePainter,
  NvSceneTree tree,
  NvSceneResources res,
  int w,
  int h, {
  String? savePath,
}) async {
  final recorder = ui.PictureRecorder();
  final canvas = Canvas(recorder);
  scenePainter.paint(canvas, tree, Offset.zero, resources: res);
  final pic = recorder.endRecording();
  final img = await pic.toImage(w, h);
  if (savePath != null) {
    final png = await img.toByteData(format: ui.ImageByteFormat.png);
    if (png != null) File(savePath).writeAsBytesSync(png.buffer.asUint8List());
  }
  final raw = await img.toByteData(format: ui.ImageByteFormat.rawRgba);
  img.dispose();
  pic.dispose();
  return Uint8List.fromList(raw!.buffer.asUint8List());
}

(int r, int g, int b, int a) _pixelAt(Uint8List rgba, int w, int x, int y) {
  final o = (y * w + x) * 4;
  return (rgba[o], rgba[o + 1], rgba[o + 2], rgba[o + 3]);
}

NvSceneTree _lottieScene({
  required double progress,
  bool playing = true,
  int loopMode = NvLottieLoopMode.once,
  int playSeq = 0,
}) {
  final b = SceneBuilder();
  final root = b.node(const Rect.fromLTWH(0, 0, 160, 160));
  final player = b.node(const Rect.fromLTWH(0, 0, 160, 160), parent: root);
  b
    ..bits(visualShape, root, VisualTable.background, packRgba(15, 23, 42))
    ..pinSlot(_lottieShape, 31)
    ..bits(_lottieShape, player, LottieTable.asset, 1)
    ..bits(_lottieShape, player, LottieTable.playing, playing ? 1 : 0)
    ..bits(_lottieShape, player, LottieTable.loopMode, loopMode)
    ..bits(_lottieShape, player, LottieTable.progress, _f32Bits(progress))
    ..bits(_lottieShape, player, LottieTable.playSeq, playSeq)
    ..primarySlot(player, 31);
  return b.tree();
}

void main() {
  TestWidgetsFlutterBinding.ensureInitialized();

  test('NvLottieTablePainter scrubs distinct frames 0%/50%/100% and idles at 0 Hz', () async {
    var clockMicros = 0;
    final painter = NvLottieTablePainter(
      nowMicros: () => clockMicros,
      liveTickerEnabled: false,
    );
    final res = _MapResources({1: (LottieTable.assetResourceKind, _buildAnimatedTrimCheckBytes())});
    final scenePainter = NvScenePainter(tablePainters: <NvTablePainter>[painter]);
    addTearDown(scenePainter.dispose);

    Future<int> countLit(NvSceneTree tree, {String? savePath}) async {
      final bytes = await _renderRawRgba(scenePainter, tree, res, 160, 160, savePath: savePath);
      var lit = 0;
      for (var i = 0; i < bytes.length; i += 4) {
        if ((bytes[i] - 15).abs() > 20 || (bytes[i + 1] - 23).abs() > 20 || (bytes[i + 2] - 42).abs() > 20) {
          lit++;
        }
      }
      return lit;
    }

    final shotPath = Platform.environment['NV_LOTTIE_FLUTTER_SHOT'];
    final px0 = await countLit(_lottieScene(progress: 0.0));
    expect(painter.hasActivePlayers, isFalse);

    final px50 = await countLit(_lottieScene(progress: 0.5));
    expect(painter.hasActivePlayers, isFalse);

    final px100 = await countLit(_lottieScene(progress: 1.0), savePath: shotPath);
    expect(painter.hasActivePlayers, isFalse);

    expect(px50, greaterThan(px0 + 100));
    expect(px100, greaterThan(px50 + 100));

    final playingScene = _lottieScene(progress: -1.0, playing: true, loopMode: NvLottieLoopMode.once, playSeq: 1);
    await countLit(playingScene);
    expect(painter.hasActivePlayers, isTrue);
    for (var i = 0; i < 30; i++) {
      clockMicros += 50000;
      await countLit(playingScene);
    }
    expect(painter.hasActivePlayers, isFalse);
  });

  test('NvLottieTablePainter applies slots, tint, inheritTextColor, and RTL mirroring', () async {
    final painter = NvLottieTablePainter(liveTickerEnabled: false);
    final scenePainter = NvScenePainter(tablePainters: <NvTablePainter>[painter]);
    addTearDown(scenePainter.dispose);

    final slotBytes = LottieSlotOverridesBuilder().withColor('color.primary', 255, 0, 128).buildBytes();
    final res = _MapResources({
      1: (LottieTable.assetResourceKind, _buildSlotRectAssetBytes()),
      2: (LottieTable.slotsResourceKind, slotBytes),
    });

    NvSceneTree buildScene({int? tint, int slotsId = 0, int flags = 0, int? textColor, bool rtl = false}) {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final player = b.node(const Rect.fromLTWH(0, 0, 100, 100), parent: root);
      b
        ..pinSlot(_lottieShape, 31)
        ..bits(_lottieShape, player, LottieTable.asset, 1)
        ..bits(_lottieShape, player, LottieTable.playing, 0)
        ..bits(_lottieShape, player, LottieTable.progress, _f32Bits(0.0))
        ..bits(_lottieShape, player, LottieTable.lottieFlags, flags)
        ..bits(_lottieShape, player, LottieTable.slots, slotsId)
        ..primarySlot(player, 31);
      if (tint != null) {
        b.optBits(_lottieShape, player, LottieTable.tint, tint);
      }
      if (textColor != null) {
        b
          ..bits(_typoShape, root, TypographyTable.color, textColor)
          ..explicit(_typoShape, root, [TypographyTable.color]);
      }
      if (rtl) {
        b.layoutDirection(player, nvLayoutDirRtl);
      }
      return b.tree();
    }

    // 1) Explicit slot override beats tint (magenta 255, 0, 128 at x=25, y=50).
    final rgbaSlot = await _renderRawRgba(
      scenePainter,
      buildScene(tint: packRgba(0, 255, 0), slotsId: 2),
      res,
      100,
      100,
    );
    final pSlot = _pixelAt(rgbaSlot, 100, 25, 50);
    expect(pSlot.$1, greaterThan(240));
    expect(pSlot.$2, lessThan(15));
    expect(pSlot.$3, inInclusiveRange(120, 136));

    // 2) Tint overrides color.primary when slots is unset (green 0, 255, 0).
    final rgbaTint = await _renderRawRgba(
      scenePainter,
      buildScene(tint: packRgba(0, 255, 0)),
      res,
      100,
      100,
    );
    final pTint = _pixelAt(rgbaTint, 100, 25, 50);
    expect(pTint.$1, lessThan(15));
    expect(pTint.$2, greaterThan(240));

    // 3) inheritTextColor reads ancestor Typography.color when tint & slots unset (orange 240, 120, 10).
    final rgbaInherit = await _renderRawRgba(
      scenePainter,
      buildScene(
        flags: NvLottiePolicy.lottieFlagInheritTextColor,
        textColor: packRgba(240, 120, 10),
      ),
      res,
      100,
      100,
    );
    final pInherit = _pixelAt(rgbaInherit, 100, 25, 50);
    expect(pInherit.$1, greaterThan(225));
    expect(pInherit.$2, inInclusiveRange(110, 130));
    expect(pInherit.$3, lessThan(20));

    // 4) mirrorDirectional + RTL flips rect from x=25 to x=75.
    final rgbaRtl = await _renderRawRgba(
      scenePainter,
      buildScene(
        tint: packRgba(255, 0, 0),
        flags: NvLottiePolicy.lottieFlagMirrorDirectional,
        rtl: true,
      ),
      res,
      100,
      100,
    );
    expect(_pixelAt(rgbaRtl, 100, 25, 50).$4, 0);
    expect(_pixelAt(rgbaRtl, 100, 75, 50).$1, greaterThan(240));
  });

  test('LottieCanvasPainter renders gradients, alpha/inverted-alpha mattes, and dashed strokes', () async {
    final painter = NvLottieTablePainter(liveTickerEnabled: false);
    final scenePainter = NvScenePainter(tablePainters: <NvTablePainter>[painter]);
    addTearDown(scenePainter.dispose);

    final alphaBytes = _buildMattedGradientAssetBytes(
      matteMode: NvLottieFormatPolicy.lottieMatteAlpha,
      hashLo: 0xAA000001,
    );
    final invBytes = _buildMattedGradientAssetBytes(
      matteMode: NvLottieFormatPolicy.lottieMatteAlphaInverted,
      hashLo: 0xAA000002,
    );
    final solidStrokeBytes = _buildLineStrokeAssetBytes(dashed: false, hashLo: 0xBB000001);
    final dashedStrokeBytes = _buildLineStrokeAssetBytes(dashed: true, hashLo: 0xBB000002);

    final res = _MapResources({
      10: (LottieTable.assetResourceKind, alphaBytes),
      11: (LottieTable.assetResourceKind, invBytes),
      12: (LottieTable.assetResourceKind, solidStrokeBytes),
      13: (LottieTable.assetResourceKind, dashedStrokeBytes),
    });

    NvSceneTree sceneFor(int assetId) {
      final b = SceneBuilder();
      final root = b.node(const Rect.fromLTWH(0, 0, 100, 100));
      final player = b.node(const Rect.fromLTWH(0, 0, 100, 100), parent: root);
      b
        ..pinSlot(_lottieShape, 31)
        ..bits(_lottieShape, player, LottieTable.asset, assetId)
        ..bits(_lottieShape, player, LottieTable.playing, 0)
        ..bits(_lottieShape, player, LottieTable.progress, _f32Bits(0.0))
        ..primarySlot(player, 31);
      return b.tree();
    }

    // Alpha matte: center (50,50) visible (purple-ish midpoint of red->blue gradient); corner (10,10) masked out.
    final rgbaAlpha = await _renderRawRgba(scenePainter, sceneFor(10), res, 100, 100);
    final centerAlpha = _pixelAt(rgbaAlpha, 100, 50, 50);
    final cornerAlpha = _pixelAt(rgbaAlpha, 100, 10, 10);
    expect(centerAlpha.$4, greaterThan(240));
    expect(cornerAlpha.$4, 0);
    // Gradient left edge inside mask (x=32) is redder than right edge inside mask (x=68).
    expect(_pixelAt(rgbaAlpha, 100, 32, 50).$1, greaterThan(_pixelAt(rgbaAlpha, 100, 68, 50).$1 + 40));

    // Inverted-alpha matte: center (50,50) masked out; corner (10,10) visible (red-ish) & (90,10) blue-ish!
    final rgbaInv = await _renderRawRgba(scenePainter, sceneFor(11), res, 100, 100);
    expect(_pixelAt(rgbaInv, 100, 50, 50).$4, 0);
    expect(_pixelAt(rgbaInv, 100, 10, 10).$1, greaterThan(200));
    expect(_pixelAt(rgbaInv, 100, 90, 10).$3, greaterThan(200));

    // Dashed stroke paints ~half as many pixels as solid stroke and leaves gaps transparent.
    final rgbaSolid = await _renderRawRgba(scenePainter, sceneFor(12), res, 100, 100);
    final rgbaDashed = await _renderRawRgba(scenePainter, sceneFor(13), res, 100, 100);
    int litCount(Uint8List b) {
      var n = 0;
      for (var i = 0; i < b.length; i += 4) {
        if (b[i + 3] > 20) n++;
      }
      return n;
    }

    final solidPx = litCount(rgbaSolid);
    final dashedPx = litCount(rgbaDashed);
    expect(solidPx, greaterThan(400));
    expect(dashedPx, greaterThan(150));
    expect(dashedPx, lessThan((solidPx * 0.7).round()));
    // First dash covers x=10..20 (opaque at x=15), first gap covers x=20..30 (transparent at x=25).
    expect(_pixelAt(rgbaDashed, 100, 15, 50).$4, greaterThan(200));
    expect(_pixelAt(rgbaDashed, 100, 25, 50).$4, 0);

    // Radial gradient with focal point shifted right (hl_len=70, hl_angle=0 -> focal at x=85, y=50):
    // stop 0 (red) concentrates at focal (85, 50) while opposite side (15, 50) is much bluer!
    final radFloats = <double>[
      50.0, 50.0, // track 0: center
      100.0, 100.0, // track 1: size
      50.0, 50.0, // track 2: grad start (center)
      100.0, 50.0, // track 3: grad end (radius = 50)
      70.0, // track 4: hl_len = 70%
      0.0, // track 5: hl_angle = 0 deg
      0.0, 1.0, 0.0, 0.0, 1.0, // stop 0: red
      1.0, 0.0, 0.0, 1.0, 1.0, // stop 1: blue
    ];
    final radBytes = _wordsToBytes(<int>[
      NvLottieFormatPolicy.lottieAssetMagic,
      NvLottieFormatPolicy.lottieAssetVersion,
      0xCC000001, 0,
      _f32Bits(100.0), _f32Bits(100.0), _f32Bits(60.0), _f32Bits(0.0), _f32Bits(60.0),
      1, 2, 6, 0, 0, radFloats.length, 1, 0, 0, 1, 0,
      0, 1,
      NvLottieFormatPolicy.lottieLayerShape, _none, _f32Bits(0.0), _f32Bits(60.0), _f32Bits(0.0),
      _none, _none, _none, _none, _none, 0, 2, 0, 0, _f32Bits(1.0), 0, 0, _none,
      NvLottieFormatPolicy.lottieShapeRect, 0, 1, _none, _none, _none, _none, _none, 0, 0, 0, 0,
      NvLottieFormatPolicy.lottieShapeGradientFill, 2, 3, _none, 4, 5, _none, _none,
      0, NvLottieFormatPolicy.lottieGradientRadial, 1, 0,
      2, 0, 0, _none,
      2, 2, 0, _none,
      2, 4, 0, _none,
      2, 6, 0, _none,
      1, 8, 0, _none,
      1, 9, 0, _none,
      2, 10, 0, 0,
      for (final f in radFloats) _f32Bits(f),
    ]);
    final radRes = _MapResources({14: (LottieTable.assetResourceKind, radBytes)});
    final rgbaRad = await _renderRawRgba(scenePainter, sceneFor(14), radRes, 100, 100);
    final focalPx = _pixelAt(rgbaRad, 100, 85, 50);
    final oppPx = _pixelAt(rgbaRad, 100, 15, 50);
    expect(focalPx.$1, greaterThan(220));
    expect(oppPx.$3, greaterThan(focalPx.$3 + 120));
  });

  test('P0-3: 11 tiny dashes (1e-5 each, duplicated sum 2.2e-4 > 1e-4) paint immediately without hanging', () async {
    // 11 dashes of 1e-5 each -> odd count duplicated to 22 -> period = 2.2e-4 > 1e-4, maxSeg = 1e-5 <= 1e-5.
    const dashCount = 11;
    final floats = <double>[
      1.0, 0.0, 0.0, // track 0: red
      8.0, // track 1: stroke width
      1e-5, // track 2: tiny dash length
      // path kf 0: line from (10, 50) to (90, 50)
      10.0, 50.0, 0.0, 0.0, 0.0, 0.0,
      90.0, 50.0, 0.0, 0.0, 0.0, 0.0,
    ];
    final words = Uint32List.fromList(<int>[
      NvLottieFormatPolicy.lottieAssetMagic,
      NvLottieFormatPolicy.lottieAssetVersion,
      0xDA540011, 0,
      _f32Bits(100.0), _f32Bits(100.0), _f32Bits(60.0), _f32Bits(0.0), _f32Bits(60.0),
      1, 2, 3, 0, 1, floats.length, 1, 0, 0, 0, dashCount,
      0, 1,
      NvLottieFormatPolicy.lottieLayerShape, _none, _f32Bits(0.0), _f32Bits(60.0), _f32Bits(0.0),
      _none, _none, _none, _none, _none, 0, 2, 0, 0, _f32Bits(1.0), 0, 0, _none,
      NvLottieFormatPolicy.lottieShapePath, _none, _none, _none, _none, _none, _none, _none, 0, 1, 0, 0,
      NvLottieFormatPolicy.lottieShapeStroke, 0, _none, 1, _none, _none, _none, _none, 0, dashCount, 40 << 8, 0,
      3, 0, 0, _none,
      1, 3, 0, _none,
      1, 4, 0, _none,
      _f32Bits(0.0), 2, 5, _f32Bits(0.0), _f32Bits(0.0), _f32Bits(1.0), _f32Bits(1.0), 0,
      for (var k = 0; k < dashCount; k++) ...[
        (k & 1) == 0 ? NvLottieFormatPolicy.lottieDashLength : NvLottieFormatPolicy.lottieDashGap,
        2,
      ],
      for (final f in floats) _f32Bits(f),
    ]);

    final header = LottieHeader();
    expect(header.parse(words), isTrue);
    final eval = LottieEvaluator()..evaluateFrame(words, header, 0.0);
    expect(eval.cmdCount, 1);
    expect(eval.cmdDashEnd[0] - eval.cmdDashStart[0], dashCount * 2);

    final painter = LottieCanvasPainter();
    final recorder = ui.PictureRecorder();
    final canvas = Canvas(recorder);
    final sw = Stopwatch()..start();
    painter.paintFitted(canvas, const Rect.fromLTWH(0, 0, 100, 100), header, eval);
    sw.stop();
    expect(sw.elapsedMilliseconds, lessThan(2000));

    final pic = recorder.endRecording();
    final img = await pic.toImage(100, 100);
    final raw = await img.toByteData(format: ui.ImageByteFormat.rawRgba);
    img.dispose();
    pic.dispose();
    final rgba = raw!.buffer.asUint8List();
    // Falls back cleanly to solid stroke along y=50.
    expect(_pixelAt(rgba, 100, 50, 50).$1, greaterThan(220));
    expect(_pixelAt(rgba, 100, 50, 50).$4, greaterThan(220));
  });
}
