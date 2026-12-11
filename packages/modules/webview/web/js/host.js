// @ts-check
/**
 * Browser implementation of the `WebView` hybrid module (`impl = "host"`), bound to Rust by the
 * generated `nativeview_webview::export_web_view_web_host!` glue (ADR-018) and type-checked
 * against `HybridWebViewHost` (`web_host_js_typecheck`).
 *
 * One host serves every surface of the page (`[INV:web-multi-surface-isolation]`): sessions belong
 * to the surface that created them (`0n`: none) and cross-surface calls fail `NotFound` before
 * argument validation. `WebViewWebSystem` (Rust) renders sandboxed `<iframe>` elements carrying
 * `data-nv-webview-session` (or `data-nv-webview-initial-url` when unbound) and dispatches
 * bubbling `nvwebview` events on connect; this host owns 1-to-1 iframe binding, per-session
 * `sandbox` / `credentialless` policy, zero-reload SSR adoption, lazy `MutationObserver` detach,
 * and a lazy `window` `"message"` listener (0 when idle) filtered by `ev.source === iframe.contentWindow`.
 */

import { NvWebviewPolicy } from './nv_webview_policy.generated.js';
import {
  WEBVIEW_BIND_EVENT,
  WEBVIEW_INITIAL_URL_ATTR,
  WEBVIEW_SESSION_ATTR,
  clampMessageBody,
  validateDataPartition,
  validateWebViewUrl,
} from './policy.js';
import { applyIframeContent, applyIframePolicy, resetIframePolicy } from './frame.js';

export {
  WEBVIEW_BIND_EVENT,
  WEBVIEW_INITIAL_URL_ATTR,
  WEBVIEW_SESSION_ATTR,
  clampMessageBody,
  validateDataPartition,
  validateWebViewUrl,
};

/** @typedef {import('@nativeview/host').HybridHostRuntime} Runtime */
/** @typedef {import('../ts/webview_hybrid.generated.js').CreateWebViewHost} CreateWebViewHost */
/** @typedef {import('../ts/webview_hybrid.generated.js').HybridWebViewHost} HybridWebViewHost */
/** @typedef {import('../ts/webview_hybrid.generated.js').HybridWebViewEvents} Events */
/** @typedef {import('../ts/webview_hybrid.generated.js').WebViewCapabilities} WebViewCapabilities */
/** @typedef {import('../ts/webview_hybrid.generated.js').WebViewConfig} WebViewConfig */
/** @typedef {import('../ts/webview_hybrid.generated.js').WebViewNavigationState} WebViewNavigationState */
/** @typedef {import('./frame.js').IframeContent} IframeContent */

/**
 * @typedef {{
 *   iframe: HTMLIFrameElement,
 *   detach: () => void,
 *   written: IframeContent | null,
 * }} MountedIframe
 */

/**
 * @typedef {{
 *   id: number,
 *   owner: bigint,
 *   desiredUrl: string,
 *   desiredSrcdoc: string | null,
 *   allowsBackForward: boolean,
 *   javascriptEnabled: boolean,
 *   dataPartition: string | null,
 *   ephemeral: boolean,
 *   isLoading: boolean,
 *   progressBps: number,
 *   mounted: MountedIframe | null,
 * }} WebViewSession
 */

