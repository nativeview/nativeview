// @ts-check
/**
 * Browser implementation of the `WebAuth` hybrid module (`impl = "host"`), bound to Rust by
 * `nativeview_web_auth::export_web_auth_web_host!` and type-checked against the generated
 * `HybridWebAuthHost` (`web_host_js_typecheck`, [INV:web-host-generated-bindings]).
 *
 * Opens a real OAuth popup window (`window.open`), accepts callbacks ONLY from same-origin
 * `window.postMessage` or `BroadcastChannel` payloads bearing the `nv_web_auth_callback` marker
 * and a valid callback URL matching `callbackScheme`, polls `popup.closed` for user cancellation,
 * and enforces the single-active-session contract (`InvalidArg` on concurrent authenticate).
 */

import { NvWebAuthPolicy } from './nv_web_auth_policy.generated.js';

/** @typedef {import('../ts/web_auth_hybrid.generated.js').HybridWebAuthHost} HybridWebAuthHost */
/** @typedef {import('../ts/web_auth_hybrid.generated.js').WebAuthOutcome} WebAuthOutcome */
/** @typedef {import('../ts/web_auth_hybrid.generated.js').WebAuthRequest} WebAuthRequest */
/** @typedef {import('../ts/web_auth_hybrid.generated.js').WebAuthResult} WebAuthResult */
/** @typedef {import('@nativeview/host').HybridHostRuntime} HybridHostRuntime */

const OUTCOME_COMPLETED = /** @type {WebAuthOutcome} */ (1);
const OUTCOME_CANCELLED = /** @type {WebAuthOutcome} */ (2);

const POPUP_NAME = 'nv_web_auth';
const POPUP_FEATURES = 'popup=yes,width=520,height=680';
const CALLBACK_MESSAGE_TYPE = 'nv_web_auth_callback';
const BROADCAST_CHANNEL_NAME = 'nv_web_auth_callback';
const CLOSE_POLL_INTERVAL_MS = 120;

const DISALLOWED_SCHEMES = new Set([
  'javascript',
  'data',
  'file',
  'about',
  'vbscript',
  'blob',
  'filesystem',
]);

const UTF8_ENCODER = typeof TextEncoder !== 'undefined' ? new TextEncoder() : null;

/**
 * @param {string} str
 * @returns {number}
 */
function utf8ByteLength(str) {
  if (UTF8_ENCODER) return UTF8_ENCODER.encode(str).byteLength;
  let bytes = 0;
  for (let i = 0; i < str.length; i += 1) {
    const code = str.charCodeAt(i);
    if (code < 0x80) bytes += 1;
    else if (code < 0x800) bytes += 2;
    else if (code >= 0xd800 && code <= 0xdbff) {
      bytes += 4;
      i += 1;
    } else bytes += 3;
  }
  return bytes;
}

/**
 * @param {string} s
 * @returns {boolean}
 */
function hasDisallowedUrlChars(s) {
  for (let i = 0; i < s.length; i += 1) {
    const c = s.charCodeAt(i);
    if (
      c <= 0x20 ||
      (c >= 0x7f && c <= 0x9f) ||
      c === 0x061c ||
      (c >= 0x200e && c <= 0x200f) ||
      (c >= 0x2028 && c <= 0x202e) ||
      (c >= 0x2066 && c <= 0x2069)
    ) {
      return true;
    }
  }
  return false;
}

/**
 * @param {string} scheme
 * @returns {boolean}
 */
function isValidCallbackScheme(scheme) {
  if (
    typeof scheme !== 'string' ||
    scheme.length === 0 ||
    utf8ByteLength(scheme) > NvWebAuthPolicy.maxWebAuthCallbackSchemeBytes
  ) {
    return false;
  }
  if (!/^[A-Za-z][A-Za-z0-9+.-]*$/.test(scheme)) return false;
  return !DISALLOWED_SCHEMES.has(scheme.toLowerCase());
}

/**
 * @param {string} url
 * @returns {boolean}
 */
