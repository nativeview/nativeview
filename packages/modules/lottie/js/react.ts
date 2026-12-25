import type { LottieClient } from '../web/ts/lottie_hybrid.generated.ts';
import type { LottieColorInput, LottieSlotsInput } from './player.ts';
import {
  defineNvLottieElement,
  type LottieFitInput,
  type LottieLoopModeInput,
  type NvLottieCompleteDetail,
  type NvLottieElement,
} from './element.ts';

export interface NvLottieProps {
  /** Compiled flat `nv.res.lottie` bytes or `Uint32Array` words. */
  asset?: Uint8Array | Uint32Array | null;
  /** Standard Lottie JSON string (compiled via `client` or default registered `LottieClient`). */
  json?: string | null;
  /** Optional per-component `LottieClient` override for compiling `json`. */
  client?: LottieClient | null;
  /** Enables free-running playback (`false` pauses at 0 Hz). Defaults to `true`. */
  playing?: boolean;
  /** Looping mode (`NvLottieLoopMode` or `'once' | 'loop' | 'ping-pong'`). */
  loopMode?: LottieLoopModeInput;
  /** Aspect fit mode (`NvLottieFit` or `'contain' | 'cover' | 'fill'`). */
  fit?: LottieFitInput;
  /** Playback speed multiplier (negative plays in reverse; `0` pauses). */
  speed?: number;
  /** Explicit scrubbed progress in `0..1`, or `< 0` for free-running playback. */
  progress?: number;
  /** Optional segment start frame (`< 0` uses asset `inFrame` or active `marker`). */
  startFrame?: number;
  /** Optional segment end frame (`< 0` uses asset `outFrame` or active `marker`). */
  endFrame?: number;
  /** Static poster frame rendered under reduced motion (`< 0` uses segment start). */
  reducedMotionFrame?: number;
  /** Monotonic restart counter (incrementing restarts a completed `Once` animation). */
  playSeq?: number;
  /** Forces static `reducedMotionFrame` poster rendering. */
  reducedMotion?: boolean;
  /** Optional convenience tint overriding the `"color.primary"` property slot. */
  tint?: LottieColorInput | null;
  /** Optional Lottie 2.0 property slot overrides (`NVLS` bytes/words, view, or key-value map). */
  slots?: LottieSlotsInput | null;
  /** Enables horizontal geometry mirroring when rendered in RTL direction. */
  mirrorDirectional?: boolean;
  /** Binds `"color.primary"` to inherited CSS text color when `tint` is unset. */
  inheritTextColor?: boolean;
  /** Explicit RTL layout flag paired with `mirrorDirectional`. */
  rtl?: boolean;
  /** Named marker (`cm`) selecting the active playback segment `[time, time + duration]`. */
  marker?: string | null;
  /** Fired when a `Once` animation reaches its final frame. */
  onComplete?: (event: CustomEvent<NvLottieCompleteDetail>) => void;
  className?: string;
  id?: string;
  title?: string;
  role?: string;
  ariaLabel?: string;
  style?: Record<string, string | number | undefined>;
}

/**
 * Minimal structural subset of React 18/19 (`import * as React from 'react'`) so `@nativeview/lottie`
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

/**
 * Imperatively synchronizes `NvLottieProps` onto a `<nv-lottie>` element and wires `onComplete`.
 * Returns a cleanup callback that detaches the event listener.
 */
