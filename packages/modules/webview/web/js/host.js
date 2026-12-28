// @ts-check
/**
 * Browser implementation of the `WebView` hybrid module (`impl = "host"`, ADR-018), serving all
 * page surfaces (`[INV:web-multi-surface-isolation]`) with 1-to-1 iframe locking, per-session
 * `sandbox`/`credentialless` policy, zero-reload SSR adoption, and lazy observers.
 */

import { NvWebviewPolicy } from './nv_webview_policy.generated.js';
import {
  WEBVIEW_BIND_EVENT, WEBVIEW_CONTENT_HEIGHT_MSG_TYPE, WEBVIEW_INITIAL_URL_ATTR,
  WEBVIEW_SESSION_ATTR, clampMessageBody, parseContentHeightMessage, validateDataPartition,
  validateWebViewUrl,
} from './policy.js';
import { IframeHeightTracker, applyIframeContent, applyIframePolicy, resetIframePolicy } from './frame.js';

export * from './policy.js';

/** @typedef {import('@nativeview/host').HybridHostRuntime} Runtime */
/** @typedef {import('../ts/webview_hybrid.generated.js').CreateWebViewHost} CreateWebViewHost */
/** @typedef {import('../ts/webview_hybrid.generated.js').WebViewProvider} WebViewProvider */
/** @typedef {import('../ts/webview_hybrid.generated.js').HybridWebViewEvents} Events */
/** @typedef {import('../ts/webview_hybrid.generated.js').WebViewCapabilities} WebViewCapabilities */
/** @typedef {import('../ts/webview_hybrid.generated.js').WebViewConfig} WebViewConfig */
/** @typedef {import('../ts/webview_hybrid.generated.js').WebViewNavigationState} WebViewNavigationState */
/** @typedef {import('./frame.js').IframeContent} IframeContent */
/** @typedef {{ iframe: HTMLIFrameElement, detach: () => void, written: IframeContent | null }} MountedIframe */
/** @typedef {{ id: number, owner: bigint, desiredUrl: string, desiredSrcdoc: string | null, allowsBackForward: boolean, javascriptEnabled: boolean, dataPartition: string | null, ephemeral: boolean, isLoading: boolean, progressBps: number, mounted: MountedIframe | null }} WebViewSession */

/** @implements {WebViewProvider} */
class WebWebViewHost {
  /** @param {Events} events @param {Runtime} rt */
  constructor(events, rt) {
    this.events = events; this.rt = rt; this.nextSessionId = 1;
    /** @type {Map<number, WebViewSession>} */ this.sessions = new Map();
    /** @type {Map<HTMLIFrameElement, number>} */ this.iframeToSession = new Map();
    /** @type {Set<HTMLIFrameElement>} */ this.boundIframes = new Set();
    /** @type {WeakMap<HTMLIFrameElement, IframeContent>} */ this.initialWritten = new WeakMap();
    /** @type {WeakSet<HTMLIFrameElement>} */ this.sessionTouched = new WeakSet();
    /** @type {MutationObserver | null} */ this.observer = null;
    this.messageListenerAttached = false;
    this.noSession = rt.fail(rt.NotFound, 'no such webview session');
    this.invalidArg = rt.fail(rt.InvalidArg, 'invalid webview argument');
    this.sandboxDenied = rt.fail(rt.PermissionDenied, 'sandboxed iframe prohibits parent history traversal and script evaluation');
    this.doc = typeof document !== 'undefined' ? document : null;
    this.win = typeof window !== 'undefined' ? window : null;
    this.heights = new IframeHeightTracker((el, heightPx, emit) => {
      if (!emit) return;
      const sid = this.iframeToSession.get(el);
      const s = sid !== undefined ? this.sessions.get(sid) : undefined;
      if (s && s.owner !== 0n) this.events.message(s.owner, s.id, JSON.stringify({ type: WEBVIEW_CONTENT_HEIGHT_MSG_TYPE, height: heightPx }));
    });
    /** @param {Event} e */
    this.onBindEvent = (e) => { if (typeof HTMLIFrameElement !== 'undefined' && e.target instanceof HTMLIFrameElement) this.bindIframe(e.target); };
    /** @param {Event} e */
    this.onWindowMessage = (e) => { this.handleWindowMessage(/** @type {MessageEvent} */ (e)); };
    this.doc?.addEventListener(WEBVIEW_BIND_EVENT, this.onBindEvent, true);
  }

