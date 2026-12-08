// @ts-check
/**
 * Browser implementation of the `WebAuth` hybrid module (`impl = "host"`), bound to Rust by
 * `nativeview_web_auth::export_web_auth_web_host!` and type-checked against the generated
 * `HybridWebAuthHost` (`web_host_js_typecheck`, [INV:web-host-generated-bindings]).
 *
 * Opens a real OAuth popup window (`window.open`), accepts callbacks ONLY from non-opaque
 * same-origin `window.postMessage` (verified against `event.source === popup`) or same-origin
 * `BroadcastChannel` payloads bearing the `nv_web_auth_callback` marker and a valid callback URL
 * matching `callbackScheme`, polls `popup.closed` for user cancellation, and enforces the
 * single-active-session contract (`InvalidArg` on concurrent authenticate).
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

const DISALLOWED_ASCII_URI_CHARS = new Set([0x22, 0x3c, 0x3e, 0x5c, 0x60, 0x7b, 0x7c, 0x7d, 0x5e]);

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
 * Mirrors `nativeview_web_auth::contract` and `nv/web_auth/validation.h`: rejects ASCII controls,
 * spaces, RFC 3986 / `ShellExecuteW` disallowed chars (`" < > \ ` { } | ^`), C1 controls,
 * Unicode spaces, zero-width chars, and Bidi overrides.
 * @param {string} s
 * @returns {boolean}
 */
function hasDisallowedUrlChars(s) {
  for (let i = 0; i < s.length; i += 1) {
    const c = s.charCodeAt(i);
    if (
      c <= 0x20 ||
      DISALLOWED_ASCII_URI_CHARS.has(c) ||
      (c >= 0x7f && c <= 0x9f) ||
      c === 0x00a0 ||
      c === 0x061c ||
      c === 0x1680 ||
      (c >= 0x2000 && c <= 0x200f) ||
      (c >= 0x2028 && c <= 0x202f) ||
      c === 0x205f ||
      (c >= 0x2066 && c <= 0x2069) ||
      c === 0x3000
    ) {
      return true;
    }
  }
  return false;
}

/**
 * @param {string} port
 * @returns {boolean}
 */
function isValidPort(port) {
  if (port.length === 0 || port.length > 5) return false;
  let val = 0;
  for (let i = 0; i < port.length; i += 1) {
    const c = port.charCodeAt(i);
    if (c < 0x30 || c > 0x39) return false;
    val = val * 10 + (c - 0x30);
  }
  return val <= 65535;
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
 * Strict Rust/C authority parser: rejects missing `://`, empty/non-empty userinfo (`@`),
 * non-canonical loopback IPs (`127.1`, `0x7f000001`), backslash authorities, and invalid ports.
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
  const sep = url.indexOf('://');
  if (sep <= 0) return false;
  const scheme = url.slice(0, sep).toLowerCase();
  const isHttps = scheme === 'https';
  const isHttp = scheme === 'http';
  if (!isHttps && !isHttp) return false;

  const rest = url.slice(sep + 3);
  let authEnd = rest.length;
  for (let i = 0; i < rest.length; i += 1) {
    const c = rest.charCodeAt(i);
    if (c === 0x2f || c === 0x3f || c === 0x23) {
      authEnd = i;
      break;
    }
  }
  if (authEnd === 0) return false;
  const authority = rest.slice(0, authEnd);
  if (authority.includes('@')) return false;

  let host = '';
  if (authority.startsWith('[')) {
    const close = authority.indexOf(']');
    if (close < 0) return false;
    host = authority.slice(0, close + 1);
    if (close + 1 < authority.length) {
      if (authority.charCodeAt(close + 1) !== 0x3a || !isValidPort(authority.slice(close + 2))) {
        return false;
      }
    }
  } else {
    const colon = authority.indexOf(':');
    if (colon >= 0) {
      host = authority.slice(0, colon);
      if (!isValidPort(authority.slice(colon + 1))) return false;
    } else {
      host = authority;
    }
  }
  if (host.length === 0) return false;

  if (isHttps) {
    return !/^\.+$/.test(host);
  }
  return host === '127.0.0.1' || host === '[::1]' || host.toLowerCase() === 'localhost';
}

