// @ts-check
/**
 * Request validation, single-sourced `NvHttpPolicy` bounds, `WebFetchOptions` / `HttpCachePolicy`
 * mapping, and zero-buffering `FormData`/`Blob`/`File` multipart body assembly.
 */

import { NvHttpPolicy } from './nv_http_policy.generated.js';

/**
 * @typedef {{ name: string, value: string }} HttpHeader
 * @typedef {{
 *   credentials?: number | 'same-origin' | 'include' | 'omit',
 *   mode?: number | 'cors' | 'no-cors' | 'same-origin',
 *   cache?: RequestCache,
 *   referrerPolicy?: string | null,
 *   integrity?: string | null,
 *   priority?: number | 'auto' | 'high' | 'low',
 *   keepalive?: boolean,
 * }} BrowserWebFetchOptions
 * @typedef {{ tag: 'Bytes', value: Uint8Array }
 *   | { tag: 'File', path: string, offset?: bigint | number, length?: bigint | number | null }
 *   | Uint8Array | Blob | string} BrowserMultipartSource
 * @typedef {{
 *   name: string,
 *   filename?: string | null,
 *   contentType?: string | null,
 *   headers?: HttpHeader[],
 *   source: BrowserMultipartSource,
 * }} BrowserMultipartPart
 * @typedef {{ tag: 'Empty' }
 *   | { tag: 'Bytes', value: Uint8Array }
 *   | { tag: 'File', path: string, offset?: bigint | number, length?: bigint | number | null }
 *   | { tag: 'Multipart', boundary?: string | null, parts: BrowserMultipartPart[] }
 *   | { tag: 'Stream' }} BrowserBodySource
 * @typedef {{ tag: 'Follow', maxHops: number } | { tag: 'Manual' }} BrowserRedirectPolicy
 * @typedef {{
 *   method?: string,
 *   customMethod?: string | null,
 *   url: string,
 *   headers?: HttpHeader[],
 *   body?: Uint8Array | Blob | FormData | null,
 *   bodySource?: BrowserBodySource | null,
 *   timeoutMs?: number,
 *   maxResponseBytes?: number,
 *   followRedirects?: boolean,
 *   redirectPolicyOverride?: BrowserRedirectPolicy | null,
 *   cachePolicyOverride?: number | RequestCache | null,
 *   webOptions?: BrowserWebFetchOptions | null,
 * }} BrowserHttpRequest
 */

const TOKEN_RE = /^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$/;
const FORBIDDEN_METHODS = new Set(['CONNECT', 'TRACE', 'TRACK']);
const FORBIDDEN_HEADER_RE = /[\r\n\0]/;
const NV_HTTP_ERR = Symbol('nvHttpStatus');

/** @type {Record<number | string, RequestCredentials>} */
const CREDENTIALS_MAP = Object.freeze({
  0: 'same-origin',
  1: 'include',
  2: 'omit',
  'same-origin': 'same-origin',
  include: 'include',
  omit: 'omit',
});

/** @type {Record<number | string, RequestMode>} */
const MODE_MAP = Object.freeze({
  0: 'cors',
  1: 'no-cors',
  2: 'same-origin',
  cors: 'cors',
  'no-cors': 'no-cors',
  'same-origin': 'same-origin',
});

/** @type {Record<number | string, RequestCache>} */
const CACHE_MAP = Object.freeze({
  0: 'default',
  1: 'reload',
  2: 'force-cache',
  3: 'only-if-cached',
  4: 'no-store',
  default: 'default',
  'no-store': 'no-store',
  reload: 'reload',
  'no-cache': 'no-cache',
  'force-cache': 'force-cache',
  'only-if-cached': 'only-if-cached',
});

/** @type {Record<number | string, 'auto' | 'high' | 'low'>} */
const PRIORITY_MAP = Object.freeze({
  0: 'auto',
  1: 'high',
  2: 'low',
  auto: 'auto',
  high: 'high',
  low: 'low',
});

export const HttpStatus = Object.freeze({
  Ok: 0,
  Unsupported: -2,
  PermissionDenied: -3,
  InvalidArg: -4,
  NotFound: -5,
  Cancelled: -6,
  IoError: -7,
  Codec: -8,
});

/**
 * Creates a typed error carrying a Direct-FFI `NvModStatus` code.
 * @param {number} code
 * @param {string} message
 */
