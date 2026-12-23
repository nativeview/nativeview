import 'dart:convert';
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_lottie_dart/ffi.dart';
import 'package:nativeview_lottie_dart/nativeview_lottie_dart.dart';

int _f32Bits(double v) {
  final bd = ByteData(4)..setFloat32(0, v, Endian.little);
  return bd.getUint32(0, Endian.little);
}

Uint8List _sampleAssetBytes() {
  final total = NvLottieFormatPolicy.lottieHeaderWords +
      NvLottieFormatPolicy.lottieCompWords +
      NvLottieFormatPolicy.lottieLayerWords;
  final words = Uint32List(total);
  words[0] = NvLottieFormatPolicy.lottieAssetMagic;
  words[1] = NvLottieFormatPolicy.lottieAssetVersion;
  words[2] = 0x10203040;
  words[4] = _f32Bits(120.0);
  words[5] = _f32Bits(120.0);
  words[6] = _f32Bits(60.0);
  words[7] = _f32Bits(0.0);
  words[8] = _f32Bits(60.0);
  words[9] = 1;
  words[15] = 1;
  final cb = NvLottieFormatPolicy.lottieHeaderWords;
  words[cb] = 0;
  words[cb + 1] = 1;
  final lb = cb + NvLottieFormatPolicy.lottieCompWords;
  words[lb] = NvLottieFormatPolicy.lottieLayerSolid;
  words[lb + 1] = NvLottieFormatPolicy.lottieNoneIndex;
  words[lb + 2] = _f32Bits(0.0);
  words[lb + 3] = _f32Bits(60.0);
  words[lb + 5] = NvLottieFormatPolicy.lottieNoneIndex;
  words[lb + 6] = NvLottieFormatPolicy.lottieNoneIndex;
  words[lb + 7] = NvLottieFormatPolicy.lottieNoneIndex;
  words[lb + 8] = NvLottieFormatPolicy.lottieNoneIndex;
  words[lb + 9] = NvLottieFormatPolicy.lottieNoneIndex;
  words[lb + 11] = 0xFF22C55E;
  words[lb + 12] = _f32Bits(120.0);
  words[lb + 13] = _f32Bits(120.0);
  words[lb + 14] = _f32Bits(1.0);
  final bd = ByteData(total * 4);
  for (var i = 0; i < total; i++) {
    bd.setUint32(i * 4, words[i], Endian.little);
  }
  return bd.buffer.asUint8List();
}

final class _LocalLottieTransport implements NvServiceTransport {
  final Uint8List _sample = _sampleAssetBytes();

  @override
  Uint8List invokeSync(int serviceId, int methodId, Uint8List request) {
    if (serviceId != LottieDirectConstants.serviceId) {
      throw DirectException(ModStatus.unsupported.code, 'unknown service');
    }
    if (methodId == LottieDirectConstants.methodParseJson ||
        methodId == LottieDirectConstants.methodParseJsonBytes) {
      final src = utf8.decode(request);
      if (!src.contains('"layers"')) {
        throw DirectException(ModStatus.invalidArg.code, 'invalid lottie json');
      }
      return _sample;
    }
    if (methodId == LottieDirectConstants.methodInspectAsset) {
      final asset = LottieAsset.decode(request);
      final info = LottieAssetInfo(
        hashLo: asset.hashLo,
        hashHi: asset.hashHi,
        width: asset.width,
        height: asset.height,
        fps: asset.fps,
        inFrame: asset.inFrame,
        outFrame: asset.outFrame,
        durationSecs: asset.durationSecs,
        layerCount: asset.layerCount,
        shapeCount: asset.shapeCount,
        compCount: asset.compCount,
        wordCount: asset.wordCount,
      );
      final w = WireWriter();
      info.encodeWire(w);
      return w.toBytes();
    }
    if (methodId == LottieDirectConstants.methodValidateAsset) {
      final valid = LottieAsset.tryDecode(request) != null;
      return Uint8List.fromList(<int>[valid ? 1 : 0]);
    }
    throw DirectException(ModStatus.unsupported.code, 'unknown method');
  }

  @override
  Future<Uint8List> invokeAsync(
    int serviceId,
    int methodId,
    Uint8List request, {
    NvCancelToken? cancelToken,
  }) async =>
      invokeSync(serviceId, methodId, request);

  @override
  Stream<NvRawHostEvent> events(int serviceId) => const Stream<NvRawHostEvent>.empty();
}

void main() {
  NvServiceRegistry.setDefaultTransport(_LocalLottieTransport());

  // #region quickstart
  final lottie = LottieClient();

  const json = '{"v":"5.7.4","fr":60,"ip":0,"op":60,"w":120,"h":120,"layers":[]}';
  final assetBytes = lottie.parseJson(json);
  assert(lottie.validateAsset(assetBytes));

  final info = lottie.inspectAsset(assetBytes);
  assert(info.width == 120.0 && info.height == 120.0 && info.fps == 60.0);

  final asset = LottieAsset.decode(assetBytes);
  final playback = LottiePlayback();
  final evaluator = LottieEvaluator();
  const props = LottieProps(loopMode: NvLottieLoopMode.once);

  playback.step(props, asset.header, 0.0);
  evaluator.evaluateFrame(asset.words, asset.header, playback.frame);
  assert(evaluator.cmdCount == 1);
  // #endregion quickstart

  print('Dart LottieClient example passed (${assetBytes.length} B asset, ${info.durationSecs}s)');
}
