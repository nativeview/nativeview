import 'dart:typed_data';

import 'package:nativeview_lottie_dart/nativeview_lottie_dart.dart';
import 'package:test/test.dart';

int _f32Bits(double v) {
  final bd = ByteData(4)..setFloat32(0, v, Endian.little);
  return bd.getUint32(0, Endian.little);
}

Uint32List buildSolidAssetWords(double w, double h, double fps, double ip, double op) {
  final total = NvLottieFormatPolicy.lottieHeaderWords +
      NvLottieFormatPolicy.lottieCompWords +
      NvLottieFormatPolicy.lottieLayerWords;
  final words = Uint32List(total);
  words[0] = NvLottieFormatPolicy.lottieAssetMagic;
  words[1] = NvLottieFormatPolicy.lottieAssetVersion;
  words[2] = 9999;
  words[4] = _f32Bits(w);
  words[5] = _f32Bits(h);
  words[6] = _f32Bits(fps);
  words[7] = _f32Bits(ip);
  words[8] = _f32Bits(op);
  words[9] = 1;
  words[15] = 1;
  final cb = NvLottieFormatPolicy.lottieHeaderWords;
  words[cb] = 0;
  words[cb + 1] = 1;
  final lb = cb + NvLottieFormatPolicy.lottieCompWords;
  words[lb] = NvLottieFormatPolicy.lottieLayerSolid;
  words[lb + 1] = NvLottieFormatPolicy.lottieNoneIndex;
  words[lb + 2] = _f32Bits(ip);
  words[lb + 3] = _f32Bits(op);
  words[lb + 5] = NvLottieFormatPolicy.lottieNoneIndex;
  words[lb + 6] = NvLottieFormatPolicy.lottieNoneIndex;
  words[lb + 7] = NvLottieFormatPolicy.lottieNoneIndex;
  words[lb + 8] = NvLottieFormatPolicy.lottieNoneIndex;
  words[lb + 9] = NvLottieFormatPolicy.lottieNoneIndex;
  words[lb + 11] = 0xFF22C55E;
  words[lb + 12] = _f32Bits(w);
  words[lb + 13] = _f32Bits(h);
  words[lb + 14] = _f32Bits(1.0);
  return words;
}

void main() {
  test('LottiePlayback Once, scrub, and reduced motion idle at 0 Hz', () {
    final words = buildSolidAssetWords(100, 100, 60, 0, 30);
    final h = LottieHeader();
    expect(h.parse(words), isTrue);

    final pb = LottiePlayback();
    const once = LottieProps(
      assetId: 1,
      playing: true,
      loopMode: NvLottieLoopMode.once,
      fit: NvLottieFit.contain,
      flags: 0,
      speed: 1.0,
      progress: -1.0,
      startFrame: -1.0,
      endFrame: -1.0,
      reducedMotionFrame: -1.0,
      playSeq: 0,
    );
    expect(pb.wantsTick(once, h), isTrue);
    for (var i = 0; i < 40; i++) {
      pb.step(once, h, 1.0 / 60.0);
      if (!pb.active) break;
    }
    expect(pb.active, isFalse);
    expect(pb.wantsTick(once, h), isFalse);

    const rm = LottieProps(
      assetId: 1,
      playing: true,
      loopMode: NvLottieLoopMode.loop,
      fit: NvLottieFit.contain,
      flags: NvLottiePolicy.lottieFlagReducedMotion,
      speed: 1.0,
      progress: -1.0,
      startFrame: 0.0,
      endFrame: 30.0,
      reducedMotionFrame: 15.0,
      playSeq: 0,
    );
    expect(pb.wantsTick(rm, h), isFalse);
    pb.step(rm, h, 0.016);
    expect(pb.frame, closeTo(15.0, 1e-4));

    final eval = LottieEvaluator();
    eval.evaluateFrame(words, h, pb.frame);
    expect(eval.cmdCount, 1);
  });
}