  /** @param {bigint} surface @param {number} sid @returns {WebViewSession} */
  owned(surface, sid) { return this.rt.ownedSession(this.sessions, surface, sid, this.noSession); }

  syncListeners() {
    if (this.win) {
      const needMsg = this.sessions.size > 0 || this.heights.size > 0;
      if (needMsg && !this.messageListenerAttached) { this.win.addEventListener('message', this.onWindowMessage); this.messageListenerAttached = true; }
      else if (!needMsg && this.messageListenerAttached) { this.win.removeEventListener('message', this.onWindowMessage); this.messageListenerAttached = false; }
    }
    const needObs = this.boundIframes.size > 0 || this.heights.size > 0;
    if (needObs && !this.observer && this.doc && typeof MutationObserver !== 'undefined') {
      this.observer = new MutationObserver(() => {
        for (const el of [...this.boundIframes]) if (!el.isConnected) this.detachIframeElement(el);
        this.heights.pruneDisconnected();
        this.syncListeners();
      });
      this.observer.observe(this.doc, { childList: true, subtree: true });
    } else if (!needObs && this.observer) { this.observer.disconnect(); this.observer = null; }
  }

  /** @param {MessageEvent} ev */
  handleWindowMessage(ev) {
    const source = ev.source;
    if (!source) return;
    /** @type {WebViewSession | null} */
    let matched = null;
    for (const s of this.sessions.values()) {
      const win = s.mounted?.iframe.contentWindow;
      if (win && Object.is(win, source)) { matched = s; break; }
    }
    const heightPx = parseContentHeightMessage(ev.data, this.rt.utf8ByteLen);
    if (heightPx !== null) {
      if (matched?.mounted && this.heights.has(matched.mounted.iframe)) {
        this.heights.schedule(matched.mounted.iframe, heightPx, true);
        return;
      }
      if (!matched) {
        for (const el of this.heights.keys()) {
          if (el.contentWindow && Object.is(el.contentWindow, source)) {
            this.heights.schedule(el, heightPx, false);
            return;
          }
        }
      }
    }
    if (!matched || matched.owner === 0n) return;
    let body = '';
    if (typeof ev.data === 'string') body = ev.data;
    else { try { const enc = JSON.stringify(ev.data); body = typeof enc === 'string' ? enc : ''; } catch { body = ''; } }
    this.events.message(matched.owner, matched.id, clampMessageBody(body));
  }

  /** @param {WebViewSession} s @param {boolean} blankContent */
  detachSessionIframe(s, blankContent) {
    const m = s.mounted;
    if (!m) return;
    s.mounted = null;
    m.detach();
    this.heights.stop(m.iframe, true);
    if (blankContent) {
      if (m.iframe.getAttribute('srcdoc') !== null) m.iframe.removeAttribute('srcdoc');
      m.iframe.setAttribute('src', 'about:blank');
    }
    resetIframePolicy(m.iframe);
    this.initialWritten.delete(m.iframe);
    if (this.iframeToSession.get(m.iframe) === s.id) this.iframeToSession.delete(m.iframe);
    this.boundIframes.delete(m.iframe);
    this.syncListeners();
  }

  /** @param {HTMLIFrameElement} el */
  detachIframeElement(el) {
    const sid = this.iframeToSession.get(el);
    this.iframeToSession.delete(el);
    this.boundIframes.delete(el);
    this.initialWritten.delete(el);
    this.heights.stop(el, false);
    if (sid !== undefined) {
      const s = this.sessions.get(sid);
      if (s?.mounted?.iframe === el) { s.mounted.detach(); s.mounted = null; }
      resetIframePolicy(el);
    }
    this.syncListeners();
  }

