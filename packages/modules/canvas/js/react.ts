import { defineNvCanvasElement, type NvCanvasElement } from './element.ts';

export interface NvCanvasProps {
  /** Flat `nv.res.draw_list` little-endian bytes or `Uint32Array` words. */
  drawList?: Uint8Array | Uint32Array | null;
  className?: string;
  id?: string;
  title?: string;
  role?: string;
  ariaLabel?: string;
  style?: Record<string, string | number | undefined>;
}

/**
 * Minimal structural subset of React 18/19 (`import * as React from 'react'`) so `@nativeview/canvas`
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

/** Imperatively synchronizes `NvCanvasProps` onto a `<nv-canvas>` element. */
export function applyNvCanvasProps(el: NvCanvasElement, props: NvCanvasProps): void {
  if (props.drawList !== undefined) {
    el.drawList = props.drawList;
  }
}

/**
 * Creates a typed React component backed by the `<nv-canvas>` Light-DOM Custom Element.
 *
 * ```ts
 * import * as React from 'react';
 * import { createNvCanvas } from '@nativeview/canvas/react';
 *
 * export const NvCanvas = createNvCanvas(React);
 * ```
 */
export function createNvCanvas<ElementResult = unknown>(
  react: ReactLike<ElementResult>,
): (props: NvCanvasProps) => ElementResult {
  defineNvCanvasElement();

  return function NvCanvasComponent(props: NvCanvasProps): ElementResult {
    const ref = react.useRef<NvCanvasElement | null>(null);

    react.useEffect(() => {
      defineNvCanvasElement();
      const el = ref.current;
      if (!el) return;
      applyNvCanvasProps(el, props);
    }, [props.drawList]);

    return react.createElement('nv-canvas', {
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

export interface NvCanvasStandaloneProps extends NvCanvasProps {
  /** Optional React module instance (falls back to `globalThis.React` if omitted). */
  react?: ReactLike<unknown>;
}

/**
 * Ready-to-use typed React wrapper over `<nv-canvas>`. Uses `props.react` or `globalThis.React`;
 * for ESM bundlers without a global `React`, prefer `const NvCanvas = createNvCanvas(React)`.
 */
export function NvCanvas(props: NvCanvasStandaloneProps): unknown {
  const react =
    props.react ?? (globalThis as unknown as { React?: ReactLike<unknown> }).React;
  if (!react) {
    throw new Error(
      'NvCanvas requires React: pass `createNvCanvas(React)` or provide `props.react`.',
    );
  }
  const ref = react.useRef<NvCanvasElement | null>(null);
  react.useEffect(() => {
    defineNvCanvasElement();
    const el = ref.current;
    if (!el) return;
    applyNvCanvasProps(el, props);
  }, [props.drawList]);
  return react.createElement('nv-canvas', {
    ref,
    id: props.id,
    className: props.className,
    title: props.title,
    role: props.role,
    'aria-label': props.ariaLabel,
    style: props.style,
  });
}
