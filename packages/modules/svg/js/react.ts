import type { SvgClient } from '../web/ts/svg_hybrid.generated.ts';
import {
  defineNvSvgElement,
  type NvSvgElement,
  type SvgTintInput,
} from './element.ts';
import type { SvgFitMode } from './renderer.ts';

export interface NvSvgProps {
  /** Compiled flat `nv.res.svg_picture` bytes or `Uint32Array` words. */
  picture?: Uint8Array | Uint32Array | null;
  /** Raw `<svg>` XML markup (compiled once via `client` or default registered `SvgClient`). */
  markup?: string | null;
  /** Optional per-component `SvgClient` override for compiling `markup`. */
  client?: SvgClient | null;
  /** Aspect fit mode (`'contain' | 'cover' | 'fill'`). Defaults to `'contain'`. */
  fit?: SvgFitMode;
  /** Optional tint replacing `currentColor` paints (`'#22c55e'` or packed RGBA `number`). */
  tint?: SvgTintInput;
  /** Overall opacity in `0..1`. Defaults to `1`. */
  opacity?: number;
  /** Mirror horizontally when resolved CSS `direction` is `rtl`. */
  mirrorDirectional?: boolean;
  className?: string;
  id?: string;
  title?: string;
  role?: string;
  ariaLabel?: string;
  style?: Record<string, string | number | undefined>;
}

/**
 * Minimal structural subset of React 18/19 (`import * as React from 'react'`) so `@nativeview/svg`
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

/** Imperatively synchronizes `NvSvgProps` onto a `<nv-svg>` element. */
export function applyNvSvgProps(el: NvSvgElement, props: NvSvgProps): void {
  if (props.client !== undefined) el.client = props.client;
  if (props.picture !== undefined) {
    el.picture = props.picture;
  } else if (props.markup !== undefined) {
    el.markup = props.markup;
  }
  if (props.fit !== undefined) el.fit = props.fit;
  if (props.tint !== undefined) el.tint = props.tint;
  if (props.opacity !== undefined) el.opacity = props.opacity;
  if (props.mirrorDirectional !== undefined) el.mirrorDirectional = props.mirrorDirectional;
}

/**
 * Creates a typed React component backed by the `<nv-svg>` Light-DOM Custom Element.
 *
 * ```ts
 * import * as React from 'react';
 * import { createNvSvg } from '@nativeview/svg/react';
 *
 * export const NvSvg = createNvSvg(React);
 * ```
 */
export function createNvSvg<ElementResult = unknown>(
  react: ReactLike<ElementResult>,
): (props: NvSvgProps) => ElementResult {
  defineNvSvgElement();

  return function NvSvgComponent(props: NvSvgProps): ElementResult {
    const ref = react.useRef<NvSvgElement | null>(null);

    react.useEffect(() => {
      defineNvSvgElement();
      const el = ref.current;
      if (!el) return;
      applyNvSvgProps(el, props);
    }, [
      props.picture,
      props.markup,
      props.client,
      props.fit,
      props.tint,
      props.opacity,
      props.mirrorDirectional,
    ]);

    const hostProps: Record<string, unknown> = { ref };
    if (props.className !== undefined) hostProps.className = props.className;
    if (props.id !== undefined) hostProps.id = props.id;
    if (props.title !== undefined) hostProps.title = props.title;
    if (props.role !== undefined) hostProps.role = props.role;
    if (props.ariaLabel !== undefined) hostProps['aria-label'] = props.ariaLabel;
    if (props.style !== undefined) hostProps.style = props.style;

    return react.createElement('nv-svg', hostProps);
  };
}
