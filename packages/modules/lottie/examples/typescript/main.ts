import * as _nv from '@nativeview/host';
import type { NvRawHostEvent, NvServiceTransport } from '@nativeview/host';
import {
  LottieClient,
  LottieEvaluator,
  LottieHeader,
  LottieMethods,
  LottiePlayback,
  NvLottieFormatPolicy,
  NvLottieLoopMode,
  encodeLottieAssetInfoWire,
  sanitizeLottieConfig,
} from '../../js/index.ts';

function f32ToBits(v: number): number {
  const buf = new ArrayBuffer(4);
  new Float32Array(buf)[0] = v;
  return new Uint32Array(buf)[0];
}

function buildMinimalCompiledAsset(): Uint8Array {
  const NONE = NvLottieFormatPolicy.lottieNoneIndex;
  const floats = [
    f32ToBits(0.0), f32ToBits(0.0),     // pos
    f32ToBits(80.0), f32ToBits(80.0),   // size
    f32ToBits(0.13), f32ToBits(0.77), f32ToBits(0.37), // color
  ];
  const tracks = [
    2, 0, 0, NONE, // pos
    2, 2, 0, NONE, // size
    3, 4, 0, NONE, // color
  ];
  const shapes = [
    NvLottieFormatPolicy.lottieShapeGroupStart, NONE, NONE, NONE, NONE, NONE, NONE, NONE, 2, 0, 0, 0,
    NvLottieFormatPolicy.lottieShapeEllipse, 0, 1, NONE, NONE, NONE, NONE, NONE, 0, 0, 1, 0,
    NvLottieFormatPolicy.lottieShapeFill, 2, NONE, NONE, NONE, NONE, NONE, NONE, 0, 0, 1, 0,
    NvLottieFormatPolicy.lottieShapeGroupEnd, NONE, NONE, NONE, NONE, NONE, NONE, NONE, 0, 0, 0, 0,
  ];
  const layers = [
    NvLottieFormatPolicy.lottieLayerShape, NONE, f32ToBits(0.0), f32ToBits(60.0), f32ToBits(0.0),
    NONE, NONE, NONE, NONE, NONE,
    0, 4, 0, 0, f32ToBits(1.0), 0, 0, NONE,
  ];
  const words = new Uint32Array([
    NvLottieFormatPolicy.lottieAssetMagic,
    NvLottieFormatPolicy.lottieAssetVersion,
    0x1122_3344,
    0x5566_7788,
    f32ToBits(120.0),
    f32ToBits(120.0),
    f32ToBits(60.0),
    f32ToBits(0.0),
    f32ToBits(60.0),
    1, 4, 3, 0, 0, 1, 0, 0, 0, 0, floats.length,
    0, 1,
    ...layers,
    ...shapes,
    ...tracks,
    ...floats,
  ]);
  return new Uint8Array(words.buffer.slice(0));
}

class LocalLottieTransport implements NvServiceTransport {
  private readonly assetBytes = buildMinimalCompiledAsset();

  invokeSync(serviceId: number, methodId: number, request: Uint8Array): Uint8Array {
    if (serviceId !== LottieClient.SERVICE_ID) {
      throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown service');
    }
    if (methodId === LottieMethods.parseJson || methodId === LottieMethods.parseJsonBytes) {
      return this.assetBytes;
    }
    if (methodId === LottieMethods.validateAsset) {
      const words = LottieHeader.decodeWords(request);
      const valid = words !== null && new LottieHeader().parse(words);
      const w = new _nv.WireWriter();
      w.putBool(valid);
      return w.toBytes();
    }
    if (methodId === LottieMethods.inspectAsset) {
      const words = LottieHeader.decodeWords(request);
      const hdr = new LottieHeader();
      if (!words || !hdr.parse(words)) {
        throw new _nv.DirectError(_nv.ModStatus.Codec, 'invalid lottie asset');
      }
      const w = new _nv.WireWriter();
      encodeLottieAssetInfoWire(w, {
        hashLo: hdr.hashLo,
        hashHi: hdr.hashHi,
        width: hdr.width,
        height: hdr.height,
        fps: hdr.fps,
        inFrame: hdr.inFrame,
        outFrame: hdr.outFrame,
        durationSecs: (hdr.outFrame - hdr.inFrame) / hdr.fps,
        layerCount: hdr.layerCount,
        shapeCount: hdr.shapeCount,
        compCount: hdr.compCount,
        wordCount: words.length,
      });
      return w.toBytes();
    }
    throw new _nv.DirectError(_nv.ModStatus.Unsupported, 'unknown method');
  }

  async invokeAsync(serviceId: number, methodId: number, request: Uint8Array): Promise<Uint8Array> {
    return this.invokeSync(serviceId, methodId, request);
  }

  async *events(_serviceId: number): AsyncIterable<NvRawHostEvent> {}
}

function main(): void {
  _nv.NvServiceRegistry.setDefaultTransport(new LocalLottieTransport());

  // #region quickstart
  const lottie = new LottieClient();

  const badgeJson = JSON.stringify({
    v: '5.9.0',
    fr: 60,
    ip: 0,
    op: 60,
    w: 120,
    h: 120,
    layers: [],
  });

  const assetBytes = lottie.parseJson(badgeJson);
  if (!lottie.validateAsset(assetBytes)) {
    throw new Error('compiled asset failed validation');
  }

  const info = lottie.inspectAsset(assetBytes);
  if (info.width !== 120 || info.height !== 120) {
    throw new Error(`unexpected composition size: ${info.width}x${info.height}`);
  }

  const words = LottieHeader.decodeWords(assetBytes);
  const header = new LottieHeader();
  if (!words || !header.parse(words)) {
    throw new Error('failed to decode flat nv.res.lottie header');
  }

  const playback = new LottiePlayback();
  const evaluator = new LottieEvaluator();
  const posterFrame = header.outFrame;
  const config = sanitizeLottieConfig({
    playing: true,
    loopMode: NvLottieLoopMode.ONCE,
    reducedMotionFrame: posterFrame,
  });

  playback.step(config, header, 1.0 / 60.0);
  evaluator.evaluateFrame(words, header, playback.frame);
  if (evaluator.cmdCount !== 1) {
    throw new Error(`expected 1 draw command, got ${evaluator.cmdCount}`);
  }
  // #endregion quickstart

  console.log(
    `TypeScript LottieClient example passed (${info.wordCount} words, ${evaluator.cmdCount} draw cmd)`,
  );
}

main();