/** @implements {HybridWebViewHost} */
class WebWebViewHost {
  /**
   * @param {Events} events
   * @param {Runtime} rt
   */
  constructor(events, rt) {
    this.events = events;
    this.rt = rt;
    this.nextSessionId = 1;
    /** @type {Map<number, WebViewSession>} */
    this.sessions = new Map();
    /** @type {Map<HTMLIFrameElement, number>} */
    this.iframeToSession = new Map();
    /** @type {Set<HTMLIFrameElement>} */
    this.boundIframes = new Set();
    /** @type {WeakMap<HTMLIFrameElement, IframeContent>} */
    this.initialWritten = new WeakMap();
    /** @type {WeakSet<HTMLIFrameElement>} */
    this.sessionTouched = new WeakSet();
    /** @type {MutationObserver | null} */
    this.observer = null;
    this.messageListenerAttached = false;
    this.noSession = rt.fail(rt.NotFound, 'no such webview session');
    this.invalidArg = rt.fail(rt.InvalidArg, 'invalid webview argument');
    this.sandboxDenied = rt.fail(
      rt.PermissionDenied,
      'sandboxed iframe prohibits parent history traversal and script evaluation',
    );
    this.doc = typeof document !== 'undefined' ? document : null;
    this.win = typeof window !== 'undefined' ? window : null;

    /** @param {Event} e */
    this.onBindEvent = (e) => {
      if (typeof HTMLIFrameElement !== 'undefined' && e.target instanceof HTMLIFrameElement) {
        this.bindIframe(e.target);
      }
    };
    /** @param {Event} e */
    this.onWindowMessage = (e) => {
      this.handleWindowMessage(/** @type {MessageEvent} */ (e));
    };
    this.doc?.addEventListener(WEBVIEW_BIND_EVENT, this.onBindEvent, true);
  }

  /**
   * @param {bigint} surface
   * @param {number} sessionId
   * @returns {WebViewSession}
   */
  owned(surface, sessionId) {
    return this.rt.ownedSession(this.sessions, surface, sessionId, this.noSession);
  }

  syncMessageListener() {
    if (!this.win) return;
    if (this.sessions.size > 0 && !this.messageListenerAttached) {
      this.win.addEventListener('message', this.onWindowMessage);
      this.messageListenerAttached = true;
    } else if (this.sessions.size === 0 && this.messageListenerAttached) {
      this.win.removeEventListener('message', this.onWindowMessage);
      this.messageListenerAttached = false;
    }
  }

  syncObserver() {
    if (this.boundIframes.size > 0 && !this.observer && this.doc && typeof MutationObserver !== 'undefined') {
      this.observer = new MutationObserver(() => {
        for (const el of [...this.boundIframes]) {
          if (!el.isConnected) this.detachIframeElement(el);
        }
      });
      this.observer.observe(this.doc, { childList: true, subtree: true });
    } else if (this.boundIframes.size === 0 && this.observer) {
      this.observer.disconnect();
      this.observer = null;
    }
  }

  /** @param {MessageEvent} ev */
  handleWindowMessage(ev) {
    const source = ev.source;
    if (!source) return;
    /** @type {WebViewSession | null} */
    let matched = null;
    for (const s of this.sessions.values()) {
      const win = s.mounted?.iframe.contentWindow;
      if (win && Object.is(win, source)) {
        matched = s;
        break;
      }
    }
    if (!matched || matched.owner === 0n) return;
    let body = '';
    if (typeof ev.data === 'string') {
      body = ev.data;
    } else {
      try {
        const encoded = JSON.stringify(ev.data);
        body = typeof encoded === 'string' ? encoded : '';
      } catch {
        body = '';
      }
    }
    this.events.message(matched.owner, matched.id, clampMessageBody(body));
  }

  /** @param {WebViewSession} s */
  detachSessionIframe(s) {
    const m = s.mounted;
    if (!m) return;
    s.mounted = null;
    m.detach();
    resetIframePolicy(m.iframe);
    this.initialWritten.delete(m.iframe);
    if (this.iframeToSession.get(m.iframe) === s.id) this.iframeToSession.delete(m.iframe);
    this.boundIframes.delete(m.iframe);
    this.syncObserver();
  }

  /** @param {HTMLIFrameElement} el */
  detachIframeElement(el) {
    const sid = this.iframeToSession.get(el);
    this.iframeToSession.delete(el);
    this.boundIframes.delete(el);
    this.initialWritten.delete(el);
    if (sid !== undefined) {
      const s = this.sessions.get(sid);
      if (s?.mounted?.iframe === el) {
        s.mounted.detach();
        s.mounted = null;
      }
      resetIframePolicy(el);
    }
    this.syncObserver();
  }

