import assert from "node:assert/strict";
import test from "node:test";

import {
  IMMUTABLE_CACHE_CONTROL,
  LISTING_CACHE_CONTROL,
  MAX_CACHEABLE_BYTES,
  MUTABLE_CACHE_CONTROL,
  classifyObjectCacheControl,
} from "../src/policy.mjs";
import { handleRequest } from "../src/worker.mjs";
import { createMockCtx, createMockEdgeCache, createMockR2Bucket } from "./helpers.mjs";

const ORIGIN = "https://cache.example.test";
const BUCKET_NAME = "nv-test-cache";

function makeSetup(extraEnv = {}) {
  const r2 = createMockR2Bucket();
  const edge = createMockEdgeCache();
  const { ctx, flush } = createMockCtx();
  const env = {
    BUCKET: r2.bucket,
    BUCKET_NAME,
    ...extraEnv,
  };
  return { r2, edge, ctx, flush, env };
}

test("rejects all mutating HTTP methods with 403 AccessDenied XML and no-store", async () => {
  const { r2, edge, ctx, env } = makeSetup();

  for (const method of ["PUT", "POST", "DELETE", "PATCH"]) {
    const req = new Request(`${ORIGIN}/${BUCKET_NAME}/nativeview/v1/blobs/abc`, {
      method,
      body: method === "DELETE" ? undefined : "mutating payload",
    });
    const res = await handleRequest(req, env, ctx, edge.cache);
    assert.equal(res.status, 403, `${method} must return 403`);
    assert.equal(res.headers.get("Cache-Control"), "no-store");
    assert.match(res.headers.get("Content-Type") ?? "", /application\/xml/i);
    const body = await res.text();
    assert.match(body, /<Code>AccessDenied<\/Code>/);
  }

  assert.equal(r2.stats.gets, 0);
  assert.equal(r2.stats.heads, 0);
  assert.equal(r2.stats.lists, 0);
  assert.equal(edge.stats.puts, 0);
});

test("handles OPTIONS CORS preflight cleanly", async () => {
  const { edge, ctx, env } = makeSetup();
  const res = await handleRequest(
    new Request(`${ORIGIN}/${BUCKET_NAME}/nativeview/v1/blobs/a`, { method: "OPTIONS" }),
    env,
    ctx,
    edge.cache,
  );
  assert.equal(res.status, 204);
  assert.equal(res.headers.get("Access-Control-Allow-Origin"), "*");
  assert.match(res.headers.get("Access-Control-Allow-Methods") ?? "", /GET, HEAD, OPTIONS/);
});

test("rejects path traversal, backslashes, NUL bytes, and malformed encoding with 400", async () => {
  const { edge, ctx, env } = makeSetup();
  // Raw un-normalized request objects mimic edge proxies / Cloudflare Workers preserving raw paths,
  // while `new Request(...)` tests encoded slash/backslash/NUL/malformed segments surviving WHATWG URL parsing.
  const badRequests = [
    { url: `${ORIGIN}/${BUCKET_NAME}/../secret`, method: "GET", headers: new Headers() },
    { url: `${ORIGIN}/${BUCKET_NAME}/%2e%2e/secret`, method: "GET", headers: new Headers() },
    { url: `${ORIGIN}/${BUCKET_NAME}/foo/%2e%2e/bar`, method: "GET", headers: new Headers() },
    new Request(`${ORIGIN}/${BUCKET_NAME}/foo/..%2fbar`, { method: "GET" }),
    new Request(`${ORIGIN}/${BUCKET_NAME}/foo/%2e%2e%2fbar`, { method: "GET" }),
    new Request(`${ORIGIN}/${BUCKET_NAME}/foo%5cbar`, { method: "GET" }),
    new Request(`${ORIGIN}/${BUCKET_NAME}/foo%00bar`, { method: "GET" }),
    new Request(`${ORIGIN}/${BUCKET_NAME}/%E0%A4%A`, { method: "GET" }),
  ];

  for (const req of badRequests) {
    const res = await handleRequest(req, env, ctx, edge.cache);
    assert.equal(res.status, 400, `expected 400 for ${req.url}`);
    assert.equal(res.headers.get("Cache-Control"), "no-store");
    const xml = await res.text();
    assert.match(xml, /<Code>InvalidArgument<\/Code>/);
  }
});

