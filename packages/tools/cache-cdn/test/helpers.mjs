/**
 * Deterministic in-memory R2Bucket and Cloudflare Edge Cache mocks for Node tests.
 */

import { createHash } from "node:crypto";

/**
 * Parses an HTTP `Range: bytes=...` header into an R2-style range descriptor.
 * @param {Headers | string | null | undefined} headerOrHeaders
 * @returns {{ offset?: number, length?: number, suffix?: number } | null}
 */
function parseHttpRangeHeader(headerOrHeaders) {
  const raw =
    typeof headerOrHeaders === "string"
      ? headerOrHeaders
      : headerOrHeaders && typeof headerOrHeaders.get === "function"
        ? headerOrHeaders.get("Range")
        : null;
  if (!raw) return null;
  const match = /^bytes=(\d*)-(\d*)$/i.exec(raw.trim());
  if (!match) return null;
  const [, startStr, endStr] = match;
  if (!startStr && !endStr) return null;
  if (!startStr) {
    return { suffix: Number.parseInt(endStr, 10) };
  }
  const start = Number.parseInt(startStr, 10);
  if (!endStr) {
    return { offset: start };
  }
  const end = Number.parseInt(endStr, 10);
  if (end < start) {
    return { offset: start, length: 0 };
  }
  return { offset: start, length: end - start + 1 };
}

/**
 * Turns a Uint8Array into a Web `ReadableStream<Uint8Array>`.
 * @param {Uint8Array} bytes
 * @returns {ReadableStream<Uint8Array>}
 */
function streamFromBytes(bytes) {
  return new ReadableStream({
    start(controller) {
      if (bytes.byteLength > 0) {
        controller.enqueue(bytes);
      }
      controller.close();
    },
  });
}

/**
 * Creates a fake R2Bucket with call counters and full `head`/`get`/`list`/`Range` support.
 */