  /** @param {HTMLIFrameElement} el */
  bindIframe(el) {
    const sid = Number(el.getAttribute(WEBVIEW_SESSION_ATTR)) || 0;
    const prevSid = this.iframeToSession.get(el);
    if (prevSid !== undefined && prevSid !== sid) {
      this.detachIframeElement(el);
    }
    if (sid === 0) {
      resetIframePolicy(el);
      const initialUrl = el.getAttribute(WEBVIEW_INITIAL_URL_ATTR);
      const valid = initialUrl ? validateWebViewUrl(initialUrl, this.rt.utf8ByteLen) : null;
      if (valid !== null) {
        this.sessionTouched.delete(el);
        const prev = this.initialWritten.get(el) ?? null;
        const res = applyIframeContent(el, prev, { kind: 'src', value: valid });
        this.initialWritten.set(el, res.written);
      } else {
        const hadInitial = this.initialWritten.delete(el);
        const hadSession = this.sessionTouched.delete(el);
        if (prevSid !== undefined || hadInitial || hadSession) {
          if (el.getAttribute('srcdoc') !== null) el.removeAttribute('srcdoc');
          if (el.getAttribute('src') !== null) el.removeAttribute('src');
        }
      }
      return;
    }

    this.initialWritten.delete(el);
    const s = this.sessions.get(sid);
    if (!s) return;

    // Strict 1-to-1 mount lock: refuse to steal a session mounted on another connected iframe.
    if (s.mounted) {
      if (s.mounted.iframe !== el) {
        if (s.mounted.iframe.isConnected) return;
        this.detachSessionIframe(s);
      }
    }

    // Apply session sandbox + credentialless consistently on mount, rebind, and full resync.
    applyIframePolicy(el, { javascriptEnabled: s.javascriptEnabled, ephemeral: s.ephemeral });

    if (!s.mounted) {
      const onLoad = () => {
        if (this.sessions.get(s.id) !== s) return;
        s.isLoading = false;
        s.progressBps = 10_000;
        if (s.owner !== 0n) this.events.loadEnd(s.owner, s.id, s.desiredUrl, false, false);
      };
      const onError = () => {
        if (this.sessions.get(s.id) !== s) return;
        s.isLoading = false;
        if (s.owner !== 0n) this.events.error(s.owner, s.id, -1, 'iframe failed to load');
      };
      el.addEventListener('load', onLoad);
      el.addEventListener('error', onError);
      s.mounted = {
        iframe: el,
        detach: () => {
          el.removeEventListener('load', onLoad);
          el.removeEventListener('error', onError);
        },
        written: null,
      };
      this.iframeToSession.set(el, sid);
      this.boundIframes.add(el);
      this.sessionTouched.add(el);
      this.syncObserver();
    }

    /** @type {IframeContent | null} */
    const desired = s.desiredSrcdoc !== null
      ? { kind: 'srcdoc', value: s.desiredSrcdoc }
      : s.desiredUrl.length > 0
        ? { kind: 'src', value: s.desiredUrl }
        : null;
    if (desired !== null) {
      const mounted = s.mounted;
      const res = applyIframeContent(el, mounted.written, desired);
      mounted.written = res.written;
      if (res.changed) {
        s.isLoading = true;
        s.progressBps = 0;
        if (s.owner !== 0n) this.events.loadStart(s.owner, s.id, s.desiredUrl);
      }
    }
  }

  /** @param {number} sid */
  adoptUnbound(sid) {
    if (!this.doc || typeof HTMLIFrameElement === 'undefined') return;
    const el = this.doc.querySelector(`iframe[${WEBVIEW_SESSION_ATTR}="${sid}"]`);
    if (el instanceof HTMLIFrameElement && el.isConnected) this.bindIframe(el);
  }

