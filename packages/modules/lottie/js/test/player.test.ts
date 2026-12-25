import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import * as _nv from '@nativeview/host';
import {
  LottieClient,
  LottieDrawOp,
  LottieEvaluator,
  LottieHeader,
  LottieMattePool,
  LottiePlayback,
  LottieSlotOverridesView,
  NvLottieCanvasPlayer,
  NvLottieElement,
  NvLottieFit,
  NvLottieFormatPolicy,
  NvLottieLoopMode,
  NvLottiePolicy,
  applyNvLottieProps,
  buildSlotOverrides,
  cmpU64,
  createNvLottie,
  defaultLottieConfig,
  f32ToBits,
  findMarker,
  findMarkerByName,
  key64LoHi,
  loadLottieWasm,
  parseLottieColor,
  renderLottieToCanvas2D,
  sanitizeLottieConfig,
  type MatteCanvasLike,
  type ReactLike,
} from '../index.ts';

interface V2FixtureOptions {
  readonly matteMode?: number;
  readonly oddDash?: boolean;
  readonly separateSlotDefaultTrack?: boolean;
  readonly mattedLayerOutFrame?: number;
}

function packStrokeStyle(cap: number, join: number, miterLimit: number): number {
  const ml = Math.round(Math.min(Math.max(miterLimit, 1.0), 200.0) * 10.0);
  return (cap & 0xf) | ((join & 0xf) << 4) | (ml << 8);
}

/**
 * Builds a canonical flat `NVLT` v2 word slab exercising:
 * - 2 sorted markers: `"idle"` `[0, 20]` and `"action"` `[20, 60]`
 * - 3 sorted slots: `"color.primary"`, `"style.solid"`, `"style.outline.width"`
 * - 2 gradients:
 *   - grad 0: keyframed radial (t=0 red->blue with alpha 1->0.5, t=60 green->yellow with alpha 1->1)
 *   - grad 1: static linear (cyan -> magenta)
 * - stroke dashes (either `[8, 4]` + animated offset `0 -> 12`, or single odd `[6]`)
 * - 4 layers in root comp (index 0 = top, index 3 = bottom):
 *   - layer 0: matte source (`td=1`, white ellipse centered at `[60, 60]`)
 *   - layer 1: matted shape layer (`tt=matteMode` -> layer 0) with radial gradient fill (focal `h=50, a=90`)
 *   - layer 2: shape layer at `[30, 60]` with slot-bound fill, slot-bound dashed stroke, and linear gradient stroke
 *   - layer 3: solid background layer (`120x120`)
 */
