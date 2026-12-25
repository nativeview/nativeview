import { NvLottieFormatPolicy } from '../web/ts/nv_lottie_format_policy.generated.ts';
import {
  LOTTIE_DRAW_BEGIN_MATTE_LAYER,
  LOTTIE_DRAW_BEGIN_MATTE_MASK,
  LOTTIE_DRAW_END_MATTE_LAYER,
  LOTTIE_DRAW_FILL,
  LOTTIE_DRAW_GRADIENT_FILL,
  LOTTIE_DRAW_GRADIENT_STROKE,
  LOTTIE_DRAW_STROKE,
  LottieEvaluator,
} from './evaluator.ts';
import {
  LOTTIE_CMD_CLOSE,
  LOTTIE_CMD_CUBIC,
  LOTTIE_CMD_LINE,
  LOTTIE_CMD_MOVE,
  lottieClamp,
  lottieComputeFit,
} from './geometry.ts';
import { LottieHeader } from './header.ts';

export type MatteCanvasLike = HTMLCanvasElement | OffscreenCanvas;
export type MatteCanvasFactory = (w: number, h: number) => MatteCanvasLike | null;

interface MatteLayerPair {
  contentCanvas: MatteCanvasLike;
  contentCtx: CanvasRenderingContext2D;
  maskCanvas: MatteCanvasLike;
  maskCtx: CanvasRenderingContext2D;
  w: number;
  h: number;
}

function defaultCreateMatteCanvas(w: number, h: number): MatteCanvasLike | null {
  if (typeof document !== 'undefined' && typeof document.createElement === 'function') {
    const el = document.createElement('canvas');
    el.width = w;
    el.height = h;
    return el;
  }
  if (typeof OffscreenCanvas !== 'undefined') {
    return new OffscreenCanvas(w, h);
  }
  return null;
}

/**
 * Reusable offscreen canvas pool for track mattes (zero per-frame DOM allocations once warm).
 */
export class LottieMattePool {
  private readonly layers: MatteLayerPair[] = [];
  private readonly createCanvas: MatteCanvasFactory;
  readonly stackPoolIdx: Int32Array = new Int32Array(NvLottieFormatPolicy.lottieMaxMatteDepth);
  readonly stackInMask: Uint8Array = new Uint8Array(NvLottieFormatPolicy.lottieMaxMatteDepth);
  readonly stackInverted: Uint8Array = new Uint8Array(NvLottieFormatPolicy.lottieMaxMatteDepth);

  constructor(createCanvas: MatteCanvasFactory = defaultCreateMatteCanvas) {
    this.createCanvas = createCanvas;
  }

  get allocatedPairs(): number {
    return this.layers.length;
  }

  acquire(slot: number, w: number, h: number, xf: Float32Array, dpr: number): MatteLayerPair | null {
    while (this.layers.length <= slot) {
      const contentCanvas = this.createCanvas(w, h);
      const maskCanvas = this.createCanvas(w, h);
      if (!contentCanvas || !maskCanvas) return null;
      const contentCtx = contentCanvas.getContext('2d') as CanvasRenderingContext2D | null;
      const maskCtx = maskCanvas.getContext('2d') as CanvasRenderingContext2D | null;
      if (!contentCtx || !maskCtx) return null;
      this.layers.push({ contentCanvas, contentCtx, maskCanvas, maskCtx, w, h });
    }
    const pair = this.layers[slot];
    if (pair.w !== w || pair.h !== h) {
      pair.contentCanvas.width = w;
      pair.contentCanvas.height = h;
      pair.maskCanvas.width = w;
      pair.maskCanvas.height = h;
      pair.w = w;
      pair.h = h;
    }
    for (let i = 0; i < 2; i++) {
      const c = i === 0 ? pair.contentCtx : pair.maskCtx;
      c.setTransform(1, 0, 0, 1, 0, 0);
      c.globalCompositeOperation = 'source-over';
      c.clearRect(0, 0, w, h);
      c.setTransform(
        xf[0] * dpr, xf[1] * dpr, xf[2] * dpr, xf[3] * dpr, xf[4] * dpr, xf[5] * dpr,
      );
    }
    return pair;
  }

  get(slot: number): MatteLayerPair {
    return this.layers[slot];
  }
}

const FIT_MAT = new Float32Array(6);
const EMPTY_DASH: number[] = [];
const DASH_SCRATCH: number[] = [];
let sharedMattePool: LottieMattePool | null = null;

function getDefaultMattePool(): LottieMattePool {
  if (!sharedMattePool) sharedMattePool = new LottieMattePool();
  return sharedMattePool;
}

function argbToCss(argb: number): string {
  const a = (argb >>> 24) & 0xff;
  const r = (argb >>> 16) & 0xff;
  const g = (argb >>> 8) & 0xff;
  const b = argb & 0xff;
  if (a === 255) return `rgb(${r},${g},${b})`;
  return `rgba(${r},${g},${b},${(a / 255.0).toFixed(4)})`;
}

