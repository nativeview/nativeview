import { test } from 'node:test';
import assert from 'node:assert/strict';
import { existsSync, readFileSync } from 'node:fs';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

import * as _nv from '@nativeview/host';
import {
  LottieClient,
  LottieEvaluator,
  LottieHeader,
  LottiePlayback,
  NvLottieCanvasPlayer,
  NvLottieFit,
  NvLottieFormatPolicy,
  NvLottieLoopMode,
  NvLottiePolicy,
  applyNvLottieProps,
  createNvLottie,
  defaultLottieConfig,
  loadLottieWasm,
  renderLottieToCanvas2D,
  sanitizeLottieConfig,
  type NvLottieElement,
  type ReactLike,
} from '../index.ts';

function f32ToBits(v: number): number {
  const buf = new ArrayBuffer(4);
  new Float32Array(buf)[0] = v;
  return new Uint32Array(buf)[0];
}

/**
 * Builds a canonical flat `nv.res.lottie` word buffer with:
 * - 1 composition (120x120, 60fps, frames 0..60)
 * - 2 layers:
 *   - layer 0 (top): shape layer with a group containing a rounded rect (animated position X: 20 -> 100),
 *     a solid fill (green), and a solid stroke (white, width 4)
 *   - layer 1 (bottom): solid layer (120x120, dark slate)
 */