function buildV2LottieWords(opts: V2FixtureOptions = {}): Uint32Array {
  const NONE = NvLottieFormatPolicy.lottieNoneIndex;
  const matteMode = opts.matteMode ?? NvLottieFormatPolicy.lottieMatteAlpha;
  const oddDash = opts.oddDash ?? false;
  const sepDefault = opts.separateSlotDefaultTrack ?? false;
  const mattedOut = opts.mattedLayerOutFrame ?? 60.0;

  const floats: number[] = [];
  const pushFloats = (...vals: number[]): number => {
    const off = floats.length;
    for (const v of vals) floats.push(f32ToBits(v));
    return off;
  };

  const keyframes: number[] = [];
  const pushKf = (t: number, valOff: number, hold = false): number => {
    const idx = keyframes.length / NvLottieFormatPolicy.lottieKeyframeWords;
    keyframes.push(
      f32ToBits(t), valOff,
      f32ToBits(0.0), f32ToBits(0.0), f32ToBits(1.0), f32ToBits(1.0),
      hold ? 1 : 0, 0,
    );
    return idx;
  };

  const tracks: number[] = [];
  const pushStaticTrack = (vals: number[], slotIdx: number = NONE): number => {
    const idx = tracks.length / NvLottieFormatPolicy.lottieTrackWords;
    const off = pushFloats(...vals);
    tracks.push(vals.length, off, 0, slotIdx);
    return idx;
  };
  const pushAnimTrack = (
    dims: number,
    kfs: Array<[number, number[]]>,
    slotIdx: number = NONE,
  ): number => {
    const idx = tracks.length / NvLottieFormatPolicy.lottieTrackWords;
    const firstKf = keyframes.length / NvLottieFormatPolicy.lottieKeyframeWords;
    for (const [t, vals] of kfs) {
      pushKf(t, pushFloats(...vals));
    }
    tracks.push(dims, firstKf, kfs.length, slotIdx);
    return idx;
  };

  // Slots sorted by unsigned (hi, lo)
  const slotSpecs = [
    { name: 'color.primary', kind: NvLottieFormatPolicy.lottieSlotColor },
    { name: 'style.solid', kind: NvLottieFormatPolicy.lottieSlotScalar },
    { name: 'style.outline.width', kind: NvLottieFormatPolicy.lottieSlotScalar },
  ].map((s) => {
    const [lo, hi] = key64LoHi(s.name);
    return { ...s, lo, hi };
  });
  slotSpecs.sort((a, b) => cmpU64(a.lo, a.hi, b.lo, b.hi));
  const slotIdxByName = new Map<string, number>();
  slotSpecs.forEach((s, i) => slotIdxByName.set(s.name, i));

  const sColor = slotIdxByName.get('color.primary')!;
  const sOpac = slotIdxByName.get('style.solid')!;
  const sWidth = slotIdxByName.get('style.outline.width')!;

  // Tracks
  const tCenter = pushStaticTrack([60.0, 60.0]);
  const tLeftCenter = pushStaticTrack([30.0, 60.0]);
  const tZero2 = pushStaticTrack([0.0, 0.0]);
  const tElSize = pushStaticTrack([80.0, 80.0]);
  const tRectSize = pushStaticTrack([100.0, 100.0]);
  const tSmallRect = pushStaticTrack([30.0, 30.0]);
  const tRadius8 = pushStaticTrack([8.0]);
  const tWhite = pushStaticTrack([1.0, 1.0, 1.0]);
  const tGradStart = pushStaticTrack([0.0, 0.0]);
  const tGradEnd = pushStaticTrack([50.0, 0.0]);
  const tHlLen = pushStaticTrack([50.0]);
  const tHlAngle = pushStaticTrack([90.0]);

  const tSlotColorDefault = pushStaticTrack([0.1, 0.2, 0.9, 1.0], sColor);
  const tInlineFillColor = sepDefault
    ? pushStaticTrack([0.9, 0.9, 0.1, 1.0], sColor)
    : tSlotColorDefault;
  const tSlotOpac = pushStaticTrack([100.0], sOpac);
  const tSlotWidth = pushStaticTrack([4.0], sWidth);

  const tDashLen = pushStaticTrack([oddDash ? 6.0 : 8.0]);
  const tDashGap = pushStaticTrack([4.0]);
  const tDashOff = pushAnimTrack(1, [
    [0.0, [0.0]],
    [60.0, [12.0]],
  ]);
  const tLinStart = pushStaticTrack([-15.0, 0.0]);
  const tLinEnd = pushStaticTrack([15.0, 0.0]);
  const tLinWidth = pushStaticTrack([2.0]);

  // Animated rect position track for classic animation test (layer 2 shape or standalone)
  const tAnimPos = pushAnimTrack(2, [
    [0.0, [20.0, 60.0]],
    [60.0, [100.0, 60.0]],
  ]);

  // Markers sorted by unsigned (hi, lo)
  const markerSpecs = [
    { name: 'idle', time: 0.0, duration: 20.0 },
    { name: 'action', time: 20.0, duration: 40.0 },
  ].map((m) => {
    const [lo, hi] = key64LoHi(m.name);
    return { ...m, lo, hi };
  });
  markerSpecs.sort((a, b) => cmpU64(a.lo, a.hi, b.lo, b.hi));
  const markers: number[] = [];
  for (const m of markerSpecs) {
    markers.push(m.lo, m.hi, f32ToBits(m.time), f32ToBits(m.duration));
  }

  // Slot records
  const defaultTrackForSlot = (name: string): number => {
    if (name === 'color.primary') return tSlotColorDefault;
    if (name === 'style.solid') return tSlotOpac;
    return tSlotWidth;
  };
  const slots: number[] = [];
  for (const s of slotSpecs) {
    slots.push(s.lo, s.hi, s.kind, defaultTrackForSlot(s.name));
  }

  // Gradients:
  // grad 0 (keyframed 2 stops): t=0 [(0,1,0,0,1), (1,0,0,1,0.5)], t=60 [(0,0,1,0,1), (1,1,1,0,1)]
  const g0Kf0Off = pushFloats(0.0, 1.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, 1.0, 0.5);
  const g0Kf1Off = pushFloats(0.0, 0.0, 1.0, 0.0, 1.0, 1.0, 1.0, 1.0, 0.0, 1.0);
  const g0FirstKf = pushKf(0.0, g0Kf0Off);
  pushKf(60.0, g0Kf1Off);

  // grad 1 (static 2 stops): cyan -> magenta
  const g1Off = pushFloats(0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 0.0, 1.0, 1.0);

  const gradients: number[] = [
    2, g0FirstKf, 2, 0, // grad 0: keyframed
    2, g1Off, 0, 0,     // grad 1: static
  ];

  // Dashes
  const dashes: number[] = oddDash
    ? [NvLottieFormatPolicy.lottieDashLength, tDashLen]
    : [
        NvLottieFormatPolicy.lottieDashLength, tDashLen,
        NvLottieFormatPolicy.lottieDashGap, tDashGap,
      ];
  const dashCount = dashes.length / NvLottieFormatPolicy.lottieDashWords;

  // Shapes
  const roundStyle = packStrokeStyle(1, 1, 4.0);
  const squareBevelStyle = packStrokeStyle(2, 2, 6.0);
  const gradStrokeFlags = (dashCount & 0xff) << 8; // linear (bit1=0), dashCount in bits 8..16
  const shapes: number[] = [
    // Layer 0 shapes (0..4): matte source white ellipse
    NvLottieFormatPolicy.lottieShapeGroupStart, NONE, NONE, NONE, NONE, NONE, NONE, NONE, 2, 0, 0, 0,
    NvLottieFormatPolicy.lottieShapeEllipse, tZero2, tElSize, NONE, NONE, NONE, NONE, NONE, 0, 0, 1, 0,
    NvLottieFormatPolicy.lottieShapeFill, tWhite, NONE, NONE, NONE, NONE, NONE, NONE, 0, 0, 1, 0,
    NvLottieFormatPolicy.lottieShapeGroupEnd, NONE, NONE, NONE, NONE, NONE, NONE, NONE, 0, 0, 0, 0,

    // Layer 1 shapes (4..8): matted rounded rect with radial gradient fill (grad 0)
    NvLottieFormatPolicy.lottieShapeGroupStart, NONE, NONE, NONE, NONE, NONE, NONE, NONE, 2, 0, 0, 0,
    NvLottieFormatPolicy.lottieShapeRect, tZero2, tRectSize, tRadius8, NONE, NONE, NONE, NONE, 0, 0, 1, 0,
    NvLottieFormatPolicy.lottieShapeGradientFill, tGradStart, tGradEnd, NONE, tHlLen, tHlAngle, NONE, NONE, 0, NvLottieFormatPolicy.lottieGradientRadial, 1, 0,
    NvLottieFormatPolicy.lottieShapeGroupEnd, NONE, NONE, NONE, NONE, NONE, NONE, NONE, 0, 0, 0, 0,

    // Layer 2 shapes (8..14): rect with slot fill + slot dashed stroke + linear gradient stroke
    NvLottieFormatPolicy.lottieShapeGroupStart, NONE, NONE, NONE, NONE, NONE, NONE, NONE, 4, 0, 0, 0,
    NvLottieFormatPolicy.lottieShapeRect, tZero2, tSmallRect, NONE, NONE, NONE, NONE, NONE, 0, 0, 1, 0,
    NvLottieFormatPolicy.lottieShapeFill, tInlineFillColor, tSlotOpac, NONE, NONE, NONE, NONE, NONE, 0, 0, 1, 0,
    NvLottieFormatPolicy.lottieShapeStroke, tInlineFillColor, NONE, tSlotWidth, tDashOff, NONE, NONE, NONE, 0, dashCount, roundStyle, 0,
    NvLottieFormatPolicy.lottieShapeGradientStroke, tLinStart, tLinEnd, NONE, tLinWidth, tDashOff, NONE, NONE, 1, 0, squareBevelStyle, gradStrokeFlags,
    NvLottieFormatPolicy.lottieShapeGroupEnd, NONE, NONE, NONE, NONE, NONE, NONE, NONE, 0, 0, 0, 0,

    // Layer 3 uses solid, but keep tAnimPos referenced via layer 4 if needed
    NvLottieFormatPolicy.lottieShapeGroupStart, NONE, NONE, NONE, NONE, NONE, NONE, NONE, 2, 0, 0, 0,
    NvLottieFormatPolicy.lottieShapeRect, tAnimPos, tSmallRect, NONE, NONE, NONE, NONE, NONE, 0, 0, 1, 0,
    NvLottieFormatPolicy.lottieShapeFill, tWhite, NONE, NONE, NONE, NONE, NONE, NONE, 0, 0, 1, 0,
    NvLottieFormatPolicy.lottieShapeGroupEnd, NONE, NONE, NONE, NONE, NONE, NONE, NONE, 0, 0, 0, 0,
  ];

  // Layers (stride 18 words)
  const solidRgba = (0xff << 24) | (0x3b << 16) | (0x29 << 8) | 0x1e;
  const layers: number[] = [
    // Layer 0: matte source (td=1)
    NvLottieFormatPolicy.lottieLayerShape, NONE, f32ToBits(0.0), f32ToBits(60.0), f32ToBits(0.0),
    NONE, tCenter, NONE, NONE, NONE,
    0, 4, 0, 0, f32ToBits(1.0), NvLottieFormatPolicy.lottieLayerFlagMatteSource,
    NvLottieFormatPolicy.lottieMatteNone, NONE,

    // Layer 1: matted radial gradient layer
    NvLottieFormatPolicy.lottieLayerShape, NONE, f32ToBits(0.0), f32ToBits(mattedOut), f32ToBits(0.0),
    NONE, tCenter, NONE, NONE, NONE,
    4, 4, 0, 0, f32ToBits(1.0), 0,
    matteMode, matteMode === NvLottieFormatPolicy.lottieMatteNone ? NONE : 0,

    // Layer 2: slot-bound fill + dashed stroke + gradient stroke at x=30, y=60
    NvLottieFormatPolicy.lottieLayerShape, NONE, f32ToBits(0.0), f32ToBits(60.0), f32ToBits(0.0),
    NONE, tLeftCenter, NONE, NONE, NONE,
    8, 6, 0, 0, f32ToBits(1.0), 0,
    NvLottieFormatPolicy.lottieMatteNone, NONE,

    // Layer 3: animated rect (for motion delta check)
    NvLottieFormatPolicy.lottieLayerShape, NONE, f32ToBits(0.0), f32ToBits(60.0), f32ToBits(0.0),
    NONE, NONE, NONE, NONE, NONE,
    14, 4, 0, 0, f32ToBits(1.0), 0,
    NvLottieFormatPolicy.lottieMatteNone, NONE,

    // Layer 4: solid background
    NvLottieFormatPolicy.lottieLayerSolid, NONE, f32ToBits(0.0), f32ToBits(60.0), f32ToBits(0.0),
    NONE, NONE, NONE, NONE, NONE,
    0, solidRgba >>> 0, f32ToBits(120.0), f32ToBits(120.0), f32ToBits(1.0), 0,
    NvLottieFormatPolicy.lottieMatteNone, NONE,
  ];

  const comps: number[] = [0, 5];

  const header: number[] = [
    NvLottieFormatPolicy.lottieAssetMagic,
    NvLottieFormatPolicy.lottieAssetVersion,
    0x1234_5678,
    0x9abc_def0,
    f32ToBits(120.0),
    f32ToBits(120.0),
    f32ToBits(60.0),
    f32ToBits(0.0),
    f32ToBits(60.0),
    layers.length / NvLottieFormatPolicy.lottieLayerWords,
    shapes.length / NvLottieFormatPolicy.lottieShapeWords,
    tracks.length / NvLottieFormatPolicy.lottieTrackWords,
    keyframes.length / NvLottieFormatPolicy.lottieKeyframeWords,
    0, // path_kf_count
    floats.length,
    1, // comp_count
    markerSpecs.length,
    slotSpecs.length,
    gradients.length / NvLottieFormatPolicy.lottieGradientWords,
    dashCount,
  ];

  return new Uint32Array([
    ...header,
    ...comps,
    ...layers,
    ...shapes,
    ...tracks,
    ...keyframes,
    ...markers,
    ...slots,
    ...gradients,
    ...dashes,
    ...floats,
  ]);
}

