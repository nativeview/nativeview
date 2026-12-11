# `nativeview-http-browser`

Browser `wasm32` and JavaScript `fetch()` leaf for `nativeview-http` (`packages/modules/http/web`).

- **JavaScript (`js/fetch.js`)**: Browser `fetch()` executor enforcing single-sourced `NvHttpPolicy` bounds (`maxUrlBytes`, `defaultTimeoutMs`, `maxResponseBytes`, `maxRedirects`), scheme checks, `AbortController` timeouts + cancellation, and streaming `ReadableStream` byte caps. Tested under Node via `node --test packages/modules/http/web/js/fetch.test.mjs`.
- **Rust (`src/`)**: Implements `nativeview_http::HttpAsyncBackend` on `BrowserHttpClient` over `globalThis.fetch` on `wasm32` (with zero `web-sys` dependency) and over an injectable `FetchDriver` on native targets for deterministic unit testing.

## Commands

```bash
cargo test -p nativeview-http-browser
cargo check -p nativeview-http-browser --target wasm32-unknown-unknown
node --test packages/modules/http/web/js/fetch.test.mjs
```
