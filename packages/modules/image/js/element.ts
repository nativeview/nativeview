import {
  NvImageFit,
  NvImageSampling,
  imageFitCss,
  imageSamplingCss,
  parseImageFitInput,
  parseImageSamplingInput,
  resolveImageUrl,
  sanitizeSrcset,
  sniffImageMime,
  validatePlaceholderUrl,
  validateSizes,
  type ImageFitInput,
  type ImageSamplingInput,
} from './framing.ts';

function parseFractionAttr(value: string | null, fallback: number): number {
  if (value === null || value.trim() === '') return fallback;
  const n = Number(value);
  return Number.isFinite(n) ? Math.min(1, Math.max(0, n)) : fallback;
}

const BaseHTMLElement: typeof HTMLElement =
  typeof HTMLElement !== 'undefined'
    ? HTMLElement
    : (class {} as unknown as typeof HTMLElement);

/**
 * Light-DOM Custom Element `<nv-image>` rendering native `<img>` with `asset://` resolution,
 * inline `Uint8Array` bytes (via managed `Blob` object URLs), `object-fit`, `object-position`,
 * and `image-rendering` sampling — zero NativeView scene or WASM dependency.
 */
export class NvImageElement extends BaseHTMLElement {
  static readonly observedAttributes: readonly string[] = [
    'src',
    'srcset',
    'sizes',
    'placeholder-uri',
    'blur-up',
    'inset-ring',
    'lazy',
    'intrinsic-width',
    'intrinsic-height',
    'alt',
    'fit',
    'sampling',
    'position-x',
    'position-y',
  ];

  private _src: string | null = null;
  private _srcset: string | null = null;
  private _sizes: string | null = null;
  private _placeholderUri: string | null = null;
  private _blurUp = false;
  private _insetRing = false;
  private _lazy = false;
  private _intrinsicWidth = 0;
  private _intrinsicHeight = 0;
  private _bytes: Uint8Array | null = null;
  private _objectUrl: string | null = null;
  private _alt = '';
  private _fit: number = NvImageFit.COVER;
  private _sampling: number = NvImageSampling.AUTO;
  private _positionX = 0.5;
  private _positionY = 0.5;
  private _connected = false;
  private _imgEl: HTMLImageElement | null = null;
  private _revealGen = 0;
  private _detachReveal: (() => void) | null = null;

  get src(): string | null {
    return this._src;
  }
  set src(v: string | null) {
    this._src = v;
    if (v !== null) {
      this._bytes = null;
      this.revokeObjectUrl();
    }
    this.render();
  }

  get bytes(): Uint8Array | null {
    return this._bytes;
  }
  set bytes(v: Uint8Array | null) {
    this._bytes = v;
    this.revokeObjectUrl();
    this.ensureBlobUrl();
    this.render();
  }

  private ensureBlobUrl(): void {
    const v = this._bytes;
    if (!this._objectUrl && v && v.byteLength > 0 && typeof URL !== 'undefined' && typeof Blob !== 'undefined') {
      // Zero-copy handover for ArrayBuffer-backed views; copy only SharedArrayBuffer views (Blob rejects SAB).
      const part: BlobPart = v.buffer instanceof ArrayBuffer ? (v as unknown as BlobPart) : new Uint8Array(v);
      const blob = new Blob([part], { type: sniffImageMime(v) });
      this._objectUrl = URL.createObjectURL(blob);
    }
  }

  get srcset(): string | null { return this._srcset; }
  set srcset(v: string | null) { this._srcset = v; this.render(); }

  get sizes(): string | null { return this._sizes; }
  set sizes(v: string | null) { this._sizes = v; this.render(); }

  get placeholderUri(): string | null { return this._placeholderUri; }
  set placeholderUri(v: string | null) { this._placeholderUri = v; this.render(); }

  get blurUp(): boolean { return this._blurUp; }
  set blurUp(v: boolean) { this._blurUp = Boolean(v); this.render(); }

  get insetRing(): boolean { return this._insetRing; }
  set insetRing(v: boolean) { this._insetRing = Boolean(v); this.render(); }

  get lazy(): boolean { return this._lazy; }
  set lazy(v: boolean) { this._lazy = Boolean(v); this.render(); }

  get intrinsicWidth(): number { return this._intrinsicWidth; }
  set intrinsicWidth(v: number) { this._intrinsicWidth = Number.isFinite(v) && v > 0 ? Math.trunc(v) : 0; this.render(); }