interface MockCanvasRecord {
  readonly calls: Array<{ op: string; args: unknown[] }>;
  readonly gradients: Array<{ kind: 'linear' | 'radial'; args: number[]; stops: Array<[number, string]> }>;
  readonly dashes: number[][];
  readonly dashOffsets: number[];
  readonly composites: string[];
  readonly caps: string[];
  readonly joins: string[];
  readonly ctx: CanvasRenderingContext2D;
  readonly canvas: MatteCanvasLike;
}

function createMockCanvas(w = 120, h = 120): MockCanvasRecord {
  const calls: Array<{ op: string; args: unknown[] }> = [];
  const gradients: MockCanvasRecord['gradients'] = [];
  const dashes: number[][] = [];
  const dashOffsets: number[] = [];
  const composites: string[] = [];
  const caps: string[] = [];
  const joins: string[] = [];

  let _composite = 'source-over';
  let _cap = 'butt';
  let _join = 'miter';
  let _dashOffset = 0;

  const ctx = {
    fillStyle: '' as string | CanvasGradient,
    strokeStyle: '' as string | CanvasGradient,
    lineWidth: 1,
    miterLimit: 10,
    get globalCompositeOperation() {
      return _composite;
    },
    set globalCompositeOperation(v: string) {
      _composite = v;
      composites.push(v);
    },
    get lineCap() {
      return _cap;
    },
    set lineCap(v: string) {
      _cap = v;
      caps.push(v);
    },
    get lineJoin() {
      return _join;
    },
    set lineJoin(v: string) {
      _join = v;
      joins.push(v);
    },
    get lineDashOffset() {
      return _dashOffset;
    },
    set lineDashOffset(v: number) {
      _dashOffset = v;
      dashOffsets.push(v);
    },
    save: () => calls.push({ op: 'save', args: [] }),
    restore: () => calls.push({ op: 'restore', args: [] }),
    setTransform: (...args: number[]) => calls.push({ op: 'setTransform', args }),
    clearRect: (...args: number[]) => calls.push({ op: 'clearRect', args }),
    beginPath: () => calls.push({ op: 'beginPath', args: [] }),
    moveTo: (x: number, y: number) => calls.push({ op: 'moveTo', args: [x, y] }),
    lineTo: (x: number, y: number) => calls.push({ op: 'lineTo', args: [x, y] }),
    bezierCurveTo: (...args: number[]) => calls.push({ op: 'bezierCurveTo', args }),
    closePath: () => calls.push({ op: 'closePath', args: [] }),
    fill: (rule?: string) => calls.push({ op: 'fill', args: [rule ?? 'nonzero'] }),
    stroke: () => calls.push({ op: 'stroke', args: [] }),
    setLineDash: (arr: number[]) => {
      dashes.push([...arr]);
      calls.push({ op: 'setLineDash', args: [[...arr]] });
    },
    drawImage: (...args: unknown[]) => calls.push({ op: 'drawImage', args }),
    createLinearGradient: (x0: number, y0: number, x1: number, y1: number) => {
      const rec = { kind: 'linear' as const, args: [x0, y0, x1, y1], stops: [] as Array<[number, string]> };
      gradients.push(rec);
      return {
        addColorStop(offset: number, color: string) {
          rec.stops.push([offset, color]);
        },
      };
    },
    createRadialGradient: (x0: number, y0: number, r0: number, x1: number, y1: number, r1: number) => {
      const rec = {
        kind: 'radial' as const,
        args: [x0, y0, r0, x1, y1, r1],
        stops: [] as Array<[number, string]>,
      };
      gradients.push(rec);
      return {
        addColorStop(offset: number, color: string) {
          rec.stops.push([offset, color]);
        },
      };
    },
  } as unknown as CanvasRenderingContext2D;

  const canvas = {
    width: w,
    height: h,
    clientWidth: w,
    clientHeight: h,
    parentElement: null,
    getContext: () => ctx,
  } as unknown as MatteCanvasLike;

  return { calls, gradients, dashes, dashOffsets, composites, caps, joins, ctx, canvas };
}

test('LottieHeader parses valid NVLT v2 words, markers, and rejects v1/corrupted slabs', () => {
  const words = buildV2LottieWords();
  const h = new LottieHeader();
  assert.equal(h.parse(words), true);
  assert.equal(h.width, 120);
  assert.equal(h.height, 120);
  assert.equal(h.fps, 60);
  assert.equal(h.inFrame, 0);
  assert.equal(h.outFrame, 60);
  assert.equal(h.markerCount, 2);
  assert.equal(h.slotCount, 3);
  assert.equal(h.gradientCount, 2);
  assert.equal(h.dashCount, 2);

  // XXH64 reference vector for empty string: 0xEF46_DB37_51D8_E999
  const [emptyLo, emptyHi] = key64LoHi('');
  assert.equal(emptyLo, 0x51d8_e999);
  assert.equal(emptyHi, 0xef46_db37);

  // O(log M) marker lookup
  const mIdle = findMarkerByName(words, h, 'idle');
  assert.ok(mIdle !== null);
  assert.equal(mIdle.time, 0);
  assert.equal(mIdle.duration, 20);
  assert.equal(mIdle.endFrame, 20);

  const [actLo, actHi] = key64LoHi('action');
  const mAction = findMarker(words, h, actLo, actHi);
  assert.ok(mAction !== null);
  assert.equal(mAction.time, 20);
  assert.equal(mAction.endFrame, 60);
  assert.equal(findMarkerByName(words, h, 'missing'), null);

  // Zero-copy bytes decode
  const bytes = new Uint8Array(words.buffer, words.byteOffset, words.byteLength);
  const decoded = LottieHeader.decodeWords(bytes);
  assert.ok(decoded !== null);
  assert.equal(decoded.length, words.length);

  // Reject v1 version word
  const badVer = new Uint32Array(words);
  badVer[1] = 1;
  assert.equal(new LottieHeader().parse(badVer), false);

  // Reject bad magic & truncated slabs
  const badMagic = new Uint32Array(words);
  badMagic[0] = 0xdead_beef;
  assert.equal(new LottieHeader().parse(badMagic), false);
  assert.equal(LottieHeader.decodeWords(new Uint8Array(12)), null);
  assert.equal(new LottieHeader().parse(words.subarray(0, words.length - 1)), false);
});

