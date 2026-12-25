import { Key64 } from '@nativeview/host';
import { NvLottieFormatPolicy } from '../web/ts/nv_lottie_format_policy.generated.ts';

const SCRATCH_BUF = new ArrayBuffer(4);
const SCRATCH_U32 = new Uint32Array(SCRATCH_BUF);
const SCRATCH_F32 = new Float32Array(SCRATCH_BUF);

const IS_LITTLE_ENDIAN = (() => {
  const b = new ArrayBuffer(2);
  new Uint16Array(b)[0] = 0x0102;
  return new Uint8Array(b)[0] === 0x02;
})();

const KEY_COLOR_PRIMARY = Key64.of('color.primary');
export const LOTTIE_KEY_COLOR_PRIMARY_LO: number = KEY_COLOR_PRIMARY.lo;
export const LOTTIE_KEY_COLOR_PRIMARY_HI: number = KEY_COLOR_PRIMARY.hi;

export function bitsToF32(word: number): number {
  SCRATCH_U32[0] = word >>> 0;
  return SCRATCH_F32[0];
}

export function f32ToBits(value: number): number {
  SCRATCH_F32[0] = value;
  return SCRATCH_U32[0] >>> 0;
}

/**
 * Deterministic 64-bit XXH64 hash (`lo`, `hi` unsigned 32-bit halves) matching
 * `nativeview_hash::xxh64(name.as_bytes(), 0)` / `Key64::of(name)`.
 */
export function key64LoHi(name: string): readonly [number, number] {
  const k = Key64.of(name);
  return [k.lo, k.hi];
}

/** Unsigned 64-bit comparison over `(lo, hi)` 32-bit halves. */
export function cmpU64(aLo: number, aHi: number, bLo: number, bHi: number): number {
  const ah = aHi >>> 0;
  const bh = bHi >>> 0;
  if (ah !== bh) return ah < bh ? -1 : 1;
  const al = aLo >>> 0;
  const bl = bLo >>> 0;
  return al === bl ? 0 : al < bl ? -1 : 1;
}

