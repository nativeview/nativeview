import {
  NvEmissionMode,
  presetProps,
  type NvParticlesPreset,
  type ParticlesProps,
  type ParticlesPropsInput,
} from './pool.ts';
import { ParticlesPlayer } from './renderer.ts';

export const NV_PARTICLES_TAG = 'nv-particles';

function parsePreset(raw: string | null): NvParticlesPreset {
  switch (raw) {
    case 'sparkles':
      return 'sparkles';
    case 'celebrationBurst':
    case 'celebration-burst':
      return 'celebrationBurst';
    case 'coinBurst':
    case 'coin-burst':
      return 'coinBurst';
    default:
      return 'confetti';
  }
}

function parseBoolAttr(el: HTMLElement, name: string): boolean {
  if (!el.hasAttribute(name)) return false;
  const v = el.getAttribute(name);
  return v !== 'false' && v !== '0';
}

const BaseHTMLElement: typeof HTMLElement =
  typeof globalThis.HTMLElement === 'function'
    ? globalThis.HTMLElement
    : (class {} as unknown as typeof HTMLElement);

/**
 * Light-DOM `<nv-particles>` Custom Element backed by {@link ParticlesPlayer}.
 *
 * Mounts a `pointer-events: none` `<canvas>` overlay so child controls remain interactive, and
 * returns to 0 Hz idle (`requestAnimationFrame` cancelled) when bursts complete.
 */
export class NvParticlesElement extends BaseHTMLElement {
  static readonly observedAttributes = [
    'preset',
    'burst-seq',
    'mode',
    'count',
    'lifetime-ms',
    'reduced-motion',
    'paused',
    'clip-to-bounds',
  ] as const;

  private player: ParticlesPlayer | null = null;
  private canvas: HTMLCanvasElement | null = null;
  private resizeObserver: ResizeObserver | null = null;
  private customProps: ParticlesPropsInput | null = null;

  get activeParticleCount(): number {
    return this.player?.activeCount ?? 0;
  }

  get props(): ParticlesProps {
    return this.player?.currentProps ?? this.buildPropsFromAttributes();
  }

  set props(value: ParticlesPropsInput) {
    this.customProps = value;
    this.player?.setProps(value);
  }

  fireBurst(): number {
    if (!this.player) {
      this.ensureMounted();
    }
    return this.player?.fireBurst() ?? 0;
  }

  connectedCallback(): void {
    this.ensureMounted();
    this.syncFromAttributes();
  }

  disconnectedCallback(): void {
    this.resizeObserver?.disconnect();
    this.resizeObserver = null;
    this.player?.dispose();
    this.player = null;
    if (this.canvas && this.canvas.parentNode === this) {
      this.removeChild(this.canvas);
    }
    this.canvas = null;
  }

  attributeChangedCallback(_name: string, oldValue: string | null, newValue: string | null): void {
    if (oldValue === newValue) return;
    if (!this.customProps) {
      this.syncFromAttributes();
    }
  }

  private ensureMounted(): void {
    if (this.player) return;
    if (this.style && (!this.style.position || this.style.position === 'static')) {
      this.style.position = 'relative';
    }
    if (this.style && !this.style.display) {
      this.style.display = 'block';
    }

    const doc = this.ownerDocument ?? globalThis.document;
    if (doc && typeof doc.createElement === 'function') {
      const canvas = doc.createElement('canvas');
      canvas.setAttribute('data-nv-particles-canvas', '');
      canvas.setAttribute('aria-hidden', 'true');
      canvas.style.position = 'absolute';
      canvas.style.inset = '0';
      canvas.style.width = '100%';
      canvas.style.height = '100%';
      canvas.style.pointerEvents = 'none';
      this.appendChild(canvas);
      this.canvas = canvas;
    }

    this.player = new ParticlesPlayer({
      canvas: this.canvas,
      props: this.customProps ?? this.buildPropsFromAttributes(),
      onBurstComplete: () => {
        if (typeof globalThis.CustomEvent === 'function' && typeof this.dispatchEvent === 'function') {
          this.dispatchEvent(new CustomEvent('nv-burst-complete', { bubbles: false }));
        }
      },
    });

    if (typeof globalThis.ResizeObserver === 'function' && this.canvas) {
      this.resizeObserver = new ResizeObserver(() => {
        this.player?.resizeFromCanvas();
      });
      this.resizeObserver.observe(this);
    }
  }

  private buildPropsFromAttributes(): ParticlesProps {
    const preset = parsePreset(this.getAttribute('preset'));
    const burstAttr = this.getAttribute('burst-seq');
    const countAttr = this.getAttribute('count');
    const lifeAttr = this.getAttribute('lifetime-ms');
    const modeAttr = this.getAttribute('mode');

    const overrides: ParticlesPropsInput = {
      burstSeq: burstAttr !== null ? Number.parseInt(burstAttr, 10) || 0 : 0,
      mode: modeAttr === 'stream' ? NvEmissionMode.STREAM : NvEmissionMode.BURST,
      reducedMotion: parseBoolAttr(this, 'reduced-motion'),
      paused: parseBoolAttr(this, 'paused'),
      clipToBounds: parseBoolAttr(this, 'clip-to-bounds'),
    };
    if (countAttr !== null) {
      const n = Number.parseInt(countAttr, 10);
      if (Number.isFinite(n) && n > 0) overrides.count = n;
    }
    if (lifeAttr !== null) {
      const n = Number.parseInt(lifeAttr, 10);
      if (Number.isFinite(n) && n > 0) overrides.lifetimeMs = n;
    }
    return presetProps(preset, overrides);
  }

  private syncFromAttributes(): void {
    if (!this.player) return;
    this.player.setProps(this.buildPropsFromAttributes());
  }
}

/** Registers `<nv-particles>` on `customElements` once (safe to call repeatedly). */
export function defineNvParticlesElement(tagName = NV_PARTICLES_TAG): void {
  if (typeof globalThis.customElements === 'undefined') return;
  if (!globalThis.customElements.get(tagName)) {
    globalThis.customElements.define(tagName, NvParticlesElement);
  }
}