  /**
   * @param {bigint} _surface
   * @returns {WebViewCapabilities}
   */
  capabilities(_surface) {
    return {
      supported: true,
      supportsEvaluateScript: false,
      supportsPostMessage: true,
      supportsHistoryQuery: false,
      supportsLoadHtml: true,
      reserved0: 0,
      reserved1: 0,
      reserved2: 0,
    };
  }

  /**
   * @param {bigint} surface
   * @param {WebViewConfig} config
   */
  createSession(surface, config) {
    let desiredUrl = '';
    if (config.initialUrl.length > 0) {
      const valid = validateWebViewUrl(config.initialUrl, this.rt.utf8ByteLen);
      if (valid === null) throw this.invalidArg;
      desiredUrl = valid;
    }
    /** @type {string | null} */
    let dataPartition = null;
    if (config.dataPartition !== null && config.dataPartition !== undefined) {
      const validPart = validateDataPartition(config.dataPartition);
      if (validPart === null) throw this.invalidArg;
      dataPartition = validPart;
    }
    let id = this.nextSessionId;
    while (id === 0 || this.sessions.has(id)) {
      id = (id % 0xffff_ffff) + 1;
    }
    this.nextSessionId = (id % 0xffff_ffff) + 1;
    /** @type {WebViewSession} */
    const session = {
      id,
      owner: surface,
      desiredUrl,
      desiredSrcdoc: null,
      allowsBackForward: config.allowsBackForward,
      javascriptEnabled: config.javascriptEnabled,
      dataPartition,
      ephemeral: Boolean(config.ephemeral),
      isLoading: false,
      progressBps: 0,
      mounted: null,
    };
    this.sessions.set(id, session);
    this.syncMessageListener();
    this.adoptUnbound(id);
    return id;
  }

  /** @param {bigint} surface @param {number} sessionId */
  closeSession(surface, sessionId) {
    const s = this.owned(surface, sessionId);
    this.sessions.delete(sessionId);
    this.detachSessionIframe(s);
    this.syncMessageListener();
  }

  /** @param {bigint} surface @param {number} sessionId @param {string} url */
  navigate(surface, sessionId, url) {
    const s = this.owned(surface, sessionId);
    const valid = validateWebViewUrl(url, this.rt.utf8ByteLen);
    if (valid === null) throw this.invalidArg;
    s.desiredUrl = valid;
    s.desiredSrcdoc = null;
    if (s.mounted) {
      s.isLoading = true;
      s.progressBps = 0;
      s.mounted.iframe.removeAttribute('srcdoc');
      s.mounted.iframe.src = valid;
      s.mounted.written = { kind: 'src', value: valid };
      if (s.owner !== 0n) this.events.loadStart(s.owner, s.id, valid);
    }
  }

  /** @param {bigint} surface @param {number} sessionId @param {string} html @param {string | null} baseUrl */
  loadHtml(surface, sessionId, html, baseUrl) {
    const s = this.owned(surface, sessionId);
    let effectiveUrl = 'about:blank';
    if (baseUrl !== null && baseUrl.length > 0) {
      const valid = validateWebViewUrl(baseUrl, this.rt.utf8ByteLen);
      if (valid === null) throw this.invalidArg;
      effectiveUrl = valid;
    }
    s.desiredUrl = effectiveUrl;
    s.desiredSrcdoc = html;
    if (s.mounted) {
      s.isLoading = true;
      s.progressBps = 0;
      s.mounted.iframe.srcdoc = html;
      s.mounted.written = { kind: 'srcdoc', value: html };
      if (s.owner !== 0n) this.events.loadStart(s.owner, s.id, effectiveUrl);
    }
  }