export function createMockR2Bucket() {
  /** @type {Map<string, { data: Uint8Array | null, size: number, etag: string, uploaded: Date, httpMetadata: Record<string, string> }>} */
  const objects = new Map();
  const stats = {
    gets: 0,
    heads: 0,
    lists: 0,
    lastListOptions: null,
  };

  /**
   * @param {string} key
   * @param {string | Uint8Array} content
   * @param {{ contentType?: string, uploaded?: Date, etag?: string, virtualSize?: number }} [meta]
   */
  function putObject(key, content, meta = {}) {
    const data = typeof content === "string" ? new TextEncoder().encode(content) : content;
    const etag =
      meta.etag ??
      createHash("md5")
        .update(data)
        .digest("hex");
    objects.set(key, {
      data,
      size: meta.virtualSize ?? data.byteLength,
      etag,
      uploaded: meta.uploaded ?? new Date("2026-12-01T12:00:00.000Z"),
      httpMetadata: meta.contentType ? { contentType: meta.contentType } : {},
    });
  }

  const bucket = {
    async head(key) {
      stats.heads += 1;
      const entry = objects.get(key);
      if (!entry) return null;
      return {
        key,
        size: entry.size,
        etag: entry.etag,
        httpEtag: `"${entry.etag}"`,
        uploaded: entry.uploaded,
        httpMetadata: entry.httpMetadata,
      };
    },

    async get(key, options = {}) {
      stats.gets += 1;
      const entry = objects.get(key);
      if (!entry) return null;

      if (options && options.range) {
        const range =
          options.range instanceof Headers || typeof options.range === "string"
            ? parseHttpRangeHeader(options.range)
            : options.range;
        let slice = entry.data ?? new Uint8Array(0);
        if (range) {
          let start = 0;
          let end = entry.size - 1;
          if (typeof range.suffix === "number") {
            start = Math.max(0, entry.size - range.suffix);
          } else {
            start = range.offset ?? 0;
            if (typeof range.length === "number") {
              end = Math.min(entry.size - 1, start + range.length - 1);
            }
          }
          if (start >= entry.size || start > end || (typeof range.length === "number" && range.length <= 0)) {
            slice = new Uint8Array(0);
          } else {
            slice = slice.subarray(start, end + 1);
          }
        }
        return {
          key,
          size: entry.size,
          etag: entry.etag,
          httpEtag: `"${entry.etag}"`,
          uploaded: entry.uploaded,
          httpMetadata: entry.httpMetadata,
          range: range ?? undefined,
          body: streamFromBytes(slice),
        };
      }

      return {
        key,
        size: entry.size,
        etag: entry.etag,
        httpEtag: `"${entry.etag}"`,
        uploaded: entry.uploaded,
        httpMetadata: entry.httpMetadata,
        body: streamFromBytes(entry.data ?? new Uint8Array(0)),
      };
    },

    async list(options = {}) {
      stats.lists += 1;
      stats.lastListOptions = options;
      const prefix = options.prefix ?? "";
      const delimiter = options.delimiter ?? "";
      const limit = options.limit ?? 1000;
      const cursor = options.cursor ?? "";
      const startAfter = options.startAfter ?? "";

      const allKeys = Array.from(objects.keys())
        .filter((k) => k.startsWith(prefix))
        .sort();

      /** @type {Array<{ kind: "obj", key: string } | { kind: "prefix", prefix: string }>} */
      const entries = [];
      const seenPrefixes = new Set();

      for (const k of allKeys) {
        if (delimiter) {
          const rest = k.slice(prefix.length);
          const idx = rest.indexOf(delimiter);
          if (idx !== -1) {
            const common = prefix + rest.slice(0, idx + delimiter.length);
            if (!seenPrefixes.has(common)) {
              seenPrefixes.add(common);
              entries.push({ kind: "prefix", prefix: common });
            }
            continue;
          }
        }
        entries.push({ kind: "obj", key: k });
      }

      entries.sort((a, b) => {
        const ka = a.kind === "obj" ? a.key : a.prefix;
        const kb = b.kind === "obj" ? b.key : b.prefix;
        return ka < kb ? -1 : ka > kb ? 1 : 0;
      });

      const afterKey = cursor || startAfter;
      const filtered = afterKey
        ? entries.filter((e) => (e.kind === "obj" ? e.key : e.prefix) > afterKey)
        : entries;

      const page = filtered.slice(0, limit);
      const truncated = filtered.length > limit;

      const pageObjects = [];
      const delimitedPrefixes = [];
      let lastToken = "";

      for (const item of page) {
        if (item.kind === "obj") {
          const entry = objects.get(item.key);
          pageObjects.push({
            key: item.key,
            size: entry.size,
            etag: entry.etag,
            httpEtag: `"${entry.etag}"`,
            uploaded: entry.uploaded,
            httpMetadata: entry.httpMetadata,
          });
          lastToken = item.key;
        } else {
          delimitedPrefixes.push(item.prefix);
          lastToken = item.prefix;
        }
      }

      return {
        objects: pageObjects,
        truncated,
        cursor: truncated ? lastToken : undefined,
        delimitedPrefixes,
      };
    },
  };

  return { bucket, putObject, stats };
}

/**
 * Creates an in-memory Cloudflare Cache API mock (`match` / `put`) with call counters.
 */
export function createMockEdgeCache() {
  /** @type {Map<string, { status: number, headers: Array<[string, string]>, body: Uint8Array }>} */
  const store = new Map();
  const stats = {
    matches: 0,
    hits: 0,
    puts: 0,
  };

  const cache = {
    async match(request) {
      stats.matches += 1;
      const key = typeof request === "string" ? request : request.url;
      const entry = store.get(key);
      if (!entry) return undefined;
      stats.hits += 1;
      return new Response(streamFromBytes(entry.body), {
        status: entry.status,
        headers: new Headers(entry.headers),
      });
    },

    async put(request, response) {
      stats.puts += 1;
      const key = typeof request === "string" ? request : request.url;
      const buf = new Uint8Array(await response.arrayBuffer());
      store.set(key, {
        status: response.status,
        headers: Array.from(response.headers.entries()),
        body: buf,
      });
    },
  };

  return { cache, stats, store };
}

/**
 * Creates a Cloudflare `ExecutionContext` mock that tracks `waitUntil` promises.
 */
export function createMockCtx() {
  /** @type {Promise<unknown>[]} */
  const pending = [];
  return {
    ctx: {
      waitUntil(promise) {
        pending.push(Promise.resolve(promise));
      },
    },
    async flush() {
      await Promise.all(pending.splice(0, pending.length));
    },
  };
}