function capToCss(cap: number): CanvasLineCap {
  if (cap === 0) return 'butt';
  if (cap === 2) return 'square';
  return 'round';
}

function joinToCss(join: number): CanvasLineJoin {
  if (join === 0) return 'miter';
  if (join === 2) return 'bevel';
  return 'round';
}

function buildCanvasGradient(
  ctx: CanvasRenderingContext2D,
  evaluator: LottieEvaluator,
  cmdIdx: number,
): CanvasGradient | null {
  const stopStart = evaluator.cmdStopStart[cmdIdx];
  const stopEnd = evaluator.cmdStopEnd[cmdIdx];
  if (stopEnd <= stopStart) return null;
  const go = cmdIdx * 6;
  const sx = evaluator.cmdGradGeom[go], sy = evaluator.cmdGradGeom[go + 1];
  const ex = evaluator.cmdGradGeom[go + 2], ey = evaluator.cmdGradGeom[go + 3];
  let grad: CanvasGradient;
  if (evaluator.cmdGradKind[cmdIdx] === NvLottieFormatPolicy.lottieGradientRadial) {
    const fx = evaluator.cmdGradGeom[go + 4], fy = evaluator.cmdGradGeom[go + 5];
    const radius = Math.max(Math.hypot(ex - sx, ey - sy), 1e-4);
    grad = ctx.createRadialGradient(fx, fy, 0.0, sx, sy, radius);
  } else {
    grad = ctx.createLinearGradient(sx, sy, ex, ey);
  }
  const offsets = evaluator.gradStopOffset;
  const colors = evaluator.gradStopArgb;
  for (let s = stopStart; s < stopEnd; s++) {
    grad.addColorStop(lottieClamp(offsets[s], 0.0, 1.0), argbToCss(colors[s]));
  }
  return grad;
}

function applyStrokeStyle(
  ctx: CanvasRenderingContext2D,
  evaluator: LottieEvaluator,
  cmdIdx: number,
): void {
  ctx.lineWidth = evaluator.cmdStrokeWidth[cmdIdx];
  ctx.lineCap = capToCss(evaluator.cmdCap[cmdIdx]);
  ctx.lineJoin = joinToCss(evaluator.cmdJoin[cmdIdx]);
  ctx.miterLimit = evaluator.cmdMiter[cmdIdx];
  if (typeof ctx.setLineDash === 'function') {
    const ds = evaluator.cmdDashStart[cmdIdx];
    const de = evaluator.cmdDashEnd[cmdIdx];
    if (de > ds) {
      const n = de - ds;
      DASH_SCRATCH.length = n;
      const df = evaluator.dashFloats;
      for (let d = 0; d < n; d++) DASH_SCRATCH[d] = df[ds + d];
      ctx.setLineDash(DASH_SCRATCH);
      ctx.lineDashOffset = evaluator.cmdDashOffset[cmdIdx];
    } else {
      ctx.setLineDash(EMPTY_DASH);
      ctx.lineDashOffset = 0.0;
    }
  }
}

/**
 * Renders the current evaluated frame in `evaluator` directly onto any `CanvasRenderingContext2D`,
 * supporting solid/gradient fills and strokes, dashes, and cached offscreen track mattes.
 */
