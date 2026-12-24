import {
  defineNvGaugeElement,
  type NvGaugeElement,
} from './element.ts';
import type { GaugeStyleInput } from './math.ts';

export interface NvGaugeProps {
  /** Current reading within `[min, max]`. */
  value: number;
  /** Lower bound (defaults to `0`). */
  min?: number;
  /** Upper bound (defaults to `1`). */
  max?: number;
  /** Presentation style (`NvGaugeStyle` or `'circular' | 'circular-capacity' | 'linear' | 'linear-capacity'`). */
  gaugeStyle?: GaugeStyleInput;
  /** Accessible label for the metric. */
  label?: string;
  /** Formatted value string displayed inside circular gauges and exposed to ARIA. */
  valueText?: string;
  /** CSS fill tint color (omit or `null` to inherit `currentColor`). */
  tint?: string | null;
  className?: string;
  id?: string;
  title?: string;
  style?: Record<string, string | number | undefined>;
}

/**
 * Minimal structural subset of React 18/19 (`import * as React from 'react'`) so `@nativeview/gauge`
 * stays zero-dependency while providing full TypeScript autocomplete.
 */
export interface ReactLike<ElementResult = unknown> {
  createElement(
    type: string,
    props: Record<string, unknown> | null,
    ...children: unknown[]
  ): ElementResult;
  useEffect(effect: () => void | (() => void), deps?: readonly unknown[]): void;
  useRef<T>(initialValue: T): { current: T };
}

/** Imperatively synchronizes `NvGaugeProps` onto a `<nv-gauge>` element. */
export function applyNvGaugeProps(el: NvGaugeElement, props: NvGaugeProps): void {
  el.value = props.value;
  if (props.min !== undefined) el.min = props.min;
  if (props.max !== undefined) el.max = props.max;
  if (props.gaugeStyle !== undefined) el.gaugeStyle = props.gaugeStyle;
  if (props.label !== undefined) el.label = props.label;
  if (props.valueText !== undefined) el.valueText = props.valueText;
  if (props.tint !== undefined) el.tint = props.tint;
}

/**
 * Creates a typed React component backed by the `<nv-gauge>` Light-DOM Custom Element.
 *
 * ```ts
 * import * as React from 'react';
 * import { createNvGauge } from '@nativeview/gauge/react';
 *
 * export const NvGauge = createNvGauge(React);
 * ```
 */
export function createNvGauge<ElementResult = unknown>(
  react: ReactLike<ElementResult>,
): (props: NvGaugeProps) => ElementResult {
  defineNvGaugeElement();

  return function NvGaugeComponent(props: NvGaugeProps): ElementResult {
    const ref = react.useRef<NvGaugeElement | null>(null);

    react.useEffect(() => {
      defineNvGaugeElement();
      const el = ref.current;
      if (!el) return;
      applyNvGaugeProps(el, props);
    }, [
      props.value,
      props.min,
      props.max,
      props.gaugeStyle,
      props.label,
      props.valueText,
      props.tint,
    ]);

    return react.createElement('nv-gauge', {
      ref,
      id: props.id,
      className: props.className,
      title: props.title,
      style: props.style,
    });
  };
}

export interface NvGaugeStandaloneProps extends NvGaugeProps {
  /** Optional React module instance (falls back to `globalThis.React` if omitted). */
  react?: ReactLike<unknown>;
}

/**
 * Ready-to-use typed React wrapper over `<nv-gauge>`. Uses `props.react` or `globalThis.React`;
 * for ESM bundlers without a global `React`, prefer `const NvGauge = createNvGauge(React)`.
 */
export function NvGauge(props: NvGaugeStandaloneProps): unknown {
  const react =
    props.react ?? (globalThis as unknown as { React?: ReactLike<unknown> }).React;
  if (!react) {
    throw new Error(
      'NvGauge requires React: pass `createNvGauge(React)` or provide `props.react`.',
    );
  }
  const ref = react.useRef<NvGaugeElement | null>(null);
  react.useEffect(() => {
    defineNvGaugeElement();
    const el = ref.current;
    if (!el) return;
    applyNvGaugeProps(el, props);
  }, [
    props.value,
    props.min,
    props.max,
    props.gaugeStyle,
    props.label,
    props.valueText,
    props.tint,
  ]);
  return react.createElement('nv-gauge', {
    ref,
    id: props.id,
    className: props.className,
    title: props.title,
    style: props.style,
  });
}
