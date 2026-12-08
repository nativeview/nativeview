export const NV_TIME_NONE = -1;
export const NV_MAX_TIME_SECONDS = 86_399;
export const NV_DEFAULT_STEP_SECONDS = 60;
export const NV_TIME_PAYLOAD_NONE = 0xffff_ffff;

export function normalizeStepSeconds(stepSeconds: number): number {
  const u = stepSeconds >>> 0;
  return u === 0 ? NV_DEFAULT_STEP_SECONDS : u;
}

export function showsSeconds(stepSeconds: number): boolean {
  return normalizeStepSeconds(stepSeconds) % 60 !== 0;
}

export function packTime(hour: number, minute: number, second: number): number | null {
  if (
    !Number.isInteger(hour) || !Number.isInteger(minute) || !Number.isInteger(second) ||
    hour < 0 || hour >= 24 || minute < 0 || minute >= 60 || second < 0 || second >= 60
  ) {
    return null;
  }
  return hour * 3600 + minute * 60 + second;
}

export function unpackTime(secs: number): readonly [number, number, number] | null {
  if (!Number.isInteger(secs) || secs < 0 || secs > NV_MAX_TIME_SECONDS) return null;
  return [Math.trunc(secs / 3600), Math.trunc((secs % 3600) / 60), secs % 60];
}

export function normalizeTimeBounds(min: number, max: number): readonly [number, number] {
  const lo = unpackTime(min) !== null ? min : NV_TIME_NONE;
  const hi = unpackTime(max) !== null ? max : NV_TIME_NONE;
  return lo !== NV_TIME_NONE && hi !== NV_TIME_NONE && lo > hi ? [hi, lo] : [lo, hi];
}

export function clampTime(secs: number, min: number, max: number): number {
  if (unpackTime(secs) === null) return NV_TIME_NONE;
  const [lo, hi] = normalizeTimeBounds(min, max);
  let out = secs;
  if (lo !== NV_TIME_NONE && out < lo) out = lo;
  if (hi !== NV_TIME_NONE && out > hi) out = hi;
  return out;
}

export function stepTimeSeconds(
  current: number,
  min: number,
  max: number,
  stepSeconds: number,
  deltaSteps: number,
): number | null {
  if (!Number.isFinite(deltaSteps)) return null;
  const delta = Math.trunc(deltaSteps);
  if (delta === 0) return null;
  const [lo, hi] = normalizeTimeBounds(min, max);
  const effLo = lo !== NV_TIME_NONE ? lo : 0;
  const effHi = hi !== NV_TIME_NONE ? hi : NV_MAX_TIME_SECONDS;
  if (unpackTime(current) === null) {
    const seed = lo !== NV_TIME_NONE ? lo : hi !== NV_TIME_NONE ? hi : 0;
    return clampTime(seed, lo, hi);
  }
  const step = normalizeStepSeconds(stepSeconds);
  const base = clampTime(current, lo, hi);
  let clamped: number;
  if (delta > 0) {
    const room = effHi - base;
    clamped = step > room || delta > Math.floor(room / step) ? effHi : base + delta * step;
  } else {
    const room = base - effLo;
    const mag = -delta;
    clamped = step > room || mag > Math.floor(room / step) ? effLo : base - mag * step;
  }
  return clamped === current ? null : clamped;
}

export function formatIsoTime(secs: number, includeSeconds = false): string | null {
  const hms = unpackTime(secs);
  if (hms === null) return null;
  const hh = String(hms[0]).padStart(2, '0');
  const mm = String(hms[1]).padStart(2, '0');
  if (!includeSeconds) return `${hh}:${mm}`;
  const ss = String(hms[2]).padStart(2, '0');
  return `${hh}:${mm}:${ss}`;
}

export function formatDisplayTime(secs: number, use24h: boolean, includeSeconds = false): string | null {
  const hms = unpackTime(secs);
  if (hms === null) return null;
  const [h, m, s] = hms;
  const mm = String(m).padStart(2, '0');
  const secPart = includeSeconds ? `:${String(s).padStart(2, '0')}` : '';
  if (use24h) return `${String(h).padStart(2, '0')}:${mm}${secPart}`;
  const h12 = h % 12 === 0 ? 12 : h % 12;
  return `${h12}:${mm}${secPart} ${h >= 12 ? 'PM' : 'AM'}`;
}

export function parseIsoTime(s: string): number | null {
  if ((s.length !== 5 && s.length !== 8) || s.charCodeAt(2) !== 0x3a) return null;
  const digit = (i: number): number | null => {
    const c = s.charCodeAt(i);
    return c >= 0x30 && c <= 0x39 ? c - 0x30 : null;
  };
  const h0 = digit(0), h1 = digit(1), m0 = digit(3), m1 = digit(4);
  if (h0 === null || h1 === null || m0 === null || m1 === null) return null;
  let sec = 0;
  if (s.length === 8) {
    if (s.charCodeAt(5) !== 0x3a) return null;
    const s0 = digit(6), s1 = digit(7);
    if (s0 === null || s1 === null) return null;
    sec = s0 * 10 + s1;
  }
  return packTime(h0 * 10 + h1, m0 * 10 + m1, sec);
}

export function encodeTimePayload(secs: number): number {
  return unpackTime(secs) !== null ? secs >>> 0 : NV_TIME_PAYLOAD_NONE;
}

export function decodeTimePayload(word: number): number | null {
  const u = word >>> 0;
  if (u === NV_TIME_PAYLOAD_NONE) return NV_TIME_NONE;
  return u <= NV_MAX_TIME_SECONDS ? u : null;
}