test('NVLS v1 LottieSlotOverridesView and buildSlotOverrides validate, sort, and look up O(log N)', () => {
  const words = buildSlotOverrides({
    'style.outline.width': 10.0,
    'color.primary': '#ff402080',
    'offset.vec2': [12.5, -4.0],
    'custom.vec4': { kind: 'vec4', value: [1, 2, 3, 4] },
  });
  const view = new LottieSlotOverridesView();
  assert.equal(view.parse(words), true);
  assert.equal(view.count, 4);

  const col = view.getByName('color.primary');
  assert.ok(col !== null);
  assert.equal(col.kind, NvLottieFormatPolicy.lottieSlotColor);
  assert.ok(Math.abs(col.values[0] - 1.0) < 1e-3);
  assert.ok(Math.abs(col.values[1] - 0x40 / 255) < 1e-3);
  assert.ok(Math.abs(col.values[2] - 0x20 / 255) < 1e-3);
  assert.ok(Math.abs(col.values[3] - 0x80 / 255) < 1e-3);

  const wSlot = view.getByName('style.outline.width');
  assert.ok(wSlot !== null);
  assert.equal(wSlot.kind, NvLottieFormatPolicy.lottieSlotScalar);
  assert.equal(wSlot.values[0], 10.0);

  const v2 = view.getByName('offset.vec2');
  assert.ok(v2 !== null);
  assert.equal(v2.kind, NvLottieFormatPolicy.lottieSlotVec2);
  assert.deepEqual(v2.values.slice(0, 2), [12.5, -4.0]);

  assert.equal(view.getByName('does.not.exist'), null);

  // Color parser formats
  assert.deepEqual(parseLottieColor('#0f8'), { r: 0, g: 255, b: 136, a: 255 });
  assert.deepEqual(parseLottieColor('rgba(10, 20, 30, 0.5)'), { r: 10, g: 20, b: 30, a: 128 });
  assert.deepEqual(parseLottieColor([1, 0.5, 0]), { r: 255, g: 128, b: 0, a: 255 });

  // Reject unsorted NVLS entries
  const badOrder = new Uint32Array(words);
  const hdr = NvLottieFormatPolicy.lottieSlotsHeaderWords;
  const stride = NvLottieFormatPolicy.lottieSlotsEntryWords;
  for (let i = 0; i < stride; i++) {
    const tmp = badOrder[hdr + i];
    badOrder[hdr + i] = badOrder[hdr + stride + i];
    badOrder[hdr + stride + i] = tmp;
  }
  assert.equal(new LottieSlotOverridesView().parse(badOrder), false);

  // Reject bad magic
  const badMagic = new Uint32Array(words);
  badMagic[0] = 0x1111_2222;
  assert.equal(new LottieSlotOverridesView().parse(badMagic), false);
});

test('LottieEvaluator resolves slots, primaryColor fallback, slot defaultTrack, dashes, gradients, mattes, and RTL', () => {
  const words = buildV2LottieWords({ separateSlotDefaultTrack: true });
  const h = new LottieHeader();
  assert.equal(h.parse(words), true);

  const slotsWords = buildSlotOverrides({
    'color.primary': { r: 255, g: 64, b: 32, a: 128 },
    'style.solid': 50.0,
    'style.outline.width': 10.0,
  });
  const slots = new LottieSlotOverridesView();
  assert.equal(slots.parse(slotsWords), true);

  const ev = new LottieEvaluator();
  ev.evaluateFrame(words, h, 30.0, {
    slots,
    primaryColor: { r: 0, g: 255, b: 0, a: 255 }, // explicit slot wins
    mirrorX: true,
  });

  // Expect matte markers present
  const kinds = Array.from(ev.cmdKind.subarray(0, ev.cmdCount));
  assert.ok(kinds.includes(LottieDrawOp.matteBegin));
  assert.ok(kinds.includes(LottieDrawOp.matteMask));
  assert.ok(kinds.includes(LottieDrawOp.matteEnd));
  const maskIdx = kinds.indexOf(LottieDrawOp.matteMask);
  assert.equal(ev.cmdEvenOdd[maskIdx], 0, 'Alpha matte should have inverted=0');

  // Verify slot-overridden fill color (explicit slot wins over primaryColor) & alpha multiplication:
  // style.solid = 50% (0.5) * color.alpha (128/255) * 255 ≈ 64
  let foundSlotFill = -1;
  for (let i = 0; i < ev.cmdCount; i++) {
    if (ev.cmdKind[i] === LottieDrawOp.solidFill) {
      const c = ev.cmdArgb[i];
      if (((c >>> 16) & 0xff) === 255 && ((c >>> 8) & 0xff) === 64) {
        foundSlotFill = i;
        break;
      }
    }
  }
  assert.ok(foundSlotFill >= 0, 'expected slot-overridden fill');
  const fillAlpha = (ev.cmdArgb[foundSlotFill] >>> 24) & 0xff;
  assert.ok(Math.abs(fillAlpha - 64) <= 2, `expected alpha ~64, got ${fillAlpha}`);

  // RTL mirroring flips layer 2 center from x=30 to x=90
  let sumX = 0;
  let cntX = 0;
  for (let k = ev.cmdStart[foundSlotFill]; k < ev.cmdEnd[foundSlotFill]; k++) {
    const pk = ev.pathCmds.kinds[k];
    if (pk === 0 || pk === 1) {
      sumX += ev.pathCmds.coords[k * 6];
      cntX++;
    }
  }
  assert.ok(Math.abs(sumX / cntX - 90.0) < 1e-2, `expected mirrored center x=90, got ${sumX / cntX}`);

  // Dashed stroke: width overridden to 10, dashes=[8, 4], animated offset at frame 30 = 6.0
  let strokeIdx = -1;
  for (let i = 0; i < ev.cmdCount; i++) {
    if (ev.cmdKind[i] === LottieDrawOp.solidStroke) {
      strokeIdx = i;
      break;
    }
  }
  assert.ok(strokeIdx >= 0, 'expected dashed stroke');
  assert.ok(Math.abs(ev.cmdStrokeWidth[strokeIdx] - 10.0) < 1e-3);
  assert.deepEqual(
    Array.from(ev.dashFloats.subarray(ev.cmdDashStart[strokeIdx], ev.cmdDashEnd[strokeIdx])),
    [8.0, 4.0],
  );
  assert.ok(Math.abs(ev.cmdDashOffset[strokeIdx] - 6.0) < 1e-3);

  // Radial gradient fill at frame 30 with focal point & RTL mirroring:
  // local s=[0,0], e=[50,0], h=50%, a=90deg -> local f=[0,25] -> layer pos [60,60] -> mirrorX(120-x):
  // start=[60,60], end=[10,60], focal=[60,85]
  let radIdx = -1;
  for (let i = 0; i < ev.cmdCount; i++) {
    if (ev.cmdKind[i] === LottieDrawOp.gradFill) {
      radIdx = i;
      break;
    }
  }
  assert.ok(radIdx >= 0, 'expected radial gradient fill');
  assert.equal(ev.cmdGradKind[radIdx], NvLottieFormatPolicy.lottieGradientRadial);
  const go = radIdx * 6;
  assert.ok(Math.abs(ev.cmdGradGeom[go] - 60.0) < 1e-3);
  assert.ok(Math.abs(ev.cmdGradGeom[go + 1] - 60.0) < 1e-3);
  assert.ok(Math.abs(ev.cmdGradGeom[go + 2] - 10.0) < 1e-3);
  assert.ok(Math.abs(ev.cmdGradGeom[go + 4] - 60.0) < 1e-3);
  assert.ok(Math.abs(ev.cmdGradGeom[go + 5] - 85.0) < 1e-3);

  const s0 = ev.cmdStopStart[radIdx];
  const s1 = ev.cmdStopEnd[radIdx];
  assert.equal(s1 - s0, 2);
  // Midpoint stop 0: red->green => ~(128, 128, 0, 255); stop 1 alpha: 0.5->1.0 => ~191
  const c0 = ev.gradStopArgb[s0];
  const c1 = ev.gradStopArgb[s0 + 1];
  assert.ok(Math.abs(((c0 >>> 16) & 0xff) - 128) <= 2);
  assert.ok(Math.abs(((c0 >>> 8) & 0xff) - 128) <= 2);
  assert.ok(Math.abs(((c1 >>> 24) & 0xff) - 191) <= 2);

  // Linear gradient stroke present with dashes
  let gsIdx = -1;
  for (let i = 0; i < ev.cmdCount; i++) {
    if (ev.cmdKind[i] === LottieDrawOp.gradStroke) {
      gsIdx = i;
      break;
    }
  }
  assert.ok(gsIdx >= 0, 'expected linear gradient stroke');
  assert.equal(ev.cmdGradKind[gsIdx], NvLottieFormatPolicy.lottieGradientLinear);
  assert.equal(ev.cmdCap[gsIdx], 2);
  assert.equal(ev.cmdJoin[gsIdx], 2);

  // Fallback chain: without `slots`, `primaryColor` wins for `"color.primary"`
  ev.evaluateFrame(words, h, 0.0, { primaryColor: { r: 200, g: 100, b: 50, a: 255 } });
  let foundTint = false;
  for (let i = 0; i < ev.cmdCount; i++) {
    if (ev.cmdKind[i] === LottieDrawOp.solidStroke && ev.cmdArgb[i] === 0xffc8_6432) {
      foundTint = true;
    }
  }
  assert.equal(foundTint, true, 'expected primaryColor fallback on color.primary');

  // Fallback chain: without `slots` or `primaryColor`, asset slot `defaultTrack` ([0.1, 0.2, 0.9]) wins over inline ([0.9, 0.9, 0.1])
  ev.evaluateFrame(words, h, 0.0);
  let foundDefault = false;
  for (let i = 0; i < ev.cmdCount; i++) {
    if (ev.cmdKind[i] === LottieDrawOp.solidStroke) {
      const c = ev.cmdArgb[i];
      const r = (c >>> 16) & 0xff;
      const b = c & 0xff;
      if (Math.abs(r - 26) <= 1 && Math.abs(b - 230) <= 1) foundDefault = true;
    }
  }
  assert.equal(foundDefault, true, 'expected asset slot defaultTrack to override inline track');

  // Odd dash pattern `[6]` duplicates to even `[6, 6]`
  const oddWords = buildV2LottieWords({ oddDash: true });
  const oddH = new LottieHeader();
  assert.equal(oddH.parse(oddWords), true);
  ev.evaluateFrame(oddWords, oddH, 0.0);
  let oddStroke = -1;
  for (let i = 0; i < ev.cmdCount; i++) {
    if (ev.cmdKind[i] === LottieDrawOp.solidStroke) {
      oddStroke = i;
      break;
    }
  }
  assert.ok(oddStroke >= 0);
  assert.deepEqual(
    Array.from(ev.dashFloats.subarray(ev.cmdDashStart[oddStroke], ev.cmdDashEnd[oddStroke])),
    [6.0, 6.0],
  );
});

