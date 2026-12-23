import type { SvgClient } from '../web/ts/svg_hybrid.generated.ts';
import {
  renderSvgPictureToCanvas,
  toSvgPictureBytes,
  type SvgFitMode,
} from './renderer.ts';

export type SvgTintInput = number | string | null | undefined;

const MARKUP_CACHE_MAX = 64;
const markupCache = new Map<string, Uint8Array>();
let defaultSvgClient: SvgClient | null = null;

/**
 * Registers a default `SvgClient` used by `<nv-svg>` elements when compiling `markup`
 * strings without an explicit per-element `client` property.
 */
export function setDefaultSvgClient(client: SvgClient | null): void {
  defaultSvgClient = client;
}

export function getDefaultSvgClient(): SvgClient | null {
  return defaultSvgClient;
}

export function clearSvgMarkupCache(): void {
  markupCache.clear();
}

export function compileSvgMarkupCached(markup: string, client: SvgClient): Uint8Array {
  const cached = markupCache.get(markup);
  if (cached) return cached;
  const compiled = client.parseMarkup(markup);
  if (markupCache.size >= MARKUP_CACHE_MAX) {
    const oldest = markupCache.keys().next().value;
    if (oldest !== undefined) markupCache.delete(oldest);
  }
  markupCache.set(markup, compiled);
  return compiled;
}

export function parseSvgFitInput(value: string | null | undefined): SvgFitMode {
  if (value) {
    const lower = value.trim().toLowerCase();
    if (lower === 'cover') return 'cover';
    if (lower === 'fill') return 'fill';
  }
  return 'contain';
}

/** Parses `#RGB`, `#RGBA`, `#RRGGBB`, `#RRGGBBAA`, or a packed `r | g<<8 | b<<16 | a<<24` number. */
export function parseSvgTintInput(value: SvgTintInput): number | null {
  if (value === null || value === undefined) return null;
  if (typeof value === 'number') return Number.isFinite(value) ? value >>> 0 : null;
  const s = value.trim();
  if (!s) return null;
  if (s.startsWith('#')) {
    const hex = s.slice(1);
    if (hex.length === 3 || hex.length === 4) {
      const r = parseInt(hex[0] + hex[0], 16);
      const g = parseInt(hex[1] + hex[1], 16);
      const b = parseInt(hex[2] + hex[2], 16);
      const a = hex.length === 4 ? parseInt(hex[3] + hex[3], 16) : 255;
      if ([r, g, b, a].every((v) => !Number.isNaN(v))) {
        return (r | (g << 8) | (b << 16) | (a << 24)) >>> 0;
      }
    } else if (hex.length === 6 || hex.length === 8) {
      const r = parseInt(hex.slice(0, 2), 16);
      const g = parseInt(hex.slice(2, 4), 16);
      const b = parseInt(hex.slice(4, 6), 16);
      const a = hex.length === 8 ? parseInt(hex.slice(6, 8), 16) : 255;
      if ([r, g, b, a].every((v) => !Number.isNaN(v))) {
        return (r | (g << 8) | (b << 16) | (a << 24)) >>> 0;
      }
    }
  }
  return null;
}

function parseBoolAttr(value: string | null): boolean {
  if (value === null) return false;
  const lower = value.trim().toLowerCase();
  return lower !== 'false' && lower !== '0' && lower !== 'no';
}

const BaseHTMLElement: typeof HTMLElement =
  typeof HTMLElement !== 'undefined'
    ? HTMLElement
    : (class {} as unknown as typeof HTMLElement);

/**
 * Light-DOM Custom Element `<nv-svg>` rendering compiled flat `nv.res.svg_picture` buffers or
 * `<svg>` XML markup (compiled once via `SvgClient` and cached) onto a DPR-scaled `<canvas>`.
 */
export class NvSvgElement extends BaseHTMLElement {
  static readonly observedAttributes: readonly string[] = [
    'fit',
    'tint',
    'opacity',
    'mirror-directional',
    'markup',
  ];

  private canvasEl: HTMLCanvasElement | null = null;
  private resizeObserver: ResizeObserver | null = null;
  private _picture: Uint8Array | null = null;
  private _markup: string | null = null;
  private _client: SvgClient | null = null;
  private _fit: SvgFitMode = 'contain';
  private _tintRgba: number | null = null;
  private _opacity = 1;
  private _mirrorDirectional = false;

  get picture(): Uint8Array | null {
    return this._picture;
  }
  set picture(value: Uint8Array | Uint32Array | null) {
    this._markup = null;
    this._picture = value ? toSvgPictureBytes(value) : null;
    this.renderNow();
  }

