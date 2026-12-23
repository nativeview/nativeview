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
  return function NvParticles(p: NvParticlesReactProps): unknown {
    const ref = react.useRef<NvParticlesElement | null>(null);

    react.useEffect(() => {
      defineNvParticlesElement(NV_PARTICLES_TAG);
    }, []);

    react.useEffect(() => {
      const el = ref.current;
      if (!el) return;
      if (p.props) {
        el.props = p.burstSeq !== undefined ? { ...p.props, burstSeq: p.burstSeq } : p.props;
      }
    }, [p.props, p.burstSeq]);

    react.useEffect(() => {
      const el = ref.current;
      const cb = p.onBurstComplete;
      if (!el || !cb) return;
      const listener = () => cb();
      el.addEventListener('nv-burst-complete', listener);
      return () => el.removeEventListener('nv-burst-complete', listener);
    }, [p.onBurstComplete]);

    const domProps: Record<string, unknown> = {
      ref,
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

    return react.createElement(NV_PARTICLES_TAG, domProps, p.children);
  };
}