test('Canvas2D renders gradients, dashes, alpha & inverted-alpha mattes with cached zero-alloc matte pool', () => {
  // 1. Alpha matte (destination-in) + zero-alloc canvas reuse across frames
  const alphaWords = buildV2LottieWords({ matteMode: NvLottieFormatPolicy.lottieMatteAlpha });
  const h = new LottieHeader();
  assert.equal(h.parse(alphaWords), true);
  const ev = new LottieEvaluator();

  const main = createMockCanvas(240, 240);
  const scratchCanvases: MockCanvasRecord[] = [];
  const pool = new LottieMattePool((w, h2) => {
    const rec = createMockCanvas(w, h2);
    scratchCanvases.push(rec);
    return rec.canvas;
  });

  for (let f = 0; f < 5; f++) {
    ev.evaluateFrame(alphaWords, h, f * 10);
    renderLottieToCanvas2D(main.ctx, ev, h, 120, 120, 2, NvLottieFit.CONTAIN, pool);
  }
  // Exactly 1 pair (content + mask = 2 canvases) allocated across all 5 frames!
  assert.equal(pool.allocatedPairs, 1);
  assert.equal(scratchCanvases.length, 2);

  // Content scratch canvas received radial gradient fill + destination-in compositing with mask
  const contentScratch = scratchCanvases[0];
  const maskScratch = scratchCanvases[1];
  assert.ok(contentScratch.gradients.some((g) => g.kind === 'radial'));
  assert.ok(contentScratch.composites.includes('destination-in'));
  assert.ok(contentScratch.calls.some((c) => c.op === 'drawImage' && c.args[0] === maskScratch.canvas));
  // Main canvas received linear gradient stroke, dashes, caps/joins, and composited matte output
  assert.ok(main.gradients.some((g) => g.kind === 'linear'));
  assert.ok(main.dashes.some((d) => d.length === 2 && d[0] === 8 && d[1] === 4));
  assert.ok(main.caps.includes('round'));
  assert.ok(main.caps.includes('square'));
  assert.ok(main.joins.includes('round'));
  assert.ok(main.joins.includes('bevel'));
  assert.ok(main.calls.some((c) => c.op === 'drawImage' && c.args[0] === contentScratch.canvas));

  // 2. Inverted alpha matte uses destination-out
  const invWords = buildV2LottieWords({ matteMode: NvLottieFormatPolicy.lottieMatteAlphaInverted });
  const invH = new LottieHeader();
  assert.equal(invH.parse(invWords), true);
  const invScratch: MockCanvasRecord[] = [];
  const invPool = new LottieMattePool((w, h2) => {
    const rec = createMockCanvas(w, h2);
    invScratch.push(rec);
    return rec.canvas;
  });
  ev.evaluateFrame(invWords, invH, 15);
  renderLottieToCanvas2D(main.ctx, ev, invH, 120, 120, 1, NvLottieFit.CONTAIN, invPool);
  assert.ok(invScratch[0].composites.includes('destination-out'));

  // 3. Matted layer outside [ip, op] emits zero matte commands
  const emptyMatteWords = buildV2LottieWords({ mattedLayerOutFrame: 10.0 });
  const emH = new LottieHeader();
  assert.equal(emH.parse(emptyMatteWords), true);
  ev.evaluateFrame(emptyMatteWords, emH, 30.0);
  const emKinds = Array.from(ev.cmdKind.subarray(0, ev.cmdCount));
  assert.equal(emKinds.includes(LottieDrawOp.matteBegin), false);

  // 4. Headless fallback when no mattePool / DOM canvas is available skips mask draw cleanly
  const headlessMain = createMockCanvas(120, 120);
  const headlessPool = new LottieMattePool(() => null);
  ev.evaluateFrame(alphaWords, h, 15);
  renderLottieToCanvas2D(headlessMain.ctx, ev, h, 120, 120, 1, NvLottieFit.CONTAIN, headlessPool);
  assert.equal(headlessPool.allocatedPairs, 0);
  assert.ok(headlessMain.gradients.some((g) => g.kind === 'radial'));
});

