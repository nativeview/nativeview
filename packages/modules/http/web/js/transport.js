// @ts-check
/**
 * Common Fetch transport for the TypeScript host and the Rust wasm-bindgen client.
 * Keep this module self-contained. wasm-bindgen ships it as a single JS snippet.
 * Each caller supplies the generated HTTP bounds for its target.
 *
 * @typedef {'HttpAndHttps' | 'HttpsOnly' | 'HttpsOrLoopbackHttp'} SchemePolicy
 * @typedef {{
 *   schemePolicy: SchemePolicy, followRedirects: boolean, maxRedirects: number, countsHops: boolean,
 *   streamingUpload?: boolean,
 * }} RedirectRules `countsHops`: the caller chose `maxRedirects` itself, so it has to be kept exactly.
 * @typedef {RedirectRules & {
 *   targetUrl: string, init: RequestInit & { duplex?: 'half' }, maxUrlBytes: number,
 *   originBoundHeaders: readonly string[], bodyBoundHeaders: readonly string[],
 *   bodyView?: () => Uint8Array<ArrayBuffer>,
 * }} FetchPlan
 */

const NV_HTTP_ERR = Symbol('nvHttpStatus');

export const HttpStatus = Object.freeze({
  Ok: 0,
  Unsupported: -2,
  PermissionDenied: -3,
  InvalidArg: -4,
  NotFound: -5,
  Cancelled: -6,
  IoError: -7,
  Codec: -11,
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
 * Runs `fn` when `reset` was not called for `ms`; `stop` ends that.
 * @param {() => void} fn
 * @param {number} ms
 */
export function idleTimer(fn, ms) {
  let timer = /** @type {ReturnType<typeof setTimeout> | null} */ (null);
  const stop = () => {
    if (timer !== null) clearTimeout(timer);
    timer = null;
  };
  const reset = () => {
    stop();
    timer = startTimer(fn, ms);
  };
  return { reset, stop };
}

/** @param {{ cancel?: () => unknown } | null | undefined} stream */
export function cancelQuiet(stream) {
  // A peer may never finish cancelling. Never let it stall the next hop or mask a policy error.
  try { Promise.resolve(stream?.cancel?.()).catch(() => {}); } catch { /* already closed */ }
}

/**
 * @param {string} host Canonical URL.hostname, including brackets around IPv6.
 * @param {string | undefined} authority
 */
function loopback(host, authority) {
  // Rust accepts dotted decimal literals only. URL also accepts forms like 127.1 and 0x7f000001.
  if (/^127\.\d+\.\d+\.\d+$/.test(host)) return !authority || authority.split(':', 1)[0] === host;
  return host === 'localhost' || host === '[::1]' || /^\[::ffff:7f[\da-f]{2}:[\da-f]{1,4}\]$/.test(host);
}

/**
 * Removes blanks from both ends, after a look at the length. A regular expression with `+$` would
 * take quadratic time for a server's text that has many blanks in the middle.
 * @param {string | null | undefined} raw
 * @param {number} maxBytes
 * @param {boolean} [tabs] Whether tabs are blanks too, as around an HTTP header value.
 */
function trimmed(raw, maxBytes, tabs = false) {
  const value = String(raw ?? '');
  if (value.length > maxBytes) throw httpStatusError(HttpStatus.InvalidArg, 'the URL is too long');
  /** @param {number} at */
  const isBlank = (at) => value.charCodeAt(at) === 0x20 || (tabs && value.charCodeAt(at) === 0x09);
  let start = 0;
  let end = value.length;
  while (start < end && isBlank(start)) start++;
  while (end > start && isBlank(end - 1)) end--;
  return value.slice(start, end);
}

/**
 * Fetch's URL parser repairs malformed HTTP authorities and stray backslashes. Reject these
 * before resolving a Location so the browser and the Rust engine agree on the origin.
 * @param {string} raw
 * @param {number} maxBytes
 * @param {SchemePolicy} [policy]
 * @param {string | null} [base]
 */
export function checkedUrl(raw, maxBytes, policy = 'HttpAndHttps', base = null) {
  const value = trimmed(raw, maxBytes);
  if (!value || /[\x00-\x20\x7f\\]/.test(value) || new TextEncoder().encode(value).length > maxBytes) {
    throw httpStatusError(HttpStatus.InvalidArg, 'invalid HTTP URL or length');
  }
  const scheme = /^([^/?#:]*):/.exec(value)?.[1];
  if (scheme !== undefined && !/^https?:\/\//i.test(value)) {
    throw httpStatusError(HttpStatus.PermissionDenied, 'blocked URL scheme');
  }
  const authority = /^(?:https?:)?\/\/([^/?#]*)/i.exec(value)?.[1];
  if (authority !== undefined && (!authority || /[@%]|:$/.test(authority))) {
    throw httpStatusError(HttpStatus.InvalidArg, 'invalid HTTP authority');
  }
  let parsed;
  try {
    parsed = base != null ? new URL(value, base) : new URL(value);
  } catch {
    throw httpStatusError(HttpStatus.InvalidArg, 'malformed HTTP URL');
  }
  if (parsed.protocol !== 'https:' && !(parsed.protocol === 'http:' &&
      (policy === 'HttpAndHttps' || (policy === 'HttpsOrLoopbackHttp' && loopback(parsed.hostname, authority))))) {
    throw httpStatusError(HttpStatus.PermissionDenied, 'blocked HTTP scheme or host');
  }
  if (parsed.port === '0' || parsed.username || parsed.password || parsed.href.length > maxBytes) {
    throw httpStatusError(HttpStatus.InvalidArg, 'invalid HTTP port, userinfo or length');
  }
  parsed.hash = '';
  return parsed;
}

// Fetch §2.2.2. Headers exposes ByteString values, so each code unit is one byte.
const CORS_UNSAFE_BYTE = /[\x00-\x08\x0a-\x1f"():<>?@[\]\\{}\x7f]/;
const SAFE_LANGUAGE = /^[0-9A-Za-z *,.;=-]*$/;
const SAFE_MEDIA_TYPE = /^(?:application\/x-www-form-urlencoded|multipart\/form-data|text\/plain)[\t ]*(?:;|$)/i;

/**
 * Check the combined value that Fetch would otherwise silently omit in no-cors mode.
 * @param {string} value
 * @param {string} name Lowercase header name.
 */
export function checkNoCorsHeader(value, name) {
  if (value.length <= 128) {
    switch (name) {
      case 'accept-language':
      case 'content-language':
        if (SAFE_LANGUAGE.test(value)) return;
        break;
      case 'accept':
        if (!CORS_UNSAFE_BYTE.test(value)) return;
        break;
      case 'content-type':
        if (!CORS_UNSAFE_BYTE.test(value) && SAFE_MEDIA_TYPE.test(value)) return;
    }
  }
  throw httpStatusError(HttpStatus.InvalidArg, 'no-cors cannot send the supplied ' + name + ' header');
}

/**
 * Sets the modes in which Fetch sends `init`, and refuses what it would not send: it reports that
 * like a network error, and a beacon not at all.
 *
 * Browsers hide every hop in manual mode, even one within the origin (Fetch Standard §4.4), so
 * they can only follow redirects on their own. They may as long as no rule depends on the hops.
 * @param {RequestInit} init
 * @param {RedirectRules} rules
 */
export function setFetchModes(init, { schemePolicy, followRedirects, countsHops, streamingUpload }) {
  const isUnrestricted = schemePolicy === 'HttpAndHttps';
  const browserFollows = isUnrestricted && followRedirects && !countsHops;
  if (init.mode === 'no-cors') {
    if (!isUnrestricted) {
      throw httpStatusError(HttpStatus.PermissionDenied, 'no-cors hides redirects from the scheme policy');
    }
    if (!browserFollows) {
      throw httpStatusError(HttpStatus.Unsupported, 'no-cors requests cannot limit or refuse redirects');
    }
    if (!NO_CORS_METHODS.has(init.method ?? 'GET')) {
      throw httpStatusError(HttpStatus.InvalidArg, 'no-cors requests are limited to GET, HEAD and POST');
    }
    if (streamingUpload) {
      throw httpStatusError(HttpStatus.InvalidArg, 'no-cors does not allow streaming request bodies');
    }
    if (init.cache === 'only-if-cached') {
      throw httpStatusError(HttpStatus.InvalidArg, 'only-if-cached requires same-origin mode');
    }
    const headers = init.headers instanceof Headers ? init.headers : new Headers(init.headers);
    headers.forEach(checkNoCorsHeader);
  }
  // Fetch looks into the cache alone in no other mode.
  if (init.cache === 'only-if-cached') init.mode = 'same-origin';
  init.redirect = browserFollows ? 'follow' : 'manual';
}

const NO_CORS_METHODS = new Set(['GET', 'HEAD', 'POST']);
const REDIRECT = new Set([301, 302, 303, 307, 308]);

/**
 * What a redirect means whose target the browser hides.
 * @param {FetchPlan} plan
 * @param {number} hop
 */
function hiddenRedirect({ schemePolicy, countsHops, maxRedirects }, hop) {
  if (schemePolicy !== 'HttpAndHttps') {
    return httpStatusError(HttpStatus.PermissionDenied, 'the browser hides the redirect from the scheme policy');
  }
  if (!countsHops) return httpStatusError(HttpStatus.IoError, 'Fetch hid the redirect target');
  return hop >= maxRedirects
    ? httpStatusError(HttpStatus.IoError, 'HTTP redirect limit exceeded')
    : httpStatusError(HttpStatus.Unsupported, 'browsers hide redirects, so they cannot keep to a limit of your own');
}

/**
 * Sends the request in the modes that `setFetchModes` chose. Hops that the runtime shows, as Node
 * does in manual mode, are checked and followed here one at a time.
 * @param {FetchPlan} plan
 * @param {typeof globalThis.fetch} fetchImpl
 * @param {() => void} [onRedirect]
 */
export async function fetchWithRedirects(plan, fetchImpl, onRedirect) {
  const { schemePolicy, maxUrlBytes, maxRedirects, followRedirects } = plan;
  const hidden = schemePolicy === 'HttpAndHttps' ? HttpStatus.IoError : HttpStatus.PermissionDenied;
  let { targetUrl, init, bodyView } = plan;
  const browserFollows = init.redirect === 'follow';
  for (let hop = 0; ; hop++) {
    init.signal?.throwIfAborted();
    if (bodyView) init.body = bodyView();
    let res;
    try {
      res = await fetchImpl(targetUrl, init);
    } catch (error) {
      const isMiss = init.cache === 'only-if-cached' && !init.signal?.aborted;
      throw isMiss ? httpStatusError(HttpStatus.Unsupported, 'the response is not in the cache') : error;
    }
    let deliver = false;
    try {
      init.signal?.throwIfAborted();
      if (res.url && res.url !== targetUrl) {
        const { href } = checkedUrl(res.url, maxUrlBytes, schemePolicy, null);
        // A custom Fetch implementation or a service worker may ignore manual mode. A safe
        // final URL alone cannot establish what schemes, origins or hop count led to it.
        if (href !== targetUrl && !browserFollows) throw httpStatusError(hidden, 'unexpected final URL');
        targetUrl = href;
      }
      if (res.redirected && !browserFollows) throw httpStatusError(hidden, 'unobservable redirect chain');
      if (res.type === 'opaqueredirect') {
        if (followRedirects || schemePolicy !== 'HttpAndHttps') throw hiddenRedirect(plan, hop);
        // Manual, unrestricted only: the browser's status-zero redirect has no exposed headers
        // or body. Preserve the HTTP API's 302 marker. The actual 3xx status is unknowable.
        return { res: new Response(null, { status: 302 }), finalUrl: targetUrl };
      }
      // Only a cross-origin no-cors response is opaque.
      if (res.type === 'opaque' && init.mode === 'no-cors') return { res, finalUrl: targetUrl };
      if (res.type === 'opaque' || !res.status) throw httpStatusError(hidden, 'Fetch hid the response');
      if (!followRedirects || !REDIRECT.has(res.status)) {
        deliver = true;
        return { res, finalUrl: targetUrl };
      }
      if (hop >= maxRedirects) throw httpStatusError(HttpStatus.IoError, 'HTTP redirect limit exceeded');
      const location = trimmed(res.headers.get('location'), maxUrlBytes, true);
      if (!location || /,[\t ]/.test(location)) {
        throw httpStatusError(HttpStatus.Codec, 'missing, empty or multiple redirect Locations');
      }
      const next = checkedUrl(location, maxUrlBytes, schemePolicy, targetUrl);
      const crossOrigin = next.origin !== new URL(targetUrl).origin;
      const method = (init.method ?? 'GET').toUpperCase();
      const rewrite = res.status === 303 ||
        ((res.status === 301 || res.status === 302) && method === 'POST');
      if (!rewrite && plan.streamingUpload && init.body) {
        throw httpStatusError(HttpStatus.InvalidArg, 'cannot replay a streaming request body');
      }
      if (crossOrigin || rewrite) {
        const headers = new Headers(init.headers);
        init = { ...init, headers };
        if (crossOrigin) {
          for (const name of plan.originBoundHeaders) headers.delete(name);
          init.credentials = 'omit';
        }
        if (rewrite) {
          if (method !== 'HEAD') init.method = 'GET';
          delete init.body;
          delete init.duplex;
          bodyView = undefined;
          for (const name of plan.bodyBoundHeaders) headers.delete(name);
        }
      }
      targetUrl = next.href;
      onRedirect?.();
    } finally {
      if (!deliver) cancelQuiet(res.body);
    }
  }
}

/**
 * Collect borrowed chunks without concatenation. Both WASM clients write the chunks straight
 * into their final destination. Only callers requesting a contiguous JS response join them.
 * @param {FetchPlan & { timeoutMs: number, readTimeoutMs: number, maxResponseBytes: number }} plan
 * @param {typeof globalThis.fetch} fetchImpl
 * @param {AbortController} ac
 */
export async function fetchBuffered(plan, fetchImpl, ac) {
  if (typeof fetchImpl !== 'function') throw httpStatusError(HttpStatus.Unsupported, 'fetch unavailable');
  if (plan.streamingUpload) throw httpStatusError(HttpStatus.InvalidArg, 'push uploads require openStream');
  const { maxResponseBytes: cap } = plan;
  const expire = () => ac.abort('timeout');
  const timer = startTimer(expire, plan.timeoutMs);
  const idle = idleTimer(expire, plan.readTimeoutMs);
  idle.reset();
  try {
    const { res, finalUrl } = await fetchWithRedirects(plan, fetchImpl, idle.reset);
    /** @type {Uint8Array[]} */
    const chunks = [];
    let total = 0;
    if ((plan.init.method ?? 'GET').toUpperCase() === 'HEAD' || res.status === 204 || res.status === 304) {
      cancelQuiet(res.body);
    } else {
      if (Number(res.headers.get('content-length')) > cap) {
        cancelQuiet(res.body);
        throw httpStatusError(HttpStatus.IoError, 'response Content-Length exceeded cap');
      }
      if (res.body?.getReader) {
        const reader = res.body.getReader();
        // An adapter may return a synthetic stream that is independent of the Fetch signal.
        // Cancel the reader itself to release a pending read, including after a redirect.
        let finished = false;
        const abortRead = () => {
          finished = true;
          cancelQuiet(reader);
        };
        ac.signal.addEventListener('abort', abortRead, { once: true });
        try {
          ac.signal.throwIfAborted();
          for (;;) {
            idle.reset();
            const { done, value } = await reader.read();
            ac.signal.throwIfAborted();
            if (done) { finished = true; break; }
            if (!value?.byteLength) continue;
            total += value.byteLength;
            if (total > cap) throw httpStatusError(HttpStatus.IoError, 'response body exceeded cap');
            chunks.push(value);
          }
        } finally {
          ac.signal.removeEventListener('abort', abortRead);
          if (!finished) cancelQuiet(reader);
          reader.releaseLock?.();
        }
      } else {
        const bytes = await res.arrayBuffer();
        total = bytes.byteLength;
        if (total > cap) throw httpStatusError(HttpStatus.IoError, 'response body exceeded cap');
        if (total > 0) chunks.push(new Uint8Array(bytes));
      }
    }
    ac.signal.throwIfAborted();
    return { res, finalUrl, chunks, total };
  } catch (error) {
    if (ac.signal.reason === 'timeout') throw httpStatusError(HttpStatus.IoError, 'browser fetch timed out');
    if (ac.signal.aborted) throw httpStatusError(HttpStatus.Cancelled, 'browser fetch cancelled');
    if (isHttpStatusError(error)) throw error;
    const message = error instanceof Error ? error.message : String(error);
    throw Object.assign(httpStatusError(HttpStatus.IoError, message), { cause: error });
  } finally {
    idle.stop();
    if (timer !== null) clearTimeout(timer);
  }
}

/**
 * wasm-bindgen adapter. The Rust callback keeps the outgoing allocation alive through all hops.
 * @param {string} method
 * @param {string} url
 * @param {string[]} headerNames
 * @param {string[]} headerValues
 * @param {WebAssembly.Memory} memory
 * @param {number} ptr
 * @param {number} len
 * @param {number} timeoutMs
 * @param {number} readTimeoutMs
 * @param {number} maxResponseBytes
 * @param {number} maxUrlBytes
 * @param {readonly string[]} originBoundHeaders
 * @param {readonly string[]} bodyBoundHeaders
 * @param {SchemePolicy} schemePolicy
 * @param {number} maxRedirects
 * @param {boolean} followRedirects
 * @param {boolean} countsHops
 * @param {RequestCredentials | ''} credentials
 * @param {RequestMode | ''} mode
 * @param {RequestCache | ''} cache
 * @param {ReferrerPolicy} referrerPolicy
 * @param {string} integrity
 * @param {RequestPriority | ''} priority
 * @param {boolean} keepalive
 * @param {(ok: boolean, value: unknown) => void} onDone
 */
export function nvHttpBrowserFetch(method, url, headerNames, headerValues, memory, ptr, len,
  timeoutMs, readTimeoutMs, maxResponseBytes, maxUrlBytes, originBoundHeaders, bodyBoundHeaders,
  schemePolicy, maxRedirects, followRedirects, countsHops,
  credentials, mode, cache, referrerPolicy, integrity, priority, keepalive, onDone) {
  const ac = new AbortController();
  const headers = new Headers();
  /** @type {RequestInit} */
  const init = { method: method.toUpperCase(), headers, signal: ac.signal, keepalive };
  if (credentials) init.credentials = credentials;
  if (mode) init.mode = mode;
  if (cache) init.cache = cache;
  if (referrerPolicy) init.referrerPolicy = referrerPolicy;
  if (integrity) init.integrity = integrity;
  if (priority) init.priority = priority;
  /** @type {FetchPlan & { timeoutMs: number, readTimeoutMs: number, maxResponseBytes: number }} */
  const plan = { targetUrl: '', init, timeoutMs, readTimeoutMs, maxResponseBytes, maxUrlBytes,
    originBoundHeaders, bodyBoundHeaders, schemePolicy, followRedirects, maxRedirects, countsHops };
  try {
    plan.targetUrl = checkedUrl(url, maxUrlBytes, schemePolicy, null).href;
    headerNames.forEach((name, i) => headers.append(name, headerValues[i] ?? ''));
    setFetchModes(init, plan);
  } catch (error) {
    onDone(false, isHttpStatusError(error) ? error : { code: HttpStatus.InvalidArg });
    return () => {};
  }
  if (len && init.method !== 'GET' && init.method !== 'HEAD') {
    plan.bodyView = () => {
      const view = new Uint8Array(memory.buffer, ptr >>> 0, len >>> 0);
      return view.buffer instanceof ArrayBuffer
        ? /** @type {Uint8Array<ArrayBuffer>} */ (view)
        : view.slice();
    };
  }
  fetchBuffered(plan, globalThis.fetch, ac).then(({ res, chunks, total, finalUrl }) => {
    /** @type {string[]} */
    const names = [];
    /** @type {string[]} */
    const values = [];
    res.headers.forEach((value, name) => { names.push(name); values.push(value); });
    onDone(true, [res.status, names, values, chunks, total, finalUrl]);
  }, (error) => onDone(false, error));
  return () => ac.abort('cancelled');
}
