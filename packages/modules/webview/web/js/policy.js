// @ts-check
/** Thin JS policy guards backed by generated `NvWebviewPolicy` constants. */
import { NvWebviewEmbedPolicy } from './nv_webview_embed_policy.generated.js';
import { NvWebviewPolicy } from './nv_webview_policy.generated.js';

export const WEBVIEW_BIND_EVENT = 'nvwebview';
export const WEBVIEW_SESSION_ATTR = 'data-nv-webview-session';
export const WEBVIEW_INITIAL_URL_ATTR = 'data-nv-webview-initial-url';
export const WEBVIEW_SANDBOX_POLICY_ATTR = 'data-nv-webview-sandbox';
export const WEBVIEW_REFERRER_POLICY_ATTR = 'data-nv-webview-referrerpolicy';
export const WEBVIEW_MEASURE_HEIGHT_ATTR = 'data-nv-webview-measure-height';
export const WEBVIEW_CONTENT_HEIGHT_ATTR = 'data-nv-webview-content-height';
export const WEBVIEW_CONTENT_HEIGHT_EVENT = 'nvwebviewheight';
export const WEBVIEW_CONTENT_HEIGHT_MSG_TYPE = 'nv:webview:height';
export const DEFAULT_SANDBOX_ATTR = 'allow-scripts allow-forms';
export const DEFAULT_REFERRER_POLICY = 'no-referrer';

const ALLOW_RE = /^(?:autoplay|fullscreen|encrypted-media|picture-in-picture|clipboard-write)$/;
const SANDBOX_RE = /^allow-(?:scripts|forms|popups|popups-to-escape-sandbox|presentation|modals|downloads|top-navigation-by-user-activation|same-origin)$/;
const REFERRER_RE = /^(?:no-referrer|no-referrer-when-downgrade|origin|origin-when-cross-origin|same-origin|strict-origin|strict-origin-when-cross-origin|unsafe-url)$/;
const CTRL_RE = /[\x00-\x1f\x7f]/;

/** @param {string} s @param {number} maxBytes */
export function clampMessageBody(s, maxBytes = NvWebviewPolicy.webviewMaxMessageBytes) {
  let bytes = 0;
  for (let i = 0; i < s.length; i += 1) {
    const c = s.charCodeAt(i);
    let step = c <= 0x7f ? 1 : c <= 0x7ff ? 2 : 3;
    let units = 1;
    if (c >= 0xd800 && c <= 0xdbff && i + 1 < s.length) {
      const next = s.charCodeAt(i + 1);
      if (next >= 0xdc00 && next <= 0xdfff) { step = 4; units = 2; }
    }
    if (bytes + step > maxBytes) return s.slice(0, i);
    bytes += step;
    if (units === 2) i += 1;
  }
  return s;
}

/** @param {string} url @param {(s: string) => number} utf8ByteLen @returns {string | null} */
export function validateWebViewUrl(url, utf8ByteLen) {
  if (utf8ByteLen(url) > NvWebviewPolicy.webviewMaxUrlBytes) return null;
  const t = url.replace(/^ +/, '');
  if (!t || CTRL_RE.test(t) || t.startsWith('//')) return null;
  const lo = t.toLowerCase();
  if (lo === 'about:blank') return t;
  const n = lo.startsWith('https://') ? 8 : lo.startsWith('http://') ? 7 : 0;
  if (!n) return null;
  const rest = t.slice(n);
  const slash = rest.search(/[/?#]/);
  const auth = slash === -1 ? rest : rest.slice(0, slash);
  return auth.length > 0 && !auth.includes(' ') ? t : null;
}

/** @param {string} p @returns {string | null} */
export function validateDataPartition(p) {
  return typeof p === 'string' && p.length > 0 && p.length <= NvWebviewPolicy.webviewMaxDataPartitionBytes &&
    p !== '.' && !p.includes('..') && /^[A-Za-z0-9._-]+$/.test(p) ? p : null;
}

/** @param {string} raw @param {string} sep @param {string} join @param {RegExp} re @param {boolean} allowEmptyTok @returns {string | null} */
function filterTokens(raw, sep, join, re, allowEmptyTok) {
  if (typeof raw !== 'string' || CTRL_RE.test(raw)) return null;
  const t = raw.trim();
  if (!t) return '';
  /** @type {Set<string>} */
  const out = new Set();
  for (const part of t.split(sep)) {
    const tok = part.trim();
    if (!tok) { if (allowEmptyTok) continue; return null; }
    if (!re.test(tok)) return null;
    out.add(tok);
  }
  return [...out].join(join);
}

/** @param {string} raw @returns {string | null} */
export const sanitizeAllowAttr = (raw) => filterTokens(raw, ';', '; ', ALLOW_RE, false);
/** @param {string} raw @returns {string | null} */
export const sanitizeSandboxAttr = (raw) => filterTokens(raw, ' ', ' ', SANDBOX_RE, true);
/** @param {string} raw @returns {string | null} */
export const validateReferrerPolicy = (raw) => (typeof raw === 'string' && REFERRER_RE.test(raw) ? raw : null);

/** @param {unknown} raw @returns {number | null} */
export function sanitizeContentHeightPx(raw) {
  if (typeof raw !== 'number' || !Number.isFinite(raw) || raw <= 0) return null;
  const px = Math.ceil(raw);
  return px >= 1 && px <= NvWebviewEmbedPolicy.webviewMaxContentHeightPx ? px : null;
}

/** @param {unknown} data @param {(s: string) => number} [utf8ByteLen] @returns {number | null} */
export function parseContentHeightMessage(data, utf8ByteLen) {
  /** @type {unknown} */
  let obj = data;
  if (typeof data === 'string') {
    const len = utf8ByteLen ? utf8ByteLen(data) : new TextEncoder().encode(data).length;
    if (!len || len > NvWebviewEmbedPolicy.webviewMaxContentHeightMsgBytes) return null;
    try { obj = JSON.parse(data); } catch { return null; }
  }
  if (!obj || typeof obj !== 'object' || Array.isArray(obj)) return null;
  const proto = Object.getPrototypeOf(obj);
  if (proto !== Object.prototype && proto !== null) return null;
  const r = /** @type {Record<string, unknown>} */ (obj);
  return Object.keys(r).length === 2 && Object.hasOwn(r, 'type') && Object.hasOwn(r, 'height') && r.type === WEBVIEW_CONTENT_HEIGHT_MSG_TYPE
    ? sanitizeContentHeightPx(r.height) : null;
}

/** Marker the generated glue calls so `wasm-bindgen` ships this module beside `host.js`. */
export function nvHostModule() {}