test('LottiePlayback enforces 0 Hz idle, Once, playSeq, reverse, Loop, PingPong, scrub, reduced motion, and marker segments', () => {
  const words = buildV2LottieWords();
  const h = new LottieHeader();
  assert.equal(h.parse(words), true);

  // 1. Once mode forward + completion + 0 Hz idle + playSeq restart
  const pb = new LottiePlayback();
  const onceCfg = sanitizeLottieConfig({
    playing: true,
    loopMode: NvLottieLoopMode.ONCE,
    speed: 1.0,
  });
  assert.equal(pb.wantsTick(onceCfg, h), true);

  let completedCount = 0;
  for (let i = 0; i < 65; i++) {
    pb.step(onceCfg, h, 1.0 / 60.0);
    if (pb.justCompleted) completedCount++;
  }
  assert.equal(completedCount, 1);
  assert.equal(pb.frame, 60);
  assert.equal(pb.active, false);
  assert.equal(pb.wantsTick(onceCfg, h), false);

  onceCfg.playSeq = 1;
  assert.equal(pb.wantsTick(onceCfg, h), true);
  pb.step(onceCfg, h, 1.0 / 60.0);
  assert.equal(pb.active, true);
  assert.ok(pb.frame > 0 && pb.frame < 5);

  // 2. Named marker segment selection (`"action"` => [20, 60])
  const markerPb = new LottiePlayback();
  const markerCfg = sanitizeLottieConfig({
    playing: true,
    loopMode: NvLottieLoopMode.ONCE,
    marker: 'action',
  });
  markerPb.step(markerCfg, h, 0.0, false, words);
  assert.equal(markerPb.frame, 20);
  for (let i = 0; i < 45; i++) {
    markerPb.step(markerCfg, h, 1.0 / 60.0, false, words);
  }
  assert.equal(markerPb.frame, 60);
  assert.equal(markerPb.wantsTick(markerCfg, h, false, words), false);

  // 3. Reverse Once
  const revPb = new LottiePlayback();
  const revCfg = sanitizeLottieConfig({
    playing: true,
    loopMode: NvLottieLoopMode.ONCE,
    speed: -2.0,
  });
  revPb.step(revCfg, h, 0.0);
  assert.equal(revPb.frame, 60);
  let revDone = false;
  for (let i = 0; i < 40; i++) {
    revPb.step(revCfg, h, 1.0 / 60.0);
    if (revPb.justCompleted) revDone = true;
  }
  assert.equal(revDone, true);
  assert.equal(revPb.frame, 0);
  assert.equal(revPb.wantsTick(revCfg, h), false);

  // 4. Loop + PingPong + scrub + paused + reduced motion
  const loopPb = new LottiePlayback();
  const loopCfg = sanitizeLottieConfig({
    playing: true,
    loopMode: NvLottieLoopMode.LOOP,
    startFrame: 10,
    endFrame: 30,
  });
  loopPb.step(loopCfg, h, 0.0);
  assert.equal(loopPb.frame, 10);
  for (let i = 0; i < 25; i++) loopPb.step(loopCfg, h, 1.0 / 60.0);
  assert.ok(loopPb.frame >= 10 && loopPb.frame <= 30);
  assert.equal(loopPb.wantsTick(loopCfg, h), true);

  const ppPb = new LottiePlayback();
  const ppCfg = sanitizeLottieConfig({
    playing: true,
    loopMode: NvLottieLoopMode.PING_PONG,
    startFrame: 0,
    endFrame: 10,
  });
  ppPb.step(ppCfg, h, 0.0);
  for (let i = 0; i < 12; i++) ppPb.step(ppCfg, h, 1.0 / 60.0);
  assert.ok(ppPb.frame < 10 && ppPb.frame > 0);
  assert.equal(ppPb.wantsTick(ppCfg, h), true);

  const scrubCfg = sanitizeLottieConfig({ playing: true, progress: 0.5 });
  assert.equal(pb.wantsTick(scrubCfg, h), false);
  pb.step(scrubCfg, h, 1.0 / 60.0);
  assert.equal(pb.frame, 30);

  assert.equal(pb.wantsTick(sanitizeLottieConfig({ playing: false }), h), false);
  assert.equal(pb.wantsTick(sanitizeLottieConfig({ playing: true, speed: 0.0 }), h), false);

  const rmCfg = sanitizeLottieConfig({
    playing: true,
    flags: NvLottiePolicy.lottieFlagReducedMotion,
    reducedMotionFrame: 42,
  });
  assert.equal(pb.wantsTick(rmCfg, h), false);
  pb.step(rmCfg, h, 1.0 / 60.0);
  assert.equal(pb.frame, 42);

  const normalCfg = defaultLottieConfig();
  normalCfg.reducedMotionFrame = 15;
  assert.equal(pb.wantsTick(normalCfg, h, true), false);
  pb.step(normalCfg, h, 1.0 / 60.0, true);
  assert.equal(pb.frame, 15);
});

test('NvLottieCanvasPlayer exposes tint, slots, mirrorDirectional/rtl, marker, and idles at 0 Hz', () => {
  const words = buildV2LottieWords();
  const main = createMockCanvas(120, 120);

  let completedFrame = -1;
  const player = new NvLottieCanvasPlayer(main.canvas as unknown as HTMLCanvasElement, {
    config: {
      playing: false,
      loopMode: NvLottieLoopMode.ONCE,
      tint: '#ff0088',
      mirrorDirectional: true,
      rtl: true,
      marker: 'action',
    },
    onComplete: (f) => {
      completedFrame = f;
    },
    respectReducedMotion: false,
    createMatteCanvas: (w, h) => createMockCanvas(w, h).canvas,
  });
  assert.equal(player.setAsset(words), true);
  assert.equal(player.hasAsset, true);
  assert.equal(player.isScheduled, false);
  assert.equal(player.playback.frame, 20); // action marker starts at 20

  // Seek within marker [20, 60] -> progress 0.5 => frame 40
  player.seek(0.5);
  assert.equal(player.playback.frame, 40);
  assert.equal(completedFrame, -1);

  // Switch marker to idle [0, 20] -> progress 0.5 => frame 10
  assert.equal(player.setMarker('idle'), true);
  assert.equal(player.playback.frame, 10);
  assert.equal(player.setMarker('nonexistent'), false);

  // Override slots via object map
  player.setSlots({ 'style.outline.width': 12 });
  let strokeWidth = 0;
  for (let i = 0; i < player.evaluator.cmdCount; i++) {
    if (player.evaluator.cmdKind[i] === LottieDrawOp.solidStroke) {
      strokeWidth = player.evaluator.cmdStrokeWidth[i];
      break;
    }
  }
  assert.ok(Math.abs(strokeWidth - 12.0) < 1e-3);

  player.dispose();
});