test("returns 404 NoSuchBucket for unknown buckets or root path", async () => {
  const { edge, ctx, env } = makeSetup();

  for (const path of ["/", "/other-bucket", "/other-bucket/nativeview/v1/obj"]) {
    const res = await handleRequest(new Request(`${ORIGIN}${path}`), env, ctx, edge.cache);
    assert.equal(res.status, 404, `expected 404 for ${path}`);
    assert.equal(res.headers.get("Cache-Control"), "no-store");
    const xml = await res.text();
    assert.match(xml, /<Code>NoSuchBucket<\/Code>/);
  }
});

test("caches GET across clients with different SigV4 Authorization headers (0 R2 reads on HIT)", async () => {
  const { r2, edge, ctx, flush, env } = makeSetup();
  const key = "nativeview/v1/blobs/0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
  r2.putObject(key, "compiled-rlib-bytes", { contentType: "application/octet-stream" });

  // Client 1 (SigV4 signature A) -> MISS -> caches in Edge.
  const req1 = new Request(`${ORIGIN}/${BUCKET_NAME}/${key}?X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Signature=aaaa`, {
    method: "GET",
    headers: {
      Authorization: "AWS4-HMAC-SHA256 Credential=public/20261207/auto/s3/aws4_request, Signature=1111",
      "X-Amz-Date": "20261207T120000Z",
    },
  });
  const res1 = await handleRequest(req1, env, ctx, edge.cache);
  await flush();

  assert.equal(res1.status, 200);
  assert.equal(res1.headers.get("X-Cache"), "MISS");
  assert.equal(res1.headers.get("Cache-Control"), IMMUTABLE_CACHE_CONTROL);
  assert.equal(res1.headers.get("Accept-Ranges"), "bytes");
  assert.equal(res1.headers.get("Content-Length"), "19");
  assert.match(res1.headers.get("ETag") ?? "", /^"[0-9a-f]+"$/);
  assert.equal(await res1.text(), "compiled-rlib-bytes");
  assert.equal(r2.stats.gets, 1);
  assert.equal(edge.stats.puts, 1);

  // Client 2 (completely different SigV4 signature B) -> HIT with 0 additional R2 reads!
  const req2 = new Request(`${ORIGIN}/${BUCKET_NAME}/${key}?X-Amz-Algorithm=AWS4-HMAC-SHA256&X-Amz-Signature=bbbb`, {
    method: "GET",
    headers: {
      Authorization: "AWS4-HMAC-SHA256 Credential=other/20261208/us-east-1/s3/aws4_request, Signature=9999",
      "X-Amz-Date": "20261208T000000Z",
    },
  });
  const res2 = await handleRequest(req2, env, ctx, edge.cache);
  assert.equal(res2.status, 200);
  assert.equal(res2.headers.get("X-Cache"), "HIT");
  assert.equal(await res2.text(), "compiled-rlib-bytes");
  assert.equal(r2.stats.gets, 1, "second GET must not hit R2");

  // HEAD on cached object also hits Edge cache with 0 R2 ops and empty body.
  const headHit = await handleRequest(
    new Request(`${ORIGIN}/${BUCKET_NAME}/${key}`, { method: "HEAD" }),
    env,
    ctx,
    edge.cache,
  );
  assert.equal(headHit.status, 200);
  assert.equal(headHit.headers.get("X-Cache"), "HIT");
  assert.equal(headHit.headers.get("Content-Length"), "19");
  assert.equal(await headHit.text(), "");
  assert.equal(r2.stats.heads, 0);
  assert.equal(r2.stats.gets, 1);
});

