import { NvParticlesPolicy } from '../ts/nv_particles_policy.generated.ts';
import {
  NvEmissionMode,
  NvEmitterShape,
  NvParticleShape,
} from '../ts/nv_particles_tables.generated.ts';

export { NvEmissionMode, NvEmitterShape, NvParticleShape, NvParticlesPolicy };

export type ParticleShapeValue = (typeof NvParticleShape)[keyof typeof NvParticleShape];
export type EmitterShapeValue = (typeof NvEmitterShape)[keyof typeof NvEmitterShape];
export type EmissionModeValue = (typeof NvEmissionMode)[keyof typeof NvEmissionMode];

/** Built-in particle emitter presets matching Rust `ParticleSpec`. */
export type NvParticlesPreset = 'confetti' | 'sparkles' | 'celebrationBurst' | 'coinBurst';

/** Partial input accepted by {@link sanitizeParticlesProps}. */
export interface ParticlesPropsInput {
  shape?: ParticleShapeValue;
  emitterShape?: EmitterShapeValue;
  mode?: EmissionModeValue;
  flags?: number;
  reducedMotion?: boolean;
  paused?: boolean;
  clipToBounds?: boolean;
  burstSeq?: number;
  count?: number;
  birthRate?: number;
  lifetimeMs?: number;
  velocity?: number;
  spreadDeg?: number;
  directionDeg?: number;
  gravity?: number;
  drag?: number;
  spinSpeedDeg?: number;
  scale?: number;
  originX?: number;
  originY?: number;
  paletteLen?: number;
  palette?: readonly number[] | Uint32Array;
}

/** Sanitized, finite emitter configuration backed by single-source {@link NvParticlesPolicy}. */
export interface ParticlesProps {
  readonly shape: ParticleShapeValue;
  readonly emitterShape: EmitterShapeValue;
  readonly mode: EmissionModeValue;
  readonly flags: number;
  readonly burstSeq: number;
  readonly count: number;
  readonly birthRate: number;
  readonly lifetimeS: number;
  readonly velocity: number;
  readonly spreadRad: number;
  readonly directionRad: number;
  readonly gravity: number;
  readonly drag: number;
  readonly spinSpeedRad: number;
  readonly scale: number;
  readonly originX: number;
  readonly originY: number;
  readonly paletteLen: number;
  readonly palette: Uint32Array;
}

const DEG_TO_RAD = Math.PI / 180;
const TWO_PI = Math.PI * 2;
const MAX_DT_S = NvParticlesPolicy.particlesMaxDtMs * 0.001;
const BASE_SIZE_PX = NvParticlesPolicy.particlesBaseSizePx;

function clampFinite(v: number | undefined, lo: number, hi: number, fallback: number): number {
  if (v === undefined || !Number.isFinite(v)) return fallback;
  return v < lo ? lo : v > hi ? hi : v;
}

function toPalette(raw: readonly number[] | Uint32Array | undefined): Uint32Array {
  const maxColors = NvParticlesPolicy.particlesMaxPaletteColors;
  const out = new Uint32Array(maxColors);
  const src = raw && raw.length > 0 ? raw : NvParticlesPolicy.particlesConfettiPaletteRgba;
  for (let i = 0; i < maxColors; i++) {
    out[i] = (src[i] ?? src[0] ?? 0xffffffff) >>> 0;
  }
  return out;
}

export function confettiPalette(): Uint32Array {
  return toPalette(NvParticlesPolicy.particlesConfettiPaletteRgba);
}

export function sparklePalette(): Uint32Array {
  return toPalette(NvParticlesPolicy.particlesSparklePaletteRgba);
}

export function coinPalette(): Uint32Array {
  return toPalette(NvParticlesPolicy.particlesCoinPaletteRgba);
}

export function isReducedMotion(props: ParticlesProps): boolean {
  return (props.flags & NvParticlesPolicy.particlesFlagReducedMotion) !== 0;
}

export function isPaused(props: ParticlesProps): boolean {
  return (props.flags & NvParticlesPolicy.particlesFlagPaused) !== 0;
}

export function clipsToBounds(props: ParticlesProps): boolean {
  return (props.flags & NvParticlesPolicy.particlesFlagClipToBounds) !== 0;
}

