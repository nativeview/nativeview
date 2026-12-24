import { NvLottieFormatPolicy } from '../web/ts/nv_lottie_format_policy.generated.ts';
import { NvLottiePolicy } from '../web/ts/nv_lottie_policy.generated.ts';
import { NvLottieFit, NvLottieLoopMode } from '../ts/nv_lottie_tables.generated.ts';
import { LottieEvaluator } from './evaluator.ts';
import { LottieHeader } from './header.ts';
import {
  LOTTIE_CMD_CLOSE,
  LOTTIE_CMD_CUBIC,
  LOTTIE_CMD_LINE,
  LOTTIE_CMD_MOVE,
  lottieClamp,
  lottieComputeFit,
  lottiePosMod,
} from './geometry.ts';

export { LottieEvaluator } from './evaluator.ts';
export { LottieHeader, bitsToF32 } from './header.ts';

export interface LottiePlaybackConfig {
  playing: boolean;
  loopMode: number;
  fit: number;
  flags: number;
  speed: number;
  progress: number;
  startFrame: number;
  endFrame: number;
  reducedMotionFrame: number;
  playSeq: number;
}

export function defaultLottieConfig(): LottiePlaybackConfig {
  return {
    playing: true,
    loopMode: NvLottieLoopMode.LOOP,
    fit: NvLottieFit.CONTAIN,
    flags: 0,
    speed: 1.0,
    progress: -1.0,
    startFrame: -1.0,
    endFrame: -1.0,
    reducedMotionFrame: -1.0,
    playSeq: 0,
  };
}

export function sanitizeLottieConfig(
  input: Partial<LottiePlaybackConfig>,
  target: LottiePlaybackConfig = defaultLottieConfig(),
): LottiePlaybackConfig {
  if (input.playing !== undefined) target.playing = Boolean(input.playing);
  if (input.loopMode !== undefined) target.loopMode = input.loopMode | 0;
  if (input.fit !== undefined) target.fit = input.fit | 0;
  if (input.flags !== undefined) target.flags = input.flags >>> 0;
  if (input.speed !== undefined) {
    target.speed = Number.isFinite(input.speed) ? lottieClamp(input.speed, -16.0, 16.0) : 1.0;
  }
  if (input.progress !== undefined) {
    target.progress = Number.isFinite(input.progress) ? input.progress : -1.0;
  }
  if (input.startFrame !== undefined) {
    target.startFrame = Number.isFinite(input.startFrame) ? input.startFrame : -1.0;
  }
  if (input.endFrame !== undefined) {
    target.endFrame = Number.isFinite(input.endFrame) ? input.endFrame : -1.0;
  }
  if (input.reducedMotionFrame !== undefined) {
    target.reducedMotionFrame = Number.isFinite(input.reducedMotionFrame)
      ? input.reducedMotionFrame
      : -1.0;
  }
  if (input.playSeq !== undefined) target.playSeq = input.playSeq >>> 0;
  return target;
}

export function isReducedMotionFlag(flags: number): boolean {
  return (flags & NvLottiePolicy.lottieFlagReducedMotion) !== 0;
}

export function prefersReducedMotionMedia(): boolean {
  if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') {
    return false;
  }
  try {
    return window.matchMedia('(prefers-reduced-motion: reduce)').matches;
  } catch {
    return false;
  }
}

/**
 * Zero-alloc playback state machine for one Lottie animation.
 * Idles at 0 Hz (`wantsTick === false`) when paused, scrubbed, finished in `Once` mode,
 * or under reduced motion.
 */
export class LottiePlayback {
  frame = 0.0;
  active = false;
  justCompleted = false;
  private pingDir = 1.0;
  private initialized = false;
  private completed = false;
  private lastPlaySeq = 0;
  private lastHashLo = 0;
  private lastHashHi = 0;

  static posMod(x: number, m: number): number {
    return lottiePosMod(x, m);
  }

  wantsTick(
    p: LottiePlaybackConfig,
    h: LottieHeader,
    forceReducedMotion = false,
  ): boolean {
    const hasScrub = Number.isFinite(p.progress) && p.progress >= 0.0;
    if (
      forceReducedMotion ||
      isReducedMotionFlag(p.flags) ||
      hasScrub ||
      !p.playing ||
      p.speed === 0.0
    ) {
      return false;
    }
    const lo = h.inFrame < h.outFrame ? h.inFrame : h.outFrame;
    const hi = h.inFrame > h.outFrame ? h.inFrame : h.outFrame;
    const s = p.startFrame >= 0.0 ? lottieClamp(p.startFrame, lo, hi) : lo;
    const e = p.endFrame >= 0.0 ? lottieClamp(p.endFrame, lo, hi) : hi;
    if (Math.abs(e - s) <= 1e-4) return false;
    if (
      p.loopMode === NvLottieLoopMode.ONCE &&
      this.initialized &&
      this.completed &&
      this.lastPlaySeq === p.playSeq &&
      this.lastHashLo === h.hashLo &&
      this.lastHashHi === h.hashHi
    ) {
      return false;
    }
    return true;
  }