test("supports HEAD miss, missing key 404 NoSuchKey, If-None-Match 304, and Range 206", async () => {
  const { r2, edge, ctx, flush, env } = makeSetup();
  const key = "nativeview/v1/artifacts/sample.tar.zst";
  r2.putObject(key, "0123456789abcdefghij");

  // HEAD miss calls R2.head (not R2.get)
  const headMiss = await handleRequest(
    new Request(`${ORIGIN}/${BUCKET_NAME}/${key}`, { method: "HEAD" }),
    env,
    ctx,
    edge.cache,
  );
  assert.equal(headMiss.status, 200);
  assert.equal(headMiss.headers.get("X-Cache"), "MISS");
  assert.equal(headMiss.headers.get("Content-Length"), "20");
  const etag = headMiss.headers.get("ETag");
  assert.ok(etag);
  assert.equal(r2.stats.heads, 1);
  assert.equal(r2.stats.gets, 0);

  // Missing object -> 404 NoSuchKey XML (GET) and empty body (HEAD)
  const missingGet = await handleRequest(
    new Request(`${ORIGIN}/${BUCKET_NAME}/nativeview/v1/missing.zst`),
    env,
    ctx,
    edge.cache,
  );
  assert.equal(missingGet.status, 404);
  assert.match(await missingGet.text(), /<Code>NoSuchKey<\/Code>/);

  const missingHead = await handleRequest(
    new Request(`${ORIGIN}/${BUCKET_NAME}/nativeview/v1/missing.zst`, { method: "HEAD" }),
    env,
    ctx,
    edge.cache,
  );
  assert.equal(missingHead.status, 404);
  assert.equal(await missingHead.text(), "");

  // If-None-Match on miss -> 304 Not Modified
  const notModMiss = await handleRequest(
    new Request(`${ORIGIN}/${BUCKET_NAME}/${key}`, {
      headers: { "If-None-Match": etag },
    }),
    env,
    ctx,
    edge.cache,
  );
  assert.equal(notModMiss.status, 304);
  assert.equal(notModMiss.headers.get("ETag"), etag);
  assert.equal(await notModMiss.text(), "");

  // Range request -> 206 Partial Content without polluting full-object Edge cache
  const rangeRes = await handleRequest(
    new Request(`${ORIGIN}/${BUCKET_NAME}/${key}`, {
      headers: { Range: "bytes=4-9" },
    }),
    env,
    ctx,
    edge.cache,
  );
  assert.equal(rangeRes.status, 206);
  assert.equal(rangeRes.headers.get("Content-Range"), "bytes 4-9/20");
  assert.equal(rangeRes.headers.get("Content-Length"), "6");
  assert.equal(await rangeRes.text(), "456789");
  assert.equal(edge.stats.puts, 0);

  // Full GET populates Edge cache, then If-None-Match hits Edge cache and returns 304 with 0 R2 reads
  const fullGet = await handleRequest(
    new Request(`${ORIGIN}/${BUCKET_NAME}/${key}`),
    env,
    ctx,
    edge.cache,
  );
  await flush();
  assert.equal(fullGet.status, 200);
  const getsAfterFull = r2.stats.gets;

  const notModHit = await handleRequest(
    new Request(`${ORIGIN}/${BUCKET_NAME}/${key}`, {
      headers: { "If-None-Match": `W/${etag}` },
    }),
    env,
    ctx,
    edge.cache,
  );
  assert.equal(notModHit.status, 304);
  assert.equal(notModHit.headers.get("X-Cache"), "HIT");
  assert.equal(r2.stats.gets, getsAfterFull);
});

