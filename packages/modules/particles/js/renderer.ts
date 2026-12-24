import {
  NvEmissionMode,
  NvParticleShape,
  ParticlePool,
  clipsToBounds,
  confettiProps,
  isPaused,
  sanitizeParticlesProps,
  type ParticlesProps,
  type ParticlesPropsInput,
} from './pool.ts';

function drawPolygon(
  ctx: CanvasRenderingContext2D,
  points: number,
  outer: number,
  inner: number,
  startAngle: number,
): void {
  const total = points * 2;
  const step = Math.PI / points;
  ctx.beginPath();
  for (let i = 0; i < total; i++) {
    const rad = i % 2 === 0 ? outer : inner;
    const th = startAngle + i * step;
    const px = Math.cos(th) * rad;
    const py = Math.sin(th) * rad;
    if (i === 0) ctx.moveTo(px, py);
    else ctx.lineTo(px, py);
  }
  ctx.closePath();
  ctx.fill();
}

/** Paints active particles from {@link ParticlePool} onto a Canvas2D context. */
export function paintParticlePool(
  ctx: CanvasRenderingContext2D,
  pool: ParticlePool,
  width: number,
  height: number,
  clip: boolean,
): void {
  ctx.clearRect(0, 0, width, height);
  const count = pool.activeCount;
  if (count === 0) return;

  ctx.save();
  if (clip) {
    ctx.beginPath();
    ctx.rect(0, 0, width, height);
    ctx.clip();
  }

  for (let i = 0; i < count; i++) {
    const packed = pool.color[i] ?? 0;
    const baseA = ((packed >>> 24) & 0xff) / 255;
    const alpha = pool.alphaAt(i) * baseA;
    if (alpha <= 0.004) continue;
    const sz = (pool.size[i] ?? 0) * pool.lifeScaleAt(i);
    if (sz <= 0.25) continue;

    const r = packed & 0xff;
    const g = (packed >>> 8) & 0xff;
    const b = (packed >>> 16) & 0xff;

    ctx.save();
    ctx.translate(pool.x[i] ?? 0, pool.y[i] ?? 0);
    ctx.rotate(pool.rotation[i] ?? 0);

    const sh = pool.shape[i];
    if (sh === NvParticleShape.CONFETTI) {
      const tumble = pool.tumbleScaleXAt(i);
      const shade = 0.72 + 0.28 * tumble;
      ctx.fillStyle = `rgba(${Math.round(r * shade)},${Math.round(g * shade)},${Math.round(b * shade)},${alpha})`;
      const hw = sz * 0.34 * tumble;
      const hh = sz * 0.62;
      ctx.fillRect(-hw, -hh, hw * 2, hh * 2);
    } else if (sh === NvParticleShape.CIRCLE) {
      ctx.fillStyle = `rgba(${r},${g},${b},${alpha})`;
      const rad = sz * 0.5;
      ctx.beginPath();
      ctx.arc(0, 0, rad, 0, Math.PI * 2);
      ctx.fill();
      if (rad >= 3) {
        ctx.fillStyle = `rgba(255,255,255,${alpha * 0.45})`;
        ctx.beginPath();
        ctx.arc(-rad * 0.28, -rad * 0.28, rad * 0.25, 0, Math.PI * 2);
        ctx.fill();
      }
    } else if (sh === NvParticleShape.STAR) {
      ctx.fillStyle = `rgba(${r},${g},${b},${alpha})`;
      drawPolygon(ctx, 5, sz * 0.62, sz * 0.62 * 0.42, -Math.PI * 0.5);
    } else if (sh === NvParticleShape.SPARKLE) {
      ctx.fillStyle = `rgba(${r},${g},${b},${alpha})`;
      const outer = sz * 0.68;
      const inner = outer * 0.22;
      drawPolygon(ctx, 4, outer, inner, 0);
      ctx.fillStyle = `rgba(255,255,255,${alpha * 0.7})`;
      ctx.beginPath();
      ctx.arc(0, 0, inner * 0.85, 0, Math.PI * 2);
      ctx.fill();
    } else {
      ctx.strokeStyle = `rgba(${r},${g},${b},${alpha})`;
      ctx.lineWidth = Math.max(1.5, sz * 0.18);
      ctx.beginPath();
      ctx.arc(0, 0, sz * 0.52, 0, Math.PI * 2);
      ctx.stroke();
    }

    ctx.restore();
  }

  ctx.restore();
}

export interface ParticlesPlayerOptions {
  canvas?: HTMLCanvasElement | null;
  props?: ParticlesProps | ParticlesPropsInput;
  salt?: number;
  width?: number;
  height?: number;
  onBurstComplete?: () => void;
  /** Disable `requestAnimationFrame` scheduling for headless/deterministic stepping. */
  autoSchedule?: boolean;
}

function prefersReducedMotion(): boolean {
  if (typeof globalThis.matchMedia !== 'function') return false;
  return globalThis.matchMedia('(prefers-reduced-motion: reduce)').matches;
}

/**
 * Standalone Canvas2D particle player with DPR scaling, `prefers-reduced-motion` support,
 * and on-demand `requestAnimationFrame` scheduling (0 Hz idle when bursts finish).
 */
export class ParticlesPlayer {
  private readonly pool: ParticlePool;
  private canvas: HTMLCanvasElement | null;
  private ctx: CanvasRenderingContext2D | null = null;
  private props: ParticlesProps;
  private width: number;
  private height: number;
  private rafId: number | null = null;
  private lastTsMs: number | null = null;
  private hadActiveBurst = false;
  private disposed = false;
  private readonly autoSchedule: boolean;
  onBurstComplete?: () => void;

