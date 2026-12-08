const f32View = new DataView(new ArrayBuffer(4));

function toF32(v: number): number {
  const c = v === 0 ? 0 : v;
  f32View.setFloat32(0, c, true);
  const out = f32View.getFloat32(0, true);
  return out === 0 ? 0 : out;
}

function roundHalfAwayFromZero(x: number): number {
  return x >= 0 ? Math.floor(x + 0.5) : Math.ceil(x - 0.5);
}

export function encodeStepperValue(v: number): number {
  const c = v === 0 ? 0 : v;
  f32View.setFloat32(0, c, true);
  return f32View.getUint32(0, true);
}

export function decodeStepperValue(word: number): number | null {
  f32View.setUint32(0, word >>> 0, true);
  const v = f32View.getFloat32(0, true);
  if (!Number.isFinite(v)) return null;
  return v === 0 ? 0 : v;
}

export function normalizeStepperBounds(min: number, max: number): readonly [number, number] {
  const lo32 = toF32(min);
  const hi32 = toF32(max);
  if (!Number.isFinite(lo32) || !Number.isFinite(hi32)) return [0, 0];
  return [Math.min(lo32, hi32), Math.max(lo32, hi32)];
}

export function normalizeStepperStep(step: number): number {
  const st32 = toF32(step);
  return Number.isFinite(st32) && st32 > 0 ? st32 : 1;
}

export function clampStepperValue(value: number, min: number, max: number): number {
  const [lo, hi] = normalizeStepperBounds(min, max);
  const v32 = toF32(value);
  if (!Number.isFinite(v32) || hi <= lo) return lo;
  const clamped = v32 < lo ? lo : v32 > hi ? hi : v32;
  return clamped === 0 ? 0 : clamped;
}

export function stepStepperValue(
  current: number,
  min: number,
  max: number,
  step: number,
  wraps: boolean,
  deltaSteps: number,
): number | null {
  if (!Number.isFinite(deltaSteps)) return null;
  const delta = Math.trunc(deltaSteps);
  if (delta === 0) return null;
  const [lo, hi] = normalizeStepperBounds(min, max);
  if (hi <= lo) return null;
  const cur = clampStepperValue(current, lo, hi);
  const st = normalizeStepperStep(step);
  const span = hi - lo;
  const eps = Math.min(1e-5 * Math.max(st, 1e-6), span * 0.25);

  let target: number;
  if (Number.isFinite(span) && st >= span * 1e-7) {
    const kCur = (cur - lo) / st;
    const kRound = roundHalfAwayFromZero(kCur);
    target = Math.abs(kCur - kRound) <= 1e-4 ? lo + (kRound + delta) * st : cur + delta * st;
  } else {
    target = cur + delta * st;
  }

  const atHi = hi - cur <= eps;
  const atLo = cur - lo <= eps;
  let next64: number;
  if (delta > 0) {
    next64 = atHi ? (wraps ? lo : hi) : target >= hi - eps ? hi : Math.min(hi, Math.max(lo, target));
  } else {
    next64 = atLo ? (wraps ? hi : lo) : target <= lo + eps ? lo : Math.min(hi, Math.max(lo, target));
  }

  const next = toF32(next64);
  return next === cur ? null : next;
}

export function canDecrementStepper(
  current: number,
  min: number,
  max: number,
  wraps: boolean,
  disabled: boolean,
): boolean {
  if (disabled) return false;
  const [lo, hi] = normalizeStepperBounds(min, max);
  return hi > lo && (wraps || clampStepperValue(current, lo, hi) > lo);
}

export function canIncrementStepper(
  current: number,
  min: number,
  max: number,
  wraps: boolean,
  disabled: boolean,
): boolean {
  if (disabled) return false;
  const [lo, hi] = normalizeStepperBounds(min, max);
  return hi > lo && (wraps || clampStepperValue(current, lo, hi) < hi);
}