  get intrinsicHeight(): number { return this._intrinsicHeight; }
  set intrinsicHeight(v: number) { this._intrinsicHeight = Number.isFinite(v) && v > 0 ? Math.trunc(v) : 0; this.render(); }

  get alt(): string {
    return this._alt;
  }
  set alt(v: string) {
    this._alt = v ?? '';
    this.render();
  }

  get fit(): number {
    return this._fit;
  }
  set fit(v: ImageFitInput) {
    this._fit = parseImageFitInput(v);
    this.render();
  }

  get sampling(): number {
    return this._sampling;
  }
  set sampling(v: ImageSamplingInput) {
    this._sampling = parseImageSamplingInput(v);
    this.render();
  }

  get positionX(): number {
    return this._positionX;
  }
  set positionX(v: number) {
    this._positionX = Number.isFinite(v) ? Math.min(1, Math.max(0, v)) : 0.5;
    this.render();
  }

  get positionY(): number {
    return this._positionY;
  }
  set positionY(v: number) {
    this._positionY = Number.isFinite(v) ? Math.min(1, Math.max(0, v)) : 0.5;
    this.render();
  }

  /** Effective resolved URL passed to `<img src>` (sanitized URL or managed Blob URL). */
  get resolvedSrc(): string | null {
    if (this._objectUrl) return this._objectUrl;
    return resolveImageUrl(this._src);
  }

  connectedCallback(): void {
    this._connected = true;
    this.ensureBlobUrl();
    if (this.style && !this.style.display) {
      this.style.display = 'inline-block';
    }
    this.render();
  }

  disconnectedCallback(): void {
    this._connected = false;
    this.clearRevealListeners();
    this.revokeObjectUrl();
  }

  private clearRevealListeners(): void {
    if (this._detachReveal) {
      this._detachReveal();
      this._detachReveal = null;
    }
  }

  attributeChangedCallback(name: string, _oldValue: string | null, newValue: string | null): void {
    switch (name) {
      case 'src':
        this._src = newValue;
        if (newValue !== null) {
          this._bytes = null;
          this.revokeObjectUrl();
        }
        break;
      case 'srcset':
        this._srcset = newValue;
        break;
      case 'sizes':
        this._sizes = newValue;
        break;
      case 'placeholder-uri':
        this._placeholderUri = newValue;
        break;
      case 'blur-up':
        this._blurUp = newValue !== null && newValue !== 'false';
        break;
      case 'inset-ring':
        this._insetRing = newValue !== null && newValue !== 'false';
        break;
      case 'lazy':
        this._lazy = newValue !== null && newValue !== 'false';
        break;
      case 'intrinsic-width': {
        const w = newValue !== null ? Number(newValue) : 0;
        this._intrinsicWidth = Number.isFinite(w) && w > 0 ? Math.trunc(w) : 0;
        break;
      }
      case 'intrinsic-height': {
        const h = newValue !== null ? Number(newValue) : 0;
        this._intrinsicHeight = Number.isFinite(h) && h > 0 ? Math.trunc(h) : 0;
        break;
      }
      case 'alt':
        this._alt = newValue ?? '';
        break;
      case 'fit':
        this._fit = parseImageFitInput(newValue as ImageFitInput | null);
        break;
      case 'sampling':
        this._sampling = parseImageSamplingInput(newValue as ImageSamplingInput | null);
        break;
      case 'position-x':
        this._positionX = parseFractionAttr(newValue, 0.5);
        break;
      case 'position-y':
        this._positionY = parseFractionAttr(newValue, 0.5);
        break;
      default:
        return;
    }
    this.render();
  }

