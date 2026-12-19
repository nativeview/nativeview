<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-ssr`

[![crates.io](https://img.shields.io/crates/v/nativeview-ssr.svg)](https://crates.io/crates/nativeview-ssr)
[![docs.rs](https://docs.rs/nativeview-ssr/badge.svg)](https://docs.rs/nativeview-ssr)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-ssr) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/ssr)

Streaming Server-Side Rendering (SSR) orchestrator for `native-view-engine` web applications
across both dedicated Tokio `LocalSet` server pools (`feature = "hyper"`, default) and
single-threaded WASI Preview 2 edge runtimes (`feature = "wasip2"`).

`nativeview-ssr` executes `!Send` [`nativeview_view::ReactiveSurface`](https://docs.rs/nativeview-view/latest/nativeview_view/?search=ReactiveSurface) trees without a Virtual
DOM, uniting:
- **Adaptive Light-DOM fast path**: Returns buffered `200 OK` Light-DOM HTML when zero suspense
  boundaries suspend.
- **Out-of-order Declarative Shadow DOM streaming**: Flushes the HTML shell immediately with
  `<slot name="nv-slot-...">` placeholders and streams CSS-deduplicated `<div slot="nv-slot-...">`
  deltas as async boundaries resolve.
- **Atomic per-slot `NV0Q` v2 query dehydration**: Emits query hydration payloads strictly
  before each matching slot DOM delta so mid-stream WASM hydration stays consistent.
- **Immediate client-disconnect cancellation**: Dropping the HTTP response body (Hyper) or
  closing the outgoing stream (WASI Preview 2) drops the `ReactiveSurface` and cancels in-flight
  futures promptly.
- **Strict zero-inline-JS CSP defaults**: Generates 128-bit CSPRNG per-request nonces
  ([`generate_csp_nonce`](https://docs.rs/nativeview-ssr/latest/nativeview_ssr/?search=generate_csp_nonce)) and keeps pre-hydration inline replay disabled by default.

Most fullstack applications access this crate through the
[`nativeview`](https://crates.io/crates/nativeview) umbrella crate with the `ssr` or
`fullstack` feature.

**Rust-only crate:** `nativeview-ssr` is a Rust server-side rendering orchestrator over
`!Send` `nativeview_view::ReactiveSurface` trees and does not ship Swift, Kotlin, Dart, C++,
or TypeScript client bindings. See
[Web WASM & SSR Host](https://nativeview.org/docs/hosts/web-wasm-ssr) and
[Language SDKs](https://nativeview.org/docs/sdks).

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="https://nativeview.org/assets/docs/fullstack-flow-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
  <img alt="Native View Engine Fullstack Architecture" src="https://nativeview.org/assets/docs/fullstack-flow-light.svg">
</picture>

## Quick Start

```rust
use nativeview_backend_web::WebBackend;
use nativeview_ssr::{generate_csp_nonce, ReactiveSsr, SsrPageOptions, StreamPlan};
use nativeview_view::Text;

let nonce = generate_csp_nonce().expect("CSPRNG nonce");
let page = SsrPageOptions::new("Issues", WebBackend::new)
    .with_style_nonce(nonce)
    .with_modulepreload_src("/assets/app.js")
    .with_async_boot_src("/assets/app.js");
let plan = StreamPlan::default();
let html = ReactiveSsr::render_to_string(&page, || Text("Hello SSR")).unwrap();
assert!(html.contains("Hello SSR"));
```

## Key Types & Architecture

- [`ReactiveSsr`](https://docs.rs/nativeview-ssr/latest/nativeview_ssr/?search=ReactiveSsr) & [`StreamingSuspense`](https://docs.rs/nativeview-ssr/latest/nativeview_ssr/?search=StreamingSuspense): Synchronous (`render_reactive_to_string`) and
  streaming rendering helpers plus `StateSlab` snapshot helpers ([`push_state_snapshot_tag`](https://docs.rs/nativeview-ssr/latest/nativeview_ssr/?search=push_state_snapshot_tag),
  [`extract_state_snapshot`](https://docs.rs/nativeview-ssr/latest/nativeview_ssr/?search=extract_state_snapshot)).
- `SsrLocalPool` & [`SsrLocalPoolConfig`](https://docs.rs/nativeview-ssr/latest/nativeview_ssr/?search=SsrLocalPoolConfig) (`feature = "hyper"`): Round-robin pool of dedicated
  single-threaded Tokio `LocalSet` worker threads with bounded queue backpressure.
- `wasip2` (`feature = "wasip2"`): Zero-Tokio WASI Preview 2 streaming SSR adapter
  (`handle_ssr_exchange`, `handle_ssr_query_exchange`, `export_nv_wasip2_ssr_handler!`) driven
  on `nativeview-http-wasip2`'s `wasi:io/poll` reactor.
- [`SsrPageOptions`](https://docs.rs/nativeview-ssr/latest/nativeview_ssr/?search=SsrPageOptions) & [`StreamPlan`](https://docs.rs/nativeview-ssr/latest/nativeview_ssr/?search=StreamPlan): Per-request HTML document metadata, plugin-configured
  `WebBackend` factory, CSP nonces, deadlines, keepalive cadence, and channel capacity.
- [`generate_csp_nonce`](https://docs.rs/nativeview-ssr/latest/nativeview_ssr/?search=generate_csp_nonce) & [`SsrError`](https://docs.rs/nativeview-ssr/latest/nativeview_ssr/?search=SsrError): Cryptographic nonce generation and pre-headers error
  reporting.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