test('NvLottieElement attributes, createNvLottie, and applyNvLottieProps wire v2 properties cleanly', () => {
  // Attribute handling on NvLottieElement
  const el = new NvLottieElement();
  el.attributeChangedCallback('tint', null, '#112233');
  el.attributeChangedCallback('mirror-directional', null, 'true');
  el.attributeChangedCallback('inherit-text-color', null, 'true');
  el.attributeChangedCallback('rtl', null, '1');
  el.attributeChangedCallback('marker', null, 'action');
  assert.equal(el.tint, '#112233');
  assert.equal(el.mirrorDirectional, true);
  assert.equal(el.inheritTextColor, true);
  assert.equal(el.rtl, true);
  assert.equal(el.marker, 'action');

  const listeners = new Map<string, Set<EventListener>>();
  const fakeEl = {
    asset: null,
    json: null,
    client: null,
    playing: true,
    loopMode: NvLottieLoopMode.LOOP,
    fit: NvLottieFit.CONTAIN,
    speed: 1,
    progress: -1,
    startFrame: -1,
    endFrame: -1,
    reducedMotionFrame: -1,
    playSeq: 0,
    reducedMotion: false,
    tint: null,
    slots: null,
    mirrorDirectional: false,
    rtl: false,
    marker: null,
    addEventListener(type: string, fn: EventListener) {
      let set = listeners.get(type);
      if (!set) {
        set = new Set();
        listeners.set(type, set);
      }
      set.add(fn);
    },
    removeEventListener(type: string, fn: EventListener) {
      listeners.get(type)?.delete(fn);
    },
  } as unknown as NvLottieElement;

  let receivedFrame = -1;
  const slotMap = { 'color.primary': '#00cc88' };
  const cleanup = applyNvLottieProps(fakeEl, {
    playing: false,
    loopMode: 'once',
    fit: 'cover',
    speed: 1.5,
    tint: '#ffaa00',
    slots: slotMap,
    mirrorDirectional: true,
    rtl: true,
    marker: 'idle',
    onComplete: (ev) => {
      receivedFrame = ev.detail.frame;
    },
  });
  assert.equal(fakeEl.playing, false);
  assert.equal(fakeEl.speed, 1.5);
  assert.equal(fakeEl.tint, '#ffaa00');
  assert.equal(fakeEl.slots, slotMap);
  assert.equal(fakeEl.mirrorDirectional, true);
  assert.equal(fakeEl.rtl, true);
  assert.equal(fakeEl.marker, 'idle');

  for (const fn of listeners.get('complete') ?? []) {
    fn({ detail: { frame: 60 } } as unknown as Event);
  }
  assert.equal(receivedFrame, 60);
  cleanup();
  assert.equal(listeners.get('complete')?.size ?? 0, 0);

  let renderedTag = '';
  const mockReact: ReactLike<{ tag: string; props: Record<string, unknown> | null }> = {
    createElement(tag, props) {
      renderedTag = tag;
      return { tag, props };
    },
    useEffect(fn) {
      fn();
    },
    useRef<T>(initial: T) {
      return { current: initial };
    },
  };
  const NvLottieComp = createNvLottie(mockReact);
  const out = NvLottieComp({
    playing: true,
    loopMode: 'once',
    tint: '#00ff88',
    marker: 'action',
    mirrorDirectional: true,
    rtl: true,
    className: 'badge',
  });
  assert.equal(renderedTag, 'nv-lottie');
  assert.equal(out.props?.className, 'badge');
});

test('LottieClient.fromWasm + WasmServiceRouter compile and inspect NVLT v2 Lottie JSON in wasm32', async (t) => {
  const here = dirname(fileURLToPath(import.meta.url));
  const wasmPath =
    process.env.NV_LOTTIE_WASM ||
    resolve(
      here,
      '../../../../../target/wasm32-unknown-unknown/debug/nativeview_lottie.wasm',
    );
  if (!existsSync(wasmPath)) {
    t.skip(
      `WASM module not built (${wasmPath}); run cargo xtask module build lottie --target wasm32-unknown-unknown`,
    );
    return;
  }

  const router = new _nv.WasmServiceRouter();
  const loaded = await loadLottieWasm(readFileSync(wasmPath), router);
  const direct = loaded.client;
  const routed = LottieClient.fromTransport(router);

  const sampleJson = JSON.stringify({
    v: '5.12.0',
    fr: 60,
    ip: 0,
    op: 60,
    w: 120,
    h: 120,
    markers: [{ cm: 'intro', tm: 0, dr: 30 }],
    slots: { 'color.primary': { p: { a: 0, k: [0.13, 0.77, 0.37, 1] } } },
    layers: [
      {
        ty: 4,
        ind: 1,
        ip: 0,
        op: 60,
        ks: {
          p: { a: 0, k: [60, 60] },
          a: { a: 0, k: [0, 0] },
          s: { a: 0, k: [100, 100] },
          r: { a: 0, k: 0 },
          o: { a: 0, k: 100 },
        },
        shapes: [
          {
            ty: 'gr',
            it: [
              { ty: 'el', p: { a: 0, k: [0, 0] }, s: { a: 0, k: [80, 80] } },
              { ty: 'fl', c: { sid: 'color.primary', a: 0, k: [0, 0, 0, 1] }, o: { a: 0, k: 100 } },
              {
                ty: 'tr',
                p: { a: 0, k: [0, 0] },
                a: { a: 0, k: [0, 0] },
                s: { a: 0, k: [100, 100] },
                r: { a: 0, k: 0 },
                o: { a: 0, k: 100 },
              },
            ],
          },
        ],
      },
    ],
  });

  try {
    for (const client of [direct, routed]) {
      const assetBytes = client.parseJson(sampleJson);
      assert.equal(client.validateAsset(assetBytes), true);
      const info = client.inspectAsset(assetBytes);
      assert.equal(info.width, 120);
      assert.equal(info.height, 120);
      assert.equal(info.fps, 60);
      assert.equal(info.layerCount, 1);

      const words = LottieHeader.decodeWords(assetBytes);
      assert.ok(words !== null);
      const header = new LottieHeader();
      assert.equal(header.parse(words), true);
      assert.equal(header.markerCount, 1);
      assert.ok(findMarkerByName(words, header, 'intro') !== null);
      const evaluator = new LottieEvaluator();
      evaluator.evaluateFrame(words, header, 0.0);
      assert.equal(evaluator.cmdCount, 1);
    }
  } finally {
    loaded.dispose();
  }
});