export function sanitizeParticlesProps(input: ParticlesPropsInput = {}): ParticlesProps {
  let flags = (input.flags ?? 0) | 0;
  if (input.reducedMotion === true) flags |= NvParticlesPolicy.particlesFlagReducedMotion;
  else if (input.reducedMotion === false) flags &= ~NvParticlesPolicy.particlesFlagReducedMotion;
  if (input.paused === true) flags |= NvParticlesPolicy.particlesFlagPaused;
  else if (input.paused === false) flags &= ~NvParticlesPolicy.particlesFlagPaused;
  if (input.clipToBounds === true) flags |= NvParticlesPolicy.particlesFlagClipToBounds;
  else if (input.clipToBounds === false) flags &= ~NvParticlesPolicy.particlesFlagClipToBounds;

  const rawCount = Math.trunc(input.count ?? NvParticlesPolicy.particlesDefaultCount);
  const count = Math.max(
    1,
    Math.min(NvParticlesPolicy.particlesMaxPoolCapacity, rawCount > 0 ? rawCount : NvParticlesPolicy.particlesDefaultCount),
  );
  const rawLife = Math.trunc(input.lifetimeMs ?? NvParticlesPolicy.particlesDefaultLifetimeMs);
  const lifeMs = Math.max(100, Math.min(15_000, rawLife > 0 ? rawLife : NvParticlesPolicy.particlesDefaultLifetimeMs));
  const spreadDeg = clampFinite(input.spreadDeg, 0, 360, NvParticlesPolicy.particlesDefaultSpreadDeg);
  const dirDeg = input.directionDeg !== undefined && Number.isFinite(input.directionDeg) ? input.directionDeg : -90;
  const spinDeg = clampFinite(input.spinSpeedDeg, 0, 2160, NvParticlesPolicy.particlesDefaultSpinDeg);
  const pal = toPalette(input.palette);
  const rawPalLen = Math.trunc(input.paletteLen ?? (input.palette ? input.palette.length : NvParticlesPolicy.particlesMaxPaletteColors));
  const paletteLen = Math.max(1, Math.min(NvParticlesPolicy.particlesMaxPaletteColors, rawPalLen));

  return {
    shape: input.shape ?? NvParticleShape.CONFETTI,
    emitterShape: input.emitterShape ?? NvEmitterShape.POINT,
    mode: input.mode ?? NvEmissionMode.BURST,
    flags,
    burstSeq: Math.max(0, Math.trunc(input.burstSeq ?? 0)) >>> 0,
    count,
    birthRate: clampFinite(input.birthRate, 0, 512, NvParticlesPolicy.particlesDefaultBirthRate),
    lifetimeS: lifeMs * 0.001,
    velocity: clampFinite(input.velocity, 0, 2400, NvParticlesPolicy.particlesDefaultVelocityPx),
    spreadRad: spreadDeg * DEG_TO_RAD,
    directionRad: dirDeg * DEG_TO_RAD,
    gravity: clampFinite(input.gravity, -2000, 4000, NvParticlesPolicy.particlesDefaultGravityPx),
    drag: clampFinite(input.drag, 0, 12, NvParticlesPolicy.particlesDefaultDragPct / 100),
    spinSpeedRad: spinDeg * DEG_TO_RAD,
    scale: clampFinite(input.scale, 0.2, 6, NvParticlesPolicy.particlesDefaultScalePct / 100),
    originX: clampFinite(input.originX, 0, 1, 0.5),
    originY: clampFinite(input.originY, 0, 1, 0.5),
    paletteLen,
    palette: pal,
  };
}

export function confettiProps(overrides: ParticlesPropsInput = {}): ParticlesProps {
  return sanitizeParticlesProps({
    shape: NvParticleShape.CONFETTI,
    emitterShape: NvEmitterShape.LINE,
    mode: NvEmissionMode.BURST,
    count: 72,
    birthRate: 28,
    lifetimeMs: 1700,
    velocity: 380,
    spreadDeg: 72,
    directionDeg: -90,
    gravity: 460,
    drag: 1.35,
    spinSpeedDeg: 300,
    scale: 1.05,
    originX: 0.5,
    originY: 0.72,
    palette: NvParticlesPolicy.particlesConfettiPaletteRgba,
    ...overrides,
  });
}

export function sparklesProps(overrides: ParticlesPropsInput = {}): ParticlesProps {
  return sanitizeParticlesProps({
    shape: NvParticleShape.SPARKLE,
    emitterShape: NvEmitterShape.CIRCLE,
    mode: NvEmissionMode.BURST,
    count: 48,
    birthRate: 20,
    lifetimeMs: 1250,
    velocity: 110,
    spreadDeg: 360,
    directionDeg: -90,
    gravity: -25,
    drag: 1.8,
    spinSpeedDeg: 140,
    scale: 1.15,
    originX: 0.5,
    originY: 0.5,
    palette: NvParticlesPolicy.particlesSparklePaletteRgba,
    ...overrides,
  });
}

