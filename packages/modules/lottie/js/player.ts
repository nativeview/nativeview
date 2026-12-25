import { NvLottieFormatPolicy } from '../web/ts/nv_lottie_format_policy.generated.ts';
import { NvLottiePolicy } from '../web/ts/nv_lottie_policy.generated.ts';
import { NvLottieFit, NvLottieLoopMode } from '../ts/nv_lottie_tables.generated.ts';
import {
  LottieMattePool,
  renderLottieToCanvas2D,
  type MatteCanvasFactory,
} from './canvas_paint.ts';
import { LottieEvaluator } from './evaluator.ts';
import { lottieClamp, lottiePosMod } from './geometry.ts';
import {
  LottieHeader,
  LottieSlotOverridesView,
  findMarkerByName,
  parseLottieColor,
  resolveSlotOverrides,
  type LottieColorInput,
  type LottieColorRgba,
  type LottieMarker,
  type LottieSlotsInput,
} from './header.ts';

export * from './canvas_paint.ts';
export * from './evaluator.ts';
export * from './header.ts';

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
  tint: LottieColorRgba | null;
  slots: LottieSlotOverridesView | null;
  mirrorDirectional: boolean;
  inheritTextColor: boolean;
  rtl: boolean;
  marker: string | null;
}

export interface LottiePlaybackConfigInput {
  playing?: boolean;
  loopMode?: number;
  fit?: number;
  flags?: number;
  speed?: number;
  progress?: number;
  startFrame?: number;
  endFrame?: number;
  reducedMotionFrame?: number;
  playSeq?: number;
  tint?: LottieColorInput | null;
  slots?: LottieSlotsInput | null;
  mirrorDirectional?: boolean;
  inheritTextColor?: boolean;
  rtl?: boolean;
  marker?: string | null;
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
    tint: null,
    slots: null,
    mirrorDirectional: false,
    inheritTextColor: false,
    rtl: false,
    marker: null,
  };
}