  /** @param {HTMLIFrameElement} el */
  bindIframe(el) {
    const sid = Number(el.getAttribute(WEBVIEW_SESSION_ATTR)) || 0;
    const prevSid = this.iframeToSession.get(el);
    if (prevSid !== undefined && prevSid !== sid) this.detachIframeElement(el);
    if (sid === 0) {
      resetIframePolicy(el);
      const initialUrl = el.getAttribute(WEBVIEW_INITIAL_URL_ATTR);
      const valid = initialUrl ? validateWebViewUrl(initialUrl, this.rt.utf8ByteLen) : null;
      if (valid !== null) {
        this.sessionTouched.delete(el);
        const res = applyIframeContent(el, this.initialWritten.get(el) ?? null, { kind: 'src', value: valid });
        this.initialWritten.set(el, res.written);
      } else if (prevSid !== undefined || this.initialWritten.delete(el) || this.sessionTouched.delete(el)) {
        if (el.getAttribute('srcdoc') !== null) el.removeAttribute('srcdoc');
        if (el.getAttribute('src') !== null) el.removeAttribute('src');
      }
      this.heights.sync(el);
      this.syncListeners();
      return;
    }
    this.initialWritten.delete(el);
    const s = this.sessions.get(sid);
    if (!s) return;
    if (s.mounted && s.mounted.iframe !== el) {
      if (s.mounted.iframe.isConnected) return;
      this.detachSessionIframe(s, false);
    }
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
        written: null,
        detach: () => { el.removeEventListener('load', onLoad); el.removeEventListener('error', onError); },
      };
      this.iframeToSession.set(el, sid);
      this.boundIframes.add(el);
      this.sessionTouched.add(el);
    }
    this.heights.sync(el);
    this.syncListeners();
    /** @type {IframeContent | null} */
    const desired = s.desiredSrcdoc !== null ? { kind: 'srcdoc', value: s.desiredSrcdoc }
      : s.desiredUrl ? { kind: 'src', value: s.desiredUrl } : null;
    if (desired !== null) {
      const res = applyIframeContent(el, s.mounted.written, desired);
      s.mounted.written = res.written;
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

  /** @param {bigint} _s @returns {WebViewCapabilities} */
  capabilities(_s) { return { supported: true, supportsEvaluateScript: false, supportsPostMessage: true, supportsHistoryQuery: false, supportsLoadHtml: true, reserved0: 0, reserved1: 0, reserved2: 0 }; }

  /** @param {bigint} surface @param {WebViewConfig} config */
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
    while (id === 0 || this.sessions.has(id)) id = (id % 0xffff_ffff) + 1;
    this.nextSessionId = (id % 0xffff_ffff) + 1;
    this.sessions.set(id, {
      id, owner: surface, desiredUrl, desiredSrcdoc: null, allowsBackForward: config.allowsBackForward,
      javascriptEnabled: config.javascriptEnabled, dataPartition, ephemeral: Boolean(config.ephemeral),
      isLoading: false, progressBps: 0, mounted: null,
    });
    this.syncListeners();
    this.adoptUnbound(id);
    return id;
  }

  /** @param {bigint} surface @param {number} sid */
  closeSession(surface, sid) {
    const s = this.owned(surface, sid);
    this.sessions.delete(sid);
    this.detachSessionIframe(s, true);
    this.syncListeners();
  }

  /** @param {bigint} surface @param {number} sid @param {string} url */
  navigate(surface, sid, url) {
    const s = this.owned(surface, sid);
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

  /** @param {bigint} surface @param {number} sid @param {string} html @param {string | null} baseUrl */
  loadHtml(surface, sid, html, baseUrl) {
    const s = this.owned(surface, sid);
    let url = 'about:blank';
    if (baseUrl !== null && baseUrl.length > 0) {
      const valid = validateWebViewUrl(baseUrl, this.rt.utf8ByteLen);
      if (valid === null) throw this.invalidArg;
      url = valid;
    }
    s.desiredUrl = url;
    s.desiredSrcdoc = html;
    if (s.mounted) {
      s.isLoading = true;
      s.progressBps = 0;
      s.mounted.iframe.srcdoc = html;
      s.mounted.written = { kind: 'srcdoc', value: html };
      if (s.owner !== 0n) this.events.loadStart(s.owner, s.id, url);
    }
  }

  /** @param {bigint} surface @param {number} sid */
  reload(surface, sid) {
    const s = this.owned(surface, sid);
    if (!s.mounted || (s.desiredSrcdoc === null && !s.desiredUrl)) return;
    s.isLoading = true;
    s.progressBps = 0;
    const f = s.mounted.iframe;
    if (s.desiredSrcdoc !== null) f.srcdoc = s.desiredSrcdoc;
    else {
      let ok = false;
      try { if (f.contentWindow?.location) { f.contentWindow.location.reload(); ok = true; } } catch { ok = false; }
      if (!ok && s.desiredUrl) f.src = s.desiredUrl;
    }
    if (s.desiredUrl && s.owner !== 0n) this.events.loadStart(s.owner, s.id, s.desiredUrl);
  }

  /** @param {bigint} surface @param {number} sid */
  stopLoading(surface, sid) { this.owned(surface, sid).isLoading = false; }
  /** @param {bigint} surface @param {number} sid @returns {never} */
  requireMountedSandboxDenied(surface, sid) { if (!this.owned(surface, sid).mounted) throw this.noSession; throw this.sandboxDenied; }
  /** @param {bigint} surface @param {number} sid */
  goBack(surface, sid) { this.requireMountedSandboxDenied(surface, sid); }
  /** @param {bigint} surface @param {number} sid */
  goForward(surface, sid) { this.requireMountedSandboxDenied(surface, sid); }
  /** @param {bigint} surface @param {number} sid @param {boolean} enabled */
  setAllowsBackForward(surface, sid, enabled) { this.owned(surface, sid).allowsBackForward = enabled; }
  /** @param {bigint} surface @param {number} sid @returns {WebViewNavigationState} */
  navigationState(surface, sid) {
    const s = this.owned(surface, sid);
    return { progressBps: s.progressBps, canGoBack: false, canGoForward: false, isLoading: s.isLoading, attached: s.mounted !== null };
  }
  /** @param {bigint} surface @param {number} sid */
  currentUrl(surface, sid) { return this.owned(surface, sid).desiredUrl; }

  /** @param {bigint} surface @param {number} sid @param {string} message */
  postMessage(surface, sid, message) {
    const s = this.owned(surface, sid);
    if (this.rt.utf8ByteLen(message) > NvWebviewPolicy.webviewMaxMessageBytes) throw this.invalidArg;
    const win = s.mounted?.iframe.contentWindow;
    if (!win) throw this.noSession;
    try { win.postMessage(message, '*'); } catch { throw this.rt.fail(this.rt.InternalError, 'iframe postMessage failed'); }
  }

  /** @param {bigint} surface @param {number} sid @param {string} _script @param {number} _req @returns {string} */
  evaluateScript(surface, sid, _script, _req) { return this.requireMountedSandboxDenied(surface, sid); }
  /** @param {number} _req */
  cancel(_req) {}

  /** @param {bigint} surface */
  onSurfaceTeardown(surface) {
    if (surface === 0n) return;
    for (const s of [...this.sessions.values()]) {
      if (s.owner === surface) { this.sessions.delete(s.id); this.detachSessionIframe(s, true); }
    }
    this.syncListeners();
  }

  dispose() {
    this.doc?.removeEventListener(WEBVIEW_BIND_EVENT, this.onBindEvent, true);
    for (const s of [...this.sessions.values()]) { this.sessions.delete(s.id); this.detachSessionIframe(s, true); }
    this.heights.clear(); this.boundIframes.clear(); this.iframeToSession.clear(); this.syncListeners();
  }
}

/** @type {CreateWebViewHost} */
export const createWebViewHost = (events, rt) => new WebWebViewHost(events, rt);
