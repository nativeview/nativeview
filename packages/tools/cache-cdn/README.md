# `@nativeview/cache-cdn` — Read-Only Cloudflare Worker Edge CDN

Stateless, zero-dependency Cloudflare Worker in front of a Cloudflare R2 bucket that makes `kache` Cargo build caches and prebuilt `nv sdk` tarballs publicly readable with zero real client credentials and Cloudflare Edge caching (`caches.default`).

## How It Works

- **Read-only enforcement:** Only `GET`, `HEAD`, and `OPTIONS` are accepted. All mutating verbs (`PUT`, `POST`, `DELETE`, `PATCH`) return `403 Forbidden` with an S3 `AccessDenied` XML body and `Cache-Control: no-store`.
- **Credential-independent Edge caching:** Incoming `Authorization` and `X-Amz-*` SigV4 headers/query parameters are stripped when deriving the synthetic Cloudflare Cache API key, so clients signing with dummy credentials (`AWS_ACCESS_KEY_ID=public` / `AWS_SECRET_ACCESS_KEY=public`) share a single global Edge cache entry per object or listing.
- **S3 + SDK routing on one domain:**
  - Path-style S3: `GET`/`HEAD` `/<BUCKET_NAME>` (`ListObjectsV2` / `ListObjectsV1` / `HeadBucket`) and `/<BUCKET_NAME>/<key>` (with `Range` -> `206` and `If-None-Match` -> `304`).
  - Optional virtual-hosted S3 when `ALLOW_VIRTUAL_HOST = "true"`.
  - Direct SDK downloads: `/sdk/<path>` maps straight to R2 key `sdk/<path>` for `NV_SDK_CDN_URL=https://cache.example.com/sdk`.
- **Cache-Control tiers:**
  - Immutable content-addressed blobs, archives, and 32+/64-hex hash paths: `public, max-age=31536000, immutable` (cached up to 500 MiB; larger files stream directly without buffering).
  - Manifests, indexes, JSON/TOML, and `SHA256SUMS.txt`: `public, max-age=60, s-maxage=60`.
  - S3 bucket listings: `public, max-age=15, s-maxage=15`.

## 3-Step Deploy Guide

1. **Create your local config** from the template (keep `wrangler.toml` gitignored):

   ```bash
   cd packages/tools/cache-cdn
   cp wrangler.toml.example wrangler.toml
   ```

   Edit `wrangler.toml` with your own `BUCKET_NAME`, `[[r2_buckets]]` binding, and a custom domain route (`routes = [{ pattern = "cache.example.com", custom_domain = true }]` — Cloudflare Cache API writes require a custom domain rather than `workers.dev`).

2. **Deploy the Worker:**

   ```bash
   npx wrangler deploy
   ```

3. **Wire CI and local developers:**
   - Set GitHub repository variable `KACHE_PUBLIC_ENDPOINT=https://cache.example.com` (alongside `KACHE_S3_BUCKET`). PRs and forks without S3 secrets automatically read from the Edge CDN.
   - Local developers opt in without any R2 API keys:

     ```bash
     nv cache setup --public --endpoint https://cache.example.com --bucket <your-bucket>
     nv cache pull --public
     ```

## Local Tests

Requires Node 22+ (zero npm dependencies):

```bash
node --test packages/tools/cache-cdn/test/*.test.mjs
```

When `kache` is installed on `PATH`, `test/kache_protocol.test.mjs` also runs an end-to-end protocol round-trip against a local HTTP server wrapping `handleRequest()` using dummy credentials (`public`/`public`).
