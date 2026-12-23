// @ts-check
/**
 * Browser `fetch()` implementation for the `nativeview-http` capability module.
 *
 * Enforces single-sourced limits from `./nv_http_policy.generated.js` (`HTTP_POLICY`,
 * `[INV:host-policy-single-source]`): URL length ceiling, default timeout, hard streaming
 * response byte ceiling (via `ReadableStream`), and redirect handling.
 */

import { NvHttpPolicy } from './nv_http_policy.generated.js';

/**
 * @typedef {{ name: string, value: string }} HttpHeader
 * @typedef {{
 *   method: string,
 *   url: string,
 *   headers?: HttpHeader[],
 *   body?: Uint8Array | null,
 *   timeoutMs?: number,
 *   maxResponseBytes?: number,
 *   followRedirects?: boolean,
 * }} BrowserHttpRequest
 * @typedef {{
 *   status: number,
 *   headers: HttpHeader[],
 *   body: Uint8Array,
 *   finalUrl: string,
 * }} BrowserHttpResponse
 * @typedef {{
 *   promise: Promise<BrowserHttpResponse>,
 *   cancel: () => void,
 * }} CancellableHttpCall
 */

const ALLOWED_METHODS = new Set(['GET', 'POST', 'PUT', 'PATCH', 'DELETE', 'HEAD', 'OPTIONS']);
const FORBIDDEN_HEADER_RE = /[\r\n\0]/;
const NV_HTTP_ERR = Symbol('nvHttpStatus');

/**
 * Creates a typed error carrying a Direct-FFI `NvModStatus` code.
 * @param {number} code
 * @param {string} message
 */
function httpStatusError(code, message) {
  return Object.assign(new Error(message), { code, [NV_HTTP_ERR]: true });
}

export const HttpStatus = Object.freeze({
  Unsupported: -2,
  PermissionDenied: -3,
  InvalidArg: -4,
  Cancelled: -6,
  IoError: -7,
});

/**
 * Validates URL length, control chars, and scheme (`http:` / `https:`) against `NvHttpPolicy`.
 * @param {string} rawUrl
 * @returns {string}
 */
export function validateBrowserUrl(rawUrl) {
  const url = String(rawUrl ?? '').trim();
  if (!url) {
    throw httpStatusError(HttpStatus.InvalidArg, 'HTTP URL must not be empty');
  }
  const utf8Bytes = new TextEncoder().encode(url).byteLength;
  if (utf8Bytes > NvHttpPolicy.maxUrlBytes) {
    throw httpStatusError(
      HttpStatus.InvalidArg,
      `HTTP URL length (${utf8Bytes}) exceeds limit (${NvHttpPolicy.maxUrlBytes})`,
    );
  }
  if (/[\x00-\x1f\x7f]/.test(url)) {
    throw httpStatusError(HttpStatus.InvalidArg, 'HTTP URL contains control characters');
  }
  let parsed;
  try {
    const base =
      typeof globalThis.location?.href === 'string' ? globalThis.location.href : undefined;
    parsed = new URL(url, base);
  } catch {
    throw httpStatusError(HttpStatus.InvalidArg, `malformed HTTP URL: ${url}`);
  }
  if (parsed.protocol !== 'http:' && parsed.protocol !== 'https:') {
    throw httpStatusError(
      HttpStatus.PermissionDenied,
      `blocked non-HTTP scheme '${parsed.protocol}'`,
    );
  }
  if (parsed.username || parsed.password) {
    throw httpStatusError(HttpStatus.InvalidArg, 'URL userinfo credentials are not permitted');
  }
  return parsed.href;
}

/**
 * Resolves effective request bounds clamped to `NvHttpPolicy`.
 * @param {BrowserHttpRequest} req
 */
export function resolveRequestBounds(req) {
  const timeoutMs =
    typeof req.timeoutMs === 'number' && req.timeoutMs > 0
      ? req.timeoutMs
      : NvHttpPolicy.defaultTimeoutMs;
  const requestedCap =
    typeof req.maxResponseBytes === 'number' && req.maxResponseBytes > 0
      ? req.maxResponseBytes
      : NvHttpPolicy.maxResponseBytes;
  const maxResponseBytes = Math.min(requestedCap, NvHttpPolicy.maxResponseBytes);
  const maxRedirects = req.followRedirects === false ? 0 : NvHttpPolicy.maxRedirects;
  return { timeoutMs, maxResponseBytes, maxRedirects };
}