export function httpStatusError(code, message) {
  return Object.assign(new Error(message), { code, [NV_HTTP_ERR]: true });
}

/**
 * @param {unknown} err
 * @returns {boolean}
 */
export function isHttpStatusError(err) {
  return Boolean(err && typeof err === 'object' && NV_HTTP_ERR in err);
}

/**
 * Validates URL length, control chars, and scheme (`http:` / `https:`) against `NvHttpPolicy`.
 * @param {string} rawUrl
 * @returns {string}
 */
export function validateBrowserUrl(rawUrl) {
  const url = String(rawUrl ?? '').trim();
  if (!url) throw httpStatusError(HttpStatus.InvalidArg, 'HTTP URL must not be empty');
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
    throw httpStatusError(HttpStatus.PermissionDenied, `blocked non-HTTP scheme '${parsed.protocol}'`);
  }
  if (parsed.username || parsed.password) {
    throw httpStatusError(HttpStatus.InvalidArg, 'URL userinfo credentials are not permitted');
  }
  return parsed.href;
}

/**
 * Resolves and validates HTTP method (standard or RFC 9110 `customMethod` token).
 * @param {BrowserHttpRequest} req
 * @returns {string}
 */
export function resolveMethod(req) {
  const raw =
    typeof req.customMethod === 'string' && req.customMethod.trim().length > 0
      ? req.customMethod.trim()
      : String(req.method ?? 'GET').trim();
  if (!raw || !TOKEN_RE.test(raw)) {
    throw httpStatusError(HttpStatus.InvalidArg, `invalid HTTP method '${raw}'`);
  }
  const upper = raw.toUpperCase();
  if (FORBIDDEN_METHODS.has(upper)) {
    throw httpStatusError(HttpStatus.InvalidArg, `forbidden Fetch HTTP method '${upper}'`);
  }
  return upper;
}

/** Longest delay `setTimeout` accepts; anything above fires immediately. */
const MAX_TIMER_MS = 2 ** 31 - 1;

/**
 * Runs `fn` after `ms`. Limits beyond what a timer can express (24 days) are not enforced.
 * @param {() => void} fn
 * @param {number} ms
 * @returns {ReturnType<typeof setTimeout> | null}
 */
