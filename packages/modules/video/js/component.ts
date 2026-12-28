import { NvMediaSessionElement, parseNumAttr } from '@nativeview/host';
import {
  VIDEO_BIND_EVENT,
  VIDEO_INITIAL_SRC_ATTR,
  VIDEO_PIP_ATTR,
  VIDEO_SESSION_ATTR,
} from '../web/js/host.js';

export type NvVideoFit = 'contain' | 'cover' | 'fill' | 'none' | 'scale-down';

export interface NvVideoProps {
  sessionId?: number;
  fit?: NvVideoFit;
  positionX?: number;
  positionY?: number;
  viewX?: number;
  viewY?: number;
  viewW?: number;
  viewH?: number;
  controls?: boolean;
  pip?: boolean;
  posterUri?: string;
  initialSrc?: string;
}

const OBSERVED_ATTRIBUTES = [
  'session-id',
  'fit',
  'position-x',
  'position-y',
  'view-x',
  'view-y',
  'view-w',
  'view-h',
  'controls',
  'pip',
  'poster-uri',
  'initial-src',
] as const;

function normalizeFit(value: string | null | undefined): NvVideoFit {
  if (value === 'cover' || value === 'fill' || value === 'none' || value === 'scale-down') return value;
  return 'contain';
}

/**
 * Light-DOM Custom Element `<nv-video>` mounting a native `<video playsinline>` element bound to
 * `@nativeview/video`'s `WebVideoHost` / `VideoClient` via `nvvideoplayer` events.
 */
export class NvVideoElement extends NvMediaSessionElement<NvVideoFit> {
  static readonly observedAttributes: readonly string[] = OBSERVED_ATTRIBUTES;

  private _video: HTMLVideoElement | null = null;
  private _positionX = 0.5;
  private _positionY = 0.5;
  private _viewX = 0;
  private _viewY = 0;
  private _viewW = 1;
  private _viewH = 1;
  private _controls = true;
  private _pip = false;
  private _posterUri = '';
  private _initialSrc = '';

  constructor() {
    super('contain');
  }

  protected override normalizeFit(value: string | null | undefined): NvVideoFit {
    return normalizeFit(value);
  }

  get videoElement(): HTMLVideoElement | null {
    return this._video;
  }

  get controls(): boolean {
    return this._controls;
  }

  set controls(value: boolean) {
    const next = Boolean(value);
    if (this._controls === next) return;
    this._controls = next;
    this.syncVideoElement();
  }

  get pip(): boolean {
    return this._pip;
  }

  set pip(value: boolean) {
    const next = Boolean(value);
    if (this._pip === next) return;
    this._pip = next;
    this.syncVideoElement();
  }

  get positionX(): number { return this._positionX; }
  set positionX(v: number) { if (Number.isFinite(v)) { this._positionX = v; this.syncVideoElement(); } }

  get positionY(): number { return this._positionY; }
  set positionY(v: number) { if (Number.isFinite(v)) { this._positionY = v; this.syncVideoElement(); } }

  get viewX(): number { return this._viewX; }
  set viewX(v: number) { if (Number.isFinite(v)) { this._viewX = v; this.syncVideoElement(); } }

  get viewY(): number { return this._viewY; }
  set viewY(v: number) { if (Number.isFinite(v)) { this._viewY = v; this.syncVideoElement(); } }

  get viewW(): number { return this._viewW; }
  set viewW(v: number) { if (Number.isFinite(v)) { this._viewW = v; this.syncVideoElement(); } }

  get viewH(): number { return this._viewH; }
  set viewH(v: number) { if (Number.isFinite(v)) { this._viewH = v; this.syncVideoElement(); } }

  get posterUri(): string {
    return this._posterUri;
  }

  set posterUri(value: string) {
    const next = String(value ?? '');
    if (this._posterUri === next) return;
    this._posterUri = next;
    this.syncVideoElement();
  }

  get initialSrc(): string {
    return this._initialSrc;
  }

  set initialSrc(value: string) {
    const next = String(value ?? '');
    if (this._initialSrc === next) return;
    this._initialSrc = next;
    this.syncVideoElement();
  }

  connectedCallback(): void {
    this.ensureVideoElement();
    this.syncVideoElement();
  }

  disconnectedCallback(): void {
    if (this._video) {
      this._video.setAttribute(VIDEO_SESSION_ATTR, '0');
      this.dispatchBindEvent(this._video);
    }
  }

