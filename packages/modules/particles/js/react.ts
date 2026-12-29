import {
  defineNvParticlesElement,
  NV_PARTICLES_TAG,
  type NvParticlesElement,
} from './element.ts';
import type { NvParticlesPreset, ParticlesPropsInput } from './pool.ts';

export interface NvParticlesReactProps {
  preset?: NvParticlesPreset;
  props?: ParticlesPropsInput;
  burstSeq?: number;
  mode?: 'burst' | 'stream';
  count?: number;
  lifetimeMs?: number;
  reducedMotion?: boolean;
  paused?: boolean;
  clipToBounds?: boolean;
  className?: string;
  style?: Record<string, string | number>;
  onBurstComplete?: () => void;
  children?: unknown;
}

export interface ReactLikeRuntime {
  createElement: (type: string, props: Record<string, unknown> | null, ...children: unknown[]) => unknown;
  useEffect: (effect: () => void | (() => void), deps?: readonly unknown[]) => void;
  useRef: <T>(initial: T) => { current: T };
}

/**
 * Imperatively synchronizes `props` (merging `burstSeq` when present) onto a mounted
 * `<nv-particles>` custom element. Shared by `createReactNvParticles()` and custom adapters.
 */
export function applyNvParticlesProps(
  el: NvParticlesElement,
  props: Pick<NvParticlesReactProps, 'props' | 'burstSeq'>,
): void {
  if (props.props) {
    el.props =
      props.burstSeq !== undefined ? { ...props.props, burstSeq: props.burstSeq } : props.props;
  }
}

/**
 * Imperatively synchronizes props and the `nv-burst-complete` listener onto a mounted
 * `<nv-particles>` element, returning a cleanup disposer.
 */
export function syncNvParticlesElement(
  el: NvParticlesElement,
  props: Pick<NvParticlesReactProps, 'props' | 'burstSeq' | 'onBurstComplete'>,
): () => void {
  applyNvParticlesProps(el, props);
  const cb = props.onBurstComplete;
  if (!cb) return () => {};
  const listener = () => cb();
  el.addEventListener('nv-burst-complete', listener);
  return () => el.removeEventListener('nv-burst-complete', listener);
}

/** Builds the typed Light-DOM `<nv-particles>` attribute/prop map for `props`. */
export function nvParticlesDomProps(
  p: NvParticlesReactProps,
  ref?: { current: NvParticlesElement | null },
): Record<string, unknown> {
  return {
    ...(ref ? { ref } : {}),
    className: p.className,
    style: p.style,
    preset: p.preset ?? 'confetti',
    'burst-seq': p.burstSeq !== undefined ? String(p.burstSeq) : '0',
    mode: p.mode ?? 'burst',
    count: p.count !== undefined ? String(p.count) : undefined,
    'lifetime-ms': p.lifetimeMs !== undefined ? String(p.lifetimeMs) : undefined,
    'reduced-motion': p.reducedMotion ? '' : undefined,
    paused: p.paused ? '' : undefined,
    'clip-to-bounds': p.clipToBounds ? '' : undefined,
  };
}

/**
 * Creates a typed React `<NvParticles />` component wrapping the Light-DOM `<nv-particles>`
 * custom element with zero runtime React bundling overhead.
 *
 * ```tsx
 * import * as React from 'react';
 * import { createReactNvParticles } from '@nativeview/particles';
 *
 * const NvParticles = createReactNvParticles(React);
 * ```
 */
export function createReactNvParticles(
  react: ReactLikeRuntime,
): (props: NvParticlesReactProps) => unknown {
  defineNvParticlesElement(NV_PARTICLES_TAG);
  const NvParticles = (p: NvParticlesReactProps): unknown => {
    const ref = react.useRef<NvParticlesElement | null>(null);
    react.useEffect(() => {
      defineNvParticlesElement(NV_PARTICLES_TAG);
      return ref.current ? syncNvParticlesElement(ref.current, p) : undefined;
    }, [p.props, p.burstSeq, p.onBurstComplete]);
    return react.createElement(NV_PARTICLES_TAG, nvParticlesDomProps(p, ref), p.children);
  };
  Object.defineProperty(NvParticles, 'name', { value: 'NvParticles', configurable: true });
  return NvParticles;
}
