import {
  VIDEO_BIND_EVENT,
  VIDEO_INITIAL_SRC_ATTR,
  VIDEO_SESSION_ATTR,
} from '../web/js/host.js';

export type NvVideoFit = 'contain' | 'cover' | 'fill';

export interface NvVideoProps {
  sessionId?: number;
  fit?: NvVideoFit;
  controls?: boolean;
  posterUri?: string;
  initialSrc?: string;
}

const OBSERVED_ATTRIBUTES = [
  'session-id',
  'fit',
  'controls',
  'poster-uri',
  'initial-src',
] as const;

function normalizeFit(value: string | null | undefined): NvVideoFit {
  if (value === 'cover' || value === 'fill') return value;
  return 'contain';
}

const BaseHTMLElement: typeof HTMLElement =
  typeof HTMLElement !== 'undefined'
    ? HTMLElement
    : (class {} as unknown as typeof HTMLElement);

/**
 * Light-DOM Custom Element `<nv-video>` mounting a native `<video playsinline>` element bound to
 * `@nativeview/video`'s `WebVideoHost` / `VideoClient` via `nvvideoplayer` events.
 */
export class NvVideoElement extends BaseHTMLElement {
  static readonly observedAttributes: readonly string[] = OBSERVED_ATTRIBUTES;

  private _video: HTMLVideoElement | null = null;
  private _sessionId = 0;
  private _fit: NvVideoFit = 'contain';
  private _controls = true;
  private _posterUri = '';
  private _initialSrc = '';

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

  get fit(): NvVideoFit {
    return this._fit;
  }

  set fit(value: NvVideoFit) {
    const next = normalizeFit(value);
    if (this._fit === next) return;
    this._fit = next;
    this.syncVideoElement();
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
      case 'controls':
        this._controls = newValue !== null && newValue !== 'false';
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

  private syncVideoElement(): void {
    const video = this._video;
    if (!video) return;
    video.style.objectFit = this._fit;
    video.controls = this._controls;
    if (this._controls) {
      video.setAttribute('controls', '');
    } else {
      video.removeAttribute('controls');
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
