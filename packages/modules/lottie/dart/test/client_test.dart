import 'dart:convert';
import 'dart:typed_data';

import 'package:nativeview_host/nativeview_host.dart';
import 'package:nativeview_lottie_dart/ffi.dart';
import 'package:nativeview_lottie_dart/nativeview_lottie_dart.dart';
import 'package:test/test.dart';

int _f32Bits(double v) {
  final bd = ByteData(4)..setFloat32(0, v, Endian.little);
  return bd.getUint32(0, Endian.little);
}

Uint8List _buildSolidAssetBytes(double w, double h, double fps, double ip, double op) {
  final total = NvLottieFormatPolicy.lottieHeaderWords +
      NvLottieFormatPolicy.lottieCompWords +
      NvLottieFormatPolicy.lottieLayerWords;
  final words = Uint32List(total);
  words[0] = NvLottieFormatPolicy.lottieAssetMagic;
  words[1] = NvLottieFormatPolicy.lottieAssetVersion;
  words[2] = 0xCAFEBABE;
  words[3] = 0x00000001;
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
  words[lb + 17] = NvLottieFormatPolicy.lottieNoneIndex;
  final bd = ByteData(total * 4);
  for (var i = 0; i < total; i++) {
    bd.setUint32(i * 4, words[i], Endian.little);
  }
  return bd.buffer.asUint8List();
}

final class _FakeLottieTransport implements NvServiceTransport {
  _FakeLottieTransport(this.compiledBytes);

  final Uint8List compiledBytes;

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
      return compiledBytes;
    }
    if (methodId == LottieDirectConstants.methodInspectAsset) {
      final asset = LottieAsset.tryDecode(request);
      if (asset == null) {
        throw DirectException(ModStatus.invalidArg.code, 'invalid asset bytes');
      }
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
  test('LottieProps defaults match single-source playback conventions', () {
    const props = LottieProps();
    expect(props.assetId, 0);
    expect(props.playing, isTrue);
    expect(props.loopMode, NvLottieLoopMode.loop);
    expect(props.fit, NvLottieFit.contain);
    expect(props.flags, 0);
    expect(props.speed, 1.0);
    expect(props.progress, -1.0);
    expect(props.startFrame, -1.0);
    expect(props.endFrame, -1.0);
    expect(props.reducedMotionFrame, -1.0);
    expect(props.playSeq, 0);
    expect(props.isReducedMotion, isFalse);
    expect(props.hasScrub, isFalse);
  });

  test('LottieAsset decodes valid flat asset bytes and rejects invalid bytes', () {
    final bytes = _buildSolidAssetBytes(120, 80, 60, 0, 30);
    final asset = LottieAsset.decode(bytes);
    expect(asset.width, closeTo(120.0, 1e-4));
    expect(asset.height, closeTo(80.0, 1e-4));
    expect(asset.fps, closeTo(60.0, 1e-4));
    expect(asset.durationSecs, closeTo(0.5, 1e-4));
    expect(asset.layerCount, 1);
    expect(asset.compCount, 1);
    expect(asset.wordCount, bytes.length ~/ 4);

    expect(LottieAsset.tryDecode(Uint8List(8)), isNull);
    expect(() => LottieAsset.decode(Uint8List(8)), throwsFormatException);
  });

  test('LottieClient parseJson, parseJsonBytes, inspectAsset, validateAsset over transport', () {
    final bytes = _buildSolidAssetBytes(100, 100, 60, 0, 60);
    final client = LottieClient.transport(_FakeLottieTransport(bytes));
    addTearDown(client.dispose);

    const sampleJson = '{"v":"5.7.4","fr":60,"ip":0,"op":60,"w":100,"h":100,"layers":[]}';
    final compiled = client.parseJson(sampleJson);
    expect(compiled, equals(bytes));

    final compiledFromBytes = client.parseJsonBytes(Uint8List.fromList(utf8.encode(sampleJson)));
    expect(compiledFromBytes, equals(bytes));

    final info = client.inspectAsset(compiled);
    expect(info.width, closeTo(100.0, 1e-4));
    expect(info.height, closeTo(100.0, 1e-4));
    expect(info.fps, closeTo(60.0, 1e-4));
    expect(info.durationSecs, closeTo(1.0, 1e-4));
    expect(info.layerCount, 1);
    expect(info.compCount, 1);

    expect(client.validateAsset(compiled), isTrue);
    expect(client.validateAsset(Uint8List(8)), isFalse);
  });
}