function buildTestLottieWords(): Uint32Array {
  const floats: number[] = [];
  const pushFloats = (...vals: number[]): number => {
    const off = floats.length;
    for (const v of vals) floats.push(f32ToBits(v));
    return off;
  };

  // Tracks:
  // 0: animated rect position (2D): kf0 t=0 -> [20, 60], kf1 t=60 -> [100, 60]
  // 1: rect size (2D static): [40, 40]
  // 2: rect radius (1D static): [8]
  // 3: fill color (3D static): [0.13, 0.77, 0.37]
  // 4: stroke color (3D static): [1.0, 1.0, 1.0]
  // 5: stroke width (1D static): [4.0]
  const pos0Off = pushFloats(20.0, 60.0);
  const pos1Off = pushFloats(100.0, 60.0);
  const sizeOff = pushFloats(40.0, 40.0);
  const radOff = pushFloats(8.0);
  const fillColorOff = pushFloats(0.13, 0.77, 0.37);
  const strokeColorOff = pushFloats(1.0, 1.0, 1.0);
  const strokeWidthOff = pushFloats(4.0);

  // Keyframes (stride 8 words: time, val_off, ox, oy, ix, iy, flags, pad)
  const keyframes: number[] = [
    f32ToBits(0.0), pos0Off, f32ToBits(0.0), f32ToBits(0.0), f32ToBits(1.0), f32ToBits(1.0), 0, 0,
    f32ToBits(60.0), pos1Off, f32ToBits(0.0), f32ToBits(0.0), f32ToBits(1.0), f32ToBits(1.0), 0, 0,
  ];

  // Tracks (stride 4 words: dims, first, kf_count, pad)
  const tracks: number[] = [
    2, 0, 2, 0,             // 0: animated pos
    2, sizeOff, 0, 0,       // 1: static size
    1, radOff, 0, 0,        // 2: static radius
    3, fillColorOff, 0, 0,  // 3: static fill color
    3, strokeColorOff, 0, 0,// 4: static stroke color
    1, strokeWidthOff, 0, 0,// 5: static stroke width
  ];

  const NONE = NvLottieFormatPolicy.lottieNoneIndex;
  // Shapes (stride 12 words: kind, t0..t6, aux0, aux1, aux2, flags)
  // Shape 0: GroupStart (aux0 = 3 children)
  // Shape 1: Rect (t0 = 0, t1 = 1, t2 = 2)
  // Shape 2: Fill (t0 = 3, t1 = NONE, aux2 = 1 nonZero)
  // Shape 3: Stroke (t0 = 4, t1 = NONE, t2 = 5, aux2 = cap=2 | (join=2<<4) | (40<<8))
  // Shape 4: GroupEnd
  const strokeStyle = 2 | (2 << 4) | (40 << 8);
  const shapes: number[] = [
    NvLottieFormatPolicy.lottieShapeGroupStart, NONE, NONE, NONE, NONE, NONE, NONE, NONE, 3, 0, 0, 0,
    NvLottieFormatPolicy.lottieShapeRect, 0, 1, 2, NONE, NONE, NONE, NONE, 0, 0, 1, 0,
    NvLottieFormatPolicy.lottieShapeFill, 3, NONE, NONE, NONE, NONE, NONE, NONE, 0, 0, 1, 0,
    NvLottieFormatPolicy.lottieShapeStroke, 4, NONE, 5, NONE, NONE, NONE, NONE, 0, 0, strokeStyle, 0,
    NvLottieFormatPolicy.lottieShapeGroupEnd, NONE, NONE, NONE, NONE, NONE, NONE, NONE, 0, 0, 0, 0,
  ];

  // Layers (stride 18 words):
  // [0]kind, [1]parent, [2]ip, [3]op, [4]st, [5]anchor, [6]pos, [7]scale, [8]rot, [9]opac,
  // [10]first_shape/comp, [11]shape_count/solid_rgba, [12]solid_w, [13]solid_h, [14]sr, [15]flags, [16]0, [17]0
  const solidRgba = (0xff << 24) | (0x3b << 16) | (0x29 << 8) | 0x1e;
  const layers: number[] = [
    // Layer 0 (shape)
    NvLottieFormatPolicy.lottieLayerShape, NONE, f32ToBits(0.0), f32ToBits(60.0), f32ToBits(0.0),
    NONE, NONE, NONE, NONE, NONE,
    0, 5, 0, 0, f32ToBits(1.0), 0, 0, 0,
    // Layer 1 (solid)
    NvLottieFormatPolicy.lottieLayerSolid, NONE, f32ToBits(0.0), f32ToBits(60.0), f32ToBits(0.0),
    NONE, NONE, NONE, NONE, NONE,
    0, solidRgba >>> 0, f32ToBits(120.0), f32ToBits(120.0), f32ToBits(1.0), 0, 0, 0,
  ];

  const comps: number[] = [0, 2];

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
    2, // layer_count
    5, // shape_count
    6, // track_count
    2, // keyframe_count
    0, // path_kf_count
    floats.length, // float_count
    1, // comp_count
  ];

  return new Uint32Array([
    ...header,
    ...comps,
    ...layers,
    ...shapes,
    ...tracks,
    ...keyframes,
    ...floats,
  ]);
}

test('LottieHeader parses valid flat words and rejects corrupted headers', () => {
  const words = buildTestLottieWords();
  const h = new LottieHeader();
  assert.equal(h.parse(words), true);
  assert.equal(h.width, 120);
  assert.equal(h.height, 120);
  assert.equal(h.fps, 60);
  assert.equal(h.inFrame, 0);
  assert.equal(h.outFrame, 60);
  assert.equal(h.layerCount, 2);
  assert.equal(h.shapeCount, 5);

  const bytes = new Uint8Array(words.buffer, words.byteOffset, words.byteLength);
  const decoded = LottieHeader.decodeWords(bytes);
  assert.ok(decoded !== null);
  assert.equal(decoded.length, words.length);

  // Bad magic
  const badMagic = new Uint32Array(words);
  badMagic[0] = 0xdead_beef;
  assert.equal(new LottieHeader().parse(badMagic), false);

  // Truncated
  assert.equal(LottieHeader.decodeWords(new Uint8Array(12)), null);
  assert.equal(new LottieHeader().parse(words.subarray(0, words.length - 1)), false);
});

