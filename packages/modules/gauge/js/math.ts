import { NvGaugeStyle } from '../ts/nv_gauge_tables.generated.ts';

export type GaugeStyleInput =
  | number
  | 'circular'
  | 'circular-capacity'
  | 'linear'
  | 'linear-capacity';

/**
 * Normalizes `value` within `[min, max]` into `[0.0, 1.0]`, returning `+0` on non-finite inputs
 * or degenerate bounds (`max <= min`) — matching `nativeview_gauge::Gauge::normalize`.
 */
export function normalizeGaugeFraction(value: number, min = 0, max = 1): number {
  if (!Number.isFinite(value) || !Number.isFinite(min) || !Number.isFinite(max) || max <= min) {
    return 0;
  }
  const span = max - min;
  if (!Number.isFinite(span) || span <= 0) {
    return 0;
  }
  const ratio = (value - min) / span;
  if (!Number.isFinite(ratio)) {
    return 0;
  }
  const clamped = ratio < 0 ? 0 : ratio > 1 ? 1 : ratio;
  return clamped === 0 ? 0 : clamped;
}

export function isCircularGaugeStyle(style: number): boolean {
  return style === NvGaugeStyle.CIRCULAR || style === NvGaugeStyle.CIRCULAR_CAPACITY;
}

export function isLinearGaugeStyle(style: number): boolean {
  return style === NvGaugeStyle.LINEAR || style === NvGaugeStyle.LINEAR_CAPACITY;
}

export function isCapacityGaugeStyle(style: number): boolean {
  return style === NvGaugeStyle.CIRCULAR_CAPACITY || style === NvGaugeStyle.LINEAR_CAPACITY;
}

export function gaugeStyleToken(style: number): string {
  switch (style) {
    case NvGaugeStyle.CIRCULAR_CAPACITY:
      return 'circular-capacity';
    case NvGaugeStyle.LINEAR:
      return 'linear';
    case NvGaugeStyle.LINEAR_CAPACITY:
      return 'linear-capacity';
    case NvGaugeStyle.CIRCULAR:
    default:
      return 'circular';
  }
}

export function parseGaugeStyleInput(input: GaugeStyleInput | null | undefined): number {
  if (typeof input === 'number' && Number.isFinite(input)) {
    const v = input | 0;
    if (
      v === NvGaugeStyle.CIRCULAR ||
      v === NvGaugeStyle.CIRCULAR_CAPACITY ||
      v === NvGaugeStyle.LINEAR ||
      v === NvGaugeStyle.LINEAR_CAPACITY
    ) {
      return v;
    }
    return NvGaugeStyle.CIRCULAR;
  }
  if (typeof input === 'string') {
    const lower = input.trim().toLowerCase();
    if (lower === 'circular-capacity' || lower === '1') return NvGaugeStyle.CIRCULAR_CAPACITY;
    if (lower === 'linear' || lower === '2') return NvGaugeStyle.LINEAR;
    if (lower === 'linear-capacity' || lower === '3') return NvGaugeStyle.LINEAR_CAPACITY;
  }
  return NvGaugeStyle.CIRCULAR;
}
