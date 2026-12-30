// @ts-check
/**
 * Request validation, single-sourced `NvHttpPolicy` bounds, `WebFetchOptions` / `HttpCachePolicy`
 * mapping, and zero-buffering `FormData`/`Blob`/`File` multipart body assembly.
 */

import { HttpStatus, checkedUrl, checkNoCorsHeader, httpStatusError, setFetchModes } from './transport.js';
export { HttpStatus, httpStatusError, isHttpStatusError, idleTimer, startTimer } from './transport.js';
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
 *   readTimeoutMs?: number,
 *   maxResponseBytes?: number,
 *   schemePolicy?: import('./transport.js').SchemePolicy,
 *   followRedirects?: boolean,
 *   redirectPolicyOverride?: BrowserRedirectPolicy | null,
 *   cachePolicyOverride?: number | RequestCache | null,
 *   webOptions?: BrowserWebFetchOptions | null,
 * }} BrowserHttpRequest
 */

const TOKEN_RE = /^[!#$%&'*+\-.^_`|~0-9A-Za-z]+$/;
const FORBIDDEN_METHODS = new Set(['CONNECT', 'TRACE', 'TRACK']);
const FORBIDDEN_HEADER_RE = /[\r\n\0]/;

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

/**
 * @param {string} rawUrl
 * @param {import('./transport.js').SchemePolicy} [policy]
 */
export function validateBrowserUrl(rawUrl, policy) {
  return checkedUrl(rawUrl, NvHttpPolicy.maxUrlBytes, policy).href;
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
  const readTimeoutMs = req.readTimeoutMs ?? 0;
  const maxResponseBytes = Math.min(requestedCap, NvHttpPolicy.maxResponseBytes);
  const policy = req.redirectPolicyOverride;
  const followRedirects = policy ? policy.tag === 'Follow' : req.followRedirects !== false;
  const maxRedirects = policy?.tag === 'Follow' ? policy.maxHops : followRedirects ? NvHttpPolicy.maxRedirects : 0;
  if (!Number.isInteger(maxRedirects) || maxRedirects < 0 || maxRedirects > 0xffff_ffff) {
    throw httpStatusError(HttpStatus.InvalidArg, 'invalid redirect limit');
  }
  return { timeoutMs, readTimeoutMs, maxResponseBytes, maxRedirects, followRedirects, countsHops: policy?.tag === 'Follow' };
}

/**
 * `bytes` in memory that Fetch accepts, which shared memory is not.
 * @param {Uint8Array} bytes
 * @returns {Uint8Array<ArrayBuffer>}
 */
export function unshared(bytes) {
  return /** @type {Uint8Array<ArrayBuffer>} */ (bytes.buffer instanceof ArrayBuffer ? bytes : new Uint8Array(bytes));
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
  if (source instanceof Uint8Array) return unshared(source);
  if (source && typeof source === 'object' && 'tag' in source) {
    if (source.tag === 'Bytes') return unshared(source.value);
    if (source.tag === 'File') {
      throw httpStatusError(
        HttpStatus.Unsupported,
        'filesystem path multipart sources are unavailable in browser sandbox; pass Blob/File or Bytes',
      );
    }
  }
  throw httpStatusError(HttpStatus.InvalidArg, 'invalid multipart part source');
}

/** The rule of the Rust engine: printable ASCII without quotes. */
const BOUNDARY_RE = /^[ !#-~]{1,70}$/;

/**
 * Builds a multipart body from its parts without copying them. `FormData` is no substitute: it
 * changes line breaks in text and cannot carry binary values without a file name.
 * @param {BrowserMultipartPart[]} parts
 * @param {string | null | undefined} boundary
 * @returns {{ body: Blob, contentType: string, estimatedBytes: number }}
 */
export function buildMultipartBody(parts, boundary) {
  if (!Array.isArray(parts)) {
    throw httpStatusError(HttpStatus.InvalidArg, 'multipart parts must be an array');
  }
  const hasExplicitBoundary = typeof boundary === 'string';
  if (hasExplicitBoundary && !BOUNDARY_RE.test(boundary)) {
    throw httpStatusError(HttpStatus.InvalidArg, 'invalid multipart boundary');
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
  const targetUrl = validateBrowserUrl(req.url, req.schemePolicy);
  const bounds = resolveRequestBounds(req);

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

  if (req.bodySource && req.body && (!(req.body instanceof Uint8Array) || req.body.byteLength > 0)) {
    throw httpStatusError(HttpStatus.InvalidArg, 'request cannot have both body and bodySource');
  }
  const canSendBody = method !== 'GET' && method !== 'HEAD';
  /** @type {BodyInit | undefined} */
  let body;
  let requestWireBytes = 0;
  let multipartType;

  if (canSendBody) {
    if (req.bodySource) {
      switch (req.bodySource.tag) {
        case 'Empty':
        case 'Stream':
          break;
        case 'Bytes':
          if (req.bodySource.value.byteLength > 0) {
            body = unshared(req.bodySource.value);
            requestWireBytes = req.bodySource.value.byteLength;
          }
          break;
        case 'Multipart': {
          const built = buildMultipartBody(req.bodySource.parts, req.bodySource.boundary);
          body = built.body;
          requestWireBytes = built.estimatedBytes;
          multipartType = built.contentType;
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
      } else if (req.body instanceof Blob) {
        body = req.body;
        requestWireBytes = req.body.size;
      } else if (req.body instanceof Uint8Array && req.body.byteLength > 0) {
        body = unshared(req.body);
        requestWireBytes = req.body.byteLength;
      }
    }
  }

  /** @type {RequestInit & { priority?: 'auto' | 'high' | 'low' }} */
  const init = { method, headers };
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

  const schemePolicy = req.schemePolicy ?? /** @type {const} */ ('HttpAndHttps');
  const plan = {
    targetUrl, method, init, ...bounds, requestWireBytes, schemePolicy,
    maxUrlBytes: NvHttpPolicy.maxUrlBytes,
    originBoundHeaders: NvHttpPolicy.originBoundHeaders,
    bodyBoundHeaders: NvHttpPolicy.bodyBoundHeaders,
    streamingUpload: req.bodySource?.tag === 'Stream',
  };
  // Validate caller headers before replacing a form's content type with its actual boundary.
  setFetchModes(init, plan);
  if (init.mode === 'no-cors' && body instanceof Blob && body.type && (multipartType || !headers.has('content-type'))) {
    // Blob.type contains only printable ASCII. Fetch trims the inferred header value.
    checkNoCorsHeader(body.type.trim(), 'content-type');
  }
  if (multipartType) headers.set('content-type', multipartType);
  else if (body instanceof FormData) headers.delete('content-type');
  return plan;
}
