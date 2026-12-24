import {
  defineNvImageElement,
  type NvImageElement,
} from './element.ts';
import type { ImageFitInput, ImageSamplingInput } from './framing.ts';

export interface NvImageProps {
  /** Image URL (`https://`, `asset://`, `data:image/...`, or relative path). */
  src?: string | null;
  /** Inline encoded image bytes (PNG, JPEG, WebP, GIF). */
  bytes?: Uint8Array | null;
  /** Accessible alternative text. */
  alt?: string;
  /** Object-fit mode (`NvImageFit` or `'cover' | 'contain' | 'fill' | 'none' | 'scale-down'`). */
  fit?: ImageFitInput;
  /** Sampling mode (`NvImageSampling` or `'auto' | 'nearest' | 'linear' | 'high'`). */
  sampling?: ImageSamplingInput;
  /** Horizontal object-position fraction in `[0, 1]` (defaults to `0.5`). */
  positionX?: number;
  /** Vertical object-position fraction in `[0, 1]` (defaults to `0.5`). */
  positionY?: number;
  className?: string;
  id?: string;
  title?: string;
  style?: Record<string, string | number | undefined>;
}

/**
 * Minimal structural subset of React 18/19 (`import * as React from 'react'`) so `@nativeview/image`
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

/** Imperatively synchronizes `NvImageProps` onto an `<nv-image>` element. */
export function applyNvImageProps(el: NvImageElement, props: NvImageProps): void {
  if (props.bytes !== undefined && props.bytes !== null) {
    el.bytes = props.bytes;
  } else if (props.src !== undefined) {
    el.src = props.src;
  }
  if (props.alt !== undefined) el.alt = props.alt;
  if (props.fit !== undefined) el.fit = props.fit;
  if (props.sampling !== undefined) el.sampling = props.sampling;
  if (props.positionX !== undefined) el.positionX = props.positionX;
  if (props.positionY !== undefined) el.positionY = props.positionY;
}

/**
 * Creates a typed React component backed by the `<nv-image>` Light-DOM Custom Element.
 *
 * ```ts
 * import * as React from 'react';
 * import { createNvImage } from '@nativeview/image/react';
 *
 * export const NvImage = createNvImage(React);
 * ```
 */
export function createNvImage<ElementResult = unknown>(
  react: ReactLike<ElementResult>,
): (props: NvImageProps) => ElementResult {
  defineNvImageElement();

  return function NvImageComponent(props: NvImageProps): ElementResult {
    const ref = react.useRef<NvImageElement | null>(null);

    react.useEffect(() => {
      defineNvImageElement();
      const el = ref.current;
      if (!el) return;
      applyNvImageProps(el, props);
    }, [
      props.src,
      props.bytes,
      props.alt,
      props.fit,
      props.sampling,
      props.positionX,
      props.positionY,
    ]);

    return react.createElement('nv-image', {
      ref,
      id: props.id,
      className: props.className,
      title: props.title,
      style: props.style,
    });
  };
}

export interface NvImageStandaloneProps extends NvImageProps {
  /** Optional React module instance (falls back to `globalThis.React` if omitted). */
  react?: ReactLike<unknown>;
}

/**
 * Ready-to-use typed React wrapper over `<nv-image>`. Uses `props.react` or `globalThis.React`;
 * for ESM bundlers without a global `React`, prefer `const NvImage = createNvImage(React)`.
 */
export function NvImage(props: NvImageStandaloneProps): unknown {
  const react =
    props.react ?? (globalThis as unknown as { React?: ReactLike<unknown> }).React;
  if (!react) {
    throw new Error(
      'NvImage requires React: pass `createNvImage(React)` or provide `props.react`.',
    );
  }
  const ref = react.useRef<NvImageElement | null>(null);
  react.useEffect(() => {
    defineNvImageElement();
    const el = ref.current;
    if (!el) return;
    applyNvImageProps(el, props);
  }, [
    props.src,
    props.bytes,
    props.alt,
    props.fit,
    props.sampling,
    props.positionX,
    props.positionY,
  ]);
  return react.createElement('nv-image', {
    ref,
    id: props.id,
    className: props.className,
    title: props.title,
    style: props.style,
  });
}