/**
 * Resolves single-sourced streaming credit, transfer progress throttle, and beacon limits
 * from `NvHttpPolicy` (`[INV:host-policy-single-source]`).
 */
export function resolveStreamAndTransferBounds() {
  return {
    progressMinIntervalMs: NvHttpPolicy.progressMinIntervalMs,
    progressMinBytesDelta: NvHttpPolicy.progressMinBytesDelta,
    defaultStreamReadCredits: NvHttpPolicy.defaultStreamReadCredits,
    maxBeaconBytes: NvHttpPolicy.maxBeaconBytes,
  };
}

/**
 * Dispatches a lifecycle-safe browser beacon bounded by `NvHttpPolicy.maxBeaconBytes`.
 * @param {string} rawUrl
 * @param {Uint8Array | null | undefined} body
 * @param {string} [contentType]
 * @param {((url: string, data?: BodyInit | null) => boolean) | null} [beaconImpl]
 * @returns {boolean}
 */
export function sendBrowserBeacon(rawUrl, body, contentType, beaconImpl) {
  const targetUrl = validateBrowserUrl(rawUrl);
  const bytes = body ? new Uint8Array(body) : new Uint8Array(0);
  if (bytes.byteLength > NvHttpPolicy.maxBeaconBytes) {
    throw httpStatusError(
      HttpStatus.InvalidArg,
      `HTTP beacon payload (${bytes.byteLength}) exceeds limit (${NvHttpPolicy.maxBeaconBytes})`,
    );
  }
  const fn =
    typeof beaconImpl === 'function'
      ? beaconImpl
      : typeof globalThis.navigator?.sendBeacon === 'function'
        ? globalThis.navigator.sendBeacon.bind(globalThis.navigator)
        : null;
  if (!fn) {
    throw httpStatusError(HttpStatus.Unsupported, 'navigator.sendBeacon is unavailable');
  }
  const payload =
    typeof Blob === 'function' && contentType
      ? new Blob([bytes], { type: contentType })
      : bytes;
  return Boolean(fn(targetUrl, payload));
}

/**
 * Starts a cancellable browser `fetch()` request enforcing `NvHttpPolicy` bounds.
 * @param {BrowserHttpRequest} req
 * @param {typeof globalThis.fetch} [fetchImpl]
 * @returns {CancellableHttpCall}
 */