function isValidAuthUrl(url) {
  if (
    typeof url !== 'string' ||
    url.length === 0 ||
    utf8ByteLength(url) > NvWebAuthPolicy.maxWebAuthUrlBytes ||
    hasDisallowedUrlChars(url)
  ) {
    return false;
  }
  try {
    const parsed = new URL(url);
    if (parsed.username || parsed.password) return false;
    if (parsed.protocol === 'https:') {
      return parsed.hostname.length > 0 && !/^\.+$/.test(parsed.hostname);
    }
    if (parsed.protocol === 'http:') {
      const h = parsed.hostname.toLowerCase();
      return h === '127.0.0.1' || h === '[::1]' || h === '::1' || h === 'localhost';
    }
    return false;
  } catch {
    return false;
  }
}

/**
 * Validates that `candidate` is a safe callback URL matching `expectedScheme` (or same-origin
 * page URL when `expectedScheme` is `http` or `https`).
 * @param {unknown} candidate
 * @param {string} expectedScheme
 * @param {string} pageOrigin
 * @returns {string | null}
 */
function validateCallbackPayloadUrl(candidate, expectedScheme, pageOrigin) {
  if (
    typeof candidate !== 'string' ||
    candidate.length === 0 ||
    utf8ByteLength(candidate) > NvWebAuthPolicy.maxWebAuthCallbackUrlBytes ||
    hasDisallowedUrlChars(candidate)
  ) {
    return null;
  }
  const colon = candidate.indexOf(':');
  if (colon <= 0) return null;
  const scheme = candidate.slice(0, colon).toLowerCase();
  const expected = expectedScheme.toLowerCase();
  if (DISALLOWED_SCHEMES.has(scheme)) return null;
  if (scheme === expected) {
    return candidate;
  }
  // Allow same-origin http(s) callback pages (e.g. popup redirect to `/callback.html?code=...`)
  // when the caller passed a custom scheme on native or http/https on web.
  if ((scheme === 'http' || scheme === 'https') && pageOrigin) {
    try {
      const parsed = new URL(candidate);
      if (parsed.origin === pageOrigin) {
        return candidate;
      }
    } catch {
      return null;
    }
  }
  return null;
}

/**
 * Extracts a validated callback URL from a `postMessage` / `BroadcastChannel` payload.
 * @param {unknown} data
 * @param {string} expectedScheme
 * @param {string} pageOrigin
 * @returns {string | null}
 */
function extractCallbackUrl(data, expectedScheme, pageOrigin) {
  if (!data || typeof data !== 'object') return null;
  const rec = /** @type {{ type?: unknown, url?: unknown, callbackUrl?: unknown }} */ (data);
  if (rec.type !== CALLBACK_MESSAGE_TYPE) return null;
  const rawUrl = typeof rec.callbackUrl === 'string' ? rec.callbackUrl : rec.url;
  return validateCallbackPayloadUrl(rawUrl, expectedScheme, pageOrigin);
}

/** @returns {Window | null} */
function getWindow() {
  if (typeof globalThis === 'undefined') return null;
  const win = /** @type {{ window?: Window }} */ (globalThis).window;
  return win && typeof win === 'object' ? win : null;
}

/**
 * @typedef {{
 *   requestId: number,
 *   popup: Window,
 *   cleanup: () => void,
 *   resolve: (res: WebAuthResult) => void,
 *   settled: boolean,
 * }} ActiveSession
 */

/** @implements {HybridWebAuthHost} */
class WebWebAuthHost {
  /**
   * @param {undefined} _events
   * @param {HybridHostRuntime} rt
   */
  constructor(_events, rt) {
    this.rt = rt;
    /** @type {ActiveSession | null} */
    this.active = null;
  }

  /** @returns {boolean} */
  canAuthenticate() {
    const win = getWindow();
    return Boolean(win && typeof win.open === 'function');
  }

