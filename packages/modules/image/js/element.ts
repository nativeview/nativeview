import {
  NvImageFit,
  NvImageSampling,
  imageFitCss,
  imageSamplingCss,
  parseImageFitInput,
  parseImageSamplingInput,
  resolveImageUrl,
  sniffImageMime,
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
    'alt',
    'fit',
    'sampling',
    'position-x',
    'position-y',
  ];

  private _src: string | null = null;
  private _bytes: Uint8Array | null = null;
  private _objectUrl: string | null = null;
  private _alt = '';
  private _fit: number = NvImageFit.COVER;
  private _sampling: number = NvImageSampling.AUTO;
  private _positionX = 0.5;
  private _positionY = 0.5;
  private _connected = false;
  private _imgEl: HTMLImageElement | null = null;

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
    if (v && v.byteLength > 0 && typeof URL !== 'undefined' && typeof Blob !== 'undefined') {
      const copy = new Uint8Array(v.byteLength);
      copy.set(v);
      const blob = new Blob([copy], { type: sniffImageMime(v) });
      this._objectUrl = URL.createObjectURL(blob);
    }
    this.render();
  }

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
    if (this.style && !this.style.display) {
      this.style.display = 'inline-block';
    }
    this.render();
  }

  disconnectedCallback(): void {
    this._connected = false;
    this.revokeObjectUrl();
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

    this.setAttribute('data-nv-image-fit', fitCss);
    this._imgEl.setAttribute('alt', this._alt);
    if (resolved) {
      this._imgEl.setAttribute('src', resolved);
    } else {
      this._imgEl.removeAttribute('src');
    }
    if (this._imgEl.style) {
      this._imgEl.style.objectFit = fitCss;
      this._imgEl.style.objectPosition = `${Math.round(this._positionX * 1000) / 10}% ${Math.round(this._positionY * 1000) / 10}%`;
      this._imgEl.style.imageRendering = samplingCss;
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