  step(
    p: LottiePlaybackConfig,
    h: LottieHeader,
    dtSec: number,
    forceReducedMotion = false,
  ): void {
    this.justCompleted = false;
    const lo = h.inFrame < h.outFrame ? h.inFrame : h.outFrame;
    const hi = h.inFrame > h.outFrame ? h.inFrame : h.outFrame;
    const rs = p.startFrame >= 0.0 ? lottieClamp(p.startFrame, lo, hi) : lo;
    const re = p.endFrame >= 0.0 ? lottieClamp(p.endFrame, lo, hi) : hi;
    const segS = rs < re ? rs : re;
    const segE = rs > re ? rs : re;
    const span = segE > segS ? segE - segS : 0.0;

    if (
      !this.initialized ||
      this.lastHashLo !== h.hashLo ||
      this.lastHashHi !== h.hashHi ||
      this.lastPlaySeq !== p.playSeq
    ) {
      this.initialized = true;
      this.lastHashLo = h.hashLo;
      this.lastHashHi = h.hashHi;
      this.lastPlaySeq = p.playSeq;
      this.completed = false;
      this.pingDir = 1.0;
      this.frame = p.speed < 0.0 ? segE : segS;
    }

    if (forceReducedMotion || isReducedMotionFlag(p.flags)) {
      this.frame =
        p.reducedMotionFrame >= 0.0 ? lottieClamp(p.reducedMotionFrame, segS, segE) : segS;
      this.active = false;
      return;
    }

    if (Number.isFinite(p.progress) && p.progress >= 0.0) {
      this.frame = segS + lottieClamp(p.progress, 0.0, 1.0) * span;
      this.completed = false;
      this.active = false;
      return;
    }

    this.frame = lottieClamp(this.frame, segS, segE);
    if (!p.playing || p.speed === 0.0 || span <= 1e-4) {
      this.active = false;
      return;
    }
    if (p.loopMode === NvLottieLoopMode.ONCE && this.completed) {
      this.active = false;
      return;
    }

    const maxDt = NvLottieFormatPolicy.lottieMaxDtMs * 0.001;
    const dt = Number.isFinite(dtSec) && dtSec > 0.0 ? Math.min(dtSec, maxDt) : 0.0;
    const dir = p.loopMode === NvLottieLoopMode.PING_PONG ? this.pingDir : 1.0;
    let next = this.frame + dt * h.fps * p.speed * dir;

    if (p.loopMode === NvLottieLoopMode.ONCE) {
      if (p.speed > 0.0 && next >= segE) {
        next = segE;
        this.completed = true;
        this.justCompleted = true;
      } else if (p.speed < 0.0 && next <= segS) {
        next = segS;
        this.completed = true;
        this.justCompleted = true;
      }
    } else if (p.loopMode === NvLottieLoopMode.LOOP) {
      this.completed = false;
      next = segS + lottiePosMod(next - segS, span);
    } else {
      this.completed = false;
      const period = span * 2.0;
      let rel = next - segS;
      if (rel > span || rel < 0.0) {
        const phase = lottiePosMod(rel, period);
        if (phase > span) {
          rel = period - phase;
          this.pingDir = -this.pingDir;
        } else {
          rel = phase;
          if (next < segS) this.pingDir = -this.pingDir;
        }
      }
      next = segS + lottieClamp(rel, 0.0, span);
    }
    this.frame = lottieClamp(next, segS, segE);
    this.active = !(p.loopMode === NvLottieLoopMode.ONCE && this.completed);
  }
}

const FIT_MAT = new Float32Array(6);

function argbToCss(argb: number): string {
  const a = (argb >>> 24) & 0xff;
  const r = (argb >>> 16) & 0xff;
  const g = (argb >>> 8) & 0xff;
  const b = argb & 0xff;
  if (a === 255) return `rgb(${r},${g},${b})`;
  return `rgba(${r},${g},${b},${(a / 255.0).toFixed(4)})`;
}

function capToCss(cap: number): CanvasLineCap {
  if (cap === 2) return 'round';
  if (cap === 3) return 'square';
  return 'butt';
}

function joinToCss(join: number): CanvasLineJoin {
  if (join === 2) return 'round';
  if (join === 3) return 'bevel';
  return 'miter';
}