  constructor(options: ParticlesPlayerOptions = {}) {
    this.pool = new ParticlePool(options.salt ?? 0);
    this.canvas = options.canvas ?? null;
    this.props = options.props
      ? 'lifetimeS' in options.props
        ? options.props
        : sanitizeParticlesProps(options.props)
      : confettiProps();
    this.width = options.width ?? 320;
    this.height = options.height ?? 200;
    this.onBurstComplete = options.onBurstComplete;
    this.autoSchedule = options.autoSchedule ?? true;

    if (this.canvas) {
      this.attachCanvas(this.canvas);
    }
    this.syncConfig();
  }

  get activeCount(): number {
    return this.pool.activeCount;
  }

  get isActive(): boolean {
    if (isPaused(this.props)) return false;
    return this.pool.isActive || (this.props.mode === NvEmissionMode.STREAM && this.props.birthRate > 0);
  }

  get isScheduled(): boolean {
    return this.rafId !== null;
  }

  get currentProps(): ParticlesProps {
    return this.props;
  }

  attachCanvas(canvas: HTMLCanvasElement): void {
    this.canvas = canvas;
    this.ctx = canvas.getContext('2d');
    this.resizeFromCanvas();
  }

  resize(width: number, height: number, dpr = typeof globalThis.devicePixelRatio === 'number' ? globalThis.devicePixelRatio : 1): void {
    if (!Number.isFinite(width) || !Number.isFinite(height) || width <= 0 || height <= 0) return;
    this.width = width;
    this.height = height;
    if (this.canvas) {
      const scale = Number.isFinite(dpr) && dpr > 0 ? dpr : 1;
      const bw = Math.max(1, Math.round(width * scale));
      const bh = Math.max(1, Math.round(height * scale));
      if (this.canvas.width !== bw) this.canvas.width = bw;
      if (this.canvas.height !== bh) this.canvas.height = bh;
      if (this.ctx) {
        this.ctx.setTransform(scale, 0, 0, scale, 0, 0);
      }
    }
  }

  resizeFromCanvas(): void {
    if (!this.canvas) return;
    const rect = typeof this.canvas.getBoundingClientRect === 'function'
      ? this.canvas.getBoundingClientRect()
      : { width: this.width, height: this.height };
    const w = rect.width > 0 ? rect.width : this.width;
    const h = rect.height > 0 ? rect.height : this.height;
    this.resize(w, h);
  }

  setProps(next: ParticlesProps | ParticlesPropsInput): void {
    this.props = 'lifetimeS' in next ? next : sanitizeParticlesProps(next);
    this.syncConfig();
  }

  fireBurst(): number {
    const nextSeq = Math.max(this.props.burstSeq, this.pool.lastBurstSeq) + 1;
    this.props = { ...this.props, burstSeq: nextSeq };
    this.syncConfig();
    return nextSeq;
  }

  reset(): void {
    this.cancelSchedule();
    this.pool.reset();
    this.hadActiveBurst = false;
    this.lastTsMs = null;
    if (this.ctx) {
      this.ctx.clearRect(0, 0, this.width, this.height);
    }
  }

  /** Steps simulation by `dtS` seconds and repaints canvas if attached. Returns `true` while active. */
  step(dtS: number): boolean {
    if (this.disposed) return false;
    const active = this.pool.step(this.props, dtS, this.width, this.height, prefersReducedMotion());
    if (this.ctx) {
      paintParticlePool(this.ctx, this.pool, this.width, this.height, clipsToBounds(this.props));
    }
    if (!active) {
      this.cancelSchedule();
      this.lastTsMs = null;
      if (
        this.hadActiveBurst &&
        !isPaused(this.props) &&
        this.props.mode === NvEmissionMode.BURST &&
        this.pool.activeCount === 0
      ) {
        this.hadActiveBurst = false;
        this.onBurstComplete?.();
      }
    }
    return active;
  }

  dispose(): void {
    this.disposed = true;
    this.cancelSchedule();
    this.pool.reset();
    this.ctx = null;
    this.canvas = null;
  }

  private syncConfig(): void {
    if (this.disposed) return;
    const bursted = this.pool.syncConfig(this.props, this.width, this.height, prefersReducedMotion());
    if (bursted) {
      this.lastTsMs = null;
      if (this.props.mode === NvEmissionMode.BURST) {
        this.hadActiveBurst = true;
      }
    }
    if (this.isActive) {
      this.scheduleNext();
    } else {
      this.cancelSchedule();
      if (this.ctx) {
        paintParticlePool(this.ctx, this.pool, this.width, this.height, clipsToBounds(this.props));
      }
    }
  }

  private scheduleNext(): void {
    if (!this.autoSchedule || this.disposed || this.rafId !== null) return;
    if (typeof globalThis.requestAnimationFrame !== 'function') return;
    this.rafId = globalThis.requestAnimationFrame((tsMs: number) => {
      this.rafId = null;
      if (this.disposed) return;
      const dtS = this.lastTsMs === null ? 0.016 : Math.max(0, (tsMs - this.lastTsMs) * 0.001);
      this.lastTsMs = tsMs;
      if (this.step(dtS)) {
        this.scheduleNext();
      }
    });
  }

  private cancelSchedule(): void {
    if (this.rafId !== null && typeof globalThis.cancelAnimationFrame === 'function') {
      globalThis.cancelAnimationFrame(this.rafId);
    }
    this.rafId = null;
  }
}
