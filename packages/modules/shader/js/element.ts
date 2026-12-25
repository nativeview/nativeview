import { NvShaderPreset } from '../ts/nv_shader_tables.generated.ts';
import { renderShaderPresetRgba } from './presets.ts';
import {
  clampRasterDimension,
  encodeShaderFlags,
  extractGlslFromShaderSourceBytes,
  isShaderRunning,
  parseShaderPreset,
  sanitizeShaderF32,
  validateGlslSource,
  type ShaderPresetInput,
  type ShaderUniformMap,
} from './uniforms.ts';

function parseBoolAttr(value: string | null, defaultValue: boolean): boolean {
  if (value === null) return defaultValue;
  const lower = value.trim().toLowerCase();
  if (lower === 'false' || lower === '0' || lower === 'no') return false;
  return true;
}

function parseNumAttr(value: string | null, defaultValue: number): number {
  if (value === null || value.trim() === '') return defaultValue;
  const n = Number(value);
  return Number.isFinite(n) ? n : defaultValue;
}

const BaseHTMLElement: typeof HTMLElement =
  typeof HTMLElement !== 'undefined'
    ? HTMLElement
    : (class {} as unknown as typeof HTMLElement);

/**
 * Light-DOM Custom Element `<nv-shader>` rendering built-in portable shader presets (or custom
 * GLSL ES 3.00 fragment shaders) onto a DPR-scaled `<canvas>` with 0 Hz idle scheduling when
 * `!animate || paused`.
 */
export class NvShaderElement extends BaseHTMLElement {
  static readonly observedAttributes: readonly string[] = [
    'preset',
    'time-s',
    'animate',
    'paused',
    'clip-to-bounds',
    'corner-radius',
  ];

  private canvasEl: HTMLCanvasElement | null = null;
  private resizeObserver: ResizeObserver | null = null;
  private rafId: number | null = null;
  private startPerfMs = 0;

  private _preset: number = NvShaderPreset.MESH_GRADIENT;
  private _glsl: string | null = null;
  private _sourceBytes: Uint8Array | null = null;
  private _uniforms: ShaderUniformMap | null = null;
  private _timeS = 0;
  private _animate = false;
  private _paused = false;
  private _clipToBounds = true;
  private _cornerRadius = 0;

  get preset(): number {
    return this._preset;
  }
  set preset(value: ShaderPresetInput) {
    const next = parseShaderPreset(value);
    if (this._preset === next) return;
    this._preset = next;
    this.renderFrame();
  }

  get glsl(): string | null {
    return this._glsl;
  }
  set glsl(value: string | null) {
    if (value !== null && !validateGlslSource(value).ok) {
      this._glsl = null;
    } else {
      this._glsl = value;
    }
    this.renderFrame();
  }

  get sourceBytes(): Uint8Array | null {
    return this._sourceBytes;
  }
  set sourceBytes(value: Uint8Array | null) {
    this._sourceBytes = value;
    this._glsl = value ? extractGlslFromShaderSourceBytes(value) : null;
    this.renderFrame();
  }

  get uniforms(): ShaderUniformMap | null {
    return this._uniforms;
  }
  set uniforms(value: ShaderUniformMap | null) {
    this._uniforms = value;
    this.renderFrame();
  }

  get timeS(): number {
    return this._timeS;
  }
  set timeS(value: number) {
    this._timeS = sanitizeShaderF32(value);
    this.startPerfMs = typeof performance !== 'undefined' ? performance.now() : 0;
    this.renderFrame();
  }

  /** Enables continuous animation (`false` stays at 0 Hz). Named `animated` to avoid shadowing `Element.prototype.animate()`. */
  get animated(): boolean {
    return this._animate;
  }
  set animated(value: boolean) {
    const next = Boolean(value);
    if (this._animate === next) return;
    this._animate = next;
    this.startPerfMs = typeof performance !== 'undefined' ? performance.now() : 0;
    this.syncTicker();
    this.renderFrame();
  }

  get paused(): boolean {
    return this._paused;
  }
  set paused(value: boolean) {
    const next = Boolean(value);
    if (this._paused === next) return;
    this._paused = next;
    this.syncTicker();
    this.renderFrame();
  }

  get clipToBounds(): boolean {
    return this._clipToBounds;
  }
  set clipToBounds(value: boolean) {
    this._clipToBounds = Boolean(value);
    this.syncCanvasStyle();
  }