/**
 * Renders the current evaluated frame in `evaluator` directly onto any `CanvasRenderingContext2D`.
 */
export function renderLottieToCanvas2D(
  ctx: CanvasRenderingContext2D,
  evaluator: LottieEvaluator,
  header: LottieHeader,
  cssWidth: number,
  cssHeight: number,
  dpr: number,
  fit: number,
): void {
  const safeDpr = Number.isFinite(dpr) && dpr > 0.0 ? lottieClamp(dpr, 1.0, 4.0) : 1.0;
  const bw = Math.max(1, Math.round(cssWidth * safeDpr));
  const bh = Math.max(1, Math.round(cssHeight * safeDpr));
  ctx.setTransform(1, 0, 0, 1, 0, 0);
  ctx.clearRect(0, 0, bw, bh);

  if (evaluator.cmdCount === 0) return;

  lottieComputeFit(header.width, header.height, cssWidth, cssHeight, fit, FIT_MAT);
  ctx.setTransform(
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

  for (let i = 0; i < evaluator.cmdCount; i++) {
    const start = evaluator.cmdStart[i];
    const end = evaluator.cmdEnd[i];
    ctx.beginPath();
    for (let k = start; k < end; k++) {
      const kind = kinds[k];
      const o = k * 6;
      if (kind === LOTTIE_CMD_MOVE) {
        ctx.moveTo(coords[o], coords[o + 1]);
      } else if (kind === LOTTIE_CMD_LINE) {
        ctx.lineTo(coords[o], coords[o + 1]);
      } else if (kind === LOTTIE_CMD_CUBIC) {
        ctx.bezierCurveTo(
          coords[o],
          coords[o + 1],
          coords[o + 2],
          coords[o + 3],
          coords[o + 4],
          coords[o + 5],
        );
      } else if (kind === LOTTIE_CMD_CLOSE) {
        ctx.closePath();
      }
    }

    const cssColor = argbToCss(evaluator.cmdArgb[i]);
    if (evaluator.cmdIsStroke[i] !== 0) {
      ctx.strokeStyle = cssColor;
      ctx.lineWidth = evaluator.cmdStrokeWidth[i];
      ctx.lineCap = capToCss(evaluator.cmdCap[i]);
      ctx.lineJoin = joinToCss(evaluator.cmdJoin[i]);
      ctx.miterLimit = evaluator.cmdMiter[i];
      ctx.stroke();
    } else {
      ctx.fillStyle = cssColor;
      ctx.fill(evaluator.cmdEvenOdd[i] !== 0 ? 'evenodd' : 'nonzero');
    }
  }
}

export interface NvLottieCanvasPlayerOptions {
  config?: Partial<LottiePlaybackConfig>;
  onComplete?: (frame: number) => void;
  respectReducedMotion?: boolean;
}

/**
 * Self-contained zero-alloc Canvas2D Lottie player with 0 Hz idle `requestAnimationFrame`
 * scheduling and `prefers-reduced-motion` support.
 */
export class NvLottieCanvasPlayer {
  readonly header: LottieHeader = new LottieHeader();
  readonly playback: LottiePlayback = new LottiePlayback();
  readonly evaluator: LottieEvaluator = new LottieEvaluator();
  readonly config: LottiePlaybackConfig;

  private readonly canvas: HTMLCanvasElement;
  private readonly ctx: CanvasRenderingContext2D | null;
  private readonly respectReducedMotion: boolean;
  private onComplete?: (frame: number) => void;
  private words: Uint32Array | null = null;
  private rafId = 0;
  private lastTsMs: number | null = null;
  private backingW = 0;
  private backingH = 0;
  private disposed = false;
  private mediaQuery: MediaQueryList | null = null;
  private readonly onMediaChange = (): void => {
    this.syncAndRender(0.0);
  };
  private readonly onRaf = (tsMs: number): void => {
    this.rafId = 0;
    if (this.disposed || !this.words) return;
    const dtSec =
      this.lastTsMs !== null && tsMs >= this.lastTsMs
        ? (tsMs - this.lastTsMs) * 0.001
        : 1.0 / 60.0;
    this.lastTsMs = tsMs;
    this.syncAndRender(dtSec);
  };

  constructor(canvas: HTMLCanvasElement, options: NvLottieCanvasPlayerOptions = {}) {
    this.canvas = canvas;
    this.ctx = canvas.getContext('2d');
    this.config = sanitizeLottieConfig(options.config ?? {});
    this.onComplete = options.onComplete;
    this.respectReducedMotion = options.respectReducedMotion ?? true;
    if (
      this.respectReducedMotion &&
      typeof window !== 'undefined' &&
      typeof window.matchMedia === 'function'
    ) {
      try {
        this.mediaQuery = window.matchMedia('(prefers-reduced-motion: reduce)');
        this.mediaQuery.addEventListener?.('change', this.onMediaChange);
      } catch {
        this.mediaQuery = null;
      }
    }
  }

  get hasAsset(): boolean {
    return this.words !== null;
  }

  get isScheduled(): boolean {
    return this.rafId !== 0;
  }

  setOnComplete(cb?: (frame: number) => void): void {
    this.onComplete = cb;
  }

  setAsset(asset: Uint8Array | Uint32Array | null): boolean {
    if (asset === null) {
      this.words = null;
      this.disarmRaf();
      this.clearCanvas();
      return true;
    }
    const words = asset instanceof Uint32Array ? asset : LottieHeader.decodeWords(asset);
    if (!words || !this.header.parse(words)) {
      this.words = null;
      this.disarmRaf();
      return false;
    }
    this.words = words;
    this.lastTsMs = null;
    this.syncAndRender(0.0);
    return true;
  }

  setConfig(partial: Partial<LottiePlaybackConfig>): void {
    sanitizeLottieConfig(partial, this.config);
    if (this.words) {
      this.syncAndRender(0.0);
    }
  }

  play(): void {
    this.setConfig({ playing: true, progress: -1.0 });
  }

  pause(): void {
    this.setConfig({ playing: false });
  }

  restart(): void {
    this.setConfig({
      playing: true,
      progress: -1.0,
      playSeq: (this.config.playSeq + 1) >>> 0,
    });
  }

  seek(progress: number): void {
    this.setConfig({ progress });
  }

  renderNow(): void {
    if (this.words) {
      this.syncAndRender(0.0);
    }
  }

  dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    this.disarmRaf();
    this.mediaQuery?.removeEventListener?.('change', this.onMediaChange);
    this.mediaQuery = null;
    this.words = null;
  }

  private effectiveReducedMotion(): boolean {
    if (!this.respectReducedMotion) return false;
    return this.mediaQuery ? this.mediaQuery.matches : prefersReducedMotionMedia();
  }

  private syncAndRender(dtSec: number): void {
    if (this.disposed || !this.words) return;
    const reduced = this.effectiveReducedMotion();
    this.playback.step(this.config, this.header, dtSec, reduced);
    this.evaluator.evaluateFrame(this.words, this.header, this.playback.frame);
    this.drawCurrent();

    if (this.playback.justCompleted && this.onComplete) {
      this.onComplete(this.playback.frame);
    }

    if (this.playback.wantsTick(this.config, this.header, reduced)) {
      this.armRaf();
    } else {
      this.lastTsMs = null;
      this.disarmRaf();
    }
  }

  private drawCurrent(): void {
    if (!this.ctx) return;
    const dpr =
      typeof window !== 'undefined' &&
      Number.isFinite(window.devicePixelRatio) &&
      window.devicePixelRatio > 0
        ? lottieClamp(window.devicePixelRatio, 1.0, 4.0)
        : 1.0;
    const cssW =
      this.canvas.clientWidth > 0.5
        ? this.canvas.clientWidth
        : this.canvas.parentElement && this.canvas.parentElement.clientWidth > 0.5
          ? this.canvas.parentElement.clientWidth
          : this.header.width || 160;
    const cssH =
      this.canvas.clientHeight > 0.5
        ? this.canvas.clientHeight
        : this.canvas.parentElement && this.canvas.parentElement.clientHeight > 0.5
          ? this.canvas.parentElement.clientHeight
          : this.header.height || 160;
    const bw = Math.max(1, Math.round(cssW * dpr));
    const bh = Math.max(1, Math.round(cssH * dpr));
    if (this.backingW !== bw || this.backingH !== bh) {
      this.canvas.width = bw;
      this.canvas.height = bh;
      this.backingW = bw;
      this.backingH = bh;
    }
    renderLottieToCanvas2D(
      this.ctx,
      this.evaluator,
      this.header,
      cssW,
      cssH,
      dpr,
      this.config.fit,
    );
  }

  private clearCanvas(): void {
    if (!this.ctx) return;
    this.ctx.setTransform(1, 0, 0, 1, 0, 0);
    this.ctx.clearRect(0, 0, this.canvas.width, this.canvas.height);
  }

  private armRaf(): void {
    if (this.rafId !== 0 || this.disposed) return;
    if (typeof requestAnimationFrame !== 'function') return;
    this.rafId = requestAnimationFrame(this.onRaf);
  }

  private disarmRaf(): void {
    if (this.rafId !== 0) {
      if (typeof cancelAnimationFrame === 'function') {
        cancelAnimationFrame(this.rafId);
      }
      this.rafId = 0;
    }
  }
}