export function sendBrowserHttp(req, fetchImpl = globalThis.fetch) {
  const ac = new AbortController();
  let timedOut = false;
  let timer = /** @type {ReturnType<typeof setTimeout> | null} */ (null);

  const cancel = () => {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
    try {
      ac.abort('cancelled');
    } catch {
      // ignore duplicate abort
    }
  };

  const promise = (async () => {
    if (typeof fetchImpl !== 'function') {
      throw httpStatusError(HttpStatus.Unsupported, 'globalThis.fetch is unavailable');
    }
    const method = String(req.method ?? 'GET').toUpperCase();
    if (!ALLOWED_METHODS.has(method)) {
      throw httpStatusError(HttpStatus.InvalidArg, `unsupported HTTP method '${method}'`);
    }
    const targetUrl = validateBrowserUrl(req.url);
    const { timeoutMs, maxResponseBytes, maxRedirects } = resolveRequestBounds(req);

    const headers = new Headers();
    if (Array.isArray(req.headers)) {
      for (const h of req.headers) {
        if (!h || !h.name || FORBIDDEN_HEADER_RE.test(h.name) || FORBIDDEN_HEADER_RE.test(h.value)) {
          throw httpStatusError(HttpStatus.InvalidArg, 'invalid HTTP header name or value');
        }
        try {
          headers.append(h.name, h.value);
        } catch {
          throw httpStatusError(HttpStatus.InvalidArg, 'invalid HTTP header name or value');
        }
      }
    }

    const canSendBody = method !== 'GET' && method !== 'HEAD';
    const body =
      canSendBody && req.body && req.body.byteLength > 0
        ? new Uint8Array(req.body)
        : undefined;

    if (timeoutMs > 0) {
      timer = setTimeout(() => {
        timedOut = true;
        try {
          ac.abort('timeout');
        } catch {
          // ignore
        }
      }, timeoutMs);
    }

    try {
      /** @type {RequestInit} */
      const init = {
        method,
        headers,
        redirect: maxRedirects > 0 ? 'follow' : 'manual',
        signal: ac.signal,
      };
      if (body !== undefined) {
        init.body = body;
      }
      const res = await fetchImpl(targetUrl, init);

      if (maxRedirects === 0 && res.type === 'opaqueredirect') {
        try {
          await res.body?.cancel();
        } catch {
          // ignore
        }
        return {
          status: res.status || 302,
          headers: [],
          body: new Uint8Array(0),
          finalUrl: res.url || targetUrl,
        };
      }

      let outBody;
      if (method === 'HEAD' || res.status === 204 || res.status === 304) {
        try {
          await res.body?.cancel();
        } catch {
          // ignore
        }
        outBody = new Uint8Array(0);
      } else {
        const contentLength = res.headers?.get('content-length');
        if (contentLength !== null && contentLength !== undefined) {
          const declared = Number(contentLength);
          if (Number.isFinite(declared) && declared > maxResponseBytes) {
            try {
              await res.body?.cancel();
            } catch {
              // ignore
            }
            throw httpStatusError(
              HttpStatus.IoError,
              `response Content-Length (${declared}) exceeded cap (${maxResponseBytes})`,
            );
          }
        }
        if (res.body && typeof res.body.getReader === 'function') {
          const reader = res.body.getReader();
          /** @type {Uint8Array[]} */
          const chunks = [];
          let total = 0;
          for (;;) {
            const { done, value } = await reader.read();
            if (done) break;
            if (!value || value.byteLength === 0) continue;
            total += value.byteLength;
            if (total > maxResponseBytes) {
              try {
                await reader.cancel();
              } catch {
                // ignore
              }
              throw httpStatusError(
                HttpStatus.IoError,
                `response body (${total} bytes) exceeded cap (${maxResponseBytes})`,
              );
            }
            chunks.push(value);
          }
          if (chunks.length === 0) {
            outBody = new Uint8Array(0);
          } else if (chunks.length === 1) {
            outBody = chunks[0] ?? new Uint8Array(0);
          } else {
            outBody = new Uint8Array(total);
            let off = 0;
            for (const chunk of chunks) {
              outBody.set(chunk, off);
              off += chunk.byteLength;
            }
          }
        } else {
          const ab = await res.arrayBuffer();
          if (ab.byteLength > maxResponseBytes) {
            throw httpStatusError(
              HttpStatus.IoError,
              `response body (${ab.byteLength} bytes) exceeded cap (${maxResponseBytes})`,
            );
          }
          outBody = new Uint8Array(ab);
        }
      }

      /** @type {HttpHeader[]} */
      const respHeaders = [];
      if (res.headers && typeof res.headers.forEach === 'function') {
        res.headers.forEach((value, name) => {
          respHeaders.push({ name, value });
        });
      }

      return {
        status: res.status,
        headers: respHeaders,
        body: outBody,
        finalUrl: res.url || targetUrl,
      };
    } catch (err) {
      if (err && typeof err === 'object' && NV_HTTP_ERR in err) {
        throw err;
      }
      if (timedOut) {
        throw httpStatusError(HttpStatus.IoError, 'browser fetch timed out');
      }
      if (ac.signal.aborted) {
        throw httpStatusError(HttpStatus.Cancelled, 'browser fetch cancelled');
      }
      const msg = err instanceof Error ? err.message : String(err);
      throw httpStatusError(HttpStatus.IoError, msg);
    } finally {
      if (timer !== null) {
        clearTimeout(timer);
        timer = null;
      }
    }
  })();

  return { promise, cancel };
}