export function applyNvLottieProps(el: NvLottieElement, props: NvLottieProps): () => void {
  if (props.client !== undefined) el.client = props.client;
  if (props.asset !== undefined) {
    el.asset = props.asset;
  } else if (props.json !== undefined) {
    el.json = props.json;
  }
  if (props.playing !== undefined) el.playing = props.playing;
  if (props.loopMode !== undefined) el.loopMode = props.loopMode;
  if (props.fit !== undefined) el.fit = props.fit;
  if (props.speed !== undefined) el.speed = props.speed;
  if (props.progress !== undefined) el.progress = props.progress;
  if (props.startFrame !== undefined) el.startFrame = props.startFrame;
  if (props.endFrame !== undefined) el.endFrame = props.endFrame;
  if (props.reducedMotionFrame !== undefined) el.reducedMotionFrame = props.reducedMotionFrame;
  if (props.playSeq !== undefined) el.playSeq = props.playSeq;
  if (props.reducedMotion !== undefined) el.reducedMotion = props.reducedMotion;
  if (props.tint !== undefined) el.tint = props.tint;
  if (props.slots !== undefined) el.slots = props.slots;
  if (props.mirrorDirectional !== undefined) el.mirrorDirectional = props.mirrorDirectional;
  if (props.inheritTextColor !== undefined) el.inheritTextColor = props.inheritTextColor;
  if (props.rtl !== undefined) el.rtl = props.rtl;
  if (props.marker !== undefined) el.marker = props.marker;

  const handler = props.onComplete;
  if (!handler) return () => {};
  const listener = (ev: Event): void => {
    handler(ev as CustomEvent<NvLottieCompleteDetail>);
  };
  el.addEventListener('complete', listener);
  return () => {
    el.removeEventListener('complete', listener);
  };
}

function propsDeps(props: NvLottieProps): readonly unknown[] {
  return [
    props.asset,
    props.json,
    props.client,
    props.playing,
    props.loopMode,
    props.fit,
    props.speed,
    props.progress,
    props.startFrame,
    props.endFrame,
    props.reducedMotionFrame,
    props.playSeq,
    props.reducedMotion,
    props.tint,
    props.slots,
    props.mirrorDirectional,
    props.inheritTextColor,
    props.rtl,
    props.marker,
    props.onComplete,
  ];
}

/**
 * Creates a typed React component backed by the `<nv-lottie>` Light-DOM Custom Element.
 *
 * ```ts
 * import * as React from 'react';
 * import { createNvLottie } from '@nativeview/lottie/react';
 *
 * export const NvLottie = createNvLottie(React);
 * ```
 */
export function createNvLottie<ElementResult = unknown>(
  react: ReactLike<ElementResult>,
): (props: NvLottieProps) => ElementResult {
  defineNvLottieElement();

  return function NvLottieComponent(props: NvLottieProps): ElementResult {
    const ref = react.useRef<NvLottieElement | null>(null);

    react.useEffect(() => {
      defineNvLottieElement();
      const el = ref.current;
      if (!el) return;
      return applyNvLottieProps(el, props);
    }, propsDeps(props));

    return react.createElement('nv-lottie', {
      ref,
      id: props.id,
      className: props.className,
      title: props.title,
      role: props.role,
      'aria-label': props.ariaLabel,
      style: props.style,
    });
  };
}

export interface NvLottieStandaloneProps extends NvLottieProps {
  /** Optional React module instance (falls back to `globalThis.React` if omitted). */
  react?: ReactLike<unknown>;
}

/**
 * Ready-to-use typed React wrapper over `<nv-lottie>`. Uses `props.react` or `globalThis.React`;
 * for ESM bundlers without a global `React`, prefer `const NvLottie = createNvLottie(React)`.
 */
export function NvLottie(props: NvLottieStandaloneProps): unknown {
  const react =
    props.react ?? (globalThis as unknown as { React?: ReactLike<unknown> }).React;
  if (!react) {
    throw new Error(
      'NvLottie requires React: pass `createNvLottie(React)` or provide `props.react`.',
    );
  }
  const ref = react.useRef<NvLottieElement | null>(null);
  react.useEffect(() => {
    defineNvLottieElement();
    const el = ref.current;
    if (!el) return;
    return applyNvLottieProps(el, props);
  }, propsDeps(props));
  return react.createElement('nv-lottie', {
    ref,
    id: props.id,
    className: props.className,
    title: props.title,
    role: props.role,
    'aria-label': props.ariaLabel,
    style: props.style,
  });
}