function decodeAlignedU32(bytes: Uint8Array, minWords: number): Uint32Array | null {
  if (bytes.byteLength < minWords * 4 || (bytes.byteLength & 3) !== 0) {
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

/** Non-premultiplied RGBA8888 color (`0..255` per channel). */
export interface LottieColorRgba {
  readonly r: number;
  readonly g: number;
  readonly b: number;
  readonly a: number;
}

/**
 * Flexible color input accepted by `tint` and color slot overrides:
 * - CSS string (`#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb(...)`, `rgba(...)`)
 * - `LottieColorRgba` object (`0..255` channels)
 * - Normalized `[r, g, b]` or `[r, g, b, a]` tuple (`0.0..=1.0`)
 */
export type LottieColorInput =
  | string
  | LottieColorRgba
  | readonly [number, number, number]
  | readonly [number, number, number, number];

function clampByte(v: number): number {
  if (!Number.isFinite(v)) return 0;
  return v <= 0 ? 0 : v >= 255 ? 255 : Math.round(v);
}

function clampUnit(v: number): number {
  if (!Number.isFinite(v)) return 0.0;
  return v <= 0.0 ? 0.0 : v >= 1.0 ? 1.0 : v;
}

const RGB_FUNC_RE =
  /^rgba?\(\s*([+-]?\d*\.?\d+)\s*[,\s]\s*([+-]?\d*\.?\d+)\s*[,\s]\s*([+-]?\d*\.?\d+)(?:\s*[,/]\s*([+-]?\d*\.?\d+%?))?\s*\)$/i;

export function parseLottieColor(input: LottieColorInput | null | undefined): LottieColorRgba | null {
  if (input === null || input === undefined) return null;
  if (typeof input === 'string') {
    const s = input.trim();
    if (s.startsWith('#')) {
      const hex = s.slice(1);
      if (hex.length === 3 || hex.length === 4) {
        const r = Number.parseInt(hex[0], 16);
        const g = Number.parseInt(hex[1], 16);
        const b = Number.parseInt(hex[2], 16);
        const a = hex.length === 4 ? Number.parseInt(hex[3], 16) : 15;
        if (Number.isNaN(r) || Number.isNaN(g) || Number.isNaN(b) || Number.isNaN(a)) return null;
        return { r: r * 17, g: g * 17, b: b * 17, a: a * 17 };
      }
      if (hex.length === 6 || hex.length === 8) {
        const r = Number.parseInt(hex.slice(0, 2), 16);
        const g = Number.parseInt(hex.slice(2, 4), 16);
        const b = Number.parseInt(hex.slice(4, 6), 16);
        const a = hex.length === 8 ? Number.parseInt(hex.slice(6, 8), 16) : 255;
        if (Number.isNaN(r) || Number.isNaN(g) || Number.isNaN(b) || Number.isNaN(a)) return null;
        return { r, g, b, a };
      }
      return null;
    }
    const m = RGB_FUNC_RE.exec(s);
    if (!m) return null;
    const r = clampByte(Number(m[1]));
    const g = clampByte(Number(m[2]));
    const b = clampByte(Number(m[3]));
    let a = 255;
    if (m[4] !== undefined) {
      if (m[4].endsWith('%')) {
        a = clampByte((Number(m[4].slice(0, -1)) * 255) / 100);
      } else {
        const rawA = Number(m[4]);
        a = rawA <= 1.0 ? clampByte(rawA * 255) : clampByte(rawA);
      }
    }
    return { r, g, b, a };
  }
  if (Array.isArray(input)) {
    if (input.length !== 3 && input.length !== 4) return null;
    return {
      r: clampByte(clampUnit(input[0]) * 255),
      g: clampByte(clampUnit(input[1]) * 255),
      b: clampByte(clampUnit(input[2]) * 255),
      a: input.length === 4 ? clampByte(clampUnit(input[3]) * 255) : 255,
    };
  }
  if (typeof input === 'object' && 'r' in input && 'g' in input && 'b' in input) {
    return {
      r: clampByte(input.r),
      g: clampByte(input.g),
      b: clampByte(input.b),
      a: 'a' in input && typeof input.a === 'number' ? clampByte(input.a) : 255,
    };
  }
  return null;
}

/** Decoded named marker from a validated `NVLT` v2 asset. */
export interface LottieMarker {
  readonly keyLo: number;
  readonly keyHi: number;
  readonly time: number;
  readonly duration: number;
  readonly endFrame: number;
}

/**
 * Decoded header metadata and section offsets of a validated flat `NVLT` v2 `nv.res.lottie` slab.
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
  markerCount = 0;
  slotCount = 0;
  gradientCount = 0;
  dashCount = 0;
  offComps = 0;
  offLayers = 0;
  offShapes = 0;
  offTracks = 0;
  offKeyframes = 0;
  offPathKfs = 0;
  offMarkers = 0;
  offSlots = 0;
  offGradients = 0;
  offDashes = 0;
  offFloats = 0;

  /**
   * Interprets little-endian `nv.res.lottie` bytes as `Uint32Array` words.
   * Zero-copy when 4-byte aligned on little-endian platforms.
   */
  static decodeWords(bytes: Uint8Array): Uint32Array | null {
    return decodeAlignedU32(bytes, NvLottieFormatPolicy.lottieHeaderWords);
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
    this.markerCount = words[16] >>> 0;
    this.slotCount = words[17] >>> 0;
    this.gradientCount = words[18] >>> 0;
    this.dashCount = words[19] >>> 0;
    if (
      this.compCount <= 0 ||
      this.layerCount > NvLottieFormatPolicy.lottieMaxLayers ||
      this.shapeCount > NvLottieFormatPolicy.lottieMaxShapes ||
      this.markerCount > NvLottieFormatPolicy.lottieMaxMarkers ||
      this.slotCount > NvLottieFormatPolicy.lottieMaxSlots ||
      this.gradientCount > NvLottieFormatPolicy.lottieMaxGradients ||
      this.dashCount > NvLottieFormatPolicy.lottieMaxDashes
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
    this.offMarkers = this.offPathKfs + this.pathKfCount * NvLottieFormatPolicy.lottiePathKfWords;
    this.offSlots = this.offMarkers + this.markerCount * NvLottieFormatPolicy.lottieMarkerWords;
    this.offGradients = this.offSlots + this.slotCount * NvLottieFormatPolicy.lottieSlotWords;
    this.offDashes =
      this.offGradients + this.gradientCount * NvLottieFormatPolicy.lottieGradientWords;
    this.offFloats = this.offDashes + this.dashCount * NvLottieFormatPolicy.lottieDashWords;
    return this.offFloats + this.floatCount === words.length;
  }
}

/** Binary-searches the sorted marker table of `words` in O(log M) using unsigned `(hi, lo)`. */
export function findMarker(
  words: Uint32Array,
  h: LottieHeader,
  keyLo: number,
  keyHi: number,
): LottieMarker | null {
  let lo = 0;
  let hi = h.markerCount;
  const stride = NvLottieFormatPolicy.lottieMarkerWords;
  const tLo = keyLo >>> 0;
  const tHi = keyHi >>> 0;
  while (lo < hi) {
    const mid = lo + ((hi - lo) >>> 1);
    const base = h.offMarkers + mid * stride;
    const cmp = cmpU64(words[base], words[base + 1], tLo, tHi);
    if (cmp === 0) {
      const time = bitsToF32(words[base + 2]);
      const duration = bitsToF32(words[base + 3]);
      return {
        keyLo: tLo,
        keyHi: tHi,
        time,
        duration,
        endFrame: time + (duration > 0.0 ? duration : 0.0),
      };
    }
    if (cmp < 0) lo = mid + 1;
    else hi = mid;
  }
  return null;
}

/** Convenience marker lookup by UTF-8 marker name (`cm`). */
export function findMarkerByName(
  words: Uint32Array,
  h: LottieHeader,
  name: string,
): LottieMarker | null {
  const [lo, hi] = key64LoHi(name);
  return findMarker(words, h, lo, hi);
}

/**
 * Validated zero-copy view over a sorted flat `nv.res.lottie_slots` (`NVLS` v1) word slab.
 */
export class LottieSlotOverridesView {
  words: Uint32Array | null = null;
  count = 0;

  static decodeWords(bytes: Uint8Array): Uint32Array | null {
    return decodeAlignedU32(bytes, NvLottieFormatPolicy.lottieSlotsHeaderWords);
  }

  parse(words: Uint32Array): boolean {
    this.words = null;
    this.count = 0;
    const hdrWords = NvLottieFormatPolicy.lottieSlotsHeaderWords;
    const entryWords = NvLottieFormatPolicy.lottieSlotsEntryWords;
    if (words.length < hdrWords) return false;
    if (
      words[0] !== NvLottieFormatPolicy.lottieSlotsMagic ||
      words[1] !== NvLottieFormatPolicy.lottieSlotsVersion
    ) {
      return false;
    }
    const count = words[2] >>> 0;
    if (count > NvLottieFormatPolicy.lottieMaxSlotOverrides) return false;
    if (words.length !== hdrWords + count * entryWords) return false;
    let prevLo = 0;
    let prevHi = 0;
    for (let i = 0; i < count; i++) {
      const base = hdrWords + i * entryWords;
      const lo = words[base] >>> 0;
      const hi = words[base + 1] >>> 0;
      if (i > 0 && cmpU64(lo, hi, prevLo, prevHi) <= 0) return false;
      prevLo = lo;
      prevHi = hi;
      if ((words[base + 2] >>> 0) > NvLottieFormatPolicy.lottieSlotVec4) return false;
      for (let c = 0; c < 4; c++) {
        if (!Number.isFinite(bitsToF32(words[base + 3 + c]))) return false;
      }
    }
    this.words = words;
    this.count = count;
    return true;
  }

  /**
   * Zero-alloc O(log N) binary search writing `[v0, v1, v2, v3]` into `out4`.
   * Returns the slot kind (`>= 0`) if present, or `-1` when absent.
   */
  lookupInto(keyLo: number, keyHi: number, out4: Float32Array): number {
    const w = this.words;
    if (!w || this.count === 0) return -1;
    const hdrWords = NvLottieFormatPolicy.lottieSlotsHeaderWords;
    const entryWords = NvLottieFormatPolicy.lottieSlotsEntryWords;
    const tLo = keyLo >>> 0;
    const tHi = keyHi >>> 0;
    let lo = 0;
    let hi = this.count;
    while (lo < hi) {
      const mid = lo + ((hi - lo) >>> 1);
      const base = hdrWords + mid * entryWords;
      const cmp = cmpU64(w[base], w[base + 1], tLo, tHi);
      if (cmp === 0) {
        out4[0] = bitsToF32(w[base + 3]);
        out4[1] = bitsToF32(w[base + 4]);
        out4[2] = bitsToF32(w[base + 5]);
        out4[3] = bitsToF32(w[base + 6]);
        return w[base + 2] >>> 0;
      }
      if (cmp < 0) lo = mid + 1;
      else hi = mid;
    }
    return -1;
  }

  get(keyLo: number, keyHi: number): { kind: number; values: [number, number, number, number] } | null {
    const tmp = new Float32Array(4);
    const kind = this.lookupInto(keyLo, keyHi, tmp);
    if (kind < 0) return null;
    return { kind, values: [tmp[0], tmp[1], tmp[2], tmp[3]] };
  }

  getByName(name: string): { kind: number; values: [number, number, number, number] } | null {
    const [lo, hi] = key64LoHi(name);
    return this.get(lo, hi);
  }
}

export type LottieSlotValue =
  | number
  | string
  | LottieColorRgba
  | readonly [number, number]
  | readonly [number, number, number]
  | readonly [number, number, number, number]
  | { readonly kind: 'scalar'; readonly value: number }
  | { readonly kind: 'vec2'; readonly value: readonly [number, number] }
  | { readonly kind: 'color'; readonly value: LottieColorInput }
  | { readonly kind: 'vec4'; readonly value: readonly [number, number, number, number] };

export type LottieSlotsInput =
  | Uint8Array
  | Uint32Array
  | LottieSlotOverridesView
  | Readonly<Record<string, LottieSlotValue>>;

function safeF32(v: number): number {
  return Number.isFinite(v) ? v : 0.0;
}

function encodeSlotValue(
  name: string,
  raw: LottieSlotValue,
): { kind: number; v0: number; v1: number; v2: number; v3: number } | null {
  if (typeof raw === 'number') {
    return { kind: NvLottieFormatPolicy.lottieSlotScalar, v0: safeF32(raw), v1: 0, v2: 0, v3: 0 };
  }
  if (typeof raw === 'string') {
    const c = parseLottieColor(raw);
    if (!c) return null;
    return {
      kind: NvLottieFormatPolicy.lottieSlotColor,
      v0: c.r / 255.0,
      v1: c.g / 255.0,
      v2: c.b / 255.0,
      v3: c.a / 255.0,
    };
  }
  if (Array.isArray(raw)) {
    if (raw.length === 2) {
      return {
        kind: NvLottieFormatPolicy.lottieSlotVec2,
        v0: safeF32(raw[0]),
        v1: safeF32(raw[1]),
        v2: 0,
        v3: 0,
      };
    }
    if (raw.length === 3) {
      return {
        kind: NvLottieFormatPolicy.lottieSlotColor,
        v0: safeF32(raw[0]),
        v1: safeF32(raw[1]),
        v2: safeF32(raw[2]),
        v3: 1.0,
      };
    }
    if (raw.length === 4) {
      const isColor = name.includes('color') || name.includes('Color');
      return {
        kind: isColor ? NvLottieFormatPolicy.lottieSlotColor : NvLottieFormatPolicy.lottieSlotVec4,
        v0: safeF32(raw[0]),
        v1: safeF32(raw[1]),
        v2: safeF32(raw[2]),
        v3: safeF32(raw[3]),
      };
    }
    return null;
  }
  if (typeof raw === 'object' && raw !== null) {
    if ('kind' in raw) {
      if (raw.kind === 'scalar') {
        return {
          kind: NvLottieFormatPolicy.lottieSlotScalar,
          v0: safeF32(raw.value),
          v1: 0,
          v2: 0,
          v3: 0,
        };
      }
      if (raw.kind === 'vec2') {
        return {
          kind: NvLottieFormatPolicy.lottieSlotVec2,
          v0: safeF32(raw.value[0]),
          v1: safeF32(raw.value[1]),
          v2: 0,
          v3: 0,
        };
      }
      if (raw.kind === 'color') {
        const c = parseLottieColor(raw.value);
        if (!c) return null;
        return {
          kind: NvLottieFormatPolicy.lottieSlotColor,
          v0: c.r / 255.0,
          v1: c.g / 255.0,
          v2: c.b / 255.0,
          v3: c.a / 255.0,
        };
      }
      if (raw.kind === 'vec4') {
        return {
          kind: NvLottieFormatPolicy.lottieSlotVec4,
          v0: safeF32(raw.value[0]),
          v1: safeF32(raw.value[1]),
          v2: safeF32(raw.value[2]),
          v3: safeF32(raw.value[3]),
        };
      }
      return null;
    }
    const c = parseLottieColor(raw as LottieColorRgba);
    if (c) {
      return {
        kind: NvLottieFormatPolicy.lottieSlotColor,
        v0: c.r / 255.0,
        v1: c.g / 255.0,
        v2: c.b / 255.0,
        v3: c.a / 255.0,
      };
    }
  }
  return null;
}

/**
 * Builds a canonical, sorted `NVLS` v1 `Uint32Array` slab from a semantic slot map.
 */
export function buildSlotOverrides(entries: Readonly<Record<string, LottieSlotValue>>): Uint32Array {
  const maxEntries = NvLottieFormatPolicy.lottieMaxSlotOverrides;
  const list: Array<{ lo: number; hi: number; kind: number; v0: number; v1: number; v2: number; v3: number }> = [];
  for (const name of Object.keys(entries)) {
    const enc = encodeSlotValue(name, entries[name]);
    if (!enc) continue;
    const [lo, hi] = key64LoHi(name);
    let updated = false;
    for (let i = 0; i < list.length; i++) {
      if (list[i].lo === lo && list[i].hi === hi) {
        list[i].kind = enc.kind;
        list[i].v0 = enc.v0;
        list[i].v1 = enc.v1;
        list[i].v2 = enc.v2;
        list[i].v3 = enc.v3;
        updated = true;
        break;
      }
    }
    if (!updated && list.length < maxEntries) {
      list.push({ lo, hi, ...enc });
    }
  }
  list.sort((a, b) => cmpU64(a.lo, a.hi, b.lo, b.hi));
  const hdrWords = NvLottieFormatPolicy.lottieSlotsHeaderWords;
  const entryWords = NvLottieFormatPolicy.lottieSlotsEntryWords;
  const words = new Uint32Array(hdrWords + list.length * entryWords);
  words[0] = NvLottieFormatPolicy.lottieSlotsMagic;
  words[1] = NvLottieFormatPolicy.lottieSlotsVersion;
  words[2] = list.length >>> 0;
  words[3] = 0;
  for (let i = 0; i < list.length; i++) {
    const e = list[i];
    const base = hdrWords + i * entryWords;
    words[base] = e.lo >>> 0;
    words[base + 1] = e.hi >>> 0;
    words[base + 2] = e.kind >>> 0;
    words[base + 3] = f32ToBits(e.v0);
    words[base + 4] = f32ToBits(e.v1);
    words[base + 5] = f32ToBits(e.v2);
    words[base + 6] = f32ToBits(e.v3);
  }
  return words;
}

/** Normalizes any `LottieSlotsInput` into a validated `LottieSlotOverridesView` (or `null`). */
export function resolveSlotOverrides(
  input: LottieSlotsInput | null | undefined,
): LottieSlotOverridesView | null {
  if (input === null || input === undefined) return null;
  if (input instanceof LottieSlotOverridesView) {
    return input.words ? input : null;
  }
  let words: Uint32Array | null = null;
  if (input instanceof Uint32Array) {
    words = input;
  } else if (input instanceof Uint8Array) {
    words = LottieSlotOverridesView.decodeWords(input);
  } else if (typeof input === 'object') {
    words = buildSlotOverrides(input);
  }
  if (!words) return null;
  const view = new LottieSlotOverridesView();
  return view.parse(words) ? view : null;
}
