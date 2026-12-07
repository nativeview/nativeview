/**
 * Stateless read-only Cloudflare Worker Edge CDN in front of Cloudflare R2.
 * Serves S3-compatible GET/HEAD/ListObjectsV2(V1) reads for kache Cargo caches
 * and direct `/sdk/<path>` downloads with zero client credentials and full Edge caching.
 */

import {
  LISTING_CACHE_CONTROL,
  MAX_CACHEABLE_BYTES,
  buildCanonicalCacheKey,
  classifyObjectCacheControl,
} from "./policy.mjs";
import {
  formatEtag,
  renderListObjectsV1Xml,
  renderListObjectsV2Xml,
  renderS3ErrorXml,
} from "./s3_xml.mjs";

const ALLOWED_METHODS = new Set(["GET", "HEAD", "OPTIONS"]);
const DEFAULT_MAX_KEYS = 1000;
const MIN_MAX_KEYS = 1;
const MAX_MAX_KEYS = 1000;
const TEXT_ENCODER = new TextEncoder();

/**
 * Extracts the raw pathname from a URL string before WHATWG `new URL()` collapses dot segments.
 * @param {string} rawUrl
 * @returns {string}
 */
function extractRawPathname(rawUrl) {
  const schemeEnd = rawUrl.indexOf("://");
  const afterScheme = schemeEnd === -1 ? 0 : schemeEnd + 3;
  const pathStart = rawUrl.indexOf("/", afterScheme);
  if (pathStart === -1) {
    return "/";
  }
  const queryIdx = rawUrl.indexOf("?", pathStart);
  const hashIdx = rawUrl.indexOf("#", pathStart);
  let pathEnd = rawUrl.length;
  if (queryIdx !== -1 && queryIdx < pathEnd) pathEnd = queryIdx;
  if (hashIdx !== -1 && hashIdx < pathEnd) pathEnd = hashIdx;
  return rawUrl.slice(pathStart, pathEnd);
}

/**
 * Applies permissive read-only CORS headers suitable for browser SDK/asset fetches and S3 clients.
 * @param {Headers} headers
 */
function applyCorsHeaders(headers) {
  headers.set("Access-Control-Allow-Origin", "*");
  headers.set("Access-Control-Allow-Methods", "GET, HEAD, OPTIONS");
  headers.set(
    "Access-Control-Allow-Headers",
    "Authorization, Content-Type, Range, If-None-Match, If-Modified-Since, X-Amz-Date, X-Amz-Content-Sha256, X-Amz-Security-Token",
  );
  headers.set(
    "Access-Control-Expose-Headers",
    "ETag, Content-Length, Content-Range, Last-Modified, X-Cache",
  );
}

/**
 * Builds an S3 XML error response with `Cache-Control: no-store`.
 * @param {number} status
 * @param {string} code
 * @param {string} message
 * @param {string} resource
 * @param {boolean} isHead
 * @returns {Response}
 */
function s3ErrorResponse(status, code, message, resource, isHead = false) {
  const xml = renderS3ErrorXml(code, message, resource);
  const headers = new Headers({
    "Content-Type": "application/xml; charset=utf-8",
    "Content-Length": String(TEXT_ENCODER.encode(xml).byteLength),
    "Cache-Control": "no-store",
  });
  applyCorsHeaders(headers);
  return new Response(isHead ? null : xml, { status, headers });
}

/**
 * Validates and decodes an HTTP request pathname into safe path segments.
 * Rejects malformed encoding, NUL bytes, backslashes, and `.` / `..` traversal segments.
 * @param {string} rawPathname
 * @returns {{ ok: true, segments: string[] } | { ok: false, reason: string }}
 */
function decodeSafePathSegments(rawPathname) {
  if (/[\0\\]|%00|%5c/i.test(rawPathname)) {
    return { ok: false, reason: "Path contains forbidden characters." };
  }
  const rawParts = rawPathname.split("/");
  /** @type {string[]} */
  const segments = [];
  for (let i = 0; i < rawParts.length; i += 1) {
    const rawPart = rawParts[i];
    if (rawPart === "") {
      continue;
    }
    let decoded;
    try {
      decoded = decodeURIComponent(rawPart);
    } catch {
      return { ok: false, reason: "Malformed percent-encoding in request path." };
    }
    if (
      decoded.includes("\0") ||
      decoded.includes("\\") ||
      decoded.includes("/") ||
      decoded === "." ||
      decoded === ".."
    ) {
      return { ok: false, reason: "Path traversal or forbidden segment is not allowed." };
    }
    segments.push(decoded);
  }
  return { ok: true, segments };
}

