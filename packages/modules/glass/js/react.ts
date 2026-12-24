import {
  defineNvGlassElement,
  type NvGlassElement,
} from './element.ts';
import type { GlassVariantInput } from './optics.ts';

export interface NvGlassProps {
  /** Material variant (`NvGlassVariant` or `'regular' | 'clear' | 'tinted' | 'container'`). */
  variant?: GlassVariantInput;
  /** Optional CSS tint color (for example `'rgba(56, 189, 248, 0.33)'`). */
  tint?: string | null;
  /** Optional explicit Gaussian blur radius in CSS px (defaults to variant policy). */
  blurRadius?: number | null;
  /** Corner radius in CSS px. Defaults to `16`. */
  cornerRadius?: number;
  /** Enables continuous corner flag metadata. Defaults to `true`. */
  continuousCorners?: boolean;
  /** Lens refraction strength in `0..1` (`< 0` uses variant default). */
  refraction?: number;
  /** Specular rim highlight intensity in `0..1` (`< 0` uses variant default). */
  specular?: number;
  /** Enables interactive specular boost. */
  interactive?: boolean;
  /** Optional merge group ID (`0` = standalone). */
  mergeGroup?: number;
  /** Merge proximity spacing in logical px. */
  mergeSpacing?: number;
  /** Surface opacity in `0..1`. Defaults to `1`. */
  opacity?: number;
  children?: unknown;
  className?: string;
  id?: string;
  title?: string;
  role?: string;
  ariaLabel?: string;
  style?: Record<string, string | number | undefined>;
}

/**
 * Minimal structural subset of React 18/19 (`import * as React from 'react'`) so `@nativeview/glass`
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
 * Imperatively synchronizes `NvGlassProps` onto an `<nv-glass>` element.
 */
export function applyNvGlassProps(el: NvGlassElement, props: NvGlassProps): void {
  if (props.variant !== undefined) el.variant = props.variant;
  if (props.tint !== undefined) el.tint = props.tint;
  if (props.blurRadius !== undefined) el.blurRadius = props.blurRadius;
  if (props.cornerRadius !== undefined) el.cornerRadius = props.cornerRadius;
  if (props.continuousCorners !== undefined) el.continuousCorners = props.continuousCorners;
  if (props.refraction !== undefined) el.refraction = props.refraction;
  if (props.specular !== undefined) el.specular = props.specular;
  if (props.interactive !== undefined) el.interactive = props.interactive;
  if (props.mergeGroup !== undefined) el.mergeGroup = props.mergeGroup;
  if (props.mergeSpacing !== undefined) el.mergeSpacing = props.mergeSpacing;
  if (props.opacity !== undefined) el.opacity = props.opacity;
  el.syncStyle();
}

/**
 * Creates a typed React component backed by the `<nv-glass>` Light-DOM Custom Element.
 *
 * ```ts
 * import * as React from 'react';
 * import { createNvGlass } from '@nativeview/glass/react';
 *
 * export const NvGlass = createNvGlass(React);
 * ```
 */
export function createNvGlass<ElementResult = unknown>(
  react: ReactLike<ElementResult>,
): (props: NvGlassProps) => ElementResult {
  defineNvGlassElement();

  return function NvGlassComponent(props: NvGlassProps): ElementResult {
    const ref = react.useRef<NvGlassElement | null>(null);

    react.useEffect(() => {
      defineNvGlassElement();
      const el = ref.current;
      if (!el) return;
      applyNvGlassProps(el, props);
    }, [
      props.variant,
      props.tint,
      props.blurRadius,
      props.cornerRadius,
      props.continuousCorners,
      props.refraction,
      props.specular,
      props.interactive,
      props.mergeGroup,
      props.mergeSpacing,
      props.opacity,
    ]);

    return react.createElement(
      'nv-glass',
      {
        ref,
        id: props.id,
        className: props.className,
        title: props.title,
        role: props.role,
        'aria-label': props.ariaLabel,
        style: props.style,
      },
      props.children,
    );
  };
}

export interface NvGlassStandaloneProps extends NvGlassProps {
  /** Optional React module instance (falls back to `globalThis.React` if omitted). */
  react?: ReactLike<unknown>;
}

/**
 * Ready-to-use typed React wrapper over `<nv-glass>`. Uses `props.react` or `globalThis.React`;
 * for ESM bundlers without a global `React`, prefer `const NvGlass = createNvGlass(React)`.
 */
export function NvGlass(props: NvGlassStandaloneProps): unknown {
  const react =
    props.react ?? (globalThis as unknown as { React?: ReactLike<unknown> }).React;
  if (!react) {
    throw new Error(
      'NvGlass requires React: pass `createNvGlass(React)` or provide `props.react`.',
    );
  }
  const ref = react.useRef<NvGlassElement | null>(null);
  react.useEffect(() => {
    defineNvGlassElement();
    const el = ref.current;
    if (!el) return;
    applyNvGlassProps(el, props);
  }, [
    props.variant,
    props.tint,
    props.blurRadius,
    props.cornerRadius,
    props.continuousCorners,
    props.refraction,
    props.specular,
    props.interactive,
    props.mergeGroup,
    props.mergeSpacing,
    props.opacity,
  ]);
  return react.createElement(
    'nv-glass',
    {
      ref,
      id: props.id,
      className: props.className,
      title: props.title,
      role: props.role,
      'aria-label': props.ariaLabel,
      style: props.style,
    },
    props.children,
  );
}
