<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-http-web`

[![crates.io](https://img.shields.io/crates/v/nativeview-http-web.svg)](https://crates.io/crates/nativeview-http-web)
[![docs.rs](https://docs.rs/nativeview-http-web/badge.svg)](https://docs.rs/nativeview-http-web)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-http-web) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/http-web)

Minimal-WASM browser `fetch` transport, monotonic clock, and page lifecycle bridge for
[`nativeview_rpc`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/) and [`nativeview_query`](https://docs.rs/nativeview-query/latest/nativeview_query/).

`nativeview-http-web` connects browser WASM applications to a `nativeview-server` endpoint
without pulling in `web-sys`, `reqwest`, `http`, `serde_json`, or `wasm-bindgen-futures`. On
`wasm32`, it binds directly to `globalThis.fetch`, `AbortController`, `ReadableStream`, and
`performance.now()`, enforcing response byte limits before allocating into WASM linear memory
and aborting in-flight requests automatically when futures drop.

Most fullstack applications access this crate through the
[`nativeview`](https://crates.io/crates/nativeview) umbrella crate with the `rpc-web` feature.

**Rust-only crate:** `nativeview-http-web` is Rust `wasm32` browser transport, clock, storage,
and `BroadcastChannel` glue implementing `nativeview-rpc` and `nativeview-query` traits, with
no Swift, Kotlin, Dart, C++, or TypeScript client bindings. Multi-language apps (including
TypeScript) making HTTP requests or cached RPC queries should use
[`nativeview-http`](https://nativeview.org/docs/modules/http) (`HttpClient`) or
[`nativeview-query`](https://github.com/nativeview/nativeview/tree/main/packages/framework/query)
(`QueryClient`).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/fullstack-flow-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
  <img alt="Native View Engine Fullstack Architecture" src="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
</picture>

## Quick Start

```rust
use nativeview_http_web::{CredentialsMode, FetchConfig, FetchTransport};

let config = FetchConfig::same_origin()
    .with_timeout_ms(15_000)
    .with_credentials(CredentialsMode::SameOrigin);

assert_eq!(
    config.build_url("issues.v1.Issues/List"),
    "/rpc/issues.v1.Issues/List"
);
let _transport = FetchTransport::with_config(config);
```

## Key Types & Architecture

- [`FetchConfig`](https://docs.rs/nativeview-http-web/latest/nativeview_http_web/?search=FetchConfig) & [`CredentialsMode`](https://docs.rs/nativeview-http-web/latest/nativeview_http_web/?search=CredentialsMode): Portable URL, prefix, timeout, response byte-cap,
  cookie/CORS credential policy, and bearer-token configuration (compiles and tests on native
  hosts as well as `wasm32`).
- [`FetchTransport`](https://docs.rs/nativeview-http-web/latest/nativeview_http_web/?search=FetchTransport): Implements [`nativeview_rpc::Transport`](https://docs.rs/nativeview-rpc/latest/nativeview_rpc/?search=Transport) over browser `POST` requests with
  `application/cbor`, `redirect: "manual"`, streaming `ReadableStream` size capping, and
  `AbortController` cancellation.
- [`BrowserClock`](https://docs.rs/nativeview-http-web/latest/nativeview_http_web/?search=BrowserClock) & [`BrowserWallClock`](https://docs.rs/nativeview-http-web/latest/nativeview_http_web/?search=BrowserWallClock): Implement [`nativeview_query::Clock`](https://docs.rs/nativeview-query/latest/nativeview_query/?search=Clock) backed by
  `performance.now()` (monotonic) and `Date.now()` (Unix epoch wall clock) on `wasm32`, falling
  back to `SystemClock` / `WallClock` on native hosts.
- [`attach_browser_lifecycle`](https://docs.rs/nativeview-http-web/latest/nativeview_http_web/?search=attach_browser_lifecycle) & [`LifecycleGuard`](https://docs.rs/nativeview-http-web/latest/nativeview_http_web/?search=LifecycleGuard): Subscribes to browser `visibilitychange`,
  `focus`, and `online` events to drive query cache revalidation, detaching listeners on drop.
- `WebStoragePersister` (`wasm32`): Implements [`nativeview_query::QueryPersister`](https://docs.rs/nativeview-query/latest/nativeview_query/?search=QueryPersister) over
  `localStorage` / `sessionStorage` with base64-encoded `NVQP` binary envelopes (zero `web-sys`).
- `WebBroadcastTransport` & `attach_browser_sync` (`wasm32`): Implements
  [`nativeview_query::QuerySyncTransport`](https://docs.rs/nativeview-query/latest/nativeview_query/?search=QuerySyncTransport) over browser `BroadcastChannel` with binary
  `Uint8Array` / `ArrayBuffer` frames (zero `web-sys`).

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
