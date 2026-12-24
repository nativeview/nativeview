import {
  defineNvShaderElement,
  type NvShaderElement,
} from './element.ts';
import type { ShaderPresetInput, ShaderUniformMap } from './uniforms.ts';

export interface NvShaderProps {
  /** Built-in preset (`NvShaderPreset` or `'mesh-gradient' | 'aurora-glow' | 'ripple-wave' | 'noise-grain' | 'chromatic-glass' | 'custom'`). */
  preset?: ShaderPresetInput;
  /** Optional custom GLSL ES 3.00 fragment source string. */
  glsl?: string | null;
  /** Optional canonical `nv.res.shader_source` binary buffer. */
  sourceBytes?: Uint8Array | null;
  /** Optional typed uniform overrides map (`uColorA`, `uSpeed`, etc.). */
  uniforms?: ShaderUniformMap | null;
  /** Base timestamp in seconds (`iTime`). Defaults to `0`. */
  timeS?: number;
  /** Enables continuous animation (`false` stays at 0 Hz). Defaults to `false`. */
  animate?: boolean;
  /** Pauses `animate` while retaining the last rendered timestamp. Defaults to `false`. */
  paused?: boolean;
  /** Clips output to element bounds and `cornerRadius`. Defaults to `true`. */
  clipToBounds?: boolean;
  /** Corner radius in CSS px when `clipToBounds` is enabled. Defaults to `0`. */
  cornerRadius?: number;
  className?: string;
  id?: string;
  title?: string;
  role?: string;
  ariaLabel?: string;
  style?: Record<string, string | number | undefined>;
}

/**
 * Minimal structural subset of React 18/19 (`import * as React from 'react'`) so `@nativeview/shader`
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
 * Imperatively synchronizes `NvShaderProps` onto an `<nv-shader>` element.
 */
export function applyNvShaderProps(el: NvShaderElement, props: NvShaderProps): void {
  if (props.preset !== undefined) el.preset = props.preset;
  if (props.sourceBytes !== undefined) {
    el.sourceBytes = props.sourceBytes;
  } else if (props.glsl !== undefined) {
    el.glsl = props.glsl;
  }
  if (props.uniforms !== undefined) el.uniforms = props.uniforms;
  if (props.timeS !== undefined) el.timeS = props.timeS;
  if (props.animate !== undefined) el.animating = props.animate;
  if (props.paused !== undefined) el.paused = props.paused;
  if (props.clipToBounds !== undefined) el.clipToBounds = props.clipToBounds;
  if (props.cornerRadius !== undefined) el.cornerRadius = props.cornerRadius;
}

/**
 * Creates a typed React component backed by the `<nv-shader>` Light-DOM Custom Element.
 */
export function createNvShader<ElementResult = unknown>(
  react: ReactLike<ElementResult>,
): (props: NvShaderProps) => ElementResult {
  defineNvShaderElement();

  return function NvShaderComponent(props: NvShaderProps): ElementResult {
    const ref = react.useRef<NvShaderElement | null>(null);

    react.useEffect(() => {
      defineNvShaderElement();
      const el = ref.current;
      if (!el) return;
      applyNvShaderProps(el, props);
    }, [
      props.preset,
      props.glsl,
      props.sourceBytes,
      props.uniforms,
      props.timeS,
      props.animate,
      props.paused,
      props.clipToBounds,
      props.cornerRadius,
    ]);

    return react.createElement('nv-shader', {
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

export interface NvShaderStandaloneProps extends NvShaderProps {
  /** Optional React module instance (falls back to `globalThis.React` if omitted). */
  react?: ReactLike<unknown>;
}

/**
 * Ready-to-use typed React wrapper over `<nv-shader>`. Uses `props.react` or `globalThis.React`;
 * for ESM bundlers without a global `React`, prefer `const NvShader = createNvShader(React)`.
 */
export function NvShader(props: NvShaderStandaloneProps): unknown {
  const react =
    props.react ?? (globalThis as unknown as { React?: ReactLike<unknown> }).React;
  if (!react) {
    throw new Error(
      'NvShader requires React: pass `createNvShader(React)` or provide `props.react`.',
    );
  }
  const ref = react.useRef<NvShaderElement | null>(null);
  react.useEffect(() => {
    defineNvShaderElement();
    const el = ref.current;
    if (!el) return;
    applyNvShaderProps(el, props);
  }, [
    props.preset,
    props.glsl,
    props.sourceBytes,
    props.uniforms,
    props.timeS,
    props.animate,
    props.paused,
    props.clipToBounds,
    props.cornerRadius,
  ]);
  return react.createElement('nv-shader', {
    ref,
    id: props.id,
    className: props.className,
    title: props.title,
    role: props.role,
    'aria-label': props.ariaLabel,
    style: props.style,
  });
}
