// @ts-check
/** Thin iframe content adoption, session policy overlay, and coalesced content-height tracker. */
import { NvWebviewEmbedPolicy } from './nv_webview_embed_policy.generated.js';
import {
  DEFAULT_REFERRER_POLICY, DEFAULT_SANDBOX_ATTR, WEBVIEW_CONTENT_HEIGHT_ATTR,
  WEBVIEW_CONTENT_HEIGHT_EVENT, WEBVIEW_MEASURE_HEIGHT_ATTR, WEBVIEW_REFERRER_POLICY_ATTR,
  WEBVIEW_SANDBOX_POLICY_ATTR, sanitizeAllowAttr, sanitizeContentHeightPx, sanitizeSandboxAttr,
  validateReferrerPolicy,
} from './policy.js';

/** @typedef {{ kind: 'srcdoc' | 'src', value: string }} IframeContent */
/** @typedef {{ javascriptEnabled: boolean, ephemeral: boolean }} IframePolicyOptions */

/** @param {HTMLIFrameElement} iframe @returns {IframeContent | null} */
export function adoptedContent(iframe) {
  const srcdoc = iframe.getAttribute('srcdoc');
  if (srcdoc !== null) return { kind: 'srcdoc', value: srcdoc };
  const src = iframe.getAttribute('src');
  return src !== null ? { kind: 'src', value: src } : null;
}

/** @param {HTMLIFrameElement} iframe @param {IframeContent | null} written @param {IframeContent} desired */
export function applyIframeContent(iframe, written, desired) {
  const cur = written ?? adoptedContent(iframe);
  const changed = !cur || cur.kind !== desired.kind || cur.value !== desired.value;
  if (changed) {
    if (desired.kind === 'srcdoc') iframe.setAttribute('srcdoc', desired.value);
    else { if (cur?.kind === 'srcdoc') iframe.removeAttribute('srcdoc'); iframe.setAttribute('src', desired.value); }
  }
  return { changed, written: desired };
}

/** @param {HTMLIFrameElement} el @param {string} k @param {string} v */
const setDiff = (el, k, v) => { if (el.getAttribute(k) !== v) el.setAttribute(k, v); };

/**
 * Applies session `sandbox`, `referrerpolicy`, `allow`, and `credentialless` overlays.
 * Always strips `allow-scripts` when JS is disabled and `allow-same-origin` when ephemeral.
 * @param {HTMLIFrameElement} el
 * @param {IframePolicyOptions} opts
 */
export function applyIframePolicy(el, opts) {
  const rawSb = el.getAttribute(WEBVIEW_SANDBOX_POLICY_ATTR);
  const sb = (rawSb === null ? null : sanitizeSandboxAttr(rawSb)) ?? DEFAULT_SANDBOX_ATTR;
  const out = sb ? sb.split(' ').filter((t) => (opts.javascriptEnabled || t !== 'allow-scripts') && (!opts.ephemeral || t !== 'allow-same-origin')).join(' ') : '';
  setDiff(el, 'sandbox', out);
  const rawRef = el.getAttribute(WEBVIEW_REFERRER_POLICY_ATTR);
  setDiff(el, 'referrerpolicy', (rawRef === null ? null : validateReferrerPolicy(rawRef)) ?? DEFAULT_REFERRER_POLICY);
  const rawAllow = el.getAttribute('allow');
  if (rawAllow !== null) {
    const clean = sanitizeAllowAttr(rawAllow);
    if (!clean) el.removeAttribute('allow'); else if (clean !== rawAllow) el.setAttribute('allow', clean);
  }
  if (opts.ephemeral) setDiff(el, 'credentialless', '');
  else if (el.getAttribute('credentialless') !== null) el.removeAttribute('credentialless');
}

/** @param {HTMLIFrameElement} el */
export const resetIframePolicy = (el) => applyIframePolicy(el, { javascriptEnabled: true, ephemeral: false });

/** @param {HTMLIFrameElement} el @returns {number | null} */
function sameOriginHeight(el) {
  try {
    const d = el.contentDocument;
    if (!d) return null;
    const raw = Math.max(Number(d.documentElement?.scrollHeight) || 0, Number(d.body?.scrollHeight) || 0);
    return raw > 0 && Number.isFinite(raw) ? sanitizeContentHeightPx(Math.min(raw, NvWebviewEmbedPolicy.webviewMaxContentHeightPx)) : null;
  } catch { return null; }
}