export function sanitizeLottieConfig(
  input: LottiePlaybackConfigInput,
  target: LottiePlaybackConfig = defaultLottieConfig(),
): LottiePlaybackConfig {
  if (input.playing !== undefined) target.playing = Boolean(input.playing);
  if (input.loopMode !== undefined) target.loopMode = input.loopMode | 0;
  if (input.fit !== undefined) target.fit = input.fit | 0;
  if (input.flags !== undefined) {
    target.flags = input.flags >>> 0;
    if (input.mirrorDirectional === undefined) {
      target.mirrorDirectional =
        (target.flags & NvLottiePolicy.lottieFlagMirrorDirectional) !== 0;
    }
    if (input.inheritTextColor === undefined) {
      target.inheritTextColor =
        (target.flags & NvLottiePolicy.lottieFlagInheritTextColor) !== 0;
    }
  }
  if (input.mirrorDirectional !== undefined) {
    target.mirrorDirectional = Boolean(input.mirrorDirectional);
    if (target.mirrorDirectional) {
      target.flags |= NvLottiePolicy.lottieFlagMirrorDirectional;
    } else {
      target.flags &= ~NvLottiePolicy.lottieFlagMirrorDirectional;
    }
  }
  if (input.inheritTextColor !== undefined) {
    target.inheritTextColor = Boolean(input.inheritTextColor);
    if (target.inheritTextColor) {
      target.flags |= NvLottiePolicy.lottieFlagInheritTextColor;
    } else {
      target.flags &= ~NvLottiePolicy.lottieFlagInheritTextColor;
    }
  }
  if (input.rtl !== undefined) target.rtl = Boolean(input.rtl);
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
  if (input.tint !== undefined) target.tint = parseLottieColor(input.tint);
  if (input.slots !== undefined) target.slots = resolveSlotOverrides(input.slots);
  if (input.marker !== undefined) {
    target.marker = input.marker && input.marker.length > 0 ? input.marker : null;
  }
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

function resolveSegmentBounds(
  p: LottiePlaybackConfig,
  h: LottieHeader,
  words: Uint32Array | null | undefined,
  out2: Float32Array,
): void {
  const lo = h.inFrame < h.outFrame ? h.inFrame : h.outFrame;
  const hi = h.inFrame > h.outFrame ? h.inFrame : h.outFrame;
  let mStart = lo;
  let mEnd = hi;
  if (p.marker !== null && words) {
    const m = findMarkerByName(words, h, p.marker);
    if (m) {
      mStart = lottieClamp(m.time, lo, hi);
      mEnd = lottieClamp(m.endFrame, lo, hi);
    }
  }
  const rs = p.startFrame >= 0.0 ? lottieClamp(p.startFrame, lo, hi) : mStart;
  const re = p.endFrame >= 0.0 ? lottieClamp(p.endFrame, lo, hi) : mEnd;
  out2[0] = rs < re ? rs : re;
  out2[1] = rs > re ? rs : re;
}

const SEG_TMP = new Float32Array(2);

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
  private lastMarker: string | null = null;

  static posMod(x: number, m: number): number {
    return lottiePosMod(x, m);
  }

  wantsTick(
    p: LottiePlaybackConfig,
    h: LottieHeader,
    forceReducedMotion = false,
    words?: Uint32Array | null,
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
    resolveSegmentBounds(p, h, words, SEG_TMP);
    if (Math.abs(SEG_TMP[1] - SEG_TMP[0]) <= 1e-4) return false;
    if (
      p.loopMode === NvLottieLoopMode.ONCE &&
      this.initialized &&
      this.completed &&
      this.lastPlaySeq === p.playSeq &&
      this.lastHashLo === h.hashLo &&
      this.lastHashHi === h.hashHi &&
      this.lastMarker === p.marker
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
    words?: Uint32Array | null,
  ): void {
    this.justCompleted = false;
    resolveSegmentBounds(p, h, words, SEG_TMP);
    const segS = SEG_TMP[0];
    const segE = SEG_TMP[1];
    const span = segE > segS ? segE - segS : 0.0;

    if (
      !this.initialized ||
      this.lastHashLo !== h.hashLo ||
      this.lastHashHi !== h.hashHi ||
      this.lastPlaySeq !== p.playSeq ||
      this.lastMarker !== p.marker
    ) {
      this.initialized = true;
      this.lastHashLo = h.hashLo;
      this.lastHashHi = h.hashHi;
      this.lastPlaySeq = p.playSeq;
      this.lastMarker = p.marker;
      this.completed = false;
      this.pingDir = 1.0;
      this.frame = p.speed < 0.0 ? segE : segS;
    }

    if (forceReducedMotion || isReducedMotionFlag(p.flags)) {
      const lo = h.inFrame < h.outFrame ? h.inFrame : h.outFrame;
      const hi = h.inFrame > h.outFrame ? h.inFrame : h.outFrame;
      this.frame =
        p.reducedMotionFrame >= 0.0 ? lottieClamp(p.reducedMotionFrame, lo, hi) : segS;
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

export interface NvLottieCanvasPlayerOptions {
  config?: LottiePlaybackConfigInput;
  onComplete?: (frame: number) => void;
  respectReducedMotion?: boolean;
  createMatteCanvas?: MatteCanvasFactory;
}

/**
 * Self-contained zero-alloc Canvas2D Lottie player with 0 Hz idle `requestAnimationFrame`
 * scheduling, `prefers-reduced-motion`, property slots, markers, dashes, gradients, mattes, and RTL.
 */
export class NvLottieCanvasPlayer {
  readonly header: LottieHeader = new LottieHeader();
  readonly playback: LottiePlayback = new LottiePlayback();
  readonly evaluator: LottieEvaluator = new LottieEvaluator();
  readonly config: LottiePlaybackConfig;

  private readonly canvas: HTMLCanvasElement;
  private readonly ctx: CanvasRenderingContext2D | null;
  private readonly mattePool: LottieMattePool;
  private readonly respectReducedMotion: boolean;
  private readonly evalOpts: {
    slots: LottieSlotOverridesView | null;
    primaryColor: LottieColorRgba | null;
    mirrorX: boolean;
  } = { slots: null, primaryColor: null, mirrorX: false };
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
    this.mattePool = new LottieMattePool(options.createMatteCanvas);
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

  setConfig(partial: LottiePlaybackConfigInput): void {
    sanitizeLottieConfig(partial, this.config);
    if (this.words) this.syncAndRender(0.0);
  }

  setTint(tint: LottieColorInput | null): void {
    this.setConfig({ tint });
  }

  setSlots(slots: LottieSlotsInput | null): void {
    this.setConfig({ slots });
  }

  setMirrorDirectional(enabled: boolean): void {
    this.setConfig({ mirrorDirectional: enabled });
  }

  setRtl(rtl: boolean): void {
    this.setConfig({ rtl });
  }

  setMarker(marker: string | null): boolean {
    this.setConfig({ marker, startFrame: -1.0, endFrame: -1.0 });
    if (!marker || !this.words) return marker === null;
    return findMarkerByName(this.words, this.header, marker) !== null;
  }

  findMarker(name: string): LottieMarker | null {
    return this.words ? findMarkerByName(this.words, this.header, name) : null;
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
    if (this.words) this.syncAndRender(0.0);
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

  private effectiveMirrorX(): boolean {
    const mirror =
      this.config.mirrorDirectional ||
      (this.config.flags & NvLottiePolicy.lottieFlagMirrorDirectional) !== 0;
    if (!mirror) return false;
    if (this.config.rtl) return true;
    if (typeof this.canvas.dir === 'string' && this.canvas.dir.toLowerCase() === 'rtl') return true;
    if (typeof this.canvas.closest === 'function') {
      const dirEl = this.canvas.closest('[dir]');
      if (dirEl && dirEl.getAttribute('dir')?.toLowerCase() === 'rtl') return true;
    }
    if (typeof getComputedStyle === 'function' && typeof Element !== 'undefined' && this.canvas instanceof Element) {
      try {
        if (getComputedStyle(this.canvas).direction === 'rtl') return true;
      } catch {
        // ignore detached or mock elements
      }
    }
    return false;
  }

  private effectivePrimaryColor(): LottieColorRgba | null {
    if (this.config.tint !== null) return this.config.tint;
    const inherit =
      this.config.inheritTextColor ||
      (this.config.flags & NvLottiePolicy.lottieFlagInheritTextColor) !== 0;
    if (!inherit) return null;
    if (typeof getComputedStyle === 'function' && typeof Element !== 'undefined' && this.canvas instanceof Element) {
      try {
        return parseLottieColor(getComputedStyle(this.canvas).color);
      } catch {
        return null;
      }
    }
    return null;
  }

  private syncAndRender(dtSec: number): void {
    if (this.disposed || !this.words) return;
    const reduced = this.effectiveReducedMotion();
    this.playback.step(this.config, this.header, dtSec, reduced, this.words);
    this.evalOpts.slots = this.config.slots;
    this.evalOpts.primaryColor = this.effectivePrimaryColor();
    this.evalOpts.mirrorX = this.effectiveMirrorX();
    this.evaluator.evaluateFrame(this.words, this.header, this.playback.frame, this.evalOpts);
    this.drawCurrent();

    if (this.playback.justCompleted && this.onComplete) {
      this.onComplete(this.playback.frame);
    }

    if (this.playback.wantsTick(this.config, this.header, reduced, this.words)) {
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
      this.mattePool,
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