/**
 * Returns true when `origin` is a non-empty, non-opaque (`!== 'null'`) origin string.
 * @param {string} origin
 * @returns {boolean}
 */
function isNonOpaqueOrigin(origin) {
  return typeof origin === 'string' && origin.length > 0 && origin !== 'null';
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
  // Allow same-origin http(s) callback pages only when `pageOrigin` is non-opaque.
  if ((scheme === 'http' || scheme === 'https') && isNonOpaqueOrigin(pageOrigin)) {
    try {
      const parsed = new URL(candidate);
      if (isNonOpaqueOrigin(parsed.origin) && parsed.origin === pageOrigin) {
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
 *   reject: (err: unknown) => void,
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

    const expectedOrigin = win.location ? win.location.origin : '';
    if (!isNonOpaqueOrigin(expectedOrigin)) {
      return Promise.reject(
        this.rt.fail(this.rt.PermissionDenied, 'Cannot authenticate from an opaque origin'),
      );
    }

    const popup = win.open(request.url, POPUP_NAME, POPUP_FEATURES);
    if (!popup) {
      return Promise.reject(
        this.rt.fail(this.rt.PermissionDenied, 'Browser blocked the authentication popup window'),
      );
    }

    const expectedScheme = request.callbackScheme;

    return new Promise((resolve, reject) => {
      /** @type {BroadcastChannel | null} */
      let channel = null;
      /** @type {ReturnType<typeof setInterval> | null} */
      let pollTimer = null;

      /** @param {MessageEvent} event */
      const onMessage = (event) => {
        // Strictly reject opaque/cross-origin messages and spoofed same-origin windows.
        if (!isNonOpaqueOrigin(event.origin) || event.origin !== expectedOrigin) {
          return;
        }
        if (event.source && event.source !== popup) {
          return;
        }
        const callbackUrl = extractCallbackUrl(event.data, expectedScheme, expectedOrigin);
        if (callbackUrl === null) {
          return;
        }
        settleResolve({ outcome: OUTCOME_COMPLETED, callbackUrl });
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

      const teardownPopup = () => {
        cleanup();
        try {
          if (!popup.closed && typeof popup.close === 'function') {
            popup.close();
          }
        } catch {
          // Ignore cross-origin close restrictions.
        }
      };

      /** @param {WebAuthResult} result */
      const settleResolve = (result) => {
        if (session.settled) return;
        session.settled = true;
        if (this.active === session) {
          this.active = null;
        }
        teardownPopup();
        resolve(result);
      };

      /** @param {unknown} err */
      const settleReject = (err) => {
        if (session.settled) return;
        session.settled = true;
        if (this.active === session) {
          this.active = null;
        }
        teardownPopup();
        reject(err);
      };

      /** @type {ActiveSession} */
      const session = {
        requestId,
        popup,
        cleanup,
        resolve: settleResolve,
        reject: settleReject,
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
              settleResolve({ outcome: OUTCOME_COMPLETED, callbackUrl });
            }
          };
        } catch {
          channel = null;
        }
      }

      pollTimer = setInterval(() => {
        try {
          if (popup.closed) {
            settleResolve({ outcome: OUTCOME_CANCELLED, callbackUrl: null });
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
      active.reject(this.rt.fail(this.rt.Cancelled, 'WebAuth request cancelled'));
    }
  }

  dispose() {
    this.cancelSession();
  }
}

/** @type {import('../ts/web_auth_hybrid.generated.js').CreateWebAuthHost} */
export const createWebAuthHost = (events, rt) => new WebWebAuthHost(events, rt);