  render(): void {
    if (!this._connected || typeof document === 'undefined') return;
    if (!this._imgEl) {
      const img = document.createElement('img');
      if (img.style) {
        img.style.width = '100%';
        img.style.height = '100%';
        img.style.display = 'block';
      }
      this.appendChild(img);
      this._imgEl = img;
    }

    const fitCss = imageFitCss(this._fit);
    const samplingCss = imageSamplingCss(this._sampling);
    const resolved = this.resolvedSrc;
    const safeSrcset = this._objectUrl ? null : sanitizeSrcset(this._srcset);
    const safeSizes = safeSrcset ? validateSizes(this._sizes) : null;
    const safePlaceholder = this._blurUp ? validatePlaceholderUrl(this._placeholderUri) : null;

    this.setAttribute('data-nv-image-fit', fitCss);
    this._imgEl.setAttribute('alt', this._alt);
    if (this._lazy && resolved && !resolved.startsWith('data:') && !resolved.startsWith('blob:')) {
      this._imgEl.setAttribute('loading', 'lazy');
    } else {
      this._imgEl.removeAttribute('loading');
    }
    if (safeSizes) {
      this._imgEl.setAttribute('sizes', safeSizes);
    } else {
      this._imgEl.removeAttribute('sizes');
    }
    if (safeSrcset) {
      this._imgEl.setAttribute('srcset', safeSrcset);
    } else {
      this._imgEl.removeAttribute('srcset');
    }
    if (resolved) {
      this._imgEl.setAttribute('src', resolved);
    } else {
      this._imgEl.removeAttribute('src');
    }
    if (this._intrinsicWidth > 0 && this._intrinsicHeight > 0) {
      this._imgEl.setAttribute('width', String(this._intrinsicWidth));
      this._imgEl.setAttribute('height', String(this._intrinsicHeight));
    } else {
      this._imgEl.removeAttribute('width');
      this._imgEl.removeAttribute('height');
    }
    if (this._imgEl.style) {
      this._imgEl.style.objectFit = fitCss;
      this._imgEl.style.objectPosition = `${Math.round(this._positionX * 1000) / 10}% ${Math.round(this._positionY * 1000) / 10}%`;
      this._imgEl.style.imageRendering = samplingCss;
      if (this._intrinsicWidth > 0 && this._intrinsicHeight > 0) {
        this._imgEl.style.aspectRatio = `${this._intrinsicWidth} / ${this._intrinsicHeight}`;
      } else {
        this._imgEl.style.aspectRatio = '';
      }
      if (this._insetRing) {
        this._imgEl.style.outline = '1px solid color-mix(in srgb, currentColor 12%, transparent)';
        this._imgEl.style.outlineOffset = '-1px';
      } else {
        this._imgEl.style.outline = '';
        this._imgEl.style.outlineOffset = '';
      }
      const reducedMotion =
        typeof window !== 'undefined' &&
        typeof window.matchMedia === 'function' &&
        window.matchMedia('(prefers-reduced-motion: reduce)').matches;
      this.clearRevealListeners();
      if (safePlaceholder && resolved && !(this._imgEl.complete && this._imgEl.naturalWidth > 0)) {
        const gen = ++this._revealGen;
        const imgEl = this._imgEl;
        const escaped = safePlaceholder.replace(/\\/g, '\\\\').replace(/"/g, '\\"');
        imgEl.style.backgroundImage = `url("${escaped}")`;
        imgEl.style.backgroundSize = 'cover';
        imgEl.style.backgroundPosition = 'center';
        imgEl.style.backgroundRepeat = 'no-repeat';
        imgEl.style.filter = reducedMotion ? '' : 'blur(12px)';
        imgEl.style.transition = reducedMotion ? 'none' : 'filter 220ms ease-out';
        const clearBlur = () => {
          this.clearRevealListeners();
          if (this._revealGen !== gen || !imgEl.style) return;
          imgEl.style.filter = '';
          imgEl.style.backgroundImage = '';
        };
        imgEl.addEventListener('load', clearBlur);
        imgEl.addEventListener('error', clearBlur);
        this._detachReveal = () => {
          imgEl.removeEventListener('load', clearBlur);
          imgEl.removeEventListener('error', clearBlur);
        };
      } else {
        this._revealGen++;
        this._imgEl.style.backgroundImage = '';
        this._imgEl.style.filter = '';
        this._imgEl.style.transition = '';
      }
    }
  }

  private revokeObjectUrl(): void {
    if (this._objectUrl && typeof URL !== 'undefined') {
      URL.revokeObjectURL(this._objectUrl);
      this._objectUrl = null;
    }
  }
}

/**
 * Registers the `<nv-image>` Light-DOM Custom Element (idempotent).
 */
export function defineNvImageElement(tagName = 'nv-image'): void {
  if (typeof customElements === 'undefined') return;
  if (!customElements.get(tagName)) {
    customElements.define(tagName, NvImageElement);
  }
}

declare global {
  interface HTMLElementTagNameMap {
    'nv-image': NvImageElement;
  }
}
