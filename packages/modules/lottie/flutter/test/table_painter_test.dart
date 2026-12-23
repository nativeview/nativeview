import 'dart:io';
import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:flutter/rendering.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:nativeview_flutter/nativeview_flutter.dart';
import 'package:nativeview_flutter_test_support/nativeview_flutter_test_support.dart';
import 'package:nativeview_lottie_flutter/nativeview_lottie_flutter.dart';

int _f32Bits(double v) {
  final bd = ByteData(4)..setFloat32(0, v, Endian.little);
  return bd.getUint32(0, Endian.little);
}

Uint8List _buildAnimatedTrimCheckBytes() {
  // 1 comp, 1 shape layer, 4 shapes (GroupStart, Path, Stroke, Trim, GroupEnd => 5 shapes)
  // Actually let's build: 1 comp, 1 shape layer, 5 shapes:
  //   0: GroupStart (3 children, identity tracks = NONE)
  //   1: Path (1 path kf: 3 vertices forming a checkmark)
  //   2: Stroke (color=track 0, op=NONE(100), width=track 1, cap=round/join=round)
  //   3: Trim (start=NONE(0), end=track 2 [0->100 over frames 0..60], offset=NONE(0), mode=1)
  //   4: GroupEnd
  final floats = <double>[
    // track 0 (color RGB: emerald 0.13, 0.77, 0.37) -> float 0..2
    0.13, 0.77, 0.37,
    // track 1 (stroke width: 12.0) -> float 3
    12.0,
    // track 2 kf0 val (0.0) -> float 4, kf1 val (100.0) -> float 5
    0.0, 100.0,
    // path kf 0: 3 vertices * 6 floats -> float 6..23
    28.0, 64.0, 0.0, 0.0, 0.0, 0.0,
    52.0, 88.0, 0.0, 0.0, 0.0, 0.0,
    96.0, 36.0, 0.0, 0.0, 0.0, 0.0,
  ];
  final w = <int>[
    // Header (16 words)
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
    // Comp 0 (2 words)
    0, 1,
    // Layer 0 (18 words): Shape layer
    NvLottieFormatPolicy.lottieLayerShape,
    NvLottieFormatPolicy.lottieNoneIndex,
    _f32Bits(0.0), _f32Bits(60.0), _f32Bits(0.0),
    NvLottieFormatPolicy.lottieNoneIndex, NvLottieFormatPolicy.lottieNoneIndex, NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex, NvLottieFormatPolicy.lottieNoneIndex,
    0, 5, // first_shape, shape_count
    0, 0, _f32Bits(1.0), 0, 0, 0,
    // Shape 0: GroupStart (12 words)
    NvLottieFormatPolicy.lottieShapeGroupStart,
    NvLottieFormatPolicy.lottieNoneIndex, NvLottieFormatPolicy.lottieNoneIndex, NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex, NvLottieFormatPolicy.lottieNoneIndex, NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    3, 0, 0, 0,
    // Shape 1: Path
    NvLottieFormatPolicy.lottieShapePath,
    NvLottieFormatPolicy.lottieNoneIndex, NvLottieFormatPolicy.lottieNoneIndex, NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex, NvLottieFormatPolicy.lottieNoneIndex, NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    0, 1, 0, 0,
    // Shape 2: Stroke (cap=1 round, join=1 round, ml=4.0 -> 40<<8 | 1<<4 | 1 = 10257)
    NvLottieFormatPolicy.lottieShapeStroke,
    0, NvLottieFormatPolicy.lottieNoneIndex, 1,
    NvLottieFormatPolicy.lottieNoneIndex, NvLottieFormatPolicy.lottieNoneIndex, NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    0, 0, (40 << 8) | (1 << 4) | 1, 0,
    // Shape 3: Trim (start=NONE(0), end=track 2, offset=NONE(0), mode=1)
    NvLottieFormatPolicy.lottieShapeTrim,
    NvLottieFormatPolicy.lottieNoneIndex, 2, NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex, NvLottieFormatPolicy.lottieNoneIndex, NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    0, 0, 1, 0,
    // Shape 4: GroupEnd
    NvLottieFormatPolicy.lottieShapeGroupEnd,
    NvLottieFormatPolicy.lottieNoneIndex, NvLottieFormatPolicy.lottieNoneIndex, NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex, NvLottieFormatPolicy.lottieNoneIndex, NvLottieFormatPolicy.lottieNoneIndex,
    NvLottieFormatPolicy.lottieNoneIndex,
    0, 0, 0, 0,
    // Tracks (3 * 4 words)
    3, 0, 0, 0, // track 0: static color at floats[0..3]
    1, 3, 0, 0, // track 1: static width at floats[3]
    1, 0, 2, 0, // track 2: 2 keyframes at kf[0..2]
    // Keyframes (2 * 8 words)
    _f32Bits(0.0), 4, _f32Bits(0.0), _f32Bits(0.0), _f32Bits(1.0), _f32Bits(1.0), 0, 0,
    _f32Bits(60.0), 5, _f32Bits(0.0), _f32Bits(0.0), _f32Bits(1.0), _f32Bits(1.0), 0, 0,
    // PathKeyframes (1 * 8 words)
    _f32Bits(0.0), 3, 6, _f32Bits(0.0), _f32Bits(0.0), _f32Bits(1.0), _f32Bits(1.0), 0,
    // Floats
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
    final res = _FakeResources(1, LottieTable.assetResourceKind, _buildAnimatedTrimCheckBytes());
    final scenePainter = NvScenePainter(tablePainters: <NvTablePainter>[painter]);
    addTearDown(scenePainter.dispose);

    Future<int> render(NvSceneTree tree, {String? savePath}) async {
      final recorder = ui.PictureRecorder();
      final canvas = Canvas(recorder);
      scenePainter.paint(canvas, tree, Offset.zero, resources: res);
      final pic = recorder.endRecording();
      final img = await pic.toImage(160, 160);
      if (savePath != null) {
        final png = await img.toByteData(format: ui.ImageByteFormat.png);
        if (png != null) File(savePath).writeAsBytesSync(png.buffer.asUint8List());
      }
      final raw = await img.toByteData(format: ui.ImageByteFormat.rawRgba);
      img.dispose();
      pic.dispose();
      final bytes = raw!.buffer.asUint8List();
      var lit = 0;
      for (var i = 0; i < bytes.length; i += 4) {
        if ((bytes[i] - 15).abs() > 20 || (bytes[i + 1] - 23).abs() > 20 || (bytes[i + 2] - 42).abs() > 20) {
          lit++;
        }
      }
      return lit;
    }

    final shotPath = Platform.environment['NV_LOTTIE_FLUTTER_SHOT'];
    final px0 = await render(_lottieScene(progress: 0.0));
    expect(painter.hasActivePlayers, isFalse);

    final px50 = await render(_lottieScene(progress: 0.5));
    expect(painter.hasActivePlayers, isFalse);

    final px100 = await render(_lottieScene(progress: 1.0), savePath: shotPath);
    expect(painter.hasActivePlayers, isFalse);

    expect(px50, greaterThan(px0 + 100));
    expect(px100, greaterThan(px50 + 100));

    // Free-running Once playback (restarted via playSeq = 1) steps to completion and returns to 0 Hz idle.
    final playingScene = _lottieScene(progress: -1.0, playing: true, loopMode: NvLottieLoopMode.once, playSeq: 1);
    await render(playingScene);
    expect(painter.hasActivePlayers, isTrue);
    for (var i = 0; i < 30; i++) {
      clockMicros += 50000;
      await render(playingScene);
    }
    expect(painter.hasActivePlayers, isFalse);
  });
}
