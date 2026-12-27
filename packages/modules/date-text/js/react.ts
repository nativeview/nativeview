import {
  defineNvDateTextElement,
  type NvDateTextElement,
} from './element.ts';
import type { DateTextModeInput, RelativeTimestampStyleInput } from './format.ts';

export interface NvDateTextProps {
  /** Optional start anchor in Unix epoch seconds (`0` = unset). */
  startEpochS?: number | bigint;
  /** Target or display timestamp in Unix epoch seconds (`0` = unset). */
  targetEpochS?: number | bigint;
  /** Optional start anchor in Unix epoch milliseconds (overrides `startEpochS` when set). */
  startEpochMs?: number | bigint;
  /** Optional target timestamp in Unix epoch milliseconds (overrides `targetEpochS` when set). */
  targetEpochMs?: number | bigint;
  /** Formatting mode (`NvDateTextMode` or `'timer' | 'bounded-countdown' | 'relative' | 'time' | 'date' | 'offset'`). */
  mode?: DateTextModeInput;
  /** Relative presentation style (`'compact'` default or `'natural'`). */
  relativeStyle?: RelativeTimestampStyleInput;
  /** Optional IANA timezone (`'Europe/Berlin'`), fixed offset (`'+02:00'`), `'local'`, or `''` (UTC). */
  timeZone?: string;
  /** Optional BCP-47 locale tag (`'en-US'`, `'de-DE'`, ...). */
  locale?: string;
  /** Fallback text rendered when required epoch anchors are unset. */
  fallback?: string;
  /** Optional pinned Unix epoch seconds for deterministic rendering/tests. */
  nowEpochS?: number | bigint | null;
  className?: string;
  id?: string;
  title?: string;
  style?: Record<string, string | number | undefined>;
}

/**
 * Minimal structural subset of React 18/19 (`import * as React from 'react'`) so `@nativeview/date-text`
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

/** Imperatively synchronizes `NvDateTextProps` onto an `<nv-date-text>` element. */
export function applyNvDateTextProps(el: NvDateTextElement, props: NvDateTextProps): void {
  if (props.startEpochMs !== undefined) {
    el.startEpochMs = props.startEpochMs;
  } else if (props.startEpochS !== undefined) {
    el.startEpochS = props.startEpochS;
  }
  if (props.targetEpochMs !== undefined) {
    el.targetEpochMs = props.targetEpochMs;
  } else if (props.targetEpochS !== undefined) {
    el.targetEpochS = props.targetEpochS;
  }
  if (props.mode !== undefined) el.mode = props.mode;
  el.relativeStyle = props.relativeStyle ?? 'compact';
  el.timeZone = props.timeZone ?? '';
  el.locale = props.locale ?? '';
  if (props.fallback !== undefined) el.fallback = props.fallback;
  if (props.nowEpochS !== undefined) el.nowEpochS = props.nowEpochS;
}

/**
 * Creates a typed React component backed by the `<nv-date-text>` Light-DOM Custom Element.
 *
 * ```ts
 * import * as React from 'react';
 * import { createNvDateText } from '@nativeview/date-text/react';
 *
 * export const NvDateText = createNvDateText(React);
 * ```
 */
export function createNvDateText<ElementResult = unknown>(
  react: ReactLike<ElementResult>,
): (props: NvDateTextProps) => ElementResult {
  defineNvDateTextElement();

  return function NvDateTextComponent(props: NvDateTextProps): ElementResult {
    const ref = react.useRef<NvDateTextElement | null>(null);

    react.useEffect(() => {
      defineNvDateTextElement();
      const el = ref.current;
      if (!el) return;
      applyNvDateTextProps(el, props);
    }, [
      props.startEpochS,
      props.targetEpochS,
      props.startEpochMs,
      props.targetEpochMs,
      props.mode,
      props.relativeStyle,
      props.timeZone,
      props.locale,
      props.fallback,
      props.nowEpochS,
    ]);

    return react.createElement('nv-date-text', {
      ref,
      id: props.id,
      className: props.className,
      title: props.title,
      style: props.style,
    });
  };
}

export interface NvDateTextStandaloneProps extends NvDateTextProps {
  /** Optional React module instance (falls back to `globalThis.React` if omitted). */
  react?: ReactLike<unknown>;
}

/**
 * Ready-to-use typed React wrapper over `<nv-date-text>`. Uses `props.react` or `globalThis.React`;
 * for ESM bundlers without a global `React`, prefer `const NvDateText = createNvDateText(React)`.
 */
export function NvDateText(props: NvDateTextStandaloneProps): unknown {
  const react =
    props.react ?? (globalThis as unknown as { React?: ReactLike<unknown> }).React;
  if (!react) {
    throw new Error(
      'NvDateText requires React: pass `createNvDateText(React)` or provide `props.react`.',
    );
  }
  const ref = react.useRef<NvDateTextElement | null>(null);
  react.useEffect(() => {
    defineNvDateTextElement();
    const el = ref.current;
    if (!el) return;
    applyNvDateTextProps(el, props);
  }, [
    props.startEpochS,
    props.targetEpochS,
    props.startEpochMs,
    props.targetEpochMs,
    props.mode,
    props.relativeStyle,
    props.timeZone,
    props.locale,
    props.fallback,
    props.nowEpochS,
  ]);
  return react.createElement('nv-date-text', {
    ref,
    id: props.id,
    className: props.className,
    title: props.title,
    style: props.style,
  });
}
