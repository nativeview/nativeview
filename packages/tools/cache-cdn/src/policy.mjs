/**
 * Cache-Control classification and canonical Edge cache-key builders.
 * Zero runtime dependencies; runs in Cloudflare Workers and Node 22+.
 */

/** Safely under Cloudflare Cache API's 512 MiB per-object limit. */
export const MAX_CACHEABLE_BYTES = 500 * 1024 * 1024;

export const IMMUTABLE_CACHE_CONTROL = "public, max-age=31536000, immutable";
export const MUTABLE_CACHE_CONTROL = "public, max-age=60, s-maxage=60";
export const LISTING_CACHE_CONTROL = "public, max-age=15, s-maxage=15";

const MUTABLE_DIR_RE = /(?:^|\/)(?:manifests|index)\//i;
const MUTABLE_EXT_RE = /\.(?:json|toml)$/i;
const MUTABLE_BASENAME_RE = /(?:^|\/)SHA256SUMS\.txt$/i;

const IMMUTABLE_DIR_RE = /(?:^|\/)(?:blobs|objects|artifacts|packs)\//i;
const IMMUTABLE_ARCHIVE_RE = /\.(?:tar\.gz|tgz|tar\.zst|zst|zip)$/i;
const CONTENT_HASH_RE = /(?:^|[\/._-])[0-9a-f]{32,}(?:$|[\/._-])/i;

/**
 * Classifies an R2 object key into its Edge/browser `Cache-Control` policy.
 * Mutable manifests/indexes/checksums take precedence over immutable directory prefixes.
 * @param {string} key
 * @returns {string}
 */
export function classifyObjectCacheControl(key) {
  const normalized = String(key ?? "");
  if (
    MUTABLE_BASENAME_RE.test(normalized) ||
    MUTABLE_EXT_RE.test(normalized) ||
    MUTABLE_DIR_RE.test(normalized)
  ) {
    return MUTABLE_CACHE_CONTROL;
  }
  if (
    IMMUTABLE_DIR_RE.test(normalized) ||
    IMMUTABLE_ARCHIVE_RE.test(normalized) ||
    CONTENT_HASH_RE.test(normalized)
  ) {
    return IMMUTABLE_CACHE_CONTROL;
  }
  return MUTABLE_CACHE_CONTROL;
}

/**
 * Encodes an R2 key into canonical URL path segments.
 * @param {string} key
 * @returns {string}
 */
function encodePathKey(key) {
  return key
    .split("/")
    .map((segment) => encodeURIComponent(segment))
    .join("/");
}

/**
 * Builds a clean synthetic GET `Request` cache key that strips all `Authorization`,
 * `X-Amz-*`, cookie, and client-specific headers/query params so Cloudflare Edge
 * (`caches.default`) hits identically across all clients regardless of SigV4 signing.
 *
 * @param {URL} requestUrl
 * @param {{ kind: "object", bucket: string, key: string } | {
 *   kind: "list",
 *   bucket: string,
 *   version: 1 | 2,
 *   prefix: string,
 *   cursor: string,
 *   limit: number,
 *   delimiter: string,
 *   startAfter: string,
 *   encodingType: string
 * }} target
 * @returns {Request}
 */
export function buildCanonicalCacheKey(requestUrl, target) {
  const origin = `${requestUrl.protocol}//${requestUrl.host}`;
  if (target.kind === "object") {
    const bucketPart = encodeURIComponent(target.bucket);
    const keyPart = encodePathKey(target.key);
    return new Request(`${origin}/__nv_cdn/object/${bucketPart}/${keyPart}`, {
      method: "GET",
    });
  }

  const params = new URLSearchParams();
  params.set("v", String(target.version));
  if (target.prefix) params.set("prefix", target.prefix);
  if (target.cursor) params.set("cursor", target.cursor);
  params.set("limit", String(target.limit));
  if (target.delimiter) params.set("delimiter", target.delimiter);
  if (target.startAfter) params.set("startAfter", target.startAfter);
  if (target.encodingType) params.set("encodingType", target.encodingType);

  const bucketPart = encodeURIComponent(target.bucket);
  return new Request(`${origin}/__nv_cdn/list/${bucketPart}?${params.toString()}`, {
    method: "GET",
  });
}