  /**
   * @param {WebAuthRequest} request
   * @param {number} [requestId]
   * @returns {Promise<WebAuthResult>}
   */
  authenticate(request, requestId = 0) {
    const win = getWindow();
    if (!win || typeof win.open !== 'function') {
      return Promise.reject(this.rt.fail(this.rt.Unsupported, 'Browser window.open is unavailable'));
    }
    if (!request || !isValidAuthUrl(request.url) || !isValidCallbackScheme(request.callbackScheme)) {
      return Promise.reject(this.rt.fail(this.rt.InvalidArg, 'Invalid web-auth request'));
    }
    if (this.active !== null) {
      return Promise.reject(
        this.rt.fail(this.rt.InvalidArg, 'Another web-auth session is already active'),
      );
    }

    const popup = win.open(request.url, POPUP_NAME, POPUP_FEATURES);
    if (!popup) {
      return Promise.reject(
        this.rt.fail(this.rt.PermissionDenied, 'Browser blocked the authentication popup window'),
      );
    }

    const expectedOrigin = win.location ? win.location.origin : '';
    const expectedScheme = request.callbackScheme;

    return new Promise((resolve) => {
      /** @type {BroadcastChannel | null} */
      let channel = null;
      /** @type {ReturnType<typeof setInterval> | null} */
      let pollTimer = null;

      /** @param {MessageEvent} event */
      const onMessage = (event) => {
        // Strictly reject cross-origin spoofed messages.
        if (!expectedOrigin || event.origin !== expectedOrigin) {
          return;
        }
        const callbackUrl = extractCallbackUrl(event.data, expectedScheme, expectedOrigin);
        if (callbackUrl === null) {
          return;
        }
        settle({ outcome: OUTCOME_COMPLETED, callbackUrl });
      };

      const cleanup = () => {
        if (typeof win.removeEventListener === 'function') {
          win.removeEventListener('message', onMessage);
        }
        if (channel !== null) {
          try {
            channel.onmessage = null;
            channel.close();
          } catch {
            // Ignore BroadcastChannel close errors.
          }
          channel = null;
        }
        if (pollTimer !== null) {
          clearInterval(pollTimer);
          pollTimer = null;
        }
      };

      /** @param {WebAuthResult} result */
      const settle = (result) => {
        if (session.settled) return;
        session.settled = true;
        if (this.active === session) {
          this.active = null;
        }
        cleanup();
        try {
          if (!popup.closed && typeof popup.close === 'function') {
            popup.close();
          }
        } catch {
          // Ignore cross-origin close restrictions.
        }
        resolve(result);
      };

      /** @type {ActiveSession} */
      const session = {
        requestId,
        popup,
        cleanup,
        resolve: settle,
        settled: false,
      };
      this.active = session;

      if (typeof win.addEventListener === 'function') {
        win.addEventListener('message', onMessage);
      }

      const ChannelCtor = /** @type {{ BroadcastChannel?: typeof BroadcastChannel }} */ (globalThis)
        .BroadcastChannel;
      if (typeof ChannelCtor === 'function') {
        try {
          channel = new ChannelCtor(BROADCAST_CHANNEL_NAME);
          channel.onmessage = (event) => {
            const callbackUrl = extractCallbackUrl(event.data, expectedScheme, expectedOrigin);
            if (callbackUrl !== null) {
              settle({ outcome: OUTCOME_COMPLETED, callbackUrl });
            }
          };
        } catch {
          channel = null;
        }
      }

      pollTimer = setInterval(() => {
        try {
          if (popup.closed) {
            settle({ outcome: OUTCOME_CANCELLED, callbackUrl: null });
          }
        } catch {
          // Ignore transient cross-origin closed probe errors.
        }
      }, CLOSE_POLL_INTERVAL_MS);
    });
  }

  cancelSession() {
    const active = this.active;
    if (!active) return;
    active.resolve({ outcome: OUTCOME_CANCELLED, callbackUrl: null });
  }

  /** @param {number} requestId */
  cancel(requestId) {
    const active = this.active;
    if (!active) return;
    if (requestId === 0 || active.requestId === requestId) {
      active.resolve({ outcome: OUTCOME_CANCELLED, callbackUrl: null });
    }
  }

  dispose() {
    this.cancelSession();
  }
}

/** @type {import('../ts/web_auth_hybrid.generated.js').CreateWebAuthHost} */
export const createWebAuthHost = (events, rt) => new WebWebAuthHost(events, rt);