export function celebrationBurstProps(overrides: ParticlesPropsInput = {}): ParticlesProps {
  return sanitizeParticlesProps({
    shape: NvParticleShape.STAR,
    emitterShape: NvEmitterShape.POINT,
    mode: NvEmissionMode.BURST,
    count: 96,
    birthRate: 36,
    lifetimeMs: 1600,
    velocity: 340,
    spreadDeg: 360,
    directionDeg: -90,
    gravity: 300,
    drag: 1.1,
    spinSpeedDeg: 260,
    scale: 1.1,
    originX: 0.5,
    originY: 0.48,
    palette: NvParticlesPolicy.particlesConfettiPaletteRgba,
    ...overrides,
  });
}

export function coinBurstProps(overrides: ParticlesPropsInput = {}): ParticlesProps {
  return sanitizeParticlesProps({
    shape: NvParticleShape.CIRCLE,
    emitterShape: NvEmitterShape.POINT,
    mode: NvEmissionMode.BURST,
    count: 40,
    birthRate: 18,
    lifetimeMs: 1450,
    velocity: 420,
    spreadDeg: 56,
    directionDeg: -90,
    gravity: 680,
    drag: 0.65,
    spinSpeedDeg: 220,
    scale: 1.15,
    originX: 0.5,
    originY: 0.75,
    palette: NvParticlesPolicy.particlesCoinPaletteRgba,
    ...overrides,
  });
}

export function presetProps(preset: NvParticlesPreset, overrides: ParticlesPropsInput = {}): ParticlesProps {
  switch (preset) {
    case 'confetti':
      return confettiProps(overrides);
    case 'sparkles':
      return sparklesProps(overrides);
    case 'celebrationBurst':
      return celebrationBurstProps(overrides);
    case 'coinBurst':
      return coinBurstProps(overrides);
  }
}

/**
 * Fixed-capacity (`512`) Structure-of-Arrays zero-allocation particle simulation pool.
 * All particle state lives in preallocated TypedArrays.
 */
export class ParticlePool {
  static readonly CAPACITY = NvParticlesPolicy.particlesMaxPoolCapacity;

  readonly x = new Float32Array(ParticlePool.CAPACITY);
  readonly y = new Float32Array(ParticlePool.CAPACITY);
  readonly vx = new Float32Array(ParticlePool.CAPACITY);
  readonly vy = new Float32Array(ParticlePool.CAPACITY);
  readonly age = new Float32Array(ParticlePool.CAPACITY);
  readonly maxAge = new Float32Array(ParticlePool.CAPACITY);
  readonly rotation = new Float32Array(ParticlePool.CAPACITY);
  readonly angularVel = new Float32Array(ParticlePool.CAPACITY);
  readonly tumblePhase = new Float32Array(ParticlePool.CAPACITY);
  readonly tumbleVel = new Float32Array(ParticlePool.CAPACITY);
  readonly size = new Float32Array(ParticlePool.CAPACITY);
  readonly shape = new Uint8Array(ParticlePool.CAPACITY);
  readonly reduced = new Uint8Array(ParticlePool.CAPACITY);
  readonly color = new Uint32Array(ParticlePool.CAPACITY);

  private readonly salt: number;
  private rng: number;
  private active = 0;
  private lastBurst = 0;
  private streamAcc = 0;
  private streaming = false;
  private paused = false;

  constructor(salt = 0) {
    this.salt = salt >>> 0;
    const init = ((this.salt ^ 0x9e3779b9) | 1) >>> 0;
    this.rng = init === 0 ? 1 : init;
  }

  get activeCount(): number {
    return this.active;
  }

  get lastBurstSeq(): number {
    return this.lastBurst;
  }

  /** `false` when zero particles are live and streaming is inactive/paused (0 Hz at rest). */
  get isActive(): boolean {
    return !this.paused && (this.active > 0 || this.streaming);
  }

  reset(): void {
    this.active = 0;
    this.lastBurst = 0;
    this.streamAcc = 0;
    this.streaming = false;
    this.paused = false;
  }

  progressAt(i: number): number {
    const m = this.maxAge[i] ?? 0;
    if (m <= 0) return 1;
    const t = (this.age[i] ?? 0) / m;
    return t < 0 ? 0 : t > 1 ? 1 : t;
  }