export function renderLottieToCanvas2D(
  mainCtx: CanvasRenderingContext2D,
  evaluator: LottieEvaluator,
  header: LottieHeader,
  cssWidth: number,
  cssHeight: number,
  dpr: number,
  fit: number,
  mattePool?: LottieMattePool,
): void {
  const safeDpr = Number.isFinite(dpr) && dpr > 0.0 ? lottieClamp(dpr, 1.0, 4.0) : 1.0;
  const bw = Math.max(1, Math.round(cssWidth * safeDpr));
  const bh = Math.max(1, Math.round(cssHeight * safeDpr));
  mainCtx.setTransform(1, 0, 0, 1, 0, 0);
  mainCtx.globalCompositeOperation = 'source-over';
  mainCtx.clearRect(0, 0, bw, bh);

  if (evaluator.cmdCount === 0) return;

  lottieComputeFit(header.width, header.height, cssWidth, cssHeight, fit, FIT_MAT);
  mainCtx.setTransform(
    FIT_MAT[0] * safeDpr,
    FIT_MAT[1] * safeDpr,
    FIT_MAT[2] * safeDpr,
    FIT_MAT[3] * safeDpr,
    FIT_MAT[4] * safeDpr,
    FIT_MAT[5] * safeDpr,
  );

  const path = evaluator.pathCmds;
  const kinds = path.kinds;
  const coords = path.coords;
  const maxMatte = NvLottieFormatPolicy.lottieMaxMatteDepth;
  let pool: LottieMattePool | undefined = mattePool;
  let activeLen = 0;
  let skipDepth = 0;
  let skipMaskDepth = 0;

  for (let i = 0; i < evaluator.cmdCount; i++) {
    const drawKind = evaluator.cmdKind[i];
    if (drawKind === LOTTIE_DRAW_BEGIN_MATTE_LAYER) {
      if (!pool) pool = getDefaultMattePool();
      if (skipDepth === 0 && activeLen < maxMatte && pool.acquire(activeLen, bw, bh, FIT_MAT, safeDpr)) {
        pool.stackPoolIdx[activeLen] = activeLen;
        pool.stackInMask[activeLen] = 0;
        pool.stackInverted[activeLen] = 0;
        activeLen++;
      } else {
        skipDepth++;
      }
      continue;
    }
    if (drawKind === LOTTIE_DRAW_BEGIN_MATTE_MASK) {
      if (skipDepth > 0) {
        skipMaskDepth++;
      } else if (pool && activeLen > 0) {
        pool.stackInMask[activeLen - 1] = 1;
        pool.stackInverted[activeLen - 1] = evaluator.cmdEvenOdd[i];
      }
      continue;
    }
    if (drawKind === LOTTIE_DRAW_END_MATTE_LAYER) {
      if (skipDepth > 0) {
        skipDepth--;
        if (skipMaskDepth > 0) skipMaskDepth--;
      } else if (pool && activeLen > 0) {
        activeLen--;
        const poolIdx = pool.stackPoolIdx[activeLen];
        const inverted = pool.stackInverted[activeLen] !== 0;
        const pair = pool.get(poolIdx);
        pair.contentCtx.save();
        pair.contentCtx.setTransform(1, 0, 0, 1, 0, 0);
        pair.contentCtx.globalCompositeOperation = inverted ? 'destination-out' : 'destination-in';
        pair.contentCtx.drawImage(pair.maskCanvas as CanvasImageSource, 0, 0);
        pair.contentCtx.restore();

        const parentCtx =
          activeLen > 0
            ? pool.stackInMask[activeLen - 1] !== 0
              ? pool.get(pool.stackPoolIdx[activeLen - 1]).maskCtx
              : pool.get(pool.stackPoolIdx[activeLen - 1]).contentCtx
            : mainCtx;
        parentCtx.save();
        parentCtx.setTransform(1, 0, 0, 1, 0, 0);
        parentCtx.globalCompositeOperation = 'source-over';
        parentCtx.drawImage(pair.contentCanvas as CanvasImageSource, 0, 0);
        parentCtx.restore();
      }
      continue;
    }
    if (skipMaskDepth > 0) continue;

    const ctx =
      pool && activeLen > 0
        ? pool.stackInMask[activeLen - 1] !== 0
          ? pool.get(pool.stackPoolIdx[activeLen - 1]).maskCtx
          : pool.get(pool.stackPoolIdx[activeLen - 1]).contentCtx
        : mainCtx;

    const start = evaluator.cmdStart[i];
    const end = evaluator.cmdEnd[i];
    ctx.beginPath();
    for (let k = start; k < end; k++) {
      const pk = kinds[k];
      const o = k * 6;
      if (pk === LOTTIE_CMD_MOVE) {
        ctx.moveTo(coords[o], coords[o + 1]);
      } else if (pk === LOTTIE_CMD_LINE) {
        ctx.lineTo(coords[o], coords[o + 1]);
      } else if (pk === LOTTIE_CMD_CUBIC) {
        ctx.bezierCurveTo(
          coords[o], coords[o + 1], coords[o + 2], coords[o + 3], coords[o + 4], coords[o + 5],
        );
      } else if (pk === LOTTIE_CMD_CLOSE) {
        ctx.closePath();
      }
    }

    if (drawKind === LOTTIE_DRAW_FILL) {
      ctx.fillStyle = argbToCss(evaluator.cmdArgb[i]);
      ctx.fill(evaluator.cmdEvenOdd[i] !== 0 ? 'evenodd' : 'nonzero');
    } else if (drawKind === LOTTIE_DRAW_STROKE) {
      ctx.strokeStyle = argbToCss(evaluator.cmdArgb[i]);
      applyStrokeStyle(ctx, evaluator, i);
      ctx.stroke();
    } else if (drawKind === LOTTIE_DRAW_GRADIENT_FILL) {
      const grad = buildCanvasGradient(ctx, evaluator, i);
      if (grad) {
        ctx.fillStyle = grad;
        ctx.fill(evaluator.cmdEvenOdd[i] !== 0 ? 'evenodd' : 'nonzero');
      }
    } else if (drawKind === LOTTIE_DRAW_GRADIENT_STROKE) {
      const grad = buildCanvasGradient(ctx, evaluator, i);
      if (grad) {
        ctx.strokeStyle = grad;
        applyStrokeStyle(ctx, evaluator, i);
        ctx.stroke();
      }
    }
  }
}
