import {
  WEBVIEW_BIND_EVENT,
  WEBVIEW_INITIAL_URL_ATTR,
  WEBVIEW_SESSION_ATTR,
} from '../web/js/host.js';

export interface NvWebViewProps {
  sessionId?: number;
  scrollable?: boolean;
  initialUrl?: string;
}

const OBSERVED_ATTRIBUTES = ['session-id', 'scrollable', 'initial-url'] as const;

const BaseHTMLElement: typeof HTMLElement =
  typeof HTMLElement !== 'undefined'
    ? HTMLElement
    : (class {} as unknown as typeof HTMLElement);

/**
 * Light-DOM Custom Element `<nv-webview>` mounting a sandboxed `<iframe>` bound to
 * `@nativeview/webview`'s `WebViewHost` / `WebViewClient` via `nvwebview` events.
 */
export class NvWebViewElement extends BaseHTMLElement {
  static readonly observedAttributes: readonly string[] = OBSERVED_ATTRIBUTES;

  private _iframe: HTMLIFrameElement | null = null;
  private _sessionId = 0;
  private _scrollable = true;
  private _initialUrl = '';

  get iframeElement(): HTMLIFrameElement | null {
    return this._iframe;
  }

  get sessionId(): number {
    return this._sessionId;
  }

  set sessionId(value: number) {
    const next = Number.isFinite(value) && value > 0 ? Math.trunc(value) : 0;
    if (this._sessionId === next) return;
    this._sessionId = next;
    this.syncIframe();
  }

  get scrollable(): boolean {
    return this._scrollable;
  }

  set scrollable(value: boolean) {
    const next = Boolean(value);
    if (this._scrollable === next) return;
    this._scrollable = next;
    this.syncIframe();
  }

  get initialUrl(): string {
    return this._initialUrl;
  }

  set initialUrl(value: string) {
    const next = String(value ?? '');
    if (this._initialUrl === next) return;
    this._initialUrl = next;
    this.syncIframe();
  }

  connectedCallback(): void {
    this.ensureIframe();
    this.syncIframe();
  }

  disconnectedCallback(): void {
    if (this._iframe) {
      this._iframe.setAttribute(WEBVIEW_SESSION_ATTR, '0');
      this.dispatchBindEvent(this._iframe);
    }
  }

  attributeChangedCallback(name: string, _oldValue: string | null, newValue: string | null): void {
    switch (name) {
      case 'session-id': {
        const parsed = newValue !== null ? Number(newValue) : 0;
        this._sessionId = Number.isFinite(parsed) && parsed > 0 ? Math.trunc(parsed) : 0;
        break;
      }
      case 'scrollable':
        this._scrollable = newValue !== 'false';
        break;
      case 'initial-url':
        this._initialUrl = newValue ?? '';
        break;
      default:
        return;
    }
    this.syncIframe();
  }

  private ensureIframe(): HTMLIFrameElement | null {
    if (this._iframe) return this._iframe;
    if (typeof document === 'undefined') return null;
    const iframe = document.createElement('iframe');
    iframe.setAttribute('sandbox', 'allow-scripts allow-forms');
    iframe.setAttribute('referrerpolicy', 'no-referrer');
    iframe.style.width = '100%';
    iframe.style.height = '100%';
    iframe.style.border = '0';
    iframe.style.display = 'block';
    this.appendChild(iframe);
    this._iframe = iframe;
    return iframe;
  }

  private dispatchBindEvent(iframe: HTMLIFrameElement): void {
    if (typeof Event === 'undefined') return;
    iframe.dispatchEvent(new Event(WEBVIEW_BIND_EVENT, { bubbles: true }));
  }

  private syncIframe(): void {
    const iframe = this._iframe;
    if (!iframe) return;
    iframe.style.overflow = this._scrollable ? '' : 'hidden';
    if (this._initialUrl.length > 0) {
      iframe.setAttribute(WEBVIEW_INITIAL_URL_ATTR, this._initialUrl);
    } else {
      iframe.removeAttribute(WEBVIEW_INITIAL_URL_ATTR);
    }
    iframe.setAttribute(WEBVIEW_SESSION_ATTR, String(this._sessionId));
    this.dispatchBindEvent(iframe);
  }
}

export function defineNvWebViewElement(tagName = 'nv-webview'): typeof NvWebViewElement {
  if (typeof customElements !== 'undefined' && !customElements.get(tagName)) {
    customElements.define(tagName, NvWebViewElement);
  }
  return NvWebViewElement;
}

defineNvWebViewElement();

declare global {
  interface HTMLElementTagNameMap {
    'nv-webview': NvWebViewElement;
  }
}