  alphaAt(i: number): number {
    const t = this.progressAt(i);
    if ((this.reduced[i] ?? 0) !== 0) {
      const s = Math.sin(t * Math.PI);
      return (s < 0 ? 0 : s > 1 ? 1 : s) * 0.92;
    }
    const fadeIn = t < 0.08 ? t / 0.08 : 1;
    let fadeOut = 1;
    if (t > 0.65) {
      const u = Math.max(0, Math.min(1, (t - 0.65) / 0.35));
      const inv = 1 - u;
      fadeOut = inv * inv;
    }
    return Math.max(0, Math.min(1, fadeIn * fadeOut));
  }

  lifeScaleAt(i: number): number {
    const t = this.progressAt(i);
    if ((this.reduced[i] ?? 0) !== 0) {
      return 0.55 + 0.5 * Math.max(0, Math.sin(t * Math.PI));
    }
    const pop = t < 0.1 ? t / 0.1 : 1;
    return Math.max(0.1, (0.5 + 0.5 * pop) * (1 - 0.25 * t * t));
  }

  tumbleScaleXAt(i: number): number {
    if ((this.reduced[i] ?? 0) !== 0 || this.shape[i] !== NvParticleShape.CONFETTI) {
      return 1;
    }
    return Math.max(0.15, Math.abs(Math.cos(this.tumblePhase[i] ?? 0)));
  }

  syncConfig(props: ParticlesProps, width: number, height: number, forceReducedMotion = false): boolean {
    this.paused = isPaused(props);
    this.streaming = props.mode === NvEmissionMode.STREAM && props.birthRate > 0;
    let bursted = false;
    if (props.burstSeq !== this.lastBurst) {
      if (props.burstSeq > this.lastBurst && props.burstSeq > 0) {
        this.spawnBurst(props, width, height, forceReducedMotion);
        bursted = true;
      }
      this.lastBurst = props.burstSeq;
    }
    return bursted;
  }

  spawnBurst(props: ParticlesProps, width: number, height: number, forceReducedMotion = false): void {
    if (!Number.isFinite(width) || !Number.isFinite(height) || width <= 0 || height <= 0) return;
    const seed = ((Math.imul(props.burstSeq, 0x45d9f3b) ^ this.salt ^ 0x9e3779b9) | 1) >>> 0;
    this.rng = seed === 0 ? 1 : seed;
    const reduced = isReducedMotion(props) || forceReducedMotion;
    let target = props.count;
    if (reduced && target > NvParticlesPolicy.particlesReducedMotionMaxCount) {
      target = NvParticlesPolicy.particlesReducedMotionMaxCount;
    }
    if (target > ParticlePool.CAPACITY) target = ParticlePool.CAPACITY;
    for (let i = 0; i < target; i++) {
      this.spawnOne(props, width, height, i, reduced);
    }
  }

  step(props: ParticlesProps, dtS: number, width: number, height: number, forceReducedMotion = false): boolean {
    this.paused = isPaused(props);
    this.streaming = props.mode === NvEmissionMode.STREAM && props.birthRate > 0;
    if (this.paused) return false;
    const dt = Number.isFinite(dtS) && dtS > 0 ? Math.min(dtS, MAX_DT_S) : 0;
    const reduced = isReducedMotion(props) || forceReducedMotion;

    if (dt > 0) {
      if (this.streaming && width > 0 && height > 0) {
        const rate = reduced ? Math.min(props.birthRate, 8) : props.birthRate;
        this.streamAcc += rate * dt;
        const n = Math.min(Math.floor(this.streamAcc), 32);
        if (n > 0) {
          this.streamAcc -= n;
          for (let i = 0; i < n; i++) this.spawnOne(props, width, height, i, reduced);
        }
      } else {
        this.streamAcc = 0;
      }

      const damp = props.drag > 0 ? Math.exp(-props.drag * dt) : 1;
      const gravDt = props.gravity * dt;
      let i = 0;
      while (i < this.active) {
        const nextAge = (this.age[i] ?? 0) + dt;
        this.age[i] = nextAge;
        if (nextAge >= (this.maxAge[i] ?? 0)) {
          this.active -= 1;
          if (i < this.active) this.copySlot(this.active, i);
          continue;
        }
        if ((this.reduced[i] ?? 0) === 0) {
          const nvx = (this.vx[i] ?? 0) * damp;
          const nvy = (this.vy[i] ?? 0) * damp + gravDt;
          this.vx[i] = nvx;
          this.vy[i] = nvy;
          this.x[i] = (this.x[i] ?? 0) + nvx * dt;
          this.y[i] = (this.y[i] ?? 0) + nvy * dt;
          this.rotation[i] = (this.rotation[i] ?? 0) + (this.angularVel[i] ?? 0) * dt;
          this.tumblePhase[i] = (this.tumblePhase[i] ?? 0) + (this.tumbleVel[i] ?? 0) * dt;
        } else {
          this.rotation[i] = (this.rotation[i] ?? 0) + (this.angularVel[i] ?? 0) * dt * 0.15;
        }
        i += 1;
      }
    }
    return this.isActive;
  }