  get markup(): string | null {
    return this._markup;
  }
  set markup(value: string | null) {
    this._markup = value;
    this.compileMarkupIfNeeded();
    this.renderNow();
  }

  get client(): SvgClient | null {
    return this._client;
  }
  set client(value: SvgClient | null) {
    this._client = value;
    if (this._markup) {
      this.compileMarkupIfNeeded();
      this.renderNow();
    }
  }

  get fit(): SvgFitMode {
    return this._fit;
  }
  set fit(value: SvgFitMode) {
    this._fit = parseSvgFitInput(value);
    this.renderNow();
  }

  get tint(): number | null {
    return this._tintRgba;
  }
  set tint(value: SvgTintInput) {
    this._tintRgba = parseSvgTintInput(value);
    this.renderNow();
  }

  get opacity(): number {
    return this._opacity;
  }
  set opacity(value: number) {
    this._opacity = Number.isFinite(value) ? Math.max(0, Math.min(1, value)) : 1;
    this.renderNow();
  }

  get mirrorDirectional(): boolean {
    return this._mirrorDirectional;
  }
  set mirrorDirectional(value: boolean) {
    this._mirrorDirectional = Boolean(value);
    this.renderNow();
  }

  connectedCallback(): void {
    if (typeof document === 'undefined') return;
    if (!this.canvasEl) {
      const canvas = document.createElement('canvas');
      canvas.style.display = 'block';
      canvas.style.width = '100%';
      canvas.style.height = '100%';
      this.appendChild(canvas);
      this.canvasEl = canvas;
    }
    if (typeof ResizeObserver !== 'undefined' && !this.resizeObserver) {
      this.resizeObserver = new ResizeObserver(() => this.renderNow());
      this.resizeObserver.observe(this);
    }
    this.compileMarkupIfNeeded();
    this.renderNow();
  }

  disconnectedCallback(): void {
    if (this.resizeObserver) {
      this.resizeObserver.disconnect();
      this.resizeObserver = null;
    }
  }

  attributeChangedCallback(name: string, _oldValue: string | null, newValue: string | null): void {
    switch (name) {
      case 'fit':
        this._fit = parseSvgFitInput(newValue);
        break;
      case 'tint':
        this._tintRgba = parseSvgTintInput(newValue);
        break;
      case 'opacity': {
        const n = newValue === null ? 1 : Number(newValue);
        this._opacity = Number.isFinite(n) ? Math.max(0, Math.min(1, n)) : 1;
        break;
      }
      case 'mirror-directional':
        this._mirrorDirectional = parseBoolAttr(newValue);
        break;
      case 'markup':
        this._markup = newValue;
        this.compileMarkupIfNeeded();
        break;
      default:
        return;
    }
    this.renderNow();
  }

  private compileMarkupIfNeeded(): void {
    if (!this._markup) return;
    const activeClient = this._client ?? defaultSvgClient;
    if (!activeClient) return;
    try {
      this._picture = compileSvgMarkupCached(this._markup, activeClient);
    } catch {
      this._picture = null;
    }
  }

  renderNow(): boolean {
    const canvas = this.canvasEl;
    if (!canvas || !this._picture) return false;
    const rect = this.getBoundingClientRect();
    const cssW = rect.width || canvas.clientWidth || 0;
    const cssH = rect.height || canvas.clientHeight || 0;
    if (cssW <= 0 || cssH <= 0) return false;

    const dpr = typeof window !== 'undefined' && window.devicePixelRatio ? window.devicePixelRatio : 1;
    const pxW = Math.max(1, Math.round(cssW * dpr));
    const pxH = Math.max(1, Math.round(cssH * dpr));
    if (canvas.width !== pxW || canvas.height !== pxH) {
      canvas.width = pxW;
      canvas.height = pxH;
    }
    const ctx = canvas.getContext('2d');
    if (!ctx) return false;
    ctx.setTransform(1, 0, 0, 1, 0, 0);
    ctx.clearRect(0, 0, pxW, pxH);
    ctx.scale(dpr, dpr);
    const isRtl =
      this._mirrorDirectional &&
      typeof getComputedStyle === 'function' &&
      getComputedStyle(this).direction === 'rtl';
    return renderSvgPictureToCanvas(ctx, this._picture, cssW, cssH, {
      fit: this._fit,
      tintRgba: this._tintRgba,
      opacity: this._opacity,
      mirrorHorizontal: isRtl,
    });
  }
}

export function defineNvSvgElement(tagName = 'nv-svg'): void {
  if (typeof customElements === 'undefined') return;
  if (!customElements.get(tagName)) {
    customElements.define(tagName, NvSvgElement);
  }
}
