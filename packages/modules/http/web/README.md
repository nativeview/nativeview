# `nativeview-http-browser`

Browser `wasm32` and JavaScript `fetch()` leaf for `nativeview-http` (`packages/modules/http/web`).

- **JavaScript (`js/`)**:
  - `request.js` & `fetch.js`: URL/header/method validation against single-sourced `NvHttpPolicy` bounds (`maxUrlBytes`, `defaultTimeoutMs`, `maxResponseBytes`, `maxRedirects`, `maxBeaconBytes`), full `WebFetchOptions` and `HttpCachePolicy` mapping, multipart bodies assembled as a `Blob` without copying the parts, buffered `fetch()` with streaming byte caps, and lifecycle-safe `sendBrowserBeacon` (`fetch(..., { keepalive: true })` with `navigator.sendBeacon` fallback).
  - `stream.js`: Credit-gated `ReadableStream` response streaming that reads at most one chunk ahead of the credits, which finds the end of a body without them, mid-stream `AbortController` cancellation, and push-chunk request streaming.
  - `metrics.js`: Per-phase `HttpTransactionMetrics` extraction from `PerformanceResourceTiming` with cross-origin TAO-safe fallbacks.
  - `transfer.js`, `foreground.js`, `background.js`, `resume.js`: Service Worker Background Fetch API delegation (`registration.backgroundFetch.fetch` + `getIds()` re-attachment) with automatic foreground resumable `Range` + `If-Range`/`ETag` fallback and `NvHttpPolicy`-throttled progress events.
- **Rust (`src/`)**: Implements `nativeview_http::HttpAsyncBackend` on `BrowserHttpClient` over `globalThis.fetch` on `wasm32` (zero `web-sys` dependency) and over an injectable `FetchDriver` on native targets for deterministic unit testing.

## Commands

```bash
cargo test -p nativeview-http-browser
cargo check -p nativeview-http-browser --target wasm32-unknown-unknown
node --test packages/modules/http/web/js/*.test.mjs
node --test packages/modules/http/js/test/chrome_wasm.test.mjs
```