test("ListObjectsV2 escapes XML special chars, paginates with NextContinuationToken, and emits CommonPrefixes", async () => {
  const { r2, edge, ctx, flush, env } = makeSetup();
  r2.putObject(`nativeview/v1/a&b<"'>.zst`, "111");
  r2.putObject("nativeview/v1/crate-a/item1.zst", "222");
  r2.putObject("nativeview/v1/crate-a/item2.zst", "333");
  r2.putObject("nativeview/v1/crate-b/item3.zst", "444");

  // Page 1 with delimiter='/' and max-keys=2
  const res1 = await handleRequest(
    new Request(
      `${ORIGIN}/${BUCKET_NAME}?list-type=2&prefix=nativeview/v1/&delimiter=/&max-keys=2`,
    ),
    env,
    ctx,
    edge.cache,
  );
  await flush();
  assert.equal(res1.status, 200);
  assert.equal(res1.headers.get("Cache-Control"), LISTING_CACHE_CONTROL);
  assert.equal(res1.headers.get("X-Cache"), "MISS");
  const xml1 = await res1.text();
  assert.match(xml1, /xmlns="http:\/\/s3\.amazonaws\.com\/doc\/2006-03-01\/"/);
  assert.match(xml1, /<Name>nv-test-cache<\/Name>/);
  assert.match(xml1, /<KeyCount>2<\/KeyCount>/);
  assert.match(xml1, /<MaxKeys>2<\/MaxKeys>/);
  assert.match(xml1, /<IsTruncated>true<\/IsTruncated>/);
  assert.match(xml1, /<Key>nativeview\/v1\/a&amp;b&lt;&quot;&apos;&gt;\.zst<\/Key>/);
  assert.match(xml1, /<CommonPrefixes><Prefix>nativeview\/v1\/crate-a\/<\/Prefix><\/CommonPrefixes>/);

  const tokenMatch = /<NextContinuationToken>([^<]+)<\/NextContinuationToken>/.exec(xml1);
  assert.ok(tokenMatch, `expected NextContinuationToken in ${xml1}`);

  // Repeat Page 1 with different Authorization header -> Edge Cache HIT (0 additional R2 lists)
  const res1Cached = await handleRequest(
    new Request(
      `${ORIGIN}/${BUCKET_NAME}?list-type=2&prefix=nativeview/v1/&delimiter=/&max-keys=2`,
      { headers: { Authorization: "AWS4-HMAC-SHA256 Credential=other/..." } },
    ),
    env,
    ctx,
    edge.cache,
  );
  assert.equal(res1Cached.status, 200);
  assert.equal(res1Cached.headers.get("X-Cache"), "HIT");
  assert.equal(r2.stats.lists, 1);

  // Page 2 using continuation-token
  const res2 = await handleRequest(
    new Request(
      `${ORIGIN}/${BUCKET_NAME}?list-type=2&prefix=nativeview/v1/&delimiter=/&max-keys=2&continuation-token=${encodeURIComponent(tokenMatch[1])}`,
    ),
    env,
    ctx,
    edge.cache,
  );
  assert.equal(res2.status, 200);
  const xml2 = await res2.text();
  assert.match(xml2, /<IsTruncated>false<\/IsTruncated>/);
  assert.match(xml2, /<CommonPrefixes><Prefix>nativeview\/v1\/crate-b\/<\/Prefix><\/CommonPrefixes>/);

  // ListObjectsV1 fallback when list-type=2 is omitted
  const v1 = await handleRequest(
    new Request(`${ORIGIN}/${BUCKET_NAME}?prefix=nativeview/v1/crate-a/`),
    env,
    ctx,
    edge.cache,
  );
  assert.equal(v1.status, 200);
  const xmlV1 = await v1.text();
  assert.match(xmlV1, /<Marker><\/Marker>/);
  assert.doesNotMatch(xmlV1, /<KeyCount>/);
  assert.match(xmlV1, /<Key>nativeview\/v1\/crate-a\/item1\.zst<\/Key>/);
});

