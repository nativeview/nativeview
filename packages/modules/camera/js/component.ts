export type NvCameraPreviewFit = 'cover' | 'contain' | 'fill';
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
  mirror?: NvCameraPreviewMirror;
  orientation?: NvCameraPreviewOrientation;
}

const OBSERVED_ATTRIBUTES = ['session-id', 'fit', 'mirror', 'orientation'] as const;

function normalizeFit(value: string | null | undefined): NvCameraPreviewFit {
  if (value === 'contain' || value === 'fill') return value;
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

const BaseHTMLElement: typeof HTMLElement =
  typeof HTMLElement !== 'undefined'
    ? HTMLElement
    : (class {} as unknown as typeof HTMLElement);

/**
 * Light-DOM Custom Element `<nv-camera-preview>` mounting a native `<video autoplay playsinline muted>`
 * element bound to `@nativeview/camera`'s browser camera host (`Previews`) via `nvcamerapreview`
 * events.
 */
export class NvCameraPreviewElement extends BaseHTMLElement {
  static readonly observedAttributes: readonly string[] = OBSERVED_ATTRIBUTES;

  private _video: HTMLVideoElement | null = null;
  private _sessionId = 0;
  private _fit: NvCameraPreviewFit = 'cover';
  private _mirror: NvCameraPreviewMirror = 'auto';
  private _orientation: NvCameraPreviewOrientation = 'auto';

  get videoElement(): HTMLVideoElement | null {
    return this._video;
  }

  get sessionId(): number {
    return this._sessionId;
  }

  set sessionId(value: number) {
    const next = Number.isFinite(value) && value > 0 ? Math.trunc(value) : 0;
    if (this._sessionId === next) return;
    this._sessionId = next;
    this.syncVideoElement();
  }

  get fit(): NvCameraPreviewFit {
    return this._fit;
  }

  set fit(value: NvCameraPreviewFit) {
    const next = normalizeFit(value);
    if (this._fit === next) return;
    this._fit = next;
    this.syncVideoElement();
  }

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

  private syncVideoElement(): void {
    const video = this._video;
    if (!video) return;
    video.style.objectFit = this._fit;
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
