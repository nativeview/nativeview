import { NvLottieFormatPolicy } from '../web/ts/nv_lottie_format_policy.generated.ts';

const SCRATCH_BUF = new ArrayBuffer(4);
const SCRATCH_U32 = new Uint32Array(SCRATCH_BUF);
const SCRATCH_F32 = new Float32Array(SCRATCH_BUF);

const IS_LITTLE_ENDIAN = (() => {
  const b = new ArrayBuffer(2);
  new Uint16Array(b)[0] = 0x0102;
  return new Uint8Array(b)[0] === 0x02;
})();

export function bitsToF32(word: number): number {
  SCRATCH_U32[0] = word >>> 0;
  return SCRATCH_F32[0];
}

/**
 * Decoded header metadata of a validated flat `nv.res.lottie` word slab.
 */
export class LottieHeader {
  hashLo = 0;
  hashHi = 0;
  width = 0.0;
  height = 0.0;
  fps = 60.0;
  inFrame = 0.0;
  outFrame = 0.0;
  layerCount = 0;
  shapeCount = 0;
  trackCount = 0;
  keyframeCount = 0;
  pathKfCount = 0;
  floatCount = 0;
  compCount = 0;
  offComps = 0;
  offLayers = 0;
  offShapes = 0;
  offTracks = 0;
  offKeyframes = 0;
  offPathKfs = 0;
  offFloats = 0;

  /**
   * Interprets little-endian `nv.res.lottie` bytes as `Uint32Array` words.
   * Zero-copy when 4-byte aligned on little-endian platforms.
   */
  static decodeWords(bytes: Uint8Array): Uint32Array | null {
    if (
      bytes.byteLength < NvLottieFormatPolicy.lottieHeaderWords * 4 ||
      (bytes.byteLength & 3) !== 0
    ) {
      return null;
    }
    const count = bytes.byteLength >>> 2;
    if (IS_LITTLE_ENDIAN && (bytes.byteOffset & 3) === 0) {
      return new Uint32Array(bytes.buffer, bytes.byteOffset, count);
    }
    const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength);
    const words = new Uint32Array(count);
    for (let i = 0; i < count; i++) {
      words[i] = view.getUint32(i * 4, true);
    }
    return words;
  }

  parse(words: Uint32Array): boolean {
    if (words.length < NvLottieFormatPolicy.lottieHeaderWords) return false;
    if (
      words[0] !== NvLottieFormatPolicy.lottieAssetMagic ||
      words[1] !== NvLottieFormatPolicy.lottieAssetVersion
    ) {
      return false;
    }
    this.hashLo = words[2] >>> 0;
    this.hashHi = words[3] >>> 0;
    this.width = bitsToF32(words[4]);
    this.height = bitsToF32(words[5]);
    this.fps = bitsToF32(words[6]);
    this.inFrame = bitsToF32(words[7]);
    this.outFrame = bitsToF32(words[8]);
    if (
      !Number.isFinite(this.width) ||
      !Number.isFinite(this.height) ||
      this.width <= 0.0 ||
      this.height <= 0.0 ||
      !Number.isFinite(this.fps) ||
      this.fps <= 0.0 ||
      !Number.isFinite(this.inFrame) ||
      !Number.isFinite(this.outFrame) ||
      this.outFrame < this.inFrame
    ) {
      return false;
    }
    this.layerCount = words[9] >>> 0;
    this.shapeCount = words[10] >>> 0;
    this.trackCount = words[11] >>> 0;
    this.keyframeCount = words[12] >>> 0;
    this.pathKfCount = words[13] >>> 0;
    this.floatCount = words[14] >>> 0;
    this.compCount = words[15] >>> 0;
    if (
      this.compCount <= 0 ||
      this.layerCount > NvLottieFormatPolicy.lottieMaxLayers ||
      this.shapeCount > NvLottieFormatPolicy.lottieMaxShapes
    ) {
      return false;
    }
    this.offComps = NvLottieFormatPolicy.lottieHeaderWords;
    this.offLayers = this.offComps + this.compCount * NvLottieFormatPolicy.lottieCompWords;
    this.offShapes = this.offLayers + this.layerCount * NvLottieFormatPolicy.lottieLayerWords;
    this.offTracks = this.offShapes + this.shapeCount * NvLottieFormatPolicy.lottieShapeWords;
    this.offKeyframes = this.offTracks + this.trackCount * NvLottieFormatPolicy.lottieTrackWords;
    this.offPathKfs =
      this.offKeyframes + this.keyframeCount * NvLottieFormatPolicy.lottieKeyframeWords;
    this.offFloats = this.offPathKfs + this.pathKfCount * NvLottieFormatPolicy.lottiePathKfWords;
    return this.offFloats + this.floatCount === words.length;
  }
}