  private nextU32(): number {
    let s = this.rng | 0;
    s ^= s << 13;
    s ^= s >>> 17;
    s ^= s << 5;
    this.rng = s === 0 ? 1 : s >>> 0;
    return this.rng;
  }

  private nextUnit(): number {
    return (this.nextU32() & 0xffffff) / 16_777_216;
  }

  private nextSigned(): number {
    return this.nextUnit() * 2 - 1;
  }

  private copySlot(from: number, to: number): void {
    this.x[to] = this.x[from] ?? 0;
    this.y[to] = this.y[from] ?? 0;
    this.vx[to] = this.vx[from] ?? 0;
    this.vy[to] = this.vy[from] ?? 0;
    this.age[to] = this.age[from] ?? 0;
    this.maxAge[to] = this.maxAge[from] ?? 0;
    this.rotation[to] = this.rotation[from] ?? 0;
    this.angularVel[to] = this.angularVel[from] ?? 0;
    this.tumblePhase[to] = this.tumblePhase[from] ?? 0;
    this.tumbleVel[to] = this.tumbleVel[from] ?? 0;
    this.size[to] = this.size[from] ?? 0;
    this.shape[to] = this.shape[from] ?? 0;
    this.reduced[to] = this.reduced[from] ?? 0;
    this.color[to] = this.color[from] ?? 0;
  }

  private spawnOne(props: ParticlesProps, w: number, h: number, idx: number, reduced: boolean): void {
    let slot: number;
    if (this.active < ParticlePool.CAPACITY) {
      slot = this.active++;
    } else {
      slot = 0;
      let maxP = -1;
      for (let k = 0; k < this.active; k++) {
        const p = this.progressAt(k);
        if (p > maxP) {
          maxP = p;
          slot = k;
        }
      }
    }

    let px = props.originX * w;
    let py = props.originY * h;
    if (reduced) {
      px = (0.12 + this.nextUnit() * 0.76) * w;
      py = (0.14 + this.nextUnit() * 0.72) * h;
    } else if (props.emitterShape === NvEmitterShape.LINE) {
      px += this.nextSigned() * (w * 0.4);
    } else if (props.emitterShape === NvEmitterShape.RECT) {
      px = this.nextUnit() * w;
      py = this.nextUnit() * h;
    } else if (props.emitterShape === NvEmitterShape.CIRCLE) {
      const r = Math.min(w, h) * 0.35 * Math.sqrt(this.nextUnit());
      const th = this.nextUnit() * TWO_PI;
      px += Math.cos(th) * r;
      py += Math.sin(th) * r;
    }

    let pvx = 0;
    let pvy = 0;
    if (!reduced) {
      const angle = props.directionRad + this.nextSigned() * (props.spreadRad * 0.5);
      const speed = props.velocity * (0.55 + this.nextUnit() * 0.75);
      pvx = Math.cos(angle) * speed;
      pvy = Math.sin(angle) * speed;
    }

    const life = Math.max(0.12, props.lifetimeS * (0.72 + this.nextUnit() * 0.56));
    const sz = BASE_SIZE_PX * props.scale * (0.7 + this.nextUnit() * 0.65);
    const c = props.palette[(idx + (this.nextU32() >>> 0)) % props.paletteLen] ?? 0xffffffff;

    this.x[slot] = px;
    this.y[slot] = py;
    this.vx[slot] = pvx;
    this.vy[slot] = pvy;
    this.age[slot] = 0;
    this.maxAge[slot] = life;
    this.rotation[slot] = this.nextUnit() * TWO_PI;
    this.angularVel[slot] = this.nextSigned() * props.spinSpeedRad * 1.4;
    this.tumblePhase[slot] = this.nextUnit() * TWO_PI;
    this.tumbleVel[slot] = (0.6 + this.nextUnit() * 1.2) * Math.max(props.spinSpeedRad, 3.5);
    this.size[slot] = sz;
    this.shape[slot] = reduced ? NvParticleShape.SPARKLE : props.shape;
    this.reduced[slot] = reduced ? 1 : 0;
    this.color[slot] = c;
  }
}