  get cornerRadius(): number {
    return this._cornerRadius;
  }
  set cornerRadius(value: number) {
    this._cornerRadius = Number.isFinite(value) && value >= 0 ? value : 0;
    this.syncCanvasStyle();
  }

  get shaderFlags(): number {
    return encodeShaderFlags(this._animate, this._clipToBounds, this._paused);
  }

  get isRunning(): boolean {
    return isShaderRunning(this.shaderFlags);
  }

  connectedCallback(): void {
    this.ensureCanvas();
    this.syncCanvasStyle();
    this.startPerfMs = typeof performance !== 'undefined' ? performance.now() : 0;
    this.syncTicker();
    this.renderFrame();
  }

  disconnectedCallback(): void {
    this.stopTicker();
    if (this.resizeObserver) {
      this.resizeObserver.disconnect();
      this.resizeObserver = null;
    }
  }

  attributeChangedCallback(name: string, _oldValue: string | null, newValue: string | null): void {
    switch (name) {
      case 'preset':
        this.preset = parseShaderPreset((newValue ?? 'mesh-gradient') as ShaderPresetInput);
        break;
      case 'time-s':
        this.timeS = parseNumAttr(newValue, 0);
        break;
      case 'animate':
        this.animated = parseBoolAttr(newValue, false);
        break;
      case 'paused':
        this.paused = parseBoolAttr(newValue, false);
        break;
      case 'clip-to-bounds':
        this.clipToBounds = parseBoolAttr(newValue, true);
        break;
      case 'corner-radius':
        this.cornerRadius = parseNumAttr(newValue, 0);
        break;
    }
  }

  private ensureCanvas(): void {
    if (this.canvasEl || typeof document === 'undefined') return;
    const canvas = document.createElement('canvas');
    canvas.style.width = '100%';
    canvas.style.height = '100%';
    canvas.style.display = 'block';
    this.canvasEl = canvas;
    this.appendChild(canvas);
    if (typeof ResizeObserver !== 'undefined') {
      this.resizeObserver = new ResizeObserver(() => this.renderFrame());
      this.resizeObserver.observe(this);
    }
  }

  private syncCanvasStyle(): void {
    const style = (this as unknown as { style?: CSSStyleDeclaration }).style;
    if (!style) return;
    if (!style.display) style.display = 'block';
    style.overflow = this._clipToBounds ? 'hidden' : 'visible';
    style.borderRadius = this._clipToBounds && this._cornerRadius > 0 ? `${this._cornerRadius}px` : '';
  }

  private syncTicker(): void {
    if (this.isRunning && typeof requestAnimationFrame !== 'undefined') {
      if (this.rafId === null) {
        this.rafId = requestAnimationFrame(this.onFrame);
      }
    } else {
      this.stopTicker();
    }
  }

  private stopTicker(): void {
    if (this.rafId !== null && typeof cancelAnimationFrame !== 'undefined') {
      cancelAnimationFrame(this.rafId);
    }
    this.rafId = null;
  }

  private readonly onFrame = (): void => {
    this.rafId = null;
    if (!this.isRunning) return;
    this.renderFrame();
    if (this.isRunning && typeof requestAnimationFrame !== 'undefined') {
      this.rafId = requestAnimationFrame(this.onFrame);
    }
  };

  renderFrame(): void {
    const canvas = this.canvasEl;
    if (!canvas) return;
    const rect = typeof canvas.getBoundingClientRect === 'function' ? canvas.getBoundingClientRect() : null;
    const dpr = typeof window !== 'undefined' && Number.isFinite(window.devicePixelRatio) ? window.devicePixelRatio : 1;
    const w = clampRasterDimension((rect?.width || 64) * dpr);
    const h = clampRasterDimension((rect?.height || 64) * dpr);
    if (w <= 0 || h <= 0) return;
    if (canvas.width !== w) canvas.width = w;
    if (canvas.height !== h) canvas.height = h;
    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    const elapsed =
      this.isRunning && typeof performance !== 'undefined'
        ? Math.max(0, (performance.now() - this.startPerfMs) * 0.001)
        : 0;
    const t = sanitizeShaderF32(this._timeS + elapsed);
    const imgData = ctx.createImageData(w, h);
    renderShaderPresetRgba(this._preset, w, h, t, imgData.data, this._uniforms);
    ctx.putImageData(imgData, 0, 0);
  }
}

export function defineNvShaderElement(tagName = 'nv-shader'): void {
  if (typeof customElements === 'undefined') return;
  if (!customElements.get(tagName)) {
    customElements.define(tagName, NvShaderElement);
  }
}