test("serves /sdk/* directly from R2 sdk/* key and supports optional virtual-hosted style", async () => {
  const { r2, edge, ctx, flush, env } = makeSetup({ ALLOW_VIRTUAL_HOST: "true" });
  r2.putObject("sdk/nativeview-sdk-v0.1.0.tar.gz", "tar-gz-bytes", {
    contentType: "application/gzip",
  });
  r2.putObject("sdk/SHA256SUMS.txt", "deadbeef  nativeview-sdk-v0.1.0.tar.gz\n", {
    contentType: "text/plain",
  });
  r2.putObject("nativeview/v1/objects/abc123", "obj-bytes");

  const sdkTar = await handleRequest(
    new Request(`${ORIGIN}/sdk/nativeview-sdk-v0.1.0.tar.gz`),
    env,
    ctx,
    edge.cache,
  );
  await flush();
  assert.equal(sdkTar.status, 200);
  assert.equal(sdkTar.headers.get("Cache-Control"), IMMUTABLE_CACHE_CONTROL);
  assert.equal(await sdkTar.text(), "tar-gz-bytes");

  const sums = await handleRequest(
    new Request(`${ORIGIN}/sdk/SHA256SUMS.txt`),
    env,
    ctx,
    edge.cache,
  );
  assert.equal(sums.status, 200);
  assert.equal(sums.headers.get("Cache-Control"), MUTABLE_CACHE_CONTROL);

  // Virtual-hosted style when ALLOW_VIRTUAL_HOST === "true"
  const vhostRes = await handleRequest(
    new Request(`https://${BUCKET_NAME}.cache.example.test/nativeview/v1/objects/abc123`),
    env,
    ctx,
    edge.cache,
  );
  assert.equal(vhostRes.status, 200);
  assert.equal(await vhostRes.text(), "obj-bytes");
});

test("classifies immutable vs mutable Cache-Control policies accurately", () => {
  assert.equal(
    classifyObjectCacheControl("nativeview/v1/blobs/sha256-deadbeef"),
    IMMUTABLE_CACHE_CONTROL,
  );
  assert.equal(
    classifyObjectCacheControl("nativeview/v1/objects/0123456789abcdef0123456789abcdef"),
    IMMUTABLE_CACHE_CONTROL,
  );
  assert.equal(
    classifyObjectCacheControl("sdk/nativeview-sdk-v1.0.0.tar.gz"),
    IMMUTABLE_CACHE_CONTROL,
  );
  assert.equal(
    classifyObjectCacheControl("nativeview/v1/crates/0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef.bin"),
    IMMUTABLE_CACHE_CONTROL,
  );
  assert.equal(classifyObjectCacheControl("sdk/SHA256SUMS.txt"), MUTABLE_CACHE_CONTROL);
  assert.equal(classifyObjectCacheControl("nativeview/v1/manifests/latest.bin"), MUTABLE_CACHE_CONTROL);
  assert.equal(classifyObjectCacheControl("nativeview/v1/index/crates.bin"), MUTABLE_CACHE_CONTROL);
  assert.equal(classifyObjectCacheControl("nativeview/v1/blobs/meta.json"), MUTABLE_CACHE_CONTROL);
  assert.equal(classifyObjectCacheControl("nativeview/v1/config.toml"), MUTABLE_CACHE_CONTROL);
});

test("streams objects larger than 500 MiB directly without calling edgeCache.put", async () => {
  const { r2, edge, ctx, flush, env } = makeSetup();
  const key = "nativeview/v1/artifacts/huge-archive.tar.zst";
  r2.putObject(key, "small-stream-body-representing-huge-file", {
    virtualSize: MAX_CACHEABLE_BYTES + 1024,
  });

  const res = await handleRequest(
    new Request(`${ORIGIN}/${BUCKET_NAME}/${key}`),
    env,
    ctx,
    edge.cache,
  );
  await flush();

  assert.equal(res.status, 200);
  assert.equal(res.headers.get("X-Cache"), "MISS");
  assert.equal(res.headers.get("Content-Length"), String(MAX_CACHEABLE_BYTES + 1024));
  assert.equal(await res.text(), "small-stream-body-representing-huge-file");
  assert.equal(edge.stats.puts, 0, "oversized objects must bypass Edge cache put");
});