/**
 * Evaluates RFC 9110 weak ETag matching for `If-None-Match`.
 * @param {string | null} ifNoneMatch
 * @param {string} etag
 * @returns {boolean}
 */
function matchesIfNoneMatch(ifNoneMatch, etag) {
  if (!ifNoneMatch || !etag) {
    return false;
  }
  const trimmed = ifNoneMatch.trim();
  if (trimmed === "*") {
    return true;
  }
  const normalize = (tag) => tag.trim().replace(/^W\//i, "");
  const target = normalize(etag);
  for (const part of trimmed.split(",")) {
    if (normalize(part) === target) {
      return true;
    }
  }
  return false;
}

/**
 * Resolves the route into either a bucket listing, bucket head, or object read.
 * @param {URL} url
 * @param {string[]} segments
 * @param {string} bucketName
 * @param {boolean} allowVirtualHost
 * @returns {{ ok: true, kind: "list" | "object", bucket: string, key: string } | { ok: false, status: number, code: string, message: string }}
 */
function resolveRoute(url, segments, bucketName, allowVirtualHost) {
  const host = url.hostname.toLowerCase();
  const virtualPrefix = `${bucketName.toLowerCase()}.`;
  if (allowVirtualHost && host.startsWith(virtualPrefix)) {
    if (segments.length === 0) {
      return { ok: true, kind: "list", bucket: bucketName, key: "" };
    }
    return { ok: true, kind: "object", bucket: bucketName, key: segments.join("/") };
  }

  if (segments.length === 0) {
    return {
      ok: false,
      status: 404,
      code: "NoSuchBucket",
      message: "The specified bucket does not exist.",
    };
  }

  const first = segments[0];

  // Direct `/sdk/<rest>` route for `NV_SDK_CDN_URL=https://cache.<domain>/sdk`.
  if (first === "sdk" && bucketName !== "sdk") {
    if (segments.length < 2) {
      return {
        ok: false,
        status: 404,
        code: "NoSuchKey",
        message: "The specified key does not exist.",
      };
    }
    return { ok: true, kind: "object", bucket: bucketName, key: segments.join("/") };
  }

  if (first !== bucketName) {
    return {
      ok: false,
      status: 404,
      code: "NoSuchBucket",
      message: "The specified bucket does not exist.",
    };
  }

  if (segments.length === 1) {
    return { ok: true, kind: "list", bucket: bucketName, key: "" };
  }

  return { ok: true, kind: "object", bucket: bucketName, key: segments.slice(1).join("/") };
}

/**
 * Parses and clamps `max-keys` to `1..=1000`.
 * @param {string | null} raw
 * @returns {{ ok: true, value: number } | { ok: false, message: string }}
 */
function parseMaxKeys(raw) {
  if (raw === null || raw === "") {
    return { ok: true, value: DEFAULT_MAX_KEYS };
  }
  if (!/^\d+$/.test(raw)) {
    return { ok: false, message: "Argument max-keys must be an integer." };
  }
  const parsed = Number.parseInt(raw, 10);
  if (!Number.isFinite(parsed) || parsed < 0) {
    return { ok: false, message: "Argument max-keys must be non-negative." };
  }
  return { ok: true, value: Math.min(MAX_MAX_KEYS, Math.max(MIN_MAX_KEYS, parsed)) };
}

/**
 * Resolves R2 range metadata against object size to compute HTTP `Content-Range` and byte length.
 * @param {any} range
 * @param {number} totalSize
 * @returns {{ start: number, end: number, length: number } | null}
 */
function resolveByteRange(range, totalSize) {
  if (!range || !Number.isFinite(totalSize) || totalSize <= 0) {
    return null;
  }
  let start = 0;
  let end = totalSize - 1;
  if (typeof range.suffix === "number") {
    const suffix = Math.max(0, Math.trunc(range.suffix));
    if (suffix === 0) return null;
    start = Math.max(0, totalSize - suffix);
    end = totalSize - 1;
  } else {
    start = typeof range.offset === "number" ? Math.trunc(range.offset) : 0;
    if (start < 0 || start >= totalSize) {
      return null;
    }
    if (typeof range.length === "number") {
      const length = Math.trunc(range.length);
      if (length <= 0) return null;
      end = Math.min(totalSize - 1, start + length - 1);
    } else {
      end = totalSize - 1;
    }
  }
  if (start > end) {
    return null;
  }
  return { start, end, length: end - start + 1 };
}

/**
 * Builds canonical S3 object response headers.
 * @param {any} obj
 * @param {string} key
 * @param {string} xCache
 * @param {{ start: number, end: number, length: number } | null} [byteRange]
 * @returns {Headers}
 */
function buildObjectHeaders(obj, key, xCache, byteRange = null) {
  const headers = new Headers();
  const etag = formatEtag(obj.httpEtag ?? obj.etag);
  headers.set("ETag", etag);
  headers.set("Content-Type", obj.httpMetadata?.contentType || "application/octet-stream");
  if (obj.httpMetadata?.contentEncoding) {
    headers.set("Content-Encoding", obj.httpMetadata.contentEncoding);
  }
  if (obj.httpMetadata?.contentDisposition) {
    headers.set("Content-Disposition", obj.httpMetadata.contentDisposition);
  }
  headers.set("Accept-Ranges", "bytes");
  headers.set("Cache-Control", classifyObjectCacheControl(key));
  headers.set("X-Cache", xCache);

  const uploaded = obj.uploaded ? new Date(obj.uploaded) : new Date(0);
  if (!Number.isNaN(uploaded.getTime())) {
    headers.set("Last-Modified", uploaded.toUTCString());
  }

  if (byteRange) {
    headers.set("Content-Length", String(byteRange.length));
    headers.set("Content-Range", `bytes ${byteRange.start}-${byteRange.end}/${obj.size}`);
  } else if (typeof obj.size === "number" && Number.isFinite(obj.size)) {
    headers.set("Content-Length", String(Math.max(0, Math.trunc(obj.size))));
  }

  applyCorsHeaders(headers);
  return headers;
}

/**
 * Builds a `304 Not Modified` response preserving cache validators and CORS headers.
 * @param {Headers} sourceHeaders
 * @param {string} xCache
 * @returns {Response}
 */
function buildNotModifiedResponse(sourceHeaders, xCache) {
  const headers = new Headers();
  for (const name of ["ETag", "Cache-Control", "Last-Modified"]) {
    const val = sourceHeaders.get(name);
    if (val) headers.set(name, val);
  }
  headers.set("X-Cache", xCache);
  applyCorsHeaders(headers);
  return new Response(null, { status: 304, headers });
}

/**
 * Schedules a non-blocking Edge cache put through `ctx.waitUntil` when available.
 * @param {any} edgeCache
 * @param {any} ctx
 * @param {Request} cacheKey
 * @param {Response} response
 */
async function storeInEdgeCache(edgeCache, ctx, cacheKey, response) {
  if (!edgeCache || typeof edgeCache.put !== "function") {
    return;
  }
  const putPromise = Promise.resolve(edgeCache.put(cacheKey, response)).catch(() => {});
  if (ctx && typeof ctx.waitUntil === "function") {
    ctx.waitUntil(putPromise);
  } else {
    await putPromise;
  }
}

/**
 * Handles S3 `ListObjectsV2` / `ListObjectsV1` (and `HEAD /<bucket>`) requests.
 * @param {Request} request
 * @param {URL} url
 * @param {string} bucketName
 * @param {any} env
 * @param {any} ctx
 * @param {any} edgeCache
 * @returns {Promise<Response>}
 */
async function handleListBucket(request, url, bucketName, env, ctx, edgeCache) {
  const isHead = request.method === "HEAD";
  if (isHead) {
    const headers = new Headers({
      "Cache-Control": LISTING_CACHE_CONTROL,
      "X-Cache": "MISS",
    });
    applyCorsHeaders(headers);
    return new Response(null, { status: 200, headers });
  }

  const sp = url.searchParams;
  const maxKeysResult = parseMaxKeys(sp.get("max-keys"));
  if (!maxKeysResult.ok) {
    return s3ErrorResponse(400, "InvalidArgument", maxKeysResult.message, url.pathname, false);
  }

  const encodingType = sp.get("encoding-type") ?? "";
  if (encodingType && encodingType !== "url") {
    return s3ErrorResponse(
      400,
      "InvalidArgument",
      "Invalid Encoding Method specified in Request.",
      url.pathname,
      false,
    );
  }

  const listType = sp.get("list-type");
  const isV2 = listType === "2";
  const prefix = sp.get("prefix") ?? "";
  const delimiter = sp.get("delimiter") ?? "";
  const continuationToken = isV2 ? (sp.get("continuation-token") ?? "") : "";
  const marker = isV2 ? "" : (sp.get("marker") ?? "");
  const startAfter = isV2 ? (sp.get("start-after") ?? "") : "";
  const cursor = continuationToken || marker;
  const limit = maxKeysResult.value;

  const cacheKey = buildCanonicalCacheKey(url, {
    kind: "list",
    bucket: bucketName,
    version: isV2 ? 2 : 1,
    prefix,
    cursor,
    limit,
    delimiter,
    startAfter,
    encodingType,
  });

  if (edgeCache && typeof edgeCache.match === "function") {
    const cached = await edgeCache.match(cacheKey);
    if (cached) {
      const headers = new Headers(cached.headers);
      headers.set("X-Cache", "HIT");
      applyCorsHeaders(headers);
      return new Response(cached.body, { status: cached.status, headers });
    }
  }

  /** @type {Record<string, unknown>} */
  const r2ListOptions = { limit };
  if (prefix) r2ListOptions.prefix = prefix;
  if (cursor) r2ListOptions.cursor = cursor;
  if (delimiter) r2ListOptions.delimiter = delimiter;
  if (startAfter && !cursor) r2ListOptions.startAfter = startAfter;

  const listed = await env.BUCKET.list(r2ListOptions);
  const contents = Array.isArray(listed.objects) ? listed.objects : [];
  const commonPrefixes = Array.isArray(listed.delimitedPrefixes) ? listed.delimitedPrefixes : [];
  const isTruncated = Boolean(listed.truncated);
  const nextCursor = listed.cursor ? String(listed.cursor) : undefined;

  const xml = isV2
    ? renderListObjectsV2Xml({
        name: bucketName,
        prefix,
        maxKeys: limit,
        isTruncated,
        continuationToken: continuationToken || undefined,
        nextContinuationToken: isTruncated ? nextCursor : undefined,
        startAfter: startAfter || undefined,
        delimiter: delimiter || undefined,
        encodingType: encodingType || undefined,
        contents,
        commonPrefixes,
      })
    : renderListObjectsV1Xml({
        name: bucketName,
        prefix,
        marker,
        nextMarker: isTruncated ? nextCursor : undefined,
        maxKeys: limit,
        isTruncated,
        delimiter: delimiter || undefined,
        encodingType: encodingType || undefined,
        contents,
        commonPrefixes,
      });

  const xmlBytes = TEXT_ENCODER.encode(xml);
  const headers = new Headers({
    "Content-Type": "application/xml; charset=utf-8",
    "Content-Length": String(xmlBytes.byteLength),
    "Cache-Control": LISTING_CACHE_CONTROL,
    "X-Cache": "MISS",
  });
  applyCorsHeaders(headers);

  const response = new Response(xmlBytes, { status: 200, headers });
  await storeInEdgeCache(edgeCache, ctx, cacheKey, response.clone());
  return response;
}

/**
 * Handles object `GET` and `HEAD` requests with Edge caching, `If-None-Match`, and `Range`.
 * @param {Request} request
 * @param {URL} url
 * @param {string} bucketName
 * @param {string} key
 * @param {any} env
 * @param {any} ctx
 * @param {any} edgeCache
 * @returns {Promise<Response>}
 */
async function handleObjectRead(request, url, bucketName, key, env, ctx, edgeCache) {
  const isHead = request.method === "HEAD";
  const rangeHeader = request.headers.get("Range");
  const ifNoneMatch = request.headers.get("If-None-Match");
  const hasRange = Boolean(rangeHeader && !isHead);
  const cacheKey = buildCanonicalCacheKey(url, { kind: "object", bucket: bucketName, key });

  if (!hasRange && edgeCache && typeof edgeCache.match === "function") {
    const cached = await edgeCache.match(cacheKey);
    if (cached) {
      const cachedEtag = cached.headers.get("ETag") ?? "";
      if (matchesIfNoneMatch(ifNoneMatch, cachedEtag)) {
        await cached.body?.cancel?.();
        return buildNotModifiedResponse(cached.headers, "HIT");
      }
      const headers = new Headers(cached.headers);
      headers.set("X-Cache", "HIT");
      applyCorsHeaders(headers);
      if (isHead) {
        await cached.body?.cancel?.();
        return new Response(null, { status: cached.status, headers });
      }
      return new Response(cached.body, { status: cached.status, headers });
    }
  }

  if (isHead) {
    const obj = await env.BUCKET.head(key);
    if (!obj) {
      return s3ErrorResponse(404, "NoSuchKey", "The specified key does not exist.", url.pathname, true);
    }
    const headers = buildObjectHeaders(obj, key, "MISS");
    if (matchesIfNoneMatch(ifNoneMatch, headers.get("ETag") ?? "")) {
      return buildNotModifiedResponse(headers, "MISS");
    }
    return new Response(null, { status: 200, headers });
  }

  if (hasRange) {
    const obj = await env.BUCKET.get(key, { range: request.headers });
    if (!obj) {
      return s3ErrorResponse(404, "NoSuchKey", "The specified key does not exist.", url.pathname, false);
    }
    const byteRange = resolveByteRange(obj.range, obj.size);
    if (!byteRange) {
      await obj.body?.cancel?.();
      const headers = new Headers({
        "Content-Type": "application/xml; charset=utf-8",
        "Content-Range": `bytes */${obj.size}`,
        "Cache-Control": "no-store",
      });
      applyCorsHeaders(headers);
      return new Response(
        renderS3ErrorXml("InvalidRange", "The requested range is not satisfiable.", url.pathname),
        { status: 416, headers },
      );
    }
    const headers = buildObjectHeaders(obj, key, "MISS", byteRange);
    return new Response(obj.body, { status: 206, headers });
  }

  const obj = await env.BUCKET.get(key);
  if (!obj) {
    return s3ErrorResponse(404, "NoSuchKey", "The specified key does not exist.", url.pathname, false);
  }

  const headers = buildObjectHeaders(obj, key, "MISS");
  if (matchesIfNoneMatch(ifNoneMatch, headers.get("ETag") ?? "")) {
    await obj.body?.cancel?.();
    return buildNotModifiedResponse(headers, "MISS");
  }

  const response = new Response(obj.body, { status: 200, headers });
  if (typeof obj.size === "number" && obj.size <= MAX_CACHEABLE_BYTES) {
    await storeInEdgeCache(edgeCache, ctx, cacheKey, response.clone());
  }
  return response;
}

/**
 * Main stateless request handler. Injectable `edgeCache` enables deterministic unit tests in Node.
 * @param {Request} request
 * @param {{ BUCKET: any, BUCKET_NAME: string, ALLOW_VIRTUAL_HOST?: string }} env
 * @param {{ waitUntil?: (promise: Promise<unknown>) => void }} [ctx]
 * @param {{ match: (req: Request) => Promise<Response | undefined>, put: (req: Request, res: Response) => Promise<void> } | null} [edgeCache]
 * @returns {Promise<Response>}
 */
export async function handleRequest(request, env, ctx = {}, edgeCache = undefined) {
  const url = new URL(request.url);
  const method = request.method.toUpperCase();

  // 1. Method guard (first check): strictly read-only.
  if (method === "OPTIONS") {
    const headers = new Headers({
      "Access-Control-Max-Age": "86400",
    });
    applyCorsHeaders(headers);
    return new Response(null, { status: 204, headers });
  }
  if (!ALLOWED_METHODS.has(method)) {
    return s3ErrorResponse(
      403,
      "AccessDenied",
      "This cache endpoint is read-only.",
      url.pathname,
      false,
    );
  }

  const isHead = method === "HEAD";

  // 2. Configuration check (never hardcode personal bucket names).
  const bucketName = typeof env?.BUCKET_NAME === "string" ? env.BUCKET_NAME.trim() : "";
  if (!bucketName || !env?.BUCKET) {
    return s3ErrorResponse(
      500,
      "InternalError",
      "Cache CDN worker is missing BUCKET or BUCKET_NAME binding.",
      url.pathname,
      isHead,
    );
  }

  // 3. Path traversal / forbidden character validation (check raw pathname before URL normalization).
  const rawPathname = extractRawPathname(request.url);
  const decoded = decodeSafePathSegments(rawPathname);
  if (!decoded.ok) {
    return s3ErrorResponse(400, "InvalidArgument", decoded.reason, url.pathname, isHead);
  }

  // 4. Route resolution.
  const allowVirtualHost = String(env.ALLOW_VIRTUAL_HOST ?? "").toLowerCase() === "true";
  const route = resolveRoute(url, decoded.segments, bucketName, allowVirtualHost);
  if (!route.ok) {
    return s3ErrorResponse(route.status, route.code, route.message, url.pathname, isHead);
  }

  const resolvedCache =
    edgeCache !== undefined
      ? edgeCache
      : typeof globalThis.caches !== "undefined" && globalThis.caches?.default
        ? globalThis.caches.default
        : null;

  if (route.kind === "list") {
    return handleListBucket(request, url, route.bucket, env, ctx, resolvedCache);
  }
  return handleObjectRead(request, url, route.bucket, route.key, env, ctx, resolvedCache);
}

export default {
  /**
   * Cloudflare Workers module entrypoint.
   * @param {Request} request
   * @param {{ BUCKET: any, BUCKET_NAME: string, ALLOW_VIRTUAL_HOST?: string }} env
   * @param {{ waitUntil?: (promise: Promise<unknown>) => void }} ctx
   * @returns {Promise<Response>}
   */
  fetch(request, env, ctx) {
    return handleRequest(request, env, ctx);
  },
};
