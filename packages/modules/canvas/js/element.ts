import type { NvDrawListError } from '../ts/nv_draw_list.generated.ts';
import { paintDrawList2D } from './painter.ts';

const BaseHTMLElement: typeof HTMLElement =
  typeof HTMLElement !== 'undefined'
    ? HTMLElement
    : (class {} as unknown as typeof HTMLElement);

/**
 * Light-DOM Custom Element `<nv-canvas>` rendering flat `nv.res.draw_list` bytes onto a
 * DPR-scaled `<canvas>` with zero NativeView scene or WASM dependency.
 */
export class NvCanvasElement extends BaseHTMLElement {
  private _drawList: Uint8Array | null = null;
  private _lastError: NvDrawListError | null = null;
  private _canvasEl: HTMLCanvasElement | null = null;
  private _resizeObserver: ResizeObserver | null = null;

  get drawList(): Uint8Array | null {
    return this._drawList;
  }
  set drawList(value: Uint8Array | Uint32Array | null) {
    if (value === null) {
      this._drawList = null;
    } else if (value instanceof Uint8Array) {
      this._drawList = value;
    } else {
      this._drawList = new Uint8Array(value.buffer, value.byteOffset, value.byteLength);
    }
    this.renderNow();
  }

  /** Last validation error returned by `paintDrawList2D`, or `null` when valid/empty. */
  get lastError(): NvDrawListError | null {
    return this._lastError;
  }

  connectedCallback(): void {
    if (this.style && !this.style.display) {
      this.style.display = 'inline-block';
    }
    if (!this._canvasEl && typeof document !== 'undefined') {
      const canvas = document.createElement('canvas');
      canvas.style.display = 'block';
      canvas.style.width = '100%';
      canvas.style.height = '100%';
      this.appendChild(canvas);
      this._canvasEl = canvas;
    }
    if (typeof ResizeObserver !== 'undefined' && !this._resizeObserver) {
      this._resizeObserver = new ResizeObserver(() => {
        this.renderNow();
      });
      this._resizeObserver.observe(this);
    }
    this.renderNow();
  }

  disconnectedCallback(): void {
    this._resizeObserver?.disconnect();
    this._resizeObserver = null;
  }

  renderNow(): void {
    const canvas = this._canvasEl;
    if (!canvas) return;
    const rect = canvas.getBoundingClientRect?.() ?? { width: canvas.width, height: canvas.height };
    const cssW = rect.width;
    const cssH = rect.height;
    if (cssW <= 0 || cssH <= 0) return;

    const dpr =
      typeof window !== 'undefined' && Number.isFinite(window.devicePixelRatio) && window.devicePixelRatio > 0
        ? window.devicePixelRatio
        : 1;
    const targetW = Math.max(1, Math.round(cssW * dpr));
    const targetH = Math.max(1, Math.round(cssH * dpr));
    if (canvas.width !== targetW) canvas.width = targetW;
    if (canvas.height !== targetH) canvas.height = targetH;

    const ctx = canvas.getContext('2d');
    if (!ctx) return;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    if (!this._drawList || this._drawList.byteLength === 0) {
      ctx.clearRect(0, 0, cssW, cssH);
      this._lastError = null;
      return;
    }
    this._lastError = paintDrawList2D(ctx, cssW, cssH, this._drawList);
  }
}

/** Registers the `<nv-canvas>` Light-DOM Custom Element (idempotent). */
export function defineNvCanvasElement(tagName = 'nv-canvas'): void {
  if (typeof customElements === 'undefined') return;
  if (!customElements.get(tagName)) {
    customElements.define(tagName, NvCanvasElement);
  }
}

declare global {
  interface HTMLElementTagNameMap {
    'nv-canvas': NvCanvasElement;
  }
}