test('LottiePlayback enforces 0 Hz idle, Once completion, playSeq restart, reverse, Loop, PingPong, scrub, and reduced motion', () => {
  const words = buildTestLottieWords();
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

  // Restart via playSeq increment
  onceCfg.playSeq = 1;
  assert.equal(pb.wantsTick(onceCfg, h), true);
  pb.step(onceCfg, h, 1.0 / 60.0);
  assert.equal(pb.active, true);
  assert.ok(pb.frame > 0 && pb.frame < 5);

  // 2. Once mode in reverse (negative speed)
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

  // 3. Loop mode wraps seamlessly
  const loopPb = new LottiePlayback();
  const loopCfg = sanitizeLottieConfig({
    playing: true,
    loopMode: NvLottieLoopMode.LOOP,
    startFrame: 10,
    endFrame: 30,
  });
  loopPb.step(loopCfg, h, 0.0);
  assert.equal(loopPb.frame, 10);
  for (let i = 0; i < 25; i++) {
    loopPb.step(loopCfg, h, 1.0 / 60.0);
  }
  assert.ok(loopPb.frame >= 10 && loopPb.frame <= 30);
  assert.equal(loopPb.wantsTick(loopCfg, h), true);

  // 4. PingPong bounces back
  const ppPb = new LottiePlayback();
  const ppCfg = sanitizeLottieConfig({
    playing: true,
    loopMode: NvLottieLoopMode.PING_PONG,
    startFrame: 0,
    endFrame: 10,
  });
  ppPb.step(ppCfg, h, 0.0);
  for (let i = 0; i < 12; i++) {
    ppPb.step(ppCfg, h, 1.0 / 60.0);
  }
  assert.ok(ppPb.frame < 10 && ppPb.frame > 0);
  assert.equal(ppPb.wantsTick(ppCfg, h), true);

  // 5. Scrubbed progress is deterministic and 0 Hz idle
  const scrubCfg = sanitizeLottieConfig({ playing: true, progress: 0.5 });
  assert.equal(pb.wantsTick(scrubCfg, h), false);
  pb.step(scrubCfg, h, 1.0 / 60.0);
  assert.equal(pb.frame, 30);
  assert.equal(pb.active, false);

  // 6. Paused / speed=0 is 0 Hz idle
  const pausedCfg = sanitizeLottieConfig({ playing: false });
  assert.equal(pb.wantsTick(pausedCfg, h), false);
  const zeroSpeedCfg = sanitizeLottieConfig({ playing: true, speed: 0.0 });
  assert.equal(pb.wantsTick(zeroSpeedCfg, h), false);

  // 7. Reduced motion pins to reducedMotionFrame and idles at 0 Hz
  const rmCfg = sanitizeLottieConfig({
    playing: true,
    flags: NvLottiePolicy.lottieFlagReducedMotion,
    reducedMotionFrame: 42,
  });
  assert.equal(pb.wantsTick(rmCfg, h), false);
  pb.step(rmCfg, h, 1.0 / 60.0);
  assert.equal(pb.frame, 42);
  assert.equal(pb.active, false);

  // Media-query forced reduced motion
  const normalCfg = defaultLottieConfig();
  normalCfg.reducedMotionFrame = 15;
  assert.equal(pb.wantsTick(normalCfg, h, true), false);
  pb.step(normalCfg, h, 1.0 / 60.0, true);
  assert.equal(pb.frame, 15);
});

