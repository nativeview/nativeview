export const GPU_SURFACE_ATTR = 'data-nv-gpu-surface';
export const GPU_SURFACE_ID_ATTR = 'data-nv-gpu-surface-id';
export const GPU_FRAME_REV_ATTR = 'data-nv-gpu-frame-rev';

export interface NvGpuCanvasProps {
  surfaceId?: number;
  frameRev?: number;
  width?: number;
  height?: number;
}

const OBSERVED_ATTRIBUTES = ['surface-id', 'frame-rev', 'width', 'height'] as const;

const BaseHTMLElement: typeof HTMLElement =
  typeof HTMLElement !== 'undefined'
    ? HTMLElement
    : (class {} as unknown as typeof HTMLElement);

/**
 * Light-DOM Custom Element `<nv-gpu-canvas>` mounting a `<canvas>` element carrying the
 * `data-nv-gpu-surface-*` attributes and a direct `presentRgba(width, height, rgba)` helper
 * for CPU frame publishing without a Rust scene surface.
 */
export class NvGpuCanvasElement extends BaseHTMLElement {
  static readonly observedAttributes: readonly string[] = OBSERVED_ATTRIBUTES;

  private _canvas: HTMLCanvasElement | null = null;
  private _surfaceId = 0;
  private _frameRev = 0;
  private _width = 0;
  private _height = 0;

  get canvasElement(): HTMLCanvasElement | null {
    return this._canvas;
  }

  get surfaceId(): number {
    return this._surfaceId;
  }

  set surfaceId(value: number) {
    const next = Number.isFinite(value) && value > 0 ? Math.trunc(value) : 0;
    if (this._surfaceId === next) return;
    this._surfaceId = next;
    this.syncCanvas();
  }

  get frameRev(): number {
    return this._frameRev;
  }

  set frameRev(value: number) {
    const next = Number.isFinite(value) && value >= 0 ? Math.trunc(value) : 0;
    if (this._frameRev === next) return;
    this._frameRev = next;
    this.syncCanvas();
  }

  connectedCallback(): void {
    this.ensureCanvas();
    this.syncCanvas();
  }

  disconnectedCallback(): void {
    if (this._canvas) {
      this._canvas.setAttribute(GPU_SURFACE_ID_ATTR, '0');
    }
  }

  attributeChangedCallback(name: string, _oldValue: string | null, newValue: string | null): void {
    const parsed = newValue !== null ? Number(newValue) : 0;
    const safe = Number.isFinite(parsed) && parsed >= 0 ? Math.trunc(parsed) : 0;
    switch (name) {
      case 'surface-id':
        this._surfaceId = safe;
        break;
      case 'frame-rev':
        this._frameRev = safe;
        break;
      case 'width':
        this._width = safe;
        break;
      case 'height':
        this._height = safe;
        break;
      default:
        return;
    }
    this.syncCanvas();
  }

  /** Presents a tightly-packed RGBA8 frame onto the inner `<canvas>` via Canvas 2D `putImageData`. */
  presentRgba(width: number, height: number, rgba: Uint8ClampedArray): boolean {
    const canvas = this.ensureCanvas();
    if (!canvas || width <= 0 || height <= 0 || rgba.byteLength < width * height * 4) {
      return false;
    }
    if (canvas.width !== width) canvas.width = width;
    if (canvas.height !== height) canvas.height = height;
    const ctx = canvas.getContext('2d');
    if (!ctx) return false;
    const byteLen = width * height * 4;
    const pixels = new Uint8ClampedArray(byteLen);
    pixels.set(rgba.subarray(0, byteLen));
    const img =
      typeof ImageData !== 'undefined'
        ? new ImageData(pixels, width, height)
        : ({ data: pixels, width, height } as unknown as ImageData);
    ctx.putImageData(img, 0, 0);
    this._frameRev += 1;
    canvas.setAttribute(GPU_FRAME_REV_ATTR, String(this._frameRev));
    return true;
  }

  private ensureCanvas(): HTMLCanvasElement | null {
    if (this._canvas) return this._canvas;
    if (typeof document === 'undefined') return null;
    const canvas = document.createElement('canvas');
    canvas.setAttribute(GPU_SURFACE_ATTR, '1');
    canvas.style.width = '100%';
    canvas.style.height = '100%';
    canvas.style.display = 'block';
    canvas.style.objectFit = 'contain';
    this.appendChild(canvas);
    this._canvas = canvas;
    return canvas;
  }

  private syncCanvas(): void {
    const canvas = this._canvas;
    if (!canvas) return;
    if (this._width > 0 && canvas.width !== this._width) canvas.width = this._width;
    if (this._height > 0 && canvas.height !== this._height) canvas.height = this._height;
    canvas.setAttribute(GPU_SURFACE_ID_ATTR, String(this._surfaceId));
    canvas.setAttribute(GPU_FRAME_REV_ATTR, String(this._frameRev));
  }
}

export function defineNvGpuCanvasElement(tagName = 'nv-gpu-canvas'): typeof NvGpuCanvasElement {
  if (typeof customElements !== 'undefined' && !customElements.get(tagName)) {
    customElements.define(tagName, NvGpuCanvasElement);
  }
  return NvGpuCanvasElement;
}

defineNvGpuCanvasElement();

declare global {
  interface HTMLElementTagNameMap {
    'nv-gpu-canvas': NvGpuCanvasElement;
  }
}
