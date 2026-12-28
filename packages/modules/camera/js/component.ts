import { NvMediaSessionElement, parseNumAttr } from '@nativeview/host';

export type NvCameraPreviewFit = 'cover' | 'contain' | 'fill' | 'none' | 'scale-down';
export type NvCameraPreviewMirror = 'auto' | 'never' | 'always';
export type NvCameraPreviewOrientation =
  | 'auto'
  | 'portrait'
  | 'landscape-left'
  | 'landscape-right'
  | 'portrait-upside-down';

export const CAMERA_PREVIEW_EVENT = 'nvcamerapreview';
export const CAMERA_SESSION_ATTR = 'data-nv-camera-session';
export const CAMERA_FIT_ATTR = 'data-nv-camera-fit';
export const CAMERA_MIRROR_ATTR = 'data-nv-camera-mirror';
export const CAMERA_ORIENTATION_ATTR = 'data-nv-camera-orientation';

export interface NvCameraPreviewProps {
  sessionId?: number;
  fit?: NvCameraPreviewFit;
  positionX?: number;
  positionY?: number;
  viewX?: number;
  viewY?: number;
  viewW?: number;
  viewH?: number;
  mirror?: NvCameraPreviewMirror;
  orientation?: NvCameraPreviewOrientation;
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
  'mirror',
  'orientation',
] as const;

function normalizeFit(value: string | null | undefined): NvCameraPreviewFit {
  if (value === 'contain' || value === 'fill' || value === 'none' || value === 'scale-down') return value;
  return 'cover';
}

function normalizeMirror(value: string | null | undefined): NvCameraPreviewMirror {
  if (value === 'never' || value === 'always') return value;
  return 'auto';
}

function normalizeOrientation(value: string | null | undefined): NvCameraPreviewOrientation {
  if (
    value === 'portrait' ||
    value === 'landscape-left' ||
    value === 'landscape-right' ||
    value === 'portrait-upside-down'
  ) {
    return value;
  }
  return 'auto';
}

/**
 * Light-DOM Custom Element `<nv-camera-preview>` mounting a native `<video autoplay playsinline muted>`
 * element bound to `@nativeview/camera`'s browser camera host (`Previews`) via `nvcamerapreview`
 * events.
 */
export class NvCameraPreviewElement extends NvMediaSessionElement<NvCameraPreviewFit> {
  static readonly observedAttributes: readonly string[] = OBSERVED_ATTRIBUTES;

  private _video: HTMLVideoElement | null = null;
  private _positionX = 0.5;
  private _positionY = 0.5;
  private _viewX = 0;
  private _viewY = 0;
  private _viewW = 1;
  private _viewH = 1;
  private _mirror: NvCameraPreviewMirror = 'auto';
  private _orientation: NvCameraPreviewOrientation = 'auto';

  constructor() {
    super('cover');
  }

  protected override normalizeFit(value: string | null | undefined): NvCameraPreviewFit {
    return normalizeFit(value);
  }

  get videoElement(): HTMLVideoElement | null {
    return this._video;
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

  get mirror(): NvCameraPreviewMirror {
    return this._mirror;
  }

  set mirror(value: NvCameraPreviewMirror) {
    const next = normalizeMirror(value);
    if (this._mirror === next) return;
    this._mirror = next;
    this.syncVideoElement();
  }

  get orientation(): NvCameraPreviewOrientation {
    return this._orientation;
  }

  set orientation(value: NvCameraPreviewOrientation) {
    const next = normalizeOrientation(value);
    if (this._orientation === next) return;
    this._orientation = next;
    this.syncVideoElement();
  }

  connectedCallback(): void {
    this.ensureVideoElement();
    this.syncVideoElement();
  }

  disconnectedCallback(): void {
    if (this._video) {
      this._video.setAttribute(CAMERA_SESSION_ATTR, '0');
      this.dispatchPreviewEvent(this._video);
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
      case 'mirror':
        this._mirror = normalizeMirror(newValue);
        break;
      case 'orientation':
        this._orientation = normalizeOrientation(newValue);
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
    video.setAttribute('autoplay', '');
    video.setAttribute('playsinline', '');
    video.setAttribute('muted', '');
    video.setAttribute('data-nv-camera', '1');
    video.muted = true;
    video.playsInline = true;
    video.style.width = '100%';
    video.style.height = '100%';
    video.style.display = 'block';
    this.appendChild(video);
    this._video = video;
    return video;
  }

  private dispatchPreviewEvent(video: HTMLVideoElement): void {
    if (typeof Event === 'undefined') return;
    video.dispatchEvent(new Event(CAMERA_PREVIEW_EVENT, { bubbles: true }));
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
    if (this._mirror === 'always') {
      video.style.scale = '-1 1';
    } else if (this._mirror === 'never') {
      video.style.scale = '';
    }
    video.setAttribute(CAMERA_FIT_ATTR, this._fit);
    video.setAttribute(CAMERA_MIRROR_ATTR, this._mirror);
    video.setAttribute(CAMERA_ORIENTATION_ATTR, this._orientation);
    video.setAttribute(CAMERA_SESSION_ATTR, String(this._sessionId));
    this.dispatchPreviewEvent(video);
  }
}

export function defineNvCameraPreviewElement(
  tagName = 'nv-camera-preview',
): typeof NvCameraPreviewElement {
  if (typeof customElements !== 'undefined' && !customElements.get(tagName)) {
    customElements.define(tagName, NvCameraPreviewElement);
  }
  return NvCameraPreviewElement;
}

defineNvCameraPreviewElement();

declare global {
  interface HTMLElementTagNameMap {
    'nv-camera-preview': NvCameraPreviewElement;
  }
}