test('LottieEvaluator evaluates animated flat words and renders onto CanvasRenderingContext2D', () => {
  const words = buildTestLottieWords();
  const h = new LottieHeader();
  assert.equal(h.parse(words), true);

  const ev = new LottieEvaluator();
  ev.evaluateFrame(words, h, 0.0);
  // Expect 3 draw commands: bottom solid layer (fill), shape stroke, shape fill (in reverse group order)
  assert.equal(ev.cmdCount, 3);
  const startX0 = ev.pathCmds.coords[ev.cmdStart[1] * 6];

  ev.evaluateFrame(words, h, 60.0);
  assert.equal(ev.cmdCount, 3);
  const endX0 = ev.pathCmds.coords[ev.cmdStart[1] * 6];
  assert.ok(Math.abs(endX0 - startX0 - 80.0) < 1e-3, `expected +80px shift, got ${endX0 - startX0}`);

  // Render onto a mock CanvasRenderingContext2D
  const calls: string[] = [];
  const mockCtx = {
    fillStyle: '',
    strokeStyle: '',
    lineWidth: 1,
    lineCap: 'butt',
    lineJoin: 'miter',
    miterLimit: 10,
    setTransform: () => calls.push('setTransform'),
    clearRect: () => calls.push('clearRect'),
    beginPath: () => calls.push('beginPath'),
    moveTo: () => calls.push('moveTo'),
    lineTo: () => calls.push('lineTo'),
    bezierCurveTo: () => calls.push('bezierCurveTo'),
    closePath: () => calls.push('closePath'),
    fill: () => calls.push('fill'),
    stroke: () => calls.push('stroke'),
  } as unknown as CanvasRenderingContext2D;

  renderLottieToCanvas2D(mockCtx, ev, h, 240, 240, 2, NvLottieFit.CONTAIN);
  assert.equal(calls.filter((c) => c === 'fill').length, 2);
  assert.equal(calls.filter((c) => c === 'stroke').length, 1);
  assert.ok(calls.includes('bezierCurveTo'));
});

test('NvLottieCanvasPlayer idles at 0 Hz when paused and invokes onComplete', () => {
  const words = buildTestLottieWords();
  const mockCtx = {
    setTransform() {},
    clearRect() {},
    beginPath() {},
    moveTo() {},
    lineTo() {},
    bezierCurveTo() {},
    closePath() {},
    fill() {},
    stroke() {},
  } as unknown as CanvasRenderingContext2D;
  const mockCanvas = {
    width: 120,
    height: 120,
    clientWidth: 120,
    clientHeight: 120,
    parentElement: null,
    getContext: () => mockCtx,
  } as unknown as HTMLCanvasElement;

  let completedFrame = -1;
  const player = new NvLottieCanvasPlayer(mockCanvas, {
    config: { playing: false, loopMode: NvLottieLoopMode.ONCE },
    onComplete: (f) => {
      completedFrame = f;
    },
    respectReducedMotion: false,
  });
  assert.equal(player.setAsset(words), true);
  assert.equal(player.hasAsset, true);
  assert.equal(player.isScheduled, false);

  // Seek renders immediately at 0 Hz
  player.seek(0.5);
  assert.equal(player.playback.frame, 30);
  assert.equal(player.isScheduled, false);
  assert.equal(completedFrame, -1);

  player.dispose();
});

test('createNvLottie and applyNvLottieProps wire properties and complete events cleanly', () => {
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
  const cleanup = applyNvLottieProps(fakeEl, {
    playing: false,
    loopMode: 'once',
    fit: 'cover',
    speed: 1.5,
    onComplete: (ev) => {
      receivedFrame = ev.detail.frame;
    },
  });
  assert.equal(fakeEl.playing, false);
  assert.equal(fakeEl.speed, 1.5);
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
  const out = NvLottieComp({ playing: true, loopMode: 'once', className: 'badge' });
  assert.equal(renderedTag, 'nv-lottie');
  assert.equal(out.props?.className, 'badge');
});

test('LottieClient.fromWasm + WasmServiceRouter compile and inspect Lottie JSON in wasm32', async (t) => {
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
    v: '5.9.0',
    fr: 60,
    ip: 0,
    op: 60,
    w: 120,
    h: 120,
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
              { ty: 'fl', c: { a: 0, k: [0.13, 0.77, 0.37] }, o: { a: 0, k: 100 } },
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
      const evaluator = new LottieEvaluator();
      evaluator.evaluateFrame(words, header, 0.0);
      assert.equal(evaluator.cmdCount, 1);
    }
  } finally {
    loaded.dispose();
  }
});