test('F3 regressions: P0-1 malformed GROUP_START, P1-6 NVLS kind, P1-7 radial focal clamp, P1-9 reducedMotionFrame, P1-10 degenerate linear gradient', () => {
  const NONE = NvLottieFormatPolicy.lottieNoneIndex;

  // P0-1: malformed GROUP_START childCount & missing GROUP_END never read out of bounds
  const buildBadGroup = (childCount: number, tailKind: number): Uint32Array => {
    const floats = [50, 50, 40, 40, 1, 0, 0].map(f32ToBits);
    return new Uint32Array([
      NvLottieFormatPolicy.lottieAssetMagic,
      NvLottieFormatPolicy.lottieAssetVersion,
      0xbad0_0001, 0,
      f32ToBits(100), f32ToBits(100), f32ToBits(60), f32ToBits(0), f32ToBits(60),
      1, 4, 3, 0, 0, floats.length, 1, 0, 0, 0, 0,
      0, 1,
      NvLottieFormatPolicy.lottieLayerShape, NONE, f32ToBits(0), f32ToBits(60), f32ToBits(0),
      NONE, NONE, NONE, NONE, NONE, 0, 4, 0, 0, f32ToBits(1), 0, 0, NONE,
      NvLottieFormatPolicy.lottieShapeGroupStart, NONE, NONE, NONE, NONE, NONE, NONE, NONE, childCount >>> 0, 0, 0, 0,
      NvLottieFormatPolicy.lottieShapeRect, 0, 1, NONE, NONE, NONE, NONE, NONE, 0, 0, 0, 0,
      NvLottieFormatPolicy.lottieShapeFill, 2, NONE, NONE, NONE, NONE, NONE, NONE, 0, 0, 1, 0,
      tailKind, NONE, NONE, NONE, NONE, NONE, NONE, NONE, 0, 0, 0, 0,
      2, 0, 0, NONE,
      2, 2, 0, NONE,
      3, 4, 0, NONE,
      ...floats,
    ]);
  };
  const ev = new LottieEvaluator();
  for (const bad of [
    buildBadGroup(99, NvLottieFormatPolicy.lottieShapeGroupEnd),
    buildBadGroup(0xffff_ffff, NvLottieFormatPolicy.lottieShapeGroupEnd),
    buildBadGroup(3, NvLottieFormatPolicy.lottieShapeGroupEnd),
    buildBadGroup(2, NvLottieFormatPolicy.lottieShapeRect),
  ]) {
    const bh = new LottieHeader();
    assert.equal(bh.parse(bad), true);
    ev.evaluateFrame(bad, bh, 0.0);
    assert.equal(ev.cmdCount, 0);
  }

  // P1-6: mismatched NVLS slot kind is ignored; vec4 supplies alpha on color slot
  const v2Words = buildV2LottieWords({ separateSlotDefaultTrack: true });
  const v2H = new LottieHeader();
  assert.equal(v2H.parse(v2Words), true);
  const badSlotWords = buildSlotOverrides({
    'color.primary': { kind: 'scalar', value: 0.5 },
    'style.outline.width': { kind: 'color', value: '#ff0000' },
  });
  const badSlots = new LottieSlotOverridesView();
  assert.equal(badSlots.parse(badSlotWords), true);
  ev.evaluateFrame(v2Words, v2H, 0.0, { slots: badSlots });
  let strokeCmd = -1;
  for (let i = 0; i < ev.cmdCount; i++) {
    if (ev.cmdKind[i] === LottieDrawOp.solidStroke) {
      strokeCmd = i;
      break;
    }
  }
  assert.ok(strokeCmd >= 0);
  assert.ok(Math.abs(ev.cmdStrokeWidth[strokeCmd] - 4.0) < 1e-3, 'mismatched color override ignored on scalar width');
  const strokeArgb = ev.cmdArgb[strokeCmd];
  assert.equal((strokeArgb >>> 24) & 0xff, 255);
  assert.ok(Math.abs(((strokeArgb >>> 16) & 0xff) - 26) <= 1, 'mismatched scalar override fell back to default color');

  const vec4SlotWords = buildSlotOverrides({
    'color.primary': { kind: 'vec4', value: [1.0, 0.0, 0.5, 0.5] },
  });
  const vec4Slots = new LottieSlotOverridesView();
  assert.equal(vec4Slots.parse(vec4SlotWords), true);
  ev.evaluateFrame(v2Words, v2H, 0.0, { slots: vec4Slots });
  const v4Argb = ev.cmdArgb[strokeCmd];
  assert.ok(Math.abs(((v4Argb >>> 24) & 0xff) - 128) <= 2);

  // P1-7: non-uniform scale clamps post-transform radial gradient focal inside 0.99 * radius
  const radFloats = [
    60, 60, // track 0: pos
    20, 200, // track 1: scale (0.2x X, 2.0x Y)
    0, 0, // track 2: rect pos / grad start
    100, 100, // track 3: rect size
    50, 0, // track 4: grad end (post-scale radius 10 along X)
    50, // track 5: hl_len = 50%
    90, // track 6: hl_angle = 90 deg -> scaled focal (0, 50) > radius 10
    0, 1, 0, 0, 1,
    1, 0, 0, 1, 1,
  ].map(f32ToBits);
  const radWords = new Uint32Array([
    NvLottieFormatPolicy.lottieAssetMagic,
    NvLottieFormatPolicy.lottieAssetVersion,
    0xf0ca_1001, 0,
    f32ToBits(120), f32ToBits(120), f32ToBits(60), f32ToBits(0), f32ToBits(60),
    1, 2, 7, 0, 0, radFloats.length, 1, 0, 0, 1, 0,
    0, 1,
    NvLottieFormatPolicy.lottieLayerShape, NONE, f32ToBits(0), f32ToBits(60), f32ToBits(0),
    NONE, 0, 1, NONE, NONE, 0, 2, 0, 0, f32ToBits(1), 0, 0, NONE,
    NvLottieFormatPolicy.lottieShapeRect, 2, 3, NONE, NONE, NONE, NONE, NONE, 0, 0, 0, 0,
    NvLottieFormatPolicy.lottieShapeGradientFill, 2, 4, NONE, 5, 6, NONE, NONE,
    0, NvLottieFormatPolicy.lottieGradientRadial, 1, 0,
    2, 0, 0, NONE,
    2, 2, 0, NONE,
    2, 4, 0, NONE,
    2, 6, 0, NONE,
    2, 8, 0, NONE,
    1, 10, 0, NONE,
    1, 11, 0, NONE,
    2, 12, 0, 0,
    ...radFloats,
  ]);
  const rh = new LottieHeader();
  assert.equal(rh.parse(radWords), true);
  ev.evaluateFrame(radWords, rh, 0.0);
  assert.equal(ev.cmdCount, 1);
  const sx = ev.cmdGradGeom[0], sy = ev.cmdGradGeom[1];
  const ex = ev.cmdGradGeom[2], ey = ev.cmdGradGeom[3];
  const fx = ev.cmdGradGeom[4], fy = ev.cmdGradGeom[5];
  const radius = Math.hypot(ex - sx, ey - sy);
  const fDist = Math.hypot(fx - sx, fy - sy);
  assert.ok(Math.abs(radius - 10.0) < 1e-3);
  assert.ok(fDist <= radius * 0.99 + 1e-4);
  assert.ok(Math.abs(fy - sy - 9.9) < 1e-3);

  // P1-9: explicit reducedMotionFrame clamps to [inFrame, outFrame], not [segStart, segEnd]
  const pb = new LottiePlayback();
  const rmCfg = sanitizeLottieConfig({
    playing: true,
    flags: NvLottiePolicy.lottieFlagReducedMotion,
    startFrame: 20,
    endFrame: 40,
    reducedMotionFrame: 55,
  });
  pb.step(rmCfg, v2H, 1.0 / 60.0);
  assert.equal(pb.frame, 55);
  rmCfg.reducedMotionFrame = 999;
  pb.step(rmCfg, v2H, 1.0 / 60.0);
  assert.equal(pb.frame, 60);

  // P1-10: degenerate linear gradient (start == end) falls back to x1 = x0 + 1
  const degFloats = [
    50, 50, // track 0: pos / start / end
    100, 100, // track 1: size
    0, 1, 0, 0, 1,
    1, 0, 0, 1, 1,
  ].map(f32ToBits);
  const degWords = new Uint32Array([
    NvLottieFormatPolicy.lottieAssetMagic,
    NvLottieFormatPolicy.lottieAssetVersion,
    0xde9e_0001, 0,
    f32ToBits(100), f32ToBits(100), f32ToBits(60), f32ToBits(0), f32ToBits(60),
    1, 2, 2, 0, 0, degFloats.length, 1, 0, 0, 1, 0,
    0, 1,
    NvLottieFormatPolicy.lottieLayerShape, NONE, f32ToBits(0), f32ToBits(60), f32ToBits(0),
    NONE, NONE, NONE, NONE, NONE, 0, 2, 0, 0, f32ToBits(1), 0, 0, NONE,
    NvLottieFormatPolicy.lottieShapeRect, 0, 1, NONE, NONE, NONE, NONE, NONE, 0, 0, 0, 0,
    NvLottieFormatPolicy.lottieShapeGradientFill, 0, 0, NONE, NONE, NONE, NONE, NONE,
    0, NvLottieFormatPolicy.lottieGradientLinear, 1, 0,
    2, 0, 0, NONE,
    2, 2, 0, NONE,
    2, 4, 0, 0,
    ...degFloats,
  ]);
  const dh = new LottieHeader();
  assert.equal(dh.parse(degWords), true);
  ev.evaluateFrame(degWords, dh, 0.0);
  const degCanvas = createMockCanvas(100, 100);
  renderLottieToCanvas2D(degCanvas.ctx, ev, dh, 100, 100, 1, NvLottieFit.CONTAIN);
  assert.equal(degCanvas.gradients.length, 1);
  assert.equal(degCanvas.gradients[0].kind, 'linear');
  assert.deepEqual(degCanvas.gradients[0].args, [50, 50, 51, 50]);
});