  attributeChangedCallback(name: string, _oldValue: string | null, newValue: string | null): void {
    switch (name) {
      case 'session-id': {
        const parsed = newValue !== null ? Number(newValue) : 0;
        this._sessionId = Number.isFinite(parsed) && parsed > 0 ? Math.trunc(parsed) : 0;
        break;
      }
      case 'fit':
        this._fit = normalizeFit(newValue);
        break;
      case 'position-x':
        this._positionX = parseNumAttr(newValue, 0.5);
        break;
      case 'position-y':
        this._positionY = parseNumAttr(newValue, 0.5);
        break;
      case 'view-x':
        this._viewX = parseNumAttr(newValue, 0);
        break;
      case 'view-y':
        this._viewY = parseNumAttr(newValue, 0);
        break;
      case 'view-w':
        this._viewW = parseNumAttr(newValue, 1);
        break;
      case 'view-h':
        this._viewH = parseNumAttr(newValue, 1);
        break;
      case 'controls':
        this._controls = newValue !== null && newValue !== 'false';
        break;
      case 'pip':
        this._pip = newValue !== null && newValue !== 'false';
        break;
      case 'poster-uri':
        this._posterUri = newValue ?? '';
        break;
      case 'initial-src':
        this._initialSrc = newValue ?? '';
        break;
      default:
        return;
    }
    this.syncVideoElement();
  }

  private ensureVideoElement(): HTMLVideoElement | null {
    if (this._video) return this._video;
    if (typeof document === 'undefined') return null;
    const video = document.createElement('video');
    video.setAttribute('playsinline', '');
    video.style.width = '100%';
    video.style.height = '100%';
    video.style.display = 'block';
    this.appendChild(video);
    this._video = video;
    return video;
  }

  private dispatchBindEvent(video: HTMLVideoElement): void {
    if (typeof Event === 'undefined') return;
    video.dispatchEvent(new Event(VIDEO_BIND_EVENT, { bubbles: true }));
  }

  protected override syncVideoElement(): void {
    const video = this._video;
    if (!video) return;
    video.style.objectFit = this._fit;
    if (this._positionX !== 0.5 || this._positionY !== 0.5) {
      video.style.objectPosition = `${Math.round(this._positionX * 1000) / 10}% ${Math.round(this._positionY * 1000) / 10}%`;
    } else {
      video.style.objectPosition = '';
    }
    const isFullVb = this._viewX === 0 && this._viewY === 0 && this._viewW === 1 && this._viewH === 1;
    if (!isFullVb) {
      const value = `xywh(${Math.round(this._viewX * 1000) / 10}% ${Math.round(this._viewY * 1000) / 10}% ${Math.round(Math.max(0, this._viewW) * 1000) / 10}% ${Math.round(Math.max(0, this._viewH) * 1000) / 10}%)`;
      if (typeof video.style.setProperty === 'function') {
        video.style.setProperty('object-view-box', value);
      } else {
        (video.style as unknown as Record<string, string>)['object-view-box'] = value;
      }
    } else if (typeof video.style.removeProperty === 'function') {
      video.style.removeProperty('object-view-box');
    } else {
      delete (video.style as unknown as Record<string, string>)['object-view-box'];
    }
    video.controls = this._controls;
    if (this._controls) {
      video.setAttribute('controls', '');
    } else {
      video.removeAttribute('controls');
    }
    if (this._pip) {
      video.setAttribute(VIDEO_PIP_ATTR, '1');
    } else {
      video.removeAttribute(VIDEO_PIP_ATTR);
    }
    if (this._posterUri.length > 0) {
      video.setAttribute('poster', this._posterUri);
    } else {
      video.removeAttribute('poster');
    }
    if (this._initialSrc.length > 0) {
      video.setAttribute(VIDEO_INITIAL_SRC_ATTR, this._initialSrc);
    } else {
      video.removeAttribute(VIDEO_INITIAL_SRC_ATTR);
    }
    video.setAttribute(VIDEO_SESSION_ATTR, String(this._sessionId));
    this.dispatchBindEvent(video);
  }
}

export function defineNvVideoElement(tagName = 'nv-video'): typeof NvVideoElement {
  if (typeof customElements !== 'undefined' && !customElements.get(tagName)) {
    customElements.define(tagName, NvVideoElement);
  }
  return NvVideoElement;
}

defineNvVideoElement();

declare global {
  interface HTMLElementTagNameMap {
    'nv-video': NvVideoElement;
  }
}
