<!-- Generated from src/lib.rs by `cargo xtask docs sync`. Do not edit manually. -->

# `nativeview-ssr`

[![crates.io](https://img.shields.io/crates/v/nativeview-ssr.svg)](https://crates.io/crates/nativeview-ssr)
[![docs.rs](https://docs.rs/nativeview-ssr/badge.svg)](https://docs.rs/nativeview-ssr)
[![MIT licensed](https://img.shields.io/badge/license-MIT-blue.svg)](https://github.com/nativeview/nativeview/blob/main/LICENSE)

Part of **[Native View Engine](https://nativeview.org)** — most applications can depend on the [`nativeview`](https://crates.io/crates/nativeview) umbrella crate.

[Docs](https://nativeview.org/docs) · [API Reference](https://docs.rs/nativeview-ssr) · [Repository](https://github.com/nativeview/nativeview/tree/main/packages/framework/ssr)

Dedicated `tokio::task::LocalSet` streaming Server-Side Rendering (SSR) orchestrator for
`native-view-engine` web applications.

`nativeview-ssr` executes `!Send` [`nativeview_view::ReactiveSurface`](https://docs.rs/nativeview-ssr/latest/nativeview_ssr/?search=nativeview_view%3A%3AReactiveSurface) trees on a fixed pool of
single-threaded Tokio `LocalSet` workers ([`SsrLocalPool`](https://docs.rs/nativeview-ssr/latest/nativeview_ssr/?search=SsrLocalPool)), uniting:
- **Adaptive Light-DOM fast path**: Returns buffered `Response<HttpBody::Full>` HTML when zero
  suspense boundaries suspend.
- **Out-of-order Declarative Shadow DOM streaming**: Returns `Response<HttpBody::Stream>`
  immediately with `<slot name="nv-slot-...">` placeholders and streams CSS-deduplicated
  `<div slot="nv-slot-...">` deltas as async boundaries resolve.
- **Atomic per-slot `NV0Q` v2 query dehydration**: Emits query hydration payloads strictly
  before each matching slot DOM delta so mid-stream WASM hydration stays consistent.
- **Immediate client-disconnect cancellation**: Dropping the HTTP response body aborts the
  `LocalSet` task and cancels in-flight RPC futures promptly.
- **Strict zero-inline-JS CSP defaults**: Generates 128-bit CSPRNG per-request nonces
  ([`generate_csp_nonce`](https://docs.rs/nativeview-ssr/latest/nativeview_ssr/?search=generate_csp_nonce)) and keeps pre-hydration inline replay disabled by default.

Most fullstack applications access this crate through the
[`nativeview`](https://crates.io/crates/nativeview) umbrella crate with the `ssr` or
`fullstack` feature.

![Native View Engine Fullstack Architecture](https://nativeview.org/assets/docs/fullstack-flow.svg)

## Quick Start

```rust
use nativeview_backend_web::WebBackend;
use nativeview_ssr::{generate_csp_nonce, SsrLocalPool, SsrPageOptions, StreamPlan};

fn web_backend() -> WebBackend {
    let mut backend = WebBackend::new();
    nativeview_web_html_web::register_web_html_systems(backend.table_registry_mut());
    backend
}

let pool = SsrLocalPool::new().expect("spawn SSR pool");
let nonce = generate_csp_nonce().expect("CSPRNG nonce");
let page = SsrPageOptions::new("Issues", web_backend)
    .with_style_nonce(nonce)
    .with_modulepreload_src("/assets/app.js")
    .with_async_boot_src("/assets/app.js");
let plan = StreamPlan::default();
```

## Key Types & Architecture

- [`SsrLocalPool`](https://docs.rs/nativeview-ssr/latest/nativeview_ssr/?search=SsrLocalPool) & [`SsrLocalPoolConfig`](https://docs.rs/nativeview-ssr/latest/nativeview_ssr/?search=SsrLocalPoolConfig): Round-robin pool of dedicated single-threaded
  Tokio `LocalSet` worker threads with bounded queue backpressure (`SsrError::PoolOverloaded`).
- [`ReactiveSsr`](https://docs.rs/nativeview-ssr/latest/nativeview_ssr/?search=ReactiveSsr) & [`StreamingSuspense`](https://docs.rs/nativeview-ssr/latest/nativeview_ssr/?search=StreamingSuspense): Synchronous (`render_reactive_to_string`) and
  streaming (`render_reactive_stream`, `render_reactive_query_stream`) rendering helpers plus
  `StateSlab` snapshot helpers ([`push_state_snapshot_tag`](https://docs.rs/nativeview-ssr/latest/nativeview_ssr/?search=push_state_snapshot_tag), [`extract_state_snapshot`](https://docs.rs/nativeview-ssr/latest/nativeview_ssr/?search=extract_state_snapshot)).
- [`SsrPageOptions`](https://docs.rs/nativeview-ssr/latest/nativeview_ssr/?search=SsrPageOptions) & [`StreamPlan`](https://docs.rs/nativeview-ssr/latest/nativeview_ssr/?search=StreamPlan): Per-request HTML document metadata, plugin-configured
  `WebBackend` factory, CSP nonces, deadlines, keepalive cadence, and channel capacity.
- [`generate_csp_nonce`](https://docs.rs/nativeview-ssr/latest/nativeview_ssr/?search=generate_csp_nonce) & [`SsrError`](https://docs.rs/nativeview-ssr/latest/nativeview_ssr/?search=SsrError): Cryptographic nonce generation and pre-headers error
  reporting.

## License

Licensed under the [MIT License](https://github.com/nativeview/nativeview/blob/main/LICENSE).