export function startTimer(fn, ms) {
  return ms > 0 && ms <= MAX_TIMER_MS ? setTimeout(fn, ms) : null;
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
  let maxRedirects = req.followRedirects === false ? 0 : NvHttpPolicy.maxRedirects;
  if (req.redirectPolicyOverride) {
    if (req.redirectPolicyOverride.tag === 'Manual') {
      maxRedirects = 0;
    } else if (req.redirectPolicyOverride.tag === 'Follow') {
      maxRedirects = Math.min(
        Math.max(0, Number(req.redirectPolicyOverride.maxHops ?? 0)),
        NvHttpPolicy.maxRedirects,
      );
    }
  }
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

/** @param {string} value */
function escapeDispositionParam(value) {
  return value.replaceAll('\\', '\\\\').replaceAll('"', '\\"').replace(/[\r\n]/g, ' ');
}

/**
 * @param {BrowserMultipartSource} source
 * @returns {Blob | Uint8Array<ArrayBuffer> | string}
 */
function normalizePartPayload(source) {
  if (typeof source === 'string') return source;
  if (source instanceof Blob) return source;
  if (source instanceof Uint8Array) {
    return /** @type {Uint8Array<ArrayBuffer>} */ (
      source.buffer instanceof ArrayBuffer ? source : new Uint8Array(source)
    );
  }
  if (source && typeof source === 'object' && 'tag' in source) {
    if (source.tag === 'Bytes') {
      const v = source.value;
      return /** @type {Uint8Array<ArrayBuffer>} */ (
        v.buffer instanceof ArrayBuffer ? v : new Uint8Array(v)
      );
    }
    if (source.tag === 'File') {
      throw httpStatusError(
        HttpStatus.Unsupported,
        'filesystem path multipart sources are unavailable in browser sandbox; pass Blob/File or Bytes',
      );
    }
  }
  throw httpStatusError(HttpStatus.InvalidArg, 'invalid multipart part source');
}

/**
 * Builds a zero-buffering multipart request body (`FormData` by default, or segmented `Blob` when
 * an explicit `boundary` or custom per-part headers are requested).
 * @param {BrowserMultipartPart[]} parts
 * @param {string | null | undefined} boundary
 * @returns {{ body: FormData | Blob, contentType: string | null, estimatedBytes: number }}
 */
export function buildMultipartBody(parts, boundary) {
  if (!Array.isArray(parts)) {
    throw httpStatusError(HttpStatus.InvalidArg, 'multipart parts must be an array');
  }
  const hasExplicitBoundary = typeof boundary === 'string' && boundary.length > 0;
  const hasCustomPartHeaders = parts.some((p) => Array.isArray(p.headers) && p.headers.length > 0);
  if (hasExplicitBoundary && FORBIDDEN_HEADER_RE.test(boundary)) {
    throw httpStatusError(HttpStatus.InvalidArg, 'invalid multipart boundary');
  }

  let estimatedBytes = 0;
  if (!hasExplicitBoundary && !hasCustomPartHeaders && typeof FormData === 'function') {
    const fd = new FormData();
    for (const part of parts) {
      if (!part || typeof part.name !== 'string' || part.name.length === 0) {
        throw httpStatusError(HttpStatus.InvalidArg, 'multipart part missing field name');
      }
      const payload = normalizePartPayload(part.source);
      if (typeof payload === 'string') {
        estimatedBytes += new TextEncoder().encode(payload).byteLength;
        if (part.filename || part.contentType) {
          const blob = new Blob([payload], { type: part.contentType || 'text/plain;charset=utf-8' });
          if (part.filename) fd.append(part.name, blob, part.filename);
          else fd.append(part.name, blob);
        } else {
          fd.append(part.name, payload);
        }
      } else if (payload instanceof Blob) {
        estimatedBytes += payload.size;
        const blob =
          part.contentType && payload.type !== part.contentType
            ? payload.slice(0, payload.size, part.contentType)
            : payload;
        if (part.filename) fd.append(part.name, blob, part.filename);
        else fd.append(part.name, blob);
      } else {
        estimatedBytes += payload.byteLength;
        if (!part.filename && !part.contentType) {
          fd.append(part.name, new TextDecoder().decode(payload));
        } else {
          const mime = part.contentType || 'application/octet-stream';
          const item =
            part.filename && typeof File === 'function'
              ? new File([payload], part.filename, { type: mime })
              : new Blob([payload], { type: mime });
          if (part.filename) fd.append(part.name, item, part.filename);
          else fd.append(part.name, item);
        }
      }
    }
    return { body: fd, contentType: null, estimatedBytes };
  }

  const bound = hasExplicitBoundary
    ? boundary
    : `----NativeViewFormBoundary${Math.random().toString(16).slice(2)}${Date.now().toString(16)}`;
  /** @type {BlobPart[]} */
  const segments = [];
  for (const part of parts) {
    if (!part || typeof part.name !== 'string' || part.name.length === 0) {
      throw httpStatusError(HttpStatus.InvalidArg, 'multipart part missing field name');
    }
    const payload = normalizePartPayload(part.source);
    let head = `--${bound}\r\nContent-Disposition: form-data; name="${escapeDispositionParam(part.name)}"`;
    if (part.filename) head += `; filename="${escapeDispositionParam(part.filename)}"`;
    head += '\r\n';
    if (part.contentType) {
      if (FORBIDDEN_HEADER_RE.test(part.contentType)) {
        throw httpStatusError(HttpStatus.InvalidArg, 'invalid multipart part contentType');
      }
      head += `Content-Type: ${part.contentType}\r\n`;
    }
    if (Array.isArray(part.headers)) {
      for (const h of part.headers) {
        if (!h || !h.name || FORBIDDEN_HEADER_RE.test(h.name) || FORBIDDEN_HEADER_RE.test(h.value)) {
          throw httpStatusError(HttpStatus.InvalidArg, 'invalid multipart part header');
        }
        head += `${h.name}: ${h.value}\r\n`;
      }
    }
    head += '\r\n';
    segments.push(head, payload, '\r\n');
  }
  segments.push(`--${bound}--\r\n`);
  const contentType = `multipart/form-data; boundary=${bound}`;
  const blob = new Blob(segments, { type: contentType });
  return { body: blob, contentType, estimatedBytes: blob.size };
}

/**
 * Translates a `BrowserHttpRequest` into a validated `fetch()` `RequestInit` + metadata.
 * @param {BrowserHttpRequest} req
 * @param {AbortSignal} [signal]
 */
export function buildRequestInit(req, signal) {
  const method = resolveMethod(req);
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
  /** @type {BodyInit | undefined} */
  let body;
  let requestWireBytes = 0;

  if (canSendBody) {
    if (req.bodySource) {
      switch (req.bodySource.tag) {
        case 'Empty':
        case 'Stream':
          break;
        case 'Bytes':
          if (req.bodySource.value.byteLength > 0) {
            body = /** @type {Uint8Array<ArrayBuffer>} */ (
              req.bodySource.value.buffer instanceof ArrayBuffer
                ? req.bodySource.value
                : new Uint8Array(req.bodySource.value)
            );
            requestWireBytes = req.bodySource.value.byteLength;
          }
          break;
        case 'Multipart': {
          const built = buildMultipartBody(req.bodySource.parts, req.bodySource.boundary);
          body = built.body;
          requestWireBytes = built.estimatedBytes;
          if (built.contentType) headers.set('content-type', built.contentType);
          else headers.delete('content-type');
          break;
        }
        case 'File':
          throw httpStatusError(
            HttpStatus.Unsupported,
            'filesystem path request bodies are unsupported in browser sandbox; pass Blob/File or Bytes',
          );
        default:
          throw httpStatusError(HttpStatus.InvalidArg, 'unknown HttpBodySource tag');
      }
    } else if (req.body) {
      if (req.body instanceof FormData) {
        body = req.body;
        headers.delete('content-type');
      } else if (req.body instanceof Blob) {
        body = req.body;
        requestWireBytes = req.body.size;
      } else if (req.body instanceof Uint8Array && req.body.byteLength > 0) {
        body = /** @type {Uint8Array<ArrayBuffer>} */ (
          req.body.buffer instanceof ArrayBuffer ? req.body : new Uint8Array(req.body)
        );
        requestWireBytes = req.body.byteLength;
      }
    }
  }

  /** @type {RequestInit & { priority?: 'auto' | 'high' | 'low' }} */
  const init = { method, headers, redirect: maxRedirects > 0 ? 'follow' : 'manual' };
  if (signal) init.signal = signal;
  if (body !== undefined) init.body = body;

  const opts = req.webOptions;
  if (opts) {
    if (opts.credentials !== undefined) {
      const cred = CREDENTIALS_MAP[opts.credentials];
      if (!cred) throw httpStatusError(HttpStatus.InvalidArg, `invalid credentials mode: ${opts.credentials}`);
      init.credentials = cred;
    }
    if (opts.mode !== undefined) {
      const mode = MODE_MAP[opts.mode];
      if (!mode) throw httpStatusError(HttpStatus.InvalidArg, `invalid fetch mode: ${opts.mode}`);
      init.mode = mode;
    }
    if (opts.cache !== undefined) {
      const cache = CACHE_MAP[opts.cache];
      if (!cache) throw httpStatusError(HttpStatus.InvalidArg, `invalid fetch cache mode: ${opts.cache}`);
      init.cache = cache;
    }
    if (typeof opts.referrerPolicy === 'string' && opts.referrerPolicy.length > 0) {
      init.referrerPolicy = /** @type {ReferrerPolicy} */ (opts.referrerPolicy);
    }
    if (typeof opts.integrity === 'string' && opts.integrity.length > 0) {
      init.integrity = opts.integrity;
    }
    if (opts.priority !== undefined) {
      const prio = PRIORITY_MAP[opts.priority];
      if (!prio) throw httpStatusError(HttpStatus.InvalidArg, `invalid fetch priority: ${opts.priority}`);
      init.priority = prio;
    }
    if (typeof opts.keepalive === 'boolean') init.keepalive = opts.keepalive;
  }

  if (req.cachePolicyOverride !== null && req.cachePolicyOverride !== undefined && init.cache === undefined) {
    const cache = CACHE_MAP[req.cachePolicyOverride];
    if (!cache) throw httpStatusError(HttpStatus.InvalidArg, `invalid cache policy: ${req.cachePolicyOverride}`);
    init.cache = cache;
  }

  return { targetUrl, method, init, timeoutMs, maxResponseBytes, maxRedirects, requestWireBytes };
}