  /** @param {bigint} surface @param {number} sessionId */
  reload(surface, sessionId) {
    const s = this.owned(surface, sessionId);
    const shouldReload = s.mounted !== null && (s.desiredSrcdoc !== null || s.desiredUrl.length > 0);
    if (!shouldReload || !s.mounted) return;
    s.isLoading = true;
    s.progressBps = 0;
    const iframe = s.mounted.iframe;
    if (s.desiredSrcdoc !== null) {
      iframe.srcdoc = s.desiredSrcdoc;
    } else {
      let reloaded = false;
      try {
        if (iframe.contentWindow?.location) {
          iframe.contentWindow.location.reload();
          reloaded = true;
        }
      } catch {
        reloaded = false;
      }
      if (!reloaded && s.desiredUrl.length > 0) {
        iframe.src = s.desiredUrl;
      }
    }
    if (s.desiredUrl.length > 0 && s.owner !== 0n) {
      this.events.loadStart(s.owner, s.id, s.desiredUrl);
    }
  }

  /** @param {bigint} surface @param {number} sessionId */
  stopLoading(surface, sessionId) {
    const s = this.owned(surface, sessionId);
    s.isLoading = false;
  }

  /** @param {bigint} surface @param {number} sessionId @returns {never} */
  requireMountedSandboxDenied(surface, sessionId) {
    const s = this.owned(surface, sessionId);
    if (!s.mounted) throw this.noSession;
    throw this.sandboxDenied;
  }

  /** @param {bigint} surface @param {number} sessionId */
  goBack(surface, sessionId) {
    this.requireMountedSandboxDenied(surface, sessionId);
  }

  /** @param {bigint} surface @param {number} sessionId */
  goForward(surface, sessionId) {
    this.requireMountedSandboxDenied(surface, sessionId);
  }

  /** @param {bigint} surface @param {number} sessionId @param {boolean} enabled */
  setAllowsBackForward(surface, sessionId, enabled) {
    const s = this.owned(surface, sessionId);
    s.allowsBackForward = enabled;
  }

  /**
   * @param {bigint} surface
   * @param {number} sessionId
   * @returns {WebViewNavigationState}
   */
  navigationState(surface, sessionId) {
    const s = this.owned(surface, sessionId);
    return {
      progressBps: s.progressBps,
      canGoBack: false,
      canGoForward: false,
      isLoading: s.isLoading,
      attached: s.mounted !== null,
    };
  }

  /** @param {bigint} surface @param {number} sessionId */
  currentUrl(surface, sessionId) {
    return this.owned(surface, sessionId).desiredUrl;
  }

  /** @param {bigint} surface @param {number} sessionId @param {string} message */
  postMessage(surface, sessionId, message) {
    const s = this.owned(surface, sessionId);
    if (this.rt.utf8ByteLen(message) > NvWebviewPolicy.webviewMaxMessageBytes) throw this.invalidArg;
    const win = s.mounted?.iframe.contentWindow;
    if (!win) throw this.noSession;
    try {
      win.postMessage(message, '*');
    } catch {
      throw this.rt.fail(this.rt.InternalError, 'iframe postMessage failed');
    }
  }

  /**
   * @param {bigint} surface
   * @param {number} sessionId
   * @param {string} _script
   * @param {number} _requestId
   * @returns {string}
   */
  evaluateScript(surface, sessionId, _script, _requestId) {
    return this.requireMountedSandboxDenied(surface, sessionId);
  }

  /** @param {number} _requestId */
  cancel(_requestId) {}

  /** @param {bigint} surface */
  onSurfaceTeardown(surface) {
    if (surface === 0n) return;
    for (const s of [...this.sessions.values()]) {
      if (s.owner === surface) {
        this.sessions.delete(s.id);
        this.detachSessionIframe(s);
      }
    }
    this.syncMessageListener();
  }

  dispose() {
    this.doc?.removeEventListener(WEBVIEW_BIND_EVENT, this.onBindEvent, true);
    for (const s of [...this.sessions.values()]) {
      this.sessions.delete(s.id);
      this.detachSessionIframe(s);
    }
    this.boundIframes.clear();
    this.iframeToSession.clear();
    this.syncMessageListener();
    this.syncObserver();
  }
}

/** @type {CreateWebViewHost} */
export const createWebViewHost = (events, rt) => new WebWebViewHost(events, rt);