/** Manages fail-closed same-origin `ResizeObserver` and rAF-coalesced `postMessage` height reports. */
export class IframeHeightTracker {
  /** @param {(el: HTMLIFrameElement, heightPx: number, emit: boolean) => void} onReport */
  constructor(onReport) {
    this.onReport = onReport;
    /** @type {Map<HTMLIFrameElement, { ro: ResizeObserver | null, detachLoad: () => void, lastHeight: number | null, pending: number | null, emit: boolean, scheduled: boolean, rafId: number | null }>} */
    this.entries = new Map();
  }
  get size() { return this.entries.size; }
  /** @param {HTMLIFrameElement} el */
  has(el) { return this.entries.has(el); }
  keys() { return this.entries.keys(); }

  /** @param {HTMLIFrameElement} el @param {number} h @param {boolean} emit */
  commit(el, h, emit) {
    const e = this.entries.get(el);
    const px = sanitizeContentHeightPx(h);
    if (!e || px === null) return;
    setDiff(el, WEBVIEW_CONTENT_HEIGHT_ATTR, String(px));
    el.style?.setProperty?.('--nv-webview-content-height', `${px}px`);
    if (e.lastHeight === px) return;
    e.lastHeight = px;
    if (typeof el.dispatchEvent === 'function') {
      el.dispatchEvent(typeof CustomEvent !== 'undefined'
        ? new CustomEvent(WEBVIEW_CONTENT_HEIGHT_EVENT, { bubbles: true, detail: { heightPx: px } })
        : new Event(WEBVIEW_CONTENT_HEIGHT_EVENT, { bubbles: true }));
    }
    this.onReport(el, px, emit);
  }

  /** @param {HTMLIFrameElement} el @param {number} h @param {boolean} emit */
  schedule(el, h, emit) {
    const e = this.entries.get(el);
    const px = sanitizeContentHeightPx(h);
    if (!e || px === null) return;
    e.pending = px; e.emit = e.emit || emit;
    if (e.scheduled) return;
    e.scheduled = true;
    const flush = () => {
      e.scheduled = false; e.rafId = null;
      const next = e.pending; const em = e.emit; e.pending = null; e.emit = false;
      if (next !== null && this.entries.has(el)) this.commit(el, next, em);
    };
    if (typeof requestAnimationFrame === 'function') e.rafId = requestAnimationFrame(flush);
    else queueMicrotask(flush);
  }

  /** @param {HTMLIFrameElement} el */
  refreshSameOrigin(el) {
    const e = this.entries.get(el);
    if (!e) return;
    try { e.ro?.disconnect(); } catch { /* ignore */ }
    e.ro = null;
    const h = sameOriginHeight(el);
    if (h !== null) this.commit(el, h, true);
    try {
      const d = el.contentDocument;
      if (d && typeof ResizeObserver !== 'undefined') {
        e.ro = new ResizeObserver(() => { const n = sameOriginHeight(el); if (n !== null) this.commit(el, n, true); });
        if (d.documentElement) e.ro.observe(d.documentElement);
        if (d.body && d.body !== d.documentElement) e.ro.observe(d.body);
      }
    } catch { e.ro = null; }
  }

  /** @param {HTMLIFrameElement} el */
  sync(el) {
    if (!el.isConnected) { this.stop(el, false); return; }
    if (el.getAttribute(WEBVIEW_MEASURE_HEIGHT_ATTR) !== '1') { this.stop(el, true); return; }
    if (!this.entries.has(el)) {
      const onLoad = () => { if (this.entries.has(el)) this.refreshSameOrigin(el); };
      el.addEventListener('load', onLoad);
      this.entries.set(el, { ro: null, detachLoad: () => el.removeEventListener('load', onLoad), lastHeight: null, pending: null, emit: false, scheduled: false, rafId: null });
    }
    this.refreshSameOrigin(el);
  }

  /** @param {HTMLIFrameElement} el @param {boolean} clearAttr */
  stop(el, clearAttr) {
    const e = this.entries.get(el);
    if (e) {
      if (e.rafId !== null && typeof cancelAnimationFrame === 'function') cancelAnimationFrame(e.rafId);
      try { e.ro?.disconnect(); } catch { /* ignore */ }
      e.detachLoad();
      this.entries.delete(el);
    }
    if (clearAttr) {
      if (el.getAttribute(WEBVIEW_CONTENT_HEIGHT_ATTR) !== null) el.removeAttribute(WEBVIEW_CONTENT_HEIGHT_ATTR);
      el.style?.removeProperty?.('--nv-webview-content-height');
    }
  }

  pruneDisconnected() { for (const el of [...this.entries.keys()]) if (!el.isConnected) this.stop(el, false); }
  clear() { for (const el of [...this.entries.keys()]) this.stop(el, false); }
}

/** Marker the generated glue calls so `wasm-bindgen` ships this module beside `host.js`. */
export function nvHostModule() {}
